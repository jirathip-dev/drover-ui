//! Async Tokio backend bridging [`drover_client`] HTTP/SSE/cache operations to GPUI views.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use drover_client::{
    BoardState, ClientConfig, ConnectionState, DEFAULT_EVENTS_LIMIT, DroverClient, EventRecord, EventsQuery, HostIssue,
    HostPr, IssueCreateRequest, OpsRepoRequest, QueueAddRequest, ReducerAction, SetupClock, SetupSnapshot,
    SnapshotCache, SseEvent, StreamCallbacks, WatchOptions, refresh_into_state_with_clocks, update_state_and_notify,
    watch_board_with_clocks,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::model::config::normalize_done_hours;
use crate::model::controller::{JOB_RUN_HOLD_TIMEOUT, OlderEventsResponse};
use crate::model::fmt::board::is_verdict_event_kind;
use crate::model::fmt::{Tone, ops_summary};
use crate::model::updater::{
    AvailableUpdate, UpdateState, UpdaterConfig, check_for_update, install_and_relaunch_update, map_check_outcome,
    running_app_bundle_path,
};

/// Page size used when scanning backwards for an issue's gate and verdict history.
const ISSUE_EVENTS_PAGE_LIMIT: usize = 500;

/// Maximum backward pages scanned per issue detail open (`10 * 500 = 5,000` repo events).
const ISSUE_EVENTS_MAX_PAGES: usize = 10;

/// Maximum `limit` used when falling back to wider newest-first fetches on servers that ignore `before_seq`.
pub(crate) const FALLBACK_EVENTS_LIMIT_MAX: usize = 500;

const BEFORE_SEQ_UNKNOWN: u8 = 0;
const BEFORE_SEQ_SUPPORTED: u8 = 1;
const BEFORE_SEQ_UNSUPPORTED: u8 = 2;

/// Returns `true` when every event in `page` has `seq < before_seq` (matching web `pageHonours`).
#[must_use]
pub(crate) fn page_honours_before_seq(page: &[EventRecord], before_seq: i64) -> bool {
    page.iter().all(|ev| ev.seq < before_seq)
}

/// Computes the next widened `limit` for older servers that ignore `before_seq`, capped at [`FALLBACK_EVENTS_LIMIT_MAX`].
#[must_use]
pub(crate) fn next_fallback_events_limit(current_limit: usize) -> usize {
    current_limit
        .max(DEFAULT_EVENTS_LIMIT)
        .saturating_add(DEFAULT_EVENTS_LIMIT)
        .min(FALLBACK_EVENTS_LIMIT_MAX)
}

/// Session-tagged event delivered from background Tokio tasks into the GPUI view event loop.
///
/// Tagging every queued message with its originating `session_id` allows the UI receiver to drop
/// events that were already buffered in the channel (or sent mid-race) before `reconnect()` switched servers.
#[derive(Debug)]
pub(crate) struct SessionEvent {
    pub session_id: u64,
    pub event: BackendEvent,
}

/// Events pushed from background Tokio tasks into the GPUI view event loop.
#[derive(Debug)]
pub(crate) enum BackendEvent {
    BoardUpdated(Box<BoardState>),
    RefreshDone,
    OlderEventsLoaded(OlderEventsResponse),
    LaneTailLoaded {
        sheet_id: u64,
        name: String,
        result: Result<String, String>,
    },
    BacklogLoaded {
        sheet_id: u64,
        repo: String,
        result: Result<Vec<HostIssue>, String>,
    },
    EventPrLoaded {
        sheet_id: u64,
        seq: i64,
        result: Result<Option<HostPr>, String>,
    },
    EventDiffLoaded {
        sheet_id: u64,
        seq: i64,
        result: Result<String, String>,
    },
    IssueEventsLoaded {
        sheet_id: u64,
        repo: String,
        issue: u64,
        events: Vec<EventRecord>,
        error: Option<String>,
    },
    AskImageLoaded {
        lightbox_id: u64,
        ask_id: String,
        image_name: String,
        result: Result<Vec<u8>, String>,
    },
    AskAnswerFinished {
        ask_id: String,
        result: Result<(), String>,
    },
    IssueCreateFinished {
        sheet_id: Option<u64>,
        result: Result<String, String>,
    },
    QueueAddFinished {
        repo: String,
        issue: u64,
        close_sheet: Option<u64>,
        result: Result<String, String>,
    },
    IssueActionFinished {
        repo: String,
        issue: u64,
        message: String,
        tone: Tone,
        close_sheet: Option<u64>,
    },
    LaneActionFinished {
        name: String,
        message: String,
        tone: Tone,
        close_sheet: Option<u64>,
    },
    SetupRefreshed {
        sheet_id: Option<u64>,
        applied: bool,
        result: Result<SetupSnapshot, String>,
    },
    FleetOpFinished {
        op_id: String,
        message: String,
        tone: Tone,
    },
    JobRunFinished {
        repo: String,
        job: String,
        message: String,
        tone: Tone,
        keep_running: bool,
        hold_id: Option<u64>,
    },
    JobRunHoldExpired {
        repo: String,
        job: String,
        hold_id: u64,
    },
    DriveFinished {
        message: String,
        tone: Tone,
    },
    MutationFeedback {
        message: String,
        tone: Tone,
        close_sheet: Option<u64>,
    },
    UpdateStateChanged(UpdateState),
    UpdateReadyToRelaunch,
}

/// Isolated per-connection state so in-flight tasks from a previous server cannot mutate a reconnected session.
struct Session {
    id: u64,
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    refresh_gen: Arc<AtomicU64>,
    setup_clock: Arc<SetupClock>,
    before_seq_support: Arc<AtomicU8>,
}

/// Session-scoped event sender that drops messages from superseded server connections.
#[derive(Clone)]
struct SessionTx {
    tx: mpsc::UnboundedSender<SessionEvent>,
    active_session: Arc<AtomicU64>,
    session_id: u64,
}

impl SessionTx {
    fn is_current(&self) -> bool {
        self.active_session.load(Ordering::SeqCst) == self.session_id
    }

    fn send(&self, event: BackendEvent) {
        if self.is_current() {
            self.tx
                .send(SessionEvent {
                    session_id: self.session_id,
                    event,
                })
                .ok();
        }
    }
}

struct ChannelCallbacks {
    tx: SessionTx,
}

impl StreamCallbacks for ChannelCallbacks {
    fn on_state(&self, state: BoardState) {
        self.tx.send(BackendEvent::BoardUpdated(Box::new(state)));
    }

    fn on_connection(&self, _state: ConnectionState) {}

    fn on_event(&self, _event: SseEvent) {}

    fn on_end(&self, _error: Option<drover_client::ClientError>) {}
}

/// Manages the shared Tokio runtime, active [`Session`], cache, and SSE watcher.
pub(crate) struct DesktopBackend {
    runtime: Runtime,
    session: Mutex<Arc<Session>>,
    active_session: Arc<AtomicU64>,
    cache: Option<SnapshotCache>,
    done_hours: Arc<AtomicU64>,
    next_job_run_id: Arc<AtomicU64>,
    job_run_hold_timeout_ms: Arc<AtomicU64>,
    update_installing: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<SessionEvent>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<SessionEvent>>>,
    watch_handle: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopBackend {
    /// Connects to a Drover server, hydrates any cached offline snapshot, and starts live SSE sync.
    pub(crate) fn connect(config: ClientConfig, cache_path: Option<PathBuf>, done_hours: u64) -> Result<Self, String> {
        let client = DroverClient::new(config).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("failed to start async runtime: {e}"))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let cache = cache_path.map(SnapshotCache::new);
        let state = Arc::new(Mutex::new(BoardState::default()));
        let initial_id = 1;

        if let Some(ref c) = cache
            && let Ok(Some(cached)) = c.load(&client.cache_scope())
        {
            let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.reduce(ReducerAction::CacheLoaded(cached));
            tx.send(SessionEvent {
                session_id: initial_id,
                event: BackendEvent::BoardUpdated(Box::new(guard.clone())),
            })
            .ok();
        }

        let session = Arc::new(Session {
            id: initial_id,
            client,
            state,
            refresh_gen: Arc::new(AtomicU64::new(0)),
            setup_clock: Arc::new(SetupClock::default()),
            before_seq_support: Arc::new(AtomicU8::new(BEFORE_SEQ_UNKNOWN)),
        });
        let hold_ms = u64::try_from(JOB_RUN_HOLD_TIMEOUT.as_millis()).unwrap_or(15_000);
        let backend = Self {
            runtime,
            session: Mutex::new(session),
            active_session: Arc::new(AtomicU64::new(initial_id)),
            cache,
            done_hours: Arc::new(AtomicU64::new(normalize_done_hours(done_hours))),
            next_job_run_id: Arc::new(AtomicU64::new(0)),
            job_run_hold_timeout_ms: Arc::new(AtomicU64::new(hold_ms)),
            update_installing: Arc::new(AtomicBool::new(false)),
            tx,
            rx: Mutex::new(Some(rx)),
            watch_handle: Mutex::new(None),
        };
        backend.start_sync();
        Ok(backend)
    }

    /// Current active server session ID (monotonically incremented by [`Self::reconnect`]).
    #[must_use]
    pub(crate) fn session_id(&self) -> u64 {
        self.active_session.load(Ordering::SeqCst)
    }

    /// Takes the one-shot event receiver for GPUI's `cx.spawn` loop or tests.
    pub(crate) fn take_event_receiver(&self) -> Option<mpsc::UnboundedReceiver<SessionEvent>> {
        self.rx.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Updates `done_hours` and triggers a snapshot refresh.
    pub(crate) fn set_done_hours(&self, hours: u64) {
        self.done_hours.store(normalize_done_hours(hours), Ordering::SeqCst);
        self.refresh();
    }

    /// Switches to a new server URL / token with an isolated [`BoardState`], restarts SSE streaming, and refreshes.
    /// Returns the new monotonic `session_id` so the UI immediately ignores buffered events from previous servers.
    pub(crate) fn reconnect(&self, config: ClientConfig) -> Result<u64, String> {
        let next_client = DroverClient::new(config).map_err(|e| e.to_string())?;
        let mut next_state = BoardState::default();
        if let Some(ref c) = self.cache
            && let Ok(Some(cached)) = c.load(&next_client.cache_scope())
        {
            next_state.reduce(ReducerAction::CacheLoaded(cached));
        }
        let initial_snapshot = next_state.clone();
        let next_id = self.active_session.fetch_add(1, Ordering::SeqCst) + 1;
        let next_session = Arc::new(Session {
            id: next_id,
            client: next_client,
            state: Arc::new(Mutex::new(next_state)),
            refresh_gen: Arc::new(AtomicU64::new(0)),
            setup_clock: Arc::new(SetupClock::default()),
            before_seq_support: Arc::new(AtomicU8::new(BEFORE_SEQ_UNKNOWN)),
        });
        {
            let mut guard = self.session.lock().unwrap_or_else(PoisonError::into_inner);
            *guard = next_session;
        }
        self.tx
            .send(SessionEvent {
                session_id: next_id,
                event: BackendEvent::BoardUpdated(Box::new(initial_snapshot)),
            })
            .ok();
        self.start_sync();
        Ok(next_id)
    }

    /// Triggers an immediate HTTP board snapshot refresh.
    pub(crate) fn refresh(&self) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
            tx.send(BackendEvent::RefreshDone);
        });
    }

    /// Loads an older page of events before `before_seq` up to the configured `max_paginated_events` ceiling
    /// (`0` disables ceiling clamping), validating `history_gen` before merging so delayed pages from a replaced
    /// history cannot resurrect discarded events.
    ///
    /// When an older server ignores `before_seq` (returning events with `seq >= before_seq`), falls back to
    /// widening the newest-first `limit` (up to [`FALLBACK_EVENTS_LIMIT_MAX`]) matching the web client.
    ///
    /// Unfiltered (`repo: None`) pages merge into the shared all-repos [`BoardState`]; repo-filtered pages
    /// are returned directly to the UI controller so they never create cross-repo holes in the all-repos logbook.
    pub(crate) fn load_older_events(
        &self,
        repo: Option<String>,
        before_seq: i64,
        max_paginated_events: usize,
        history_gen: u64,
        fallback_limit: usize,
    ) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let fetched = fetch_older_events_page(&session, repo.as_deref(), before_seq, fallback_limit).await;
            if !tx.is_current() {
                return;
            }
            let resp = match fetched {
                Ok(page) => {
                    apply_fetched_older_events(&session, &tx, repo, before_seq, max_paginated_events, history_gen, page)
                        .await
                }
                Err(err) => OlderEventsResponse {
                    repo,
                    before_seq,
                    history_gen,
                    stale: false,
                    exhausted: false,
                    cap_reached: false,
                    next_fallback_limit: None,
                    result: Err(err),
                },
            };
            tx.send(BackendEvent::OlderEventsLoaded(resp));
        });
    }

    /// Answers an open owner ask and refreshes the board.
    pub(crate) fn answer_ask(&self, ask_id: String, choice: String, actor: String) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.answer_ask(&ask_id, &choice, Some(&actor)).await {
                Ok(answered) => {
                    apply_action(&session, &tx, ReducerAction::AskAnswered(answered)).await;
                    tx.send(BackendEvent::AskAnswerFinished { ask_id, result: Ok(()) });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => {
                    tx.send(BackendEvent::AskAnswerFinished {
                        ask_id,
                        result: Err(format!("answer failed: {err}")),
                    });
                }
            }
        });
    }

    /// Enqueues an issue into Drover's queue.
    pub(crate) fn queue_add(&self, repo: String, issue: u64, actor: String, close_sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            let req = QueueAddRequest {
                repo: repo.clone(),
                issue,
                actor: Some(actor),
                spike: false,
                spike_timebox_secs: None,
                from_pr: None,
            };
            match session.client.queue_add(&req).await {
                Ok(_) => {
                    tx.send(BackendEvent::QueueAddFinished {
                        repo: repo.clone(),
                        issue,
                        close_sheet: close_sheet_id,
                        result: Ok(format!("queued {repo}#{issue}")),
                    });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => {
                    tx.send(BackendEvent::QueueAddFinished {
                        repo,
                        issue,
                        close_sheet: close_sheet_id,
                        result: Err(format!("enqueue failed: {err}")),
                    });
                }
            }
        });
    }

    /// Moves an actively queued issue to the top of its repo queue (excluding terminal entries).
    pub(crate) fn queue_move_top(&self, repo: String, issue: u64, actor: String, close_sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        let order = {
            let guard = session.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.move_to_top_order(&repo, issue)
        };
        if order.is_empty() {
            let message = format!("reorder failed: {repo}#{issue} is not actively queued");
            send_issue_action(&tx, repo, issue, message, Tone::Bad, None);
            return;
        }
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.queue_reorder(&repo, &order, Some(&actor)).await {
                Ok(_) => {
                    apply_action(
                        &session,
                        &tx,
                        ReducerAction::QueueReordered {
                            repo: repo.clone(),
                            order,
                        },
                    )
                    .await;
                    let message = format!("moved {repo}#{issue} to top");
                    send_issue_action(&tx, repo, issue, message, Tone::Ok, close_sheet_id);
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_issue_action(&tx, repo, issue, format!("reorder failed: {err}"), Tone::Bad, None),
            }
        });
    }

    /// Parks or unparks a queued issue.
    pub(crate) fn queue_set_parked(
        &self,
        repo: String,
        issue: u64,
        parked: bool,
        actor: String,
        close_sheet_id: Option<u64>,
    ) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session
                .client
                .queue_set_parked(&repo, issue, parked, Some(&actor))
                .await
            {
                Ok(_) => {
                    apply_action(
                        &session,
                        &tx,
                        ReducerAction::QueueItemParked {
                            repo: repo.clone(),
                            issue,
                            parked,
                        },
                    )
                    .await;
                    let verb = if parked { "parked" } else { "unparked" };
                    let message = format!("{verb} {repo}#{issue}");
                    send_issue_action(&tx, repo, issue, message, Tone::Ok, close_sheet_id);
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_issue_action(&tx, repo, issue, format!("park failed: {err}"), Tone::Bad, None),
            }
        });
    }

    /// Updates the blocker list for a queued issue.
    pub(crate) fn queue_set_blockers(
        &self,
        repo: String,
        issue: u64,
        blockers: Vec<u64>,
        actor: String,
        close_sheet_id: Option<u64>,
    ) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session
                .client
                .queue_set_blockers(&repo, issue, &blockers, Some(&actor))
                .await
            {
                Ok(_) => {
                    let message = format!("updated blockers for {repo}#{issue}");
                    send_issue_action(&tx, repo, issue, message, Tone::Ok, close_sheet_id);
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_issue_action(&tx, repo, issue, format!("set blockers failed: {err}"), Tone::Bad, None),
            }
        });
    }

    /// Removes an issue from the queue.
    pub(crate) fn queue_remove(&self, repo: String, issue: u64, close_sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.queue_remove(&repo, issue).await {
                Ok(_) => {
                    apply_action(
                        &session,
                        &tx,
                        ReducerAction::QueueItemRemoved {
                            repo: repo.clone(),
                            issue,
                        },
                    )
                    .await;
                    let message = format!("removed {repo}#{issue} from queue");
                    send_issue_action(&tx, repo, issue, message, Tone::Ok, close_sheet_id);
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_issue_action(&tx, repo, issue, format!("remove failed: {err}"), Tone::Bad, None),
            }
        });
    }

    /// Pauses or resumes a managed repository.
    pub(crate) fn set_repo_paused(&self, repo: String, paused: bool, actor: String) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.set_repo_paused(&repo, paused, Some(&actor)).await {
                Ok(updated) => {
                    apply_action(&session, &tx, ReducerAction::RepoPauseUpdated(updated)).await;
                    let verb = if paused { "paused" } else { "resumed" };
                    tx.send(BackendEvent::MutationFeedback {
                        message: format!("{verb} {repo}"),
                        tone: Tone::Ok,
                        close_sheet: None,
                    });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_error(&tx, format!("pause/resume failed: {err}")),
            }
        });
    }

    /// Triggers `POST /api/v1/drive` for one repo or the whole fleet.
    pub(crate) fn drive(&self, repo: Option<String>) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.drive(repo.as_deref()).await {
                Ok(reports) => {
                    let actions: usize = reports.iter().map(|r| r.actions.len()).sum();
                    tx.send(BackendEvent::DriveFinished {
                        message: format!("drive tick done ({actions} actions)"),
                        tone: Tone::Ok,
                    });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => tx.send(BackendEvent::DriveFinished {
                    message: format!("drive failed: {err}"),
                    tone: Tone::Bad,
                }),
            }
        });
    }

    /// Creates a new issue in `repo` (optionally enqueuing it immediately).
    pub(crate) fn create_issue(&self, repo: String, req: IssueCreateRequest, close_sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            match session.client.create_issue(&repo, &req).await {
                Ok(created) => {
                    tx.send(BackendEvent::IssueCreateFinished {
                        sheet_id: close_sheet_id,
                        result: Ok(format!("created {repo}#{}", created.number)),
                    });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => {
                    tx.send(BackendEvent::IssueCreateFinished {
                        sheet_id: close_sheet_id,
                        result: Err(format!("create issue failed: {err}")),
                    });
                }
            }
        });
    }

    /// Fetches live log tail for a lane (`GET /api/v1/lanes/{name}/tail?lines=140`).
    pub(crate) fn load_lane_tail(&self, sheet_id: u64, name: String) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let result = session
                .client
                .lane_tail(&name, Some(140))
                .await
                .map(|res| res.tail)
                .map_err(|e| e.to_string());
            tx.send(BackendEvent::LaneTailLoaded { sheet_id, name, result });
        });
    }

    /// Stops or kills an active lane (`POST /api/v1/lanes/{name}/{stop,kill}`).
    pub(crate) fn lane_control(&self, name: String, kill: bool, actor: String, close_sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            let res = if kill {
                session.client.lane_kill(&name, Some(&actor)).await
            } else {
                session.client.lane_stop(&name, Some(&actor)).await
            };
            match res {
                Ok(_) => {
                    let verb = if kill { "killed" } else { "stopped" };
                    let message = format!("{verb} lane {name}");
                    send_lane_action(&tx, name, message, Tone::Ok, close_sheet_id);
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => send_lane_action(&tx, name, format!("lane control failed: {err}"), Tone::Bad, None),
            }
        });
    }

    /// Loads open backlog issues for one repo (`GET /api/v1/repos/{repo}/issues`).
    pub(crate) fn load_backlog(&self, sheet_id: u64, repo: String) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let result = session.client.repo_issues(&repo).await.map_err(|e| e.to_string());
            tx.send(BackendEvent::BacklogLoaded { sheet_id, repo, result });
        });
    }

    /// Loads PR metadata for the Events drawer (`GET /api/v1/repos/{repo}/prs?open=false`).
    pub(crate) fn load_event_pr(&self, sheet_id: u64, seq: i64, repo: String, pr_number: u64) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let result = session
                .client
                .repo_prs(&repo, false)
                .await
                .map(|list| list.into_iter().find(|pr| pr.number == pr_number))
                .map_err(|e| e.to_string());
            tx.send(BackendEvent::EventPrLoaded { sheet_id, seq, result });
        });
    }

    /// Loads unified PR diff for the Events drawer (`GET /api/v1/repos/{repo}/prs/{number}/diff`).
    pub(crate) fn load_event_diff(&self, sheet_id: u64, seq: i64, repo: String, pr_number: u64) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let result = session
                .client
                .pr_diff(&repo, pr_number)
                .await
                .map(|d| d.diff)
                .map_err(|e| e.to_string());
            tx.send(BackendEvent::EventDiffLoaded { sheet_id, seq, result });
        });
    }

    /// Loads repo-scoped check/gate/verdict events to enrich Issue Detail history, paginating backwards
    /// across `before_seq` pages without restricting server-side event kinds so any `check*`/`gate*`/verdict
    /// kind is preserved.
    pub(crate) fn load_issue_events(&self, sheet_id: u64, repo: String, issue: u64) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let (events, error) = fetch_issue_events(
                &session.client,
                &repo,
                issue,
                &tx,
                ISSUE_EVENTS_PAGE_LIMIT,
                ISSUE_EVENTS_MAX_PAGES,
            )
            .await;
            tx.send(BackendEvent::IssueEventsLoaded {
                sheet_id,
                repo,
                issue,
                events,
                error,
            });
        });
    }

    /// Fetches an Ask attachment image (`GET /api/v1/asks/{id}/images/{name}`).
    pub(crate) fn load_ask_image(&self, lightbox_id: u64, ask_id: String, image_name: String) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let result = session
                .client
                .ask_image(&ask_id, &image_name)
                .await
                .map_err(|e| e.to_string());
            tx.send(BackendEvent::AskImageLoaded {
                lightbox_id,
                ask_id,
                image_name,
                result,
            });
        });
    }

    /// Refreshes Setup / Gaps readiness snapshot (`GET /api/v1/setup`), coordinating freshness through
    /// `setup_clock` so neither a concurrent board refresh is discarded nor stale setup data overwrites
    /// a newer board or setup refresh.
    pub(crate) fn refresh_setup(&self, sheet_id: Option<u64>) {
        let (session, tx) = self.snapshot_session();
        self.runtime.spawn(async move {
            let setup_seq = session.setup_clock.begin();
            match session.client.setup(None).await {
                Ok(snap) => {
                    if !tx.is_current() {
                        return;
                    }
                    let cb = ChannelCallbacks { tx: tx.clone() };
                    let snap_for_state = snap.clone();
                    let (still_current, applied) = update_state_and_notify(&session.state, &cb, |guard| {
                        if !tx.is_current() {
                            return (false, (false, false));
                        }
                        if session.setup_clock.try_commit(setup_seq) {
                            guard.snapshot.setup = Some(snap_for_state);
                            guard.snapshot.setup_error = None;
                            (true, (true, true))
                        } else {
                            (false, (true, false))
                        }
                    })
                    .await;
                    if still_current {
                        tx.send(BackendEvent::SetupRefreshed {
                            sheet_id,
                            applied,
                            result: Ok(snap),
                        });
                    }
                }
                Err(err) => {
                    tx.send(BackendEvent::SetupRefreshed {
                        sheet_id,
                        applied: false,
                        result: Err(err.to_string()),
                    });
                }
            }
        });
    }

    /// Runs one fleet op (`housekeep`, `mirror`, `watch`, `run-due`).
    pub(crate) fn run_fleet_op(&self, op_id: String, label: String) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        self.runtime.spawn(async move {
            let res = match op_id.as_str() {
                "housekeep" => session.client.ops_housekeep().await,
                "mirror" => session.client.ops_mirror_sync(&OpsRepoRequest::default()).await,
                "watch" => session.client.ops_mirror_watch(&OpsRepoRequest::default()).await,
                "run-due" => session.client.ops_jobs_run(&OpsRepoRequest::default()).await,
                unknown => {
                    let message = format!("unknown fleet op: {unknown}");
                    tx.send(BackendEvent::FleetOpFinished {
                        op_id,
                        message,
                        tone: Tone::Bad,
                    });
                    return;
                }
            };
            match res {
                Ok(val) => {
                    tx.send(BackendEvent::FleetOpFinished {
                        op_id,
                        message: ops_summary(&label, &val),
                        tone: Tone::Ok,
                    });
                    refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
                }
                Err(err) => {
                    tx.send(BackendEvent::FleetOpFinished {
                        op_id,
                        message: format!("{label} failed: {err}"),
                        tone: Tone::Bad,
                    });
                }
            }
        });
    }

    /// Triggers an immediate single-job run (`POST /api/v1/jobs/{repo}/{job}/run`).
    pub(crate) fn run_job(&self, repo: String, job: String) {
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        let next_job_run_id = Arc::clone(&self.next_job_run_id);
        let hold_timeout = Duration::from_millis(self.job_run_hold_timeout_ms.load(Ordering::SeqCst));
        self.runtime.spawn(async move {
            let (message, tone) = match session.client.job_run(&repo, &job, true).await {
                Ok(_) => (format!("started {repo}/{job}"), Tone::Ok),
                Err(drover_client::ClientError::Http { status: 409, .. }) => {
                    (format!("{repo}/{job} is already running"), Tone::Warn)
                }
                Err(err) => {
                    let message = format!("run {repo}/{job} failed: {err}");
                    tx.send(BackendEvent::JobRunFinished {
                        repo,
                        job,
                        message,
                        tone: Tone::Bad,
                        keep_running: false,
                        hold_id: None,
                    });
                    return;
                }
            };
            let hold_id = next_job_run_id.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
            tx.send(BackendEvent::JobRunFinished {
                repo: repo.clone(),
                job: job.clone(),
                message,
                tone,
                keep_running: true,
                hold_id: Some(hold_id),
            });
            let tx_timer = tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(hold_timeout).await;
                tx_timer.send(BackendEvent::JobRunHoldExpired { repo, job, hold_id });
            });
            refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
        });
    }

    /// Checks GitHub Releases (`jirathip-dev/drover-ui`) for a newer macOS desktop build.
    ///
    /// When `silent` is `true` (startup check), up-to-date and transient network errors stay
    /// quiet and only an available update is surfaced.
    pub(crate) fn check_for_updates(&self, silent: bool) {
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let outcome = check_for_update(&UpdaterConfig::production()).await;
            if let Some(state) = map_check_outcome(outcome, silent) {
                send_app_event(&tx, BackendEvent::UpdateStateChanged(state));
            }
        });
    }

    /// Downloads `SHA256SUMS` + `.app.tar.gz`, verifies SHA-256 and signature, atomically swaps
    /// the enclosing `Drover.app`, and relaunches it.
    pub(crate) fn install_update(&self, update: AvailableUpdate) {
        if self.update_installing.swap(true, Ordering::SeqCst) {
            return;
        }
        let tx = self.tx.clone();
        let flag = Arc::clone(&self.update_installing);
        self.runtime.spawn(async move {
            let res = run_install_and_relaunch(&tx, &update).await;
            flag.store(false, Ordering::SeqCst);
            if let Err(err) = res {
                send_app_event(&tx, BackendEvent::UpdateStateChanged(UpdateState::Error(err)));
            }
        });
    }

    fn snapshot_session(&self) -> (Arc<Session>, SessionTx) {
        let session = Arc::clone(&self.session.lock().unwrap_or_else(PoisonError::into_inner));
        let tx = SessionTx {
            tx: self.tx.clone(),
            active_session: Arc::clone(&self.active_session),
            session_id: session.id,
        };
        (session, tx)
    }

    fn start_sync(&self) {
        let mut handle_guard = self.watch_handle.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(prev) = handle_guard.take() {
            prev.abort();
        }
        let (session, tx) = self.snapshot_session();
        let cache = self.cache.clone();
        let done_hours = Arc::clone(&self.done_hours);
        let cb: Arc<dyn StreamCallbacks> = Arc::new(ChannelCallbacks { tx: tx.clone() });
        let handle = self.runtime.spawn(async move {
            refresh_session(&session, cache.as_ref(), &done_hours, &tx).await;
            tx.send(BackendEvent::RefreshDone);
            let dh = Arc::clone(&done_hours);
            watch_board_with_clocks(
                session.client.clone(),
                Arc::clone(&session.state),
                cache,
                move || WatchOptions {
                    done_hours: dh.load(Ordering::SeqCst),
                    events_limit: DEFAULT_EVENTS_LIMIT,
                },
                Arc::clone(&session.refresh_gen),
                Arc::clone(&session.setup_clock),
                cb,
            )
            .await;
        });
        *handle_guard = Some(handle);
    }
}

impl Drop for DesktopBackend {
    fn drop(&mut self) {
        if let Some(handle) = self.watch_handle.lock().unwrap_or_else(PoisonError::into_inner).take() {
            handle.abort();
        }
    }
}

fn send_app_event(tx: &mpsc::UnboundedSender<SessionEvent>, event: BackendEvent) {
    tx.send(SessionEvent { session_id: 0, event }).ok();
}

async fn run_install_and_relaunch(
    tx: &mpsc::UnboundedSender<SessionEvent>,
    update: &AvailableUpdate,
) -> Result<(), String> {
    let Some(live_app) = running_app_bundle_path() else {
        return Err("in-app updates require running Drover.app; install via Homebrew or download the DMG".to_owned());
    };
    let tag = update.tag.clone();
    install_and_relaunch_update(update, &live_app, |stage| {
        send_app_event(
            tx,
            BackendEvent::UpdateStateChanged(UpdateState::Installing {
                tag: tag.clone(),
                stage,
            }),
        );
    })
    .await?;
    send_app_event(tx, BackendEvent::UpdateStateChanged(UpdateState::Restarting { tag }));
    send_app_event(tx, BackendEvent::UpdateReadyToRelaunch);
    Ok(())
}

async fn refresh_session(session: &Session, cache: Option<&SnapshotCache>, done_hours: &AtomicU64, tx: &SessionTx) {
    let cb = ChannelCallbacks { tx: tx.clone() };
    refresh_into_state_with_clocks(
        &session.client,
        &session.state,
        cache,
        || WatchOptions {
            done_hours: done_hours.load(Ordering::SeqCst),
            events_limit: DEFAULT_EVENTS_LIMIT,
        },
        &session.refresh_gen,
        &session.setup_clock,
        || tx.is_current(),
        &cb,
    )
    .await;
}

async fn apply_action(session: &Session, tx: &SessionTx, action: ReducerAction) {
    if !tx.is_current() {
        return;
    }
    let cb = ChannelCallbacks { tx: tx.clone() };
    update_state_and_notify(&session.state, &cb, |guard| {
        if !tx.is_current() {
            return (false, ());
        }
        session.refresh_gen.fetch_add(1, Ordering::SeqCst);
        let _ = guard.reduce(action);
        (true, ())
    })
    .await;
}

fn send_error(tx: &SessionTx, message: String) {
    tx.send(BackendEvent::MutationFeedback {
        message,
        tone: Tone::Bad,
        close_sheet: None,
    });
}

fn send_issue_action(tx: &SessionTx, repo: String, issue: u64, message: String, tone: Tone, close_sheet: Option<u64>) {
    tx.send(BackendEvent::IssueActionFinished {
        repo,
        issue,
        message,
        tone,
        close_sheet,
    });
}

fn send_lane_action(tx: &SessionTx, name: String, message: String, tone: Tone, close_sheet: Option<u64>) {
    tx.send(BackendEvent::LaneActionFinished {
        name,
        message,
        tone,
        close_sheet,
    });
}

struct FetchedOlderEvents {
    page: Vec<EventRecord>,
    used_fallback: bool,
    fallback_exhausted: bool,
    next_fallback_limit: Option<usize>,
}

async fn fetch_older_events_page(
    session: &Session,
    repo: Option<&str>,
    before_seq: i64,
    fallback_limit: usize,
) -> Result<FetchedOlderEvents, String> {
    if session.before_seq_support.load(Ordering::SeqCst) != BEFORE_SEQ_UNSUPPORTED
        && let Some(fetched) = probe_before_seq_page(session, repo, before_seq).await?
    {
        return Ok(fetched);
    }
    fetch_fallback_older_events_page(session, repo, fallback_limit).await
}

async fn probe_before_seq_page(
    session: &Session,
    repo: Option<&str>,
    before_seq: i64,
) -> Result<Option<FetchedOlderEvents>, String> {
    let query = EventsQuery {
        repo: repo.map(str::to_owned),
        limit: Some(DEFAULT_EVENTS_LIMIT),
        before_seq: Some(before_seq),
        kinds: Vec::new(),
    };
    let page = session.client.events(&query).await.map_err(|e| e.to_string())?;
    if page_honours_before_seq(&page, before_seq) {
        if !page.is_empty() {
            session
                .before_seq_support
                .compare_exchange(
                    BEFORE_SEQ_UNKNOWN,
                    BEFORE_SEQ_SUPPORTED,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                )
                .ok();
        }
        return Ok(Some(FetchedOlderEvents {
            page,
            used_fallback: false,
            fallback_exhausted: false,
            next_fallback_limit: None,
        }));
    }
    // Older server ignored `before_seq` (returned events with seq >= before_seq).
    session
        .before_seq_support
        .store(BEFORE_SEQ_UNSUPPORTED, Ordering::SeqCst);
    if page.len() < DEFAULT_EVENTS_LIMIT {
        return Ok(Some(FetchedOlderEvents {
            page,
            used_fallback: true,
            fallback_exhausted: true,
            next_fallback_limit: Some(DEFAULT_EVENTS_LIMIT),
        }));
    }
    Ok(None)
}

async fn fetch_fallback_older_events_page(
    session: &Session,
    repo: Option<&str>,
    fallback_limit: usize,
) -> Result<FetchedOlderEvents, String> {
    if fallback_limit >= FALLBACK_EVENTS_LIMIT_MAX {
        return Ok(FetchedOlderEvents {
            page: Vec::new(),
            used_fallback: true,
            fallback_exhausted: true,
            next_fallback_limit: Some(FALLBACK_EVENTS_LIMIT_MAX),
        });
    }
    let next_limit = next_fallback_events_limit(fallback_limit);
    let fallback_query = EventsQuery {
        repo: repo.map(str::to_owned),
        limit: Some(next_limit),
        before_seq: None,
        kinds: Vec::new(),
    };
    let page = session
        .client
        .events(&fallback_query)
        .await
        .map_err(|e| e.to_string())?;
    let fallback_exhausted = page.len() < next_limit || next_limit >= FALLBACK_EVENTS_LIMIT_MAX;
    Ok(FetchedOlderEvents {
        page,
        used_fallback: true,
        fallback_exhausted,
        next_fallback_limit: Some(next_limit),
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper bridging session, cursor, generation, ceiling, and fetched page"
)]
async fn apply_fetched_older_events(
    session: &Session,
    tx: &SessionTx,
    repo: Option<String>,
    before_seq: i64,
    max_paginated_events: usize,
    history_gen: u64,
    fetched: FetchedOlderEvents,
) -> OlderEventsResponse {
    if repo.is_none() {
        let cb = ChannelCallbacks { tx: tx.clone() };
        let (stale, exhausted, cap_reached) = update_state_and_notify(&session.state, &cb, |guard| {
            if guard.events_history_gen != history_gen {
                return (false, (true, false, false));
            }
            let current_min = guard.snapshot.events.iter().map(|ev| ev.seq).min();
            if !fetched.used_fallback {
                if current_min.is_some_and(|min_seq| min_seq > before_seq) {
                    return (false, (true, false, false));
                }
            } else if let (Some(min_seq), Some(page_max)) = (current_min, fetched.page.iter().map(|ev| ev.seq).max())
                && page_max.saturating_add(1) < min_seq
            {
                return (false, (true, false, false));
            }
            let outcome = guard.apply_older_events_page(&fetched.page, max_paginated_events);
            (
                outcome.changed,
                (
                    false,
                    outcome.exhausted || fetched.fallback_exhausted,
                    outcome.cap_reached,
                ),
            )
        })
        .await;
        OlderEventsResponse {
            repo,
            before_seq,
            history_gen,
            stale,
            exhausted,
            cap_reached,
            next_fallback_limit: (!stale).then_some(fetched.next_fallback_limit).flatten(),
            result: Ok(if stale { Vec::new() } else { fetched.page }),
        }
    } else {
        let stale = {
            let guard = session.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.events_history_gen != history_gen
        };
        let exhausted = !stale && (fetched.page.is_empty() || fetched.fallback_exhausted);
        OlderEventsResponse {
            repo,
            before_seq,
            history_gen,
            stale,
            exhausted,
            cap_reached: false,
            next_fallback_limit: (!stale).then_some(fetched.next_fallback_limit).flatten(),
            result: Ok(if stale { Vec::new() } else { fetched.page }),
        }
    }
}

fn is_issue_history_event(ev: &EventRecord) -> bool {
    let kind = ev.kind.as_str();
    kind.starts_with("check") || kind.starts_with("gate") || is_verdict_event_kind(kind)
}

async fn fetch_issue_events(
    client: &DroverClient,
    repo: &str,
    issue: u64,
    tx: &SessionTx,
    page_limit: usize,
    max_pages: usize,
) -> (Vec<EventRecord>, Option<String>) {
    let mut seen = std::collections::HashSet::new();
    let mut matches = Vec::new();
    let mut before_seq: Option<i64> = None;
    let mut error = None;

    for _ in 0..max_pages {
        if !tx.is_current() {
            break;
        }
        let query = EventsQuery {
            repo: Some(repo.to_owned()),
            limit: Some(page_limit),
            before_seq,
            kinds: Vec::new(),
        };
        let page = match client.events(&query).await {
            Ok(page) => page,
            Err(err) => {
                error = Some(if matches.is_empty() {
                    err.to_string()
                } else {
                    format!("older history incomplete: {err}")
                });
                break;
            }
        };
        if let Some(prev) = before_seq
            && !page_honours_before_seq(&page, prev)
        {
            break;
        }
        let page_len = page.len();
        let next_before = page.iter().map(|ev| ev.seq).min();
        for ev in page {
            if ev.repo == repo && ev.issue == Some(issue) && is_issue_history_event(&ev) && seen.insert(ev.seq) {
                matches.push(ev);
            }
        }
        if page_len < page_limit {
            break;
        }
        match (before_seq, next_before) {
            (_, None) => break,
            (Some(prev), Some(next)) if next >= prev => break,
            (_, Some(next)) => before_seq = Some(next),
        }
    }
    (matches, error)
}

#[cfg(test)]
impl DesktopBackend {
    pub(crate) fn set_job_run_hold_timeout(&self, timeout: Duration) {
        let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.job_run_hold_timeout_ms.store(ms, Ordering::SeqCst);
    }
}

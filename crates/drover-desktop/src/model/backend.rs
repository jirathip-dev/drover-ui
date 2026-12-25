use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use drover_client::{
    BoardState, BoardStore, ClientConfig, ClientError, ConnectionState, DEFAULT_EVENTS_LIMIT, DroverClient,
    EventRecord, EventsQuery, HostIssue, HostPr, IssueCreateRequest, OpsRepoRequest, Pet, QueueAddRequest,
    ReducerAction, SetupSnapshot, SnapshotCache, SseEvent, StreamCallbacks, WatchOptions,
};
use drover_presentation::events::{EventLoad, EventScope, EventsEnd, SEARCH_PAUSE_MS};
use drover_presentation::run::RunBinding;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::model::config::{Tab, normalize_done_hours};
use crate::model::controller::{JOB_RUN_HOLD_TIMEOUT, Mutation, OlderEventsResponse, UiState};
use crate::model::fmt::board::is_verdict_event_kind;
use crate::model::fmt::{Tone, ops_summary};
use crate::model::pets::ReadPet;
use crate::model::updater::{
    AvailableUpdate, UpdateState, UpdaterConfig, check_for_update, install_and_relaunch_update, map_check_outcome,
    running_app_bundle_path,
};

const ISSUE_EVENTS_PAGE_LIMIT: usize = 500;

const ISSUE_EVENTS_MAX_PAGES: usize = 10;

pub(crate) const FALLBACK_EVENTS_LIMIT_MAX: usize = 500;

pub(crate) fn page_honours_before_seq(page: &[EventRecord], before_seq: i64) -> bool {
    page.iter().all(|ev| ev.seq < before_seq)
}

pub(crate) fn next_fallback_events_limit(current_limit: usize) -> usize {
    current_limit
        .max(DEFAULT_EVENTS_LIMIT)
        .saturating_add(DEFAULT_EVENTS_LIMIT)
        .min(FALLBACK_EVENTS_LIMIT_MAX)
}

#[derive(Debug)]
pub(crate) struct SessionEvent {
    pub session_id: u64,
    pub event: BackendEvent,
}

#[derive(Debug)]
pub(crate) enum BackendEvent {
    BoardUpdated(Box<BoardState>),
    RefreshDone,
    ReadyFinished {
        repo: String,
        number: u64,
        result: Result<(), String>,
    },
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
    IssueDiffLoaded {
        sheet_id: u64,
        number: u64,
        result: Result<String, String>,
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
    PetSheetLoaded {
        sheet: String,
        result: Result<Vec<u8>, String>,
    },
    PetFileRead {
        sheet_id: u64,
        result: Result<ReadPet, String>,
    },
    PetAdded {
        sheet_id: u64,
        result: Result<Pet, String>,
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
    MutationFinished {
        mutation: Mutation,
        message: String,
        tone: Tone,
        close_sheet: Option<u64>,
    },
    SetupRefreshed {
        sheet_id: Option<u64>,
        applied: bool,
        result: Result<SetupSnapshot, String>,
    },
    JobRunFinished {
        repo: String,
        job: String,
        message: String,
        tone: Tone,
        hold_id: Option<u64>,
    },
    JobRunHoldExpired {
        repo: String,
        job: String,
        hold_id: u64,
    },
    UpdateStateChanged(UpdateState),
    UpdateReadyToRelaunch,
}

struct Session {
    id: u64,
    store: Arc<BoardStore>,
    ignores_before_seq: AtomicBool,
}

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
            send_event(&self.tx, self.session_id, event);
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

    fn on_end(&self, _error: Option<ClientError>) {}
}

pub(super) struct SessionCtx {
    session: Arc<Session>,
    tx: SessionTx,
    done_hours: Arc<AtomicU64>,
}

impl SessionCtx {
    pub(super) fn known_pets(&self) -> Vec<Pet> {
        let state = self.session.store.lock();
        state.snapshot.pets.as_ref().map_or_default(|list| list.pets.clone())
    }

    pub(super) fn client(&self) -> &DroverClient {
        self.session.store.client()
    }

    pub(super) fn send(&self, event: BackendEvent) {
        self.tx.send(event);
    }

    fn is_current(&self) -> bool {
        self.tx.is_current()
    }

    fn callbacks(&self) -> ChannelCallbacks {
        ChannelCallbacks { tx: self.tx.clone() }
    }

    fn watch_options(&self) -> impl Fn() -> WatchOptions + Send + Sync + use<> {
        let done_hours = Arc::clone(&self.done_hours);
        move || WatchOptions {
            done_hours: done_hours.load(Ordering::SeqCst),
            events_limit: DEFAULT_EVENTS_LIMIT,
        }
    }

    async fn refresh(&self) {
        let (store, callbacks) = (&self.session.store, self.callbacks());
        let refreshed = store.refresh(self.watch_options(), || self.is_current(), &callbacks);
        refreshed.await.ok();
    }

    pub(super) async fn apply(&self, action: ReducerAction) {
        let (store, callbacks) = (&self.session.store, self.callbacks());
        let updated = store.update(&callbacks, |guard| {
            let current = self.is_current();
            if current {
                store.supersede_refreshes();
                let _ = guard.reduce(action);
            }
            (current, ())
        });
        updated.await;
    }

    pub(super) async fn report(&self, event: BackendEvent, succeeded: bool) {
        self.send(event);
        if succeeded {
            self.refresh().await;
        }
    }

    pub(super) async fn finish(&self, mutation: Mutation, close_sheet: Option<u64>, outcome: Result<String, String>) {
        let succeeded = outcome.is_ok();
        let tone = if succeeded { Tone::Ok } else { Tone::Bad };
        let (Ok(message) | Err(message)) = outcome;
        let event = BackendEvent::MutationFinished {
            mutation,
            message,
            tone,
            close_sheet: close_sheet.filter(|_| succeeded),
        };
        self.report(event, succeeded).await;
    }
}

fn failure(verb: &str) -> impl Fn(ClientError) -> String {
    move |err| format!("{verb} failed: {err}")
}

pub(super) fn reason(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn build_session(id: u64, client: DroverClient, cache: Option<&SnapshotCache>) -> (Arc<Session>, BoardState) {
    let store = BoardStore::open(client, cache.cloned());
    let board = store.lock().clone();
    let session = Arc::new(Session {
        id,
        store,
        ignores_before_seq: AtomicBool::new(false),
    });
    (session, board)
}

pub(crate) struct DesktopBackend {
    runtime: Runtime,
    session: Mutex<Arc<Session>>,
    active_session: Arc<AtomicU64>,
    cache: Option<SnapshotCache>,
    done_hours: Arc<AtomicU64>,
    next_job_run_id: AtomicU64,
    job_run_hold_timeout_ms: AtomicU64,
    older_events_turn: Arc<AtomicU64>,
    update_installing: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<SessionEvent>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<SessionEvent>>>,
    watch_handle: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopBackend {
    pub(crate) fn connect(config: ClientConfig, cache_path: Option<PathBuf>, done_hours: u64) -> Result<Self, String> {
        let client = DroverClient::new(config).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("failed to start async runtime: {e}"))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let cache = cache_path.map(SnapshotCache::new);
        let initial_id = 1;
        let (session, board) = build_session(initial_id, client, cache.as_ref());
        if board.stale {
            send_event(&tx, initial_id, BackendEvent::BoardUpdated(Box::new(board)));
        }
        let hold_ms = u64::try_from(JOB_RUN_HOLD_TIMEOUT.as_millis()).unwrap_or(15_000);
        let backend = Self {
            runtime,
            session: Mutex::new(session),
            active_session: Arc::new(AtomicU64::new(initial_id)),
            cache,
            done_hours: Arc::new(AtomicU64::new(normalize_done_hours(done_hours))),
            next_job_run_id: AtomicU64::new(0),
            job_run_hold_timeout_ms: AtomicU64::new(hold_ms),
            older_events_turn: Arc::default(),
            update_installing: Arc::new(AtomicBool::new(false)),
            tx,
            rx: Mutex::new(Some(rx)),
            watch_handle: Mutex::new(None),
        };
        backend.start_sync();
        Ok(backend)
    }

    pub(crate) fn session_id(&self) -> u64 {
        self.active_session.load(Ordering::SeqCst)
    }

    pub(crate) fn take_event_receiver(&self) -> Option<mpsc::UnboundedReceiver<SessionEvent>> {
        lock_unpoisoned(&self.rx).take()
    }

    pub(crate) fn set_done_hours(&self, hours: u64) {
        self.done_hours.store(normalize_done_hours(hours), Ordering::SeqCst);
        self.refresh();
    }

    pub(crate) fn reconnect(&self, config: ClientConfig) -> Result<u64, String> {
        let next_client = DroverClient::new(config).map_err(|e| e.to_string())?;
        let next_id = self.active_session.fetch_add(1, Ordering::SeqCst) + 1;
        let (next_session, board) = build_session(next_id, next_client, self.cache.as_ref());
        *lock_unpoisoned(&self.session) = next_session;
        send_event(&self.tx, next_id, BackendEvent::BoardUpdated(Box::new(board)));
        self.start_sync();
        Ok(next_id)
    }

    pub(crate) fn refresh(&self) {
        self.spawn_ctx(|ctx| async move {
            ctx.refresh().await;
            ctx.send(BackendEvent::RefreshDone);
        });
    }

    pub(crate) fn follow_events(&self, ui: &mut UiState, near_end: bool) -> bool {
        let changed = ui.sync_events_scope();
        if changed {
            self.cancel_older_events();
        }
        let wanted = ui.prefs.tab == Tab::Events && ui.wants_older_events(near_end && !changed);
        (wanted && self.request_older_events(ui)) || changed
    }

    pub(crate) fn request_older_events(&self, ui: &mut UiState) -> bool {
        ui.sync_events_scope();
        let Some(before) = ui.oldest_events_seq().filter(|seq| ui.begin_load_older_events(*seq)) else {
            return false;
        };
        self.load_older_events(
            ui.event_scope(),
            before,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.effective_events_fallback_limit(),
        );
        true
    }

    pub(crate) fn load_older_events(
        &self,
        scope: EventScope,
        before_seq: i64,
        max_paginated_events: usize,
        history_gen: u64,
        fallback_limit: usize,
    ) {
        let turn = self.cancel_older_events();
        let turns = Arc::clone(&self.older_events_turn);
        self.spawn_ctx(move |ctx| async move {
            let wanted = || ctx.is_current() && turns.load(Ordering::SeqCst) == turn;
            if scope.is_search() {
                tokio::time::sleep(Duration::from_millis(SEARCH_PAUSE_MS)).await;
            }
            let fetched = fetch_older_events(&ctx.session, &scope, before_seq, fallback_limit, &wanted).await;
            let Some(fetched) = fetched.filter(|_| wanted()) else {
                return;
            };
            let resp = apply_fetched_older_events(&ctx, scope, before_seq, history_gen, max_paginated_events, fetched);
            ctx.send(BackendEvent::OlderEventsLoaded(resp.await));
        });
    }

    pub(crate) fn cancel_older_events(&self) -> u64 {
        self.older_events_turn.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    pub(crate) fn answer_ask(&self, ask_id: String, choice: String, actor: String) {
        self.spawn_ctx(move |ctx| async move {
            let answered = ctx.client().answer_ask(&ask_id, &choice, Some(&actor)).await;
            let result = match answered {
                Ok(answered) => {
                    ctx.apply(ReducerAction::AskAnswered(answered)).await;
                    Ok(())
                }
                Err(err) => Err(failure("answer")(err)),
            };
            let ok = result.is_ok();
            ctx.report(BackendEvent::AskAnswerFinished { ask_id, result }, ok).await;
        });
    }

    pub(crate) fn queue_add(&self, repo: String, issue: u64, actor: String, close_sheet: Option<u64>) {
        self.enqueue(QueueAddRequest::backlog(repo, issue, actor, false), close_sheet);
    }

    pub(crate) fn mark_ready(&self, repo: String, number: u64) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().mark_pr_ready(&repo, number).await;
            let result = result.map(drop).map_err(reason);
            if result.is_ok() {
                ctx.refresh().await;
            }
            ctx.send(BackendEvent::ReadyFinished { repo, number, result });
        });
    }

    pub(crate) fn enqueue(&self, req: QueueAddRequest, close_sheet: Option<u64>) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().queue_add(&req).await.map_err(failure("enqueue"));
            let ok = result.is_ok();
            let (repo, issue) = (req.repo, req.issue);
            let event = BackendEvent::QueueAddFinished {
                result: result.map(|_| format!("queued {repo}#{issue}")),
                repo,
                issue,
                close_sheet,
            };
            ctx.report(event, ok).await;
        });
    }

    pub(crate) fn queue_move_top(&self, repo: String, issue: u64, actor: String, close_sheet: Option<u64>) {
        let session = self.session_ctx().session;
        let order = session.store.lock().move_to_top_order(&repo, issue);
        self.issue_action(repo, issue, close_sheet, move |ctx, repo| async move {
            if order.is_empty() {
                return Err(format!("reorder failed: {repo}#{issue} is not actively queued"));
            }
            let sent = ctx.client().queue_reorder(&repo, &order, Some(&actor)).await;
            sent.map_err(failure("reorder"))?;
            let message = format!("moved {repo}#{issue} to top");
            ctx.apply(ReducerAction::QueueReordered { repo, order }).await;
            Ok(message)
        });
    }

    pub(crate) fn queue_set_parked(
        &self,
        repo: String,
        issue: u64,
        parked: bool,
        actor: String,
        close_sheet: Option<u64>,
    ) {
        self.issue_action(repo, issue, close_sheet, move |ctx, repo| async move {
            let sent = ctx.client().queue_set_parked(&repo, issue, parked, Some(&actor)).await;
            sent.map_err(failure("park"))?;
            let message = format!("{} {repo}#{issue}", if parked { "parked" } else { "unparked" });
            ctx.apply(ReducerAction::QueueItemParked { repo, issue, parked }).await;
            Ok(message)
        });
    }

    pub(crate) fn queue_set_blockers(
        &self,
        repo: String,
        issue: u64,
        blockers: Vec<u64>,
        actor: String,
        close_sheet: Option<u64>,
    ) {
        self.issue_action(repo, issue, close_sheet, move |ctx, repo| async move {
            let sent = ctx
                .client()
                .queue_set_blockers(&repo, issue, &blockers, Some(&actor))
                .await;
            sent.map_err(failure("set blockers"))?;
            Ok(format!("updated blockers for {repo}#{issue}"))
        });
    }

    pub(crate) fn queue_remove(&self, repo: String, issue: u64, close_sheet: Option<u64>) {
        self.issue_action(repo, issue, close_sheet, move |ctx, repo| async move {
            let sent = ctx.client().queue_remove(&repo, issue).await;
            sent.map_err(failure("remove"))?;
            let message = format!("removed {repo}#{issue} from queue");
            ctx.apply(ReducerAction::QueueItemRemoved { repo, issue }).await;
            Ok(message)
        });
    }

    pub(crate) fn set_repo_paused(&self, repo: String, paused: bool, actor: String) {
        self.spawn_ctx(move |ctx| async move {
            let outcome = match ctx.client().set_repo_paused(&repo, paused, Some(&actor)).await {
                Ok(updated) => {
                    ctx.apply(ReducerAction::RepoPauseUpdated(updated)).await;
                    Ok(format!("{} {repo}", if paused { "paused" } else { "resumed" }))
                }
                Err(err) => Err(failure("pause/resume")(err)),
            };
            ctx.finish(Mutation::RepoPause, None, outcome).await;
        });
    }

    pub(crate) fn drive(&self, repo: Option<String>) {
        self.spawn_ctx(move |ctx| async move {
            let reports = ctx.client().drive(repo.as_deref()).await;
            let outcome = reports.map_err(failure("drive")).map(|reports| {
                let actions: usize = reports.iter().map(|r| r.actions.len()).sum();
                format!("drive tick done ({actions} actions)")
            });
            ctx.finish(Mutation::Drive, None, outcome).await;
        });
    }

    pub(crate) fn create_issue(&self, repo: String, req: IssueCreateRequest, sheet_id: Option<u64>) {
        self.spawn_ctx(move |ctx| async move {
            let created = ctx.client().create_issue(&repo, &req).await;
            let result = created
                .map(|created| format!("created {repo}#{}", created.number))
                .map_err(failure("create issue"));
            let ok = result.is_ok();
            ctx.report(BackendEvent::IssueCreateFinished { sheet_id, result }, ok)
                .await;
        });
    }

    pub(crate) fn load_lane_tail(&self, sheet_id: u64, name: String, lines: usize) {
        self.spawn_ctx(move |ctx| async move {
            let tail = ctx.client().lane_tail(&name, Some(lines)).await;
            let result = tail.map(|res| res.tail).map_err(reason);
            ctx.send(BackendEvent::LaneTailLoaded { sheet_id, name, result });
        });
    }

    pub(crate) fn lane_control(&self, run: RunBinding, kill: bool, actor: String, close_sheet: Option<u64>) {
        self.spawn_ctx(move |ctx| async move {
            let sent = ctx.client().lane_control_bound(&run, kill, Some(&actor)).await;
            let verb = if kill { "killed" } else { "stopped" };
            let outcome = sent.map(|_| format!("{verb} lane {}", run.name));
            let outcome = outcome.map_err(failure("lane control"));
            ctx.finish(Mutation::Lane(run.name), close_sheet, outcome).await;
        });
    }

    pub(crate) fn load_backlog(&self, sheet_id: u64, repo: String) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().repo_issues(&repo).await.map_err(reason);
            ctx.send(BackendEvent::BacklogLoaded { sheet_id, repo, result });
        });
    }

    pub(crate) fn load_event_pr(&self, sheet_id: u64, seq: i64, repo: String, number: u64) {
        self.spawn_ctx(move |ctx| async move {
            let prs = ctx.client().repo_prs(&repo, false).await;
            let result = prs
                .map(|list| list.into_iter().find(|pr| pr.number == number))
                .map_err(reason);
            ctx.send(BackendEvent::EventPrLoaded { sheet_id, seq, result });
        });
    }

    pub(crate) fn load_issue_diff(&self, sheet_id: u64, repo: String, number: u64) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().pr_diff(&repo, number).await;
            let result = result.map(|d| d.diff).map_err(reason);
            ctx.send(BackendEvent::IssueDiffLoaded {
                sheet_id,
                number,
                result,
            });
        });
    }

    pub(crate) fn load_event_diff(&self, sheet_id: u64, seq: i64, repo: String, number: u64) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().pr_diff(&repo, number).await;
            let result = result.map(|d| d.diff).map_err(reason);
            ctx.send(BackendEvent::EventDiffLoaded { sheet_id, seq, result });
        });
    }

    pub(crate) fn load_issue_events(&self, sheet_id: u64, repo: String, issue: u64) {
        self.spawn_ctx(move |ctx| async move {
            let (events, error) = fetch_issue_events(&ctx, &repo, issue).await;
            ctx.send(BackendEvent::IssueEventsLoaded {
                sheet_id,
                repo,
                issue,
                events,
                error,
            });
        });
    }

    pub(crate) fn load_ask_image(&self, lightbox_id: u64, ask_id: String, image_name: String) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().ask_image(&ask_id, &image_name).await.map_err(reason);
            ctx.send(BackendEvent::AskImageLoaded {
                lightbox_id,
                ask_id,
                image_name,
                result,
            });
        });
    }

    pub(crate) fn load_pet_sheet(&self, sheet: String) {
        self.spawn_ctx(move |ctx| async move {
            let result = ctx.client().pet_sheet(&sheet).await.map_err(reason);
            ctx.send(BackendEvent::PetSheetLoaded { sheet, result });
        });
    }

    pub(crate) fn refresh_setup(&self, sheet_id: Option<u64>) {
        self.spawn_ctx(move |ctx| async move {
            let (store, callbacks) = (&ctx.session.store, ctx.callbacks());
            let setup_seq = store.setup_clock.begin();
            let result = ctx.client().setup(None).await.map_err(reason);
            let mut applied = false;
            if let Ok(snap) = &result {
                let setup = snap.clone();
                let updated = store.update(&callbacks, |guard| {
                    let commit = ctx.is_current() && store.setup_clock.try_commit(setup_seq);
                    if commit {
                        guard.snapshot.setup = Some(setup);
                        guard.snapshot.setup_error = None;
                    }
                    (commit, commit)
                });
                applied = updated.await;
            }
            ctx.send(BackendEvent::SetupRefreshed {
                sheet_id,
                applied,
                result,
            });
        });
    }

    pub(crate) fn run_fleet_op(&self, op_id: String, label: String, repo: Option<String>) {
        self.spawn_ctx(move |ctx| async move {
            let req = OpsRepoRequest { repo, force: None };
            let report = match op_id.as_str() {
                "housekeep" => ctx.client().ops_housekeep().await,
                "mirror" => ctx.client().ops_mirror_sync(&req).await,
                "watch" => ctx.client().ops_mirror_watch(&req).await,
                "run-due" => ctx.client().ops_jobs_run(&req).await,
                unknown => {
                    let message = format!("unknown fleet op: {unknown}");
                    return ctx.finish(Mutation::FleetOp(op_id), None, Err(message)).await;
                }
            };
            let outcome = report.map(|val| ops_summary(&label, &val)).map_err(failure(&label));
            ctx.finish(Mutation::FleetOp(op_id), None, outcome).await;
        });
    }

    pub(crate) fn run_job(&self, repo: String, job: String) {
        let hold = self.next_job_run_id.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let hold_timeout = Duration::from_millis(self.job_run_hold_timeout_ms.load(Ordering::SeqCst));
        self.spawn_ctx(move |ctx| async move {
            let (message, tone, hold_id) = match ctx.client().job_run(&repo, &job, true).await {
                Ok(_) => (format!("started {repo}/{job}"), Tone::Ok, Some(hold)),
                Err(ClientError::Http { status: 409, .. }) => {
                    (format!("{repo}/{job} is already running"), Tone::Muted, Some(hold))
                }
                Err(err) => (format!("run {repo}/{job} failed: {err}"), Tone::Bad, None),
            };
            ctx.send(BackendEvent::JobRunFinished {
                repo: repo.clone(),
                job: job.clone(),
                message,
                tone,
                hold_id,
            });
            if let Some(hold_id) = hold_id {
                let tx = ctx.tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(hold_timeout).await;
                    tx.send(BackendEvent::JobRunHoldExpired { repo, job, hold_id });
                });
                ctx.refresh().await;
            }
        });
    }

    pub(crate) fn check_for_updates(&self, silent: bool) {
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let outcome = check_for_update(&UpdaterConfig::production()).await;
            if let Some(state) = map_check_outcome(outcome, silent) {
                send_event(&tx, 0, BackendEvent::UpdateStateChanged(state));
            }
        });
    }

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
                send_event(&tx, 0, BackendEvent::UpdateStateChanged(UpdateState::Error(err)));
            }
        });
    }

    fn session_ctx(&self) -> SessionCtx {
        let session = Arc::clone(&lock_unpoisoned(&self.session));
        let tx = SessionTx {
            tx: self.tx.clone(),
            active_session: Arc::clone(&self.active_session),
            session_id: session.id,
        };
        SessionCtx {
            session,
            tx,
            done_hours: Arc::clone(&self.done_hours),
        }
    }

    pub(super) fn spawn_ctx<F, Fut>(&self, f: F)
    where
        F: FnOnce(SessionCtx) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(f(self.session_ctx()));
    }

    fn issue_action<F, Fut>(&self, repo: String, issue: u64, close_sheet: Option<u64>, send: F)
    where
        F: FnOnce(Arc<SessionCtx>, String) -> Fut,
        Fut: Future<Output = Result<String, String>> + Send + 'static,
    {
        let ctx = Arc::new(self.session_ctx());
        let request = send(Arc::clone(&ctx), repo.clone());
        self.runtime.spawn(async move {
            let outcome = request.await;
            ctx.finish(Mutation::Issue(repo, issue), close_sheet, outcome).await;
        });
    }

    fn start_sync(&self) {
        let mut handle_guard = lock_unpoisoned(&self.watch_handle);
        if let Some(prev) = handle_guard.take() {
            prev.abort();
        }
        let ctx = self.session_ctx();
        let handle = self.runtime.spawn(async move {
            ctx.refresh().await;
            ctx.send(BackendEvent::RefreshDone);
            ctx.session.store.watch(ctx.watch_options(), &ctx.callbacks()).await;
        });
        *handle_guard = Some(handle);
    }
}

impl Drop for DesktopBackend {
    fn drop(&mut self) {
        if let Some(handle) = lock_unpoisoned(&self.watch_handle).take() {
            handle.abort();
        }
    }
}

fn send_event(tx: &mpsc::UnboundedSender<SessionEvent>, session_id: u64, event: BackendEvent) {
    tx.send(SessionEvent { session_id, event }).ok();
}

async fn run_install_and_relaunch(
    tx: &mpsc::UnboundedSender<SessionEvent>,
    update: &AvailableUpdate,
) -> Result<(), String> {
    let Some(live_app) = running_app_bundle_path() else {
        return Err("in-app updates require running Drover.app; install via Homebrew or download the DMG".to_owned());
    };
    let tag = update.tag.clone();
    let publish = |state| send_event(tx, 0, BackendEvent::UpdateStateChanged(state));
    install_and_relaunch_update(update, &live_app, |stage| {
        let tag = tag.clone();
        publish(UpdateState::Installing { tag, stage });
    })
    .await?;
    publish(UpdateState::Restarting { tag });
    send_event(tx, 0, BackendEvent::UpdateReadyToRelaunch);
    Ok(())
}

struct FetchedOlderPage {
    page: Vec<EventRecord>,
    exhausted: bool,
    fallback_limit: Option<usize>,
}

struct FetchedOlderEvents {
    page: Vec<EventRecord>,
    end: EventsEnd,
    cursor: Option<i64>,
    fallback_limit: Option<usize>,
    failed: Option<String>,
}

fn issue_events_query(repo: &str, before_seq: Option<i64>) -> EventsQuery {
    EventsQuery {
        repo: Some(repo.to_owned()),
        limit: Some(ISSUE_EVENTS_PAGE_LIMIT),
        before_seq,
        kinds: Vec::new(),
    }
}

async fn fetch_older_events(
    session: &Session,
    scope: &EventScope,
    before_seq: i64,
    fallback_limit: usize,
    wanted: &impl Fn() -> bool,
) -> Option<FetchedOlderEvents> {
    let mut load = EventLoad::new(scope.clone(), Some(before_seq), DEFAULT_EVENTS_LIMIT);
    let mut page = Vec::new();
    while let Some(query) = load.request() {
        if !wanted() {
            return None;
        }
        let fetched = match fetch_older_events_page(session, query, fallback_limit).await {
            Ok(fetched) => fetched,
            Err(err) => {
                return Some(FetchedOlderEvents {
                    page,
                    end: EventsEnd::Failed,
                    cursor: load.cursor(),
                    fallback_limit: None,
                    failed: Some(err),
                });
            }
        };
        if fetched.fallback_limit.is_some() {
            page.extend(fetched.page);
            let end = if fetched.exhausted {
                EventsEnd::History
            } else {
                EventsEnd::More
            };
            return Some(FetchedOlderEvents {
                page,
                end,
                cursor: None,
                fallback_limit: fetched.fallback_limit,
                failed: None,
            });
        }
        page.extend(load.accept(fetched.page));
    }
    Some(FetchedOlderEvents {
        page,
        end: load.end().unwrap_or_default(),
        cursor: load.cursor(),
        fallback_limit: None,
        failed: None,
    })
}

async fn fetch_older_events_page(
    session: &Session,
    query: EventsQuery,
    fallback_limit: usize,
) -> Result<FetchedOlderPage, String> {
    let client = session.store.client();
    if let Some(before_seq) = query.before_seq
        && !session.ignores_before_seq.load(Ordering::SeqCst)
    {
        let page = client.events(&query).await.map_err(reason)?;
        let honoured = page_honours_before_seq(&page, before_seq);
        session.ignores_before_seq.fetch_or(!honoured, Ordering::SeqCst);
        if honoured || page.len() < query.limit.unwrap_or_default() {
            return Ok(FetchedOlderPage {
                page,
                exhausted: !honoured,
                fallback_limit: (!honoured).then_some(DEFAULT_EVENTS_LIMIT),
            });
        }
    }
    let (limit, page) = if fallback_limit >= FALLBACK_EVENTS_LIMIT_MAX {
        (FALLBACK_EVENTS_LIMIT_MAX, Vec::new())
    } else {
        let limit = next_fallback_events_limit(fallback_limit);
        let query = EventsQuery {
            limit: Some(limit),
            before_seq: None,
            ..query
        };
        (limit, client.events(&query).await.map_err(reason)?)
    };
    Ok(FetchedOlderPage {
        exhausted: page.len() < limit || limit >= FALLBACK_EVENTS_LIMIT_MAX,
        page,
        fallback_limit: Some(limit),
    })
}

async fn apply_fetched_older_events(
    ctx: &SessionCtx,
    scope: EventScope,
    before_seq: i64,
    history_gen: u64,
    max_paginated_events: usize,
    fetched: FetchedOlderEvents,
) -> OlderEventsResponse {
    let ended = fetched.end == EventsEnd::History;
    let failed_empty = fetched.failed.is_some() && fetched.page.is_empty();
    let (stale, exhausted, cap_reached) = if failed_empty || !scope.is_everything() {
        let stale = ctx.session.store.lock().events_history_gen != history_gen;
        (stale, ended && !stale, false)
    } else {
        let callbacks = ctx.callbacks();
        let page_applied = ctx.session.store.update(&callbacks, |guard| {
            let oldest = guard.snapshot.events.iter().map(|ev| ev.seq).min();
            let moved = oldest.is_some_and(|oldest| match fetched.fallback_limit {
                Some(_) => fetched
                    .page
                    .iter()
                    .map(|ev| ev.seq)
                    .max()
                    .is_some_and(|max| max.saturating_add(1) < oldest),
                None => oldest > before_seq,
            });
            if moved || guard.events_history_gen != history_gen {
                return (false, None);
            }
            let outcome = guard.apply_older_events_page(&fetched.page, max_paginated_events);
            (outcome.changed, Some(outcome))
        });
        let outcome = page_applied.await;
        outcome.map_or((true, false, false), |o| (false, o.exhausted || ended, o.cap_reached))
    };
    OlderEventsResponse {
        scope,
        before_seq,
        history_gen,
        stale,
        exhausted,
        cap_reached,
        next_fallback_limit: fetched.fallback_limit,
        cursor: fetched.cursor,
        reached: match fetched.end {
            EventsEnd::PageLimit { reached } => Some(reached),
            _ => None,
        },
        page: fetched.page,
        failed: fetched.failed,
    }
}

fn is_issue_history_event(ev: &EventRecord) -> bool {
    let kind = ev.kind.as_str();
    kind.starts_with("check") || kind.starts_with("gate") || is_verdict_event_kind(kind)
}

async fn fetch_issue_events(ctx: &SessionCtx, repo: &str, issue: u64) -> (Vec<EventRecord>, Option<String>) {
    let mut seen = std::collections::HashSet::new();
    let mut matches = Vec::new();
    let mut before_seq: Option<i64> = None;
    for _ in 0..ISSUE_EVENTS_MAX_PAGES {
        if !ctx.is_current() {
            break;
        }
        let query = issue_events_query(repo, before_seq);
        let page = match ctx.client().events(&query).await {
            Ok(page) => page,
            Err(err) if matches.is_empty() => return (matches, Some(err.to_string())),
            Err(err) => return (matches, Some(format!("older history incomplete: {err}"))),
        };
        if before_seq.is_some_and(|prev| !page_honours_before_seq(&page, prev)) {
            break;
        }
        let full = page.len() >= ISSUE_EVENTS_PAGE_LIMIT;
        before_seq = page.iter().map(|ev| ev.seq).min();
        matches.extend(page.into_iter().filter(|ev| {
            ev.repo == repo && ev.issue == Some(issue) && is_issue_history_event(ev) && seen.insert(ev.seq)
        }));
        if !full {
            break;
        }
    }
    (matches, None)
}

#[cfg(test)]
impl DesktopBackend {
    pub(crate) fn set_job_run_hold_timeout(&self, timeout: Duration) {
        let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.job_run_hold_timeout_ms.store(ms, Ordering::SeqCst);
    }
}

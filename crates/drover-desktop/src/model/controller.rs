//! Pure-Rust desktop UI controller state managing tabs, filters, asks, sheets, and lightbox.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use drover_client::{
    BoardState, DEFAULT_EVENTS_LIMIT, EventRecord, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo,
    QueueEntry, RecentDoneItem, RepoStatus, SetupSnapshot, merge_events,
};

use crate::model::config::{LaunchOverrides, OriginToken, Prefs, SceneLight, Tab, normalize_done_hours};
use crate::model::fmt::board::{EventFilter, IssueSheetActions, issue_sheet_actions, pick_queue_entry};
use crate::model::fmt::ops::{SetupFilter, effective_job_status, has_live_job_lane, saved_job_status};
use crate::model::fmt::{Tone, now_unix_secs, parse_labels, resolve_ask_text_reply};
use crate::model::scene::{SceneRepoMode, SceneRepoModePill, ordered_scene_repos, scene_repo_mode_pill};
use crate::model::theme::Palette;
use crate::model::updater::UpdateState;

/// Bounded hold window retaining an optimistic job-run lock after `POST /run` succeeds (or 409s)
/// while waiting for the server to report a live lane or completed run (matches web `JOB_RUN_HOLD_MS`).
pub(crate) const JOB_RUN_HOLD_TIMEOUT: Duration = Duration::from_secs(15);

/// Duration for which a snoozed ask card stays hidden (15 minutes).
pub(crate) const ASK_SNOOZE_SECS: i64 = 900;

/// Identifies which editable text field currently owns keyboard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InputTarget {
    Search,
    BacklogSearch,
    AskReply(String),
    IssueBlockers,
    NewIssueTitle,
    NewIssueLabels,
    NewIssueBody,
    SettingsUrl,
    SettingsToken,
    SettingsActor,
}

impl InputTarget {
    /// True if Enter inserts a newline instead of submitting.
    #[must_use]
    pub(crate) const fn is_multiline(&self) -> bool {
        matches!(self, Self::NewIssueBody)
    }
}

/// Active filter mode on the Queue tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum QueueFilter {
    #[default]
    All,
    Queued,
    Paused,
}

/// Ephemeral feedback banner displayed at the top of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToastBanner {
    pub message: String,
    pub tone: Tone,
}

/// Issue Detail sheet state (queue entry, open issue, or recently merged item).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IssueSheetState {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub stage: Option<IssueStage>,
    pub labels: Vec<String>,
    pub paused: bool,
    pub merge_sha: Option<String>,
    pub merged_at: Option<i64>,
    pub blockers_input: String,
    pub blockers_open: bool,
    pub extra_events: Vec<EventRecord>,
    pub extra_events_error: Option<String>,
}

/// New Issue modal form state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewIssueState {
    pub repo: String,
    pub title: String,
    pub labels: String,
    pub body: String,
    pub enqueue: bool,
    pub submitting: bool,
}

/// Backlog drawer state (`GET /api/v1/repos/{repo}/issues`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BacklogSheetState {
    pub repo: String,
    pub search: String,
    pub loading: bool,
    pub error: Option<String>,
    pub issues: Vec<HostIssue>,
    pub enqueuing: HashSet<u64>,
    pub queued_now: HashSet<u64>,
}

/// Structured Events drawer state (`#56`: PR summary, inline diff viewer, collapsed raw JSON).
#[allow(
    clippy::struct_excessive_bools,
    reason = "tracks independent async load and disclosure states for PR, diff, and raw JSON"
)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EventSheetState {
    pub event: EventRecord,
    pub pr_loading: bool,
    pub pr: Option<HostPr>,
    pub pr_error: Option<String>,
    pub diff_expanded: bool,
    pub diff_loading: bool,
    pub diff: Option<String>,
    pub diff_error: Option<String>,
    pub raw_json_expanded: bool,
}

/// Lane detail & live log tail sheet state (`#48`: stop / 2-step kill confirmation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneTailState {
    pub name: String,
    pub loading: bool,
    pub tail: Option<String>,
    pub error: Option<String>,
    pub kill_confirm: bool,
}

/// Settings modal state (`#47`: connection, limits/setup entries, collapsible 16 schemes, 5 packs).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SettingsSheetState {
    pub url: String,
    pub token: String,
    pub clear_token: bool,
    pub actor: String,
    pub schemes_expanded: bool,
    pub error: Option<String>,
}

impl std::fmt::Debug for SettingsSheetState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsSheetState")
            .field("url", &self.url)
            .field("token", &(!self.token.is_empty()).then_some("[REDACTED]"))
            .field("clear_token", &self.clear_token)
            .field("actor", &self.actor)
            .field("schemes_expanded", &self.schemes_expanded)
            .field("error", &self.error)
            .finish()
    }
}

/// Resolved connection parameters prepared from the active Settings sheet.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SettingsSubmission {
    pub url: String,
    pub actor: String,
    pub credential: Option<OriginToken>,
}

impl SettingsSubmission {
    /// Returns the bearer token only if bound to [`Self::url`]'s origin.
    #[must_use]
    pub(crate) fn bearer_token(&self) -> Option<&str> {
        self.credential.as_ref().and_then(|c| c.for_url(&self.url))
    }
}

impl std::fmt::Debug for SettingsSubmission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsSubmission")
            .field("url", &self.url)
            .field("actor", &self.actor)
            .field("credential", &self.credential)
            .finish()
    }
}

/// Active modal/drawer sheet displayed over the board.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ActiveSheet {
    Issue(IssueSheetState),
    NewIssue(NewIssueState),
    Backlog(BacklogSheetState),
    Fleets,
    Limits { signed_out_expanded: HashSet<String> },
    Setup { filter: SetupFilter, busy: bool },
    Event(Box<EventSheetState>),
    LaneTail(LaneTailState),
    JobDetail { repo: String, job: String },
    Settings(SettingsSheetState),
}

/// Image lightbox viewer for Ask mockup attachments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LightboxState {
    pub ask_id: String,
    pub images: Vec<String>,
    pub index: usize,
    pub loaded: HashMap<String, Vec<u8>>,
    pub loading: bool,
    pub error: Option<String>,
}

impl LightboxState {
    /// Name of the currently displayed image attachment.
    #[must_use]
    pub(crate) fn current_image(&self) -> Option<&str> {
        self.images.get(self.index).map(String::as_str)
    }

    /// Moves to the next image, wrapping around.
    pub(crate) fn step(&mut self, delta: isize) {
        self.index = wrap_lightbox_index(self.index, self.images.len(), delta);
    }

    /// Applies an async image load result, caching any fetched bytes for this ask and updating
    /// `loading`/`error` only when `image_name` matches the currently displayed image.
    pub(crate) fn on_image_loaded(&mut self, ask_id: &str, image_name: &str, result: Result<Vec<u8>, String>) {
        if self.ask_id != ask_id {
            return;
        }
        let is_current = self.current_image() == Some(image_name);
        match result {
            Ok(bytes) => {
                self.loaded.insert(image_name.to_owned(), bytes);
                if is_current {
                    self.loading = false;
                    self.error = None;
                }
            }
            Err(err) => {
                if is_current {
                    self.loading = false;
                    self.error = Some(err);
                }
            }
        }
    }
}

const fn wrap_lightbox_index(index: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return index;
    }
    if delta < 0 {
        if index == 0 { len - 1 } else { index - 1 }
    } else if index + 1 == len {
        0
    } else {
        (index + 1) % len
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_lightbox_step_wraps_safely() {
        let len: usize = kani::any();
        let init_idx: usize = kani::any();
        let delta: isize = kani::any();
        if len == 0 {
            kani::assume(init_idx == 0);
            assert_eq!(wrap_lightbox_index(init_idx, 0, delta), 0);
        } else {
            kani::assume(init_idx < len);
            let next = wrap_lightbox_index(init_idx, len, delta);
            assert!(next < len);
            let back = wrap_lightbox_index(next, len, if delta < 0 { 1 } else { -1 });
            assert_eq!(back, init_idx);
        }
    }
}

/// Tracks an accepted or in-flight single-job run until execution is confirmed, completion is observed,
/// or the bounded hold timeout expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingJobRun {
    pub repo: String,
    pub job: String,
    pub in_flight: bool,
    pub prev_last_run_at: i64,
    pub hold_id: Option<u64>,
    pub expires_at: Option<Instant>,
}

/// Complete client-side UI state for `drover-desktop`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "tracks independent async loading, drive-in-flight, and event pagination flags"
)]
#[derive(Debug, Clone)]
pub(crate) struct UiState {
    pub board: BoardState,
    pub session_id: u64,
    pub prefs: Prefs,
    pub overrides: LaunchOverrides,
    pub credential: Option<OriginToken>,
    pub queue_filter: QueueFilter,
    pub repo_filter: String,
    pub search: String,
    pub issue_limit: usize,
    pub event_filter: EventFilter,
    pub scene_repo_idx: usize,
    pub scene_repo_mode: SceneRepoMode,
    pub snoozed_asks: HashMap<String, i64>,
    pub ask_drafts: HashMap<String, String>,
    pub ask_feedback_open: HashSet<String>,
    pub ask_submitting: HashSet<String>,
    pub epic_collapsed: HashSet<String>,
    pub job_running: HashSet<String>,
    pub job_run_pending: HashMap<String, PendingJobRun>,
    pub job_run_hold_timeout: Duration,
    pub ops_busy: HashSet<String>,
    pub enqueuing_issues: HashSet<String>,
    pub queue_actions_busy: HashSet<String>,
    pub lane_actions_busy: HashSet<String>,
    pub drive_busy: bool,
    pub loading: bool,
    pub events_loading_before: Option<i64>,
    pub events_exhausted: bool,
    pub events_cap_reached: bool,
    /// Widest fallback `limit` queried for the active event filter when an older server ignores `before_seq`.
    pub events_fallback_limit: usize,
    /// Widest fallback `limit` queried for all-repos events (`board.snapshot.events`), retained across
    /// repo-filter switches until history is replaced or the client reconnects.
    all_repos_events_fallback_limit: usize,
    /// Older events loaded while `repo_filter` is non-empty, kept separate from the all-repos
    /// `board.snapshot.events` so filtered pagination never leaves cross-repo holes.
    pub repo_older_events: Vec<EventRecord>,
    pub toast: Option<ToastBanner>,
    pub sheet: Option<ActiveSheet>,
    pub sheet_id: u64,
    pub lightbox: Option<LightboxState>,
    pub lightbox_id: u64,
    pub active_input: Option<InputTarget>,
    pub update: UpdateState,
}

/// Payload returned by [`crate::model::backend::DesktopBackend::load_older_events`].
#[derive(Debug)]
pub(crate) struct OlderEventsResponse {
    pub repo: Option<String>,
    pub before_seq: i64,
    pub history_gen: u64,
    pub stale: bool,
    pub exhausted: bool,
    pub cap_reached: bool,
    pub next_fallback_limit: Option<usize>,
    pub result: Result<Vec<EventRecord>, String>,
}

impl UiState {
    /// Initializes UI state from persisted preferences and session launch overrides.
    #[must_use]
    pub(crate) fn new(prefs: Prefs, overrides: LaunchOverrides, credential: Option<OriginToken>) -> Self {
        Self {
            board: BoardState::default(),
            session_id: 1,
            prefs,
            overrides,
            credential,
            queue_filter: QueueFilter::All,
            repo_filter: String::new(),
            search: String::new(),
            issue_limit: 80,
            event_filter: EventFilter::All,
            scene_repo_idx: 0,
            scene_repo_mode: SceneRepoMode::Active,
            snoozed_asks: HashMap::new(),
            ask_drafts: HashMap::new(),
            ask_feedback_open: HashSet::new(),
            ask_submitting: HashSet::new(),
            epic_collapsed: HashSet::new(),
            job_running: HashSet::new(),
            job_run_pending: HashMap::new(),
            job_run_hold_timeout: JOB_RUN_HOLD_TIMEOUT,
            ops_busy: HashSet::new(),
            enqueuing_issues: HashSet::new(),
            queue_actions_busy: HashSet::new(),
            lane_actions_busy: HashSet::new(),
            drive_busy: false,
            loading: true,
            events_loading_before: None,
            events_exhausted: false,
            events_cap_reached: false,
            events_fallback_limit: 0,
            all_repos_events_fallback_limit: 0,
            repo_older_events: Vec::new(),
            toast: None,
            sheet: None,
            sheet_id: 0,
            lightbox: None,
            lightbox_id: 0,
            active_input: None,
            update: UpdateState::Idle,
        }
    }

    /// Returns `true` when `session_id` matches the active backend connection.
    #[must_use]
    pub(crate) const fn accepts_session(&self, session_id: u64) -> bool {
        self.session_id == session_id
    }

    /// Effective Drover server URL for the active session.
    #[must_use]
    pub(crate) fn effective_server_url(&self) -> &str {
        self.overrides.server_url.as_deref().unwrap_or(&self.prefs.server_url)
    }

    /// Returns the active session bearer token only if its bound origin matches `url`.
    #[must_use]
    pub(crate) fn token_for_url(&self, url: &str) -> Option<&str> {
        self.credential.as_ref().and_then(|c| c.for_url(url))
    }

    /// Returns the active session bearer token for [`Self::effective_server_url`], if any.
    #[must_use]
    pub(crate) fn active_token(&self) -> Option<&str> {
        self.token_for_url(self.effective_server_url())
    }

    /// Effective actor name sent on write operations.
    #[must_use]
    pub(crate) fn effective_actor(&self) -> &str {
        self.overrides.actor.as_deref().unwrap_or(&self.prefs.actor)
    }

    /// Active colour palette from the chosen colour scheme.
    #[must_use]
    pub(crate) const fn palette(&self) -> Palette {
        self.prefs.scheme.palette()
    }

    /// Clears any active text field focus.
    pub(crate) fn clear_input(&mut self) {
        self.active_input = None;
    }

    /// Focuses `target` only if it belongs to a currently visible, editable control.
    pub(crate) fn focus_input(&mut self, target: InputTarget) -> bool {
        if self.is_input_valid(&target) {
            self.active_input = Some(target);
            true
        } else {
            false
        }
    }

    /// Returns `true` when `ask_id` exists in the current board snapshot and is still open.
    #[must_use]
    pub(crate) fn is_ask_open(&self, ask_id: &str) -> bool {
        self.board
            .snapshot
            .asks
            .iter()
            .any(|ask| ask.id == ask_id && ask.is_open())
    }

    /// Returns `true` if `target` belongs to a currently visible, editable view/sheet.
    #[must_use]
    pub(crate) fn is_input_valid(&self, target: &InputTarget) -> bool {
        if self.lightbox.is_some() {
            return false;
        }
        match target {
            InputTarget::Search => self.sheet.is_none() && !self.prefs.scene_open && self.prefs.tab == Tab::Queue,
            InputTarget::AskReply(ask_id) => {
                self.sheet.is_none()
                    && self.is_ask_open(ask_id)
                    && !self.is_ask_snoozed(ask_id, now_unix_secs())
                    && !self.ask_submitting.contains(ask_id)
            }
            InputTarget::BacklogSearch => matches!(self.sheet, Some(ActiveSheet::Backlog(_))),
            InputTarget::IssueBlockers => match &self.sheet {
                Some(ActiveSheet::Issue(state)) => {
                    state.blockers_open
                        && self.issue_sheet_actions(state).can_queue_act
                        && !self.is_issue_action_busy(&state.repo, state.number)
                }
                _ => false,
            },
            InputTarget::NewIssueTitle | InputTarget::NewIssueLabels | InputTarget::NewIssueBody => {
                matches!(&self.sheet, Some(ActiveSheet::NewIssue(form)) if !form.submitting)
            }
            InputTarget::SettingsUrl | InputTarget::SettingsToken | InputTarget::SettingsActor => {
                matches!(self.sheet, Some(ActiveSheet::Settings(_)))
            }
        }
    }

    /// Clears `active_input` if its owning sheet or view is no longer visible.
    pub(crate) fn prune_stale_input(&mut self) {
        if self
            .active_input
            .as_ref()
            .is_some_and(|target| !self.is_input_valid(target))
        {
            self.active_input = None;
        }
    }

    /// Switches primary tab and exits Scene mode if active.
    pub(crate) fn select_tab(&mut self, tab: Tab) {
        self.prefs.tab = tab;
        self.prefs.scene_open = false;
        self.clear_input();
    }

    /// Toggles Scene mode on or off.
    pub(crate) fn toggle_scene(&mut self) {
        self.prefs.scene_open = !self.prefs.scene_open;
        self.clear_input();
    }

    /// Returns the ordered Scene repositories for the active [`SceneRepoMode`].
    #[must_use]
    pub(crate) fn ordered_scene_repos(&self) -> Vec<&RepoStatus> {
        let repos = self
            .board
            .snapshot
            .status
            .as_ref()
            .map_or(&[][..], |st| st.repos.as_slice());
        let open = self.board.open_asks();
        ordered_scene_repos(repos, &open, self.scene_repo_mode)
    }

    /// Returns the `[active N]` / `[all M]` Scene chrome pill when both active and paused repos exist.
    #[must_use]
    pub(crate) fn scene_repo_mode_pill(&self) -> Option<SceneRepoModePill> {
        let repos = self
            .board
            .snapshot
            .status
            .as_ref()
            .map_or(&[][..], |st| st.repos.as_slice());
        let open = self.board.open_asks();
        scene_repo_mode_pill(repos, &open, self.scene_repo_mode)
    }

    /// Toggles Scene repo filtering between active-only and all repos, preserving the current repo if visible.
    pub(crate) fn toggle_scene_repo_mode(&mut self) {
        let cur_name = {
            let cur = self.ordered_scene_repos();
            cur.get(self.scene_repo_idx % cur.len().max(1)).map(|r| r.name.clone())
        };
        self.scene_repo_mode = self.scene_repo_mode.toggled();
        let next = self.ordered_scene_repos();
        self.scene_repo_idx = cur_name
            .as_deref()
            .and_then(|name| next.iter().position(|r| r.name == name))
            .unwrap_or(0);
    }

    /// Steps the active Scene repo left (`-1`) or right (`+1`).
    pub(crate) fn step_scene_repo(&mut self, delta: isize) {
        let count = self.ordered_scene_repos().len();
        if count == 0 {
            self.scene_repo_idx = 0;
            return;
        }
        let cur = self.scene_repo_idx % count;
        self.scene_repo_idx = if delta < 0 {
            if cur == 0 { count - 1 } else { cur - 1 }
        } else {
            (cur + 1) % count
        };
    }

    /// Updates `done_hours` (`24`, `72`, `168`).
    pub(crate) fn set_done_hours(&mut self, hours: u64) {
        self.prefs.done_hours = normalize_done_hours(hours);
    }

    /// Sets the active repository filter, resetting per-filter event pagination state while preserving
    /// fallback pagination bounds for already-retained events.
    pub(crate) fn set_repo_filter(&mut self, repo: impl AsRef<str>) {
        let next = repo.as_ref();
        if self.repo_filter != next {
            next.clone_into(&mut self.repo_filter);
            self.reset_event_pagination_for_repo_filter();
        }
    }

    /// Clears the active repository filter, resetting per-filter event pagination state if one was active.
    pub(crate) fn clear_repo_filter(&mut self) {
        self.set_repo_filter("");
    }

    /// Toggles `repo` as the active repository filter and returns whether it is now active.
    pub(crate) fn toggle_repo_filter(&mut self, repo: &str) -> bool {
        if self.repo_filter == repo {
            self.clear_repo_filter();
            false
        } else {
            self.set_repo_filter(repo);
            true
        }
    }

    fn reset_event_pagination(&mut self) {
        self.events_exhausted = false;
        self.events_cap_reached = false;
        self.events_loading_before = None;
        self.events_fallback_limit = 0;
        self.all_repos_events_fallback_limit = 0;
        self.repo_older_events.clear();
    }

    fn reset_event_pagination_for_repo_filter(&mut self) {
        self.events_exhausted = false;
        self.events_cap_reached = false;
        self.events_loading_before = None;
        self.repo_older_events.clear();
        self.events_fallback_limit = self.baseline_fallback_limit_for_active_filter();
    }

    fn retained_events_count_for_active_filter(&self) -> usize {
        if self.repo_filter.is_empty() {
            self.board.snapshot.events.len()
        } else {
            self.events_for_active_repo().len()
        }
    }

    fn baseline_fallback_limit_for_active_filter(&self) -> usize {
        let retained = self.retained_events_count_for_active_filter();
        let retained_floor = if retained > DEFAULT_EVENTS_LIMIT { retained } else { 0 };
        if self.repo_filter.is_empty() {
            self.all_repos_events_fallback_limit.max(retained_floor)
        } else {
            retained_floor
        }
    }

    /// Effective fallback `limit` for the active filter on older servers that ignore `before_seq`,
    /// never regressing below the already-retained event count for the active filter.
    #[must_use]
    pub(crate) fn effective_events_fallback_limit(&self) -> usize {
        self.events_fallback_limit
            .max(self.baseline_fallback_limit_for_active_filter())
    }

    /// Applies a reduced [`BoardState`] snapshot from the backend, resetting event pagination state
    /// only when the event history was replaced (for example after a sequence gap), while preserving
    /// in-flight pagination and repo-filtered older pages across normal rolling-window cap trims.
    pub(crate) fn apply_board_update(&mut self, next: BoardState) {
        let prev_bounds = event_seq_bounds(&self.board.snapshot.events);
        let next_bounds = event_seq_bounds(&next.snapshot.events);
        let gen_changed = next.events_history_gen != self.board.events_history_gen;
        let history_replaced = gen_changed
            || match (prev_bounds, next_bounds) {
                (Some((_, prev_max)), Some((next_min, next_max))) => {
                    next_min > prev_max.saturating_add(1) || next_max < prev_max
                }
                (Some(_), None) | (None, Some(_)) => true,
                (None, None) => false,
            };
        if history_replaced {
            self.reset_event_pagination();
        } else if let (Some((prev_min, _)), Some((next_min, _))) = (prev_bounds, next_bounds)
            && next_min > prev_min
        {
            self.on_live_events_trimmed(&next, next_min);
        }
        self.board = next;
        if let Some(ActiveSheet::NewIssue(form)) = &self.sheet
            && !form.submitting
            && form.repo.is_empty()
            && let Some(repo) = self.default_repo()
            && let Some(ActiveSheet::NewIssue(form)) = &mut self.sheet
        {
            form.repo = repo;
        }
        self.prune_stale_input();
        self.reconcile_job_running();
    }

    fn unfiltered_events_at_ceiling(&self, board: &BoardState) -> bool {
        if self.prefs.max_paginated_events == 0 || board.max_events == 0 {
            return false;
        }
        let ceiling = self.prefs.max_paginated_events.max(board.max_events);
        board.snapshot.events.len() >= ceiling
    }

    fn on_live_events_trimmed(&mut self, next: &BoardState, next_min: i64) {
        if self.repo_filter.is_empty() {
            if self.unfiltered_events_at_ceiling(next) {
                if self.events_cap_reached || self.events_exhausted {
                    self.events_exhausted = true;
                    self.events_cap_reached = true;
                }
            } else {
                self.events_exhausted = false;
                self.events_cap_reached = false;
            }
            return;
        }
        let trimmed: Vec<EventRecord> = self
            .board
            .snapshot
            .events
            .iter()
            .filter(|ev| ev.repo == self.repo_filter && ev.seq < next_min)
            .cloned()
            .collect();
        if trimmed.is_empty() {
            return;
        }
        if !self.repo_older_events.is_empty() || self.events_loading_before.is_some() {
            let mut merged = merge_events(&self.repo_older_events, &trimmed);
            let max_events = self.prefs.max_paginated_events;
            if max_events > 0 && merged.len() > max_events {
                merged.truncate(max_events);
                self.events_exhausted = true;
                self.events_cap_reached = true;
            }
            self.repo_older_events = merged;
        } else {
            self.events_exhausted = false;
            self.events_cap_reached = false;
        }
    }

    /// Currently active repo filter for Events pagination (`None` for all repos).
    #[must_use]
    pub(crate) fn active_events_repo(&self) -> Option<&str> {
        (!self.repo_filter.is_empty()).then_some(self.repo_filter.as_str())
    }

    /// Events visible on the Events tab for the active `repo_filter`, newest first and deduplicated by `seq`.
    #[must_use]
    pub(crate) fn events_for_active_repo(&self) -> Vec<EventRecord> {
        if self.repo_filter.is_empty() {
            return self.board.snapshot.events.clone();
        }
        let live: Vec<EventRecord> = self
            .board
            .snapshot
            .events
            .iter()
            .filter(|ev| ev.repo == self.repo_filter)
            .cloned()
            .collect();
        if self.repo_older_events.is_empty() {
            live
        } else {
            merge_events(&live, &self.repo_older_events)
        }
    }

    /// Oldest sequence cursor for `[load older]` under the current `repo_filter`.
    #[must_use]
    pub(crate) fn oldest_events_seq(&self) -> Option<i64> {
        let board_min = self.board.snapshot.events.iter().map(|e| e.seq).min();
        if self.repo_filter.is_empty() {
            return board_min;
        }
        let repo_min = self.repo_older_events.iter().map(|e| e.seq).min();
        match (board_min, repo_min) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// `true` while an older-events page request is in flight.
    #[must_use]
    pub(crate) const fn is_loading_older_events(&self) -> bool {
        self.events_loading_before.is_some()
    }

    /// Label shown on the Events tab `[load older]` button, distinguishing end-of-history from hitting the retention limit.
    #[must_use]
    pub(crate) fn load_older_label(&self) -> String {
        if self.is_loading_older_events() {
            "loading older…".to_owned()
        } else if self.events_cap_reached {
            let limit = if self.repo_filter.is_empty() {
                self.prefs.max_paginated_events.max(self.board.max_events)
            } else {
                self.prefs.max_paginated_events
            };
            format!("event limit reached ({limit})")
        } else if self.events_exhausted {
            "all older events loaded".to_owned()
        } else {
            "load older".to_owned()
        }
    }

    /// Starts loading an older events page before `before_seq`; returns `false` if already loading or exhausted.
    pub(crate) fn begin_load_older_events(&mut self, before_seq: i64) -> bool {
        if self.events_loading_before.is_some() || self.events_exhausted {
            return false;
        }
        self.events_loading_before = Some(before_seq);
        true
    }

    /// Applies the full backend response of an older-events page fetch, validating history generation,
    /// staleness, active repo filter, and cursor, and updating older-server fallback window state.
    pub(crate) fn apply_older_events_response(&mut self, resp: OlderEventsResponse) {
        if resp.history_gen != self.board.events_history_gen
            || self.active_events_repo() != resp.repo.as_deref()
            || self.events_loading_before != Some(resp.before_seq)
        {
            return;
        }
        self.events_loading_before = None;
        if resp.stale {
            return;
        }
        if let Some(limit) = resp.next_fallback_limit {
            self.events_fallback_limit = self.events_fallback_limit.max(limit);
            if resp.repo.is_none() {
                self.all_repos_events_fallback_limit = self.all_repos_events_fallback_limit.max(limit);
            }
        }
        match resp.result {
            Ok(page) => {
                if let Some(active_repo) = resp.repo.as_deref() {
                    self.apply_repo_older_page(active_repo, page, resp.exhausted);
                } else if page.is_empty() || resp.exhausted || resp.cap_reached {
                    self.events_exhausted = true;
                    self.events_cap_reached = resp.cap_reached;
                }
            }
            Err(err) => self.show_toast(format!("load older failed: {err}"), Tone::Bad),
        }
    }

    fn apply_repo_older_page(&mut self, active_repo: &str, page: Vec<EventRecord>, exhausted: bool) {
        let existing_live: HashSet<i64> = self
            .board
            .snapshot
            .events
            .iter()
            .filter(|ev| ev.repo == active_repo)
            .map(|ev| ev.seq)
            .collect();
        let matching: Vec<EventRecord> = page
            .into_iter()
            .filter(|ev| ev.repo == active_repo && !existing_live.contains(&ev.seq))
            .collect();
        if matching.is_empty() {
            self.events_exhausted = true;
            self.events_cap_reached = false;
            return;
        }
        let mut merged = merge_events(&self.repo_older_events, &matching);
        let max_events = self.prefs.max_paginated_events;
        let hit_ceiling = max_events > 0 && merged.len() >= max_events;
        if max_events > 0 && merged.len() > max_events {
            merged.truncate(max_events);
        }
        let changed = merged != self.repo_older_events;
        self.repo_older_events = merged;
        if hit_ceiling {
            self.events_exhausted = true;
            self.events_cap_reached = true;
        } else if exhausted || !changed {
            self.events_exhausted = true;
            self.events_cap_reached = false;
        }
    }

    /// Resolves connection parameters from the active Settings sheet.
    ///
    /// Preserves the current session's bearer token only when reconnecting to the same server
    /// origin without clearing it; switching to a different origin requires explicit token entry
    /// so credentials are never forwarded across servers.
    #[must_use]
    pub(crate) fn prepare_settings_submission(&self) -> Option<SettingsSubmission> {
        let ActiveSheet::Settings(st) = self.sheet.as_ref()? else {
            return None;
        };
        let url = st.url.trim().to_owned();
        let actor = st.actor.trim().to_owned();
        let entered = st.token.trim();
        let credential = if !entered.is_empty() {
            OriginToken::bind(&url, entered)
        } else if !st.clear_token && drover_client::same_server_origin(self.effective_server_url(), &url) {
            self.credential.as_ref().filter(|c| c.for_url(&url).is_some()).cloned()
        } else {
            None
        };
        Some(SettingsSubmission { url, actor, credential })
    }

    /// Commits a successful Settings reconnect, preserving CLI/env `--actor`/`DROVER_ACTOR` when the actor field is blank.
    pub(crate) fn apply_settings_reconnect(
        &mut self,
        url: String,
        actor: String,
        credential: Option<OriginToken>,
        next_session_id: u64,
    ) {
        self.credential = credential.filter(|c| c.for_url(&url).is_some());
        self.prefs.server_url = url;
        self.overrides.server_url = None;
        if !actor.is_empty() {
            self.prefs.actor = actor;
            self.overrides.actor = None;
        }
        self.on_reconnect(next_session_id);
        self.show_toast("reconnected", Tone::Ok);
    }

    /// Resets transient per-server UI state after switching servers via `reconnect`.
    pub(crate) fn on_reconnect(&mut self, next_session_id: u64) {
        self.session_id = next_session_id;
        self.board = BoardState::default();
        self.loading = true;
        self.queue_filter = QueueFilter::All;
        self.repo_filter.clear();
        self.search.clear();
        self.issue_limit = 80;
        self.event_filter = EventFilter::All;
        self.scene_repo_idx = 0;
        self.epic_collapsed.clear();
        self.reset_event_pagination();
        self.snoozed_asks.clear();
        self.ask_drafts.clear();
        self.ask_feedback_open.clear();
        self.ops_busy.clear();
        self.job_running.clear();
        self.job_run_pending.clear();
        self.ask_submitting.clear();
        self.enqueuing_issues.clear();
        self.queue_actions_busy.clear();
        self.lane_actions_busy.clear();
        self.drive_busy = false;
        self.close_sheet();
        self.lightbox = None;
    }

    /// Marks a drive tick as in flight; returns `false` if one is already running.
    pub(crate) fn begin_drive(&mut self) -> bool {
        if self.drive_busy {
            return false;
        }
        self.drive_busy = true;
        true
    }

    /// Completes an in-flight drive tick and shows feedback.
    pub(crate) fn finish_drive(&mut self, message: impl Into<String>, tone: Tone) {
        self.drive_busy = false;
        self.show_toast(message, tone);
    }

    /// Completes a Setup / Gaps refresh, clearing the busy indicator only for the matching sheet
    /// generation and showing a success toast only when applied.
    pub(crate) fn finish_setup_refresh(
        &mut self,
        sheet_id: Option<u64>,
        applied: bool,
        res: Result<SetupSnapshot, String>,
    ) {
        if (sheet_id.is_none() || self.current_sheet_id() == sheet_id)
            && let Some(ActiveSheet::Setup { busy, .. }) = &mut self.sheet
        {
            *busy = false;
        }
        match res {
            Ok(_) if applied => self.show_toast("setup gaps refreshed", Tone::Ok),
            Ok(_) => {}
            Err(err) => self.show_toast(format!("setup refresh failed: {err}"), Tone::Bad),
        }
    }

    /// Returns `true` if a queue mutation (move to top, park, remove, blockers) for `(repo, issue)` is in flight.
    #[must_use]
    pub(crate) fn is_issue_action_busy(&self, repo: &str, issue: u64) -> bool {
        self.queue_actions_busy.contains(&Self::enqueue_key(repo, issue))
    }

    /// Marks `(repo, issue)` as having an in-flight queue mutation; returns `false` if one is already running.
    pub(crate) fn begin_issue_action(&mut self, repo: &str, issue: u64) -> bool {
        if !self.queue_actions_busy.insert(Self::enqueue_key(repo, issue)) {
            return false;
        }
        if self.active_input == Some(InputTarget::IssueBlockers)
            && matches!(&self.sheet, Some(ActiveSheet::Issue(s)) if s.repo == repo && s.number == issue)
        {
            self.active_input = None;
        }
        true
    }

    /// Completes an in-flight queue mutation for `(repo, issue)` and applies feedback / sheet close.
    pub(crate) fn finish_issue_action(
        &mut self,
        repo: &str,
        issue: u64,
        message: impl Into<String>,
        tone: Tone,
        close_sheet: Option<u64>,
    ) {
        self.queue_actions_busy.remove(&Self::enqueue_key(repo, issue));
        self.apply_mutation_feedback(message, tone, close_sheet);
    }

    /// Returns `true` if a stop/kill lane control request for `name` is in flight.
    #[must_use]
    pub(crate) fn is_lane_action_busy(&self, name: &str) -> bool {
        self.lane_actions_busy.contains(name)
    }

    /// Marks lane `name` as having an in-flight stop/kill request; returns `false` if one is already running.
    pub(crate) fn begin_lane_action(&mut self, name: &str) -> bool {
        self.lane_actions_busy.insert(name.to_owned())
    }

    /// Completes an in-flight lane control request for `name` and applies feedback / sheet close.
    pub(crate) fn finish_lane_action(
        &mut self,
        name: &str,
        message: impl Into<String>,
        tone: Tone,
        close_sheet: Option<u64>,
    ) {
        self.lane_actions_busy.remove(name);
        self.apply_mutation_feedback(message, tone, close_sheet);
    }

    /// Returns `true` if `(repo, job)` is currently running (optimistically or via an active live job lane).
    #[must_use]
    pub(crate) fn is_job_running(&self, repo: &str, job: &str) -> bool {
        let key = format!("{repo}/{job}");
        if self.job_running.contains(&key) {
            return true;
        }
        if let Some(info) = self.find_job(repo, job) {
            return effective_job_status(info, &self.board.snapshot.lanes, &self.job_running).is_running;
        }
        has_live_job_lane(repo, job, None, &self.board.snapshot.lanes)
    }

    /// Marks `(repo, job)` as optimistically running if it is not already running; returns `false` if already running.
    pub(crate) fn begin_job_run(&mut self, repo: &str, job: &str) -> bool {
        if self.is_job_running(repo, job) {
            return false;
        }
        let key = format!("{repo}/{job}");
        let prev_last_run_at = self.find_job(repo, job).and_then(|j| j.last_run_at).unwrap_or(0);
        self.job_running.insert(key.clone());
        self.job_run_pending.insert(
            key,
            PendingJobRun {
                repo: repo.to_owned(),
                job: job.to_owned(),
                in_flight: true,
                prev_last_run_at,
                hold_id: None,
                expires_at: None,
            },
        );
        true
    }

    /// Handles the immediate HTTP outcome of `POST /api/v1/jobs/{repo}/{job}/run`, retaining `(repo, job)`
    /// in the optimistic hold set when `keep_running` is `true` until execution is confirmed by a live lane,
    /// completion is observed, or the bounded hold timeout expires.
    pub(crate) fn finish_job_run(
        &mut self,
        repo: &str,
        job: &str,
        message: impl Into<String>,
        tone: Tone,
        keep_running: bool,
        hold_id: Option<u64>,
    ) {
        let key = format!("{repo}/{job}");
        if keep_running {
            let now = Instant::now();
            let expires_at = now.checked_add(self.job_run_hold_timeout);
            if let Some(entry) = self.job_run_pending.get_mut(&key) {
                entry.in_flight = false;
                entry.hold_id = hold_id;
                entry.expires_at = expires_at;
            } else {
                let prev_last_run_at = self.find_job(repo, job).and_then(|j| j.last_run_at).unwrap_or(0);
                self.job_running.insert(key.clone());
                self.job_run_pending.insert(
                    key,
                    PendingJobRun {
                        repo: repo.to_owned(),
                        job: job.to_owned(),
                        in_flight: false,
                        prev_last_run_at,
                        hold_id,
                        expires_at,
                    },
                );
            }
            self.reconcile_job_running_at(now);
        } else {
            self.clear_job_run_pending(&key);
        }
        self.show_toast(message, tone);
    }

    /// Reconciles pending job-run locks against the current board snapshot and hold deadline.
    pub(crate) fn reconcile_job_running(&mut self) -> bool {
        self.reconcile_job_running_at(Instant::now())
    }

    /// Reconciles pending job-run locks against the current board snapshot at `now`, releasing each
    /// non-in-flight entry only when a live job lane appears, a newer completed `last_run_at` with a
    /// terminal status is observed, or its bounded hold deadline has expired.
    pub(crate) fn reconcile_job_running_at(&mut self, now: Instant) -> bool {
        if self.job_run_pending.is_empty() {
            return false;
        }
        let to_clear: Vec<String> = self
            .job_run_pending
            .iter()
            .filter_map(|(key, entry)| {
                if entry.in_flight {
                    return None;
                }
                let job = self.find_job(&entry.repo, &entry.job);
                let live = has_live_job_lane(
                    &entry.repo,
                    &entry.job,
                    job.and_then(|j| j.active_lane.as_deref()),
                    &self.board.snapshot.lanes,
                );
                let completed_new = job.is_some_and(|j| {
                    j.last_run_at.unwrap_or(0) > entry.prev_last_run_at
                        && saved_job_status(&j.status.trim().to_ascii_lowercase()).is_some()
                });
                let expired = entry.expires_at.is_some_and(|exp| now >= exp);
                (live || completed_new || expired).then(|| key.clone())
            })
            .collect();
        if to_clear.is_empty() {
            return false;
        }
        for key in to_clear {
            self.clear_job_run_pending(&key);
        }
        true
    }

    /// Releases the optimistic hold for `(repo, job)` when its backend hold timer fires for `hold_id`,
    /// ignoring stale timers from superseded runs.
    pub(crate) fn expire_job_run_hold(&mut self, repo: &str, job: &str, hold_id: u64) -> bool {
        let key = format!("{repo}/{job}");
        let matches_hold = self
            .job_run_pending
            .get(&key)
            .is_some_and(|entry| !entry.in_flight && entry.hold_id == Some(hold_id));
        if matches_hold {
            self.clear_job_run_pending(&key);
            true
        } else {
            false
        }
    }

    fn clear_job_run_pending(&mut self, key: &str) {
        self.job_run_pending.remove(key);
        self.job_running.remove(key);
    }

    /// Resolves the outgoing `choice` string for an inline ask reply draft, matching Web's `approvalChoice`
    /// contract for approval asks and trimmed free-text for standard asks.
    pub(crate) fn resolve_ask_text_reply(&self, ask_id: &str) -> Result<Option<String>, &'static str> {
        let draft = self.ask_drafts.get(ask_id).map_or("", String::as_str);
        let ask = self.board.open_asks().into_iter().find(|a| a.id == ask_id);
        resolve_ask_text_reply(ask, draft)
    }

    /// Marks `ask_id` as submitting without clearing its draft; returns `false` if already in flight.
    pub(crate) fn begin_ask_answer(&mut self, ask_id: &str) -> bool {
        if !self.ask_submitting.insert(ask_id.to_owned()) {
            return false;
        }
        if matches!(&self.active_input, Some(InputTarget::AskReply(id)) if id == ask_id) {
            self.active_input = None;
        }
        true
    }

    /// Completes an ask answer request, clearing the draft only on success and preserving it on error.
    pub(crate) fn finish_ask_answer(&mut self, ask_id: &str, result: Result<(), String>) -> bool {
        self.ask_submitting.remove(ask_id);
        match result {
            Ok(()) => {
                self.ask_drafts.remove(ask_id);
                self.ask_feedback_open.remove(ask_id);
                if matches!(&self.active_input, Some(InputTarget::AskReply(id)) if id == ask_id) {
                    self.active_input = None;
                }
                self.show_toast("answered", Tone::Ok);
                true
            }
            Err(err) => {
                self.show_toast(err, Tone::Bad);
                false
            }
        }
    }

    /// Repositories currently configured on the connected server.
    #[must_use]
    pub(crate) fn known_repos(&self) -> &[RepoStatus] {
        self.board
            .snapshot
            .status
            .as_ref()
            .map_or(&[], |st| st.repos.as_slice())
    }

    /// Returns `true` when `repo` is present in the connected server's configured repository list.
    #[must_use]
    pub(crate) fn is_known_repo(&self, repo: &str) -> bool {
        self.known_repos().iter().any(|r| r.name == repo)
    }

    /// Resolves the preferred repository on the connected server: the active `repo_filter` when it
    /// belongs to the current server, otherwise the server's first configured repository.
    #[must_use]
    pub(crate) fn default_repo(&self) -> Option<String> {
        let repos = self.known_repos();
        if !self.repo_filter.is_empty() && repos.iter().any(|r| r.name == self.repo_filter) {
            return Some(self.repo_filter.clone());
        }
        repos.first().map(|r| r.name.clone())
    }

    /// Returns `true` when the New Issue form has a valid configured repository, non-empty title,
    /// and is not already submitting.
    #[must_use]
    pub(crate) fn can_submit_new_issue(&self, form: &NewIssueState) -> bool {
        let repo = form.repo.trim();
        !form.submitting && !repo.is_empty() && self.is_known_repo(repo) && !form.title.trim().is_empty()
    }

    /// Begins submitting the active New Issue form, validating the selected repository against the
    /// connected server and preventing duplicate in-flight submissions.
    pub(crate) fn begin_new_issue_submit(&mut self) -> Option<(String, IssueCreateRequest, u64)> {
        let actor = self.effective_actor().to_owned();
        let sheet_id = self.sheet_id;
        let repo = match &self.sheet {
            Some(ActiveSheet::NewIssue(form)) => {
                if form.submitting || form.title.trim().is_empty() {
                    return None;
                }
                form.repo.trim().to_owned()
            }
            _ => return None,
        };
        if repo.is_empty() || !self.is_known_repo(&repo) {
            self.show_toast("select a configured repository on this server", Tone::Warn);
            return None;
        }
        let Some(ActiveSheet::NewIssue(form)) = &mut self.sheet else {
            return None;
        };
        form.submitting = true;
        let req = IssueCreateRequest {
            title: form.title.trim().to_owned(),
            body: form.body.clone(),
            labels: parse_labels(&form.labels),
            enqueue: form.enqueue,
            actor: Some(actor),
        };
        self.clear_input();
        Some((repo, req, sheet_id))
    }

    /// Completes a New Issue submission, closing the matching sheet on success or re-enabling retry on error.
    pub(crate) fn finish_new_issue_submit(&mut self, sheet_id: Option<u64>, result: Result<String, String>) -> bool {
        match result {
            Ok(msg) => {
                self.apply_mutation_feedback(msg, Tone::Ok, sheet_id);
                true
            }
            Err(err) => {
                if (sheet_id.is_none() || self.current_sheet_id() == sheet_id)
                    && let Some(ActiveSheet::NewIssue(form)) = &mut self.sheet
                {
                    form.submitting = false;
                }
                self.show_toast(err, Tone::Bad);
                false
            }
        }
    }

    fn enqueue_key(repo: &str, issue: u64) -> String {
        format!("{repo}#{issue}")
    }

    /// Returns `true` if a `queue_add` request for `(repo, issue)` is currently in flight.
    #[must_use]
    pub(crate) fn is_issue_enqueuing(&self, repo: &str, issue: u64) -> bool {
        self.enqueuing_issues.contains(&Self::enqueue_key(repo, issue))
    }

    /// Marks `(repo, issue)` as enqueuing to block duplicate clicks; returns `false` if already in flight or present in the queue.
    pub(crate) fn begin_issue_enqueue(&mut self, repo: &str, issue: u64) -> bool {
        if self.find_queue_entry(repo, issue).is_some() {
            return false;
        }
        self.enqueuing_issues.insert(Self::enqueue_key(repo, issue))
    }

    /// Marks `issue` as enqueuing in the active Backlog drawer for `repo`; returns `false` if already in flight or queued.
    pub(crate) fn begin_backlog_enqueue(&mut self, repo: &str, issue: u64) -> bool {
        let can_backlog = matches!(
            &self.sheet,
            Some(ActiveSheet::Backlog(bl)) if bl.repo == repo && !bl.queued_now.contains(&issue) && !bl.enqueuing.contains(&issue)
        );
        if !can_backlog || !self.begin_issue_enqueue(repo, issue) {
            return false;
        }
        if let Some(ActiveSheet::Backlog(bl)) = &mut self.sheet {
            bl.enqueuing.insert(issue);
        }
        true
    }

    /// Completes a `queue_add` mutation, clearing in-flight state and updating the Backlog row or rolling it back on error.
    pub(crate) fn finish_queue_add(
        &mut self,
        repo: &str,
        issue: u64,
        close_sheet: Option<u64>,
        result: Result<String, String>,
    ) -> bool {
        self.enqueuing_issues.remove(&Self::enqueue_key(repo, issue));
        if let Some(ActiveSheet::Backlog(bl)) = &mut self.sheet
            && bl.repo == repo
        {
            bl.enqueuing.remove(&issue);
            if result.is_ok() {
                bl.queued_now.insert(issue);
            } else {
                bl.queued_now.remove(&issue);
            }
        }
        match result {
            Ok(msg) => {
                self.apply_mutation_feedback(msg, Tone::Ok, close_sheet);
                true
            }
            Err(err) => {
                self.show_toast(err, Tone::Bad);
                false
            }
        }
    }

    /// Applies a lane tail read response only if the matching sheet generation and lane are still open.
    pub(crate) fn handle_lane_tail_loaded(
        &mut self,
        sheet_id: u64,
        name: &str,
        result: Result<String, String>,
    ) -> bool {
        if self.current_sheet_id() != Some(sheet_id) {
            return false;
        }
        if let Some(ActiveSheet::LaneTail(lt)) = &mut self.sheet
            && lt.name == name
        {
            lt.loading = false;
            match result {
                Ok(tail) => {
                    lt.tail = Some(tail);
                    lt.error = None;
                }
                Err(err) => lt.error = Some(err),
            }
            return true;
        }
        false
    }

    /// Applies a backlog issues read response only if the matching sheet generation and repo are still open.
    pub(crate) fn handle_backlog_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        result: Result<Vec<HostIssue>, String>,
    ) -> bool {
        if self.current_sheet_id() != Some(sheet_id) {
            return false;
        }
        if let Some(ActiveSheet::Backlog(bl)) = &mut self.sheet
            && bl.repo == repo
        {
            bl.loading = false;
            match result {
                Ok(issues) => {
                    bl.issues = issues;
                    bl.error = None;
                }
                Err(err) => bl.error = Some(err),
            }
            return true;
        }
        false
    }

    /// Applies an event PR metadata read response only if the matching sheet generation and event are still open.
    pub(crate) fn handle_event_pr_loaded(
        &mut self,
        sheet_id: u64,
        seq: i64,
        result: Result<Option<HostPr>, String>,
    ) -> bool {
        if self.current_sheet_id() != Some(sheet_id) {
            return false;
        }
        if let Some(ActiveSheet::Event(ev)) = &mut self.sheet
            && ev.event.seq == seq
        {
            ev.pr_loading = false;
            match result {
                Ok(pr) => {
                    ev.pr = pr;
                    ev.pr_error = None;
                }
                Err(err) => ev.pr_error = Some(err),
            }
            return true;
        }
        false
    }

    /// Applies an event unified diff read response only if the matching sheet generation and event are still open.
    pub(crate) fn handle_event_diff_loaded(&mut self, sheet_id: u64, seq: i64, result: Result<String, String>) -> bool {
        if self.current_sheet_id() != Some(sheet_id) {
            return false;
        }
        if let Some(ActiveSheet::Event(ev)) = &mut self.sheet
            && ev.event.seq == seq
        {
            ev.diff_loading = false;
            match result {
                Ok(diff) => {
                    ev.diff = Some(diff);
                    ev.diff_error = None;
                }
                Err(err) => ev.diff_error = Some(err),
            }
            return true;
        }
        false
    }

    /// Applies the result of fetching repo-scoped events for the active Issue Detail sheet,
    /// preserving any already-fetched partial history while surfacing pagination warnings/errors,
    /// and ignoring delayed responses from closed or reopened sheet generations.
    pub(crate) fn handle_issue_events_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        issue: u64,
        events: Vec<EventRecord>,
        error: Option<String>,
    ) -> bool {
        if self.current_sheet_id() != Some(sheet_id) {
            return false;
        }
        if let Some(ActiveSheet::Issue(s)) = &mut self.sheet
            && s.repo == repo
            && s.number == issue
        {
            if !events.is_empty() || error.is_none() {
                s.extra_events = events;
            }
            s.extra_events_error = error;
            return true;
        }
        false
    }

    /// Opens an ask attachment lightbox with a fresh generation ID and returns `(lightbox_id, initial_image)`.
    pub(crate) fn open_lightbox(&mut self, ask_id: String, images: Vec<String>, index: usize) -> (u64, Option<String>) {
        let current = images.get(index).cloned();
        self.clear_input();
        self.lightbox_id = self.lightbox_id.wrapping_add(1).max(1);
        self.lightbox = Some(LightboxState {
            ask_id,
            images,
            index,
            loaded: HashMap::new(),
            loading: current.is_some(),
            error: None,
        });
        (self.lightbox_id, current)
    }

    /// Returns the generation ID of the currently open lightbox, if any.
    #[must_use]
    pub(crate) const fn current_lightbox_id(&self) -> Option<u64> {
        if self.lightbox.is_some() {
            Some(self.lightbox_id)
        } else {
            None
        }
    }

    /// Applies an async ask image load result only if the matching lightbox generation is still open.
    pub(crate) fn handle_ask_image_loaded(
        &mut self,
        lightbox_id: u64,
        ask_id: &str,
        image_name: &str,
        result: Result<Vec<u8>, String>,
    ) -> bool {
        if self.current_lightbox_id() != Some(lightbox_id) {
            return false;
        }
        if let Some(lb) = &mut self.lightbox {
            lb.on_image_loaded(ask_id, image_name, result);
            return true;
        }
        false
    }

    /// Opens a modal/drawer sheet with a fresh generation ID so stale responses cannot close or overwrite a later sheet.
    pub(crate) fn open_sheet(&mut self, sheet: ActiveSheet) -> u64 {
        self.sheet_id = self.sheet_id.wrapping_add(1).max(1);
        self.sheet = Some(sheet);
        self.clear_input();
        self.sheet_id
    }

    /// Closes any currently open sheet.
    pub(crate) fn close_sheet(&mut self) {
        self.sheet = None;
        self.clear_input();
    }

    /// Returns the generation ID of the currently open sheet, if any.
    #[must_use]
    pub(crate) const fn current_sheet_id(&self) -> Option<u64> {
        if self.sheet.is_some() {
            Some(self.sheet_id)
        } else {
            None
        }
    }

    /// Records mutation feedback and closes the open sheet only if its generation ID matches `close_sheet`.
    pub(crate) fn apply_mutation_feedback(
        &mut self,
        message: impl Into<String>,
        tone: Tone,
        close_sheet: Option<u64>,
    ) -> bool {
        self.show_toast(message, tone);
        if let Some(expected_id) = close_sheet
            && self.current_sheet_id() == Some(expected_id)
        {
            self.close_sheet();
            return true;
        }
        false
    }

    /// Records a toast banner.
    pub(crate) fn show_toast(&mut self, message: impl Into<String>, tone: Tone) {
        self.toast = Some(ToastBanner {
            message: message.into(),
            tone,
        });
    }

    /// Snoozes an ask for 15 minutes (`now_sec + ASK_SNOOZE_SECS`).
    pub(crate) fn snooze_ask(&mut self, ask_id: &str, now_sec: i64) {
        self.snoozed_asks
            .insert(ask_id.to_owned(), now_sec.saturating_add(ASK_SNOOZE_SECS));
        if matches!(&self.active_input, Some(InputTarget::AskReply(id)) if id == ask_id) {
            self.active_input = None;
        }
    }

    /// Clears all snoozed asks.
    pub(crate) fn unsnooze_all(&mut self) {
        self.snoozed_asks.clear();
    }

    /// True if `ask_id` is currently snoozed at `now_sec`.
    #[must_use]
    pub(crate) fn is_ask_snoozed(&self, ask_id: &str, now_sec: i64) -> bool {
        self.snoozed_asks.get(ask_id).is_some_and(|&until| until > now_sec)
    }

    /// Removes snooze entries whose deadline has passed at `now_sec`, returning `true` if any expired.
    pub(crate) fn prune_expired_snoozes(&mut self, now_sec: i64) -> bool {
        let before = self.snoozed_asks.len();
        self.snoozed_asks.retain(|_, until| *until > now_sec);
        self.snoozed_asks.len() != before
    }

    /// Returns the duration until the earliest snooze deadline at `now_sec`, or `None` when no asks are snoozed.
    #[must_use]
    pub(crate) fn next_snooze_expiry_delay(&self, now_sec: i64) -> Option<Duration> {
        let earliest = self.snoozed_asks.values().copied().min()?;
        let remaining = earliest.saturating_sub(now_sec);
        Some(Duration::from_secs(u64::try_from(remaining).unwrap_or(0)))
    }

    /// Advances timer-driven UI state at `now_sec` and returns `true` when the view should redraw
    /// (either because a snoozed ask expired or automatic Scene lighting is active).
    pub(crate) fn needs_periodic_redraw(&mut self, now_sec: i64) -> bool {
        let snooze_expired = self.prune_expired_snoozes(now_sec);
        snooze_expired || (self.prefs.scene_open && self.prefs.scene_light == SceneLight::Auto)
    }

    /// Opens the Issue Detail sheet for a fleet issue, queue entry, or merged item, returning its sheet generation ID.
    pub(crate) fn open_issue_sheet_for(&mut self, repo: &str, number: u64) -> u64 {
        let q = self.find_queue_entry(repo, number);
        let fleet = self
            .board
            .snapshot
            .issues
            .iter()
            .find(|i| i.repo == repo && i.number == number);
        let done = self
            .board
            .snapshot
            .recent_done
            .iter()
            .find(|d| d.repo == repo && d.issue == number);
        let repo_paused = self
            .board
            .snapshot
            .status
            .as_ref()
            .and_then(|st| st.repos.iter().find(|r| r.name == repo))
            .is_some_and(|r| r.paused);
        let title = fleet
            .map(|i| i.title.clone())
            .or_else(|| q.and_then(|entry| entry.title.clone()))
            .or_else(|| done.and_then(|d| d.title.clone()))
            .unwrap_or_else(|| format!("(issue #{number})"));
        let issue_state = fleet.map_or_else(
            || if done.is_some() { "closed" } else { "open" }.to_owned(),
            |i| i.state.clone(),
        );
        let stage = q.map(|entry| entry.stage).or_else(|| done.map(|_| IssueStage::Merged));
        let actions = issue_sheet_actions(q, &issue_state, stage);
        let blockers = q.map_or_default(|entry| {
            entry
                .blocked_by
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        });
        let blockers_open = actions.can_queue_act && !blockers.is_empty();
        self.open_sheet(ActiveSheet::Issue(IssueSheetState {
            repo: repo.to_owned(),
            number,
            title,
            body: fleet.map_or_default(|i| i.body.clone()),
            state: issue_state,
            stage,
            labels: fleet.map_or_default(|i| i.labels.clone()),
            paused: fleet.map_or(repo_paused, |i| i.paused),
            merge_sha: done.and_then(|d| d.merge_sha.clone()),
            merged_at: done.map(|d| d.merged_at),
            blockers_input: blockers,
            blockers_open,
            extra_events: Vec::new(),
            extra_events_error: None,
        }))
    }

    /// Opens the Issue Detail sheet directly from a [`HostIssue`] (e.g. from the Backlog drawer), returning its sheet generation ID.
    pub(crate) fn open_host_issue_sheet(&mut self, repo: &str, issue: &HostIssue) -> u64 {
        let q = self.find_queue_entry(repo, issue.number);
        let done = self
            .board
            .snapshot
            .recent_done
            .iter()
            .find(|d| d.repo == repo && d.issue == issue.number);
        let stage = q.map(|entry| entry.stage).or_else(|| done.map(|_| IssueStage::Merged));
        let actions = issue_sheet_actions(q, &issue.state, stage);
        let blockers = q.map_or_default(|entry| {
            entry
                .blocked_by
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        });
        let blockers_open = actions.can_queue_act && !blockers.is_empty();
        let paused = self
            .board
            .snapshot
            .status
            .as_ref()
            .and_then(|st| st.repos.iter().find(|r| r.name == repo))
            .is_some_and(|r| r.paused);
        self.open_sheet(ActiveSheet::Issue(IssueSheetState {
            repo: repo.to_owned(),
            number: issue.number,
            title: issue.title.clone(),
            body: issue.body.clone(),
            state: issue.state.clone(),
            stage,
            labels: issue.labels.clone(),
            paused,
            merge_sha: done.and_then(|d| d.merge_sha.clone()),
            merged_at: done.map(|d| d.merged_at),
            blockers_input: blockers,
            blockers_open,
            extra_events: Vec::new(),
            extra_events_error: None,
        }))
    }

    /// Opens the Issue Detail sheet for a recently merged item, returning its sheet generation ID.
    pub(crate) fn open_done_issue_sheet(&mut self, item: &RecentDoneItem) -> u64 {
        let sheet_id = self.open_issue_sheet_for(&item.repo, item.issue);
        let q_stage = self.find_queue_entry(&item.repo, item.issue).map(|entry| entry.stage);
        let q_present = q_stage.is_some();
        if let Some(ActiveSheet::Issue(sheet)) = &mut self.sheet {
            if sheet.stage.is_none() {
                sheet.stage = Some(IssueStage::Merged);
            }
            if sheet.merge_sha.is_none() {
                sheet.merge_sha.clone_from(&item.merge_sha);
            }
            if sheet.merged_at.is_none() && item.merged_at > 0 {
                sheet.merged_at = Some(item.merged_at);
            }
            if let Some(title) = &item.title
                && sheet.title.starts_with("(issue #")
            {
                sheet.title.clone_from(title);
            }
            let can_queue_act = q_present
                && q_stage.is_some_and(|stage| !stage.is_terminal())
                && !sheet.state.eq_ignore_ascii_case("closed");
            if !can_queue_act {
                sheet.blockers_open = false;
            }
        }
        sheet_id
    }

    /// Computes legal queue actions for an open Issue Detail sheet against the current board snapshot.
    #[must_use]
    pub(crate) fn issue_sheet_actions(&self, sheet: &IssueSheetState) -> IssueSheetActions {
        let q = self.find_queue_entry(&sheet.repo, sheet.number);
        issue_sheet_actions(q, &sheet.state, sheet.stage)
    }

    /// Finds the preferred queue entry for `(repo, number)`, preferring active entries over terminal ones.
    #[must_use]
    pub(crate) fn find_queue_entry(&self, repo: &str, number: u64) -> Option<&QueueEntry> {
        pick_queue_entry(&self.board.snapshot.queue, repo, number)
    }

    /// Finds a job by `(repo, job)`.
    #[must_use]
    pub(crate) fn find_job(&self, repo: &str, job: &str) -> Option<&JobInfo> {
        self.board
            .snapshot
            .jobs
            .as_deref()?
            .iter()
            .find(|j| j.repo == repo && j.job == job)
    }

    /// Opens the New Issue sheet preselected to the active repo filter (if present on the connected
    /// server) or the server's first configured repository.
    pub(crate) fn open_new_issue_sheet(&mut self) {
        let default_repo = self.default_repo().unwrap_or_default();
        self.open_sheet(ActiveSheet::NewIssue(NewIssueState {
            repo: default_repo,
            title: String::new(),
            labels: String::new(),
            body: String::new(),
            enqueue: false,
            submitting: false,
        }));
    }

    /// Opens the Settings sheet prefilled with current connection parameters (excluding the bearer token secret).
    pub(crate) fn open_settings_sheet(&mut self) {
        self.open_sheet(ActiveSheet::Settings(SettingsSheetState {
            url: self.effective_server_url().to_owned(),
            token: String::new(),
            clear_token: false,
            actor: self.effective_actor().to_owned(),
            schemes_expanded: false,
            error: None,
        }));
    }
}

fn event_seq_bounds(events: &[EventRecord]) -> Option<(i64, i64)> {
    let first = events.first()?.seq;
    let (mut min_seq, mut max_seq) = (first, first);
    for ev in events.iter().skip(1) {
        min_seq = min_seq.min(ev.seq);
        max_seq = max_seq.max(ev.seq);
    }
    Some((min_seq, max_seq))
}

#[cfg(test)]
impl UiState {
    /// Applies the result of an older-events page fetch for the current history generation.
    pub(crate) fn handle_older_events_loaded(
        &mut self,
        repo: Option<&str>,
        before_seq: i64,
        exhausted: bool,
        cap_reached: bool,
        res: Result<Vec<EventRecord>, String>,
    ) {
        self.apply_older_events_response(OlderEventsResponse {
            repo: repo.map(str::to_owned),
            before_seq,
            history_gen: self.board.events_history_gen,
            stale: false,
            exhausted,
            cap_reached,
            next_fallback_limit: None,
            result: res,
        });
    }

    /// Returns the recorded hold expiry deadline for a pending job run, if any.
    pub(crate) fn job_run_hold_expires_at(&self, repo: &str, job: &str) -> Option<Instant> {
        let key = format!("{repo}/{job}");
        self.job_run_pending.get(&key).and_then(|entry| entry.expires_at)
    }
}

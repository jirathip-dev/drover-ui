use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use drover_client::{
    BoardState, DEFAULT_EVENTS_LIMIT, EventRecord, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo,
    QueueEntry, RecentDoneItem, RepoStatus, SetupSnapshot, merge_events,
};

use crate::model::config::{LaunchOverrides, OriginToken, Prefs, Tab, normalize_done_hours};
use crate::model::fmt::board::{EventFilter, IssueSheetActions, issue_sheet_actions, pick_queue_entry};
use crate::model::fmt::ops::{
    JobTiming, SetupFilter, effective_job_status, has_live_job_lane, job_timing, saved_job_status,
};
use crate::model::fmt::{Tone, now_unix_secs, parse_labels, queue_key, resolve_ask_text_reply};
use crate::model::theme::Palette;
use crate::model::updater::UpdateState;

pub(crate) const JOB_RUN_HOLD_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) const ASK_SNOOZE_SECS: i64 = 900;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InputTarget {
    Search,
    BacklogSearch,
    SheetSearch,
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
    #[must_use]
    pub(crate) const fn is_multiline(&self) -> bool {
        matches!(self, Self::NewIssueBody)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum QueueFilter {
    #[default]
    All,
    Queued,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToastPlace {
    Board,
    Sheet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToastBanner {
    pub message: String,
    pub tone: Tone,
}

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
    pub original_blockers: String,
    pub blockers_open: bool,
    pub sections: HashSet<&'static str>,
    pub extra_events: Vec<EventRecord>,
    pub extra_events_error: Option<String>,
    pub diff: Option<IssueDiff>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IssueDiff {
    pub number: u64,
    pub response: Option<Result<String, String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NewIssueState {
    pub repo: String,
    pub title: String,
    pub labels: String,
    pub body: String,
    pub enqueue: bool,
    pub submitting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BacklogSheetState {
    pub spike: bool,
    pub repo: String,
    pub search: String,
    pub loading: bool,
    pub error: Option<String>,
    pub issues: Vec<HostIssue>,
    pub enqueuing: HashSet<u64>,
    pub queued_now: HashSet<u64>,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneTailState {
    pub name: String,
    pub run: drover_client::presentation::run::RunBinding,
    pub loading: bool,
    pub tail: Option<String>,
    pub error: Option<String>,
    pub kill_confirm: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingsSubmission {
    pub url: String,
    pub actor: String,
    pub credential: Option<OriginToken>,
}

impl SettingsSubmission {
    #[must_use]
    pub(crate) fn bearer_token(&self) -> Option<&str> {
        self.credential.as_ref().and_then(|c| c.for_url(&self.url))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ActiveSheet {
    Issue(IssueSheetState),
    NewIssue(NewIssueState),
    Backlog(BacklogSheetState),
    Fleets,
    View,
    Requests,
    Jobs,
    Limits { signed_out_expanded: HashSet<String> },
    Setup { filter: SetupFilter, busy: bool },
    Event(Box<EventSheetState>),
    LaneTail(LaneTailState),
    JobDetail { repo: String, job: String },
    Settings(SettingsSheetState),
}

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
    #[must_use]
    pub(crate) fn current_image(&self) -> Option<&str> {
        self.images.get(self.index).map(String::as_str)
    }

    pub(crate) fn step(&mut self, delta: isize) {
        self.index = step_index(self.index, self.images.len(), delta);
    }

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
            Err(err) if is_current => {
                self.loading = false;
                self.error = Some(err);
            }
            Err(_) => {}
        }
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
            assert_eq!(step_index(init_idx, 0, delta), 0);
        } else {
            kani::assume(init_idx < len);
            let next = step_index(init_idx, len, delta);
            assert!(next < len);
            let back = step_index(next, len, if delta < 0 { 1 } else { -1 });
            assert_eq!(back, init_idx);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingJobRun {
    pub repo: String,
    pub job: String,
    pub in_flight: bool,
    pub prev_last_run_at: i64,
    pub hold_id: Option<u64>,
    pub expires_at: Option<Instant>,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "tracks independent async loading, drive-in-flight, and event pagination flags"
)]
#[derive(Debug, Clone, Default)]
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
    pub open_expanded: bool,
    pub event_filter: EventFilter,
    pub snoozed_asks: HashMap<String, i64>,
    pub ask_drafts: HashMap<String, String>,
    pub ask_feedback_open: HashSet<String>,
    pub ask_submitting: HashSet<String>,
    pub all_graph: bool,
    pub hide_repo_graph: bool,
    pub focused_node: Option<String>,
    pub summary_open: bool,
    pub pulls_open: bool,
    pub confirm_ready: Option<drover_client::presentation::fleet::PullRow>,
    pub ready_pending: HashSet<(String, u64)>,
    pub confirm_link: Option<(String, u64, u64)>,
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
    all_repos_events_fallback_limit: usize,
    /// Older events loaded while `repo_filter` is non-empty, kept separate from the all-repos `board.snapshot.events` so filtered pagination never leaves cross-repo holes.
    pub repo_older_events: Vec<EventRecord>,
    pub toast: Option<ToastBanner>,
    pub sheet: Option<ActiveSheet>,
    pub sheet_id: u64,
    last_sheet_id: u64,
    pub sheet_parents: Vec<(u64, ActiveSheet)>,
    pub sheet_search: String,
    pub confirm_discard: bool,
    pub fleet_actions_open: bool,
    pub confirm_op: Option<&'static str>,
    pub lightbox: Option<LightboxState>,
    pub lightbox_id: u64,
    pub active_input: Option<InputTarget>,
    pub update: UpdateState,
    job_timing_sig: Option<Vec<JobTiming>>,
}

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
    #[must_use]
    pub(crate) fn new(prefs: Prefs, overrides: LaunchOverrides, credential: Option<OriginToken>) -> Self {
        Self {
            session_id: 1,
            prefs,
            overrides,
            credential,
            issue_limit: 80,
            open_expanded: false,
            job_run_hold_timeout: JOB_RUN_HOLD_TIMEOUT,
            loading: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub(crate) const fn accepts_session(&self, session_id: u64) -> bool {
        self.session_id == session_id
    }

    #[must_use]
    pub(crate) fn effective_server_url(&self) -> &str {
        self.overrides.server_url.as_deref().unwrap_or(&self.prefs.server_url)
    }

    #[must_use]
    pub(crate) fn token_for_url(&self, url: &str) -> Option<&str> {
        self.credential.as_ref().and_then(|c| c.for_url(url))
    }

    #[must_use]
    pub(crate) fn active_token(&self) -> Option<&str> {
        self.token_for_url(self.effective_server_url())
    }

    #[must_use]
    pub(crate) fn effective_actor(&self) -> &str {
        self.overrides.actor.as_deref().unwrap_or(&self.prefs.actor)
    }

    #[must_use]
    pub(crate) const fn palette(&self) -> Palette {
        self.prefs.scheme.palette()
    }

    pub(crate) fn clear_input(&mut self) {
        self.active_input = None;
    }

    pub(crate) fn focus_input(&mut self, target: InputTarget) -> bool {
        if self.is_input_valid(&target) {
            self.active_input = Some(target);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub(crate) fn is_ask_open(&self, ask_id: &str) -> bool {
        self.board
            .snapshot
            .asks
            .iter()
            .any(|ask| ask.id == ask_id && ask.is_open())
    }

    #[must_use]
    pub(crate) fn is_input_valid(&self, target: &InputTarget) -> bool {
        if self.lightbox.is_some() {
            return false;
        }
        match target {
            InputTarget::Search => self.sheet.is_none(),
            InputTarget::SheetSearch => matches!(self.sheet, Some(ActiveSheet::Jobs | ActiveSheet::Fleets)),
            InputTarget::AskReply(ask_id) => {
                matches!(self.sheet, None | Some(ActiveSheet::Requests))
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

    pub(crate) fn prune_stale_input(&mut self) {
        if self
            .active_input
            .as_ref()
            .is_some_and(|target| !self.is_input_valid(target))
        {
            self.active_input = None;
        }
    }

    pub(crate) fn select_tab(&mut self, tab: Tab) {
        self.prefs.tab = tab;
        self.clear_input();
    }

    pub(crate) fn set_done_hours(&mut self, hours: u64) {
        self.prefs.done_hours = normalize_done_hours(hours);
    }

    pub(crate) fn graph_visible(&self) -> bool {
        if self.repo_filter.is_empty() {
            self.all_graph
        } else {
            !self.hide_repo_graph
        }
    }

    pub(crate) fn toggle_graph(&mut self) {
        if self.repo_filter.is_empty() {
            self.all_graph = !self.all_graph;
        } else {
            self.hide_repo_graph = !self.hide_repo_graph;
        }
        self.focused_node = None;
    }

    pub(crate) fn set_repo_filter(&mut self, repo: impl AsRef<str>) {
        self.focused_node = None;
        self.confirm_ready = None;
        self.confirm_link = None;
        let next = repo.as_ref();
        if self.repo_filter != next {
            next.clone_into(&mut self.repo_filter);
            self.reset_event_pagination_for_repo_filter();
        }
    }

    pub(crate) fn clear_repo_filter(&mut self) {
        self.set_repo_filter("");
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

    #[must_use]
    pub(crate) fn effective_events_fallback_limit(&self) -> usize {
        self.events_fallback_limit
            .max(self.baseline_fallback_limit_for_active_filter())
    }

    pub(crate) fn apply_board_update(&mut self, next: BoardState) {
        self.job_timing_sig = None;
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
        for (_, sheet) in self.open_sheets_mut() {
            if let ActiveSheet::LaneTail(lt) = sheet {
                lt.run.observe(&next.snapshot.lanes);
            }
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

    #[must_use]
    pub(crate) fn active_events_repo(&self) -> Option<&str> {
        (!self.repo_filter.is_empty()).then_some(self.repo_filter.as_str())
    }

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

    #[must_use]
    pub(crate) const fn is_loading_older_events(&self) -> bool {
        self.events_loading_before.is_some()
    }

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

    pub(crate) fn begin_load_older_events(&mut self, before_seq: i64) -> bool {
        if self.events_loading_before.is_some() || self.events_exhausted {
            return false;
        }
        self.events_loading_before = Some(before_seq);
        true
    }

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

    pub(crate) fn on_reconnect(&mut self, next_session_id: u64) {
        *self = Self {
            session_id: next_session_id,
            prefs: std::mem::take(&mut self.prefs),
            overrides: std::mem::take(&mut self.overrides),
            credential: self.credential.take(),
            job_run_hold_timeout: self.job_run_hold_timeout,
            toast: self.toast.take(),
            last_sheet_id: self.last_sheet_id,
            lightbox_id: self.lightbox_id,
            update: std::mem::take(&mut self.update),
            issue_limit: 80,
            open_expanded: false,
            loading: true,
            ..Self::default()
        };
    }

    pub(crate) fn begin_drive(&mut self) -> bool {
        if self.drive_busy {
            return false;
        }
        self.drive_busy = true;
        true
    }

    pub(crate) fn finish_drive(&mut self, message: impl Into<String>, tone: Tone) {
        self.drive_busy = false;
        self.show_toast(message, tone);
    }

    pub(crate) fn finish_setup_refresh(
        &mut self,
        sheet_id: Option<u64>,
        applied: bool,
        res: Result<SetupSnapshot, String>,
    ) {
        let sheet = match sheet_id {
            Some(id) => self.matching_sheet_mut(id),
            None => self.sheet.as_mut(),
        };
        if let Some(ActiveSheet::Setup { busy, .. }) = sheet {
            *busy = false;
        }
        match res {
            Ok(_) if applied => self.show_toast("setup gaps refreshed", Tone::Ok),
            Ok(_) => {}
            Err(err) => self.show_toast(format!("setup refresh failed: {err}"), Tone::Bad),
        }
    }

    #[must_use]
    pub(crate) fn is_issue_action_busy(&self, repo: &str, issue: u64) -> bool {
        self.queue_actions_busy.contains(&queue_key(repo, issue))
    }

    pub(crate) fn can_link(&self, repo: &str, issue: u64) -> bool {
        let queued = self.find_queue_entry(repo, issue);
        let open = self
            .board
            .snapshot
            .issues
            .iter()
            .any(|i| i.repo == repo && i.number == issue && i.state == "open");
        (queued.is_some() || open)
            && !self.is_issue_enqueuing(repo, issue)
            && queued.is_none_or(|q| {
                q.stage == drover_client::IssueStage::Queued
                    && q.pr_number.is_none()
                    && q.lane.is_none()
                    && q.blocked_by.is_empty()
                    && q.waiting.is_none()
            })
    }

    pub(crate) fn begin_link(&mut self, repo: &str, issue: u64) -> bool {
        self.can_link(repo, issue) && self.enqueuing_issues.insert(queue_key(repo, issue))
    }

    pub(crate) fn begin_issue_action(&mut self, repo: &str, issue: u64) -> bool {
        if !self.queue_actions_busy.insert(queue_key(repo, issue)) {
            return false;
        }
        if self.active_input == Some(InputTarget::IssueBlockers)
            && matches!(&self.sheet, Some(ActiveSheet::Issue(s)) if s.repo == repo && s.number == issue)
        {
            self.active_input = None;
        }
        true
    }

    pub(crate) fn finish_issue_action(
        &mut self,
        repo: &str,
        issue: u64,
        message: impl Into<String>,
        tone: Tone,
        close_sheet: Option<u64>,
    ) {
        self.queue_actions_busy.remove(&queue_key(repo, issue));
        self.apply_mutation_feedback(message, tone, close_sheet);
    }

    #[must_use]
    pub(crate) fn is_lane_action_busy(&self, name: &str) -> bool {
        self.lane_actions_busy.contains(name)
    }

    pub(crate) fn begin_lane_action(&mut self, name: &str) -> bool {
        self.lane_actions_busy.insert(name.to_owned())
    }

    #[must_use]
    pub(crate) fn lane_tail_run(&self) -> Option<&drover_client::LaneInfo> {
        let Some(ActiveSheet::LaneTail(lt)) = &self.sheet else {
            return None;
        };
        lt.run.current(&self.board.snapshot.lanes)
    }

    #[must_use]
    pub(crate) fn lane_tail_replaced(&self) -> bool {
        matches!(&self.sheet, Some(ActiveSheet::LaneTail(lt))
            if lt.run.replaced_in(&self.board.snapshot.lanes))
    }

    pub(crate) fn review_lane_tail_change(&mut self) -> bool {
        let Some(ActiveSheet::LaneTail(lt)) = &mut self.sheet else {
            return false;
        };
        let Some(notice) = lt.run.unconfirmed_notice() else {
            return false;
        };
        lt.run.acknowledge();
        lt.kill_confirm = false;
        self.show_toast(notice, Tone::Warn);
        true
    }

    pub(crate) fn open_lane_tail(&mut self, name: String) -> u64 {
        let run = drover_client::presentation::run::RunBinding::bind(&self.board.snapshot.lanes, &name);
        self.open_sheet(ActiveSheet::LaneTail(LaneTailState {
            name,
            run,
            loading: true,
            tail: None,
            error: None,
            kill_confirm: false,
        }))
    }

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

    pub(crate) fn reconcile_job_running(&mut self) -> bool {
        self.reconcile_job_running_at(Instant::now())
    }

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

    pub(crate) fn resolve_ask_text_reply(&self, ask_id: &str) -> Result<Option<String>, &'static str> {
        let draft = self.ask_drafts.get(ask_id).map_or("", String::as_str);
        let ask = self.board.open_asks().into_iter().find(|a| a.id == ask_id);
        resolve_ask_text_reply(ask, draft)
    }

    fn clear_ask_input_if(&mut self, ask_id: &str) {
        if matches!(&self.active_input, Some(InputTarget::AskReply(id)) if id == ask_id) {
            self.active_input = None;
        }
    }

    pub(crate) fn begin_ask_answer(&mut self, ask_id: &str) -> bool {
        if !self.ask_submitting.insert(ask_id.to_owned()) {
            return false;
        }
        self.clear_ask_input_if(ask_id);
        true
    }

    pub(crate) fn finish_ask_answer(&mut self, ask_id: &str, result: Result<(), String>) -> bool {
        self.ask_submitting.remove(ask_id);
        match result {
            Ok(()) => {
                self.ask_drafts.remove(ask_id);
                self.ask_feedback_open.remove(ask_id);
                self.clear_ask_input_if(ask_id);
                self.show_toast("answered", Tone::Ok);
                true
            }
            Err(err) => {
                self.show_toast(err, Tone::Bad);
                false
            }
        }
    }

    #[must_use]
    pub(crate) fn known_repos(&self) -> &[RepoStatus] {
        self.board
            .snapshot
            .status
            .as_ref()
            .map_or(&[], |st| st.repos.as_slice())
    }

    #[must_use]
    pub(crate) fn is_known_repo(&self, repo: &str) -> bool {
        self.known_repos().iter().any(|r| r.name == repo)
    }

    #[must_use]
    pub(crate) fn default_repo(&self) -> Option<String> {
        let repos = self.known_repos();
        if !self.repo_filter.is_empty() && repos.iter().any(|r| r.name == self.repo_filter) {
            return Some(self.repo_filter.clone());
        }
        repos.first().map(|r| r.name.clone())
    }

    #[must_use]
    pub(crate) fn can_submit_new_issue(&self, form: &NewIssueState) -> bool {
        let repo = form.repo.trim();
        !form.submitting && !repo.is_empty() && self.is_known_repo(repo) && !form.title.trim().is_empty()
    }

    pub(crate) fn begin_new_issue_submit(&mut self) -> Option<(String, IssueCreateRequest, u64)> {
        let actor = self.effective_actor().to_owned();
        let sheet_id = self.sheet_id;
        let repo = match &self.sheet {
            Some(ActiveSheet::NewIssue(form)) if !form.submitting && !form.title.trim().is_empty() => {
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

    #[must_use]
    pub(crate) fn is_issue_enqueuing(&self, repo: &str, issue: u64) -> bool {
        self.enqueuing_issues.contains(&queue_key(repo, issue))
    }

    pub(crate) fn begin_issue_enqueue(&mut self, repo: &str, issue: u64) -> bool {
        if self.find_queue_entry(repo, issue).is_some() {
            return false;
        }
        self.enqueuing_issues.insert(queue_key(repo, issue))
    }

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

    pub(crate) fn finish_queue_add(
        &mut self,
        repo: &str,
        issue: u64,
        close_sheet: Option<u64>,
        result: Result<String, String>,
    ) -> bool {
        self.enqueuing_issues.remove(&queue_key(repo, issue));
        for (_, sheet) in self.open_sheets_mut() {
            let ActiveSheet::Backlog(bl) = sheet else {
                continue;
            };
            if bl.repo != repo {
                continue;
            }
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

    fn matching_sheet_mut(&mut self, sheet_id: u64) -> Option<&mut ActiveSheet> {
        self.open_sheets_mut()
            .find_map(|(id, sheet)| (id == sheet_id).then_some(sheet))
    }

    #[must_use]
    pub(crate) fn is_sheet_open(&self, sheet_id: u64) -> bool {
        self.open_sheets().any(|(id, _)| id == sheet_id)
    }

    fn open_sheets(&self) -> impl Iterator<Item = (u64, &ActiveSheet)> {
        self.sheet_parents
            .iter()
            .map(|(id, sheet)| (*id, sheet))
            .chain(self.sheet.iter().map(|sheet| (self.sheet_id, sheet)))
    }

    fn open_sheets_mut(&mut self) -> impl Iterator<Item = (u64, &mut ActiveSheet)> {
        let current = self.sheet_id;
        self.sheet_parents
            .iter_mut()
            .map(|(id, sheet)| (*id, sheet))
            .chain(self.sheet.iter_mut().map(move |sheet| (current, sheet)))
    }

    pub(crate) fn handle_lane_tail_loaded(
        &mut self,
        sheet_id: u64,
        name: &str,
        result: Result<String, String>,
    ) -> bool {
        let replaced = self.open_sheets().any(|(id, sheet)| {
            id == sheet_id
                && matches!(sheet, ActiveSheet::LaneTail(lt) if lt.run.replaced_in(&self.board.snapshot.lanes))
        });
        let Some(ActiveSheet::LaneTail(lt)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        if lt.name != name {
            return false;
        }
        if replaced {
            lt.loading = false;
            lt.kill_confirm = false;
            return false;
        }
        apply_load(&mut lt.loading, &mut lt.error, result, |tail| lt.tail = Some(tail));
        true
    }

    pub(crate) fn handle_backlog_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        result: Result<Vec<HostIssue>, String>,
    ) -> bool {
        let Some(ActiveSheet::Backlog(bl)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        if bl.repo != repo {
            return false;
        }
        apply_load(&mut bl.loading, &mut bl.error, result, |issues| bl.issues = issues);
        true
    }

    pub(crate) fn handle_event_pr_loaded(
        &mut self,
        sheet_id: u64,
        seq: i64,
        result: Result<Option<HostPr>, String>,
    ) -> bool {
        let Some(ActiveSheet::Event(ev)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        if ev.event.seq != seq {
            return false;
        }
        apply_load(&mut ev.pr_loading, &mut ev.pr_error, result, |pr| ev.pr = pr);
        true
    }

    pub(crate) fn handle_event_diff_loaded(&mut self, sheet_id: u64, seq: i64, result: Result<String, String>) -> bool {
        let Some(ActiveSheet::Event(ev)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        if ev.event.seq != seq {
            return false;
        }
        apply_load(&mut ev.diff_loading, &mut ev.diff_error, result, |diff| {
            ev.diff = Some(diff);
        });
        true
    }

    pub(crate) fn handle_issue_diff_loaded(
        &mut self,
        sheet_id: u64,
        number: u64,
        result: Result<String, String>,
    ) -> bool {
        let Some(ActiveSheet::Issue(s)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        let Some(diff) = s.diff.as_mut().filter(|d| d.number == number) else {
            return false;
        };
        diff.response = Some(result);
        true
    }

    pub(crate) fn handle_issue_events_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        issue: u64,
        events: Vec<EventRecord>,
        error: Option<String>,
    ) -> bool {
        let Some(ActiveSheet::Issue(s)) = self.matching_sheet_mut(sheet_id) else {
            return false;
        };
        if s.repo != repo || s.number != issue {
            return false;
        }
        if !events.is_empty() || error.is_none() {
            s.extra_events = events;
        }
        s.extra_events_error = error;
        true
    }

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

    #[must_use]
    pub(crate) const fn current_lightbox_id(&self) -> Option<u64> {
        if self.lightbox.is_some() {
            Some(self.lightbox_id)
        } else {
            None
        }
    }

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

    pub(crate) fn open_sheet(&mut self, sheet: ActiveSheet) -> u64 {
        let previous_id = self.sheet_id;
        self.last_sheet_id = self.last_sheet_id.wrapping_add(1).max(1);
        self.sheet_id = self.last_sheet_id;
        if matches!(sheet, ActiveSheet::Jobs | ActiveSheet::Fleets) {
            self.sheet_search.clear();
            self.fleet_actions_open = false;
            self.confirm_op = None;
        }
        if let Some(previous) = self.sheet.take() {
            use ActiveSheet::{
                Backlog, Event, Issue, JobDetail, Jobs, LaneTail, Limits, Requests, Settings, Setup, View,
            };
            if matches!(
                (&previous, &sheet),
                (Jobs, JobDetail { .. } | Issue(_))
                    | (View, Backlog(_))
                    | (Settings(_), Limits { .. } | Setup { .. })
                    | (JobDetail { .. }, Event(_) | LaneTail(_) | Issue(_))
                    | (Backlog(_) | Setup { .. } | LaneTail(_), Issue(_))
                    | (Issue(_), LaneTail(_) | Requests)
                    | (Event(_), Issue(_) | LaneTail(_))
                    | (Limits { .. }, LaneTail(_))
            ) {
                self.sheet_parents.push((previous_id, previous));
            } else if !matches!((&previous, &sheet), (Backlog(_), Backlog(_))) {
                self.sheet_parents.clear();
            }
        }
        self.sheet = Some(sheet);
        self.confirm_discard = false;
        self.clear_input();
        self.sheet_id
    }

    pub(crate) fn close_sheet(&mut self) {
        self.sheet = None;
        if let Some((id, sheet)) = self.sheet_parents.pop() {
            self.sheet_id = id;
            self.sheet = Some(sheet);
        }
        self.confirm_discard = false;
        self.confirm_op = None;
        self.clear_input();
    }

    pub(crate) fn show_repo_queue(&mut self, repo: &str) {
        if self.submitted() || self.has_edits() {
            self.dismiss();
            return;
        }
        while self.sheet.is_some() && !self.has_edits() {
            self.close_sheet();
        }
        if self.sheet.is_some() {
            self.dismiss();
            return;
        }
        self.set_repo_filter(repo);
        self.queue_filter = QueueFilter::All;
        self.select_tab(Tab::Queue);
    }

    pub(crate) fn submitted(&self) -> bool {
        match &self.sheet {
            Some(ActiveSheet::NewIssue(form)) => form.submitting,
            Some(ActiveSheet::Issue(s)) => {
                self.is_issue_action_busy(&s.repo, s.number) || self.is_issue_enqueuing(&s.repo, s.number)
            }
            Some(ActiveSheet::Backlog(s)) => !s.enqueuing.is_empty(),
            Some(ActiveSheet::Requests) => !self.ask_submitting.is_empty(),
            Some(ActiveSheet::Jobs | ActiveSheet::JobDetail { .. }) => {
                self.drive_busy
                    || !self.ops_busy.is_empty()
                    || self.job_run_pending.values().any(|pending| pending.in_flight)
            }
            Some(ActiveSheet::LaneTail(lane)) => self.is_lane_action_busy(&lane.name),
            _ => false,
        }
    }

    pub(crate) fn has_edits(&self) -> bool {
        match &self.sheet {
            Some(ActiveSheet::NewIssue(form)) => {
                !form.body.is_empty()
                    || !form.title.is_empty()
                    || !form.labels.is_empty()
                    || form.enqueue
                    || form.repo != self.default_repo().unwrap_or_default()
            }
            Some(ActiveSheet::Settings(s)) => {
                s.url != self.effective_server_url()
                    || s.actor != self.effective_actor()
                    || s.clear_token
                    || !s.token.is_empty()
            }
            Some(ActiveSheet::Issue(s)) => s.blockers_input != s.original_blockers,
            _ => false,
        }
    }

    pub(crate) fn dismiss(&mut self) {
        if self.lightbox.take().is_some() || self.confirm_op.take().is_some() {
            return;
        }
        if self.confirm_discard {
            self.confirm_discard = false;
        } else if self.submitted() {
            self.show_toast("Waiting for the current action to finish", Tone::Muted);
        } else if self.has_edits() {
            self.confirm_discard = true;
            self.clear_input();
        } else {
            self.close_sheet();
        }
    }

    #[must_use]
    pub(crate) const fn current_sheet_id(&self) -> Option<u64> {
        if self.sheet.is_some() {
            Some(self.sheet_id)
        } else {
            None
        }
    }

    pub(crate) fn apply_mutation_feedback(
        &mut self,
        message: impl Into<String>,
        tone: Tone,
        close_sheet: Option<u64>,
    ) -> bool {
        self.show_toast(message, tone);
        let Some(expected_id) = close_sheet else {
            return false;
        };
        if self.current_sheet_id() == Some(expected_id) {
            self.close_sheet();
            return true;
        }
        let depth = self.sheet_parents.len();
        self.sheet_parents.retain(|(id, _)| *id != expected_id);
        self.sheet_parents.len() < depth
    }

    pub(crate) fn show_toast(&mut self, message: impl Into<String>, tone: Tone) {
        self.toast = Some(ToastBanner {
            message: message.into(),
            tone,
        });
    }

    pub(crate) fn toast_at(&self, place: ToastPlace) -> Option<&ToastBanner> {
        let visible = if self.sheet.is_some() {
            ToastPlace::Sheet
        } else {
            ToastPlace::Board
        };
        self.toast.as_ref().filter(|_| place == visible)
    }

    pub(crate) fn snooze_ask(&mut self, ask_id: &str, now_sec: i64) {
        self.snoozed_asks
            .insert(ask_id.to_owned(), now_sec.saturating_add(ASK_SNOOZE_SECS));
        self.clear_ask_input_if(ask_id);
    }

    pub(crate) fn unsnooze_all(&mut self) {
        self.snoozed_asks.clear();
    }

    #[must_use]
    pub(crate) fn is_ask_snoozed(&self, ask_id: &str, now_sec: i64) -> bool {
        self.snoozed_asks.get(ask_id).is_some_and(|&until| until > now_sec)
    }

    pub(crate) fn prune_expired_snoozes(&mut self, now_sec: i64) -> bool {
        let before = self.snoozed_asks.len();
        self.snoozed_asks.retain(|_, until| *until > now_sec);
        self.snoozed_asks.len() != before
    }

    #[must_use]
    pub(crate) fn next_snooze_expiry_delay(&self, now_sec: i64) -> Option<Duration> {
        let earliest = self.snoozed_asks.values().copied().min()?;
        let remaining = earliest.saturating_sub(now_sec);
        Some(Duration::from_secs(u64::try_from(remaining).unwrap_or(0)))
    }

    pub(crate) fn needs_periodic_redraw(&mut self, now_sec: i64) -> bool {
        let snoozes_expired = self.prune_expired_snoozes(now_sec);
        let jobs_changed = self.refresh_job_timing_sig(now_sec);
        snoozes_expired || jobs_changed
    }

    fn refresh_job_timing_sig(&mut self, now_sec: i64) -> bool {
        let jobs = self.board.snapshot.jobs.as_deref().unwrap_or_default();
        let sig: Vec<JobTiming> = jobs
            .iter()
            .map(|job| {
                let eff = effective_job_status(job, &self.board.snapshot.lanes, &self.job_running);
                job_timing(job, now_sec, eff.is_running)
            })
            .collect();
        let changed = self
            .job_timing_sig
            .as_ref()
            .map_or(!sig.is_empty(), |prev| *prev != sig);
        self.job_timing_sig = Some(sig);
        changed
    }

    fn build_issue_sheet(
        &self,
        repo: &str,
        number: u64,
        host: Option<&HostIssue>,
        done_override: Option<&RecentDoneItem>,
    ) -> IssueSheetState {
        let q = self.find_queue_entry(repo, number);
        let snapshot = &self.board.snapshot;
        let fleet = snapshot
            .issues
            .iter()
            .find(|i| host.is_none() && i.repo == repo && i.number == number);
        let done = snapshot
            .recent_done
            .iter()
            .find(|d| d.repo == repo && d.issue == number)
            .or(done_override);
        let repo_paused = self
            .known_repos()
            .iter()
            .find(|r| r.name == repo)
            .is_some_and(|r| r.paused);
        let title = host
            .map(|i| i.title.clone())
            .or_else(|| fleet.map(|i| i.title.clone()))
            .or_else(|| q.and_then(|e| e.title.clone()))
            .or_else(|| done.and_then(|d| d.title.clone()))
            .or_else(|| done_override.and_then(|d| d.title.clone()))
            .unwrap_or_else(|| format!("(issue #{number})"));
        let issue_state = host
            .map(|i| i.state.clone())
            .or_else(|| fleet.map(|i| i.state.clone()))
            .unwrap_or_else(|| if done.is_some() { "closed" } else { "open" }.to_owned());
        let stage = q.map(|e| e.stage).or_else(|| done.map(|_| IssueStage::Merged));
        let blockers = q.map_or_default(|e| e.blocked_by.iter().map(u64::to_string).collect::<Vec<_>>().join(", "));
        let merge_sha = done
            .and_then(|d| d.merge_sha.clone())
            .or_else(|| done_override.and_then(|d| d.merge_sha.clone()));
        let merged_at = done
            .map(|d| d.merged_at)
            .filter(|&ts| ts > 0 || done_override.is_none())
            .or_else(|| done_override.map(|d| d.merged_at).filter(|&ts| ts > 0));
        IssueSheetState {
            diff: None,
            repo: repo.to_owned(),
            number,
            title,
            body: host.map_or_else(|| fleet.map_or_default(|i| i.body.clone()), |i| i.body.clone()),
            stage,
            labels: host.map_or_else(|| fleet.map_or_default(|i| i.labels.clone()), |i| i.labels.clone()),
            paused: fleet.map_or(repo_paused, |i| i.paused),
            merge_sha,
            merged_at,
            blockers_open: false,
            sections: HashSet::new(),
            state: issue_state,
            original_blockers: blockers.clone(),
            blockers_input: blockers,
            extra_events: Vec::new(),
            extra_events_error: None,
        }
    }

    pub(crate) fn open_issue_sheet_for(&mut self, repo: &str, number: u64) -> u64 {
        let sheet = self.build_issue_sheet(repo, number, None, None);
        self.open_sheet(ActiveSheet::Issue(sheet))
    }

    pub(crate) fn open_host_issue_sheet(&mut self, repo: &str, issue: &HostIssue) -> u64 {
        let sheet = self.build_issue_sheet(repo, issue.number, Some(issue), None);
        self.open_sheet(ActiveSheet::Issue(sheet))
    }

    pub(crate) fn open_done_issue_sheet(&mut self, item: &RecentDoneItem) -> u64 {
        let sheet = self.build_issue_sheet(&item.repo, item.issue, None, Some(item));
        self.open_sheet(ActiveSheet::Issue(sheet))
    }

    #[must_use]
    pub(crate) fn issue_sheet_actions(&self, sheet: &IssueSheetState) -> IssueSheetActions {
        let q = self.find_queue_entry(&sheet.repo, sheet.number);
        issue_sheet_actions(q, &sheet.state, sheet.stage)
    }

    #[must_use]
    pub(crate) fn find_queue_entry(&self, repo: &str, number: u64) -> Option<&QueueEntry> {
        pick_queue_entry(&self.board.snapshot.queue, repo, number)
    }

    #[must_use]
    pub(crate) fn find_job(&self, repo: &str, job: &str) -> Option<&JobInfo> {
        self.board
            .snapshot
            .jobs
            .as_deref()?
            .iter()
            .find(|j| j.repo == repo && j.job == job)
    }

    pub(crate) fn open_new_issue_sheet(&mut self) {
        let repo = self.default_repo().unwrap_or_default();
        self.open_sheet(ActiveSheet::NewIssue(NewIssueState {
            repo,
            ..NewIssueState::default()
        }));
    }

    pub(crate) fn open_settings_sheet(&mut self) {
        self.open_sheet(ActiveSheet::Settings(SettingsSheetState {
            url: self.effective_server_url().to_owned(),
            actor: self.effective_actor().to_owned(),
            ..SettingsSheetState::default()
        }));
    }
}

const fn step_index(index: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = if index < len { index } else { index % len };
    if delta < 0 {
        if cur == 0 { len - 1 } else { cur - 1 }
    } else if cur + 1 == len {
        0
    } else {
        cur + 1
    }
}

fn apply_load<T>(loading: &mut bool, error: &mut Option<String>, result: Result<T, String>, on_ok: impl FnOnce(T)) {
    *loading = false;
    match result {
        Ok(val) => {
            on_ok(val);
            *error = None;
        }
        Err(err) => *error = Some(err),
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

    pub(crate) fn job_run_hold_expires_at(&self, repo: &str, job: &str) -> Option<Instant> {
        let key = format!("{repo}/{job}");
        self.job_run_pending.get(&key).and_then(|entry| entry.expires_at)
    }
}

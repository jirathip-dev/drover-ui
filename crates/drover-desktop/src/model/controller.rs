use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use drover_client::{
    AskRecord, BoardState, DEFAULT_EVENTS_LIMIT, EventRecord, FleetIssue, HostIssue, HostPr, IssueCreateRequest,
    IssueStage, JobInfo, LaneInfo, QueueEntry, RecentDoneItem, RepoStatus, SetupSnapshot, merge_events,
};
use drover_presentation::{
    events::{EventScope, EventsEnd},
    fleet::{self, PullRow},
    forge::{self, ForgeItem},
    repos::{RepoFilter, RepoView},
    run::RunBinding,
    toast::{Toast, ToastCause, ToastSlot},
    transcript::{self, Patch, safe_link},
};

use crate::model::backend::BackendEvent;
use crate::model::config::{LaunchOverrides, OriginToken, Prefs, Tab, normalize_done_hours};
use crate::model::fmt::board::{EventFilter, IssueSheetActions, issue_sheet_actions, pick_queue_entry};
use crate::model::fmt::ops::{
    JobTiming, NormalizedSetup, SetupFilter, effective_job_status, has_live_job_lane, job_timing, normalize_setup,
    saved_job_status,
};
use crate::model::fmt::{Tone, now_unix_secs, parse_blockers, parse_labels, queue_key, resolve_ask_text_reply};
use crate::model::pets::{AddPetState, PetsSheetState};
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
    PetLink,
    SettingsUrl,
    SettingsToken,
    SettingsActor,
}

impl InputTarget {
    pub(crate) const fn is_multiline(&self) -> bool {
        matches!(self, Self::NewIssueBody)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mutation {
    RepoPause,
    Drive,
    FleetOp(String),
    Issue(String, u64),
    Lane(String),
    Pets,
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
    pub response: Option<Result<LoadedDiff, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadedDiff {
    pub raw: String,
    pub patch: Box<Patch>,
}

impl From<String> for LoadedDiff {
    fn from(raw: String) -> Self {
        let patch = transcript::patch(&raw).into();
        Self { raw, patch }
    }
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
    pub diff: Option<LoadedDiff>,
    pub diff_error: Option<String>,
    pub raw_json_expanded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneTailState {
    pub name: String,
    pub run: RunBinding,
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
    Pets(PetsSheetState),
    AddPet(AddPetState),
}

impl ActiveSheet {
    pub(crate) fn limits() -> Self {
        Self::Limits {
            signed_out_expanded: HashSet::new(),
        }
    }

    pub(crate) const fn setup() -> Self {
        Self::Setup {
            filter: SetupFilter::All,
            busy: false,
        }
    }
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
#[path = "controller_kani.rs"]
mod kani_proofs;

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
    pub repo_filter: RepoFilter,
    pub search: String,
    pub issue_limit: usize,
    pub open_expanded: bool,
    pub event_filter: EventFilter,
    pub snoozed_asks: HashMap<String, i64>,
    pub ask_drafts: HashMap<String, String>,
    pub ask_feedback_open: HashSet<String>,
    pub ask_submitting: HashSet<String>,
    pub focused_ask: Option<String>,
    pub all_graph: bool,
    pub hide_repo_graph: bool,
    pub focused_node: Option<String>,
    pub summary_open: bool,
    pub pulls_open: bool,
    pub confirm_ready: Option<PullRow>,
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
    pub pets_busy: bool,
    /// A pet that Drover fetched for a look and that nobody kept.
    pub unwanted_pet: Option<String>,
    pub loading: bool,
    pub events_loading_before: Option<i64>,
    pub events_exhausted: bool,
    pub events_cap_reached: bool,
    /// Time of the oldest event a load looked at before it stopped at the page limit.
    pub events_reached: Option<i64>,
    pub events_failed: bool,
    /// Oldest event looked at for `events_scope`, whether or not it matched.
    pub events_cursor: Option<i64>,
    events_scope: EventScope,
    /// Widest fallback `limit` queried for the active event filter when an older server ignores `before_seq`.
    pub events_fallback_limit: usize,
    all_repos_events_fallback_limit: usize,
    /// Older events loaded for a filtered list, kept separate from `board.snapshot.events` so filtered pagination never leaves holes in the whole log.
    pub repo_older_events: Vec<EventRecord>,
    pub toast: ToastSlot,
    timed_toast: Option<u64>,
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
    pub scope: EventScope,
    pub before_seq: i64,
    pub history_gen: u64,
    pub stale: bool,
    pub exhausted: bool,
    pub cap_reached: bool,
    pub next_fallback_limit: Option<usize>,
    pub cursor: Option<i64>,
    pub reached: Option<i64>,
    pub page: Vec<EventRecord>,
    pub failed: Option<String>,
}

impl UiState {
    pub(crate) fn new(prefs: Prefs, overrides: LaunchOverrides, credential: Option<OriginToken>) -> Self {
        Self {
            session_id: 1,
            prefs,
            overrides,
            credential,
            issue_limit: 80,
            job_run_hold_timeout: JOB_RUN_HOLD_TIMEOUT,
            loading: true,
            ..Self::default()
        }
    }

    pub(crate) const fn accepts_session(&self, session_id: u64) -> bool {
        self.session_id == session_id
    }

    pub(crate) fn apply_backend_event(&mut self, event: BackendEvent) {
        use BackendEvent as Event;
        match event {
            Event::UpdateStateChanged(state) => drop(self.update.apply_backend_state(state)),
            Event::UpdateReadyToRelaunch => {}
            Event::BoardUpdated(state) => self.apply_board_update(*state),
            Event::RefreshDone => self.loading = false,
            Event::OlderEventsLoaded(resp) => self.apply_older_events_response(resp),
            Event::MutationFinished {
                mutation,
                message,
                tone,
                close_sheet,
            } => self.finish_mutation(&mutation, message, tone, close_sheet),
            Event::SetupRefreshed {
                sheet_id,
                applied,
                result,
            } => self.finish_setup_refresh(sheet_id, applied, result),
            Event::ReadyFinished { repo, number, result } => self.finish_ready(repo, number, result),
            Event::AskAnswerFinished { ask_id, result } => drop(self.finish_ask_answer(&ask_id, result)),
            Event::IssueCreateFinished { sheet_id, result } => drop(self.finish_new_issue_submit(sheet_id, result)),
            Event::QueueAddFinished {
                repo,
                issue,
                close_sheet,
                result,
            } => drop(self.finish_queue_add(&repo, issue, close_sheet, result)),
            Event::JobRunFinished {
                repo,
                job,
                message,
                tone,
                hold_id,
            } => self.finish_job_run(&repo, &job, message, tone, hold_id),
            Event::PetAdded { sheet_id, result } => self.finish_pet_added(sheet_id, result),
            Event::JobRunHoldExpired { repo, job, hold_id } => drop(self.expire_job_run_hold(&repo, &job, hold_id)),
            loaded => drop(self.apply_loaded(loaded)),
        }
    }

    fn apply_loaded(&mut self, event: BackendEvent) -> bool {
        use BackendEvent as Event;
        match event {
            Event::LaneTailLoaded { sheet_id, name, result } => self.handle_lane_tail_loaded(sheet_id, &name, result),
            Event::BacklogLoaded { sheet_id, repo, result } => self.handle_backlog_loaded(sheet_id, &repo, result),
            Event::EventPrLoaded { sheet_id, seq, result } => self.handle_event_pr_loaded(sheet_id, seq, result),
            Event::EventDiffLoaded { sheet_id, seq, result } => self.handle_event_diff_loaded(sheet_id, seq, result),
            Event::IssueDiffLoaded {
                sheet_id,
                number,
                result,
            } => self.handle_issue_diff_loaded(sheet_id, number, result),
            Event::IssueEventsLoaded {
                sheet_id,
                repo,
                issue,
                events,
                error,
            } => self.handle_issue_events_loaded(sheet_id, &repo, issue, events, error),
            Event::AskImageLoaded {
                lightbox_id,
                ask_id,
                image_name,
                result,
            } => self.handle_ask_image_loaded(lightbox_id, &ask_id, &image_name, result),
            _ => false,
        }
    }

    pub(crate) fn effective_server_url(&self) -> &str {
        self.overrides.server_url.as_deref().unwrap_or(&self.prefs.server_url)
    }

    pub(crate) fn full_diff_url(&self, repo: &str, number: u64) -> Option<String> {
        let host = forge::host_of(self.effective_server_url());
        let board = &self.board.snapshot;
        safe_link(&forge::board_item_url(
            board,
            ForgeItem::Diff,
            repo,
            number,
            None,
            "",
            host,
        ))
    }

    pub(crate) fn token_for_url(&self, url: &str) -> Option<&str> {
        self.credential.as_ref().and_then(|c| c.for_url(url))
    }

    pub(crate) fn active_token(&self) -> Option<&str> {
        self.token_for_url(self.effective_server_url())
    }

    pub(crate) fn effective_actor(&self) -> &str {
        self.overrides.actor.as_deref().unwrap_or(&self.prefs.actor)
    }

    pub(crate) const fn palette(&self) -> Palette {
        self.prefs.scheme.palette()
    }

    pub(crate) fn clear_input(&mut self) {
        self.active_input = None;
    }

    pub(crate) fn focus_input(&mut self, target: InputTarget) -> bool {
        let valid = self.is_input_valid(&target);
        if valid {
            self.active_input = Some(target);
        }
        valid
    }

    pub(crate) fn is_input_locked(&self, target: &InputTarget) -> bool {
        match (target, &self.sheet) {
            (InputTarget::AskReply(id), _) => self.ask_submitting.contains(id),
            (InputTarget::IssueBlockers, Some(ActiveSheet::Issue(s))) => self.is_issue_action_busy(&s.repo, s.number),
            (
                InputTarget::NewIssueTitle | InputTarget::NewIssueLabels | InputTarget::NewIssueBody,
                Some(ActiveSheet::NewIssue(form)),
            ) => form.submitting,
            (InputTarget::PetLink, _) => self.pets_busy,
            _ => false,
        }
    }

    pub(crate) fn input_mut(&mut self, target: &InputTarget) -> Option<&mut String> {
        if self.is_input_locked(target) {
            return None;
        }
        match (target, &mut self.sheet) {
            (InputTarget::Search, _) => Some(&mut self.search),
            (InputTarget::SheetSearch, _) => Some(&mut self.sheet_search),
            (InputTarget::AskReply(id), _) => Some(self.ask_drafts.entry(id.clone()).or_default()),
            (InputTarget::BacklogSearch, Some(ActiveSheet::Backlog(s))) => Some(&mut s.search),
            (InputTarget::IssueBlockers, Some(ActiveSheet::Issue(s))) => Some(&mut s.blockers_input),
            (InputTarget::NewIssueTitle, Some(ActiveSheet::NewIssue(s))) => Some(&mut s.title),
            (InputTarget::NewIssueLabels, Some(ActiveSheet::NewIssue(s))) => Some(&mut s.labels),
            (InputTarget::NewIssueBody, Some(ActiveSheet::NewIssue(s))) => Some(&mut s.body),
            (InputTarget::PetLink, Some(ActiveSheet::AddPet(s))) => Some(&mut s.link),
            (InputTarget::SettingsUrl, Some(ActiveSheet::Settings(s))) => Some(&mut s.url),
            (InputTarget::SettingsToken, Some(ActiveSheet::Settings(s))) => Some(&mut s.token),
            (InputTarget::SettingsActor, Some(ActiveSheet::Settings(s))) => Some(&mut s.actor),
            _ => None,
        }
    }

    pub(crate) fn toggle_blockers(&mut self) {
        let allowed = matches!(&self.sheet, Some(ActiveSheet::Issue(s)) if self.issue_sheet_actions(s).can_queue_act);
        let Some(ActiveSheet::Issue(s)) = self.sheet.as_mut().filter(|_| allowed) else {
            return;
        };
        s.blockers_open = !s.blockers_open;
        if s.blockers_open {
            self.active_input = Some(InputTarget::IssueBlockers);
        } else if self.active_input == Some(InputTarget::IssueBlockers) {
            self.clear_input();
        }
    }

    pub(crate) fn begin_blockers_edit(&mut self) -> Option<(String, u64, Vec<u64>)> {
        let ready = match &self.sheet {
            Some(ActiveSheet::Issue(s)) if self.issue_sheet_actions(s).can_queue_act => {
                let nums = parse_blockers(&s.blockers_input, s.number);
                let original = parse_blockers(&s.original_blockers, s.number);
                let current = self.find_queue_entry(&s.repo, s.number);
                if current.is_none_or(|q| q.blocked_by != original) {
                    Err("Dependencies changed. Reopen the issue to edit them.")
                } else if nums.is_empty() && !s.blockers_input.trim().is_empty() {
                    Err("Enter valid issue numbers or clear the field")
                } else {
                    Ok((s.repo.clone(), s.number, nums))
                }
            }
            _ => return None,
        };
        match ready {
            Ok(edit) => self.begin_issue_action(&edit.0, edit.1).then_some(edit),
            Err(notice) => {
                self.show_toast(notice, Tone::Bad);
                None
            }
        }
    }

    pub(crate) fn setup_gaps(&self) -> NormalizedSetup {
        normalize_setup(self.board.snapshot.setup.as_ref(), &self.board.snapshot.issues)
    }

    pub(crate) fn repo_view(&self) -> RepoView {
        self.repo_filter.view(&self.board.snapshot)
    }

    pub(crate) fn lists_pull(&self, pull: &PullRow) -> bool {
        fleet::pull_rows(&self.board.snapshot).contains(pull)
    }

    pub(crate) fn cancel_pull_confirm(&mut self) {
        self.confirm_ready = None;
        self.confirm_link = None;
    }

    pub(crate) fn is_ask_open(&self, ask_id: &str) -> bool {
        self.board
            .snapshot
            .asks
            .iter()
            .any(|ask| ask.id == ask_id && ask.is_open())
    }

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
            InputTarget::PetLink => {
                matches!(&self.sheet, Some(ActiveSheet::AddPet(form)) if form.shown.is_none() && !self.pets_busy)
            }
            InputTarget::SettingsUrl | InputTarget::SettingsToken | InputTarget::SettingsActor => {
                matches!(self.sheet, Some(ActiveSheet::Settings(_)))
            }
        }
    }

    pub(crate) fn prune_stale_input(&mut self) {
        let stale = |target: &InputTarget| !self.is_input_valid(target);
        if self.active_input.as_ref().is_some_and(stale) {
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
        if self.selected_repo().is_none() {
            self.all_graph
        } else {
            !self.hide_repo_graph
        }
    }

    pub(crate) fn toggle_graph(&mut self) {
        if self.selected_repo().is_none() {
            self.all_graph = !self.all_graph;
        } else {
            self.hide_repo_graph = !self.hide_repo_graph;
        }
        self.focused_node = None;
    }

    pub(crate) fn set_repo_filter(&mut self, next: RepoFilter) {
        self.focused_node = None;
        self.cancel_pull_confirm();
        self.repo_filter = next;
        self.sync_events_scope();
    }

    pub(crate) fn select_repo(&mut self, repo: impl Into<String>) {
        self.set_repo_filter(RepoFilter::One(repo.into()));
    }

    pub(crate) fn clear_repo_filter(&mut self) {
        self.set_repo_filter(RepoFilter::default());
    }

    pub(crate) fn event_scope(&self) -> EventScope {
        EventScope::new(self.repo_view(), self.event_filter.label(), &self.search)
    }

    pub(crate) fn sync_events_scope(&mut self) -> bool {
        let scope = self.event_scope();
        let changed = scope != self.events_scope;
        if changed {
            self.events_scope = scope;
            self.reset_event_pagination();
            self.events_fallback_limit = self.baseline_fallback_limit_for_active_filter();
        }
        changed
    }

    pub(crate) const fn events_end(&self) -> EventsEnd {
        if self.events_cap_reached {
            EventsEnd::Full
        } else if self.events_exhausted {
            EventsEnd::History
        } else if self.events_failed {
            EventsEnd::Failed
        } else if let Some(reached) = self.events_reached {
            EventsEnd::PageLimit { reached }
        } else {
            EventsEnd::More
        }
    }

    pub(crate) fn wants_older_events(&self, near_end: bool) -> bool {
        self.events_loading_before.is_none()
            && self.oldest_events_seq().is_some()
            && self.events_end().loads_by_itself(self.events_in_view().len(), near_end)
    }

    pub(crate) fn older_events_pending(&self) -> bool {
        self.is_loading_older_events() || self.event_scope() != self.events_scope || self.wants_older_events(false)
    }

    fn reset_event_pagination(&mut self) {
        self.end_of_events(false, false);
        self.events_cursor = None;
        self.events_loading_before = None;
        self.events_fallback_limit = 0;
        self.repo_older_events.clear();
    }

    fn end_of_events(&mut self, exhausted: bool, cap_reached: bool) {
        self.events_exhausted = exhausted;
        self.events_cap_reached = cap_reached;
        self.events_reached = None;
        self.events_failed = false;
    }

    fn baseline_fallback_limit_for_active_filter(&self) -> usize {
        let (retained, known) = if self.selected_repo().is_none() {
            (self.board.snapshot.events.len(), self.all_repos_events_fallback_limit)
        } else {
            let scope = EventScope::new(self.repo_view(), EventFilter::All.label(), "");
            let retained = merge_events(&self.live_events_in(&scope), &self.repo_older_events);
            (retained.len(), 0)
        };
        known.max(if retained > DEFAULT_EVENTS_LIMIT { retained } else { 0 })
    }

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
            self.all_repos_events_fallback_limit = 0;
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
        self.toast.recover(&self.board);
        if let Some(ActiveSheet::NewIssue(form)) = &self.sheet
            && !form.submitting
            && form.repo.is_empty()
            && let Some(repo) = self.default_repo()
            && let Some(ActiveSheet::NewIssue(form)) = &mut self.sheet
        {
            form.repo = repo;
        }
        self.prune_stale_input();
        self.reconcile_job_running_at(Instant::now());
    }

    fn unfiltered_events_at_ceiling(&self, board: &BoardState) -> bool {
        let max = self.prefs.max_paginated_events;
        max > 0 && board.max_events > 0 && board.snapshot.events.len() >= max.max(board.max_events)
    }

    fn on_live_events_trimmed(&mut self, next: &BoardState, next_min: i64) {
        if self.events_scope.is_everything() {
            let ended = self.events_cap_reached || self.events_exhausted;
            let at_ceiling = self.unfiltered_events_at_ceiling(next);
            if ended || !at_ceiling {
                self.end_of_events(at_ceiling, at_ceiling);
            }
            return;
        }
        let mut trimmed = self.live_events_in(&self.events_scope);
        trimmed.retain(|ev| ev.seq < next_min);
        if trimmed.is_empty() {
            return;
        }
        if self.repo_older_events.is_empty() && self.events_cursor.is_none() && self.events_loading_before.is_none() {
            self.end_of_events(false, false);
            return;
        }
        if self.keep_older_events(&trimmed).0 == Ordering::Greater {
            self.end_of_events(true, true);
        }
    }

    fn keep_older_events(&mut self, older: &[EventRecord]) -> (Ordering, bool) {
        let mut merged = merge_events(&self.repo_older_events, older);
        let max = match self.prefs.max_paginated_events {
            0 => usize::MAX,
            max => max,
        };
        let fill = merged.len().cmp(&max);
        merged.truncate(max);
        let changed = merged != self.repo_older_events;
        self.repo_older_events = merged;
        (fill, changed)
    }

    fn live_events_in(&self, scope: &EventScope) -> Vec<EventRecord> {
        let events = self.board.snapshot.events.iter();
        events.filter(|ev| scope.matches(ev)).cloned().collect()
    }

    pub(crate) fn selected_repo(&self) -> Option<&str> {
        self.repo_filter.repo()
    }

    pub(crate) fn events_in_view(&self) -> Vec<EventRecord> {
        let scope = self.event_scope();
        let live = self.live_events_in(&scope);
        if scope == self.events_scope && !self.repo_older_events.is_empty() {
            merge_events(&live, &self.repo_older_events)
        } else {
            live
        }
    }

    pub(crate) fn oldest_events_seq(&self) -> Option<i64> {
        let board_min = self.board.snapshot.events.iter().map(|e| e.seq).min();
        if self.event_scope().is_everything() {
            return board_min;
        }
        let older_min = self.repo_older_events.iter().map(|e| e.seq).min();
        board_min.into_iter().chain(older_min).chain(self.events_cursor).min()
    }

    pub(crate) const fn is_loading_older_events(&self) -> bool {
        self.events_loading_before.is_some()
    }

    pub(crate) fn load_older_label(&self) -> String {
        if self.is_loading_older_events() {
            "loading older…".to_owned()
        } else if self.events_cap_reached {
            let limit = if self.events_scope.is_everything() {
                self.prefs.max_paginated_events.max(self.board.max_events)
            } else {
                self.prefs.max_paginated_events
            };
            format!("event limit reached ({limit})")
        } else if self.events_exhausted {
            "all older events loaded".to_owned()
        } else if self.events_failed || self.events_reached.is_some() {
            self.events_end().button().to_lowercase()
        } else {
            "load older".to_owned()
        }
    }

    pub(crate) fn begin_load_older_events(&mut self, before_seq: i64) -> bool {
        self.sync_events_scope();
        if self.events_loading_before.is_some() || self.events_exhausted {
            return false;
        }
        self.end_of_events(false, false);
        self.events_loading_before = Some(before_seq);
        true
    }

    pub(crate) fn apply_older_events_response(&mut self, resp: OlderEventsResponse) {
        if resp.history_gen != self.board.events_history_gen
            || self.event_scope() != resp.scope
            || self.events_loading_before != Some(resp.before_seq)
        {
            return;
        }
        self.events_loading_before = None;
        if resp.stale {
            return;
        }
        let everything = resp.scope.is_everything();
        if let Some(limit) = resp.next_fallback_limit {
            self.events_fallback_limit = self.events_fallback_limit.max(limit);
            if everything {
                self.all_repos_events_fallback_limit = self.all_repos_events_fallback_limit.max(limit);
            }
        }
        if !everything {
            self.apply_filtered_older_page(&resp);
        } else if resp.exhausted || resp.cap_reached {
            self.end_of_events(true, resp.cap_reached);
        }
        if let Some(err) = resp.failed {
            self.events_failed = true;
            self.show_read_failure(format!("load older failed: {err}"));
        }
    }

    fn apply_filtered_older_page(&mut self, resp: &OlderEventsResponse) {
        self.events_cursor = resp.cursor.or(self.events_cursor);
        self.events_reached = resp.reached;
        let known: HashSet<i64> = self.board.snapshot.events.iter().map(|ev| ev.seq).collect();
        let mut matching = resp.page.clone();
        matching.retain(|ev| resp.scope.matches(ev) && !known.contains(&ev.seq));
        let (fill, changed) = self.keep_older_events(&matching);
        if fill.is_ge() {
            self.end_of_events(true, true);
        } else if resp.exhausted || (resp.next_fallback_limit.is_some() && !changed) {
            self.end_of_events(true, false);
        }
    }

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
            toast: std::mem::take(&mut self.toast),
            timed_toast: self.timed_toast,
            last_sheet_id: self.last_sheet_id,
            lightbox_id: self.lightbox_id,
            update: std::mem::take(&mut self.update),
            issue_limit: 80,
            loading: true,
            ..Self::default()
        };
    }

    pub(crate) fn begin_drive(&mut self) -> bool {
        !std::mem::replace(&mut self.drive_busy, true)
    }

    pub(crate) fn finish_mutation(&mut self, mutation: &Mutation, message: String, tone: Tone, close: Option<u64>) {
        match mutation {
            Mutation::RepoPause => {}
            Mutation::Drive => self.drive_busy = false,
            Mutation::FleetOp(id) => drop(self.ops_busy.remove(id)),
            Mutation::Issue(repo, issue) => drop(self.queue_actions_busy.remove(&queue_key(repo, *issue))),
            Mutation::Lane(name) => drop(self.lane_actions_busy.remove(name)),
            Mutation::Pets => self.pets_busy = false,
        }
        self.apply_mutation_feedback(message, tone, close);
    }

    pub(crate) fn finish_ready(&mut self, repo: String, number: u64, result: Result<(), String>) {
        match result {
            Ok(()) => self.show_toast(format!("{repo} PR #{number} ready for review"), Tone::Ok),
            Err(reason) => self.show_toast(reason, Tone::Bad),
        }
        self.ready_pending.remove(&(repo, number));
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
            Err(err) => self.show_read_failure(format!("setup refresh failed: {err}")),
        }
    }

    pub(crate) fn is_issue_action_busy(&self, repo: &str, issue: u64) -> bool {
        self.queue_actions_busy.contains(&queue_key(repo, issue))
    }

    pub(crate) fn can_link(&self, repo: &str, issue: u64) -> bool {
        let is_open = |i: &FleetIssue| i.repo == repo && i.number == issue && i.state == "open";
        let linkable = match self.find_queue_entry(repo, issue) {
            Some(q) => {
                q.stage == IssueStage::Queued
                    && q.pr_number.is_none()
                    && q.lane.is_none()
                    && q.blocked_by.is_empty()
                    && q.waiting.is_none()
            }
            None => self.board.snapshot.issues.iter().any(is_open),
        };
        linkable && !self.is_issue_enqueuing(repo, issue)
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

    pub(crate) fn is_lane_action_busy(&self, name: &str) -> bool {
        self.lane_actions_busy.contains(name)
    }

    pub(crate) fn begin_lane_action(&mut self, name: &str) -> bool {
        self.lane_actions_busy.insert(name.to_owned())
    }

    pub(crate) fn lane_tail_run(&self) -> Option<&LaneInfo> {
        let Some(ActiveSheet::LaneTail(lt)) = &self.sheet else {
            return None;
        };
        lt.run.current(&self.board.snapshot.lanes)
    }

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
        self.show_toast(notice, Tone::Muted);
        true
    }

    pub(crate) fn yields_to_menu_bar(&mut self) -> bool {
        let parent_edited = self.sheet_parents.iter().any(|(_, sheet)| self.is_sheet_edited(sheet));
        if self.submitted() || self.has_edits() || parent_edited {
            self.show_toast("Finish or close this sheet first", Tone::Bad);
            return false;
        }
        self.lightbox = None;
        true
    }

    pub(crate) fn open_ask(&mut self, ask_id: &str) -> bool {
        if !self.yields_to_menu_bar() {
            return false;
        }
        self.snoozed_asks.remove(ask_id);
        self.open_sheet(ActiveSheet::Requests);
        if self.is_ask_open(ask_id) {
            self.focused_ask = Some(ask_id.to_owned());
        } else {
            self.show_toast("That request was already answered", Tone::Muted);
        }
        true
    }

    pub(crate) fn open_requests(&mut self) {
        if self.yields_to_menu_bar() {
            self.open_sheet(ActiveSheet::Requests);
        }
    }

    pub(crate) fn open_lanes(&mut self) {
        if self.yields_to_menu_bar() {
            while self.sheet.is_some() {
                self.close_sheet();
            }
            self.select_tab(Tab::Lanes);
        }
    }

    #[must_use]
    pub(crate) fn asks_in_view_order(&self) -> Vec<&AskRecord> {
        let mut asks = self.board.open_asks();
        asks.sort_by_key(|ask| self.focused_ask.as_deref() != Some(ask.id.as_str()));
        asks
    }

    pub(crate) fn open_lane_tail(&mut self, name: String) -> u64 {
        let run = RunBinding::bind(&self.board.snapshot.lanes, &name);
        self.open_sheet(ActiveSheet::LaneTail(LaneTailState {
            name,
            run,
            loading: true,
            tail: None,
            error: None,
            kill_confirm: false,
        }))
    }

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

    fn hold_job_run(&mut self, repo: &str, job: &str) -> &mut PendingJobRun {
        let key = format!("{repo}/{job}");
        let prev_last_run_at = self.find_job(repo, job).and_then(|j| j.last_run_at).unwrap_or(0);
        self.job_running.insert(key.clone());
        self.job_run_pending.entry(key).or_insert_with(|| PendingJobRun {
            repo: repo.to_owned(),
            job: job.to_owned(),
            in_flight: true,
            prev_last_run_at,
            hold_id: None,
            expires_at: None,
        })
    }

    pub(crate) fn begin_job_run(&mut self, repo: &str, job: &str) -> bool {
        let idle = !self.is_job_running(repo, job);
        if idle {
            self.hold_job_run(repo, job);
        }
        idle
    }

    pub(crate) fn finish_job_run(&mut self, repo: &str, job: &str, message: String, tone: Tone, hold: Option<u64>) {
        if hold.is_some() {
            let now = Instant::now();
            let expires_at = now.checked_add(self.job_run_hold_timeout);
            let entry = self.hold_job_run(repo, job);
            entry.in_flight = false;
            entry.hold_id = hold;
            entry.expires_at = expires_at;
            self.reconcile_job_running_at(now);
        } else {
            self.clear_job_run_pending(&format!("{repo}/{job}"));
        }
        self.show_toast(message, tone);
    }

    pub(crate) fn reconcile_job_running_at(&mut self, now: Instant) -> bool {
        let done = |entry: &PendingJobRun| {
            let job = self.find_job(&entry.repo, &entry.job);
            let named_lane = job.and_then(|j| j.active_lane.as_deref());
            let finished = job.is_some_and(|j| {
                j.last_run_at.unwrap_or(0) > entry.prev_last_run_at
                    && saved_job_status(&j.status.trim().to_ascii_lowercase()).is_some()
            });
            !entry.in_flight
                && (finished
                    || entry.expires_at.is_some_and(|at| now >= at)
                    || has_live_job_lane(&entry.repo, &entry.job, named_lane, &self.board.snapshot.lanes))
        };
        let pending = self.job_run_pending.iter();
        let settled: Vec<String> = pending
            .filter(|(_, entry)| done(entry))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &settled {
            self.clear_job_run_pending(key);
        }
        !settled.is_empty()
    }

    pub(crate) fn expire_job_run_hold(&mut self, repo: &str, job: &str, hold_id: u64) -> bool {
        let key = format!("{repo}/{job}");
        let pending = self.job_run_pending.get(&key);
        let held = pending.is_some_and(|entry| !entry.in_flight && entry.hold_id == Some(hold_id));
        if held {
            self.clear_job_run_pending(&key);
        }
        held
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

    pub(crate) fn known_repos(&self) -> &[RepoStatus] {
        let status = self.board.snapshot.status.as_ref();
        status.map_or(&[], |st| st.repos.as_slice())
    }

    pub(crate) fn is_known_repo(&self, repo: &str) -> bool {
        self.known_repos().iter().any(|r| r.name == repo)
    }

    pub(crate) fn default_repo(&self) -> Option<String> {
        let repos = self.known_repos();
        let selected = repos.iter().find(|r| Some(r.name.as_str()) == self.selected_repo());
        selected.or(repos.first()).map(|r| r.name.clone())
    }

    pub(crate) fn can_submit_new_issue(&self, form: &NewIssueState) -> bool {
        let repo = form.repo.trim();
        !form.submitting && !repo.is_empty() && self.is_known_repo(repo) && !form.title.trim().is_empty()
    }

    pub(crate) fn begin_new_issue_submit(&mut self) -> Option<(String, IssueCreateRequest, u64)> {
        let actor = self.effective_actor().to_owned();
        let Some(ActiveSheet::NewIssue(form)) = &self.sheet else {
            return None;
        };
        if form.submitting || form.title.trim().is_empty() {
            return None;
        }
        let repo = form.repo.trim().to_owned();
        if repo.is_empty() || !self.is_known_repo(&repo) {
            self.show_toast("select a configured repository on this server", Tone::Bad);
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
        Some((repo, req, self.sheet_id))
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
        let idle = matches!(&self.sheet, Some(ActiveSheet::Backlog(bl))
            if bl.repo == repo && !bl.queued_now.contains(&issue) && !bl.enqueuing.contains(&issue));
        let begun = idle && self.begin_issue_enqueue(repo, issue);
        if begun && let Some(ActiveSheet::Backlog(bl)) = &mut self.sheet {
            bl.enqueuing.insert(issue);
        }
        begun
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
            if let ActiveSheet::Backlog(bl) = sheet
                && bl.repo == repo
            {
                bl.enqueuing.remove(&issue);
                bl.queued_now.remove(&issue);
                bl.queued_now.extend(result.is_ok().then_some(issue));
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

    pub(crate) fn open_event_sheet(&mut self, event: EventRecord, pr_loading: bool) -> u64 {
        self.open_sheet(ActiveSheet::Event(Box::new(EventSheetState {
            event,
            pr_loading,
            pr: None,
            pr_error: None,
            diff_expanded: false,
            diff_loading: false,
            diff: None,
            diff_error: None,
            raw_json_expanded: false,
        })))
    }

    pub(crate) fn open_backlog_sheet(&mut self, repo: String) -> u64 {
        let id = self.open_sheet(ActiveSheet::Backlog(BacklogSheetState {
            repo,
            loading: true,
            ..BacklogSheetState::default()
        }));
        self.active_input = Some(InputTarget::BacklogSearch);
        id
    }

    pub(super) fn matching_sheet_mut(&mut self, sheet_id: u64) -> Option<&mut ActiveSheet> {
        self.open_sheets_mut()
            .find_map(|(id, sheet)| (id == sheet_id).then_some(sheet))
    }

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
        match self.matching_sheet_mut(sheet_id) {
            Some(ActiveSheet::LaneTail(lt)) if lt.name == name => {
                if replaced {
                    lt.loading = false;
                    lt.kill_confirm = false;
                } else {
                    apply_load(&mut lt.loading, &mut lt.error, result, |tail| lt.tail = Some(tail));
                }
                !replaced
            }
            _ => false,
        }
    }

    pub(crate) fn handle_backlog_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        result: Result<Vec<HostIssue>, String>,
    ) -> bool {
        match self.matching_sheet_mut(sheet_id) {
            Some(ActiveSheet::Backlog(bl)) if bl.repo == repo => {
                apply_load(&mut bl.loading, &mut bl.error, result, |issues| bl.issues = issues)
            }
            _ => false,
        }
    }

    fn event_sheet_mut(&mut self, sheet_id: u64, seq: i64) -> Option<&mut EventSheetState> {
        match self.matching_sheet_mut(sheet_id)? {
            ActiveSheet::Event(ev) if ev.event.seq == seq => Some(ev),
            _ => None,
        }
    }

    pub(crate) fn handle_event_pr_loaded(
        &mut self,
        sheet_id: u64,
        seq: i64,
        result: Result<Option<HostPr>, String>,
    ) -> bool {
        self.event_sheet_mut(sheet_id, seq)
            .is_some_and(|ev| apply_load(&mut ev.pr_loading, &mut ev.pr_error, result, |pr| ev.pr = pr))
    }

    pub(crate) fn handle_event_diff_loaded(&mut self, sheet_id: u64, seq: i64, result: Result<String, String>) -> bool {
        self.event_sheet_mut(sheet_id, seq).is_some_and(|ev| {
            apply_load(&mut ev.diff_loading, &mut ev.diff_error, result, |diff| {
                ev.diff = Some(diff.into());
            })
        })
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
        let diff = s.diff.as_mut().filter(|d| d.number == number);
        diff.map(|diff| diff.response = Some(result.map(Into::into))).is_some()
    }

    pub(crate) fn handle_issue_events_loaded(
        &mut self,
        sheet_id: u64,
        repo: &str,
        issue: u64,
        events: Vec<EventRecord>,
        error: Option<String>,
    ) -> bool {
        match self.matching_sheet_mut(sheet_id) {
            Some(ActiveSheet::Issue(s)) if s.repo == repo && s.number == issue => {
                if !events.is_empty() || error.is_none() {
                    s.extra_events = events;
                }
                s.extra_events_error = error;
                true
            }
            _ => false,
        }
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

    pub(crate) fn step_lightbox(&mut self, delta: isize) -> Option<(u64, String, String)> {
        let lb = self.lightbox.as_mut()?;
        lb.step(delta);
        lb.error = None;
        let missing = lb.current_image().filter(|name| !lb.loaded.contains_key(*name));
        let missing = missing.map(str::to_owned);
        lb.loading = missing.is_some();
        Some((self.lightbox_id, lb.ask_id.clone(), missing?))
    }

    pub(crate) fn handle_ask_image_loaded(
        &mut self,
        lightbox_id: u64,
        ask_id: &str,
        image_name: &str,
        result: Result<Vec<u8>, String>,
    ) -> bool {
        let current = self.lightbox.as_mut().filter(|_| self.lightbox_id == lightbox_id);
        current
            .map(|lb| lb.on_image_loaded(ask_id, image_name, result))
            .is_some()
    }

    pub(crate) fn open_sheet(&mut self, sheet: ActiveSheet) -> u64 {
        self.leave_pet();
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
                AddPet, Backlog, Event, Issue, JobDetail, Jobs, LaneTail, Limits, Pets, Requests, Settings, Setup, View,
            };
            if matches!(
                (&previous, &sheet),
                (Jobs, JobDetail { .. } | Issue(_))
                    | (View, Backlog(_))
                    | (Settings(_), Limits { .. } | Setup { .. } | Pets(_))
                    | (Pets(_), AddPet(_))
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
        self.focused_ask = None;
        self.confirm_discard = false;
        self.clear_input();
        self.sheet_id
    }

    pub(crate) fn close_sheet(&mut self) {
        self.leave_pet();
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
        self.select_repo(repo);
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
            Some(ActiveSheet::Pets(_) | ActiveSheet::AddPet(_)) => self.pets_busy,
            _ => false,
        }
    }

    pub(crate) fn has_edits(&self) -> bool {
        self.sheet.as_ref().is_some_and(|sheet| self.is_sheet_edited(sheet))
    }

    fn is_sheet_edited(&self, sheet: &ActiveSheet) -> bool {
        match sheet {
            ActiveSheet::NewIssue(form) => {
                !form.body.is_empty()
                    || !form.title.is_empty()
                    || !form.labels.is_empty()
                    || form.enqueue
                    || form.repo != self.default_repo().unwrap_or_default()
            }
            ActiveSheet::Settings(s) => {
                s.url != self.effective_server_url()
                    || s.actor != self.effective_actor()
                    || s.clear_token
                    || !s.token.is_empty()
            }
            ActiveSheet::Issue(s) => s.blockers_input != s.original_blockers,
            ActiveSheet::AddPet(s) => s.shown.is_some() || !s.link.trim().is_empty(),
            _ => false,
        }
    }

    pub(crate) fn dismiss(&mut self) {
        if self.lightbox.take().is_some() || self.confirm_op.take().is_some() {
            return;
        }
        if let Some(ActiveSheet::Pets(sheet)) = &mut self.sheet
            && sheet.asked.take().is_some()
        {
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

    pub(crate) fn current_sheet_id(&self) -> Option<u64> {
        self.sheet.as_ref().map(|_| self.sheet_id)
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
        self.toast.show(message, tone, ToastCause::Notice);
    }

    fn show_read_failure(&mut self, message: String) {
        self.toast.show(message, Tone::Bad, ToastCause::BoardRead);
    }

    pub(crate) fn next_toast_timer(&mut self) -> Option<(u64, Duration)> {
        let toast = self.toast.current()?;
        let armed = self.timed_toast.replace(toast.id) == Some(toast.id);
        (!armed).then(|| (toast.id, toast.timeout()))
    }

    pub(crate) fn toast_at(&self, place: ToastPlace) -> Option<&Toast> {
        let visible = if self.sheet.is_some() {
            ToastPlace::Sheet
        } else {
            ToastPlace::Board
        };
        self.toast.current().filter(|_| place == visible)
    }

    pub(crate) fn snooze_ask(&mut self, ask_id: &str, now_sec: i64) {
        self.snoozed_asks
            .insert(ask_id.to_owned(), now_sec.saturating_add(ASK_SNOOZE_SECS));
        self.clear_ask_input_if(ask_id);
    }

    pub(crate) fn unsnooze_all(&mut self) {
        self.snoozed_asks.clear();
    }

    pub(crate) fn is_ask_snoozed(&self, ask_id: &str, now_sec: i64) -> bool {
        self.snoozed_asks.get(ask_id).is_some_and(|&until| until > now_sec)
    }

    pub(crate) fn prune_expired_snoozes(&mut self, now_sec: i64) -> bool {
        let before = self.snoozed_asks.len();
        self.snoozed_asks.retain(|_, until| *until > now_sec);
        self.snoozed_asks.len() != before
    }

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
        let recent = snapshot
            .recent_done
            .iter()
            .find(|d| d.repo == repo && d.issue == number);
        let done = || recent.into_iter().chain(done_override);
        let repo_paused = self.known_repos().iter().any(|r| r.name == repo && r.paused);
        let title = host
            .map(|i| &i.title)
            .or(fleet.map(|i| &i.title))
            .or(q.and_then(|e| e.title.as_ref()))
            .or(done().find_map(|d| d.title.as_ref()));
        let closed = done().next().is_some();
        let issue_state = host.map(|i| &i.state).or(fleet.map(|i| &i.state));
        let issue_state = issue_state.map_or(if closed { "closed" } else { "open" }, String::as_str);
        let blockers = q.map_or_default(|e| e.blocked_by.iter().map(u64::to_string).collect::<Vec<_>>().join(", "));
        let merged_at = done()
            .map(|d| d.merged_at)
            .find(|&ts| ts > 0 || done_override.is_none());
        IssueSheetState {
            diff: None,
            repo: repo.to_owned(),
            number,
            title: title.map_or_else(|| format!("(issue #{number})"), String::clone),
            body: host
                .map(|i| &i.body)
                .or(fleet.map(|i| &i.body))
                .cloned()
                .unwrap_or_default(),
            stage: q.map(|e| e.stage).or(closed.then_some(IssueStage::Merged)),
            labels: host
                .map(|i| &i.labels)
                .or(fleet.map(|i| &i.labels))
                .cloned()
                .unwrap_or_default(),
            paused: fleet.map_or(repo_paused, |i| i.paused),
            merge_sha: done().find_map(|d| d.merge_sha.clone()),
            merged_at,
            blockers_open: false,
            sections: HashSet::new(),
            state: issue_state.to_owned(),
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

    pub(crate) fn issue_sheet_actions(&self, sheet: &IssueSheetState) -> IssueSheetActions {
        let q = self.find_queue_entry(&sheet.repo, sheet.number);
        issue_sheet_actions(q, &sheet.state, sheet.stage)
    }

    pub(crate) fn find_queue_entry(&self, repo: &str, number: u64) -> Option<&QueueEntry> {
        pick_queue_entry(&self.board.snapshot.queue, repo, number)
    }

    pub(crate) fn find_job(&self, repo: &str, job: &str) -> Option<&JobInfo> {
        let mut jobs = self.board.snapshot.jobs.iter().flatten();
        jobs.find(|j| j.repo == repo && j.job == job)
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

fn apply_load<T>(
    loading: &mut bool,
    error: &mut Option<String>,
    result: Result<T, String>,
    on_ok: impl FnOnce(T),
) -> bool {
    *loading = false;
    *error = result.map(on_ok).err();
    true
}

fn event_seq_bounds(events: &[EventRecord]) -> Option<(i64, i64)> {
    let seqs = events.iter().map(|ev| ev.seq);
    seqs.clone().min().zip(seqs.max())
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
        let (page, failed) = match res {
            Ok(page) => (page, None),
            Err(err) => (Vec::new(), Some(err)),
        };
        let filter = repo.map_or(RepoFilter::All, |name| RepoFilter::One(name.to_owned()));
        self.apply_older_events_response(OlderEventsResponse {
            scope: EventScope::new(filter.view(&self.board.snapshot), EventFilter::All.label(), ""),
            before_seq,
            history_gen: self.board.events_history_gen,
            stale: false,
            exhausted,
            cap_reached,
            next_fallback_limit: None,
            cursor: None,
            reached: None,
            page,
            failed,
        });
    }

    pub(crate) fn job_run_hold_expires_at(&self, repo: &str, job: &str) -> Option<Instant> {
        let key = format!("{repo}/{job}");
        self.job_run_pending.get(&key).and_then(|entry| entry.expires_at)
    }
}

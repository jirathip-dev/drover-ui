mod activity;
mod events;
mod input;
mod jobs;
mod lanes;
mod queue;
mod queue_links;
mod sheets;
mod shell;
mod style;

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use drover_client::{ClientConfig, EventRecord};
use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyDownEvent, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use std::time::Duration;

use crate::model::backend::{BackendEvent, DesktopBackend, SessionEvent};
use crate::model::config::{LaunchConfig, Tab, save_prefs_if_allowed};
use crate::model::controller::{ActiveSheet, BacklogSheetState, EventSheetState, UiState};
use crate::model::fmt::board::event_pr_number;
use crate::model::fmt::{Tone, now_unix_secs, parse_blockers};
use crate::model::keys::{KeyAction, KeyContext, KeyInput, map_key};
use crate::model::updater::{
    AvailableUpdate, BuildInfo, NO_UPDATE_CHECK_ENV, acknowledge_startup_if_pending, recover_interrupted_swaps,
    running_app_bundle_path, should_run_startup_update_check,
};

use self::input::{InputTarget, apply_paste_text, apply_text_key};
use self::style::hsla;

pub(crate) fn launch(config: LaunchConfig) -> Result<(), String> {
    let client_cfg = config.client_config();
    let backend = DesktopBackend::connect(client_cfg, config.cache_path.clone(), config.saved_prefs.done_hours)?;
    let platform = Rc::new(gpui_platform_macos::MacPlatform::new(false));
    Application::with_platform(platform).run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1180.0), px(820.0)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Drover".into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let mut ui_state = UiState::new(
            config.saved_prefs.clone(),
            config.overrides.clone(),
            config.credential.clone(),
        );
        ui_state.session_id = backend.session_id();
        if let Some(warn) = config.startup_warning() {
            ui_state.show_toast(warn, Tone::Warn);
        }
        let prefs_path = config.prefs_path.clone();
        let prefs_can_persist = config.prefs_can_persist;
        cx.open_window(opts, move |window, cx| {
            cx.new(|cx| DroverApp::new(ui_state, backend, prefs_path, prefs_can_persist, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}

pub(crate) struct DroverApp {
    pub(crate) ui: UiState,
    pub(crate) backend: DesktopBackend,
    pub(crate) prefs_path: Option<PathBuf>,
    pub(crate) prefs_can_persist: bool,
    focus_handle: FocusHandle,
    snooze_timer: Option<Task<()>>,
    last_snapshot: Option<std::time::Instant>,
    stale_timer: Option<Task<()>>,
    activity: activity::Activity,
}

impl DroverApp {
    fn new(
        ui: UiState,
        backend: DesktopBackend,
        prefs_path: Option<PathBuf>,
        prefs_can_persist: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        sync_motion(cx);
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                sync_motion(cx);
            }
        })
        .detach();
        if let Some(mut rx) = backend.take_event_receiver() {
            cx.spawn(async move |weak, cx| {
                while let Some(ev) = rx.recv().await {
                    if weak.update(cx, |this, cx| this.on_backend_event(ev, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if weak
                    .update(cx, |this, cx| {
                        if this.ui.needs_periodic_redraw(now_unix_secs()) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let app_bundle = running_app_bundle_path();
        if should_run_startup_update_check(
            &BuildInfo::current(),
            app_bundle.as_deref(),
            std::env::var_os(NO_UPDATE_CHECK_ENV).is_some(),
        ) {
            backend.check_for_updates(true);
        }
        let app = Self {
            ui,
            backend,
            prefs_path,
            prefs_can_persist,
            focus_handle,
            snooze_timer: None,
            last_snapshot: None,
            stale_timer: None,
            activity: activity::Activity::default(),
        };
        if let Some(bundle) = app_bundle.as_deref() {
            drop(acknowledge_startup_if_pending(bundle));
            drop(recover_interrupted_swaps(bundle));
        }
        app
    }

    pub(crate) fn select_tab_view(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.ui.select_tab(tab);
        self.persist_prefs();
        cx.notify();
    }

    pub(crate) fn snooze_ask(&mut self, ask_id: &str, cx: &mut Context<Self>) {
        self.ui.snooze_ask(ask_id, now_unix_secs());
        self.schedule_snooze_redraw(cx);
        cx.notify();
    }

    pub(crate) fn unsnooze_all(&mut self, cx: &mut Context<Self>) {
        self.ui.unsnooze_all();
        self.snooze_timer = None;
        cx.notify();
    }

    fn schedule_snooze_redraw(&mut self, cx: &mut Context<Self>) {
        let now = now_unix_secs();
        if self.ui.prune_expired_snoozes(now) {
            cx.notify();
        }
        let Some(mut wait) = self.ui.next_snooze_expiry_delay(now) else {
            self.snooze_timer = None;
            return;
        };
        self.snooze_timer = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(wait).await;
                match weak.update(cx, |this, cx| {
                    let now = now_unix_secs();
                    if this.ui.prune_expired_snoozes(now) {
                        cx.notify();
                    }
                    this.ui.next_snooze_expiry_delay(now)
                }) {
                    Ok(Some(next)) => wait = next.max(Duration::from_secs(1)),
                    Ok(None) | Err(_) => break,
                }
            }
        }));
    }

    pub(crate) fn persist_prefs(&mut self) {
        if let Some(path) = &self.prefs_path
            && let Err(err) = save_prefs_if_allowed(path, &self.ui.prefs, self.prefs_can_persist)
        {
            self.ui.show_toast(format!("failed to save prefs: {err}"), Tone::Bad);
        }
    }

    pub(crate) fn submit_ask_answer(&mut self, ask_id: &str, choice: &str, cx: &mut Context<Self>) {
        if !self.ui.begin_ask_answer(ask_id) {
            return;
        }
        let actor = self.ui.effective_actor().to_owned();
        self.backend.answer_ask(ask_id.to_owned(), choice.to_owned(), actor);
        cx.notify();
    }

    pub(crate) fn submit_ask_reply(&mut self, ask_id: &str, cx: &mut Context<Self>) {
        match self.ui.resolve_ask_text_reply(ask_id) {
            Ok(Some(choice)) => self.submit_ask_answer(ask_id, &choice, cx),
            Ok(None) => {}
            Err(msg) => {
                self.ui.active_input = Some(InputTarget::AskReply(ask_id.to_owned()));
                self.ui.show_toast(msg, Tone::Warn);
                cx.notify();
            }
        }
    }

    pub(crate) fn open_issue_detail(&mut self, repo: &str, number: u64, cx: &mut Context<Self>) {
        let sheet_id = self.ui.open_issue_sheet_for(repo, number);
        self.backend.load_issue_events(sheet_id, repo.to_owned(), number);
        cx.notify();
    }

    pub(crate) fn open_event_sheet(&mut self, event: EventRecord, cx: &mut Context<Self>) {
        let seq = event.seq;
        let repo = event.repo.clone();
        let pr_num = event_pr_number(&event);
        let sheet_id = self.ui.open_sheet(ActiveSheet::Event(Box::new(EventSheetState {
            event,
            pr_loading: pr_num.is_some(),
            pr: None,
            pr_error: None,
            diff_expanded: false,
            diff_loading: false,
            diff: None,
            diff_error: None,
            raw_json_expanded: false,
        })));
        if let Some(num) = pr_num {
            self.backend.load_event_pr(sheet_id, seq, repo, num);
        }
        cx.notify();
    }

    pub(crate) fn open_lane_tail(&mut self, name: String, cx: &mut Context<Self>) {
        let sheet_id = self.ui.open_lane_tail(name.clone());
        self.watch_tail(sheet_id, cx);
        self.backend.load_lane_tail(sheet_id, name, 140);
        cx.notify();
    }

    pub(crate) fn open_backlog_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.ui.default_repo() else {
            self.ui
                .show_toast("no repositories configured on this server", Tone::Warn);
            cx.notify();
            return;
        };
        self.select_backlog_repo(repo, cx);
    }

    pub(crate) fn select_backlog_repo(&mut self, repo: String, cx: &mut Context<Self>) {
        let sheet_id = self.ui.open_sheet(ActiveSheet::Backlog(BacklogSheetState {
            spike: false,
            repo: repo.clone(),
            search: String::new(),
            loading: true,
            error: None,
            issues: Vec::new(),
            enqueuing: HashSet::new(),
            queued_now: HashSet::new(),
        }));
        self.ui.active_input = Some(InputTarget::BacklogSearch);
        self.backend.load_backlog(sheet_id, repo);
        cx.notify();
    }

    pub(crate) fn open_lightbox(&mut self, ask_id: String, images: Vec<String>, index: usize, cx: &mut Context<Self>) {
        let (lightbox_id, current) = self.ui.open_lightbox(ask_id.clone(), images, index);
        if let Some(name) = current {
            self.backend.load_ask_image(lightbox_id, ask_id, name);
        }
        cx.notify();
    }

    pub(crate) fn step_lightbox(&mut self, delta: isize, cx: &mut Context<Self>) {
        let lightbox_id = self.ui.current_lightbox_id();
        let fetch = if let Some(lb) = &mut self.ui.lightbox {
            lb.step(delta);
            lb.error = None;
            let name = lb.current_image().map(str::to_owned);
            match name {
                Some(img_name) if !lb.loaded.contains_key(&img_name) => {
                    lb.loading = true;
                    Some((lb.ask_id.clone(), img_name))
                }
                _ => {
                    lb.loading = false;
                    None
                }
            }
        } else {
            None
        };
        if let (Some(lightbox_id), Some((ask_id, img_name))) = (lightbox_id, fetch) {
            self.backend.load_ask_image(lightbox_id, ask_id, img_name);
        }
        cx.notify();
    }

    pub(crate) fn submit_settings(&mut self, cx: &mut Context<Self>) {
        let Some(sub) = self.ui.prepare_settings_submission() else {
            return;
        };
        let mut cfg = ClientConfig::new(&sub.url);
        cfg.bearer_token = sub.bearer_token().map(str::to_owned);
        match self.backend.reconnect(cfg) {
            Ok(next_session_id) => {
                self.snooze_timer = None;
                self.ui
                    .apply_settings_reconnect(sub.url, sub.actor, sub.credential, next_session_id);
                self.persist_prefs();
            }
            Err(err) => {
                if let Some(ActiveSheet::Settings(cur)) = &mut self.ui.sheet {
                    cur.error = Some(err);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if !self.ui.update.begin_check() {
            return;
        }
        self.backend.check_for_updates(false);
        cx.notify();
    }

    pub(crate) fn install_update(&mut self, update: AvailableUpdate, cx: &mut Context<Self>) {
        if !self.ui.update.begin_install(&update.tag) {
            return;
        }
        self.backend.install_update(update);
        cx.notify();
    }

    fn fresh(&self) -> bool {
        let b = &self.ui.board;
        b.connection == drover_client::ConnectionState::Live
            && !b.stale
            && b.last_error.is_none()
            && self.last_snapshot.is_some_and(|t| t.elapsed() < snapshot_lifetime())
    }

    fn received_snapshot(&mut self, cx: &mut Context<Self>) {
        self.last_snapshot = Some(std::time::Instant::now());
        self.stale_timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(snapshot_lifetime()).await;
            drop(weak.update(cx, |_, cx| cx.notify()));
        }));
    }

    fn on_backend_event(&mut self, msg: SessionEvent, cx: &mut Context<Self>) {
        match msg.event {
            BackendEvent::UpdateStateChanged(state) => {
                if self.ui.update.apply_backend_state(state) {
                    cx.notify();
                }
                return;
            }
            BackendEvent::UpdateReadyToRelaunch => {
                cx.quit();
                return;
            }
            event => {
                if !self.ui.accepts_session(msg.session_id) {
                    return;
                }
                match event {
                    BackendEvent::BoardUpdated(state) => {
                        if !state.stale
                            && state.snapshot.fetched_at > 0
                            && state.snapshot.fetched_at != self.ui.board.snapshot.fetched_at
                        {
                            self.received_snapshot(cx);
                        }
                        self.ui.apply_board_update(*state);
                    }
                    BackendEvent::RefreshDone => self.ui.loading = false,
                    BackendEvent::OlderEventsLoaded(resp) => self.ui.apply_older_events_response(resp),
                    BackendEvent::SetupRefreshed {
                        sheet_id,
                        applied,
                        result,
                    } => {
                        self.ui.finish_setup_refresh(sheet_id, applied, result);
                    }
                    BackendEvent::MutationFeedback {
                        message,
                        tone,
                        close_sheet,
                    } => {
                        self.ui.apply_mutation_feedback(message, tone, close_sheet);
                    }
                    other => self.handle_action_or_sheet_event(other),
                }
            }
        }
        cx.notify();
    }

    fn finish_ready(&mut self, repo: &str, number: u64, result: Result<(), String>) {
        self.ui.ready_pending.remove(&(repo.to_owned(), number));
        match result {
            Ok(()) => self
                .ui
                .show_toast(format!("{repo} PR #{number} ready for review"), Tone::Ok),
            Err(reason) => self.ui.show_toast(reason, Tone::Bad),
        }
    }

    fn handle_action_or_sheet_event(&mut self, event: BackendEvent) {
        match event {
            BackendEvent::ReadyFinished { repo, number, result } => {
                self.finish_ready(&repo, number, result);
            }
            BackendEvent::AskAnswerFinished { ask_id, result } => {
                self.ui.finish_ask_answer(&ask_id, result);
            }
            BackendEvent::IssueCreateFinished { sheet_id, result } => {
                self.ui.finish_new_issue_submit(sheet_id, result);
            }
            BackendEvent::QueueAddFinished {
                repo,
                issue,
                close_sheet,
                result,
            } => {
                self.ui.finish_queue_add(&repo, issue, close_sheet, result);
            }
            BackendEvent::IssueActionFinished {
                repo,
                issue,
                message,
                tone,
                close_sheet,
            } => {
                self.ui.finish_issue_action(&repo, issue, message, tone, close_sheet);
            }
            BackendEvent::LaneActionFinished {
                name,
                message,
                tone,
                close_sheet,
            } => {
                self.ui.finish_lane_action(&name, message, tone, close_sheet);
            }
            BackendEvent::FleetOpFinished { op_id, message, tone } => {
                self.ui.ops_busy.remove(&op_id);
                self.ui.show_toast(message, tone);
            }
            BackendEvent::JobRunFinished {
                repo,
                job,
                message,
                tone,
                keep_running,
                hold_id,
            } => {
                self.ui
                    .finish_job_run(&repo, &job, message, tone, keep_running, hold_id);
            }
            BackendEvent::JobRunHoldExpired { repo, job, hold_id } => {
                self.ui.expire_job_run_hold(&repo, &job, hold_id);
            }
            BackendEvent::DriveFinished { message, tone } => {
                self.ui.finish_drive(message, tone);
            }
            other => self.handle_sheet_or_lightbox_event(other),
        }
    }

    fn handle_sheet_or_lightbox_event(&mut self, event: BackendEvent) {
        match event {
            BackendEvent::LaneTailLoaded { sheet_id, name, result } => {
                self.receive_tail(sheet_id, &name, result);
            }
            BackendEvent::BacklogLoaded { sheet_id, repo, result } => {
                self.ui.handle_backlog_loaded(sheet_id, &repo, result);
            }
            BackendEvent::EventPrLoaded { sheet_id, seq, result } => {
                self.ui.handle_event_pr_loaded(sheet_id, seq, result);
            }
            BackendEvent::IssueDiffLoaded {
                sheet_id,
                number,
                result,
            } => {
                self.ui.handle_issue_diff_loaded(sheet_id, number, result);
            }
            BackendEvent::EventDiffLoaded { sheet_id, seq, result } => {
                self.ui.handle_event_diff_loaded(sheet_id, seq, result);
            }
            BackendEvent::IssueEventsLoaded {
                sheet_id,
                repo,
                issue,
                events,
                error,
            } => {
                self.ui
                    .handle_issue_events_loaded(sheet_id, &repo, issue, events, error);
            }
            BackendEvent::AskImageLoaded {
                lightbox_id,
                ask_id,
                image_name,
                result,
            } => {
                self.ui
                    .handle_ask_image_loaded(lightbox_id, &ask_id, &image_name, result);
            }
            _ => {}
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.ui.prune_stale_input();
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;
        if self.ui.confirm_discard && !key.eq_ignore_ascii_case("escape") {
            return;
        }
        if let Some(target) = self.ui.active_input.clone()
            && !key.eq_ignore_ascii_case("escape")
        {
            if key.eq_ignore_ascii_case("enter") && !target.is_multiline() {
                self.submit_active_input(&target, cx);
                return;
            }
            if mods.platform && !mods.control && !mods.alt && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                    && self.paste_into_active_input(&target, &text)
                {
                    cx.notify();
                }
                return;
            }
            if self.edit_active_input(
                &target,
                key,
                event.keystroke.key_char.as_deref(),
                mods.platform,
                mods.control,
            ) {
                cx.notify();
            }
            return;
        }

        let input = KeyInput {
            key,
            ctrl: mods.control,
            alt: mods.alt,
            meta: mods.platform,
        };
        let ctx = KeyContext {
            typing: self.ui.active_input.is_some(),
            lightbox_open: self.ui.lightbox.is_some(),
            sheet_open: self.ui.sheet.is_some(),
        };
        if let Some(action) = map_key(input, ctx) {
            self.apply_key_action(action, cx);
        }
    }

    fn submit_active_input(&mut self, target: &InputTarget, cx: &mut Context<Self>) {
        match target {
            InputTarget::AskReply(ask_id) => self.submit_ask_reply(ask_id, cx),
            InputTarget::IssueBlockers => {
                if let Some(ActiveSheet::Issue(s)) = &self.ui.sheet
                    && self.ui.issue_sheet_actions(s).can_queue_act
                {
                    let repo = s.repo.clone();
                    let num = s.number;
                    let nums = parse_blockers(&s.blockers_input, num);
                    let changed = self
                        .ui
                        .find_queue_entry(&repo, num)
                        .is_none_or(|q| q.blocked_by != parse_blockers(&s.original_blockers, num));
                    if changed {
                        self.ui
                            .show_toast("Dependencies changed. Reopen the issue to edit them.", Tone::Warn);
                    } else if nums.is_empty() && !s.blockers_input.trim().is_empty() {
                        self.ui
                            .show_toast("Enter valid issue numbers or clear the field", Tone::Warn);
                    } else if self.ui.begin_issue_action(&repo, num) {
                        let actor = self.ui.effective_actor().to_owned();
                        let sheet_id = self.ui.current_sheet_id();
                        self.backend.queue_set_blockers(repo, num, nums, actor, sheet_id);
                    }
                }
                self.ui.clear_input();
                cx.notify();
            }
            InputTarget::NewIssueTitle | InputTarget::NewIssueLabels => {
                sheets::issue::submit_new_issue(self, cx);
            }
            InputTarget::SettingsUrl | InputTarget::SettingsToken | InputTarget::SettingsActor => {
                self.submit_settings(cx);
            }
            InputTarget::Search | InputTarget::SheetSearch | InputTarget::BacklogSearch | InputTarget::NewIssueBody => {
                self.ui.clear_input();
                cx.notify();
            }
        }
    }

    fn paste_into_active_input(&mut self, target: &InputTarget, text: &str) -> bool {
        let multi = target.is_multiline();
        let Some(buf) = self.input_buffer_mut(target) else {
            return false;
        };
        apply_paste_text(buf, text, multi)
    }

    fn edit_active_input(
        &mut self,
        target: &InputTarget,
        key: &str,
        key_char: Option<&str>,
        meta: bool,
        ctrl: bool,
    ) -> bool {
        let multi = target.is_multiline();
        let Some(buf) = self.input_buffer_mut(target) else {
            return false;
        };
        apply_text_key(buf, key, key_char, meta, ctrl, multi)
    }

    fn input_buffer_mut(&mut self, target: &InputTarget) -> Option<&mut String> {
        match target {
            InputTarget::Search => Some(&mut self.ui.search),
            InputTarget::SheetSearch => Some(&mut self.ui.sheet_search),
            InputTarget::BacklogSearch => match &mut self.ui.sheet {
                Some(ActiveSheet::Backlog(b)) => Some(&mut b.search),
                _ => None,
            },
            InputTarget::AskReply(id) => {
                (!self.ui.ask_submitting.contains(id)).then(|| self.ui.ask_drafts.entry(id.clone()).or_default())
            }
            InputTarget::IssueBlockers => {
                let busy = matches!(
                    &self.ui.sheet,
                    Some(ActiveSheet::Issue(s)) if self.ui.is_issue_action_busy(&s.repo, s.number)
                );
                if busy {
                    return None;
                }
                match &mut self.ui.sheet {
                    Some(ActiveSheet::Issue(s)) => Some(&mut s.blockers_input),
                    _ => None,
                }
            }
            InputTarget::NewIssueTitle => match &mut self.ui.sheet {
                Some(ActiveSheet::NewIssue(s)) if !s.submitting => Some(&mut s.title),
                _ => None,
            },
            InputTarget::NewIssueLabels => match &mut self.ui.sheet {
                Some(ActiveSheet::NewIssue(s)) if !s.submitting => Some(&mut s.labels),
                _ => None,
            },
            InputTarget::NewIssueBody => match &mut self.ui.sheet {
                Some(ActiveSheet::NewIssue(s)) if !s.submitting => Some(&mut s.body),
                _ => None,
            },
            InputTarget::SettingsUrl => match &mut self.ui.sheet {
                Some(ActiveSheet::Settings(s)) => Some(&mut s.url),
                _ => None,
            },
            InputTarget::SettingsToken => match &mut self.ui.sheet {
                Some(ActiveSheet::Settings(s)) => Some(&mut s.token),
                _ => None,
            },
            InputTarget::SettingsActor => match &mut self.ui.sheet {
                Some(ActiveSheet::Settings(s)) => Some(&mut s.actor),
                _ => None,
            },
        }
    }

    fn apply_key_action(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        match action {
            KeyAction::SwitchTab(tab) => {
                self.select_tab_view(tab, cx);
                return;
            }
            KeyAction::FocusFilter => {
                self.ui.select_tab(Tab::Queue);
                self.ui.active_input = Some(InputTarget::Search);
            }
            KeyAction::Refresh => {
                self.ui.loading = true;
                self.backend.refresh();
            }
            KeyAction::BlurInput => self.ui.clear_input(),
            KeyAction::CloseSheet | KeyAction::CloseLightbox => self.ui.dismiss(),
            KeyAction::OpenJobs => {
                self.ui.select_tab(Tab::Queue);
                self.ui.open_sheet(ActiveSheet::Jobs);
                self.persist_prefs();
            }
            KeyAction::LightboxPrev => {
                self.step_lightbox(-1, cx);
                return;
            }
            KeyAction::LightboxNext => {
                self.step_lightbox(1, cx);
                return;
            }
        }
        cx.notify();
    }
}

impl Render for DroverApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::model::theme::SchemeId;
        self.reclaim_tail();
        let palette = if self.ui.prefs.scheme == SchemeId::System
            && matches!(
                window.appearance(),
                gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
            ) {
            SchemeId::CleanLight.palette()
        } else {
            self.ui.palette()
        };
        let main_body = match self.ui.prefs.tab {
            Tab::Queue => queue::render_queue_tab(self, &palette, window.viewport_size().width <= px(560.), cx),
            Tab::Events => events::render_events_tab(self, &palette, cx),
            Tab::Lanes => lanes::render_lanes_tab(self, &palette, cx),
        };

        let mut root = div()
            .id("drover-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .size_full()
            .bg(hsla(palette.bg))
            .text_color(hsla(palette.fg))
            .flex()
            .flex_col()
            .child(shell::render_header(self, &palette, cx))
            .child(shell::render_banners(self, &palette, cx))
            .child(
                div()
                    .id("main-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scroll()
                    .px(px(14.0))
                    .py(px(12.0))
                    .flex()
                    .flex_col()
                    .child(main_body.flex_shrink_0()),
            );

        if let Some(sheet) = sheets::render_active_sheet(self, &palette, cx) {
            root = root.child(sheet);
        }
        if self.ui.confirm_discard {
            root = root.child(sheets::render_discard(&palette, cx));
        }
        if let Some(lb) = &self.ui.lightbox {
            root = root.child(sheets::render_lightbox(lb, &palette, cx));
        }
        root
    }
}

fn snapshot_lifetime() -> Duration {
    Duration::from_secs(u64::try_from(drover_client::presentation::fleet::STALE_SECONDS).unwrap_or_default())
}
fn sync_motion(cx: &mut Context<DroverApp>) {
    let read = cx.background_executor().spawn(async {
        std::process::Command::new("/usr/bin/defaults")
            .args(["read", "com.apple.universalaccess", "reduceMotion"])
            .output()
            .is_ok_and(|out| {
                out.status.success() && matches!(String::from_utf8_lossy(&out.stdout).trim(), "1" | "true" | "YES")
            })
    });
    cx.spawn(async move |weak, cx| {
        let reduce = read.await;
        drop(weak.update(cx, |_, cx| {
            if cx.reduce_motion() != reduce {
                cx.set_reduce_motion(reduce);
                cx.notify();
            }
        }));
    })
    .detach();
}

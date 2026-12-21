//! macOS GPUI desktop application shell, event bridge, keyboard routing, and root view.

mod events;
mod input;
mod jobs;
mod lanes;
mod queue;
mod scene;
mod sheets;
mod shell;
mod style;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use drover_client::{ClientConfig, EventRecord};
use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, Image, ImageFormat, KeyDownEvent, Task, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, size,
};

use crate::model::backend::{BackendEvent, DesktopBackend, SessionEvent};
use crate::model::config::{LaunchConfig, Tab, save_prefs_if_allowed};
use crate::model::controller::{ActiveSheet, BacklogSheetState, EventSheetState, LaneTailState, UiState};
use crate::model::fmt::board::event_pr_number;
use crate::model::fmt::{Tone, now_unix_secs, parse_blockers};
use crate::model::keys::{KeyAction, KeyContext, KeyInput, map_key};
use crate::model::scene::SceneNavGesture;
use crate::model::theme::PackId;
use crate::model::updater::{
    AvailableUpdate, BuildInfo, NO_UPDATE_CHECK_ENV, acknowledge_startup_if_pending, recover_interrupted_swaps,
    running_app_bundle_path, should_run_startup_update_check,
};

use self::input::{InputTarget, apply_paste_text, apply_text_key};
use self::style::{MONO_FONT, hsla};

const SCENE_ANIM_TICK: Duration = Duration::from_millis(125);
const SCENE_IMAGE_CACHE_MAX: usize = 256;

/// Launches the native macOS GPUI desktop window.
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
                title: Some("drover".into()),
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

/// Root GPUI view entity for `drover-desktop`.
pub(crate) struct DroverApp {
    pub(crate) ui: UiState,
    pub(crate) backend: DesktopBackend,
    pub(crate) prefs_path: Option<PathBuf>,
    pub(crate) prefs_can_persist: bool,
    pub(crate) scene_nav: SceneNavGesture,
    focus_handle: FocusHandle,
    snooze_timer: Option<Task<()>>,
    scene_started_at: Instant,
    scene_anim_timer: Option<Task<()>>,
    scene_images: HashMap<String, Arc<Image>>,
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
        let mut app = Self {
            ui,
            backend,
            prefs_path,
            prefs_can_persist,
            scene_nav: SceneNavGesture::default(),
            focus_handle,
            snooze_timer: None,
            scene_started_at: Instant::now(),
            scene_anim_timer: None,
            scene_images: HashMap::new(),
        };
        app.sync_scene_animation(cx);
        if let Some(bundle) = app_bundle.as_deref() {
            drop(acknowledge_startup_if_pending(bundle));
            drop(recover_interrupted_swaps(bundle));
        }
        app
    }

    pub(crate) fn scene_elapsed_ms(&self) -> u128 {
        self.scene_started_at.elapsed().as_millis()
    }

    pub(crate) fn scene_image(&mut self, key: String, build: impl FnOnce() -> Option<String>) -> Option<Arc<Image>> {
        if let Some(cached) = self.scene_images.get(&key) {
            return Some(Arc::clone(cached));
        }
        let svg = build()?;
        if self.scene_images.len() >= SCENE_IMAGE_CACHE_MAX {
            self.scene_images.clear();
        }
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        self.scene_images.insert(key, Arc::clone(&image));
        Some(image)
    }

    pub(crate) fn sync_scene_animation(&mut self, cx: &mut Context<Self>) {
        let should_animate = self.ui.prefs.scene_open && self.ui.prefs.pack.has_scene();
        if !should_animate {
            self.scene_anim_timer = None;
            return;
        }
        if self.scene_anim_timer.is_some() {
            return;
        }
        self.scene_anim_timer = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(SCENE_ANIM_TICK).await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if this.ui.prefs.scene_open && this.ui.prefs.pack.has_scene() {
                            cx.notify();
                            true
                        } else {
                            this.scene_anim_timer = None;
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(crate) fn toggle_scene_view(&mut self, cx: &mut Context<Self>) {
        self.ui.toggle_scene();
        self.persist_prefs();
        self.sync_scene_animation(cx);
        cx.notify();
    }

    pub(crate) fn select_tab_view(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.ui.select_tab(tab);
        self.persist_prefs();
        self.sync_scene_animation(cx);
        cx.notify();
    }

    pub(crate) fn set_pack(&mut self, pack: PackId, cx: &mut Context<Self>) {
        self.ui.prefs.pack = pack;
        self.scene_images.clear();
        self.persist_prefs();
        self.sync_scene_animation(cx);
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
        let sheet_id = self.ui.open_sheet(ActiveSheet::LaneTail(LaneTailState {
            name: name.clone(),
            loading: true,
            tail: None,
            error: None,
            kill_confirm: false,
        }));
        self.backend.load_lane_tail(sheet_id, name);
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
                    BackendEvent::BoardUpdated(state) => self.ui.apply_board_update(*state),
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

    fn handle_action_or_sheet_event(&mut self, event: BackendEvent) {
        match event {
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
                self.ui.handle_lane_tail_loaded(sheet_id, &name, result);
            }
            BackendEvent::BacklogLoaded { sheet_id, repo, result } => {
                self.ui.handle_backlog_loaded(sheet_id, &repo, result);
            }
            BackendEvent::EventPrLoaded { sheet_id, seq, result } => {
                self.ui.handle_event_pr_loaded(sheet_id, seq, result);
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
        if let Some(target) = self.ui.active_input.clone() {
            if key.eq_ignore_ascii_case("escape") {
                self.ui.clear_input();
                cx.notify();
                return;
            }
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
            typing: false,
            lightbox_open: self.ui.lightbox.is_some(),
            sheet_open: self.ui.sheet.is_some(),
            scene_open: self.ui.prefs.scene_open,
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
                    if self.ui.begin_issue_action(&repo, num) {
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
            InputTarget::Search | InputTarget::BacklogSearch | InputTarget::NewIssueBody => {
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
            KeyAction::ToggleScene => {
                self.toggle_scene_view(cx);
                return;
            }
            KeyAction::FocusFilter => {
                self.ui.select_tab(Tab::Queue);
                self.ui.active_input = Some(InputTarget::Search);
                self.sync_scene_animation(cx);
            }
            KeyAction::Refresh => {
                self.ui.loading = true;
                self.backend.refresh();
            }
            KeyAction::BlurInput => self.ui.clear_input(),
            KeyAction::CloseSheet => self.ui.close_sheet(),
            KeyAction::CloseLightbox => self.ui.lightbox = None,
            KeyAction::LightboxPrev => {
                self.step_lightbox(-1, cx);
                return;
            }
            KeyAction::LightboxNext => {
                self.step_lightbox(1, cx);
                return;
            }
            KeyAction::ScenePrevRepo => self.ui.step_scene_repo(-1),
            KeyAction::SceneNextRepo => self.ui.step_scene_repo(1),
        }
        cx.notify();
    }
}

impl Render for DroverApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.ui.palette();
        let main_body = if self.ui.prefs.scene_open {
            scene::render_scene_view(self, &palette, cx)
        } else {
            match self.ui.prefs.tab {
                Tab::Queue => queue::render_queue_tab(self, &palette, cx),
                Tab::Events => events::render_events_tab(self, &palette, cx),
                Tab::Lanes => lanes::render_lanes_tab(self, &palette, cx),
                Tab::Jobs => jobs::render_jobs_tab(self, &palette, cx),
            }
        };

        let mut root = div()
            .id("drover-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .size_full()
            .bg(hsla(palette.bg))
            .text_color(hsla(palette.fg))
            .font_family(MONO_FONT)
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
                    .when_some(shell::render_asks_banner(self, &palette, cx), ParentElement::child)
                    .child(main_body),
            )
            .child(shell::render_bottom_nav(self, &palette, cx));

        if let Some(sheet) = sheets::render_active_sheet(self, &palette, cx) {
            root = root.child(sheet);
        }
        if let Some(lb) = &self.ui.lightbox {
            root = root.child(sheets::render_lightbox(lb, &palette, cx));
        }
        root
    }
}

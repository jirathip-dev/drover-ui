mod activity;
mod events;
mod fleet;
mod jobs;
mod lanes;
mod menubar;
mod pets;
mod queue;
mod queue_links;
mod sheets;
mod shell;
mod style;

use std::path::PathBuf;
use std::rc::Rc;

use drover_client::{ClientConfig, EventRecord};
use drover_presentation::{look::TabBar, overview::Overview, pets::Picture, row_pets};
use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyDownEvent, ScrollHandle, Task, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowOptions, div, px, size,
};
use std::time::Duration;

use crate::model::backend::{BackendEvent, DesktopBackend, SessionEvent};
use crate::model::config::{LaunchConfig, Tab, save_prefs_if_allowed};
use crate::model::controller::{ActiveSheet, InputTarget, UiState};
use crate::model::fmt::board::event_pr_number;
use crate::model::fmt::{Tone, now_unix_secs};
use crate::model::keys::{KeyAction, KeyContext, KeyInput, apply_paste_text, apply_text_key, map_key};
use crate::model::theme::{Palette, SchemeId};
use crate::model::updater::{
    AvailableUpdate, BuildInfo, NO_UPDATE_CHECK_ENV, acknowledge_startup_if_pending, recover_interrupted_swaps,
    running_app_bundle_path, should_run_startup_update_check,
};

use self::style::{Ui, hsla};

pub(crate) fn launch(config: LaunchConfig) -> Result<(), String> {
    let client_cfg = config.client_config();
    let backend = DesktopBackend::connect(client_cfg, config.cache_path.clone(), config.saved_prefs.done_hours)?;
    let platform = Rc::new(gpui_platform_macos::MacPlatform::new(false));
    let application = Application::with_platform(platform);
    application.on_reopen(menubar::open_main);
    application.run(move |cx: &mut App| {
        cx.on_window_closed(menubar::window_closed).detach();
        let mut ui_state = UiState::new(
            config.saved_prefs.clone(),
            config.overrides.clone(),
            config.credential.clone(),
        );
        ui_state.session_id = backend.session_id();
        if let Some(warn) = config.startup_warning() {
            ui_state.show_toast(warn, Tone::Bad);
        }
        let app = cx.new(|cx| DroverApp::new(ui_state, backend, config.prefs_path, config.prefs_can_persist, cx));
        menubar::install(app, cx);
        menubar::open_main(cx);
    });
    Ok(())
}

const MIN_WINDOW: gpui::Size<gpui::Pixels> = size(px(480.), px(400.));

pub(super) fn main_window_options(size: gpui::Size<gpui::Pixels>, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        titlebar: Some(TitlebarOptions {
            title: Some("Drover".into()),
            ..TitlebarOptions::default()
        }),
        window_min_size: Some(MIN_WINDOW),
        ..WindowOptions::default()
    }
}

pub(crate) struct DroverApp {
    ui: UiState,
    backend: DesktopBackend,
    prefs_path: Option<PathBuf>,
    prefs_can_persist: bool,
    window_size: gpui::Size<gpui::Pixels>,
    focus_handle: FocusHandle,
    snooze_timer: Option<Task<()>>,
    toast_timer: Option<Task<()>>,
    last_snapshot: Option<std::time::Instant>,
    stale_timer: Option<Task<()>>,
    activity: activity::Activity,
    scroll: ScrollHandle,
    scrolled_tab: Tab,
    tab_bar: TabBar,
    bar_turns: usize,
    pets: pets::Gallery,
    started: std::time::Instant,
}

impl DroverApp {
    fn new(
        ui: UiState,
        backend: DesktopBackend,
        prefs_path: Option<PathBuf>,
        prefs_can_persist: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(mut rx) = backend.take_event_receiver() {
            cx.spawn(async move |weak, cx| {
                while let Some(ev) = rx.recv().await
                    && weak.update(cx, |this, cx| this.on_backend_event(ev, cx)).is_ok()
                {}
            })
            .detach();
        }
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let tick = weak.update(cx, |this, cx| {
                    if this.ui.needs_periodic_redraw(now_unix_secs()) {
                        cx.notify();
                    }
                });
                if tick.is_err() {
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
        cx.observe_self(Self::time_toast).detach();
        let mut app = Self {
            ui,
            backend,
            prefs_path,
            prefs_can_persist,
            window_size: size(px(1180.0), px(820.0)),
            focus_handle: cx.focus_handle(),
            snooze_timer: None,
            toast_timer: None,
            last_snapshot: None,
            stale_timer: None,
            activity: activity::Activity::default(),
            scroll: ScrollHandle::new(),
            scrolled_tab: Tab::default(),
            tab_bar: TabBar::default(),
            bar_turns: 0,
            pets: pets::Gallery::default(),
            started: std::time::Instant::now(),
        };
        if let Some(bundle) = app_bundle.as_deref() {
            drop(acknowledge_startup_if_pending(bundle));
            drop(recover_interrupted_swaps(bundle));
        }
        app.time_toast(cx);
        app
    }

    fn follow_scroll(&mut self, cx: &mut Context<Self>) {
        if self.scrolled_tab != self.ui.prefs.tab {
            self.scrolled_tab = self.ui.prefs.tab;
            self.scroll.set_offset(gpui::Point::default());
        }
        let (offset, furthest) = (-self.scroll.offset().y, self.scroll.max_offset().y);
        let bar = self.tab_bar.scrolled(offset.into(), furthest.into());
        let turned = bar.small != self.tab_bar.small;
        let changed = turned || bar.under_title != self.tab_bar.under_title;
        self.bar_turns += usize::from(turned);
        self.tab_bar = bar;
        if changed {
            cx.notify();
        }
    }

    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        sync_motion(cx);
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                sync_motion(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, _| this.window_size = window.viewport_size())
            .detach();
    }

    fn refresh_board(&mut self, cx: &mut Context<Self>) {
        if !self.ui.loading {
            self.ui.loading = true;
            self.backend.refresh();
            cx.notify();
        }
    }

    fn select_tab_view(&mut self, tab: Tab) {
        self.ui.select_tab(tab);
        self.persist_prefs();
    }

    fn snooze_ask(&mut self, ask_id: &str, cx: &mut Context<Self>) {
        self.ui.snooze_ask(ask_id, now_unix_secs());
        self.snooze_timer = self.next_snooze_expiry().map(|mut wait| {
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor().timer(wait).await;
                    let next = weak.update(cx, |this, cx| {
                        cx.notify();
                        this.next_snooze_expiry()
                    });
                    let Ok(Some(next)) = next else {
                        break;
                    };
                    wait = next.max(Duration::from_secs(1));
                }
            })
        });
    }

    fn time_toast(&mut self, cx: &mut Context<Self>) {
        let Some((id, timeout)) = self.ui.next_toast_timer() else {
            return;
        };
        self.toast_timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(timeout).await;
            drop(weak.update(cx, |this, cx| {
                if this.ui.toast.expire(id) {
                    cx.notify();
                }
            }));
        }));
    }

    fn next_snooze_expiry(&mut self) -> Option<Duration> {
        let now = now_unix_secs();
        self.ui.prune_expired_snoozes(now);
        self.ui.next_snooze_expiry_delay(now)
    }

    fn unsnooze_all(&mut self) {
        self.ui.unsnooze_all();
        self.snooze_timer = None;
    }

    fn persist_prefs(&mut self) {
        if let Some(path) = &self.prefs_path
            && let Err(err) = save_prefs_if_allowed(path, &self.ui.prefs, self.prefs_can_persist)
        {
            self.ui.show_toast(format!("failed to save prefs: {err}"), Tone::Bad);
        }
    }

    fn actor(&self) -> String {
        self.ui.effective_actor().to_owned()
    }

    fn submit_ask_answer(&mut self, ask_id: &str, choice: &str) {
        if self.ui.begin_ask_answer(ask_id) {
            self.backend
                .answer_ask(ask_id.to_owned(), choice.to_owned(), self.actor());
        }
    }

    fn submit_ask_reply(&mut self, ask_id: &str) {
        match self.ui.resolve_ask_text_reply(ask_id) {
            Ok(Some(choice)) => self.submit_ask_answer(ask_id, &choice),
            Ok(None) => {}
            Err(msg) => {
                self.ui.active_input = Some(InputTarget::AskReply(ask_id.to_owned()));
                self.ui.show_toast(msg, Tone::Bad);
            }
        }
    }

    fn submit_blockers(&mut self) {
        if let Some((repo, num, blockers)) = self.ui.begin_blockers_edit() {
            let sheet_id = self.ui.current_sheet_id();
            self.backend
                .queue_set_blockers(repo, num, blockers, self.actor(), sheet_id);
        }
        self.ui.clear_input();
    }

    fn submit_new_issue(&mut self) {
        if let Some((repo, req, sheet_id)) = self.ui.begin_new_issue_submit() {
            self.backend.create_issue(repo, req, Some(sheet_id));
        }
    }

    fn enqueue_issue(&mut self, repo: &str, number: u64, close_sheet: Option<u64>) {
        if self.ui.begin_issue_enqueue(repo, number) {
            self.backend
                .queue_add(repo.to_owned(), number, self.actor(), close_sheet);
        }
    }

    fn set_repo_paused(&self, repo: &str, paused: bool) {
        self.backend.set_repo_paused(repo.to_owned(), paused, self.actor());
    }

    fn drive(&mut self, repo: Option<String>) {
        if self.ui.begin_drive() {
            self.backend.drive(repo);
        }
    }

    fn control_lane(&mut self, kill: bool) {
        if self.ui.review_lane_tail_change() {
            return self.refresh_tail(false);
        }
        let run = match &self.ui.sheet {
            Some(ActiveSheet::LaneTail(lane)) if lane.run.controllable(&self.ui.board.snapshot.lanes) => {
                lane.run.clone()
            }
            _ => return,
        };
        if self.fresh() && self.ui.begin_lane_action(&run.name) {
            let sheet_id = self.ui.current_sheet_id();
            self.backend.lane_control(run, kill, self.actor(), sheet_id);
        }
    }

    fn open_issue_detail(&mut self, repo: &str, number: u64) {
        let sheet_id = self.ui.open_issue_sheet_for(repo, number);
        self.backend.load_issue_events(sheet_id, repo.to_owned(), number);
    }

    fn open_event_sheet(&mut self, event: EventRecord) {
        let (seq, repo, number) = (event.seq, event.repo.clone(), event_pr_number(&event));
        let sheet_id = self.ui.open_event_sheet(event, number.is_some());
        if let Some(number) = number {
            self.backend.load_event_pr(sheet_id, seq, repo, number);
        }
    }

    fn open_lane_tail(&mut self, name: &str, cx: &mut Context<Self>) {
        let sheet_id = self.ui.open_lane_tail(name.to_owned());
        self.watch_tail(sheet_id, cx);
        self.backend.load_lane_tail(sheet_id, name.to_owned(), 140);
    }

    fn open_backlog_sheet(&mut self) {
        match self.ui.default_repo() {
            Some(repo) => self.select_backlog_repo(&repo),
            None => self
                .ui
                .show_toast("no repositories configured on this server", Tone::Bad),
        }
    }

    fn select_backlog_repo(&mut self, repo: &str) {
        let sheet_id = self.ui.open_backlog_sheet(repo.to_owned());
        self.backend.load_backlog(sheet_id, repo.to_owned());
    }

    fn open_lightbox(&mut self, ask_id: &str, images: Vec<String>, index: usize) {
        let (lightbox_id, current) = self.ui.open_lightbox(ask_id.to_owned(), images, index);
        if let Some(name) = current {
            self.backend.load_ask_image(lightbox_id, ask_id.to_owned(), name);
        }
    }

    fn step_lightbox(&mut self, delta: isize) {
        if let Some((lightbox_id, ask_id, image)) = self.ui.step_lightbox(delta) {
            self.backend.load_ask_image(lightbox_id, ask_id, image);
        }
    }

    fn submit_settings(&mut self, cx: &mut Context<Self>) {
        let Some(sub) = self.ui.prepare_settings_submission() else {
            return;
        };
        let mut cfg = ClientConfig::new(&sub.url);
        cfg.bearer_token = sub.bearer_token().map(str::to_owned);
        match self.backend.reconnect(cfg) {
            Ok(session_id) => {
                self.snooze_timer = None;
                self.forget_pets(cx);
                self.ui
                    .apply_settings_reconnect(sub.url, sub.actor, sub.credential, session_id);
                self.persist_prefs();
            }
            Err(err) => {
                if let Some(ActiveSheet::Settings(form)) = &mut self.ui.sheet {
                    form.error = Some(err);
                }
            }
        }
    }

    fn check_for_updates(&mut self) {
        if self.ui.update.begin_check() {
            self.backend.check_for_updates(false);
        }
    }

    fn install_update(&mut self, update: &AvailableUpdate) {
        if self.ui.update.begin_install(&update.tag) {
            self.backend.install_update(update.clone());
        }
    }

    fn window_palette(&self, window: &Window) -> Palette {
        let light = matches!(
            window.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        );
        if self.ui.prefs.scheme == SchemeId::System && light {
            SchemeId::CleanLight.palette()
        } else {
            self.ui.palette()
        }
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
        let app_wide = matches!(msg.event, BackendEvent::UpdateStateChanged(_));
        match msg.event {
            BackendEvent::UpdateReadyToRelaunch => return cx.quit(),
            _ if !app_wide && !self.ui.accepts_session(msg.session_id) => return,
            BackendEvent::LaneTailLoaded { sheet_id, name, result } => self.receive_tail(sheet_id, &name, result),
            BackendEvent::BoardUpdated(state) => {
                let was_fresh = self.fresh();
                let fetched_at = state.snapshot.fetched_at;
                if !state.stale && fetched_at > 0 && fetched_at != self.ui.board.snapshot.fetched_at {
                    self.received_snapshot(cx);
                }
                self.ui.apply_board_update(*state);
                if !was_fresh && self.fresh() {
                    self.pets.retry_missing();
                }
            }
            BackendEvent::PetSheetLoaded { sheet, result } => self.receive_pet(sheet, result.ok().as_deref(), cx),
            BackendEvent::PetFileRead { sheet_id, result } => self.receive_pet_file(sheet_id, result, cx),
            event => self.ui.apply_backend_event(event),
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.ui.prune_stale_input();
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;
        if key.eq_ignore_ascii_case("escape") || (self.ui.active_input.is_none() && !self.ui.confirm_discard) {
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
                self.apply_key_action(action);
            }
        } else if let Some(target) = self.ui.active_input.clone().filter(|_| !self.ui.confirm_discard) {
            let multi = target.is_multiline();
            if key.eq_ignore_ascii_case("enter") && !multi {
                self.submit_input(&target, cx);
            } else if let Some(buf) = self.ui.input_mut(&target) {
                if mods.platform && !mods.control && !mods.alt && key.eq_ignore_ascii_case("v") {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        apply_paste_text(buf, &text, multi);
                    }
                } else {
                    let typed = event.keystroke.key_char.as_deref();
                    apply_text_key(buf, key, typed, mods.platform, mods.control, multi);
                }
            }
        }
        cx.notify();
    }

    fn submit_input(&mut self, target: &InputTarget, cx: &mut Context<Self>) {
        match target {
            InputTarget::AskReply(ask_id) => self.submit_ask_reply(ask_id),
            InputTarget::IssueBlockers => self.submit_blockers(),
            InputTarget::NewIssueTitle | InputTarget::NewIssueLabels => self.submit_new_issue(),
            InputTarget::PetLink => self.submit_pet_link(),
            InputTarget::SettingsUrl | InputTarget::SettingsToken | InputTarget::SettingsActor => {
                self.submit_settings(cx);
            }
            InputTarget::Search | InputTarget::SheetSearch | InputTarget::BacklogSearch | InputTarget::NewIssueBody => {
                self.ui.clear_input();
            }
        }
    }

    fn apply_key_action(&mut self, action: KeyAction) {
        match action {
            KeyAction::SwitchTab(tab) => self.select_tab_view(tab),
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
                self.select_tab_view(Tab::Queue);
                self.ui.open_sheet(ActiveSheet::Jobs);
            }
            KeyAction::LightboxPrev => self.step_lightbox(-1),
            KeyAction::LightboxNext => self.step_lightbox(1),
        }
    }
}

impl Render for DroverApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reclaim_tail();
        cx.on_next_frame(window, |this, _, cx| {
            this.follow_scroll(cx);
            this.follow_events(cx);
        });
        let palette = self.window_palette(window);
        let tab = self.ui.prefs.tab;
        let screen = (tab == Tab::Fleet).then(|| Overview::new(&self.ui.board.snapshot));
        let pictures: Vec<Picture> = match (&screen, tab) {
            (Some(screen), _) => screen.pictures().cloned().collect(),
            (None, Tab::Queue | Tab::Lanes) => row_pets::pictures(&self.ui.board.snapshot),
            _ => Vec::new(),
        };
        self.gather_pets(&pictures, cx);
        self.gather_sheet_pets(cx);
        let clock = self.pet_clock(window, cx);
        let ui = Ui {
            app: self,
            s: &self.ui,
            p: &palette,
            cx,
            now: now_unix_secs(),
            clock,
        };
        let main_body = match tab {
            Tab::Fleet => ui.fleet_tab(screen.unwrap_or_default(), window),
            Tab::Queue => ui.queue_tab(window.viewport_size().width <= px(560.)),
            Tab::Events => ui.events_tab(),
            Tab::Lanes => ui.lanes_tab(),
        };
        let main = div()
            .id("main-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(16.))
            .pt(px(shell::HEADER_HEIGHT + 6.))
            .pb(px(shell::BELOW_LAST_ROW))
            .flex()
            .flex_col()
            .children(ui.banner())
            .child(main_body.flex_shrink_0());
        div()
            .id("drover-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .size_full()
            .bg(hsla(palette.bg))
            .text_color(hsla(palette.fg))
            .child(main)
            .children(ui.fades())
            .child(ui.header())
            .child(ui.tab_bar())
            .children(ui.floating_toast())
            .children(ui.active_sheet())
            .children(self.ui.confirm_discard.then(|| ui.discard_prompt()))
            .children(self.ui.lightbox.as_ref().map(|lb| ui.lightbox(lb)))
    }
}

fn snapshot_lifetime() -> Duration {
    Duration::from_secs(u64::try_from(drover_presentation::fleet::STALE_SECONDS).unwrap_or_default())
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

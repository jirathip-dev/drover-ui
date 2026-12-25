use std::time::{Duration, Instant};

use drover_client::icons::Icon;
use drover_presentation::overview::Opens;
use drover_presentation::pets::{self, Act, Picture};
use gpui::prelude::*;
use gpui::{
    ActivationPolicy, AnyWindowHandle, App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, Global,
    KeyDownEvent, MouseButton, SharedString, Stateful, Window, WindowBounds, WindowId, WindowKind, WindowOptions, div,
    point, px, relative, size,
};
use tray_icon::{Icon as TrayImage, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::model::config::Tab;
use crate::model::fmt::{Tone, now_unix_secs};
use crate::model::login_item::LoginItem;
use crate::model::menubar::{
    Anchor, Badge, Command, FOOTER_HEIGHT, HEADER_HEIGHT, LABEL_HEIGHT, LINE_HEIGHT, LIST_PAD, LaneLine, MENU_LINE,
    MENU_PAD, MENU_RULE, MENU_TOP, MenuKey, NEED_GAP, NEED_HEIGHT, NOTE_HEIGHT, NeedCard, POPOVER_WIDTH, Popover,
    PopoverToggle, QUOTA_HEIGHT, QUOTA_PAD, QUOTAS_PER_LINE, Quota, ToggleAction, dock_hidden, menu_height, menu_key,
    quits_after_close, template_rgba,
};
use crate::model::theme::Palette;
use crate::model::updater::running_app_bundle_path;

use super::DroverApp;
use super::fleet::{GLOW, call, cloud};
use super::style::{Tip, between, col, glyph, hsla, lifted, row, tone_hsla, txt};

const STATUS_SVG: &[u8] = include_bytes!("../../../../assets/logo/drover-menubar.svg");
const ICON_PIXELS_PER_POINT: f64 = 4.0;
const EDGE: f32 = 10.0;
const CARD: i16 = 14;
const MENU_WIDTH: f32 = 218.0;

struct Desktop {
    app: Entity<DroverApp>,
    started: Instant,
    main: Option<AnyWindowHandle>,
    main_opening: bool,
    popover: Option<AnyWindowHandle>,
    toggle: PopoverToggle,
    tray: Option<TrayIcon>,
    badge: Option<Badge>,
}

impl Global for Desktop {}

pub(super) fn install(app: Entity<DroverApp>, cx: &mut App) {
    let (clicks, mut clicked) = tokio::sync::mpsc::unbounded_channel();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button_state: MouseButtonState::Down,
            ..
        } = event
        {
            clicks.send(()).unwrap_or_default();
        }
    }));
    let tray = status_image(false, cx).and_then(|icon| {
        TrayIconBuilder::new()
            .with_autosave_name("drover")
            .with_icon_templated(icon)
            .build()
            .map_err(|err| err.to_string())
    });
    let tray = match tray {
        Ok(tray) => Some(tray),
        Err(err) => {
            app.update(cx, |app, cx| {
                app.ui
                    .show_toast(format!("menu bar item unavailable: {err}"), Tone::Bad);
                cx.notify();
            });
            None
        }
    };
    cx.observe(&app, |_, cx| sync_badge(cx)).detach();
    cx.set_global(Desktop {
        app,
        started: Instant::now(),
        main: None,
        main_opening: false,
        popover: None,
        toggle: PopoverToggle::default(),
        tray,
        badge: None,
    });
    sync_badge(cx);
    cx.spawn(async move |cx| {
        while clicked.recv().await.is_some() {
            cx.update(toggle_popover);
        }
    })
    .detach();
}

fn status_image(dimmed: bool, cx: &App) -> Result<TrayImage, String> {
    let image = cx
        .svg_renderer()
        .render_single_frame(STATUS_SVG, 1.0)
        .map_err(|err| err.to_string())?;
    let extent = image.size(0).map(|edge| u32::try_from(edge.0).unwrap_or_default());
    let rgba = template_rgba(image.as_bytes(0).unwrap_or_default(), dimmed);
    TrayImage::from_rgba_with_scale(rgba, extent.width, extent.height, ICON_PIXELS_PER_POINT)
        .map_err(|err| err.to_string())
}

fn sync_badge(cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    let app = desktop.app.read(cx);
    let badge = Badge::project(&app.ui.board, app.fresh(), now_unix_secs());
    if desktop.badge.as_ref() == Some(&badge) {
        return;
    }
    if let Some(tray) = &desktop.tray {
        tray.set_title(badge.title());
        drop(tray.set_tooltip(Some(&badge.tooltip)));
        let was_dimmed = desktop.badge.as_ref().is_some_and(|old| old.dimmed);
        if badge.dimmed != was_dimmed
            && let Ok(icon) = status_image(badge.dimmed, cx)
        {
            drop(tray.set_icon_templated(Some(icon)));
        }
    }
    cx.global_mut::<Desktop>().badge = Some(badge);
}

pub(super) fn is_main_open(cx: &App) -> bool {
    cx.try_global::<Desktop>().is_some_and(|desktop| desktop.main.is_some())
}

pub(super) fn open_main(cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    let (app, main, opening) = (desktop.app.clone(), desktop.main, desktop.main_opening);
    cx.set_activation_policy(ActivationPolicy::Regular);
    let shown = main.is_some_and(|main| main.update(cx, |_, window, _| window.activate_window()).is_ok());
    if !shown && !opening {
        cx.global_mut::<Desktop>().main_opening = true;
        let options = super::main_window_options(app.read(cx).window_size, cx);
        let opened = cx.open_window(options, move |window, cx| {
            app.update(cx, |app, cx| app.attach_window(window, cx));
            cx.global_mut::<Desktop>().main = Some(window.window_handle());
            app
        });
        cx.spawn(async move |cx| {
            let result = opened.await;
            cx.update(|cx| cx.global_mut::<Desktop>().main_opening = false);
            result
        })
        .detach_and_log_err(cx);
    }
    cx.activate(true);
}

pub(super) fn window_closed(cx: &mut App, id: WindowId) {
    let open_windows = cx.windows().len();
    if cx.try_global::<Desktop>().is_none() {
        if open_windows == 0 {
            cx.quit();
        }
        return;
    }
    let desktop = cx.global_mut::<Desktop>();
    if desktop.popover.is_some_and(|popover| popover.window_id() == id) {
        desktop.popover = None;
        desktop.toggle.closed();
    }
    if desktop.main.is_some_and(|main| main.window_id() == id) {
        desktop.main = None;
    }
    if quits_after_close(open_windows, desktop.tray.is_some()) {
        cx.quit();
    } else {
        sync_dock(cx);
    }
}

fn sync_dock(cx: &mut App) {
    let desktop = cx.global::<Desktop>();
    let hidden = dock_hidden(
        desktop.app.read(cx).ui.prefs.hide_dock_when_closed,
        desktop.main.is_some() || desktop.main_opening,
        desktop.tray.is_some(),
    );
    cx.set_activation_policy(if hidden {
        ActivationPolicy::Accessory
    } else {
        ActivationPolicy::Regular
    });
}

fn toggle_popover(cx: &mut App) {
    let desktop = cx.global_mut::<Desktop>();
    let now = desktop.started.elapsed();
    match desktop.toggle.click(now) {
        ToggleAction::Open => open_popover(cx),
        ToggleAction::Close => {
            if let Some(popover) = desktop.popover {
                drop(popover.update(cx, |_, window, _| window.remove_window()));
            }
        }
        ToggleAction::Ignore => {}
    }
}

fn anchor(desktop: &Desktop, cx: &App) -> Option<Anchor> {
    let main_thread = objc2::MainThreadMarker::new()?;
    let item = desktop.tray.as_ref()?.ns_status_item()?.button(main_thread)?.window()?;
    let (frame, screen) = (item.frame(), item.screen()?.frame());
    let primary = cx.primary_display()?.bounds().size.height.to_f64();
    Some(Anchor {
        center_x: frame.origin.x + frame.size.width / 2.0,
        bottom_y: primary - frame.origin.y,
        screen_left: screen.origin.x,
        screen_right: screen.origin.x + screen.size.width,
        screen_bottom: primary - screen.origin.y,
    })
}

fn open_popover(cx: &mut App) {
    let desktop = cx.global::<Desktop>();
    let app = desktop.app.clone();
    let Some(anchor) = anchor(desktop, cx) else {
        cx.global_mut::<Desktop>().toggle.closed();
        open_main(cx);
        return;
    };
    let (x, y) = anchor.popover_origin();
    let max_height = gpui::Pixels::from(anchor.max_height()).as_f32();
    let height = project(&app, cx).height(false).min(max_height);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(x.into(), y.into()),
            size(px(POPOVER_WIDTH), px(height)),
        ))),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let desktop = cx.global_mut::<Desktop>();
        if desktop.toggle.is_open() {
            desktop.popover = Some(window.window_handle());
        } else {
            window.remove_window();
        }
        cx.new(|cx| FleetPopover::new(app, height, max_height, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opened.await;
        if result.is_err() {
            cx.update(|cx| cx.global_mut::<Desktop>().toggle.closed());
        }
        result
    })
    .detach_and_log_err(cx);
}

fn project(app: &Entity<DroverApp>, cx: &App) -> Popover {
    let app = app.read(cx);
    Popover::project(&app.ui.board, app.fresh(), now_unix_secs())
}

struct FleetPopover {
    app: Entity<DroverApp>,
    focus: FocusHandle,
    more: FocusHandle,
    menu: bool,
    height: f32,
    max_height: f32,
    login: Option<LoginItem>,
    opens_at_login: bool,
    error: Option<String>,
}

impl FleetPopover {
    fn new(app: Entity<DroverApp>, height: f32, max_height: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx))
            .detach();
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |_, window, cx| {
            if !window.is_window_active() {
                let desktop = cx.global_mut::<Desktop>();
                let now: Duration = desktop.started.elapsed();
                desktop.toggle.focus_lost(now);
                window.remove_window();
            }
        })
        .detach();
        let login = std::env::home_dir()
            .zip(running_app_bundle_path())
            .and_then(|(home, bundle)| LoginItem::new(&home, &bundle));
        Self {
            app,
            focus,
            more: cx.focus_handle().tab_index(0).tab_stop(true),
            menu: false,
            height,
            max_height,
            opens_at_login: login.as_ref().is_some_and(LoginItem::is_enabled),
            login,
            error: None,
        }
    }

    fn show(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        select: impl FnOnce(&mut DroverApp, &mut Context<DroverApp>),
    ) {
        self.app.update(cx, |app, cx| {
            select(app, cx);
            cx.notify();
        });
        window.remove_window();
        cx.defer(open_main);
    }

    fn toggle_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(login) = &self.login {
            self.error = login
                .set_enabled(!self.opens_at_login)
                .err()
                .map(|err| format!("Launch at login: {err}"));
            self.opens_at_login = login.is_enabled();
            if self.error.is_some() {
                self.close_menu(window, cx);
            }
        }
    }

    fn toggle_dock(&self, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| {
            app.ui.prefs.hide_dock_when_closed = !app.ui.prefs.hide_dock_when_closed;
            app.persist_prefs();
            cx.notify();
        });
        sync_dock(cx);
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Refresh => self.app.update(cx, DroverApp::refresh_board),
            Command::More => self.menu = !self.menu,
            Command::LaunchAtLogin => self.toggle_login(window, cx),
            Command::HideDock => self.toggle_dock(cx),
            Command::Quit => cx.quit(),
            Command::Open => self.show(window, cx, |_, _| {}),
        }
        cx.notify();
    }

    fn open_need(&self, need: &NeedCard, window: &mut Window, cx: &mut Context<Self>) {
        self.show(window, cx, |app, cx| match (&need.opens, need.ask_id()) {
            (_, Some(ask)) => {
                app.ui.open_ask(ask);
            }
            (Opens::Lane { name }, _) => app.open_lane_from_menu_bar(name, cx),
            (Opens::Issue { repo, issue }, _) if app.ui.yields_to_menu_bar() => app.open_issue_detail(repo, *issue),
            (Opens::Issue { .. }, _) => {}
            _ => app.open_tab_from_menu_bar(Tab::Fleet),
        });
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        match menu_key(&stroke.key.to_ascii_lowercase(), stroke.modifiers.shift) {
            Some(MenuKey::Next) => window.focus_next(cx),
            Some(MenuKey::Previous) => window.focus_prev(cx),
            Some(MenuKey::Dismiss) if self.menu => self.close_menu(window, cx),
            Some(MenuKey::Dismiss) => window.remove_window(),
            None => {}
        }
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = false;
        window.focus(&self.more, cx);
        cx.notify();
    }
}

impl DroverApp {
    fn open_tab_from_menu_bar(&mut self, tab: Tab) {
        self.ui.open_from_menu_bar(tab);
        self.persist_prefs();
    }

    fn open_lane_from_menu_bar(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.ui.yields_to_menu_bar() {
            self.open_lane_tail(name, cx);
        }
    }
}

#[derive(Clone, Copy)]
struct Panel<'a> {
    view: &'a FleetPopover,
    app: &'a DroverApp,
    p: &'a Palette,
    cx: &'a Context<'a, FleetPopover>,
}

impl Panel<'_> {
    fn tint(self, tone: Tone) -> gpui::Hsla {
        tone_hsla(self.p, tone)
    }

    fn fg(self, label: impl Into<SharedString>, size: f32) -> Div {
        txt(label, size, hsla(self.p.fg))
    }

    fn muted(self, label: impl Into<SharedString>, size: f32) -> Div {
        txt(label, size, self.tint(Tone::Muted))
    }

    fn control(
        self,
        id: impl Into<SharedString>,
        spoken: impl Into<SharedString>,
        act: impl Fn(&mut FleetPopover, &mut Window, &mut Context<FleetPopover>) + 'static,
    ) -> Stateful<Div> {
        let ring = hsla(self.p.accent);
        div()
            .id(id.into())
            .role(gpui::Role::Button)
            .aria_label(spoken)
            .tab_index(0)
            .tab_stop(!self.view.menu)
            .flex()
            .items_center()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |v| v.border_color(ring))
            .cursor_pointer()
            .on_click(self.cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    fn command(self, command: Command) -> Stateful<Div> {
        let id = format!("menubar-{command:?}");
        self.control(id, command.label(), move |this, window, cx| {
            this.run(command, window, cx);
        })
    }

    fn line(self, line: Stateful<Div>) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.06);
        line.w_full()
            .h(px(LINE_HEIGHT))
            .rounded(px(11.0))
            .hover(move |v| v.bg(hover))
    }

    fn header(self, model: &Popover) -> Div {
        let status = &model.status;
        let spoken = SharedString::from(status.spoken.clone());
        let tip = spoken.clone();
        let dot = div()
            .id("menubar-status")
            .role(gpui::Role::Image)
            .aria_label(spoken)
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .size(px(7.0))
            .flex_shrink_0()
            .rounded_full()
            .bg(self.tint(status.tone));
        let name = self.fg("Drover", 15.0).font_weight(FontWeight(650.0));
        let words = status.words.clone().map(|words| self.muted(words, 12.0).truncate());
        row(7.0)
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(16.0))
            .pr(px(14.0))
            .child(name)
            .child(dot)
            .child(div().flex_1().min_w(px(0.0)).children(words))
            .children(Command::HEADER.map(|command| self.tool(command)))
    }

    fn tool(self, command: Command) -> Stateful<Div> {
        let (ink, hover) = (self.tint(Tone::Muted), hsla(self.p.fg).opacity(0.08));
        let tool = self
            .command(command)
            .size(px(30.0))
            .flex_shrink_0()
            .justify_center()
            .rounded(px(10.0))
            .hover(move |v| v.bg(hover));
        if command == Command::More {
            let dots = [0, 1, 2].map(|_| div().size(px(2.6)).rounded_full().bg(ink));
            return tool
                .track_focus(&self.view.more)
                .aria_expanded(self.view.menu)
                .child(row(2.2).children(dots));
        }
        tool.tooltip(move |_, cx| cx.new(|_| Tip(command.label().into())).into())
            .child(glyph(Icon::Refresh, ink, 16.0))
            .when(self.app.ui.loading, |tool| tool.opacity(0.4))
    }

    fn note(self, note: String) -> Div {
        let ink = self.tint(Tone::Bad);
        row(6.0)
            .h(px(NOTE_HEIGHT))
            .px(px(8.0))
            .child(glyph(Icon::Cross, ink, 13.0))
            .child(txt(note, 12.0, ink).min_w(px(0.0)).truncate())
    }

    fn pet(self, picture: &Picture, act: Act, size: f32, at: (f32, f32)) -> Option<gpui::AnyElement> {
        let pose = pets::pose(act, false, 0);
        self.app.pets.portrait(picture, self.p.dark, pose, size, at)
    }

    fn need_card(self, need: &NeedCard) -> Stateful<Div> {
        const PET: f32 = 46.0;
        const AT: (f32, f32) = (34.0, 12.0);
        let amber = self.tint(Tone::Need);
        let glow = cloud(GLOW, amber.opacity(0.3), (92.0, 78.0), (47.0, 40.0));
        let picture = div()
            .relative()
            .flex_shrink_0()
            .w(px(74.0))
            .h_full()
            .child(glow)
            .children(self.pet(&need.picture, Act::Waiting, PET, AT))
            .child(call(PET, AT, amber));
        let title = between(8.0)
            .child(
                txt(need.reference.clone(), 13.0, amber)
                    .font_weight(FontWeight(650.0))
                    .min_w(px(0.0))
                    .truncate(),
            )
            .child(self.muted(need.age.clone(), 11.5).flex_shrink_0());
        let text = self
            .fg(need.text.clone(), 13.0)
            .line_height(px(17.5))
            .line_clamp(2)
            .text_ellipsis();
        let opened = need.clone();
        let card = self.control(
            format!("menubar-need-{}", need.id),
            need.spoken(),
            move |this, window, cx| this.open_need(&opened, window, cx),
        );
        lifted(card, CARD, self.p)
            .w_full()
            .h(px(NEED_HEIGHT))
            .flex_shrink_0()
            .overflow_hidden()
            .pr(px(12.0))
            .child(picture)
            .child(col(3.0).flex_1().min_w(px(0.0)).child(title).child(text))
    }

    fn needs(self, model: &Popover) -> Div {
        let more = (model.more_needs > 0).then(|| {
            let label = format!("{} more", model.more_needs);
            let spoken = format!("{label} need you");
            self.control("menubar-more-needs", spoken, |this, window, cx| {
                this.show(window, cx, |app, _| app.open_tab_from_menu_bar(Tab::Fleet));
            })
            .h(px(NOTE_HEIGHT))
            .px(px(8.0))
            .rounded(px(8.0))
            .child(self.muted(label, 12.0))
        });
        col(0.0)
            .child(col(NEED_GAP).children(model.needs.iter().map(|need| self.need_card(need))))
            .children(more)
    }

    fn label(self, label: impl Into<SharedString>) -> Div {
        between(8.0)
            .h(px(LABEL_HEIGHT))
            .flex_shrink_0()
            .items_end()
            .px(px(8.0))
            .pb(px(6.0))
            .child(self.muted(label, 11.5).font_weight(FontWeight::SEMIBOLD))
    }

    fn lane(self, lane: &LaneLine) -> Stateful<Div> {
        let name = lane.name.clone();
        let pet = lane.pet.as_ref();
        let pet = pet.and_then(|pet| self.pet(&pet.picture, pet.act, 28.0, (17.0, 3.0)));
        let tip = SharedString::from(lane.signal.label.clone());
        let mark = div()
            .id(format!("menubar-stage-{name}"))
            .flex_shrink_0()
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .child(glyph(lane.signal.icon, self.tint(lane.signal.tone), 16.0));
        let text = row(7.0)
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .child(self.fg(lane.reference.clone(), 13.0).flex_shrink_0())
            .child(self.muted(lane.title.clone(), 13.0).min_w(px(0.0)).truncate());
        let control = self.control(
            format!("menubar-lane-{name}"),
            lane.spoken(),
            move |this, window, cx| {
                this.show(window, cx, |app, cx| app.open_lane_from_menu_bar(&name, cx));
            },
        );
        self.line(control)
            .gap(px(7.0))
            .pl(px(4.0))
            .pr(px(9.0))
            .child(div().relative().flex_shrink_0().w(px(34.0)).h(px(34.0)).children(pet))
            .child(text)
            .child(mark)
    }

    fn lanes(self, model: &Popover) -> Option<Div> {
        let checks = model.checks().map(|(icon, tone, spoken)| {
            let said = SharedString::from(spoken);
            row(4.0)
                .id("menubar-checks")
                .role(gpui::Role::Image)
                .aria_label(said.clone())
                .tooltip(move |_, cx| cx.new(|_| Tip(said.clone())).into())
                .child(glyph(icon, self.tint(tone), 14.0))
                .child(txt(model.checking.to_string(), 11.5, self.tint(tone)).font_weight(FontWeight::SEMIBOLD))
        });
        let more = (model.more_lanes > 0).then(|| {
            let label = format!("{} more", model.more_lanes);
            let more = self.control("menubar-more-lanes", format!("{label} lanes"), |this, window, cx| {
                this.show(window, cx, |app, _| app.open_tab_from_menu_bar(Tab::Lanes));
            });
            self.line(more).px(px(13.0)).child(self.muted(label, 13.0))
        });
        let heading = self.label(model.lanes_label.clone()?).children(checks);
        let list = (!model.lanes.is_empty()).then(|| {
            lifted(col(0.0), CARD, self.p)
                .flex_shrink_0()
                .p(px(LIST_PAD))
                .children(model.lanes.iter().map(|lane| self.lane(lane)))
                .children(more)
        });
        Some(col(0.0).child(heading).children(list))
    }

    fn quota(self, quota: &Quota) -> Div {
        let left = f32::from(u8::try_from(quota.left_pct.min(100)).unwrap_or(100)) / 100.0;
        let (ink, track) = if quota.low() {
            (self.tint(Tone::Bad), self.tint(Tone::Bad).opacity(0.3))
        } else {
            (self.tint(Tone::Muted), hsla(self.p.fg).opacity(0.14))
        };
        let words = between(4.0)
            .h(px(17.0))
            .child(self.fg(quota.provider.clone(), 12.0).min_w(px(0.0)).truncate())
            .child(txt(format!("{}%", quota.left_pct), 12.0, ink).flex_shrink_0());
        let fill = div()
            .h_full()
            .rounded(px(2.0))
            .w(relative(left))
            .min_w(px(if quota.low() { 6.0 } else { 0.0 }))
            .bg(ink);
        div().flex_1().min_w(px(0.0)).h(px(QUOTA_HEIGHT)).child(words).child(
            div()
                .mt(px(6.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .overflow_hidden()
                .bg(track)
                .child(fill),
        )
    }

    fn quotas(self, model: &Popover) -> Option<Div> {
        let lines = model.quotas.chunks(QUOTAS_PER_LINE).map(|line| {
            let gaps = (line.len()..QUOTAS_PER_LINE).map(|_| div().flex_1());
            row(14.0)
                .children(line.iter().map(|quota| self.quota(quota)))
                .children(gaps)
        });
        let card = lifted(col(QUOTA_PAD), CARD, self.p)
            .flex_shrink_0()
            .px(px(12.0))
            .py(px(QUOTA_PAD))
            .children(lines);
        (!model.quotas.is_empty()).then(|| col(0.0).child(self.label("Quota left")).child(card))
    }

    fn footer(self) -> Div {
        let raised = hsla(self.p.raised);
        let pressed = raised.blend(hsla(self.p.fg).opacity(0.1));
        let open = lifted(self.command(Command::FOOTER), CARD, self.p)
            .w_full()
            .h(px(36.0))
            .justify_center()
            .hover(move |v| v.bg(pressed))
            .child(self.fg(Command::FOOTER.label(), 13.0).font_weight(FontWeight::SEMIBOLD));
        div()
            .h(px(FOOTER_HEIGHT))
            .flex_shrink_0()
            .px(px(EDGE))
            .pt(px(12.0))
            .child(open)
    }

    fn menu_item(self, command: Command) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.1);
        let checked = match command {
            Command::LaunchAtLogin => self.view.opens_at_login,
            Command::HideDock => self.app.ui.prefs.hide_dock_when_closed,
            _ => false,
        };
        let missing = command == Command::LaunchAtLogin && self.view.login.is_none();
        self.command(command)
            .tab_stop(true)
            .w_full()
            .h(px(MENU_LINE))
            .px(px(10.0))
            .justify_between()
            .rounded(px(9.0))
            .hover(move |v| v.bg(hover))
            .child(self.fg(command.label(), 13.0))
            .when(command == Command::Quit, |item| item.role(gpui::Role::MenuItem))
            .when(command != Command::Quit, |item| {
                item.role(gpui::Role::MenuItemCheckBox).aria_toggled(checked.into())
            })
            .children(checked.then(|| glyph(Icon::Check, hsla(self.p.fg), 15.0)))
            .when(missing, |item| {
                item.opacity(0.5)
                    .aria_label("Launch at login, needs the installed app")
                    .child(self.muted("Not installed", 11.0))
            })
    }

    fn menu(self) -> Div {
        let rule = || {
            div()
                .h(px(1.0))
                .mx(px(8.0))
                .my(px(MENU_RULE / 2.0 - 0.5))
                .bg(hsla(self.p.line))
        };
        let items = Command::MENU.map(|command| {
            col(0.0)
                .children((command == Command::Quit).then(rule))
                .child(self.menu_item(command))
        });
        let menu = lifted(div(), CARD, self.p)
            .id("menubar-menu")
            .role(gpui::Role::Menu)
            .aria_label(Command::More.label())
            .occlude()
            .absolute()
            .top(px(MENU_TOP))
            .right(px(EDGE))
            .w(px(MENU_WIDTH))
            .h(px(menu_height()))
            .p(px(MENU_PAD - 1.0))
            .border_1()
            .border_color(hsla(self.p.edge))
            .children(items);
        let close = self.cx.listener(|this, _, window, cx| this.close_menu(window, cx));
        let away = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, close);
        div().absolute().inset_0().child(away).child(menu)
    }
}

impl Render for FleetPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut model = project(&self.app, cx);
        model.notes.extend(self.error.clone());
        let height = model.height(self.menu).min(self.max_height);
        if (height - self.height).abs() > 0.5 {
            self.height = height;
            window.resize(size(px(POPOVER_WIDTH), px(height)));
        }
        let pictures: Vec<Picture> = model.pictures().cloned().collect();
        self.app.update(cx, |app, cx| app.gather_pets(&pictures, cx));
        let app = self.app.read(cx);
        let palette = app.window_palette(window);
        let panel = Panel {
            view: self,
            app,
            p: &palette,
            cx,
        };
        let body = col(0.0)
            .px(px(EDGE))
            .children(model.notes.iter().map(|note| panel.note(note.clone())))
            .child(panel.needs(&model))
            .children(panel.lanes(&model))
            .children(panel.quotas(&model));
        col(0.0)
            .id("menubar-popover")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .bg(hsla(palette.bg))
            .text_color(hsla(palette.fg))
            .child(panel.header(&model))
            .child(
                div()
                    .id("menubar-content")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(panel.footer())
            .children(self.menu.then(|| panel.menu()))
    }
}

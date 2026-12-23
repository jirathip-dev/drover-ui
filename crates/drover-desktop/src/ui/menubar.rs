use std::time::{Duration, Instant};

use drover_client::icons::Icon;
use gpui::prelude::*;
use gpui::{
    ActivationPolicy, AnyWindowHandle, App, Bounds, Context, Div, Entity, FocusHandle, Global, KeyDownEvent, Stateful,
    Window, WindowBounds, WindowId, WindowKind, WindowOptions, div, point, px, size,
};
use tray_icon::{Icon as TrayImage, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::model::fmt::{Tone, now_unix_secs};
use crate::model::login_item::LoginItem;
use crate::model::menubar::{
    ALERT_HEIGHT, ASK_HEIGHT, Anchor, AskLine, Badge, HEADER_HEIGHT, HEADING_HEIGHT, LINE_HEIGHT, LaneLine,
    POPOVER_WIDTH, Popover, PopoverToggle, QUOTA_HEIGHT, STATS_HEIGHT, Stat, ToggleAction, dock_hidden,
    quits_after_close, template_rgba,
};
use crate::model::theme::Palette;
use crate::model::updater::running_app_bundle_path;

use super::DroverApp;
use super::style::{between, col, glyph, hsla, row, tone_hsla, txt, wrap_row};

const STATUS_SVG: &[u8] = include_bytes!("../../../../assets/logo/drover-menubar.svg");
const ICON_PIXELS_PER_POINT: f64 = 4.0;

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
                    .show_toast(format!("menu bar item unavailable: {err}"), Tone::Warn);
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
    let badge = Badge::project(&app.ui.board, app.fresh());
    if desktop.badge.as_ref() == Some(&badge) {
        return;
    }
    if let Some(tray) = &desktop.tray {
        tray.set_title(badge.title());
        drop(tray.set_tooltip(Some(&badge.tooltip)));
        let was_dimmed = desktop.badge.as_ref().is_some_and(Badge::dimmed);
        if badge.dimmed() != was_dimmed
            && let Ok(icon) = status_image(badge.dimmed(), cx)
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
    let height = project(&app, cx).height().min(max_height);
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

    fn toggle_login(&mut self, cx: &mut Context<Self>) {
        if let Some(login) = &self.login {
            self.error = login
                .set_enabled(!self.opens_at_login)
                .err()
                .map(|err| format!("Launch at login: {err}"));
            self.opens_at_login = login.is_enabled();
            cx.notify();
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

    fn asks(model: &Popover, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mut list = col(0.0).child(heading("Needs you", p));
        if model.asks.is_empty() {
            list = list.child(quiet("No open requests", p));
        }
        for ask in &model.asks {
            let id = ask.id.clone();
            list = list.child(ask_row(ask, p).on_click(cx.listener(move |this, _, window, cx| {
                this.show(window, cx, |app, _| {
                    app.ui.open_ask(&id);
                });
            })));
        }
        list.when(model.more_asks > 0, |list| {
            list.child(
                more("menubar-more-asks", model.more_asks, p).on_click(cx.listener(|this, _, window, cx| {
                    this.show(window, cx, |app, _| app.ui.open_requests());
                })),
            )
        })
    }

    fn lanes(model: &Popover, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mut list = col(0.0).child(heading("Active lanes", p));
        if model.lanes.is_empty() {
            list = list.child(quiet("No active lanes", p));
        }
        for lane in &model.lanes {
            let name = lane.name.clone();
            list = list.child(lane_row(lane, p).on_click(cx.listener(move |this, _, window, cx| {
                let name = name.clone();
                this.show(window, cx, |app, cx| {
                    if app.ui.yields_to_menu_bar() {
                        app.open_lane_tail(&name, cx);
                    }
                });
            })));
        }
        list.when(model.more_lanes > 0, |list| {
            list.child(
                more("menubar-more-lanes", model.more_lanes, p).on_click(cx.listener(|this, _, window, cx| {
                    this.show(window, cx, |app, _| {
                        app.ui.open_lanes();
                        app.persist_prefs();
                    });
                })),
            )
        })
    }

    fn content(model: &Popover, p: &Palette, cx: &mut Context<Self>) -> Div {
        col(0.0)
            .child(
                between(8.0)
                    .h(px(HEADER_HEIGHT))
                    .px(px(14.0))
                    .child(fg("Drover", 14.0, p).font_weight(gpui::FontWeight::SEMIBOLD))
                    .child(toned(model.status.0.clone(), 12.0, model.status.1, p)),
            )
            .children(model.alerts.iter().map(|alert| {
                row(6.0)
                    .h(px(ALERT_HEIGHT))
                    .px(px(14.0))
                    .child(glyph(Icon::Alert, hsla(p.warn), 13.0))
                    .child(toned(alert.clone(), 12.0, Tone::Warn, p).min_w(px(0.0)).truncate())
            }))
            .child(stats(&model.stats, p))
            .when(!model.quotas.is_empty(), |c| {
                c.child(heading("Quota left", p))
                    .child(quotas(&model.quotas, model.quota_lines(), p))
            })
            .child(Self::asks(model, p, cx))
            .child(Self::lanes(model, p, cx))
    }

    fn actions(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let hides_dock = self.app.read(cx).ui.prefs.hide_dock_when_closed;
        col(0.0)
            .mt(px(HEADING_HEIGHT / 2.0 - 1.0))
            .border_t_1()
            .border_color(hsla(p.line))
            .child(
                action("menubar-open", "Open Drover", None, p)
                    .on_click(cx.listener(|this, _, window, cx| this.show(window, cx, |_, _| {}))),
            )
            .child(
                action("menubar-refresh", "Refresh", None, p)
                    .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, DroverApp::refresh_board))),
            )
            .child(if self.login.is_some() {
                action("menubar-login", "Launch at login", Some(self.opens_at_login), p)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_login(cx)))
            } else {
                action("menubar-login", "Launch at login (needs installed app)", None, p).opacity(0.45)
            })
            .child(
                action("menubar-dock", "Hide Dock icon when closed", Some(hides_dock), p)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_dock(cx))),
            )
            .child(action("menubar-quit", "Quit Drover", None, p).on_click(|_, _, cx| cx.quit()))
    }
}

impl Render for FleetPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.app.read(cx).window_palette(window);
        let p = &palette;
        let mut model = project(&self.app, cx);
        model.alerts.extend(self.error.clone());
        let height = model.height().min(self.max_height);
        if (height - self.height).abs() > 0.5 {
            self.height = height;
            window.resize(size(px(POPOVER_WIDTH), px(height)));
        }
        col(0.0)
            .id("menubar-popover")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    window.remove_window();
                }
            }))
            .size_full()
            .bg(hsla(p.bg))
            .text_color(hsla(p.fg))
            .child(
                div()
                    .id("menubar-content")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(Self::content(&model, p, cx)),
            )
            .child(self.actions(p, cx))
    }
}

fn toned(label: impl Into<gpui::SharedString>, size: f32, tone: Tone, p: &Palette) -> Div {
    txt(label, size, tone_hsla(p, tone))
}

fn muted(label: impl Into<gpui::SharedString>, size: f32, p: &Palette) -> Div {
    toned(label, size, Tone::Muted, p)
}

fn fg(label: impl Into<gpui::SharedString>, size: f32, p: &Palette) -> Div {
    txt(label, size, hsla(p.fg))
}

fn stats(stats: &[Stat], p: &Palette) -> Div {
    stats
        .iter()
        .fold(row(0.0).h(px(STATS_HEIGHT)).px(px(8.0)), |line, stat| {
            line.child(
                col(2.0)
                    .flex_1()
                    .items_center()
                    .child(
                        toned(stat.value.clone(), 17.0, stat.tone, p)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .whitespace_nowrap(),
                    )
                    .child(muted(stat.label.clone(), 11.0, p).whitespace_nowrap()),
            )
        })
}

fn quotas(quotas: &[Stat], lines: usize, p: &Palette) -> Div {
    let height = f32::from(u16::try_from(lines).unwrap_or(u16::MAX)) * QUOTA_HEIGHT;
    quotas.iter().fold(
        wrap_row(0.0).h(px(height)).px(px(14.0)).overflow_hidden(),
        |line, quota| {
            line.child(
                row(5.0)
                    .w(px((POPOVER_WIDTH - 28.0) / 3.0))
                    .h(px(QUOTA_HEIGHT))
                    .pr(px(10.0))
                    .child(muted(quota.label.clone(), 12.0, p).min_w(px(0.0)).truncate())
                    .child(toned(quota.value.clone(), 12.0, quota.tone, p).whitespace_nowrap()),
            )
        },
    )
}

fn heading(label: &'static str, p: &Palette) -> Div {
    row(0.0)
        .h(px(HEADING_HEIGHT))
        .px(px(14.0))
        .items_end()
        .pb(px(3.0))
        .child(muted(label, 11.0, p).font_weight(gpui::FontWeight::SEMIBOLD))
}

fn quiet(label: &'static str, p: &Palette) -> Div {
    row(0.0).h(px(LINE_HEIGHT)).px(px(14.0)).child(muted(label, 12.0, p))
}

fn line(id: impl Into<gpui::ElementId>, height: f32, p: &Palette) -> Stateful<Div> {
    let hover = hsla(p.fg).opacity(0.06);
    between(8.0)
        .id(id)
        .w_full()
        .h(px(height))
        .px(px(14.0))
        .cursor_pointer()
        .hover(move |v| v.bg(hover))
}

fn ask_row(ask: &AskLine, p: &Palette) -> Stateful<Div> {
    line(
        gpui::SharedString::from(format!("menubar-ask-{}", ask.id)),
        ASK_HEIGHT,
        p,
    )
    .child(
        col(2.0)
            .min_w(px(0.0))
            .child(
                between(8.0)
                    .child(
                        toned(ask.target.clone(), 12.0, Tone::Accent, p)
                            .min_w(px(0.0))
                            .truncate(),
                    )
                    .child(muted(ask.age.clone(), 11.0, p).whitespace_nowrap()),
            )
            .child(fg(ask.question.clone(), 12.0, p).truncate()),
    )
}

fn lane_row(lane: &LaneLine, p: &Palette) -> Stateful<Div> {
    line(
        gpui::SharedString::from(format!("menubar-lane-{}", lane.name)),
        LINE_HEIGHT,
        p,
    )
    .child(
        row(8.0)
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .size(px(6.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(tone_hsla(p, lane.tone)),
            )
            .child(fg(lane.title.clone(), 12.0, p).min_w(px(0.0)).truncate()),
    )
    .child(toned(lane.state.clone(), 11.0, lane.tone, p).whitespace_nowrap())
}

fn more(id: &'static str, hidden: usize, p: &Palette) -> Stateful<Div> {
    line(id, LINE_HEIGHT, p).child(toned(format!("{hidden} more"), 12.0, Tone::Accent, p))
}

fn action(id: &'static str, label: &'static str, checked: Option<bool>, p: &Palette) -> Stateful<Div> {
    line(id, LINE_HEIGHT, p)
        .child(fg(label, 13.0, p))
        .when(checked == Some(true), |r| {
            r.child(glyph(Icon::Check, hsla(p.link), 14.0))
        })
}

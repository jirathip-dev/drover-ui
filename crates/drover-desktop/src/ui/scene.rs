//! Scene mode view (`s`, `←`/`→`, horizontal swipe, sideways trackpad scroll,
//! day/night/auto lighting, animated procedural/SVG pack backdrops, animated pack sprites,
//! and queued rail).

use std::sync::Arc;

use drover_client::{LaneInfo, QueueEntry, RepoStatus};
use gpui::prelude::*;
use gpui::{
    Context, Div, FontWeight, Image, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit, ScrollEvent, TouchPhase,
    div, img, px,
};

use crate::model::fmt::board::lane_state_tone;
use crate::model::fmt::localtime::is_scene_night_now;
use crate::model::fmt::{Tone, now_unix_secs};
use crate::model::scene::{
    LaneSpriteSpec, SceneLoadLevel, farm_gait_frame, farm_wind_frame, is_scene_stage_lane, is_working_lane_state,
    lane_action_key, pack_keyframe_second, pack_word, render_backdrop_svg, render_idle_sprite_svg,
    render_lane_sprite_svg, render_rail_sprite_svg, repo_fk_hex, scene_load_level, sprite_walk_offset,
};
use crate::model::theme::{PackId, Palette};

use super::DroverApp;
use super::style::{bracket_btn, card, empty_line, hsla, pill, tone_hsla};

struct SceneFrame {
    pack: PackId,
    load: SceneLoadLevel,
    night: bool,
    paused: bool,
    fk_hex: String,
    elapsed_ms: u128,
    wind_frame: usize,
    kf_second: bool,
}

struct SceneHeaderMeta<'a> {
    selected: Option<&'a RepoStatus>,
    repo_name: &'a str,
    lanes_count: usize,
    queued_count: usize,
    open_count: usize,
    ordered: &'a [RepoStatus],
    active_idx: usize,
}

/// Renders the full-screen Scene view when `prefs.scene_open` is active.
pub(crate) fn render_scene_view(app: &mut DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let pack = app.ui.prefs.pack;
    if !pack.has_scene() {
        return div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(card(palette, None).child(empty_line(
                "terminal pack has no scene — pick farm, bush, garden, or kitchen in ⚙ settings",
                palette,
            )));
    }

    let ordered: Vec<RepoStatus> = app.ui.ordered_scene_repos().into_iter().cloned().collect();
    let active_idx = if ordered.is_empty() {
        0
    } else {
        app.ui.scene_repo_idx % ordered.len()
    };
    let selected = ordered.get(active_idx).cloned();
    let repo_name = selected.as_ref().map_or("drover", |r| r.name.as_str()).to_owned();
    let lanes = collect_scene_lanes(app, selected.as_ref().map(|r| r.name.as_str()));
    let queued = collect_scene_queue(app, selected.as_ref().map(|r| r.name.as_str()));
    let frame = build_scene_frame(app, &repo_name, selected.as_ref(), lanes.len(), palette);
    let backdrop = cached_backdrop_image(app, &frame);
    let meta = SceneHeaderMeta {
        selected: selected.as_ref(),
        repo_name: &repo_name,
        lanes_count: lanes.len(),
        queued_count: queued.len(),
        open_count: count_repo_open_issues(app, &repo_name),
        ordered: &ordered,
        active_idx,
    };

    let header = render_scene_header(app, &meta, palette, cx);
    let stage = render_backdrop_stage(backdrop, &frame, ordered.len() > 1, palette, cx);
    let lanes_band = render_lanes_band(app, &lanes, &repo_name, &frame, palette, cx);
    let rail_band = render_rail_band(app, &queued, &frame, palette, cx);
    let caption = render_scene_caption(app, pack, palette);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .on_scroll(cx.listener(on_scene_scroll))
        .on_mouse_down(MouseButton::Left, cx.listener(on_scene_mouse_down))
        .on_mouse_up(MouseButton::Left, cx.listener(on_scene_mouse_up))
        .child(header)
        .child(stage)
        .child(lanes_band)
        .child(rail_band)
        .child(caption)
}

fn build_scene_frame(
    app: &DroverApp,
    repo_name: &str,
    selected: Option<&RepoStatus>,
    lanes_count: usize,
    palette: &Palette,
) -> SceneFrame {
    let pack = app.ui.prefs.pack;
    let repo_asks = app.ui.board.open_asks().iter().filter(|a| a.repo == repo_name).count();
    let elapsed_ms = app.scene_elapsed_ms();
    SceneFrame {
        pack,
        load: scene_load_level(repo_asks, lanes_count),
        night: pack.has_outdoor_sky() && is_scene_night_now(app.ui.prefs.scene_light, now_unix_secs()),
        paused: selected.is_some_and(|r| r.paused),
        fk_hex: repo_fk_hex(repo_name, palette),
        elapsed_ms,
        wind_frame: farm_wind_frame(elapsed_ms),
        kf_second: pack_keyframe_second(elapsed_ms),
    }
}

fn count_repo_open_issues(app: &DroverApp, repo_name: &str) -> usize {
    app.ui
        .board
        .snapshot
        .issues
        .iter()
        .filter(|it| it.repo == repo_name)
        .count()
}

fn on_scene_scroll(app: &mut DroverApp, ev: &ScrollEvent, _window: &mut gpui::Window, cx: &mut Context<DroverApp>) {
    if matches!(ev.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        app.scene_nav.end_scroll_gesture();
        return;
    }
    let delta = ev.delta.pixel_delta(px(20.0));
    // Negate macOS `scrollingDeltaX` so swiping two fingers left reveals the next repo on the right.
    let dx = -f32::from(delta.x);
    let dy = -f32::from(delta.y);
    let now_ms = app.scene_elapsed_ms();
    if let Some(step) = app.scene_nav.on_scroll(dx, dy, ev.modifiers.shift, now_ms) {
        app.ui.step_scene_repo(step);
        cx.notify();
    }
}

fn on_scene_mouse_down(
    app: &mut DroverApp,
    ev: &MouseDownEvent,
    _window: &mut gpui::Window,
    _cx: &mut Context<DroverApp>,
) {
    app.scene_nav.on_pointer_down(f32::from(ev.position.x));
}

fn on_scene_mouse_up(app: &mut DroverApp, ev: &MouseUpEvent, _window: &mut gpui::Window, cx: &mut Context<DroverApp>) {
    let now_ms = app.scene_elapsed_ms();
    if let Some(step) = app.scene_nav.on_pointer_up(f32::from(ev.position.x), now_ms) {
        app.ui.step_scene_repo(step);
        cx.notify();
    }
}

fn cached_backdrop_image(app: &mut DroverApp, frame: &SceneFrame) -> Option<Arc<Image>> {
    let key = if frame.pack == PackId::Farm {
        format!(
            "bg:farm:{}:{}:{}:{}",
            frame.load.key(),
            frame.night,
            frame.paused,
            frame.wind_frame
        )
    } else {
        format!(
            "bg:{}:{}:{}:{}:{}:{}",
            frame.pack.id(),
            frame.load.key(),
            frame.night,
            frame.paused,
            frame.fk_hex,
            frame.kf_second
        )
    };
    app.scene_image(key, || {
        render_backdrop_svg(
            frame.pack,
            frame.load,
            frame.night,
            frame.paused,
            &frame.fk_hex,
            frame.wind_frame,
            frame.kf_second,
        )
    })
}

fn collect_scene_lanes(app: &DroverApp, selected: Option<&str>) -> Vec<LaneInfo> {
    app.ui
        .board
        .snapshot
        .lanes
        .iter()
        .filter(|l| is_scene_stage_lane(&l.state))
        .filter(|l| selected.is_none_or(|r| l.repo.as_deref() == Some(r)))
        .cloned()
        .collect()
}

fn collect_scene_queue(app: &DroverApp, selected: Option<&str>) -> Vec<QueueEntry> {
    app.ui
        .board
        .snapshot
        .queue
        .iter()
        .filter(|q| !q.stage.is_terminal() && q.lane.is_none())
        .filter(|q| selected.is_none_or(|r| q.repo == r))
        .take(24)
        .cloned()
        .collect()
}

fn render_scene_header(
    app: &DroverApp,
    meta: &SceneHeaderMeta<'_>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let summary = meta.selected.map_or_else(
        || format!("{} queued · {} open", meta.queued_count, meta.open_count),
        |r| {
            let status = if r.paused { "paused" } else { "active" };
            format!(
                "{status} · {}/{} in flight · {} queued · {} open",
                r.in_flight, r.configured_cap, meta.queued_count, meta.open_count
            )
        },
    );

    let mut title_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(meta.repo_name.to_owned()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(hsla(palette.mute))
                .child(format!("· {} here", meta.lanes_count)),
        );

    if let Some(p) = app.ui.scene_repo_mode_pill() {
        title_row = title_row.child(
            bracket_btn("scene-repo-mode", p.label, palette, false, Some(Tone::Accent), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.toggle_scene_repo_mode();
                    cx.notify();
                },
            )),
        );
    }

    let top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(title_row)
        .child(render_scene_nav_controls(meta.ordered, meta.active_idx, palette, cx));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(top)
        .child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(summary))
}

fn render_scene_nav_controls(
    ordered: &[RepoStatus],
    active_idx: usize,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let nav_disabled = ordered.len() <= 1;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(render_repo_dots(ordered, active_idx, palette, cx))
        .child(
            bracket_btn("scene-prev", "←", palette, false, None, nav_disabled).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !nav_disabled {
                        this.ui.step_scene_repo(-1);
                        cx.notify();
                    }
                },
            )),
        )
        .child(
            bracket_btn("scene-next", "→", palette, false, None, nav_disabled).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !nav_disabled {
                        this.ui.step_scene_repo(1);
                        cx.notify();
                    }
                },
            )),
        )
}

fn render_repo_dots(ordered: &[RepoStatus], active_idx: usize, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut row = div().flex().flex_row().items_center().gap(px(4.0));
    for (idx, repo) in ordered.iter().enumerate() {
        let is_cur = idx == active_idx;
        let dot_color = if is_cur { palette.accent } else { palette.edge };
        row = row.child(
            div()
                .id(format!("scene-dot-{}", repo.name))
                .cursor_pointer()
                .w(if is_cur { px(16.0) } else { px(7.0) })
                .h(px(7.0))
                .rounded(px(4.0))
                .bg(hsla(dot_color))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ui.scene_repo_idx = idx;
                    cx.notify();
                })),
        );
    }
    row
}

fn render_backdrop_stage(
    backdrop: Option<Arc<Image>>,
    frame: &SceneFrame,
    can_nav: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (sky, _) = frame.pack.scene_backdrop(frame.night);
    let mut stage = div()
        .relative()
        .w_full()
        .h(px(230.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(hsla(palette.edge))
        .bg(hsla(sky))
        .overflow_hidden();

    if let Some(image) = backdrop {
        stage = stage.child(img(image).w_full().h_full().object_fit(ObjectFit::Cover));
    }

    if can_nav {
        stage = stage
            .child(div().absolute().left(px(10.0)).top(px(96.0)).child(
                bracket_btn("scene-stage-prev", "‹", palette, false, None, false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.step_scene_repo(-1);
                        cx.notify();
                    },
                )),
            ))
            .child(div().absolute().right(px(10.0)).top(px(96.0)).child(
                bracket_btn("scene-stage-next", "›", palette, false, None, false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.step_scene_repo(1);
                        cx.notify();
                    },
                )),
            ));
    }

    stage
}

fn render_lanes_band(
    app: &mut DroverApp,
    lanes: &[LaneInfo],
    repo_name: &str,
    frame: &SceneFrame,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let working_word = pack_word(frame.pack, "working", "working");
    let critters_word = pack_word(frame.pack, "horses", "lanes");
    let (_, ground) = frame.pack.scene_backdrop(frame.night);

    let mut band = div()
        .w_full()
        .rounded(px(8.0))
        .border_1()
        .border_color(hsla(palette.edge))
        .bg(hsla(ground.with_alpha(0x55)))
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child(format!("{working_word} ({})", lanes.len())),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hsla(palette.mute))
                        .child(frame.pack.lanes_title()),
                ),
        );

    let mut field = div().w_full().flex().flex_row().flex_wrap().items_end().gap(px(12.0));
    if lanes.is_empty() {
        let idle_img = cached_idle_sprite(app, repo_name, frame);
        let status_tail = if frame.paused { "repo paused" } else { "queue idle" };
        let empty_msg = format!("no {critters_word} in {repo_name} · {status_tail}");
        field = field.child(render_idle_card(
            idle_img,
            &empty_msg,
            frame.pack.state_word("idle"),
            palette,
        ));
    } else {
        for (idx, lane) in lanes.iter().enumerate() {
            field = field.child(render_lane_sprite_card(app, idx, lane, frame, palette, cx));
        }
    }

    band = band.child(field);
    band
}

fn cached_idle_sprite(app: &mut DroverApp, repo_name: &str, frame: &SceneFrame) -> Option<Arc<Image>> {
    let key = format!(
        "sp:idle:{}:{}:{}:{}:{}",
        frame.pack.id(),
        repo_name,
        frame.fk_hex,
        frame.load.key(),
        frame.kf_second
    );
    app.scene_image(key, || {
        render_idle_sprite_svg(frame.pack, repo_name, &frame.fk_hex, frame.load, frame.kf_second)
    })
}

fn render_idle_card(sprite: Option<Arc<Image>>, empty_msg: &str, idle_word: &'static str, palette: &Palette) -> Div {
    let mut box_el = card(palette, None)
        .min_w(px(220.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0));
    if let Some(image) = sprite {
        box_el = box_el.child(img(image).w(px(88.0)).h(px(66.0)).object_fit(ObjectFit::Contain));
    }
    box_el.child(
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().text_size(px(12.0)).text_color(hsla(palette.fg)).child(idle_word))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(empty_msg.to_owned()),
            ),
    )
}

fn cached_lane_sprite(
    app: &mut DroverApp,
    lane: &LaneInfo,
    action_key: &str,
    frame: &SceneFrame,
    gait_frame: usize,
    working: bool,
) -> Option<Arc<Image>> {
    let cache_key = format!(
        "sp:lane:{}:{}:{}:{}:{}:{}:{}",
        frame.pack.id(),
        action_key,
        lane.name,
        frame.fk_hex,
        frame.load.key(),
        frame.kf_second,
        gait_frame
    );
    app.scene_image(cache_key, || {
        render_lane_sprite_svg(&LaneSpriteSpec {
            pack: frame.pack,
            action_key,
            lane_name: &lane.name,
            fk_hex: &frame.fk_hex,
            load: frame.load,
            kf_second: frame.kf_second,
            gait_frame,
            working,
        })
    })
}

fn render_sprite_slot(sprite: Option<Arc<Image>>, dx: f32, dy: f32) -> Div {
    let mut slot = div()
        .w(px(152.0))
        .h(px(106.0))
        .flex()
        .items_end()
        .justify_center()
        .overflow_hidden();
    if let Some(image) = sprite {
        slot = slot.child(
            div()
                .ml(px(dx))
                .mt(px(dy))
                .child(img(image).w(px(132.0)).h(px(100.0)).object_fit(ObjectFit::Contain)),
        );
    }
    slot
}

fn render_lane_sprite_card(
    app: &mut DroverApp,
    idx: usize,
    lane: &LaneInfo,
    frame: &SceneFrame,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let has_ask = lane.repo.as_deref().zip(lane.issue).is_some_and(|(r, n)| {
        app.ui
            .board
            .open_asks()
            .iter()
            .any(|a| a.repo == r && a.issue == Some(n))
    });
    let action_key = lane_action_key(lane, has_ask);
    let working = is_working_lane_state(&lane.state) && !has_ask;
    let gait_frame = farm_gait_frame(frame.elapsed_ms, idx, working);
    let (dx, dy) = sprite_walk_offset(frame.elapsed_ms, idx, working);
    let sprite = cached_lane_sprite(app, lane, action_key, frame, gait_frame, working);

    let tone = if has_ask {
        Tone::Warn
    } else {
        lane_state_tone(&lane.state)
    };
    let lane_name = lane.name.clone();
    let label = lane.issue.map_or_else(|| lane.name.clone(), |n| format!("#{n}"));
    let sub = format!("{} · {}", lane.role.as_deref().unwrap_or("impl"), lane.state);

    card(palette, Some(tone))
        .id(format!("sprite-{lane_name}"))
        .w(px(184.0))
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            let now_ms = this.scene_elapsed_ms();
            if !this.scene_nav.should_swallow_click(now_ms) {
                this.open_lane_tail(lane_name.clone(), cx);
            }
        }))
        .child(render_sprite_slot(sprite, dx, dy))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child(label),
                )
                .child(pill(lane.state.clone(), tone_hsla(palette, tone))),
        )
        .child(
            div()
                .w_full()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(sub),
        )
}

fn render_rail_band(
    app: &mut DroverApp,
    queued: &[QueueEntry],
    frame: &SceneFrame,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let queued_word = pack_word(frame.pack, "queued", "queued");
    let mut rail = card(palette, None).w_full().flex().flex_col().gap(px(8.0)).child(
        div()
            .text_size(px(11.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.mute))
            .child(format!("{queued_word} ({})", queued.len())),
    );
    if queued.is_empty() {
        return rail.child(empty_line("queue rail is clear", palette));
    }

    let mut row = div().flex().flex_row().flex_wrap().gap(px(8.0));
    for q in queued {
        row = row.child(render_rail_item_btn(app, q, frame, palette, cx));
    }
    rail = rail.child(row);
    rail
}

fn render_rail_item_btn(
    app: &mut DroverApp,
    entry: &QueueEntry,
    frame: &SceneFrame,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let blocked = !entry.blocked_by.is_empty() || entry.waiting.as_deref().is_some_and(|w| w.starts_with("blocked"));
    let cache_key = format!(
        "sp:rail:{}:{}:{}:{}:{}:{}",
        frame.pack.id(),
        entry.repo,
        entry.issue,
        blocked,
        frame.fk_hex,
        frame.kf_second
    );
    let sprite = app.scene_image(cache_key, || {
        render_rail_sprite_svg(frame.pack, entry, &frame.fk_hex, frame.load, frame.kf_second)
    });
    let repo = entry.repo.clone();
    let issue = entry.issue;
    let waiting = entry.waiting.clone();

    let mut btn = div()
        .id(format!("rail-{repo}-{issue}"))
        .cursor_pointer()
        .w(px(96.0))
        .px(px(6.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(hsla(if blocked { palette.bad } else { palette.edge }))
        .bg(hsla(palette.bg))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            let now_ms = this.scene_elapsed_ms();
            if !this.scene_nav.should_swallow_click(now_ms) {
                this.open_issue_detail(&repo, issue, cx);
            }
        }));

    if let Some(image) = sprite {
        btn = btn.child(img(image).w(px(72.0)).h(px(54.0)).object_fit(ObjectFit::Contain));
    }
    btn = btn.child(
        div()
            .text_size(px(11.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.fg))
            .child(format!("#{issue}")),
    );
    if blocked && let Some(reason) = waiting {
        btn = btn.child(div().text_size(px(10.0)).text_color(hsla(palette.bad)).child(reason));
    }
    btn
}

fn render_scene_caption(app: &DroverApp, pack: PackId, palette: &Palette) -> Div {
    let total_repos = app.ui.board.snapshot.status.as_ref().map_or(0, |st| st.repos.len());
    let active_repos = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(0, |st| st.repos.iter().filter(|r| !r.paused).count());
    let live_lanes = app
        .ui
        .board
        .snapshot
        .lanes
        .iter()
        .filter(|l| is_working_lane_state(&l.state))
        .count();
    div()
        .w_full()
        .text_size(px(11.0))
        .text_color(hsla(palette.mute))
        .child(format!(
            "{} · {active_repos}/{total_repos} active · {live_lanes} live · ←/→, drag swipe or sideways trackpad scroll · s board",
            pack.id()
        ))
}

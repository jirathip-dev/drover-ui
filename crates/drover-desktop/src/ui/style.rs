use drover_client::StatusSnapshot;
use drover_client::{
    icons::{self, Icon},
    presentation::{
        fleet,
        work::{self, Phase, Rhythm},
    },
};
use gpui::prelude::*;
use gpui::{Animation, AnimationExt, AnyElement, Div, FontWeight, Hsla, SharedString, div, px, relative, rgba};

use crate::model::fmt::ops::NormalizedSetup;
use crate::model::fmt::{Tone, account_left_pct, parse_host_health, provider_lead_account, provider_short, quota_tone};
use crate::model::theme::{Palette, RgbaColor};

#[must_use]
pub(crate) fn hsla(color: RgbaColor) -> Hsla {
    rgba(color.packed_rgba()).into()
}

#[must_use]
pub(crate) const fn tone_rgb(palette: &Palette, tone: Tone) -> RgbaColor {
    match tone {
        Tone::Ok => palette.ok,
        Tone::Warn => palette.warn,
        Tone::Bad => palette.bad,
        Tone::Accent => palette.link,
        Tone::Purple => palette.purple,
        Tone::Cyan => palette.cyan,
        Tone::Muted => palette.mute,
    }
}

#[must_use]
pub(crate) fn tone_hsla(palette: &Palette, tone: Tone) -> Hsla {
    hsla(tone_rgb(palette, tone))
}

#[must_use]
pub(crate) fn col(gap: f32) -> Div {
    let d = div().w_full().flex().flex_col();
    if gap > 0.0 { d.gap(px(gap)) } else { d }
}

#[must_use]
pub(crate) fn row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

#[must_use]
pub(crate) fn wrap_row(gap: f32) -> Div {
    row(gap).flex_wrap()
}

#[must_use]
pub(crate) fn between(gap: f32) -> Div {
    row(gap).justify_between()
}

#[must_use]
pub(crate) fn txt(label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().text_size(px(size)).text_color(color).child(label.into())
}

#[must_use]
pub(crate) fn bold(label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    txt(label, size, color).font_weight(FontWeight::SEMIBOLD)
}

#[must_use]
pub(crate) fn fg(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    txt(label, size, hsla(palette.fg))
}

#[must_use]
pub(crate) fn fg_bold(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    bold(label, size, hsla(palette.fg))
}

#[must_use]
pub(crate) fn muted(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    txt(label, size, hsla(palette.mute))
}

#[must_use]
pub(crate) fn toned(label: impl Into<SharedString>, size: f32, tone: Tone, palette: &Palette) -> Div {
    txt(label, size, tone_hsla(palette, tone))
}

pub(crate) fn glyph(icon: Icon, color: Hsla, size: f32) -> gpui::Svg {
    gpui::svg()
        .data(icons::svg(icon).as_bytes())
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub(crate) fn pill(label: impl Into<SharedString>, color: Hsla) -> Div {
    txt(label, 12.0, color).font_weight(FontWeight::MEDIUM)
}

pub(super) fn headline(reference: &str, title: &str, expanded: bool, palette: &Palette) -> Div {
    let value = if title == reference || title.is_empty() {
        reference.to_owned()
    } else if reference.is_empty() {
        title.to_owned()
    } else {
        format!("{reference}  {title}")
    };
    let text = gpui::StyledText::new(value).with_highlights([(
        0..reference.len(),
        gpui::HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        },
    )]);
    div()
        .min_w(px(0.))
        .flex_1()
        .text_color(hsla(palette.fg))
        .text_size(px(14.))
        .when(!expanded, gpui::Styled::truncate)
        .child(text)
}

pub(crate) fn signal(id: &str, color: Hsla, moving: bool, cx: &gpui::App) -> Div {
    bars(id, color, moving, work::phase("job"), cx)
}

fn cycle(phase: Phase) -> Animation {
    Animation::new(std::time::Duration::from_millis(phase.cycle_ms))
        .repeat_synced()
        .with_max_fps(24.0)
}

pub(super) fn phase_icon(id: String, status: &work::QueueStatus, palette: &Palette, cx: &gpui::App) -> AnyElement {
    let phase = status.phase;
    let icon = glyph(phase.icon, tone_hsla(palette, phase.tone), 16.);
    if !status.moving || cx.reduce_motion() {
        return icon.into_any_element();
    }
    icon.with_animation(SharedString::from(id), cycle(phase), move |icon, t| {
        let wave = (t * std::f32::consts::TAU).cos();
        match phase.rhythm {
            Rhythm::Wave => icon
                .opacity(0.84 - wave * 0.16)
                .with_transformation(gpui::Transformation::rotate(gpui::radians(-0.15 * wave))),
            Rhythm::Steps => {
                let rise = (t.min(1. - t) * 4.).min(1.);
                icon.opacity(0.55 + rise * 0.45)
                    .with_transformation(gpui::Transformation::translate(gpui::point(px(0.), px(-rise))))
            }
            Rhythm::Breathe => icon.opacity(0.775 - wave * 0.225),
        }
    })
    .into_any_element()
}

pub(super) fn bars(id: &str, color: Hsla, moving: bool, phase: Phase, cx: &gpui::App) -> Div {
    let area = row(2.0).w(px(12.0)).h(px(16.0)).justify_center().flex_shrink_0();
    if !moving || phase.cycle_ms == 0 {
        return area.child(div().rounded_full().size(px(6.0)).bg(color));
    }
    [0.0_f32, 0.333, 0.667]
        .into_iter()
        .enumerate()
        .fold(area, |r, (idx, delay)| {
            let bar = div().w(px(2.0)).rounded_full().bg(color);
            if cx.reduce_motion() {
                return r.child(bar.h(px(if idx == 1 { 13.0 } else { 7.0 })));
            }
            r.child(bar.with_animation(
                SharedString::from(format!("{id}-bar-{idx}")),
                cycle(phase),
                move |bar, time| {
                    let offset = match phase.rhythm {
                        Rhythm::Wave => delay,
                        Rhythm::Steps => delay * 0.4,
                        Rhythm::Breathe => {
                            if idx == 1 {
                                0.5
                            } else {
                                0.
                            }
                        }
                    };
                    let wave = -((time - offset) * std::f32::consts::TAU).cos();
                    let height = if phase.rhythm == Rhythm::Steps {
                        (wave * 2.).clamp(-1., 1.)
                    } else {
                        wave
                    };
                    bar.h(px(8.0 + 4.0 * height))
                },
            ))
        })
}

pub(crate) fn tool(id: &'static str, icon: Icon, name: &'static str, palette: &Palette) -> gpui::Stateful<Div> {
    let hover = hsla(palette.card);
    row(6.0)
        .id(id)
        .size(px(32.0))
        .rounded(px(8.0))
        .justify_center()
        .cursor_pointer()
        .child(glyph(icon, hsla(palette.fg), 17.0))
        .hover(move |v| v.bg(hover))
        .aria_label(name)
        .tooltip(move |_, cx| cx.new(|_| Tip(name)).into())
}

#[must_use]
pub(crate) fn bracket_btn(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    palette: &Palette,
    active: bool,
    tone: Option<Tone>,
    disabled: bool,
) -> gpui::Stateful<Div> {
    let fg_col = if disabled {
        hsla(palette.mute)
    } else if active {
        hsla(palette.link)
    } else {
        tone.map_or_else(|| hsla(palette.fg), |t| tone_hsla(palette, t))
    };
    let bg = if active {
        hsla(palette.link).opacity(0.13)
    } else {
        hsla(RgbaColor::rgba(0, 0))
    };
    div()
        .id(id.into())
        .px(px(fleet::INLINE_SPACE))
        .py(px(5.0))
        .rounded(px(7.0))
        .bg(bg)
        .text_color(fg_col)
        .text_size(px(12.0))
        .when(!disabled, |b| {
            b.cursor_pointer().hover(move |v| v.bg(fg_col.opacity(0.10)))
        })
        .child(label.into())
}

#[must_use]
pub(crate) fn btn(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    palette: &Palette,
    tone: Option<Tone>,
) -> gpui::Stateful<Div> {
    bracket_btn(id, label, palette, false, tone, false)
}

#[must_use]
pub(crate) fn chip(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    palette: &Palette,
    active: bool,
) -> gpui::Stateful<Div> {
    bracket_btn(id, label, palette, active, None, false)
}

#[must_use]
pub(crate) fn card(palette: &Palette, tone: Option<Tone>) -> Div {
    let border = tone.map_or(palette.edge, |t| tone_rgb(palette, t));
    div()
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(hsla(palette.card))
        .border_1()
        .border_color(hsla(border))
}

#[must_use]
pub(crate) fn section_heading(title: impl Into<SharedString>, tone: Tone, palette: &Palette) -> Div {
    bold(title, 11.0, tone_hsla(palette, tone))
        .mt(px(12.0))
        .mb(px(4.0))
        .pb(px(3.0))
        .border_b_1()
        .border_color(hsla(palette.line))
}

#[must_use]
pub(crate) fn disclosure_heading(
    id: impl Into<SharedString>,
    label: &str,
    expanded: bool,
    tone: Tone,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let chevron = if expanded { "▾" } else { "▸" };
    bold(format!("{chevron} {label}"), 11.0, tone_hsla(palette, tone))
        .id(id.into())
        .mt(px(10.0))
        .pb(px(4.0))
        .border_b_1()
        .border_color(hsla(palette.line))
        .cursor_pointer()
}

#[must_use]
pub(crate) fn list_row(id: impl Into<SharedString>, palette: &Palette) -> gpui::Stateful<Div> {
    let hover = hsla(palette.fg).opacity(0.035);
    between(10.0)
        .id(id.into())
        .hover(move |r| r.bg(hover))
        .w_full()
        .min_h(px(42.0))
        .px(px(8.0))
        .py(px(fleet::ROW_SPACE))
        .border_b_1()
        .border_color(hsla(palette.line))
        .cursor_pointer()
}

#[must_use]
pub(crate) fn empty_line(msg: impl Into<SharedString>, palette: &Palette) -> AnyElement {
    muted(msg, 12.0, palette).py(px(12.0)).into_any_element()
}

#[must_use]
pub(crate) fn pct_ratio(pct: u32) -> f32 {
    let clamped = u16::try_from(pct.min(100)).unwrap_or(100);
    f32::from(clamped) / 100.0
}

#[must_use]
pub(crate) fn limit_bar(left_pct: u32, pace: Option<u32>, palette: &Palette) -> Div {
    let fill_color = tone_hsla(palette, quota_tone(left_pct));
    let mut track = div()
        .relative()
        .w_full()
        .h(px(8.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(hsla(palette.edge))
        .bg(hsla(palette.bg))
        .overflow_hidden()
        .child(div().h_full().w(relative(pct_ratio(left_pct))).bg(fill_color));
    if let Some(pace_pct) = pace {
        track = track.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(pct_ratio(pace_pct)))
                .w(px(2.0))
                .bg(hsla(palette.fg)),
        );
    }
    track
}

#[must_use]
pub(crate) fn spark_bars(values: &[usize], palette: &Palette) -> Div {
    let max_val = values.iter().copied().max().unwrap_or(0).max(1);
    let mut row = div()
        .mt(px(4.0))
        .h(px(16.0))
        .w_full()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(2.0));
    for &val in values {
        let permille = val.saturating_mul(1000) / max_val;
        let scaled = u16::try_from(permille.min(1000)).unwrap_or(1000);
        let h_px = (f32::from(scaled) / 1000.0 * 14.0).max(2.0);
        row = row.child(
            div()
                .flex_1()
                .h(px(h_px))
                .rounded(px(1.0))
                .bg(hsla(palette.accent.with_alpha(0xaa))),
        );
    }
    row
}

#[must_use]
pub(crate) fn host_strip_summary(status: Option<&StatusSnapshot>) -> Vec<(String, Tone)> {
    let Some(st) = status else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    if let Some(hh) = parse_host_health(st.host.as_ref(), st.backup.as_ref()) {
        if !hh.name.is_empty() {
            parts.push((hh.name, Tone::Muted));
        }
        if let Some(bk) = hh.backup {
            let label = if bk.state.is_empty() {
                "backup".to_owned()
            } else {
                format!("backup {}", bk.state)
            };
            parts.push((label, bk.tone));
        }
    }
    let heavy_max = st.heavy.max.max(st.heavy_cap);
    let heavy_act = st.heavy.active.max(st.heavy_in_flight);
    if heavy_max > 0 || heavy_act > 0 {
        let tone = if heavy_max > 0 && heavy_act >= heavy_max {
            Tone::Warn
        } else {
            Tone::Muted
        };
        parts.push((format!("heavy {heavy_act}/{heavy_max}"), tone));
    }
    for group in &st.accounts {
        if let Some(lead) = provider_lead_account(group) {
            let short = provider_short(&group.provider);
            if let Some(left) = account_left_pct(lead) {
                parts.push((format!("{short} {left}%"), quota_tone(left)));
            } else {
                parts.push((format!("{short} {}", lead.name), Tone::Muted));
            }
        }
    }
    parts
}

#[must_use]
pub(crate) fn setup_badge_spec(setup: &NormalizedSetup) -> Option<(String, Tone)> {
    if !setup.available {
        return None;
    }
    if setup.total == 0 {
        return Some(("0 gaps".to_owned(), Tone::Ok));
    }
    let noun = if setup.total == 1 { "gap" } else { "gaps" };
    let tone = if setup.required > 0 { Tone::Warn } else { Tone::Muted };
    Some((format!("setup · {} {noun}", setup.total), tone))
}

struct Tip(&'static str);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(7.))
            .px(px(9.))
            .py(px(5.))
            .bg(gpui::black())
            .text_color(gpui::white())
            .text_size(px(12.))
            .child(self.0)
    }
}

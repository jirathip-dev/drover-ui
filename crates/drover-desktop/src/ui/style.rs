//! Shared GPUI styling primitives matching Drover Web UI's authentic terminal board.

use drover_client::StatusSnapshot;
use gpui::prelude::*;
use gpui::{AnyElement, Div, FontWeight, Hsla, SharedString, div, px, relative, rgba};

use crate::model::fmt::ops::NormalizedSetup;
use crate::model::fmt::{Tone, account_left_pct, parse_host_health, provider_lead_account, provider_short, quota_tone};
use crate::model::theme::{Palette, RgbaColor};

/// Monospace font family matching Web UI (`SF Mono`, `Menlo`, `Consolas`).
pub(crate) const MONO_FONT: &str = "SF Mono";

/// Converts a platform-independent [`RgbaColor`] into GPUI [`Hsla`].
#[must_use]
pub(crate) fn hsla(color: RgbaColor) -> Hsla {
    rgba(color.packed_rgba()).into()
}

/// Resolves a semantic [`Tone`] to its foreground [`RgbaColor`] in `palette`.
#[must_use]
pub(crate) const fn tone_rgb(palette: &Palette, tone: Tone) -> RgbaColor {
    match tone {
        Tone::Ok => palette.ok,
        Tone::Warn => palette.warn,
        Tone::Bad => palette.bad,
        Tone::Accent => palette.accent,
        Tone::Purple => palette.purple,
        Tone::Cyan => palette.cyan,
        Tone::Muted => palette.mute,
    }
}

/// Resolves a semantic [`Tone`] to GPUI [`Hsla`].
#[must_use]
pub(crate) fn tone_hsla(palette: &Palette, tone: Tone) -> Hsla {
    hsla(tone_rgb(palette, tone))
}

/// Full-width vertical flex container (`gap` px).
#[must_use]
pub(crate) fn col(gap: f32) -> Div {
    let d = div().w_full().flex().flex_col();
    if gap > 0.0 { d.gap(px(gap)) } else { d }
}

/// Centered horizontal flex row (`gap` px).
#[must_use]
pub(crate) fn row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

/// Wrapping centered horizontal flex row (`gap` px).
#[must_use]
pub(crate) fn wrap_row(gap: f32) -> Div {
    row(gap).flex_wrap()
}

/// Space-between centered horizontal flex row (`gap` px).
#[must_use]
pub(crate) fn between(gap: f32) -> Div {
    row(gap).justify_between()
}

/// Styled text element with explicit size and color.
#[must_use]
pub(crate) fn txt(label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().text_size(px(size)).text_color(color).child(label.into())
}

/// Bold styled text element with explicit size and color.
#[must_use]
pub(crate) fn bold(label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    txt(label, size, color).font_weight(FontWeight::BOLD)
}

/// Foreground text element.
#[must_use]
pub(crate) fn fg(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    txt(label, size, hsla(palette.fg))
}

/// Bold foreground text element.
#[must_use]
pub(crate) fn fg_bold(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    bold(label, size, hsla(palette.fg))
}

/// Muted text element.
#[must_use]
pub(crate) fn muted(label: impl Into<SharedString>, size: f32, palette: &Palette) -> Div {
    txt(label, size, hsla(palette.mute))
}

/// Semantically toned text element.
#[must_use]
pub(crate) fn toned(label: impl Into<SharedString>, size: f32, tone: Tone, palette: &Palette) -> Div {
    txt(label, size, tone_hsla(palette, tone))
}

/// Small 1px-bordered status/label pill matching Web UI `.lbl` / `.tag`.
#[must_use]
pub(crate) fn pill(label: impl Into<SharedString>, color: Hsla) -> Div {
    txt(label, 11.0, color)
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(color)
}

/// Bracket-style minimal button `[label]` matching Drover Web UI chrome.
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
        hsla(palette.bg)
    } else {
        tone.map_or_else(|| hsla(palette.accent), |t| tone_hsla(palette, t))
    };
    let bg = hsla(if active { palette.accent } else { RgbaColor::rgba(0, 0) });
    div()
        .id(id.into())
        .px(px(6.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .bg(bg)
        .text_color(fg_col)
        .text_size(px(12.0))
        .when(!disabled, Styled::cursor_pointer)
        .child(format!("[{}]", label.into()))
}

/// Enabled, non-active bracket button shorthand.
#[must_use]
pub(crate) fn btn(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    palette: &Palette,
    tone: Option<Tone>,
) -> gpui::Stateful<Div> {
    bracket_btn(id, label, palette, false, tone, false)
}

/// Selectable filter chip shorthand (accent color when active, neutral otherwise).
#[must_use]
pub(crate) fn chip(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    palette: &Palette,
    active: bool,
) -> gpui::Stateful<Div> {
    bracket_btn(id, label, palette, active, None, false)
}

/// Surface card container (`radius 6px`, 1px border).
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

/// Section subheader divider matching Web UI `.sh`.
#[must_use]
pub(crate) fn section_heading(title: impl Into<SharedString>, tone: Tone, palette: &Palette) -> Div {
    bold(title, 11.0, tone_hsla(palette, tone))
        .mt(px(12.0))
        .mb(px(4.0))
        .pb(px(3.0))
        .border_b_1()
        .border_color(hsla(palette.line))
}

/// Clickable disclosure heading (`▸`/`▾`) with bottom divider.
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

/// Standard clickable list row with 1px bottom line.
#[must_use]
pub(crate) fn list_row(id: impl Into<SharedString>, palette: &Palette) -> gpui::Stateful<Div> {
    between(10.0)
        .id(id.into())
        .w_full()
        .min_h(px(42.0))
        .px(px(8.0))
        .py(px(7.0))
        .border_b_1()
        .border_color(hsla(palette.line))
        .cursor_pointer()
}

/// One-line muted empty-state message.
#[must_use]
pub(crate) fn empty_line(msg: impl Into<SharedString>, palette: &Palette) -> AnyElement {
    muted(msg, 12.0, palette).py(px(12.0)).into_any_element()
}

/// Converts a `0..=100` integer percentage to a `[0.0, 1.0]` `f32` without `as` casts.
#[must_use]
pub(crate) fn pct_ratio(pct: u32) -> f32 {
    let clamped = u16::try_from(pct.min(100)).unwrap_or(100);
    f32::from(clamped) / 100.0
}

/// Renders a T3-style quota progress bar (`left_pct` fill + optional linear burn-rate pace marker).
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

/// Renders compact 7-day spark bars for the `merged · 7d` stat card.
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

/// Builds the one-line clickable Host / Heavy-Slot / Provider-Quota strip shared by Queue and Lanes.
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

/// Builds the compact Setup / Gaps header badge label and tone (None when unavailable).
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

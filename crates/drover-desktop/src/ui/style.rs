use drover_client::StatusSnapshot;
use drover_client::{
    BoardSnapshot,
    icons::{self, Icon},
};
use drover_presentation::{
    fleet,
    look::{self, Shadow},
    machines::{self, Badge},
    signal::Signal,
    work::{self, Phase, Rhythm},
};
use gpui::prelude::*;
use gpui::{Animation, AnimationExt, AnyElement, Context, Div, FontWeight, Hsla, SharedString, Stateful, Window};
use gpui::{BoxShadow, div, linear_color_stop, linear_gradient, point, px, relative, rgba};

use super::DroverApp;
use super::fleet::Clock;
use crate::model::controller::{InputTarget, UiState};
use crate::model::fmt::ops::NormalizedSetup;
use crate::model::fmt::{Tone, account_left_pct, parse_host_health, provider_lead_account, provider_short, quota_tone};
use crate::model::theme::{Palette, RgbaColor};

#[derive(Clone, Copy)]
pub(crate) struct Ui<'a> {
    pub app: &'a DroverApp,
    pub s: &'a UiState,
    pub p: &'a Palette,
    pub cx: &'a Context<'a, DroverApp>,
    pub now: i64,
    pub clock: Clock,
}

pub(crate) const CARD_PAD: f32 = 14.;

pub(crate) trait Layout: Styled + Sized {
    fn pad(self, x: f32, y: f32) -> Self {
        self.px(px(x)).py(px(y))
    }

    fn fill(self) -> Self {
        self.flex_1().min_w(px(0.))
    }

    fn rule(self, color: RgbaColor) -> Self {
        self.border_b_1().border_color(hsla(color))
    }
}

impl<T: Styled> Layout for T {}

pub(crate) fn hsla(color: RgbaColor) -> Hsla {
    rgba(color.packed_rgba()).into()
}

pub(crate) fn tone_hsla(palette: &Palette, tone: Tone) -> Hsla {
    hsla(match tone {
        Tone::Ok => palette.ok,
        Tone::Need => palette.need,
        Tone::Bad => palette.bad,
        Tone::Accent => palette.link,
        Tone::Blue => palette.blue,
        Tone::Pink => palette.pink,
        Tone::Purple => palette.purple,
        Tone::Cyan => palette.cyan,
        Tone::Muted => palette.mute,
    })
}

fn shadows(layers: &[Shadow]) -> Vec<BoxShadow> {
    let layers = layers.iter().map(|layer| BoxShadow {
        color: hsla(RgbaColor::rgba(layer.rgb, 0xff)).opacity(f32::from(layer.opacity) / 1000.),
        offset: point(px(0.), px(f32::from(layer.y))),
        blur_radius: px(f32::from(layer.blur)),
        spread_radius: px(f32::from(layer.spread)),
        inset: layer.inset,
    });
    layers.collect()
}

pub(super) fn lifted<E: Styled>(element: E, radius: i16, p: &Palette) -> E {
    let from = linear_color_stop(hsla(p.raised), 0.);
    let to = linear_color_stop(hsla(p.raised_end), 1.);
    element
        .rounded(px(f32::from(radius)))
        .bg(linear_gradient(180., from, to))
        .shadow(shadows(look::raised(p.dark)))
}

pub(crate) fn col(gap: f32) -> Div {
    let d = div().w_full().flex().flex_col();
    if gap > 0.0 { d.gap(px(gap)) } else { d }
}

pub(crate) fn row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

pub(crate) fn wrap_row(gap: f32) -> Div {
    row(gap).flex_wrap()
}

pub(crate) fn between(gap: f32) -> Div {
    row(gap).justify_between()
}

pub(crate) fn txt(label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().text_size(px(size)).text_color(color).child(label.into())
}

pub(crate) fn glyph(icon: Icon, color: Hsla, size: f32) -> gpui::Svg {
    gpui::svg()
        .data(icons::svg(icon).as_bytes())
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub(crate) const fn chevron(open: bool) -> &'static str {
    if open { "▾" } else { "▸" }
}

impl<'a> Ui<'a> {
    pub(crate) fn on<E: ?Sized>(
        self,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
        self.cx.listener(move |app, _, _, cx| {
            act(app, cx);
            cx.notify();
        })
    }

    pub(crate) const fn snap(self) -> &'a BoardSnapshot {
        &self.s.board.snapshot
    }

    pub(crate) fn tint(self, tone: Tone) -> Hsla {
        tone_hsla(self.p, tone)
    }

    pub(crate) fn toned(self, label: impl Into<SharedString>, size: f32, tone: Tone) -> Div {
        txt(label, size, self.tint(tone))
    }

    pub(crate) fn muted(self, label: impl Into<SharedString>, size: f32) -> Div {
        self.toned(label, size, Tone::Muted)
    }

    pub(crate) fn mono(self, label: impl Into<SharedString>) -> Div {
        self.muted(label, 12.).font_family("Menlo")
    }

    pub(crate) fn fg(self, label: impl Into<SharedString>, size: f32) -> Div {
        txt(label, size, hsla(self.p.fg))
    }

    pub(crate) fn bold(self, label: impl Into<SharedString>, size: f32) -> Div {
        self.fg(label, size).font_weight(FontWeight::SEMIBOLD)
    }

    pub(crate) fn pill(self, label: impl Into<SharedString>, tone: Tone) -> Div {
        self.toned(label, 12., tone).font_weight(FontWeight::MEDIUM)
    }

    pub(crate) fn icon(self, icon: Icon, tone: Tone, size: f32) -> gpui::Svg {
        glyph(icon, self.tint(tone), size)
    }

    pub(crate) fn pull_ref(self, number: u64) -> Div {
        row(4.)
            .flex_shrink_0()
            .child(self.icon(Icon::Pull, Tone::Accent, 14.))
            .child(self.toned(format!("PR #{number}"), 12., Tone::Accent))
    }

    pub(super) fn badge(self, id: String, icon: Option<Icon>, label: String, spoken: String) -> Stateful<Div> {
        row(4.)
            .id(id)
            .role(gpui::Role::Image)
            .aria_label(spoken)
            .min_w(px(0.))
            .max_w(px(200.))
            .children(icon.map(|icon| self.icon(icon, Tone::Muted, 14.)))
            .child(self.muted(label, 12.).min_w(px(0.)).truncate())
    }

    pub(super) fn captioned(self, on: Badge) -> Stateful<Div> {
        row(4.)
            .id(format!("place-{}", on.caption))
            .role(gpui::Role::Image)
            .aria_label(on.spoken)
            .child(self.muted(on.caption, 12.))
            .children(on.icon.map(|icon| self.icon(icon, Tone::Muted, 14.)))
            .child(self.fg(on.label, 12.))
    }

    pub(crate) fn empty(self, msg: impl Into<SharedString>) -> Div {
        self.muted(msg, 12.).py(px(12.))
    }

    pub(crate) fn failed(self, msg: &str, size: f32) -> Div {
        self.toned(msg.to_owned(), size, Tone::Bad)
    }

    pub(crate) fn lifted<E: Styled>(self, element: E, radius: i16) -> E {
        lifted(element, radius, self.p)
    }

    pub(crate) fn soft<R: Styled + IntoElement>(self, rows: impl IntoIterator<Item = R>) -> Option<Div> {
        let mut rows: Vec<R> = rows.into_iter().collect();
        let last = rows.pop()?.border_color(gpui::transparent_black());
        let card = self.lifted(col(0.).flex_shrink_0().pad(CARD_PAD, 3.), look::CARD_RADIUS);
        Some(card.mb(px(10.)).children(rows).child(last))
    }

    pub(crate) fn card(self, gap: f32, tone: Option<Tone>) -> Div {
        self.lifted(div(), look::CARD_RADIUS)
            .pad(CARD_PAD, 12.)
            .when_some(tone, |card, tone| {
                card.border_1().border_color(self.tint(tone).opacity(0.5))
            })
            .flex()
            .flex_col()
            .gap(px(gap))
    }

    pub(crate) fn heading(self, title: impl Into<SharedString>, tone: Tone) -> Div {
        self.toned(title, 11., tone)
            .font_weight(FontWeight::SEMIBOLD)
            .mt(px(12.0))
            .pb(px(6.0))
    }

    pub(crate) fn disclosure(
        self,
        id: impl Into<SharedString>,
        label: &str,
        open: bool,
        tone: Tone,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        self.toned(format!("{} {label}", chevron(open)), 11., tone)
            .font_weight(FontWeight::SEMIBOLD)
            .id(id.into())
            .mt(px(10.0))
            .pb(px(6.0))
            .cursor_pointer()
            .on_click(self.on(act))
    }

    pub(crate) fn list_row(self, id: impl Into<SharedString>) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.035);
        between(10.0)
            .id(id.into())
            .hover(move |r| r.bg(hover))
            .w_full()
            .min_h(px(42.0))
            .pad(0., fleet::ROW_SPACE)
            .rule(self.p.line)
            .cursor_pointer()
    }

    pub(crate) fn headline(self, reference: &str, title: &str, expanded: bool) -> Div {
        let value = if title == reference || title.is_empty() {
            reference.to_owned()
        } else if reference.is_empty() {
            title.to_owned()
        } else {
            format!("{reference}  {title}")
        };
        let strong = gpui::HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        div()
            .fill()
            .text_color(hsla(self.p.fg))
            .text_size(px(14.))
            .when(!expanded, gpui::Styled::truncate)
            .child(gpui::StyledText::new(value).with_highlights([(0..reference.len(), strong)]))
    }

    pub(crate) fn toggle(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: impl Into<Option<Tone>>,
        [active, disabled]: [bool; 2],
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        let raised = hsla(self.p.raised);
        let pressed = raised.blend(hsla(self.p.fg).opacity(0.1));
        let button = self.pressable(id, label, tone, [active, disabled], act);
        self.lifted(button, look::CONTROL_RADIUS)
            .when(active, |b| b.bg(pressed))
            .when(!disabled, |b| b.hover(move |v| v.bg(pressed)))
            .pad(12., 6.)
    }

    pub(crate) fn flat(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: impl Into<Option<Tone>>,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.08);
        self.pressable(id, label, tone, [false, false], act)
            .rounded_full()
            .pad(10., 5.)
            .hover(move |v| v.bg(hover))
    }

    fn pressable(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: impl Into<Option<Tone>>,
        [active, disabled]: [bool; 2],
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        let ink = match tone.into() {
            _ if disabled => self.tint(Tone::Muted),
            _ if active => self.tint(Tone::Accent),
            Some(tone) => self.tint(tone),
            None => hsla(self.p.fg),
        };
        div()
            .id(id.into())
            .text_color(ink)
            .text_size(px(12.0))
            .when(!disabled, gpui::Styled::cursor_pointer)
            .child(label.into())
            .on_click(self.on(move |app, cx| {
                if disabled {
                    cx.stop_propagation();
                } else {
                    act(app, cx);
                }
            }))
    }

    pub(crate) fn btn(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: impl Into<Option<Tone>>,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        self.toggle(id, label, tone, [false, false], act)
    }

    pub(crate) fn chip(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        active: bool,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        self.toggle(id, label, None, [active, false], act)
    }

    pub(crate) fn tool(
        self,
        id: &'static str,
        icon: Icon,
        name: &'static str,
        act: impl Fn(&mut DroverApp, &mut Context<DroverApp>) + 'static,
    ) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.08);
        row(6.0)
            .id(id)
            .size(px(32.0))
            .rounded_full()
            .justify_center()
            .cursor_pointer()
            .child(glyph(icon, hsla(self.p.fg), 17.0))
            .hover(move |v| v.bg(hover))
            .aria_label(name)
            .tooltip(move |_, cx| cx.new(|_| Tip(name.into())).into())
            .on_click(self.on(act))
    }

    pub(crate) fn field(
        self,
        id: impl Into<SharedString>,
        value: &str,
        placeholder: &str,
        target: InputTarget,
    ) -> Stateful<Div> {
        let disabled = self.s.is_input_locked(&target);
        let focused = !disabled && self.s.active_input.as_ref() == Some(&target);
        let mut shown = if target == InputTarget::SettingsToken {
            "•".repeat(value.chars().count().min(32))
        } else {
            value.to_owned()
        };
        let blank = shown.is_empty() && !focused;
        if blank {
            placeholder.clone_into(&mut shown);
        } else if focused {
            shown.push('│');
        }
        div()
            .id(id.into())
            .w_full()
            .min_h(px(if target.is_multiline() { 84. } else { 30. }))
            .pad(12., 6.)
            .rounded(px(f32::from(look::FIELD_RADIUS)))
            .bg(rgba(0x8080_801a))
            .shadow(shadows(look::sunk(self.p.dark)))
            .border_1()
            .border_color(if focused {
                hsla(self.p.accent)
            } else {
                gpui::transparent_black()
            })
            .text_size(px(12.0))
            .text_color(hsla(if disabled || blank { self.p.mute } else { self.p.fg }))
            .child(shown)
            .when(!disabled, gpui::Styled::cursor_text)
            .on_click(self.on(move |app, _| {
                app.ui.focus_input(target.clone());
            }))
    }

    pub(super) fn phase_icon(self, id: String, phase: work::Phase, moving: bool, size: f32) -> AnyElement {
        let icon = self.icon(phase.icon, phase.tone, size);
        if !moving || self.cx.reduce_motion() {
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

    pub(super) fn state_end(self, id: &str, mark: &Signal, moving: Option<Phase>, age: String) -> Div {
        let icon = moving.map_or_else(
            || self.icon(mark.icon, mark.tone, 18.).into_any_element(),
            |phase| self.phase_icon(format!("work-{id}"), phase, true, 18.),
        );
        let tip = SharedString::from(mark.label.clone());
        let icon = div()
            .id(format!("state-{id}"))
            .role(gpui::Role::Image)
            .aria_label(tip.clone())
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .child(icon);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .items_end()
            .gap(px(3.))
            .child(icon)
            .children((!age.is_empty()).then(|| self.muted(age, 12.)))
    }

    pub(super) fn state_word(self, mark: &Signal) -> Option<Div> {
        let word = mark.word.clone()?;
        Some(self.pill(word, mark.tone).flex_shrink_0())
    }

    pub(super) fn bars(self, id: &str, tone: Tone, moving: bool, phase: Phase) -> Div {
        let color = self.tint(tone);
        let area = row(2.0).w(px(12.0)).h(px(16.0)).justify_center().flex_shrink_0();
        if !moving || phase.cycle_ms == 0 {
            return area.child(div().rounded_full().size(px(6.0)).bg(color));
        }
        let still = self.cx.reduce_motion();
        let bars = [0.0_f32, 0.333, 0.667].into_iter().enumerate().map(|(idx, delay)| {
            let middle = idx == 1;
            let bar = div().w(px(2.0)).rounded_full().bg(color);
            if still {
                return bar.h(px(if middle { 13.0 } else { 7.0 })).into_any_element();
            }
            let offset = match phase.rhythm {
                Rhythm::Wave => delay,
                Rhythm::Steps => delay * 0.4,
                Rhythm::Breathe => f32::from(u8::from(middle)) * 0.5,
            };
            bar.with_animation(format!("{id}-bar-{idx}"), cycle(phase), move |bar, time| {
                let wave = -((time - offset) * std::f32::consts::TAU).cos();
                let steps = phase.rhythm == Rhythm::Steps;
                bar.h(px(8.0 + 4.0 * if steps { (wave * 2.).clamp(-1., 1.) } else { wave }))
            })
            .into_any_element()
        });
        area.children(bars)
    }

    pub(crate) fn limit_bar(self, left_pct: u32, pace: Option<u32>) -> Div {
        div()
            .relative()
            .w_full()
            .h(px(8.0))
            .rounded(px(2.0))
            .border_1()
            .border_color(hsla(self.p.edge))
            .bg(hsla(self.p.bg))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(pct_ratio(left_pct)))
                    .bg(self.tint(quota_tone(left_pct))),
            )
            .children(pace.map(|pct| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(pct_ratio(pct)))
                    .w(px(2.0))
                    .bg(hsla(self.p.fg))
            }))
    }

    pub(crate) fn spark_bars(self, values: &[usize]) -> Div {
        let max_val = values.iter().copied().max().unwrap_or(0).max(1);
        let ink = hsla(self.p.accent.with_alpha(0xaa));
        let bars = values.iter().map(|val| {
            let permille = u16::try_from(val.saturating_mul(1000) / max_val).unwrap_or(1000);
            let height = (f32::from(permille.min(1000)) / 1000.0 * 14.0).max(2.0);
            div().flex_1().h(px(height)).rounded(px(1.0)).bg(ink)
        });
        row(2.).items_end().mt(px(4.0)).h(px(16.0)).w_full().children(bars)
    }
}

fn cycle(phase: Phase) -> Animation {
    Animation::new(std::time::Duration::from_millis(phase.cycle_ms))
        .repeat_synced()
        .with_max_fps(24.0)
}

fn pct_ratio(pct: u32) -> f32 {
    f32::from(u8::try_from(pct.min(100)).unwrap_or(100)) / 100.0
}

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
    parts.extend(
        machines::slot_counts(st)
            .into_iter()
            .map(|slot| (slot.label, slot.tone)),
    );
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

pub(crate) fn setup_badge_spec(setup: &NormalizedSetup) -> Option<(String, Tone)> {
    if !setup.available {
        return None;
    }
    if setup.total == 0 {
        return Some(("0 gaps".to_owned(), Tone::Ok));
    }
    let noun = if setup.total == 1 { "gap" } else { "gaps" };
    let tone = if setup.required > 0 { Tone::Bad } else { Tone::Muted };
    Some((format!("setup · {} {noun}", setup.total), tone))
}

pub(super) struct Tip(pub(super) SharedString);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(7.))
            .px(px(9.))
            .py(px(5.))
            .bg(gpui::black())
            .text_color(gpui::white())
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;

use super::{
    DroverApp,
    style::{between, btn, chip, col, empty_line, fg, glyph, hsla, muted, row, toned, wrap_row},
};
use crate::model::{
    controller::{ActiveSheet, LaneTailState},
    fmt::Tone,
    theme::Palette,
};
use drover_client::{
    icons::Icon,
    presentation::{
        fleet,
        run::TailFollow,
        transcript::{self, Block, Line, Span},
    },
};
use gpui::prelude::*;
use gpui::{
    ClipboardItem, Context, Div, FontStyle, FontWeight, HighlightStyle, Hsla, InteractiveText, ScrollEvent,
    ScrollHandle, SharedString, StrikethroughStyle, StyledText, TextStyle, UnderlineStyle, div, px,
};
use std::{collections::HashSet, time::Duration};

pub(super) struct Activity {
    sheet: Option<u64>,
    automatic: bool,
    raw: bool,
    following: bool,
    tick: TailFollow,
    lines: usize,
    expanded: HashSet<usize>,
    scroll: ScrollHandle,
    blocks: Vec<Block>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            sheet: None,
            automatic: false,
            raw: false,
            following: true,
            tick: TailFollow::default(),
            lines: 140,
            expanded: HashSet::new(),
            scroll: ScrollHandle::new(),
            blocks: Vec::new(),
        }
    }
}

impl DroverApp {
    pub(super) fn watch_tail(&mut self, sheet_id: u64, cx: &mut Context<Self>) {
        self.activity = Activity {
            sheet: Some(sheet_id),
            ..Activity::default()
        };
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let keep = weak.update(cx, |this, _| {
                    if this.ui.current_sheet_id() != Some(sheet_id) {
                        return this.ui.is_sheet_open(sheet_id);
                    }
                    let Some(ActiveSheet::LaneTail(lt)) = &this.ui.sheet else {
                        return false;
                    };
                    if !lt.loading
                        && this
                            .activity
                            .tick
                            .tick(&lt.run, &this.ui.board.snapshot.lanes, this.activity.following)
                    {
                        this.refresh_tail(true);
                    }
                    true
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn reclaim_tail(&mut self) {
        let Some(id) = self.ui.current_sheet_id().filter(|id| self.activity.sheet != Some(*id)) else {
            return;
        };
        if let Some(ActiveSheet::LaneTail(state)) = &self.ui.sheet {
            self.activity = Activity {
                sheet: Some(id),
                blocks: transcript::parse(state.tail.as_deref().unwrap_or_default(), true),
                ..Activity::default()
            };
            self.refresh_tail(false);
        }
    }

    pub(super) fn refresh_tail(&mut self, automatic: bool) {
        if let Some(id) = self.ui.current_sheet_id()
            && !self.ui.lane_tail_replaced()
            && let Some(ActiveSheet::LaneTail(lane)) = &mut self.ui.sheet
            && !lane.loading
        {
            lane.loading = true;
            self.activity.automatic = automatic;
            self.backend.load_lane_tail(id, lane.name.clone(), self.activity.lines);
        }
    }

    pub(super) fn receive_tail(&mut self, id: u64, name: &str, result: Result<String, String>) {
        if self.activity.automatic
            && !self.activity.following
            && self.ui.current_sheet_id() == Some(id)
            && let Some(ActiveSheet::LaneTail(state)) = &mut self.ui.sheet
            && state.name == name
            && state.tail.is_some()
        {
            state.loading = false;
            return;
        }
        if !self.ui.handle_lane_tail_loaded(id, name, result) {
            return;
        }
        if self.ui.current_sheet_id() != Some(id) {
            self.activity.sheet = self.activity.sheet.filter(|owner| *owner != id);
            return;
        }
        if let Some(ActiveSheet::LaneTail(state)) = &self.ui.sheet
            && let Some(text) = &state.tail
        {
            self.activity.blocks = transcript::parse(text, true);
            self.activity.expanded.clear();
            if self.activity.following {
                self.activity.scroll.scroll_to_bottom();
            }
        }
    }
}

pub(super) fn transcript_view(
    app: &DroverApp,
    state: &LaneTailState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let activity = &app.activity;
    let mut result = col(fleet::INLINE_SPACE)
        .flex_1()
        .min_h(px(0.0))
        .child(toolbar(activity, state, palette, cx));
    if let Some(err) = &state.error {
        result = result.child(toned(err.clone(), 13.0, Tone::Bad, palette));
    }
    let Some(tail) = state.tail.as_deref().filter(|tail| !tail.is_empty()) else {
        return result.child(empty_line(
            if state.loading {
                "Loading output…"
            } else {
                "No output yet"
            },
            palette,
        ));
    };
    let mut lines = col(fleet::INLINE_SPACE)
        .id("lane-output")
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&activity.scroll)
        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
            if event.delta.pixel_delta(px(16.0)).y > px(0.0) && this.activity.following {
                this.activity.following = false;
                cx.notify();
            }
        }));
    if activity.raw {
        lines = lines.child(fg(tail.to_owned(), 12.0, palette).font_family("Menlo").flex_shrink_0());
    } else {
        for (idx, block) in activity.blocks.iter().enumerate() {
            lines = lines.child(section(idx, block, activity.expanded.contains(&idx), palette, cx).flex_shrink_0());
        }
    }
    result.child(lines)
}

fn toolbar(activity: &Activity, state: &LaneTailState, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut actions = wrap_row(5.).w_full();
    for (raw, label) in [(false, "Activity"), (true, "Raw")] {
        actions = actions.child(chip(label, label, p, activity.raw == raw).on_click(cx.listener(
            move |this, _, _, cx| {
                this.activity.raw = raw;
                if this.activity.following {
                    this.activity.scroll.scroll_to_bottom();
                }
                cx.notify();
            },
        )));
    }
    actions = actions.child(div().flex_1());
    for count in [140, 300, 500] {
        actions = actions.child(
            chip(format!("lines-{count}"), count.to_string(), p, count == activity.lines)
                .aria_label(format!("{count} lines"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ActiveSheet::LaneTail(s)) = &this.ui.sheet
                        && !s.loading
                    {
                        this.activity.lines = count;
                        this.activity.following = true;
                        this.activity.expanded.clear();
                        this.refresh_tail(false);
                        cx.notify();
                    }
                })),
        );
    }
    actions
        .child(
            btn(
                "follow",
                if activity.following {
                    "Following"
                } else {
                    "Jump to latest"
                },
                p,
                Some(Tone::Accent),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.activity.following = !this.activity.following;
                if this.activity.following {
                    this.activity.scroll.scroll_to_bottom();
                    this.refresh_tail(false);
                }
                cx.notify();
            })),
        )
        .when_some(state.tail.as_ref(), |r, t| {
            r.child(copy("copy-log".to_owned(), t.clone(), p, cx))
        })
}

pub(super) fn copy(id: String, text: String, p: &Palette, cx: &Context<DroverApp>) -> gpui::Stateful<Div> {
    btn(id, "Copy", p, Some(Tone::Accent))
        .flex()
        .items_center()
        .gap(px(5.))
        .child(glyph(Icon::Copy, hsla(p.link), 13.))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            this.ui.show_toast("Copied", Tone::Ok);
            cx.notify();
        }))
}

fn command_label(block: &Block, p: &Palette) -> (Div, bool, bool) {
    let (cmd, long) = block.command();
    let prompt = block.kind == "prompt";
    let can_fold = (prompt || long) && block.status != "failed";
    let text = if prompt {
        format!("Original request · {} lines", block.lines.len())
    } else {
        cmd
    };
    let tone = match block.status.as_str() {
        "failed" => Tone::Bad,
        "completed" => Tone::Ok,
        _ => Tone::Muted,
    };
    let label = row(6.)
        .w_full()
        .child(glyph(
            if prompt { Icon::Events } else { Icon::Codex },
            hsla(p.mute),
            15.,
        ))
        .child(fg(text, 12., p).flex_1().when(!prompt, |r| r.font_family("Menlo")))
        .child(toned(block.status.clone(), 12., tone, p));
    (label, can_fold, long)
}

pub(super) fn rich_text(
    id: impl Into<SharedString>,
    text: &str,
    p: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    transcript::parse(text, false)
        .iter()
        .enumerate()
        .fold(col(fleet::INLINE_SPACE), |r, (idx, block)| {
            r.child(section(idx, block, true, p, cx).flex_shrink_0())
        })
        .id(id.into())
}

fn section(idx: usize, block: &Block, expanded: bool, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let depth = f32::from(block.indent) * 14. + f32::from(block.quoted.saturating_sub(1)) * 9.;
    let body = block_body(idx, block, expanded, p, cx).flex_1().min_w(px(0.));
    row(7.).w_full().items_start().pl(px(depth)).child(
        row(7.)
            .items_start()
            .flex_1()
            .min_w(px(0.))
            .id(("md", idx))
            .when(block.quoted > 0, |r| {
                r.border_l_2().border_color(hsla(p.edge)).pl(px(9.))
            })
            .when(!block.marker.is_empty(), |r| {
                r.child(muted(block.marker.clone(), 13., p))
            })
            .child(body),
    )
}

fn block_body(idx: usize, block: &Block, expanded: bool, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut section = col(4.).w_full();
    if block.kind == "rule" {
        return section.h(px(1.)).my(px(6.)).bg(hsla(p.edge));
    }
    if block.kind == "table" {
        return table(block, p);
    }
    let source = matches!(block.kind, "code" | "diff");
    if source {
        section = section.bg(hsla(p.card)).rounded(px(9.)).p(px(10.)).child(
            between(6.).child(muted(block.label.clone(), 12., p)).child(copy(
                format!("copy-{idx}"),
                block.text(),
                p,
                cx,
            )),
        );
    }
    if block.kind == "prompt" || block.kind == "tool" {
        let (label, can_fold, long) = command_label(block, p);
        if can_fold {
            section = section.child(
                label
                    .id(SharedString::from(format!("block-{idx}")))
                    .cursor_pointer()
                    .child(muted(if expanded { "Hide" } else { "Show" }, 12., p))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activity.following = false;
                        if !this.activity.expanded.remove(&idx) {
                            this.activity.expanded.insert(idx);
                        }
                        cx.notify();
                    })),
            );
            if !expanded {
                return section;
            }
        } else {
            section = section.child(label);
            if !long {
                return section;
            }
        }
    }
    if block.kind == "heading" {
        let size = match block.label.as_str() {
            "h1" => 18.,
            "h2" => 16.,
            _ => 14.,
        };
        section = section.font_weight(FontWeight::SEMIBOLD).text_size(px(size)).mt(px(6.));
    } else if source || block.kind == "tool" {
        section = section.font_family("Menlo").text_size(px(12.));
    } else {
        section = section.text_size(px(13.));
    }
    for (n, line) in block.lines.iter().enumerate() {
        section = section.child(styled_line(n, line, block.kind, p));
    }
    section
}

fn table(block: &Block, p: &Palette) -> Div {
    let count = block.columns.len().max(1);
    let widths = (0..count)
        .map(|i| {
            let longest = block
                .lines
                .iter()
                .skip(i)
                .step_by(count)
                .map(|cell| cell.text().chars().count())
                .max()
                .unwrap_or_default();
            px(f32::from(u16::try_from(longest.clamp(7, 32)).unwrap_or(20)) * 7. + 16.)
        })
        .collect::<Vec<_>>();
    let mut table = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .text_size(px(12.))
        .border_1()
        .border_color(hsla(p.edge));
    for (n, cells) in block.lines.chunks(count).enumerate() {
        let mut tr = row(0.).items_start().when(n.is_multiple_of(2), |r| r.bg(hsla(p.card)));
        for (i, ((line, width), align)) in cells.iter().zip(&widths).zip(&block.columns).enumerate() {
            let cell = styled_line(n * count + i, line, block.kind, p)
                .w(*width)
                .flex_shrink_0()
                .p(px(6.))
                .when(line.kind == "th", |c| c.font_weight(FontWeight::SEMIBOLD))
                .when(*align == "right", gpui::Styled::text_right)
                .when(*align == "center", gpui::Styled::text_center);
            tr = tr.child(cell);
        }
        table = table.child(tr);
    }
    div()
        .w_full()
        .child(div().w_full().id("table").overflow_x_scroll().child(table))
}

fn highlight(s: &Span, p: &Palette, base: Hsla) -> HighlightStyle {
    HighlightStyle {
        color: Some(if s.link.is_some() {
            hsla(p.link)
        } else {
            ink(s.ink, p, base)
        }),
        background_color: (s.ink == "inline").then(|| hsla(p.card)),
        font_weight: s.strong.then_some(FontWeight::SEMIBOLD),
        font_style: s.emphasis.then_some(FontStyle::Italic),
        strikethrough: s.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        underline: s.link.is_some().then(|| UnderlineStyle {
            thickness: px(1.),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn styled_line(n: usize, line: &Line, kind: &str, p: &Palette) -> Div {
    let base = match (kind, line.kind) {
        ("error", _) | (_, "del") => hsla(p.bad),
        ("success", _) | (_, "add") => hsla(p.ok),
        (_, "meta") => hsla(p.mute),
        _ => hsla(p.fg),
    };
    div()
        .w_full()
        .text_color(base)
        .when(matches!(line.kind, "add" | "del"), |r| r.bg(base.opacity(0.10)))
        .child(paragraph(n, line, p, base))
}

fn paragraph(n: usize, line: &Line, p: &Palette, base: Hsla) -> Paragraph {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut links = Vec::new();
    let mut ranges = Vec::new();
    for s in &line.spans {
        let start = text.len();
        text.push_str(&s.text);
        if text.len() > start {
            highlights.push((s.text.len(), highlight(s, p, base), s.ink == "inline"));
            if let Some(url) = &s.link {
                links.push(url.clone());
                ranges.push(start..text.len());
            }
        }
    }
    if text.is_empty() {
        text.push(' ');
    }
    Paragraph {
        n,
        text,
        highlights,
        links,
        ranges,
    }
}

#[derive(IntoElement)]
struct Paragraph {
    n: usize,
    text: String,
    highlights: Vec<(usize, HighlightStyle, bool)>,
    links: Vec<String>,
    ranges: Vec<std::ops::Range<usize>>,
}

impl Paragraph {
    fn words(&mut self, base: &TextStyle) -> StyledText {
        let text = std::mem::take(&mut self.text);
        let mut runs: Vec<_> = self
            .highlights
            .drain(..)
            .map(|(len, style, code)| {
                let mut styled = base.clone().highlight(style);
                if code {
                    styled.font_family = "Menlo".into();
                }
                styled.to_run(len)
            })
            .collect();
        if runs.is_empty() {
            runs.push(base.to_run(text.len()));
        }
        StyledText::new(text).with_runs(runs)
    }
}

impl RenderOnce for Paragraph {
    fn render(mut self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let words = self.words(&window.text_style());
        let Self { n, links, ranges, .. } = self;
        if links.is_empty() {
            return words.into_any_element();
        }
        InteractiveText::new(("link", n), words)
            .on_click(ranges, move |index, _, cx| {
                if let Some(url) = links.get(index) {
                    cx.open_url(url);
                }
            })
            .into_any_element()
    }
}

fn ink(key: &str, p: &Palette, base: Hsla) -> Hsla {
    match key {
        "keyword" => hsla(p.purple),
        "type" => hsla(p.cyan),
        "comment" => hsla(p.mute),
        "string" => hsla(p.ok),
        "number" => hsla(p.warn),
        "macro" | "link" | "inline" => hsla(p.link),
        _ => base,
    }
}

pub(super) fn diff(raw: &str, p: &Palette, cx: &Context<DroverApp>) -> Div {
    let stats = drover_client::presentation::board::diff_stats(raw);
    let mut changes = col(2.)
        .bg(hsla(p.card))
        .rounded(px(8.))
        .p(px(10.))
        .text_size(px(12.))
        .child(
            between(8.)
                .child(muted(
                    format!("{} files · +{} −{}", stats.files, stats.additions, stats.deletions),
                    12.,
                    p,
                ))
                .child(copy("copy-diff".into(), raw.to_owned(), p, cx)),
        );
    let lines = transcript::diff(raw).lines;
    for line in lines.iter().take(500) {
        changes = changes.child(styled_line(0, line, "diff", p).font_family("Menlo"));
    }
    changes.when(lines.len() > 500, |r| {
        r.child(muted("First 500 lines shown. Copy includes the full diff.", 12., p))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(raw: &str, lane: bool) -> Vec<String> {
        let palette = crate::model::theme::SchemeId::CleanLight.palette();
        let base = TextStyle::default();
        transcript::parse(raw, lane)
            .iter()
            .flat_map(|block| &block.lines)
            .map(|line| {
                let mut paragraph = paragraph(0, line, &palette, hsla(palette.fg));
                let text = paragraph.text.clone();
                drop(paragraph.words(&base));
                text
            })
            .collect()
    }

    #[test]
    fn lines_without_words_still_build_styled_text() {
        for lane in [false, true] {
            assert_eq!(
                text_of("```rust\nlet a = 1;\n\nlet b = 2;\n```", lane),
                ["let a = 1;", " ", "let b = 2;"]
            );
            assert_eq!(
                text_of("| a | b |\n|---|---|\n| **x** |  |", lane),
                ["a", "b", "x", " "]
            );
            assert_eq!(
                text_of("diff --git a/x b/x\n@@ -1 +1 @@\n\n", lane).first().unwrap(),
                "diff --git a/x b/x"
            );
        }
        assert_eq!(
            text_of("see `ไทย` https://x.com/__init__.py", false),
            ["see ไทย https://x.com/__init__.py"]
        );
    }
}

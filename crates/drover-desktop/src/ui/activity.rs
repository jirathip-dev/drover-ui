use super::DroverApp;
use super::style::{Layout, Ui, between, col, hsla, row, wrap_row};
use crate::model::controller::{ActiveSheet, LaneTailState, LoadedDiff};
use crate::model::fmt::Tone;
use crate::model::theme::Palette;
use drover_client::icons::Icon;
use drover_presentation::transcript::{self, Block, Line, Span};
use drover_presentation::{fleet, run::TailFollow};
use gpui::prelude::*;
use gpui::{
    ClipboardItem, Context, Div, FontStyle, FontWeight, HighlightStyle, Hsla, InteractiveText, ScrollEvent,
    ScrollHandle, SharedString, Stateful, StrikethroughStyle, StyledText, TextRun, TextStyle, UnderlineStyle, div, px,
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
                let keep = weak.update(cx, |this, cx| {
                    if this.ui.current_sheet_id() != Some(sheet_id) {
                        return this.ui.is_sheet_open(sheet_id);
                    }
                    let Some(ActiveSheet::LaneTail(lt)) = &this.ui.sheet else {
                        return false;
                    };
                    if !lt.loading
                        && super::menubar::is_main_open(cx)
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

impl Ui<'_> {
    pub(super) fn transcript(self, state: &LaneTailState) -> Div {
        let activity = &self.app.activity;
        let result = col(fleet::INLINE_SPACE)
            .flex_1()
            .min_h(px(0.0))
            .child(self.transcript_toolbar(activity, state))
            .children(state.error.as_ref().map(|err| self.failed(err, 13.0)));
        let Some(tail) = state.tail.as_deref().filter(|tail| !tail.is_empty()) else {
            let msg = if state.loading {
                "Loading output…"
            } else {
                "No output yet"
            };
            return result.child(self.empty(msg));
        };
        let lines = col(fleet::INLINE_SPACE)
            .id("lane-output")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&activity.scroll)
            .on_scroll(self.cx.listener(|app, event: &ScrollEvent, _, cx| {
                if event.delta.pixel_delta(px(16.0)).y > px(0.0) && app.activity.following {
                    app.activity.following = false;
                    cx.notify();
                }
            }));
        result.child(if activity.raw {
            lines.child(self.fg(tail.to_owned(), 12.0).font_family("Menlo").flex_shrink_0())
        } else {
            let blocks = activity.blocks.iter().enumerate();
            lines.children(blocks.map(|(idx, block)| self.block(idx, block, activity.expanded.contains(&idx))))
        })
    }

    fn transcript_toolbar(self, activity: &Activity, state: &LaneTailState) -> Div {
        let modes = [(false, "Activity"), (true, "Raw")].map(|(raw, label)| {
            self.chip(label, label, activity.raw == raw, move |app, _| {
                app.activity.raw = raw;
                if app.activity.following {
                    app.activity.scroll.scroll_to_bottom();
                }
            })
        });
        let counts = [140, 300, 500].map(|count| {
            let active = count == activity.lines;
            let chip = self.chip(format!("lines-{count}"), count.to_string(), active, move |app, _| {
                if matches!(&app.ui.sheet, Some(ActiveSheet::LaneTail(lane)) if !lane.loading) {
                    app.activity.lines = count;
                    app.activity.following = true;
                    app.activity.expanded.clear();
                    app.refresh_tail(false);
                }
            });
            chip.aria_label(format!("{count} lines"))
        });
        let follow_label = if activity.following {
            "Following"
        } else {
            "Jump to latest"
        };
        let follow = self.btn("follow", follow_label, Tone::Accent, |app, _| {
            app.activity.following ^= true;
            if app.activity.following {
                app.activity.scroll.scroll_to_bottom();
                app.refresh_tail(false);
            }
        });
        wrap_row(5.)
            .w_full()
            .children(modes)
            .child(div().flex_1())
            .children(counts)
            .child(follow)
            .children(state.tail.as_ref().map(|tail| self.copy("copy-log", tail)))
    }

    pub(super) fn copy(self, id: impl Into<SharedString>, text: &str) -> Stateful<Div> {
        self.copy_as(id, "Copy", Tone::Accent, text, "Copied".to_owned())
            .flex()
            .items_center()
            .gap(px(5.))
            .child(self.icon(Icon::Copy, Tone::Accent, 13.))
    }

    pub(super) fn copy_as(
        self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: Tone,
        text: &str,
        notice: String,
    ) -> Stateful<Div> {
        let text = text.to_owned();
        self.btn(id, label, tone, move |app, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            app.ui.show_toast(notice.clone(), Tone::Ok);
        })
    }

    fn command_label(self, block: &Block) -> (Div, bool, bool) {
        let (cmd, long) = block.command();
        let prompt = block.kind == "prompt";
        let can_fold = (prompt || long) && block.status != "failed";
        let (icon, text) = if prompt {
            (Icon::Events, format!("Original request · {} lines", block.lines.len()))
        } else {
            (Icon::Codex, cmd)
        };
        let tone = match block.status.as_str() {
            "failed" => Tone::Bad,
            "completed" => Tone::Ok,
            _ => Tone::Muted,
        };
        let text = self.fg(text, 12.).flex_1().when(!prompt, |r| r.font_family("Menlo"));
        let label = row(6.)
            .w_full()
            .child(self.icon(icon, Tone::Muted, 15.))
            .child(text)
            .child(self.toned(block.status.clone(), 12., tone));
        (label, can_fold, long)
    }

    pub(super) fn rich_text(self, id: impl Into<SharedString>, text: &str) -> Stateful<Div> {
        let blocks = transcript::parse(text, false);
        let blocks = blocks.iter().enumerate();
        col(fleet::INLINE_SPACE)
            .children(blocks.map(|(idx, block)| self.block(idx, block, true)))
            .id(id.into())
    }

    fn block(self, idx: usize, block: &Block, expanded: bool) -> Div {
        let depth = f32::from(block.indent) * 14. + f32::from(block.quoted.saturating_sub(1)) * 9.;
        let content = row(7.)
            .items_start()
            .fill()
            .id(("md", idx))
            .when(block.quoted > 0, |r| {
                r.border_l_2().border_color(hsla(self.p.edge)).pl(px(9.))
            })
            .children((!block.marker.is_empty()).then(|| self.muted(block.marker.clone(), 13.)))
            .child(self.block_body(idx, block, expanded).fill());
        row(7.)
            .w_full()
            .items_start()
            .flex_shrink_0()
            .pl(px(depth))
            .child(content)
    }

    fn block_body(self, idx: usize, block: &Block, expanded: bool) -> Div {
        let mut section = col(4.);
        let source = matches!(block.kind, "code" | "diff");
        match block.kind {
            "rule" => return section.h(px(1.)).my(px(6.)).bg(hsla(self.p.edge)),
            "table" => return self.table(block),
            "code" | "diff" => {
                let header = between(6.)
                    .child(self.muted(block.label.clone(), 12.))
                    .child(self.copy(format!("copy-{idx}"), &block.text()));
                section = section.bg(hsla(self.p.card)).rounded(px(9.)).p(px(10.)).child(header);
            }
            "prompt" | "tool" => {
                let (label, can_fold, long) = self.command_label(block);
                let folded = if can_fold { !expanded } else { !long };
                if can_fold {
                    let fold = label
                        .id(format!("block-{idx}"))
                        .cursor_pointer()
                        .child(self.muted(if expanded { "Hide" } else { "Show" }, 12.))
                        .on_click(self.on(move |app, _| {
                            app.activity.following = false;
                            if !app.activity.expanded.remove(&idx) {
                                app.activity.expanded.insert(idx);
                            }
                        }));
                    section = section.child(fold);
                } else {
                    section = section.child(label);
                }
                if folded {
                    return section;
                }
            }
            _ => {}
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
        let lines = block.lines.iter().enumerate();
        section.children(lines.map(|(n, line)| styled_line(n, line, block.kind, self.p)))
    }

    fn table(self, block: &Block) -> Div {
        let count = block.columns.len().max(1);
        let width = |i| {
            let cells = block.lines.iter().skip(i).step_by(count);
            let longest = cells.map(|cell| cell.text().chars().count()).max().unwrap_or_default();
            px(f32::from(u16::try_from(longest.clamp(7, 32)).unwrap_or(20)) * 7. + 16.)
        };
        let columns = (0..count).map(width).zip(&block.columns).collect::<Vec<_>>();
        let rows = block.lines.chunks(count).enumerate().map(|(n, cells)| {
            let cells = cells
                .iter()
                .zip(&columns)
                .enumerate()
                .map(|(i, (line, (width, align)))| {
                    styled_line(n * count + i, line, block.kind, self.p)
                        .w(*width)
                        .flex_shrink_0()
                        .p(px(6.))
                        .when(line.kind == "th", |c| c.font_weight(FontWeight::SEMIBOLD))
                        .when(**align == "right", gpui::Styled::text_right)
                        .when(**align == "center", gpui::Styled::text_center)
                });
            row(0.)
                .items_start()
                .when(n.is_multiple_of(2), |r| r.bg(hsla(self.p.card)))
                .children(cells)
        });
        let table = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .text_size(px(12.))
            .border_1()
            .border_color(hsla(self.p.edge))
            .children(rows);
        div()
            .w_full()
            .child(div().w_full().id("table").overflow_x_scroll().child(table))
    }

    pub(super) fn diff(self, diff: &LoadedDiff, repo: &str, number: u64) -> Div {
        let summary = diff.patch.summary;
        let notice = summary.notice().map(|text| self.toned(text, 12., Tone::Warn));
        let full = notice.as_ref().and_then(|_| self.s.full_diff_url(repo, number));
        let full = full.map(|url| {
            self.btn("full-diff", "Open full diff", Tone::Accent, move |_, cx| {
                cx.open_url(&url);
            })
        });
        let heading = wrap_row(8.)
            .fill()
            .child(self.muted(summary.totals(), 12.))
            .children(notice)
            .children(full);
        let lines = diff.patch.block.lines.iter();
        col(2.)
            .bg(hsla(self.p.card))
            .rounded(px(8.))
            .p(px(10.))
            .text_size(px(12.))
            .child(between(8.).child(heading).child(self.copy("copy-diff", &diff.raw)))
            .children(lines.map(|line| styled_line(0, line, "diff", self.p).font_family("Menlo")))
    }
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
    fn runs(&mut self, base: &TextStyle) -> Vec<TextRun> {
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
            runs.push(base.to_run(self.text.len()));
        }
        runs
    }

    fn words(&mut self, base: &TextStyle) -> StyledText {
        let runs = self.runs(base);
        StyledText::new(std::mem::take(&mut self.text)).with_runs(runs)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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
    fn long_diff_lines_wrap_inside_the_smallest_window() {
        let shaper = gpui::WindowTextSystem::new(Arc::new(gpui::TextSystem::new(Arc::new(gpui::NoopTextSystem))));
        let palette = crate::model::theme::SchemeId::CleanLight.palette();
        let base = TextStyle::default();
        assert_eq!(base.white_space, gpui::WhiteSpace::Normal);
        let width = crate::ui::MIN_WINDOW.width - px(120.);
        let long = format!(
            "diff --git a/x.rs b/x.rs\n+let x = \"{}\"; {}",
            "x".repeat(400),
            "word ".repeat(80)
        );
        for line in transcript::patch(&long).block.lines {
            let mut paragraph = paragraph(0, &line, &palette, hsla(palette.fg));
            let runs = paragraph.runs(&base);
            let text: SharedString = paragraph.text.clone().into();
            let rows = shaper
                .shape_text(text.clone(), px(12.), &runs, Some(width), None)
                .unwrap();
            assert_eq!(rows.first().unwrap().wrap_boundaries.is_empty(), !text.starts_with('+'));
            assert!(rows.iter().all(|row| row.size(px(18.)).width <= width), "{text}");
        }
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

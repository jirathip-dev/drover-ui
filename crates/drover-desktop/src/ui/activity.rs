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
        transcript::{self, Block, Line},
    },
};
use gpui::prelude::*;
use gpui::{
    ClipboardItem, Context, Div, FontWeight, HighlightStyle, Hsla, ScrollEvent, ScrollHandle, SharedString, StyledText,
    div, px,
};
use std::{collections::HashSet, time::Duration};

pub(super) struct Activity {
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
        self.activity = Activity::default();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let keep = weak.update(cx, |this, _| {
                    if this.ui.current_sheet_id() != Some(sheet_id) {
                        return false;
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

pub(super) fn rich_text(text: &str, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    transcript::parse(text, false)
        .iter()
        .enumerate()
        .fold(col(fleet::INLINE_SPACE), |r, (idx, block)| {
            r.child(section(idx, block, true, p, cx))
        })
}

fn section(idx: usize, block: &Block, expanded: bool, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut section = col(4.).w_full();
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
    if block.kind == "quote" {
        section = section.border_l_2().border_color(hsla(p.edge)).pl(px(8.));
    }
    if block.kind == "heading" {
        section = section.font_weight(FontWeight::SEMIBOLD).mt(px(6.));
    }
    if source || block.kind == "tool" {
        section = section.font_family("Menlo").text_size(px(12.));
    } else {
        section = section.text_size(px(13.));
    }
    for line in &block.lines {
        section = section.child(styled_line(line, block.kind, p));
    }
    section
}

fn styled_line(line: &Line, kind: &str, p: &Palette) -> Div {
    let base = match (kind, line.kind) {
        ("error", _) | (_, "del") => hsla(p.bad),
        (_, "add") => hsla(p.ok),
        (_, "meta") => hsla(p.mute),
        _ => hsla(p.fg),
    };
    let mut text = if kind == "bullet" {
        "• ".to_owned()
    } else {
        String::new()
    };
    let mut highlights = Vec::new();
    for s in &line.spans {
        let start = text.len();
        text.push_str(&s.text);
        let style = HighlightStyle {
            color: Some(ink(s.ink, p, base)),
            font_weight: (s.ink == "bold").then_some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        if text.len() > start {
            highlights.push((start..text.len(), style));
        }
    }
    if text.is_empty() {
        text.push(' ');
    }
    div()
        .w_full()
        .text_color(base)
        .when(matches!(line.kind, "add" | "del"), |r| r.bg(base.opacity(0.10)))
        .child(StyledText::new(text).with_highlights(highlights))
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
        changes = changes.child(styled_line(line, "diff", p).font_family("Menlo"));
    }
    changes.when(lines.len() > 500, |r| {
        r.child(muted("First 500 lines shown. Copy includes the full diff.", 12., p))
    })
}

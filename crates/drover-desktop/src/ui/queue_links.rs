use super::{
    DroverApp,
    style::{bracket_btn, btn, col, disclosure_heading, fg_bold, glyph, hsla, muted, row, tone_hsla, toned, wrap_row},
};
use crate::model::{fmt::Tone, theme::Palette};
use drover_client::presentation::rails::{RailRow, Stroke, Track};
use drover_client::{
    icons::Icon,
    presentation::fleet::{self, PullRow},
};
use gpui::{AnyElement, Bounds, Context, Div, PathBuilder, Pixels, canvas, div, point, prelude::*, px};

fn path(bounds: Bounds<Pixels>, track: Track) -> Option<gpui::Path> {
    let x = bounds.left() + px(f32::from(track.x));
    let left = bounds.left() + px(7.);
    let y = bounds.center().y;
    let mut path = PathBuilder::stroke(px(1.5));
    if matches!(track.stroke, Stroke::Through | Stroke::Fork) {
        path.move_to(point(x, bounds.top()));
        path.line_to(point(x, bounds.bottom()));
        if track.stroke == Stroke::Fork {
            path.move_to(point(left, y));
            path.line_to(point(x, y));
        }
    } else {
        let up = track.stroke == Stroke::Up;
        let radius = px(if up { -5. } else { 5. });
        path.move_to(point(left, y));
        path.line_to(point(x - px(5.), y));
        path.curve_to(point(x, y + radius), point(x, y));
        path.line_to(point(x, if up { bounds.top() } else { bounds.bottom() }));
    }
    path.build().ok()
}

pub(super) fn rail(rail: RailRow, key: String, p: &Palette, cx: &Context<DroverApp>) -> AnyElement {
    let palette = *p;
    let node = rail.has_node();
    let selected = rail.focused;
    let tracks = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for track in rail.tracks {
                if let Some(line) = path(bounds, track) {
                    window.paint_path(
                        line,
                        tone_hsla(&palette, track.tone).opacity(if track.dim { 0.16 } else { 0.65 }),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();
    let gutter = div()
        .relative()
        .flex_shrink_0()
        .w(px(f32::from(rail.width)))
        .child(tracks);
    if !node {
        return gutter.into_any_element();
    }
    let dot = div()
        .ml(px(3.))
        .rounded_full()
        .size(px(8.))
        .bg(hsla(if selected {
            p.link
        } else if rail.blocked {
            p.bg
        } else {
            p.mute
        }))
        .when(rail.blocked, |r| r.border_2().border_color(hsla(p.warn)));
    gutter
        .id(format!("rail-{key}"))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(dot)
        .aria_label(format!("Highlight dependencies of {key}"))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.ui.focused_node = (!selected).then(|| key.clone());
            cx.notify();
        }))
        .into_any_element()
}

pub(super) fn pulls(app: &DroverApp, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let needle = app.ui.search.trim().to_lowercase();
    let matches = fleet::pull_rows(&app.ui.board.snapshot)
        .into_iter()
        .filter(|pr| app.ui.repo_filter.is_empty() || app.ui.repo_filter == pr.repo)
        .filter(|pr| {
            needle.is_empty()
                || format!("{} #{} {} {}", pr.repo, pr.number, pr.title, pr.branch)
                    .to_lowercase()
                    .contains(&needle)
        })
        .collect::<Vec<_>>();
    if matches.is_empty() {
        return gpui::div();
    }
    let mut list = col(0.).child(
        disclosure_heading(
            "pr-list",
            &format!("Untracked & draft PRs · {}", matches.len()),
            app.ui.pulls_open,
            Tone::Muted,
            p,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.pulls_open = !this.ui.pulls_open;
            this.ui.confirm_ready = None;
            this.ui.confirm_link = None;
            cx.notify();
        })),
    );
    if app.ui.pulls_open {
        for pr in &matches {
            list = list.child(pull(app, pr, p, cx));
        }
    }
    list
}

fn pull(app: &DroverApp, pr: &PullRow, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let key = (pr.repo.clone(), pr.number);
    let busy = app.ui.ready_pending.contains(&key);
    let mut info = wrap_row(8.0)
        .child(row(5.).child(glyph(Icon::Pull, hsla(p.link), 14.)).child(toned(
            format!("{} PR #{}", pr.repo, pr.number),
            12.,
            Tone::Accent,
            p,
        )))
        .child(muted(if pr.tracked { "In queue" } else { "Untracked" }, 12., p))
        .when(pr.draft, |r| r.child(toned("Draft", 12., Tone::Warn, p)))
        .child(muted(pr.branch.clone(), 12., p).font_family("Menlo"))
        .when_some(pr.hold.clone(), |r, h| r.child(muted(h, 12., p)));
    if let Some(n) = pr.link_target().filter(|n| app.ui.can_link(&pr.repo, *n)) {
        info = info.child(link(app, pr, n, busy, p, cx));
    }
    if pr.draft {
        info = info.child(ready(app, pr, busy, p, cx));
    }
    if app.ui.confirm_ready.as_ref() == Some(pr)
        || app
            .ui
            .confirm_link
            .as_ref()
            .is_some_and(|(r, _, n)| r == &pr.repo && *n == pr.number)
    {
        info = info.child(
            btn(format!("cancel-{}-{}", pr.repo, pr.number), "Cancel", p, None).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.confirm_ready = None;
                    this.ui.confirm_link = None;
                    cx.notify();
                },
            )),
        );
    }
    col(5.)
        .py(px(fleet::ROW_SPACE))
        .border_b_1()
        .border_color(hsla(p.line))
        .child(fg_bold(pr.title.clone(), 14., p))
        .child(info)
}

fn link(
    app: &DroverApp,
    pr: &PullRow,
    n: u64,
    busy: bool,
    p: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let key = (pr.repo.clone(), n, pr.number);
    let target = pr.clone();
    let label = if app.ui.confirm_link.as_ref() == Some(&key) {
        format!("Confirm link · #{n}")
    } else {
        format!("Link to queue · #{n}")
    };
    bracket_btn(
        format!("link-{}-{}", pr.repo, pr.number),
        label,
        p,
        false,
        Some(Tone::Accent),
        busy,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        if busy || !fleet::pull_rows(&this.ui.board.snapshot).contains(&target) {
            return;
        }
        this.ui.confirm_ready = None;
        if this.ui.confirm_link.as_ref() == Some(&key) {
            this.ui.confirm_link = None;
            if this.ui.begin_link(&key.0, key.1) {
                let mut req = drover_client::QueueAddRequest::backlog(
                    key.0.clone(),
                    key.1,
                    this.ui.effective_actor().to_owned(),
                    false,
                );
                req.from_pr = Some(key.2);
                this.backend.enqueue(req, None);
            }
        } else {
            this.ui.confirm_link = Some(key.clone());
        }
        cx.notify();
    }))
}

fn ready(app: &DroverApp, pr: &PullRow, busy: bool, p: &Palette, cx: &Context<DroverApp>) -> gpui::Stateful<Div> {
    let key = (pr.repo.clone(), pr.number);
    let target = pr.clone();
    let pending = app.ui.confirm_ready.as_ref() == Some(pr);
    let label = if busy {
        "Updating…"
    } else if pending {
        "Confirm ready"
    } else {
        "Mark ready"
    };
    bracket_btn(
        format!("ready-{}-{}", pr.repo, pr.number),
        label,
        p,
        false,
        Some(Tone::Accent),
        busy,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        if busy || !fleet::pull_rows(&this.ui.board.snapshot).contains(&target) {
            return;
        }
        this.ui.confirm_link = None;
        if this.ui.confirm_ready.as_ref() == Some(&target) {
            this.ui.confirm_ready = None;
            if this.ui.ready_pending.insert(key.clone()) {
                this.backend.mark_ready(key.0.clone(), key.1);
            }
        } else {
            this.ui.confirm_ready = Some(target.clone());
        }
        cx.notify();
    }))
}

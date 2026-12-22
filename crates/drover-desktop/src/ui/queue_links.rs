use super::{
    DroverApp,
    style::{
        bracket_btn, btn, chip, col, disclosure_heading, empty_line, fg_bold, glyph, hsla, muted, row, toned, wrap_row,
    },
};
use crate::model::{fmt::Tone, theme::Palette};
use drover_client::{
    icons::Icon,
    presentation::fleet::{self, PullRow},
};
use gpui::{Context, Div, prelude::*, px};

pub(super) fn graph(app: &DroverApp, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let edges = fleet::edges(&app.ui.board.snapshot, &app.ui.repo_filter);
    let focus = app.ui.focused_node.as_ref().filter(|(repo, n)| {
        edges
            .iter()
            .any(|e| e.repo == *repo && [e.prerequisite, e.dependent].contains(n))
    });
    let mut list = col(6.).child(
        row(6.)
            .child(glyph(Icon::Graph, hsla(p.link), 16.))
            .child(fg_bold("Prerequisite → Dependent", 13., p))
            .when(focus.is_some(), |r| {
                r.child(btn("unfocus", "Clear", p, None).on_click(cx.listener(|this, _, _, cx| {
                    this.ui.focused_node = None;
                    cx.notify();
                })))
            }),
    );
    if edges.is_empty() {
        return list.child(empty_line("No pending dependencies", p));
    }
    for (idx, e) in edges.iter().enumerate() {
        if focus.is_some_and(|(repo, n)| e.repo != *repo || ![e.prerequisite, e.dependent].contains(n)) {
            continue;
        }
        let mut pair = row(10.);
        for n in [e.prerequisite, e.dependent] {
            let key = (e.repo.clone(), n);
            let selected = focus == Some(&key);
            if n == e.dependent {
                pair = pair.child(muted("→", 15., p));
            }
            pair = pair.child(
                chip(format!("edge-{idx}-{n}"), format!("{}#{n}", e.repo), p, selected)
                    .text_color(hsla(p.link))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ui.focused_node = (!selected).then_some(key.clone());
                        cx.notify();
                    })),
            );
        }
        list = list.child(pair);
    }
    if let Some((repo, n)) = focus {
        let label = app
            .ui
            .find_queue_entry(repo, *n)
            .and_then(|q| q.title.clone())
            .unwrap_or_else(|| format!("{repo}#{n}"));
        let key = (repo.clone(), *n);
        list = list.child(
            btn("open-focused", format!("Open · {label}"), p, Some(Tone::Accent))
                .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&key.0, key.1, cx))),
        );
    }
    list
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

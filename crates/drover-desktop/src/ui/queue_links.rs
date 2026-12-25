use super::style::{Layout, Ui, col, hsla, row, tone_hsla, wrap_row};
use crate::model::fmt::Tone;
use drover_client::icons::Icon;
use drover_presentation::fleet::{self, PullRow};
use drover_presentation::rails::{RailRow, Stroke, Track};
use gpui::{AnyElement, Bounds, Div, PathBuilder, Pixels, Stateful, canvas, div, point, prelude::*, px};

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

impl Ui<'_> {
    pub(super) fn rail(self, rail: RailRow, key: String) -> AnyElement {
        let p = *self.p;
        let (node, selected, blocked) = (rail.has_node(), rail.focused, rail.blocked);
        let gutter = div().relative().flex_shrink_0().w(px(f32::from(rail.width)));
        let paint = move |bounds, (), window: &mut gpui::Window, _: &mut gpui::App| {
            for track in rail.tracks {
                if let Some(line) = path(bounds, track) {
                    let ink = tone_hsla(&p, track.tone).opacity(if track.dim { 0.16 } else { 0.65 });
                    window.paint_path(line, ink);
                }
            }
        };
        let tracks = canvas(|_, _, _| (), paint).absolute().inset_0().size_full();
        let gutter = gutter.child(tracks);
        if !node {
            return gutter.into_any_element();
        }
        let fill = match (selected, blocked) {
            (true, _) => p.link,
            (_, true) => p.raised,
            _ => p.mute,
        };
        let dot = div()
            .ml(px(3.))
            .rounded_full()
            .size(px(8.))
            .bg(hsla(fill))
            .when(blocked, |r| r.border_2().border_color(hsla(p.mute)));
        gutter
            .id(format!("rail-{key}"))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(dot)
            .aria_label(format!("Highlight dependencies of {key}"))
            .on_click(self.on(move |app, _| app.ui.focused_node = (!selected).then(|| key.clone())))
            .into_any_element()
    }

    pub(super) fn pulls(self) -> Option<Div> {
        let needle = self.s.search.trim().to_lowercase();
        let view = self.s.repo_view();
        let mut rows = fleet::pull_rows(self.snap());
        rows.retain(|pr| {
            view.shows(&pr.repo)
                && format!("{} #{} {} {}", pr.repo, pr.number, pr.title, pr.branch)
                    .to_lowercase()
                    .contains(&needle)
        });
        if rows.is_empty() {
            return None;
        }
        let open = self.s.pulls_open;
        let label = format!("Untracked & draft PRs · {}", rows.len());
        let heading = self.disclosure("pr-list", &label, open, Tone::Muted, |app, _| {
            app.ui.pulls_open ^= true;
            app.ui.cancel_pull_confirm();
        });
        let shown = self.soft(rows.iter().filter(|_| open).map(|pr| self.pull(pr)));
        Some(col(0.).child(heading).children(shown))
    }

    fn pull(self, pr: &PullRow) -> Div {
        let id = format!("{}-{}", pr.repo, pr.number);
        let busy = self.s.ready_pending.contains(&(pr.repo.clone(), pr.number));
        let link = pr.link_target().filter(|n| self.s.can_link(&pr.repo, *n));
        let linking = matches!(&self.s.confirm_link, Some((repo, _, n)) if *repo == pr.repo && *n == pr.number);
        let confirming = linking || self.s.confirm_ready.as_ref() == Some(pr);
        let title = row(5.)
            .child(self.icon(Icon::Pull, Tone::Accent, 14.))
            .child(self.toned(format!("{} PR #{}", pr.repo, pr.number), 12., Tone::Accent));
        let info = wrap_row(8.0)
            .child(title)
            .child(self.muted(if pr.tracked { "In queue" } else { "Untracked" }, 12.))
            .children(pr.draft.then(|| self.toned("Draft", 12., Tone::Muted)))
            .child(self.mono(pr.branch.clone()))
            .children(pr.hold.clone().map(|hold| self.muted(hold, 12.)))
            .children(link.map(|n| self.link(&id, pr, n, busy)))
            .children(pr.draft.then(|| self.ready(&id, pr, busy)))
            .children(confirming.then(|| {
                self.btn(format!("cancel-{id}"), "Cancel", None, |app, _| {
                    app.ui.cancel_pull_confirm();
                })
            }));
        col(5.)
            .py(px(fleet::ROW_SPACE))
            .rule(self.p.line)
            .child(self.bold(pr.title.clone(), 14.))
            .child(info)
    }

    fn link(self, id: &str, pr: &PullRow, n: u64, busy: bool) -> Stateful<Div> {
        let key = (pr.repo.clone(), n, pr.number);
        let target = pr.clone();
        let confirming = self.s.confirm_link.as_ref() == Some(&key);
        let label = if confirming { "Confirm link" } else { "Link to queue" };
        self.toggle(
            format!("link-{id}"),
            format!("{label} · #{n}"),
            Tone::Accent,
            [false, busy],
            move |app, _| {
                if !app.ui.lists_pull(&target) {
                    return;
                }
                app.ui.confirm_ready = None;
                if app.ui.confirm_link.as_ref() != Some(&key) {
                    app.ui.confirm_link = Some(key.clone());
                    return;
                }
                app.ui.confirm_link = None;
                if app.ui.begin_link(&key.0, key.1) {
                    let actor = app.ui.effective_actor().to_owned();
                    let mut req = drover_client::QueueAddRequest::backlog(key.0.clone(), key.1, actor, false);
                    req.from_pr = Some(key.2);
                    app.backend.enqueue(req, None);
                }
            },
        )
    }

    fn ready(self, id: &str, pr: &PullRow, busy: bool) -> Stateful<Div> {
        let target = pr.clone();
        let label = if busy {
            "Updating…"
        } else if self.s.confirm_ready.as_ref() == Some(pr) {
            "Confirm ready"
        } else {
            "Mark ready"
        };
        self.toggle(
            format!("ready-{id}"),
            label,
            Tone::Accent,
            [false, busy],
            move |app, _| {
                if !app.ui.lists_pull(&target) {
                    return;
                }
                app.ui.confirm_link = None;
                if app.ui.confirm_ready.as_ref() != Some(&target) {
                    app.ui.confirm_ready = Some(target.clone());
                    return;
                }
                app.ui.confirm_ready = None;
                let key = (target.repo.clone(), target.number);
                if app.ui.ready_pending.insert(key.clone()) {
                    app.backend.mark_ready(key.0, key.1);
                }
            },
        )
    }
}

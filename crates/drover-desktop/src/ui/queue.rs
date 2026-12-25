use drover_client::{FleetIssue, QueueEntry, RecentDoneItem, icons::Icon};
use drover_presentation::bundles::{self, Bundle};
use drover_presentation::rails::{self, QueueLine, RailRow};
use drover_presentation::repos::{RepoFilter, RepoView};
use drover_presentation::{fleet, look};
use gpui::prelude::*;
use gpui::{AnyElement, Div, Stateful, div, px};
use std::collections::HashSet;

use crate::model::controller::{ActiveSheet, InputTarget, QueueFilter};
use crate::model::fmt::board::{RankedQueueEntry, recent_done_items};
use crate::model::fmt::{Tone, done_window_label, fmt_age, queue_key};

use super::style::{CARD_PAD, Layout, Ui, between, chevron, col, hsla, row, setup_badge_spec, wrap_row};

impl Ui<'_> {
    pub(super) fn queue_tab(self, compact: bool) -> Div {
        let body = col(8.0)
            .child(self.queue_header(compact))
            .children(self.hidden_repos())
            .child(self.queue_sections(compact));
        if self.s.queue_filter != QueueFilter::All {
            return body;
        }
        body.child(self.pulls().unwrap_or_else(div))
            .child(self.done_section())
            .child(self.open_issues())
    }

    pub(super) fn setup_badge(self) -> Option<Stateful<Div>> {
        let (label, tone) = setup_badge_spec(&self.s.setup_gaps())?;
        Some(self.flat("header-setup", label, tone, |app, _| {
            app.ui.open_sheet(ActiveSheet::setup());
        }))
    }

    fn queue_header(self, compact: bool) -> Div {
        let filtered = self.s.queue_filter == QueueFilter::Queued || self.s.prefs.epic_group;
        let search = self.search("Filter issues, repos or labels").fill().min_w(px(100.));
        let (inline, lower) = if compact {
            (None, Some(search))
        } else {
            (Some(search), None)
        };
        let graph = self.chip("dependencies", "Graph", self.s.graph_visible(), |app, _| {
            app.ui.toggle_graph();
        });
        let view_label = if filtered { "View •" } else { "View" };
        let toolbar = wrap_row(6.)
            .w_full()
            .child(self.repo_filters())
            .children(inline)
            .child(
                graph
                    .flex()
                    .gap(px(5.))
                    .items_center()
                    .child(self.icon(Icon::Graph, Tone::Accent, 15.)),
            )
            .child(self.chip("view-options", view_label, filtered, |app, _| {
                app.ui.open_sheet(ActiveSheet::View);
            }))
            .child(self.btn("jobs", "Jobs", None, |app, _| {
                app.ui.open_sheet(ActiveSheet::Jobs);
            }))
            .child(self.btn("q-new-issue-btn", "+ Issue", Tone::Accent, |app, _| {
                app.ui.open_new_issue_sheet();
                app.ui.active_input = Some(InputTarget::NewIssueTitle);
            }));
        col(6.).child(toolbar).children(lower)
    }

    pub(super) fn view_sheet(self) -> Div {
        let queued = self.s.queue_filter == QueueFilter::Queued;
        let options = wrap_row(8.)
            .child(self.chip("qf-queued", "Queued only", queued, move |app, _| {
                app.ui.queue_filter = if queued { QueueFilter::All } else { QueueFilter::Queued };
                app.ui.focused_node = None;
            }))
            .child(
                self.chip("qf-epics", "Group by epic", self.s.prefs.epic_group, |app, _| {
                    app.ui.prefs.epic_group ^= true;
                    app.ui.focused_node = None;
                    app.persist_prefs();
                }),
            );
        let drive = format!("Drive now · {}", self.s.repo_filter.action_scope());
        let actions = wrap_row(8.)
            .child(self.btn("q-backlog-btn", "Backlog", Tone::Accent, |app, _| {
                app.open_backlog_sheet();
            }))
            .child(self.btn("q-drive", drive, Tone::Ok, |app, _| {
                let repo = app.ui.selected_repo().map(str::to_owned);
                app.drive(repo);
            }));
        col(12.).child(options).child(self.selected_repo()).child(actions)
    }

    fn selected_repo(self) -> Div {
        let r = wrap_row(6.);
        let Some(selected) = self.s.selected_repo().map(str::to_owned) else {
            return r;
        };
        let current = self.s.known_repos().iter().find(|repo| repo.name == selected);
        let paused = current.is_some_and(|repo| repo.paused);
        let snap = self.snap();
        let holds = snap
            .queue
            .iter()
            .filter(|q| q.repo == selected && fleet::pr_wait(snap, q))
            .count();
        let label = if paused { "Resume repo" } else { "Pause repo" };
        r.children(current.map(|repo| {
            let (busy, cap) = (repo.in_flight, repo.effective_cap);
            self.muted(format!("{busy} in flight · {cap} slots · {holds} PR waits"), 12.)
        }))
        .child(self.btn("qrepo-toggle-pause", label, Tone::Accent, move |app, _| {
            app.set_repo_paused(&selected, !paused);
        }))
        .child(self.btn("qrepo-clear", "Clear filter", Tone::Muted, |app, _| {
            app.ui.clear_repo_filter();
        }))
    }

    pub(super) fn stats_grid(self) -> Div {
        let [live, asks, queued, merged] = fleet::summary(self.snap());
        let open = self.s.summary_open;
        let tiles = [
            ("Live lanes", live, Tone::Ok),
            ("Needs you", asks, Tone::Need),
            ("Queued", queued, Tone::Accent),
            ("Merged · 24h", merged, Tone::Ok),
        ];
        let tiles = tiles.map(|(label, n, tone)| {
            let count = self.toned(n.to_string(), 19., if n == 0 { Tone::Muted } else { tone });
            col(4.)
                .flex_1()
                .min_w(px(103.))
                .pad(12., 6.)
                .child(self.muted(label, 12.))
                .child(count.font_weight(gpui::FontWeight::SEMIBOLD))
        });
        let details = self.btn(
            "stats",
            if open { "Less" } else { "Details" },
            Tone::Accent,
            |app, _| {
                app.ui.summary_open ^= true;
            },
        );
        self.lifted(col(6.), look::CARD_RADIUS)
            .p(px(6.))
            .child(wrap_row(10.).w_full().children(tiles).child(details))
            .children(open.then(|| self.more_stats()))
    }

    fn more_stats(self) -> Div {
        let s = self.snap();
        let done = recent_done_items(
            &s.recent_done,
            s.status.as_ref(),
            &s.events,
            &RepoView::default(),
            "",
            168,
            self.now,
        );
        let stats = s.stats.as_ref();
        let spark = stats
            .map(|v| v.merged_daily.clone())
            .filter(|items| !items.is_empty())
            .unwrap_or_else(|| seven_day_spark(&done, self.now).to_vec());
        let total = stats.map_or(done.len(), |v| v.merged_7d);
        let blocked = fleet::blocked_count(s);
        let mut facts = vec![format!("{blocked} blocked · {} open issues", s.issues.len())];
        if let Some(v) = stats {
            facts.push(format!(
                "{} busy · {} approvals · {} owner · {} rate limited · {:.1} rounds per issue · {} in progress",
                v.busy, v.approval, v.owner, v.rate_limited, v.rounds_per_issue, v.in_progress
            ));
            facts.push(format!("{} in flight · {} slots", v.in_flight, v.in_flight_cap));
        }
        wrap_row(14.)
            .pad(12., 6.)
            .child(self.muted(format!("{total} merged · 7d"), 12.))
            .child(self.spark_bars(&spark).w(px(94.)))
            .children(facts.into_iter().map(|fact| self.muted(fact, 12.)))
    }

    pub(super) fn search(self, placeholder: &'static str) -> Div {
        let field = self.field("q-search-input", &self.s.search, placeholder, InputTarget::Search);
        let clear = || self.btn("q-search-clear", "×", Tone::Muted, |app, _| app.ui.search.clear());
        row(8.0)
            .w_full()
            .child(self.icon(Icon::Search, Tone::Muted, 16.0))
            .child(div().flex_1().child(field))
            .children((!self.s.search.is_empty()).then(clear))
    }

    pub(super) fn repo_filters(self) -> Div {
        let label = format!("{} ▾", self.s.repo_filter.label());
        let picker = self.btn("show-repos", label, None, |app, _| {
            app.ui.open_sheet(ActiveSheet::Fleets);
        });
        row(4.).child(picker.aria_label("Select repository"))
    }

    pub(super) fn hidden_repos(self) -> Option<Div> {
        let notice = self.s.repo_view().notice()?;
        let line = wrap_row(8.).child(self.muted(notice.text, 12.)).child(self.btn(
            "show-all-repos",
            notice.action,
            Tone::Accent,
            |app, _| {
                app.ui.set_repo_filter(RepoFilter::All);
            },
        ));
        Some(line.when(notice.none_active, |line| line.w_full().justify_center().py(px(24.))))
    }

    fn queue_sections(self, compact: bool) -> Div {
        let (s, snap, view) = (self.s, self.snap(), self.s.repo_view());
        let queued = s.queue_filter == QueueFilter::Queued;
        let lines = rails::lines(snap, &view, &s.search, queued, s.prefs.epic_group, |slug| {
            s.epic_collapsed.contains(slug)
        });
        if lines.is_empty() {
            return col(0.).children((!view.none_active()).then(|| self.empty("No matching queue items")));
        }
        let edges = s
            .graph_visible()
            .then(|| fleet::edges(snap, view.repo().unwrap_or_default()));
        let keys = lines.iter().map(QueueLine::key).collect::<Vec<_>>();
        let plan = rails::layout(&keys, &edges.unwrap_or_default(), s.focused_node.as_deref(), compact);
        let heads = lines.iter().map(|line| matches!(line, QueueLine::Section(..)));
        let heads: Vec<bool> = heads.collect();
        let mut groups: Vec<(Option<Div>, Vec<Div>)> = Vec::new();
        for (idx, ((line, key), rail)) in lines.into_iter().zip(keys).zip(plan).enumerate() {
            let last = heads.get(idx + 1).copied().unwrap_or(true);
            let row = self.queue_line(idx, line, last, rail, key);
            match groups.last_mut() {
                _ if heads.get(idx) == Some(&true) => groups.push((Some(row.px(px(CARD_PAD))), Vec::new())),
                Some((_, rows)) => rows.push(row),
                None => groups.push((None, vec![row])),
            }
        }
        col(0.).children(groups.into_iter().flat_map(|(heading, rows)| {
            let card = (!rows.is_empty()).then(|| {
                let card = self.lifted(col(0.).flex_shrink_0(), look::CARD_RADIUS);
                card.px(px(CARD_PAD)).children(rows)
            });
            heading.into_iter().chain(card)
        }))
    }

    fn queue_line(self, idx: usize, line: QueueLine<'_>, last: bool, rail: RailRow, key: String) -> Div {
        let content = match line {
            QueueLine::Section(label, count) => self
                .heading(format!("{label} · {count}"), Tone::Muted)
                .into_any_element(),
            QueueLine::Epic { slug, progress, folded } => self.epic_heading(idx, slug, &progress, folded),
            QueueLine::Bundle {
                bundle,
                shown,
                indented,
            } => div()
                .when(indented, |d| d.pl(px(18.)))
                .child(self.bundle_heading(&bundle, shown))
                .into_any_element(),
            QueueLine::Issue(item, nest) if nest.bundle => {
                let member = div().ml(px(7.)).pl(px(4.)).border_l_2().border_color(hsla(self.p.edge));
                div()
                    .when(nest.epic, |d| d.pl(px(18.)))
                    .child(member.child(self.queue_row(&item, false, last)))
                    .into_any_element()
            }
            QueueLine::Issue(item, nest) => self.queue_row(&item, nest.epic, last).into_any_element(),
        };
        div()
            .flex()
            .w_full()
            .flex_shrink_0()
            .when(rail.focused, |r| r.bg(self.tint(Tone::Accent).opacity(0.08)))
            .child(div().fill().child(content))
            .children((rail.width > 0).then(|| self.rail(rail, key)))
    }

    fn epic_heading(self, idx: usize, slug: String, progress: &str, folded: bool) -> AnyElement {
        self.toned(format!("{} {slug} · {progress}", chevron(!folded)), 12., Tone::Muted)
            .id(format!("epic-{idx}-{slug}"))
            .p(px(6.))
            .cursor_pointer()
            .on_click(self.on(move |app, _| {
                if !app.ui.epic_collapsed.remove(&slug) {
                    app.ui.epic_collapsed.insert(slug.clone());
                }
                app.ui.focused_node = None;
            }))
            .into_any_element()
    }

    fn bundle_heading(self, bundle: &Bundle, shown: u64) -> Stateful<Div> {
        let heading = bundle.heading(shown, self.now);
        let moving = bundle.running && self.app.fresh();
        row(8.)
            .id(format!("bundle-{}", bundle.key))
            .role(gpui::Role::Heading)
            .aria_label(heading.spoken)
            .pt(px(8.))
            .pb(px(2.))
            .child(self.phase_icon(format!("bundle-work-{}", bundle.key), heading.phase, moving))
            .child(self.pill(heading.label, Tone::Muted).min_w(px(0.)))
    }

    fn alone_note(self, id: String, text: String) -> Stateful<Div> {
        self.muted(text.clone(), 12.)
            .id(id)
            .role(gpui::Role::Note)
            .aria_label(text)
    }

    pub(super) fn sharing(self, q: &QueueEntry) -> Vec<Stateful<Div>> {
        let snap = self.snap();
        let others = bundles::companions(snap, q).into_iter().enumerate();
        let others = others.map(|(idx, name)| {
            self.fg(name.clone(), 12.)
                .id(format!("bundle-peer-{idx}"))
                .role(gpui::Role::ListItem)
                .aria_label(name)
                .pl(px(24.))
        });
        let heading = bundles::bundle(snap, q).map(|bundle| self.bundle_heading(&bundle, bundle.size));
        let alone = bundles::alone(snap, q).map(|why| self.alone_note("alone-reason".to_owned(), why.reason));
        heading.into_iter().chain(others).chain(alone).collect()
    }

    fn queue_row(self, item: &RankedQueueEntry<'_>, indented: bool, last: bool) -> Stateful<Div> {
        let q = item.entry;
        let (repo, issue) = (q.repo.clone(), q.issue);
        let reference = queue_key(&repo, issue);
        let (snap, fresh) = (self.snap(), self.app.fresh());
        let status = bundles::row_status(snap, q, fleet::active_check(snap, q, fresh), fresh);
        let title = fleet::issue_title(snap, &repo, issue);
        let age = status.started.map_or_else(
            || fmt_age(q.updated_at, self.now),
            |ts| format!("Running · {}", fmt_age(ts, self.now)),
        );
        let signal = self.phase_icon(format!("work-{reference}"), status.phase, status.moving);
        let info = row(10.)
            .min_w(px(0.))
            .overflow_hidden()
            .children((!status.label.is_empty()).then(|| self.pill(status.label, status.phase.tone).flex_shrink_0()))
            .children(q.pr_number.map(|n| self.pull_ref(n)))
            .children(status.machine.map(|on| {
                self.badge(format!("machine-{reference}"), on.icon, on.label, on.spoken)
                    .flex_shrink_0()
            }))
            .children(
                status
                    .reason
                    .map(|why| self.toned(why, 12., status.reason_tone).min_w(px(0.)).truncate()),
            );
        let note = bundles::alone(snap, q).map(|why| self.alone_note(format!("alone-{reference}"), why.note));
        self.list_row(format!("qrow-{repo}-{issue}"))
            .when(indented, |r| r.pl(px(18.)))
            .when(last, |r| r.border_color(gpui::transparent_black()))
            .on_click(self.on(move |app, _| app.open_issue_detail(&repo, issue)))
            .children(item.rank.map(|n| self.muted(n.to_string(), 12.).flex_shrink_0()))
            .child(signal)
            .child(
                col(3.)
                    .fill()
                    .child(self.headline(&reference, &title, false))
                    .child(info)
                    .children(note),
            )
            .child(self.muted(age, 12.).flex_shrink_0())
    }

    pub(super) fn conditions(self, q: &QueueEntry) -> impl Iterator<Item = Div> {
        let dependencies = fleet::dependencies(self.snap(), q);
        [
            ("Blocked by", dependencies.pending, Tone::Muted),
            ("Unverified", dependencies.unknown, Tone::Muted),
            ("Completed", dependencies.completed, Tone::Ok),
        ]
        .into_iter()
        .filter(|(_, items, _)| !items.is_empty())
        .map(|(label, items, tone)| (format!("{label} {}", fleet::refs(&items)), tone))
        .chain(bundles::detail_wait(self.snap(), q).map(|wait| (wait.to_owned(), Tone::Muted)))
        .map(move |(label, tone)| {
            let icon = if tone == Tone::Ok { Icon::Check } else { Icon::Alert };
            row(5.)
                .child(self.icon(icon, tone, 14.))
                .child(self.toned(label, 12., tone))
        })
    }

    fn done_section(self) -> Div {
        let (snap, prefs) = (self.snap(), &self.s.prefs);
        let (hours, open) = (prefs.done_hours, prefs.done_expanded);
        let items = recent_done_items(
            &snap.recent_done,
            snap.status.as_ref(),
            &snap.events,
            &self.s.repo_view(),
            &self.s.search,
            hours,
            self.now,
        );
        let window = done_window_label(hours);
        let wins = [24_u64, 72, 168].map(|h| {
            let state = [hours == h, false];
            self.toggle(
                format!("done-win-{h}"),
                done_window_label(h),
                Tone::Muted,
                state,
                move |app, _| {
                    app.ui.set_done_hours(h);
                    app.persist_prefs();
                    app.backend.set_done_hours(h);
                },
            )
        });
        let title = format!("{} Merged · {window} ({})", chevron(open), items.len());
        let toggle = self
            .toned(title, 11.0, Tone::Muted)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .id("done-toggle")
            .cursor_pointer()
            .on_click(self.on(|app, _| {
                app.ui.prefs.done_expanded ^= true;
                app.persist_prefs();
            }));
        let header = between(8.0)
            .mt(px(12.0))
            .pb(px(8.0))
            .child(toggle)
            .child(row(4.0).children(wins));
        let list = col(0.0).child(header);
        if !open {
            list
        } else if items.is_empty() {
            list.child(self.empty(format!("nothing merged in the last {window}")))
        } else {
            list.children(self.soft(items.iter().map(|item| self.done_row(item))))
        }
    }

    fn done_row(self, item: &RecentDoneItem) -> Stateful<Div> {
        let title = item.title.clone().unwrap_or_else(|| format!("issue #{}", item.issue));
        let age = fmt_age(item.merged_at, self.now);
        let sha = item.merge_sha.as_deref().map(|s| s.chars().take(7).collect::<String>());
        let target = item.clone();
        let info = row(10.)
            .child(self.toned("Merged", 12., Tone::Ok))
            .children(
                item.pr_number
                    .map(|n| self.toned(format!("PR #{n}"), 12., Tone::Accent)),
            )
            .children(sha.map(|sha| self.muted(sha, 12.)));
        let summary = col(3.)
            .fill()
            .child(self.headline(&queue_key(&item.repo, item.issue), &title, false))
            .child(info);
        self.list_row(format!("done-{}-{}", item.repo, item.issue))
            .on_click(self.on(move |app, _| {
                let sheet_id = app.ui.open_done_issue_sheet(&target);
                app.backend
                    .load_issue_events(sheet_id, target.repo.clone(), target.issue);
            }))
            .child(
                row(8.)
                    .fill()
                    .child(self.icon(Icon::Merge, Tone::Ok, 16.))
                    .child(summary),
            )
            .child(self.muted(age, 11.0))
    }

    fn open_issues(self) -> Div {
        let snap = self.snap();
        let queued: HashSet<String> = snap.queue.iter().map(|q| queue_key(&q.repo, q.issue)).collect();
        let query = self.s.search.trim().to_ascii_lowercase();
        let view = self.s.repo_view();
        let shown = |it: &&FleetIssue| {
            !queued.contains(&queue_key(&it.repo, it.number))
                && view.shows(&it.repo)
                && format!("{}#{} {} {}", it.repo, it.number, it.title, it.labels.join(" "))
                    .to_ascii_lowercase()
                    .contains(&query)
        };
        let filtered: Vec<&FleetIssue> = snap.issues.iter().filter(shown).collect();
        let open = self.s.open_expanded;
        let title = format!("{} Open issues · {}", chevron(open), filtered.len());
        let list = col(0.0).child(
            self.heading(title, Tone::Muted)
                .id("open-issues")
                .cursor_pointer()
                .on_click(self.on(|app, _| app.ui.open_expanded ^= true)),
        );
        if !open {
            return list;
        }
        if filtered.is_empty() {
            return list.child(self.empty("no unqueued open issues"));
        }
        let limit = self.s.issue_limit;
        let rest = filtered.len().saturating_sub(limit);
        list.children(self.soft(filtered.into_iter().take(limit).map(|issue| self.open_issue_row(issue))))
            .children((rest > 0).then(|| {
                div().py(px(8.0)).child(self.btn(
                    "q-more-issues",
                    format!("show more ({rest} left)"),
                    None,
                    |app, _| {
                        app.ui.issue_limit += 80;
                    },
                ))
            }))
    }

    fn open_issue_row(self, issue: &FleetIssue) -> Stateful<Div> {
        let (repo, num, enqueue_repo) = (issue.repo.clone(), issue.number, issue.repo.clone());
        let busy = self.s.is_issue_enqueuing(&repo, num);
        let label = if busy { "queuing…" } else { "enqueue" };
        let enqueue = self.toggle(
            format!("enq-{repo}-{num}"),
            label,
            Tone::Ok,
            [false, busy],
            move |app, cx| {
                cx.stop_propagation();
                app.enqueue_issue(&enqueue_repo, num, None);
            },
        );
        self.inbox_row(format!("open-{repo}-{num}"), &queue_key(&repo, num), &issue.title)
            .on_click(self.on(move |app, _| app.open_issue_detail(&repo, num)))
            .child(enqueue)
    }

    pub(super) fn inbox_row(self, id: String, reference: &str, title: &str) -> Stateful<Div> {
        self.list_row(id).child(
            row(8.0)
                .fill()
                .child(self.icon(Icon::Inbox, Tone::Muted, 16.))
                .child(self.headline(reference, title, false)),
        )
    }
}

fn seven_day_spark(items: &[RecentDoneItem], now: i64) -> [usize; 7] {
    let mut bins = [0_usize; 7];
    for item in items.iter().filter(|item| item.merged_at > 0) {
        let age_days = now.saturating_sub(item.merged_at).max(0) / 86_400;
        let slot = usize::try_from(age_days).ok().and_then(|age| 6_usize.checked_sub(age));
        if let Some(bin) = slot.and_then(|slot| bins.get_mut(slot)) {
            *bin += 1;
        }
    }
    bins
}

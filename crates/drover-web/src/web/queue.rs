use super::{
    App, BTreeSet, BoardSnapshot, ForgeItem, Icon, Sheet, Tone, api, badge, confirm, contains, empty, fleet, fmt,
    forge_url, icon, link, listen, load, model, opens, ops, pref, pressed, pull_tag, rhythm, rich, rows_or, save,
    selected, short_sha, soft, tone,
};
use drover_client::{FleetIssue, LaneInfo, QueueAddRequest, QueueEntry};
use drover_presentation::bundles::{self, Bundle};
use drover_presentation::rails::{self, QueueLine, RailRow, Stroke};
use leptos::prelude::*;

pub(super) fn summary(a: App) -> impl IntoView {
    let expanded = pref("show-stats", false);
    view! {<button class="summary" aria-expanded=move||selected(expanded.get()) on:click=move|_|expanded.update(|v|*v= !*v)>
        {move||a.read(|s|fleet::SUMMARY_LABELS.into_iter().zip(fleet::summary(s)).map(|(label,num)|view!{
            <span><small>{label}</small><strong>{num}</strong></span>}).collect_view())}
    </button>
    {move||expanded.get().then(||a.read(stats))}}
}

fn stats(s: &BoardSnapshot) -> AnyView {
    let Some(stats) = s.stats.as_ref() else {
        return empty("No statistics yet");
    };
    let total = stats.merged_7d;
    let daily = stats.merged_daily.iter();
    let values: Vec<_> = daily
        .map(|n| f64::from(u32::try_from(*n).unwrap_or(u32::MAX)))
        .collect();
    let data = [
        ("Busy", stats.busy.to_string()),
        ("Approval", stats.approval.to_string()),
        ("Owner", stats.owner.to_string()),
        ("Rate limited", stats.rate_limited.to_string()),
        ("Rounds / issue", format!("{:.1}", stats.rounds_per_issue)),
        ("Blocked", fleet::blocked_count(s).to_string()),
        ("In flight", stats.in_flight.to_string()),
        ("Slots", stats.in_flight_cap.to_string()),
        ("Open issues", s.issues.len().to_string()),
        ("In progress", stats.in_progress.to_string()),
    ];
    view! {<div class="stats"><div><strong>{total}" merged · 7d"</strong>{ops::spark(&values)}</div>
        {data.into_iter().map(|(label,v)|view!{<div><small>{label}</small><b>{v}</b></div>}).collect_view()}
    </div>}
    .into_any()
}
fn compact_width() -> RwSignal<bool> {
    let narrow = || {
        let query = window().match_media("(max-width: 560px)");
        query.ok().flatten().is_some_and(|m| m.matches())
    };
    let compact = RwSignal::new(narrow());
    listen(leptos::ev::resize, move |_| {
        if compact.get_untracked() != narrow() {
            compact.set(narrow());
        }
    });
    compact
}

pub(super) fn page(a: App) -> impl IntoView {
    let all_graph = pref("graph", matches!(load("dag").as_str(), "on" | "1"));
    let repo_graph = pref("repo-graph", true);
    let graph = move || {
        if a.repo.with(|v| v.repo().is_none()) {
            all_graph
        } else {
            repo_graph
        }
    };
    let outside = pref("ext-prs-expanded", false);
    let done = pref("done-expanded", false);
    let mode = a.queued_only;
    let limit = RwSignal::new(80usize);
    let focus = RwSignal::new(None::<String>);
    let compact = compact_width();
    let folded = RwSignal::new(serde_json::from_str::<BTreeSet<String>>(&load("epics-collapsed")).unwrap_or_default());
    Effect::new(move |_| {
        a.repo.track();
        a.query.track();
        for flag in [mode, a.epics, graph()] {
            flag.track();
        }
        folded.track();
        focus.set(None);
    });
    Effect::new(move |_| {
        let slugs = serde_json::to_string(&folded.get()).unwrap_or_default();
        save("epics-collapsed", &slugs);
    });
    let window_button = move |h: u64| {
        let choose = move || {
            a.hours.set(h);
            save("done-hours", &h.to_string());
            done.set(true);
            a.refresh();
        };
        pressed(fmt::done_window_label(h), move || a.hours.get() == h, choose)
    };
    view! {
        <div class="searchbar queue-toolbar">{super::filters(a)}{super::search(a)}
            <button class="graph-switch" aria-pressed=move||selected(graph().get()) on:click=move|_|graph().update(|x|*x= !*x)>{icon(Icon::Graph)}"Graph"</button>
            <button class="view-switch" class:active=move||mode.get()||a.epics.get() aria-label="View options" title="View options" on:click=move|_|a.show(Sheet::View)>{icon(Icon::Ops)}<span class="wide">"View"</span></button>
            <button on:click=move|_|a.open_jobs()>{icon(Icon::Jobs)}"Jobs"</button>
            <button class="primary" aria-label="New issue" title="New issue" on:click=move|_|a.show(Sheet::NewIssue)>"+"<span class="wide">"Issue"</span></button>
        </div>
        {super::hidden_repos(a)}
        {move||a.read(|s|queue_list(a,s,folded,RailView{enabled:graph().get(),compact:compact.get(),focus}))}
        {move||(!mode.get()).then(||a.read(|s|external(a,s,outside)))}
        <section hidden=move||mode.get()>
        <div class="between"><button aria-expanded=move||selected(done.get()) on:click=move|_|done.update(|v|*v= !*v)>{move||if done.get(){"▾ Merged"}else{"▸ Merged"}}</button>
        <div class="segmented">{[24,72,168].into_iter().map(window_button).collect_view()}</div></div>
        {move||done.get().then(||a.read(|s|recent(a,s)))}
        </section>
        {move||(!mode.get()).then(||a.read(|s|open(a,s,limit)))}
    }
}

pub(super) fn options(a: App) -> AnyView {
    let toggle = |label, on: RwSignal<bool>| pressed(label, move || on.get(), move || on.update(|v| *v = !*v));
    view! {
        <div class="actions">{toggle("Queued only",a.queued_only)}{toggle("Group by epic",a.epics)}</div>
        <div class="actions">{move||a.read(|s|repo_details(a,s))}</div>
        <div class="actions">
            {opens(a,Sheet::Backlog,(icon(Icon::Inbox),"Backlog"))}
            <button on:click=move|_|ops::drive(a)>"Drive now"</button>
        </div>
    }
    .into_any()
}

fn repo_details(a: App, s: &BoardSnapshot) -> Option<AnyView> {
    let repo = a.repo.with(|v| v.repo().map(str::to_owned))?;
    let r = s.status.iter().flat_map(|st| &st.repos).find(|r| r.name == repo)?;
    let live = |l: &&LaneInfo| l.repo.as_ref() == Some(&repo) && l.is_live();
    let live = s.lanes.iter().filter(live).count();
    let waits = |q: &&QueueEntry| q.repo == repo && fleet::pr_wait(s, q);
    let waits = s.queue.iter().filter(waits).count();
    let (active, slots) = (r.in_flight, r.effective_cap);
    Some(
        view! {
            <small>{format!("{live} live · {active} in flight · {slots} slots · {waits} PR waits")}</small>
            {ops::pause(a,&repo,r.paused)}
        }
        .into_any(),
    )
}
#[derive(Clone, Copy)]
struct RailView {
    enabled: bool,
    compact: bool,
    focus: RwSignal<Option<String>>,
}

fn rail(row: RailRow, key: String, focus: RwSignal<Option<String>>) -> AnyView {
    let node = row.has_node();
    let tracks = row.tracks.into_iter().map(|t|{
        let shape = match t.stroke {
            Stroke::Through => "through", Stroke::Up => "up", Stroke::Down => "down", Stroke::Fork => "fork",
        };
        let dim = if t.dim { " dim" } else { "" };
        view!{<span aria-hidden="true" class=format!("track {shape} {}{dim}",tone(t.tone)) style:width=format!("{}px",t.x-7)/>}
    }).collect_view();
    let label = format!("Highlight dependencies of {key}");
    view!{<div class="rail" style:width=format!("{}px",row.width)>
        {tracks}
        {node.then(||view!{<button class="rail-node" class:blocked=row.blocked aria-label=label aria-pressed=selected(row.focused)
            on:click=move|_|focus.set((!row.focused).then(||key.clone()))/>})}
    </div>}.into_any()
}

fn queue_list(a: App, s: &BoardSnapshot, folded: RwSignal<BTreeSet<String>>, graph: RailView) -> AnyView {
    let (view, query) = (a.repo_view(s), a.query.get());
    let (only, epic) = (a.queued_only.get(), a.epics.get());
    let lines = folded.with(|keys| rails::lines(s, &view, &query, only, epic, |slug| keys.contains(slug)));
    if lines.is_empty() && view.none_active() {
        return ().into_any();
    }
    if lines.is_empty() {
        return empty("No matching queue items");
    }
    let edges = if graph.enabled {
        fleet::edges(s, view.repo().unwrap_or_default())
    } else {
        vec![]
    };
    let keys = lines.iter().map(QueueLine::key).collect::<Vec<_>>();
    let plan = rails::layout(&keys, &edges, graph.focus.get().as_deref(), graph.compact);
    let line_row = |((line, key), row): ((QueueLine<'_>, String), RailRow)| {
        let content = match line {
            QueueLine::Section(label, count) => view! {<h2>{label}" · "{count}</h2>}.into_any(),
            QueueLine::Issue(item, nest) => {
                view! {<div class:indent=nest.epic class:bundled=nest.bundle>{entry(a,s,&item)}</div>}.into_any()
            }
            QueueLine::Bundle {
                bundle,
                shown,
                indented,
            } => view! {<div class:indent=indented>{bundle_heading(a,bundle,shown)}</div>}.into_any(),
            QueueLine::Epic {
                slug,
                progress,
                folded: hidden,
            } => {
                let name = format!("{} {slug} · {progress}", if hidden { "▸" } else { "▾" });
                let toggle = move |_| {
                    folded.update(|keys| {
                        if !keys.remove(&slug) {
                            keys.insert(slug.clone());
                        }
                    });
                };
                view! {<button class="epic" aria-expanded=selected(!hidden) on:click=toggle>{name}</button>}.into_any()
            }
        };
        let focused = row.focused;
        view! {<div class="queue-line" class:focused=focused>
            <div class="grow">{content}</div>{(row.width>0).then(||rail(row,key,graph.focus))}
        </div>}
    };
    let mut groups: Vec<(Option<AnyView>, Vec<AnyView>)> = Vec::new();
    for line in lines.into_iter().zip(keys).zip(plan) {
        let heading = matches!(line.0.0, QueueLine::Section(..));
        let row = line_row(line).into_any();
        match groups.last_mut() {
            _ if heading => groups.push((Some(row), Vec::new())),
            Some((_, rows)) => rows.push(row),
            None => groups.push((None, vec![row])),
        }
    }
    let cards = groups.into_iter().map(|(heading, rows)| (heading, soft(rows)));
    view! {<section class="queue-rows">{cards.collect_view()}</section>}.into_any()
}

pub(super) fn bundle_heading(a: App, bundle: Bundle, shown: u64) -> AnyView {
    let bundle = StoredValue::new(bundle);
    let heading = move || bundle.with_value(|b| b.heading(shown, a.clock.get()));
    let phase = a
        .clock
        .with_untracked(|now| bundle.with_value(|b| b.heading(shown, *now).phase));
    let motion = if a.recent() && bundle.with_value(|b| b.running) {
        " moving"
    } else {
        ""
    };
    view! {<h3 class="bundle" aria-label=move||heading().spoken>
        <span class=format!("phase-icon {} {}{motion}",tone(phase.tone),rhythm(phase))
            style:--cycle=format!("{}ms",phase.cycle_ms)>{icon(phase.icon)}</span>
        <span>{move||heading().label}</span>
    </h3>}
    .into_any()
}

pub(super) fn sharing(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let peers = bundles::bundle(s, q).map(|bundle| {
        let size = bundle.size;
        let others = bundles::companions(s, q)
            .into_iter()
            .map(|name| view! {<li>{name}</li>});
        view! {<div class="peers">{bundle_heading(a,bundle,size)}<ul>{others.collect_view()}</ul></div>}
    });
    view! {{peers}{bundles::alone(s,q).map(|why|view!{<div class="alone">{why.reason}</div>})}}.into_any()
}

pub(super) fn reason(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let deps = fleet::dependencies(s, q);
    let detail = bundles::detail_wait(s, q).map(str::to_owned);
    let mut asks = s.asks.iter();
    let ask = asks.find(|x| x.repo == q.repo && x.issue == Some(q.issue) && x.is_open());
    view!{
        {(!deps.pending.is_empty()).then(||view!{<div class="muted">"Blocked by "{fleet::refs(&deps.pending)}</div>})}
        {(!deps.unknown.is_empty()).then(||view!{<div class="muted">"Dependencies · "{fleet::refs(&deps.unknown)}</div>})}
        {detail.map(|w|view!{<div class="waiting">{w}</div>})}
        {ask.map(|x|view!{<div class="attention"><button class="need" on:click=move|_|a.show(Sheet::Requests)>"Needs you →"</button>{rich::text(a,&x.question,false)}</div>})}
    }.into_any()
}
fn entry(a: App, s: &BoardSnapshot, item: &model::RankedQueueEntry<'_>) -> AnyView {
    let q = item.entry;
    let repo = q.repo.clone();
    let number = q.issue;
    let reference = fmt::queue_key(&repo, number);
    let title = fleet::issue_title(s, &repo, number);
    let fresh = a.recent();
    let work = bundles::row_status(s, q, fleet::active_check(s, q, fresh), fresh);
    let tint = tone(work.phase.tone);
    let motion = if work.moving { " moving" } else { "" };
    let age = work.started.map_or_else(
        || fmt::fmt_age(q.updated_at, s.fetched_at),
        |started| format!("Running · {}", fmt::fmt_age(started, a.clock.get_untracked())),
    );
    view!{<button class="item compact-row" title=title.clone() on:click=move|_|a.show(Sheet::Issue(repo.clone(),number))>
        {item.rank.map(|n|view!{<small class="rank">{n}</small>})}
        <span class=format!("phase-icon {tint} {}{motion}",rhythm(work.phase))
            style:--cycle=format!("{}ms",work.phase.cycle_ms)>{icon(work.phase.icon)}</span>
        <div class="grow"><div class="headline"><strong>{reference.clone()}</strong>{(title!=reference).then(||format!("  {title}"))}</div>
            <div class="meta">{(!work.label.is_empty()).then(||view!{<b class=tint>{work.label}</b>})}
                {q.pr_number.map(pull_tag)}
                {work.machine.map(badge)}
                {work.reason.map(|reason|view!{<span class=format!("reason {}",tone(work.reason_tone))>{reason}</span>})}
            </div>
            {bundles::alone(s,q).map(|why|view!{<div class="alone">{why.note}</div>})}
        </div>
        <small class="age">{age}</small>
    </button>}.into_any()
}

fn recent(a: App, s: &BoardSnapshot) -> AnyView {
    if a.hours.get() != s.done_hours {
        return empty("Loading merge history…");
    }
    let rows = model::recent_done_items(
        &s.recent_done,
        s.status.as_ref(),
        &s.events,
        &a.repo_view(s),
        &a.query.get(),
        s.done_hours,
        s.fetched_at,
    );
    let rows = rows.into_iter().map(|i| {
        let title = i.title.unwrap_or_default();
        let age = fmt::fmt_age(i.merged_at, s.fetched_at);
        let meta = view! {<span class="good">"Merged"</span>
        {i.pr_number.map(pull_tag)}{i.merge_sha.as_deref().map(short_sha)}};
        issue_item(
            a,
            &i.repo,
            i.issue,
            title,
            (Icon::Merge, "good"),
            meta,
            view! {<small>{age}</small>},
        )
    });
    rows_or(
        soft(rows.collect()).into_iter().collect(),
        "No matching merges in this window",
    )
}
fn open(a: App, s: &BoardSnapshot, limit: RwSignal<usize>) -> AnyView {
    let view = a.repo_view(s);
    let query = a.query.get();
    let shown = |i: &&FleetIssue| {
        let text = format!("{}#{} {} {}", i.repo, i.number, i.title, i.labels.join(" "));
        !i.queued && view.shows(&i.repo) && contains(&text, &query)
    };
    let issues = s.issues.iter().filter(shown).collect::<Vec<_>>();
    let n = issues.len();
    if n == 0 {
        return ().into_any();
    }
    view!{<details open=!query.is_empty()><summary>"Open issues · "{n}</summary>
        {soft(issues.into_iter().take(limit.get()).map(|i|issue_button(a,&i.repo,i.number,&i.title,&i.labels)).collect())}
        {(n>limit.get()).then(||view!{<button on:click=move|_|limit.update(|n|*n+=80)>"Show more"</button>})}
    </details>}.into_any()
}
fn issue_item(
    a: App,
    repo: &str,
    n: u64,
    title: String,
    glyph: (Icon, &str),
    meta: impl IntoView + 'static,
    age: impl IntoView + 'static,
) -> AnyView {
    let target = Sheet::Issue(repo.to_owned(), n);
    view!{<button class="item" on:click=move|_|a.show(target.clone())>
        <span class=format!("phase-icon {}",glyph.1)>{icon(glyph.0)}</span>
        <div class="grow"><div class="headline"><strong>{fmt::queue_key(repo,n)}</strong>" "{title}</div><div class="meta">{meta}</div></div>
        {age}
    </button>}.into_any()
}
pub(super) fn issue_button(a: App, repo: &str, n: u64, title: &str, labels: &[String]) -> AnyView {
    issue_item(
        a,
        repo,
        n,
        title.to_owned(),
        (Icon::Inbox, "muted"),
        labels.join(" · "),
        (),
    )
}
pub(super) fn ready(a: App, repo: &str, num: u64) -> AnyView {
    let repo = repo.to_owned();
    view! {<button on:click=move|_|{
        if confirm(&format!("Mark {repo} PR #{num} ready for review?")){
            let r=repo.clone();a.action(async move{api().mark_pr_ready(&r,num).await},"Ready for review",false);
        }
    }>"Mark ready"</button>}
    .into_any()
}
fn adopt(a: App, repo: String, issue: u64, pr: u64) {
    let linkable = |p: fleet::PullRow| p.repo == repo && p.number == pr && p.link_target() == Some(issue);
    let eligible = a.read_untracked(|s| fleet::pull_rows(s).into_iter().any(linkable));
    if !eligible {
        a.message("This issue is tracked, held, or no longer open", Tone::Bad);
        return;
    }
    if !confirm(&format!("Link PR #{pr} to {repo}#{issue} in the queue?")) {
        return;
    }
    let mut request = QueueAddRequest::backlog(repo, issue, "ui".to_owned(), false);
    request.from_pr = Some(pr);
    a.action(async move { api().queue_add(&request).await }, "PR linked", false);
}
fn external(a: App, s: &BoardSnapshot, expanded: RwSignal<bool>) -> AnyView {
    let view = a.repo_view(s);
    let search = a.query.get();
    let shown = |p: &fleet::PullRow| {
        let text = format!("{} #{} {} {}", p.repo, p.number, p.title, p.branch);
        view.shows(&p.repo) && contains(&text, &search)
    };
    let rows = fleet::pull_rows(s).into_iter().filter(shown).map(|p| {
        let n = p.number;
        let action = p.link_target().map(|i| {
            let name = p.repo.clone();
            view! {<button on:click=move|_|adopt(a,name.clone(),i,n)>{format!("Link to queue · #{i}")}</button>}
        });
        view!{<div class="item"><div class="grow"><strong>{p.title}</strong>
            <div class="meta">{icon(Icon::Pull)}{link(format!("{} PR #{n}",p.repo),&forge_url(s,ForgeItem::Pull,&p.repo,n,Some(&p.url)))}<span>{if p.tracked {"In queue"}else{"Untracked"}}</span>
            {(!p.branch.is_empty()).then(||view!{<code>{p.branch}</code>})}
            {p.draft.then(||view!{<span>"Draft"</span>})}</div>
            {p.hold.map(|why|view!{<small>{why}</small>})}</div>
            <div class="actions">{action}{p.draft.then(||ready(a,&p.repo,n))}</div></div>}.into_any()
    }).collect::<Vec<_>>();
    if rows.is_empty() {
        return ().into_any();
    }
    let title = format!("Untracked & draft PRs · {}", rows.len());
    view!{<section><button class="disclosure" on:click=move|_|expanded.update(|v|*v= !*v) aria-expanded=selected(expanded.get())>{if expanded.get(){"▾ "}else{"▸ "}}{title}</button>{expanded.get().then(||soft(rows))}</section>}.into_any()
}

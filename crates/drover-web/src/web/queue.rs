use super::{
    App, BTreeSet, BoardSnapshot, ForgeItem, Icon, Sheet, api, confirm, contains, empty, fleet, fmt, forge_url, icon,
    link, load, model, ops, pref, save, selected, tone,
};
use drover_client::presentation::rails::{self, QueueLine, RailRow, Stroke};
use drover_client::{QueueAddRequest, QueueEntry};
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
    let values = stats
        .merged_daily
        .iter()
        .map(|n| f64::from(u32::try_from(*n).unwrap_or(u32::MAX)))
        .collect::<Vec<_>>();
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
        window()
            .match_media("(max-width: 560px)")
            .ok()
            .flatten()
            .is_some_and(|m| m.matches())
    };
    let compact = RwSignal::new(narrow());
    let resize = window_event_listener(leptos::ev::resize, move |_| {
        if compact.get_untracked() != narrow() {
            compact.set(narrow());
        }
    });
    on_cleanup(move || resize.remove());
    compact
}

pub(super) fn page(a: App) -> impl IntoView {
    let epic = a.options().epics;
    let all_graph = pref("graph", matches!(load("dag").as_str(), "on" | "1"));
    let repo_graph = pref("repo-graph", true);
    let graph = move || {
        if a.repo.with(String::is_empty) {
            all_graph
        } else {
            repo_graph
        }
    };
    let outside = pref("ext-prs-expanded", false);
    let done = pref("done-expanded", false);
    let mode = a.options().queued_only;
    let focus = RwSignal::new(None::<String>);
    let compact = compact_width();
    let folded = RwSignal::new(serde_json::from_str::<BTreeSet<String>>(&load("epics-collapsed")).unwrap_or_default());
    Effect::new(move |_| {
        a.repo.track();
        a.query.track();
        mode.track();
        epic.track();
        folded.track();
        graph().track();
        focus.set(None);
    });
    let limit = RwSignal::new(80usize);
    Effect::new(move |_| {
        save(
            "epics-collapsed",
            &serde_json::to_string(&folded.get()).unwrap_or_default(),
        );
    });
    view! {
        <div class="searchbar queue-toolbar">{super::filters(a)}{super::search(a)}
            <button class="graph-switch" aria-pressed=move||selected(graph().get()) on:click=move|_|graph().update(|x|*x= !*x)>{icon(Icon::Graph)}"Graph"</button>
            <button class="view-switch" class:active=move||mode.get()||epic.get() aria-label="View options" title="View options" on:click=move|_|a.show(Sheet::View)>{icon(Icon::Ops)}<span class="wide">"View"</span></button>
            <button on:click=move|_|a.open_jobs()>{icon(Icon::Jobs)}"Jobs"</button>
            <button class="primary" aria-label="New issue" title="New issue" on:click=move|_|a.show(Sheet::NewIssue)>"+"<span class="wide">"Issue"</span></button>
        </div>
        {move||a.read(|s|queue_list(a,s,mode.get(),epic.get(),folded, RailView{enabled:graph().get(),compact:compact.get(),focus}))}
        {move||(!mode.get()).then(||a.read(|s|external(a,s,outside)))}
        <section hidden=move||mode.get()>
        <div class="between"><button aria-expanded=move||selected(done.get()) on:click=move|_|done.update(|v|*v= !*v)>{move||if done.get(){"▾ Merged"}else{"▸ Merged"}}</button>
        <div class="segmented">{[24,72,168].into_iter().map(|h|view!{
            <button aria-pressed=move||selected(a.hours.get()==h) on:click=move|_|{a.hours.set(h);save("done-hours",&h.to_string());done.set(true);a.refresh();}>{fmt::done_window_label(h)}</button>
        }).collect_view()}</div></div>
        {move||done.get().then(||a.read(|s|recent(a,s)))}
        </section>
        {move||(!mode.get()).then(||a.read(|s|open(a,s,limit)))}
    }
}

pub(super) fn options(a: App) -> AnyView {
    let mode = a.options().queued_only;
    let epic = a.options().epics;
    view!{
        <div class="actions">
            <button aria-pressed=move||selected(mode.get()) on:click=move|_|mode.update(|x|*x= !*x)>"Queued only"</button>
            <button aria-pressed=move||selected(epic.get()) on:click=move|_|epic.update(|x|*x= !*x)>"Group by epic"</button>
        </div>
        <div class="actions">{move||a.read(|s|repo_details(a,s))}</div>
        <div class="actions">
            <button on:click=move|_|a.show(Sheet::Backlog)>{icon(Icon::Inbox)}"Backlog"</button>
            <button on:click=move|_|ops::drive(a)>"Drive now"</button>
        </div>
    }.into_any()
}

fn repo_details(a: App, s: &BoardSnapshot) -> AnyView {
    let repo = a.repo.get();
    let Some(r) = s.status.iter().flat_map(|st| &st.repos).find(|r| r.name == repo) else {
        return ().into_any();
    };
    let holds = s
        .queue
        .iter()
        .filter(|q| q.repo == repo && fleet::pr_wait(s, q))
        .count();
    let paused = r.paused;
    let live = s
        .lanes
        .iter()
        .filter(|l| l.repo.as_ref() == Some(&repo) && l.is_live())
        .count();
    let label = format!(
        "{live} live · {} in flight · {} slots · {holds} PR waits",
        r.in_flight, r.effective_cap
    );
    view! {<small>{label}</small>{ops::pause(a,&repo,paused)}}.into_any()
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

fn queue_list(
    a: App,
    s: &BoardSnapshot,
    only: bool,
    epic: bool,
    folded: RwSignal<BTreeSet<String>>,
    graph: RailView,
) -> AnyView {
    let repo = a.repo.get();
    let lines = folded.with(|keys| rails::lines(s, &repo, &a.query.get(), only, epic, |slug| keys.contains(slug)));
    if lines.is_empty() {
        return empty("No matching queue items");
    }
    let edges = if graph.enabled { fleet::edges(s, &repo) } else { vec![] };
    let keys = lines.iter().map(QueueLine::key).collect::<Vec<_>>();
    let plan = rails::layout(&keys, &edges, graph.focus.get().as_deref(), graph.compact);
    let rows = lines
        .into_iter()
        .zip(keys)
        .zip(plan)
        .map(|((line, key), row)| {
            let content = match line {
                QueueLine::Section(label, count) => view! {<h2>{label}" · "{count}</h2>}.into_any(),
                QueueLine::Issue(item, indented) => {
                    view! {<div class:indent=indented>{entry(a,s,&item)}</div>}.into_any()
                }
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
                    view! {<button class="role epic" aria-expanded=selected(!hidden) on:click=toggle>{name}</button>}
                        .into_any()
                }
            };
            let focused = row.focused;
            view! {<div class="queue-line" class:focused=focused>
                <div class="grow">{content}</div>{(row.width>0).then(||rail(row,key,graph.focus))}
            </div>}
        })
        .collect_view();
    view! {<section class="queue-rows">{rows}</section>}.into_any()
}

pub(super) fn reason(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let deps = fleet::dependencies(s, q);
    let detail = fleet::wait_reason(q).map(str::to_owned);
    let ask = s
        .asks
        .iter()
        .find(|x| x.repo == q.repo && x.issue == Some(q.issue) && x.is_open())
        .map(|x| x.question.clone());
    view!{
        {(!deps.pending.is_empty()).then(||view!{<div class="warn">"Blocked by "{fleet::refs(&deps.pending)}</div>})}
        {(!deps.unknown.is_empty()).then(||view!{<div class="muted">"Dependencies · "{fleet::refs(&deps.unknown)}</div>})}
        {detail.map(|w|view!{<div class="waiting">{w}</div>})}
        {ask.map(|text|view!{<div class="attention"><button class="warn" on:click=move|_|a.show(Sheet::Requests)>"Needs you →"</button>{super::rich::text(a,&text,false)}</div>})}
    }.into_any()
}
fn entry(a: App, s: &BoardSnapshot, item: &model::RankedQueueEntry<'_>) -> AnyView {
    let q = item.entry;
    let repo = q.repo.clone();
    let number = q.issue;
    let reference = fmt::queue_key(&repo, number);
    let title = fleet::issue_title(s, &repo, number);
    let fresh = a.recent();
    let checking = fleet::active_check(s, q, fresh);
    let work = fmt::work::queue_status(s, q, checking, fresh);
    let state = work.label;
    let tint = tone(work.phase.tone);
    let class = super::rhythm(work.phase);
    let motion = if work.moving { " moving" } else { "" };
    let age = work.started.map_or_else(
        || fmt::fmt_age(q.updated_at, s.fetched_at),
        |started| format!("Running · {}", fmt::fmt_age(started, a.clock.get_untracked())),
    );
    let name = title.clone();
    view!{<button class="item compact-row" title=name on:click=move|_|a.show(Sheet::Issue(repo.clone(),number))>
        {item.rank.map(|n|view!{<small class="rank">{n}</small>})}
        <span class=format!("phase-icon {tint} {class}{motion}")
            style:--cycle=format!("{}ms",work.phase.cycle_ms)>{icon(work.phase.icon)}</span>
        <div class="grow"><div class="headline"><strong>{reference.clone()}</strong>{(title!=reference).then(||format!("  {title}"))}</div>
            <div class="meta"><b class=tint>{state}</b>
                {q.pr_number.map(|p|view!{<span class="link">{icon(Icon::Pull)}{format!("PR #{p}")}</span>})}
                {work.reason.map(|reason|view!{<span class=format!("reason {}",tone(work.reason_tone))>{reason}</span>})}
            </div>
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
        &a.repo.get(),
        &a.query.get(),
        s.done_hours,
        s.fetched_at,
    );
    if rows.is_empty() {
        return empty("No matching merges in this window");
    }
    rows.into_iter().map(|i|{
        let reference=fmt::queue_key(&i.repo,i.issue);
        view!{<button class="item" on:click=move|_|a.show(Sheet::Issue(i.repo.clone(),i.issue))>
            <span class="phase-icon role">{icon(Icon::Merge)}</span><div class="grow"><div class="headline"><strong>{reference}</strong>" "{i.title.unwrap_or_default()}</div><div class="meta"><span class="role">"Merged"</span>
            {i.pr_number.map(|n|view!{<span class="link">{icon(Icon::Pull)}{format!("PR #{n}")}</span>})}{i.merge_sha.map(|h|view!{<code>{h.chars().take(8).collect::<String>()}</code>})}</div></div><small>{fmt::fmt_age(i.merged_at,s.fetched_at)}</small>
        </button>}
    }).collect_view().into_any()
}
fn open(a: App, s: &BoardSnapshot, limit: RwSignal<usize>) -> AnyView {
    let repo = a.repo.get();
    let query = a.query.get();
    let issues = s
        .issues
        .iter()
        .filter(|i| {
            !i.queued
                && (repo.is_empty() || i.repo == repo)
                && contains(
                    &format!("{}#{} {} {}", i.repo, i.number, i.title, i.labels.join(" ")),
                    &query,
                )
        })
        .collect::<Vec<_>>();
    let n = issues.len();
    if n == 0 {
        return ().into_any();
    }
    view!{<details open=!query.is_empty()><summary>"Open issues · "{n}</summary>
        {issues.into_iter().take(limit.get()).map(|i|issue_button(a,&i.repo,i.number,&i.title,&i.labels)).collect_view()}
        {(n>limit.get()).then(||view!{<button on:click=move|_|limit.update(|n|*n+=80)>"Show more"</button>})}
    </details>}.into_any()
}
pub(super) fn issue_button(a: App, repo: &str, n: u64, title: &str, labels: &[String]) -> AnyView {
    let target = repo.to_owned();
    view!{<button class="item" on:click=move|_|a.show(Sheet::Issue(target.clone(),n))>
        <span class="phase-icon muted">{icon(Icon::Inbox)}</span><div class="grow"><div class="headline"><strong>{fmt::queue_key(repo,n)}</strong>" "{title.to_owned()}</div><div class="meta">{labels.join(" · ")}</div></div>
    </button>}.into_any()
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
    let eligible = a.board.with_untracked(|b| {
        fleet::pull_rows(&b.snapshot)
            .into_iter()
            .any(|p| p.repo == repo && p.number == pr && p.link_target() == Some(issue))
    });
    if !eligible {
        a.message("This issue is tracked, held, or no longer open");
        return;
    }
    if !confirm(&format!("Link PR #{pr} to {repo}#{issue} in the queue?")) {
        return;
    }
    a.action(
        async move {
            api()
                .queue_add(&QueueAddRequest {
                    repo,
                    issue,
                    actor: Some("ui".into()),
                    spike: false,
                    spike_timebox_secs: None,
                    from_pr: Some(pr),
                })
                .await
        },
        "PR linked",
        false,
    );
}
fn external(a: App, s: &BoardSnapshot, expanded: RwSignal<bool>) -> AnyView {
    let filter = a.repo.get();
    let search = a.query.get();
    let mut rows = vec![];
    for p in fleet::pull_rows(s) {
        if !filter.is_empty() && filter != p.repo
            || !contains(&format!("{} #{} {} {}", p.repo, p.number, p.title, p.branch), &search)
        {
            continue;
        }
        let n = p.number;
        let action = p.link_target().map(|i| {
            let name = p.repo.clone();
            view! {<button on:click=move|_|adopt(a,name.clone(),i,n)>{format!("Link to queue · #{i}")}</button>}
        });
        rows.push(view!{<div class="item"><div class="grow"><strong>{p.title}</strong>
            <div class="meta">{icon(Icon::Pull)}{link(format!("{} PR #{n}",p.repo),&forge_url(s,ForgeItem::Pull,&p.repo,n,Some(&p.url)))}<span>{if p.tracked {"In queue"}else{"Untracked"}}</span>
            {(!p.branch.is_empty()).then(||view!{<code>{p.branch}</code>})}
            {p.draft.then(||view!{<span>"Draft"</span>})}</div>
            {p.hold.map(|why|view!{<small>{why}</small>})}</div>
            <div class="actions">{action}{p.draft.then(||ready(a,&p.repo,n))}</div></div>}.into_any());
    }
    if rows.is_empty() {
        return ().into_any();
    }
    let title = format!("Untracked & draft PRs · {}", rows.len());
    view!{<section><button class="disclosure" on:click=move|_|expanded.update(|v|*v= !*v) aria-expanded=selected(expanded.get())>{if expanded.get(){"▾ "}else{"▸ "}}{title}</button>{expanded.get().then_some(rows)}</section>}.into_any()
}

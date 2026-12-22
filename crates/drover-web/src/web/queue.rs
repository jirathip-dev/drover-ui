use super::{
    App, BTreeSet, BoardSnapshot, ForgeItem, Icon, Sheet, api, confirm, contains, empty, fleet, fmt, forge_url, icon,
    link, load, model, ops, pref, save, selected, tone,
};
use drover_client::{QueueAddRequest, QueueEntry};
use leptos::prelude::*;
use std::collections::HashMap;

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
pub(super) fn page(a: App) -> impl IntoView {
    let epic = pref("epic-group", true);
    let graph = pref("graph", load("dag") == "on");
    let outside = pref("ext-prs-expanded", false);
    let done = pref("done-expanded", false);
    let mode = RwSignal::new(false);
    let focus = RwSignal::new(None::<(String, u64)>);
    let limit = RwSignal::new(80usize);
    let folded = RwSignal::new(serde_json::from_str::<BTreeSet<String>>(&load("epics-collapsed")).unwrap_or_default());
    Effect::new(move |_| {
        save(
            "epics-collapsed",
            &serde_json::to_string(&folded.get()).unwrap_or_default(),
        );
    });
    view! {
        <div class="actions">
            <button aria-pressed=move||selected(mode.get()) on:click=move|_|mode.update(|x|*x= !*x)>"Queued only"</button>
            <button aria-pressed=move||selected(epic.get()) on:click=move|_|epic.update(|x|*x= !*x)>"Epics"</button>
            <button aria-pressed=move||selected(graph.get()) on:click=move|_|graph.update(|x|*x= !*x)>{icon(Icon::Graph)}"Graph"</button>
            {move||a.read(|s|repo_details(a,s))}
        </div>
        {move||graph.get().then(||a.read(|s|dependencies(a,s,focus)))}
        {move||a.read(|s|external(a,s,outside))}
        {move||a.read(|s|queue_list(a,s,mode.get(),epic.get(),folded))}
        <section>
        <div class="between"><button aria-expanded=move||selected(done.get()) on:click=move|_|done.update(|v|*v= !*v)>{move||if done.get(){"▾ Merged"}else{"▸ Merged"}}</button>
        <div class="segmented">{[24,72,168].into_iter().map(|h|view!{
            <button aria-pressed=move||selected(a.hours.get()==h) on:click=move|_|{a.hours.set(h);save("done-hours",&h.to_string());done.set(true);a.refresh();}>{fmt::done_window_label(h)}</button>
        }).collect_view()}</div></div>
        {move||done.get().then(||a.read(|s|recent(a,s)))}
        </section>
        {move||(!mode.get()).then(||a.read(|s|open(a,s,limit)))}
    }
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
fn dependencies(a: App, s: &BoardSnapshot, focus: RwSignal<Option<(String, u64)>>) -> AnyView {
    let current = focus.get();
    let edges = fleet::edges(s, &a.repo.get());
    if edges.is_empty() {
        return empty("No active dependencies in this view");
    }
    let edge_count = edges.len();
    let node = |repo: &str, num: u64| {
        let key = (repo.to_owned(), num);
        let picked = current.as_ref() == Some(&key);
        let label = model::pick_queue_entry(&s.queue, repo, num)
            .and_then(|q| q.title.clone())
            .unwrap_or_else(|| "Not queued".into());
        view! {<button class="node" aria-pressed=selected(picked) on:click=move|_|focus.set(if picked{None}else{Some(key.clone())})>
            <span class="link">{fmt::queue_key(repo,num)}</span><span>{label}</span>
        </button>}
    };
    let rows=edges.iter().map(|e|{
        let dim=current.as_ref().is_some_and(|(r,n)|*r!=e.repo||(*n!=e.prerequisite&&*n!=e.dependent));
        view!{<div class="edge" class:dim=dim>{node(&e.repo,e.prerequisite)}<span class="arrow" aria-label="blocks">"⟶"</span>{node(&e.repo,e.dependent)}</div>}
    }).collect_view();
    view!{<section class="graph">
        <div class="between"><h2>"Dependencies · "{edge_count}</h2>{current.map(|(r,n)|{
            let title=format!("Open {r}#{n}");
            view!{<button class="link" on:click=move|_|a.show(Sheet::Issue(r.clone(),n))>{title}</button><button on:click=move|_|focus.set(None)>"Clear"</button>}
        })}</div>
        <small>"Select an issue to see what it needs and what it blocks."</small>{rows}
    </section>}.into_any()
}

fn queue_list(a: App, s: &BoardSnapshot, only: bool, epic: bool, folded: RwSignal<BTreeSet<String>>) -> AnyView {
    let labels = s
        .issues
        .iter()
        .map(|i| (fmt::queue_key(&i.repo, i.number), i.labels.as_slice()))
        .collect::<HashMap<_, _>>();
    let (active, queued) = model::partition_queue_sections(&s.queue, &labels, &a.repo.get(), &a.query.get());
    let progress = model::epic_progress(&s.issues, &s.closed_epic_issues, &s.queue);
    let mut out = vec![];
    for (title, items) in [("In progress", active), ("Queued", queued)] {
        if items.is_empty() || only && title == "In progress" {
            continue;
        }
        let count = items.len();
        let segments = model::group_queue_segments(&items, &labels, epic);
        let rows=segments.into_iter().map(|segment|match segment{
            model::QueueSegment::Single(item)=>entry(a,s,&item),
            model::QueueSegment::Epic{slug,items}=>{
                let hidden=folded.with(|keys|keys.contains(&slug));
                let name=format!("{} {slug} · {}",if hidden{"▸"}else{"▾"},model::epic_progress_label(&progress,&slug,items.len()));
                let toggle=move|_|folded.update(|keys|{if !keys.remove(&slug){keys.insert(slug.clone());}});
                view!{<div class="epic"><button class="role" aria-expanded=selected(!hidden) on:click=toggle>{name}</button>
                    {(!hidden).then(||items.iter().map(|i|entry(a,s,i)).collect_view())}</div>}.into_any()
            }
        }).collect_view();
        out.push(view! {<section><h2>{title}" · "{count}</h2>{rows}</section>}.into_any());
    }
    if out.is_empty() {
        return empty("No matching queue items");
    }
    out.into_any()
}
pub(super) fn reason(s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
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
        {ask.map(|text|view!{<div class="warn">"Needs you · "{text}</div>})}
    }.into_any()
}
fn entry(a: App, s: &BoardSnapshot, item: &model::RankedQueueEntry<'_>) -> AnyView {
    let q = item.entry;
    let repo = q.repo.clone();
    let number = q.issue;
    let reference = fmt::queue_key(&repo, number);
    let title = q
        .title
        .clone()
        .or_else(|| {
            s.issues
                .iter()
                .find(|i| i.repo == repo && i.number == number)
                .map(|i| i.title.clone())
        })
        .unwrap_or_else(|| reference.clone());
    let state = q.stage.as_str();
    let cap = s
        .status
        .iter()
        .flat_map(|st| &st.repos)
        .find(|r| r.name == repo)
        .map_or(0, |r| r.max_rounds);
    let round = if cap > 0 {
        format!("Round {}/{}", q.round, cap)
    } else {
        format!("Round {}", q.round)
    };
    let pr = q
        .pr_number
        .map(|p| view! {<span class="link">{icon(Icon::Pull)}{format!("PR #{p}")}</span>});
    let moving = fleet::active_check(s, q, a.recent());
    let label = if q.pr_draft { "Draft" } else { state };
    let click = move |_| a.show(Sheet::Issue(repo.clone(), number));
    let rank = item.rank;
    view!{<button class="item" on:click=click>
        {rank.map(|n|view!{<small class="rank">{n}</small>})}
        <div class="grow"><strong>{title}</strong>
            <div class="meta"><span class="link">{reference}</span>{pr}{q.workflow.spike.is_some().then(||view!{<span class="role">"Spike"</span>})}{(q.round>0).then_some(round)}
                {q.lane.clone().map(|name|view!{<code>{name}</code>})}
                {q.last_verdict.clone().map(|v|view!{<span>{v}</span>})}
            </div>{reason(s,q)}
        </div>
        <div class="end"><strong class=tone(model::stage_tone(q.stage))>{moving.then(||super::activity(true))}{label}</strong><small>{fmt::fmt_age(q.updated_at,s.fetched_at)}</small></div>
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
            {icon(Icon::Check)}<div class="grow"><strong>{i.title.unwrap_or_default()}</strong><div class="meta"><span class="link">{reference}</span>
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
    view!{<section><h2>"Open issues · "{n}</h2>
        {issues.into_iter().take(limit.get()).map(|i|issue_button(a,&i.repo,i.number,&i.title,&i.labels)).collect_view()}
        {(n>limit.get()).then(||view!{<button on:click=move|_|limit.update(|n|*n+=80)>"Show more"</button>})}
    </section>}.into_any()
}
pub(super) fn issue_button(a: App, repo: &str, n: u64, title: &str, labels: &[String]) -> AnyView {
    let target = repo.to_owned();
    view!{<button class="item" on:click=move|_|a.show(Sheet::Issue(target.clone(),n))>
        <div class="grow"><strong>{title.to_owned()}</strong><div class="meta"><span class="link">{fmt::queue_key(repo,n)}</span>{labels.join(" · ")}</div></div>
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

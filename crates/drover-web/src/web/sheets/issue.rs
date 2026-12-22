use super::{
    App, BoardSnapshot, ForgeItem, Icon, IssueStage, QueueEntry, Sheet, api, confirm, enqueue, events, fleet, fmt,
    forge_url, icon, link, model, queue, rich, spawn_local, tone,
};
use drover_client::{EventRecord, EventsQuery, presentation::gates};
use leptos::prelude::*;

fn move_top(a: App, repo: String, n: u64) {
    let mut ordered = a.board.with_untracked(|b| {
        b.snapshot
            .queue
            .iter()
            .filter(|q| q.repo == repo && !q.stage.is_terminal())
            .map(|q| (q.position, q.issue))
            .collect::<Vec<_>>()
    });
    ordered.sort_unstable();
    if !ordered.iter().any(|(_, i)| *i == n) {
        a.message("Issue left the queue");
        return;
    }
    let order = std::iter::once(n)
        .chain(ordered.into_iter().map(|(_, i)| i).filter(|i| *i != n))
        .collect::<Vec<_>>();
    a.action(
        async move { api().queue_reorder(&repo, &order, Some("ui")).await },
        "Moved to top",
        false,
    );
}
fn edits(a: App, repo: &str, n: u64, q: Option<&QueueEntry>, issue: Option<&drover_client::FleetIssue>) -> AnyView {
    let state = issue.map_or("", |i| i.state.as_str());
    let act = model::issue_sheet_actions(q, state, issue.and_then(|i| i.stage));
    let source = repo.to_owned();
    let Some(item) = q else {
        return if act.can_enqueue && issue.is_some_and(|i| !i.queued) {
            view! {<button class="primary" on:click=move|_|enqueue(a,source.clone(),n,true,false)>"Add to queue"</button>}
                .into_any()
        } else {
            ().into_any()
        };
    };
    let parked = item.stage == IssueStage::Parked;
    let r = source.clone();
    let target = source.clone();
    view!{<div class="actions">
        {act.can_queue_act.then(||view!{
            <button on:click=move|_|move_top(a,r.clone(),n)>"Move to top"</button>
            <button on:click=move|_|{
                let name=target.clone();
                a.action(async move{api().queue_set_parked(&name,n,!parked,Some("ui")).await},if parked{"Unparked"}else{"Parked"},false);
            }>{if parked{"Unpark"}else{"Park"}}</button>
        })}
        {act.can_remove.then(||view!{<button class="bad" on:click=move|_|{
            if confirm(&format!("Remove {source}#{n} from the queue? The issue will stay on the forge.")){
                let name=source.clone();
                a.action(async move{api().queue_remove(&name,n).await},"Removed from queue",true);
            }
        }>"Remove from queue"</button>})}
    </div>}.into_any()
}
fn blockers(a: App, repo: &str, n: u64) -> AnyView {
    let Some(initial) = a.board.with_untracked(|b| {
        let s = &b.snapshot;
        let q = model::pick_queue_entry(&s.queue, repo, n)?;
        let issue = s.issues.iter().find(|i| i.repo == repo && i.number == n);
        let act = model::issue_sheet_actions(Some(q), issue.map_or("", |i| i.state.as_str()), None);
        act.can_queue_act.then(|| q.blocked_by.clone())
    }) else {
        return ().into_any();
    };
    let value = RwSignal::new(fleet::refs(&initial));
    let start = RwSignal::new(initial);
    let source = repo.to_owned();
    view!{<form class="blockers" on:submit=move|e|{
        e.prevent_default();
        let text=value.get_untracked();
        let next=fmt::parse_blockers(&text,n);
        if !text.trim().is_empty()&&next.is_empty(){a.error.set("Enter valid issue numbers or clear the field".to_owned());return}
        let current=a.board.with_untracked(|b|model::pick_queue_entry(&b.snapshot.queue,&source,n).filter(|q|!q.stage.is_terminal()).map(|q|q.blocked_by.clone()));
        if current!=Some(start.get_untracked()){a.error.set("Dependencies changed. Reopen the issue to edit them.".to_owned());return}
        let name=source.clone();
        a.action(async move{
            let result=api().queue_set_blockers(&name,n,&next,Some("ui")).await?;
            if !start.is_disposed(){start.set(next);}
            Ok(result)
        },"Dependencies updated",false);
    }>
    <label>"Prerequisites"<input placeholder="Issue numbers, e.g. 12, 14" prop:value=move||value.get() on:input=move|e|value.set(event_target_value(&e))/></label>
    <button type="submit" disabled=move||a.request.get()>"Save"</button></form>}.into_any()
}
fn steps(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let steps = model::workflow_steps(q);
    let deps = fleet::dependencies(s, q);
    let head = q
        .head_sha
        .as_deref()
        .map(|sha| sha.chars().take(10).collect::<String>());
    view!{<div class="meta"><strong class=tone(model::stage_tone(q.stage))>{q.stage.as_str()}</strong>
        <small>{format!("Round {}",q.round)}</small><code>{head}</code>
        {q.pr_number.map(|num|view!{<span class="link">{icon(Icon::Pull)}{link(format!("PR #{num}"),&forge_url(s,ForgeItem::Pull,&q.repo,num,q.pr_url.as_deref()))}</span>
            {q.pr_draft.then(||queue::ready(a,&q.repo,num))}})}
        {q.lane.clone().map(|name|view!{<button on:click=move|_|a.show(Sheet::Lane(name.clone()))>"View lane"</button>})}
        </div>
        {queue::reason(s,q)}
        {(!deps.completed.is_empty()).then(||view!{<small>"Completed · "{fleet::refs(&deps.completed)}</small>})}
        <div class="steps">{steps.into_iter().map(|step|{
            let (class,label)=match step.state{model::StepState::Active=>("link","active"),model::StepState::Done=>("good","complete"),model::StepState::Fail=>("bad","failed"),model::StepState::Todo=>("muted","pending")};
            view!{<span class=class aria-label=format!("{} {label}",step.id)>{step.id}</span>}
        }).collect_view()}</div>
        {q.workflow.notes.iter().map(|(key,value)|view!{<details><summary>{key.clone()}</summary>{rich::text(a,value,false)}</details>}).collect_view()}
        {q.workflow.update_conflict.as_ref().map(|v|view!{<p class="bad">"Update conflict · "{v.files.join(", ")}</p>})}
    }.into_any()
}
fn checks(a: App, ev: &EventRecord, expected: Option<&str>) -> AnyView {
    let tail = ev
        .data
        .get("tail")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let g = gates::parse(tail);
    let sha = ev.data.get("head_sha").and_then(serde_json::Value::as_str);
    let outcome = if ev.kind == "checks-pass" { "Passed" } else { "Failed" };
    let heading = if expected.is_some() && expected != sha {
        "Earlier checks"
    } else {
        "Checks"
    };
    view!{<h3>{heading}" · "{outcome}" "{sha.map(|v|v.chars().take(10).collect::<String>())}</h3>
        <small>{g.summary}</small>
        {g.gates.into_iter().map(|gate|view!{<div class="between"><code>{gate.name}</code><span class=tone(gate.tone)>{gate.status}" "{gate.time}</span></div>}).collect_view()}
        {(!tail.is_empty()).then(||view!{<details><summary>"Check output"</summary>{rich::text(a,tail,true)}</details>})}
    }.into_any()
}
fn review(a: App, s: &BoardSnapshot, repo: &str, n: u64, extra: &[EventRecord]) -> AnyView {
    let q = model::pick_queue_entry(&s.queue, repo, n);
    let events = s.events.iter().chain(extra);
    let latest = events
        .clone()
        .filter(|e| e.repo == repo && e.issue == Some(n) && matches!(e.kind.as_str(), "checks-pass" | "checks-fail"))
        .max_by_key(|e| e.seq);
    let history = model::issue_verdicts(q, events, repo, n);
    view! {{latest.map(|e|checks(a,e,q.and_then(|v|v.head_sha.as_deref())))}
        {(!history.is_empty()).then(||view!{<h3>"Review history"</h3>})}
        {history.into_iter().map(|v|view!{<article class="item">
            <strong class=tone(v.tone)>{v.kind}" · "{v.verdict}</strong><small>{fmt::fmt_age(v.ts,s.fetched_at)}</small>
            {rich::text(a,&v.body,false)}</article>}).collect_view()}
    }
    .into_any()
}
fn overview(a: App, s: &BoardSnapshot, repo: &str, n: u64) -> AnyView {
    let queued = model::pick_queue_entry(&s.queue, repo, n);
    let i = s.issues.iter().find(|i| i.repo == repo && i.number == n);
    let done = fleet::done_record(s, repo, n);
    let title = fleet::issue_title(s, repo, n);
    let raw = i
        .map(|i| i.url.as_str())
        .or_else(|| queued.and_then(|v| v.issue_url.as_deref()));
    let url = forge_url(s, ForgeItem::Issue, repo, n, raw);
    view! {<h3>{link(title,&url)}</h3>
        {i.map(|v|view!{<small>{v.labels.join(" · ")}</small>})}
        {queued.map(|queued|steps(a,s,queued))}
        {done.is_some().then(||view!{<small>"Completed"</small>})}
        {edits(a,repo,n,queued,i)}
    }
    .into_any()
}
pub(super) fn detail(a: App, repo: String, n: u64) -> AnyView {
    let r = repo.clone();
    let h = repo.clone();
    let additional = RwSignal::new(Vec::new());
    let pr = Memo::new(move |_| a.read(|s| fleet::issue_pr(s, &h, n)));
    spawn_local(async move {
        let query = EventsQuery {
            repo: Some(r),
            limit: Some(500),
            ..Default::default()
        };
        if let Ok(list) = api().events(&query).await
            && !additional.is_disposed()
        {
            additional.set(list);
        }
    });
    let overview_repo = repo.clone();
    let history_repo = repo.clone();
    let desc_repo = repo.clone();
    let desc = Memo::new(move |_| {
        a.read(|s| {
            s.issues
                .iter()
                .find(|i| i.repo == desc_repo && i.number == n)
                .map_or_default(|i| i.body.clone())
        })
    });
    view! {{move||a.read(|s|overview(a,s,&overview_repo,n))}
        {blockers(a,&repo,n)}
        {move||rich::text(a,&desc.get(),false)}
        {move||pr.get().map(|p|events::diff(a,repo.clone(),p))}
        {move||a.read(|s|additional.with(|more|review(a,s,&history_repo,n,more)))}
    }
    .into_any()
}

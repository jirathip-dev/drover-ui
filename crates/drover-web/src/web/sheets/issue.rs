use super::{
    App, BoardSnapshot, ForgeItem, Icon, IssueStage, QueueEntry, Sheet, api, confirm, enqueue, events, fleet, fmt,
    forge_url, icon, link, model, queue, rich, spawn_local, tone,
};
use drover_client::{
    EventsQuery,
    presentation::{Tone, work},
};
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
            if a.can_leave() && confirm(&format!("Remove {source}#{n} from the queue? The issue will stay on the forge.")){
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
    Effect::new(move |_| a.options().dirty.set(value.get() != fleet::refs(&start.get())));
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
            if !start.is_disposed(){value.set(fleet::refs(&next));start.set(next);}
            Ok(result)
        },"Dependencies updated",false);
    }>
    <label>"Prerequisites"<input disabled=move||a.request.get() placeholder="Issue numbers, e.g. 12, 14" prop:value=move||value.get() on:input=move|e|value.set(event_target_value(&e))/></label>
    <button type="submit" disabled=move||a.request.get()>"Save"</button></form>}.into_any()
}
fn steps(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let deps = fleet::dependencies(s, q);
    view!{
        <div class="steps">{model::workflow_steps(q).into_iter().map(|step|{
            let (class,label)=match step.state{model::StepState::Active=>("link","active"),model::StepState::Done=>("good","complete"),model::StepState::Fail=>("bad","failed"),model::StepState::Todo=>("muted","pending")};
            view!{<span class=class aria-label=format!("{} {label}",step.id)>{step.id}</span>}
        }).collect_view()}</div>
        <div class="meta"><small>{format!("Round {}",q.round)}</small>
            {q.head_sha.clone().map(|v|view!{<code>{v}</code>})}
            {q.lane.clone().map(|name|view!{<button on:click=move|_|a.show(Sheet::Lane(name.clone()))>"View lane"</button>})}
        </div>
        {(!deps.completed.is_empty()).then(||view!{<small>"Completed · "{fleet::refs(&deps.completed)}</small>})}
        {q.workflow.notes.iter().map(|(key,value)|view!{<details><summary>{key.clone()}</summary>{rich::text(a,value,false)}</details>}).collect_view()}
        {q.workflow.update_conflict.as_ref().map(|v|view!{<p class="bad">"Update conflict · "{v.files.join(", ")}</p>})}
    }.into_any()
}
fn checks(a: App, g: &work::Checks) -> AnyView {
    let raw = g.tail.clone();
    view!{<h3 class=tone(g.tone)>{g.heading.clone()}</h3>
        <small>{g.summary.clone()}</small>
        {g.gates.iter().map(|gate|view!{<div class="between"><code>{gate.name.clone()}</code><span class=tone(gate.tone)>{gate.status.clone()}" "{gate.time.clone()}</span></div>}).collect_view()}
        {(!g.tail.is_empty()).then(||view!{<details><summary>"Check output"</summary><pre class="source">{g.tail.clone()}</pre>
            <button on:click=move|_|super::super::clipboard(a,&raw)>{icon(Icon::Copy)}"Copy"</button></details>})}
    }.into_any()
}
fn verdict(a: App, v: &model::VerdictEntry) -> AnyView {
    let age = fmt::fmt_age(v.ts, a.clock.get_untracked());
    view!{<article class="finding">
        <div class="between"><strong class=tone(v.tone)>{v.kind.clone()}" · "{v.verdict.clone()}</strong><small>{age}</small></div>
        {rich::text(a,&v.body,false)}</article>}.into_any()
}
fn queued_meta(a: App, s: &BoardSnapshot, q: &QueueEntry) -> AnyView {
    let fresh = a.recent();
    let running = fleet::active_check(s, q, fresh);
    let status = work::queue_status(s, q, running, fresh);
    view!{
        <div class="meta"><strong class=tone(status.phase.tone)>{icon(status.phase.icon)}" "{q.stage.as_str()}</strong>
            {q.pr_number.map(|num|view!{<span class="link">{icon(Icon::Pull)}{link(format!("PR #{num}"),&forge_url(s,ForgeItem::Pull,&q.repo,num,q.pr_url.as_deref()))}</span>
                {q.pr_draft.then(||queue::ready(a,&q.repo,num))}})}
            {q.lane.clone().map(|name|view!{<button on:click=move|_|a.show(Sheet::Lane(name.clone()))>"View lane"</button>})}
            {(running && status.moving).then(||view!{<strong class="cyan">"Checks running"{status.started.map(|ts|move||format!(" · {}",fmt::fmt_age(ts,a.clock.get())))}</strong>})}
        </div>
        {queue::reason(a,s,q)}
    }.into_any()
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
    view! {<h3 class="issue-title">{link(title,&url)}</h3>
        {queued.map(|q|queued_meta(a,s,q))}
        {done.is_some().then(||view!{<small class="role">{icon(Icon::Merge)}" Merged"</small>})}
    }
    .into_any()
}

fn sections(a: App, repo: &str, n: u64, pr: Memo<Option<u64>>, report: Memo<Option<work::Checks>>) -> AnyView {
    let edit_repo = repo.to_owned();
    let diff_repo = repo.to_owned();
    let meta_repo = repo.to_owned();
    view!{
        <details class="issue-section"><summary>"Queue actions"</summary>
            {move||a.read(|s|edits(a,&edit_repo,n,model::pick_queue_entry(&s.queue,&edit_repo,n),s.issues.iter().find(|i|i.repo==edit_repo&&i.number==n)))}
            {blockers(a,repo,n)}
        </details>
        <details class="issue-section"><summary>"Technical details"</summary>
            {move||a.read(|s|{
                let labels=s.issues.iter().find(|i|i.repo==meta_repo&&i.number==n).map(|i|i.labels.join(" · "));
                view!{<small>{labels}</small>{model::pick_queue_entry(&s.queue,&meta_repo,n).map(|q|steps(a,s,q))}}
            })}
            {move||report.with(|g|g.as_ref().map(|v|checks(a,v)))}
            {move||pr.get().map(|p|events::diff(a,diff_repo.clone(),p))}
        </details>
    }.into_any()
}

pub(super) fn detail(a: App, repo: String, n: u64) -> AnyView {
    let event_repo = repo.clone();
    let pr_repo = repo.clone();
    let additional = RwSignal::new(Vec::new());
    let pr = Memo::new(move |_| a.read(|s| fleet::issue_pr(s, &pr_repo, n)));
    spawn_local(async move {
        let query = EventsQuery {
            repo: Some(event_repo),
            limit: Some(500),
            ..Default::default()
        };
        if let Ok(list) = api().events(&query).await
            && !additional.is_disposed()
        {
            additional.set(list);
        }
    });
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
    let check_repo = repo.clone();
    let history = Memo::new(move |_| {
        a.read(|s| {
            additional.with(|more| {
                let q = model::pick_queue_entry(&s.queue, &history_repo, n);
                model::issue_verdicts(q, s.events.iter().chain(more), &history_repo, n)
            })
        })
    });
    let report = Memo::new(move |_| {
        a.read(|s| {
            additional.with(|more| {
                let q = model::pick_queue_entry(&s.queue, &check_repo, n);
                work::checks(q, s.events.iter().chain(more), &check_repo, n)
            })
        })
    });
    let details = sections(a, &repo, n, pr, report);
    view! {{move||a.read(|s|overview(a,s,&repo,n))}
        {move||history.with(|items|items.first().filter(|v|v.tone==Tone::Bad).map(|v|verdict(a,v)))}
        {move||desc.with(|text|(!text.trim().is_empty()).then(||view!{<h3 class="label">"Description"</h3>{rich::text(a,text,false)} }))}
        {details}
        {move||history.with(|items| {
            let skip=usize::from(items.first().is_some_and(|v|v.tone==Tone::Bad));
            (items.len()>skip).then(||view!{<details class="issue-section"><summary>"Review history · "{items.len()-skip}</summary>
                {items.iter().skip(skip).map(|v|verdict(a,v)).collect_view()}</details>})
        })}
    }.into_any()
}

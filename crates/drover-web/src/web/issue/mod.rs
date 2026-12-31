use super::backlog::enqueue;
use super::{
    App, BoardSnapshot, ForgeItem, Icon, Sheet, api, captioned, clipboard, confirm, events, fleet, fmt, forge_url,
    icon, link, machines, model, opens, queue, rich, spawn_local, tone,
};
use crate::web::short_sha;
use drover_client::{FleetIssue, IssueStage, QueueEntry};
use drover_presentation::{Tone, work};
use leptos::prelude::*;

#[derive(Clone, Copy)]
struct Target {
    repo: StoredValue<String>,
    n: u64,
}
impl Target {
    fn repo(self) -> String {
        self.repo.get_value()
    }
    fn queued(self, s: &BoardSnapshot) -> Option<&QueueEntry> {
        self.repo
            .with_value(|repo| model::pick_queue_entry(&s.queue, repo, self.n))
    }
    fn issue(self, s: &BoardSnapshot) -> Option<&FleetIssue> {
        self.repo
            .with_value(|repo| s.issues.iter().find(|i| i.repo == *repo && i.number == self.n))
    }
}

fn move_top(a: App, target: Target) {
    let (repo, n) = (target.repo(), target.n);
    let mut ordered = a.read_untracked(|s| {
        let active = s.queue.iter().filter(|q| q.repo == repo && !q.stage.is_terminal());
        active.map(|q| (q.position, q.issue)).collect::<Vec<_>>()
    });
    ordered.sort_unstable();
    if !ordered.iter().any(|(_, i)| *i == n) {
        a.message("Issue left the queue", Tone::Bad);
        return;
    }
    let others = ordered.into_iter().map(|(_, i)| i).filter(|i| *i != n);
    let order = std::iter::once(n).chain(others).collect::<Vec<_>>();
    a.action(
        async move { api().queue_reorder(&repo, &order, Some("ui")).await },
        "Moved to top",
        false,
    );
}
fn edits(a: App, s: &BoardSnapshot, target: Target) -> AnyView {
    let n = target.n;
    let issue = target.issue(s);
    let queued = target.queued(s);
    let act = model::issue_sheet_actions(queued, issue.map_or("", |i| &i.state), issue.and_then(|i| i.stage));
    let Some(item) = queued else {
        return (act.can_enqueue && issue.is_some_and(|i| !i.queued))
            .then(|| view! {<button class="primary" on:click=move|_|enqueue(a,target.repo(),n,true,false)>"Add to queue"</button>})
            .into_any();
    };
    let parked = item.stage == IssueStage::Parked;
    view!{<div class="actions">
        {act.can_queue_act.then(||view!{
            <button on:click=move|_|move_top(a,target)>"Move to top"</button>
            <button on:click=move|_|{
                let repo=target.repo();
                a.action(async move{api().queue_set_parked(&repo,n,!parked,Some("ui")).await},if parked{"Unparked"}else{"Parked"},false);
            }>{if parked{"Unpark"}else{"Park"}}</button>
        })}
        {act.can_remove.then(||view!{<button class="bad" on:click=move|_|{
            let repo=target.repo();
            if a.can_leave() && confirm(&format!("Remove {repo}#{n} from the queue? The issue will stay on the forge.")){
                a.action(async move{api().queue_remove(&repo,n).await},"Removed from queue",true);
            }
        }>"Remove from queue"</button>})}
    </div>}.into_any()
}
fn blockers(a: App, target: Target) -> Option<AnyView> {
    let n = target.n;
    let initial = a.read_untracked(|s| {
        let q = target.queued(s)?;
        let state = target.issue(s).map_or("", |i| &i.state);
        let act = model::issue_sheet_actions(Some(q), state, None);
        act.can_queue_act.then(|| q.blocked_by.clone())
    })?;
    let value = RwSignal::new(fleet::refs(&initial));
    let start = RwSignal::new(initial);
    Effect::new(move |_| a.dirty.set(value.get() != fleet::refs(&start.get())));
    Some(view!{<form class="blockers" on:submit=move|e|{
        e.prevent_default();
        let text=value.get_untracked();
        let next=fmt::parse_blockers(&text,n);
        if !text.trim().is_empty()&&next.is_empty(){a.error.set("Enter valid issue numbers or clear the field".to_owned());return}
        let current=a.read_untracked(|s|target.queued(s).filter(|q|!q.stage.is_terminal()).map(|q|q.blocked_by.clone()));
        if current!=Some(start.get_untracked()){a.error.set("Dependencies changed. Reopen the issue to edit them.".to_owned());return}
        let repo=target.repo();
        a.action(async move{
            let result=api().queue_set_blockers(&repo,n,&next,Some("ui")).await?;
            value.set(fleet::refs(&next));
            start.set(next);
            Ok(result)
        },"Dependencies updated",false);
    }>
    <label>"Prerequisites"<input disabled=move||a.request.get() placeholder="Issue numbers, e.g. 12, 14" prop:value=move||value.get() on:input=move|e|value.set(event_target_value(&e))/></label>
    <button type="submit" disabled=move||a.request.get()>"Save"</button></form>}.into_any())
}
fn lane_link(a: App, q: &QueueEntry) -> Option<AnyView> {
    let lane = q.lane.clone()?;
    Some(opens(a, Sheet::Lane(lane), "View lane"))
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
            {lane_link(a,q)}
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
            <button on:click=move|_|clipboard(a,&raw)>{icon(Icon::Copy)}"Copy"</button></details>})}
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
        <div class="meta"><strong class=tone(status.phase.tone)>{icon(status.phase.icon)}" "{status.label}</strong>
            {q.pr_number.map(|num|view!{<span class="link">{icon(Icon::Pull)}{link(format!("PR #{num}"),&forge_url(s,ForgeItem::Pull,&q.repo,num,q.pr_url.as_deref()))}</span>
                {q.pr_draft.then(||queue::ready(a,&q.repo,num))}})}
            {lane_link(a,q)}
            {(running && status.moving).then(||view!{<strong class="model">"Checks running"{status.started.map(|ts|move||format!(" · {}",fmt::fmt_age(ts,a.clock.get())))}</strong>})}
        </div>
        {queue::sharing(a,s,q)}
        {queue::reason(a,s,q)}
    }.into_any()
}
fn overview(a: App, s: &BoardSnapshot, target: Target) -> AnyView {
    let (repo, n) = (target.repo(), target.n);
    let queued = target.queued(s);
    let raw = target.issue(s).map(|i| i.url.as_str());
    let raw = raw.or_else(|| queued?.issue_url.as_deref());
    let url = forge_url(s, ForgeItem::Issue, &repo, n, raw);
    view! {<h3 class="issue-title">{link(fleet::issue_title(s,&repo,n),&url)}</h3>
        {queued.map(|q|queued_meta(a,s,q))}
        <div class="meta places">{machines::issue_places(s,&repo,queued).into_iter().map(captioned).collect_view()}</div>
        {fleet::merged(s,&repo,n).map(|done|view!{<div class="meta"><strong class="good">{icon(Icon::Merge)}" Merged"</strong>
            {done.merge_sha.as_deref().map(short_sha)}<small>{fmt::fmt_age(done.merged_at,s.fetched_at)}</small></div>})}
    }
    .into_any()
}

pub(super) fn detail(a: App, repo: String, n: u64) -> AnyView {
    let target = Target {
        repo: StoredValue::new(repo.clone()),
        n,
    };
    let additional = RwSignal::new(Vec::new());
    spawn_local(async move {
        if let Ok(list) = events::fetch(repo, 500).await {
            additional.set(list);
        }
    });
    let pr = Memo::new(move |_| a.read(|s| fleet::issue_pr(s, &target.repo(), n)));
    let desc = Memo::new(move |_| a.read(|s| target.issue(s).map_or_default(|i| i.body.clone())));
    let history = Memo::new(move |_| {
        a.read(|s| {
            additional
                .with(|more| model::issue_verdicts(target.queued(s), s.events.iter().chain(more), &target.repo(), n))
        })
    });
    let report = Memo::new(move |_| {
        a.read(|s| {
            additional.with(|more| work::checks(target.queued(s), s.events.iter().chain(more), &target.repo(), n))
        })
    });
    view! {{move||a.read(|s|overview(a,s,target))}
        {move||history.with(|items|items.first().filter(|v|v.tone==Tone::Bad).map(|v|verdict(a,v)))}
        {move||desc.with(|text|(!text.trim().is_empty()).then(||view!{<h3 class="label">"Description"</h3>{rich::text(a,text,false)} }))}
        <details class="issue-section"><summary>"Queue actions"</summary>
            {move||a.read(|s|edits(a,s,target))}
            {blockers(a,target)}
        </details>
        <details class="issue-section"><summary>"Technical details"</summary>
            {move||a.read(|s|{
                let labels=target.issue(s).map(|i|i.labels.join(" · "));
                view!{<small>{labels}</small>{target.queued(s).map(|q|steps(a,s,q))}}
            })}
            {move||report.with(|g|g.as_ref().map(|v|checks(a,v)))}
            {move||pr.get().map(|p|events::diff(a,target.repo(),p))}
        </details>
        {move||history.with(|items| {
            let skip=usize::from(items.first().is_some_and(|v|v.tone==Tone::Bad));
            (items.len()>skip).then(||view!{<details class="issue-section"><summary>"Review history · "{items.len()-skip}</summary>
                {items.iter().skip(skip).map(|v|verdict(a,v)).collect_view()}</details>})
        })}
    }.into_any()
}

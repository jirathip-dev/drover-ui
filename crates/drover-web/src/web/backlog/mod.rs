use super::{App, api, empty, filter, fmt, model, queue, rows_or, soft, spawn_local};
use drover_client::{HostIssue, IssueCreateRequest, QueueAddRequest};
use leptos::prelude::*;

fn choose_repo(a: App, selected: RwSignal<String>) -> AnyView {
    view!{<label>"Repository"
    <select required prop:value=move||selected.get() on:change=move|e|selected.set(event_target_value(&e))>
        <option value="">"Choose repository…"</option>
        {move||a.read(|s|s.status.iter().flat_map(|v|&v.repos).map(|r|{
            let name=r.name.clone();
            view!{<option value=r.name.clone() selected=move||selected.get()==name>{r.name.clone()}{if r.paused{" (paused)"}else{""}}</option>}
        }).collect_view())}
    </select></label>}.into_any()
}
pub(super) fn new_issue(a: App) -> AnyView {
    let repo = RwSignal::new(a.selected_repo());
    let title = RwSignal::new(String::new());
    let body = RwSignal::new(String::new());
    let labels = RwSignal::new(String::new());
    let enqueue = RwSignal::new(false);
    Effect::new(move |_| {
        a.dirty.set(
            repo.get() != a.selected_repo()
                || enqueue.get()
                || [title, body, labels].iter().any(|s| !s.with(String::is_empty)),
        );
    });
    view!{<form on:submit=move|e|{
        e.prevent_default();
        let name=repo.get_untracked();let heading=title.get_untracked().trim().to_owned();
        if name.is_empty()||heading.is_empty(){a.error.set("Choose a repository and enter a title".to_owned());return;}
        let req=IssueCreateRequest{title:heading,body:body.get_untracked(),labels:fmt::parse_labels(&labels.get_untracked()),enqueue:enqueue.get_untracked(),actor:Some("ui".to_owned())};
        a.action(async move{api().create_issue(&name,&req).await},"Issue created",true);
    }>
    <fieldset disabled=move||a.request.get()>{choose_repo(a,repo)}
    <label>"Title"<input required on:input=move|e|title.set(event_target_value(&e))/></label>
    <label>"Description"<textarea rows="8" on:input=move|e|body.set(event_target_value(&e))></textarea></label>
    <label>"Labels"<input placeholder="Comma separated" on:input=move|e|labels.set(event_target_value(&e))/></label>
    <label><input type="checkbox" on:change=move|e|enqueue.set(event_target_checked(&e))/>" Add to queue"</label>
    <button class="primary" type="submit" disabled=move||a.request.get()>"Create issue"</button>
    </fieldset></form>}.into_any()
}
pub(super) fn enqueue(a: App, repo: String, issue: u64, close: bool, spike: bool) {
    let req = QueueAddRequest::backlog(repo, issue, "ui".to_owned(), spike);
    a.action(async move { api().queue_add(&req).await }, "Added to queue", close);
}
pub(super) fn page(a: App) -> AnyView {
    let spike = RwSignal::new(false);
    let repo = RwSignal::new(a.selected_repo());
    let query = RwSignal::new(String::new());
    let data = RwSignal::new(None::<Result<Vec<HostIssue>, String>>);
    let retry = RwSignal::new(0u32);
    let serial = RwSignal::new(0u64);
    Effect::new(move |_| {
        retry.track();
        let name = repo.get();
        spike.set(false);
        data.set(None);
        let key = serial.get_untracked().wrapping_add(1);
        serial.set(key);
        if !name.is_empty() {
            spawn_local(async move {
                let items = api().repo_issues(&name).await.map_err(|e| e.to_string());
                if serial.try_get_untracked() == Some(key) {
                    data.set(Some(items));
                }
            });
        }
    });
    view!{{choose_repo(a,repo)}{filter(query,"Filter backlog")}
        <label><input type="checkbox" prop:checked=move||spike.get() on:change=move|e|spike.set(event_target_checked(&e))/>" Spike · 30 min"</label>
        {move||data.with(|value|match value{
            None=>if repo.with(String::is_empty){empty("Choose a repository to view its open issues")}else{empty("Loading backlog…")},
            Some(Err(msg))=>view!{<p role="alert">{msg.clone()}</p><button on:click=move|_|retry.update(|n|*n=n.wrapping_add(1))>"Retry"</button>}.into_any(),
            Some(Ok(items))=>a.read(|s|{
                let name=repo.get();let hits=model::filter_backlog_issues(items,&s.queue,&name,&query.get());
                let rows=hits.into_iter().map(|i|{
                    let r=name.clone();let n=i.number;
                    view!{<div class="split"><div class="grow">{queue::issue_button(a,&name,n,&i.title,&i.labels)}</div>
                    <button disabled=move||a.request.get() on:click=move|_|enqueue(a,r.clone(),n,false,spike.get_untracked())>{move||if spike.get(){"Queue spike"}else{"Queue"}}</button></div>}.into_any()
                }).collect();
                rows_or(soft(rows).into_iter().collect(),"No matching unqueued issues")
            }),
        })}
    }.into_any()
}

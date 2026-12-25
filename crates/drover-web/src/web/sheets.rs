use super::{
    App, BTreeMap, BoardSnapshot, ForgeItem, Icon, Sheet, alerts, api, asks, badge, captioned, clipboard, confirm,
    contains, empty, events, fleet, fmt, forge_url, html, icon, lanes, link, machines, model, opens, ops, pets_page,
    pressed, queue, rich, rows_or, save, section, soft, spawn_local, toast, tone,
};
use drover_client::{HostIssue, IssueCreateRequest, IssueStage, QueueAddRequest, QueueEntry};
use drover_presentation::pet_settings as words;
use drover_presentation::repos::RepoFilter;
use leptos::prelude::*;
mod issue;
fn body(a: App, route: Sheet) -> (String, AnyView) {
    match route {
        Sheet::Repos => ("Repositories".into(), repositories(a)),
        Sheet::View => ("View options".into(), queue::options(a)),
        Sheet::Settings => ("Settings".to_owned(), settings(a)),
        Sheet::Pets => (words::TITLE.to_owned(), pets_page::page(a)),
        Sheet::AddPet => (words::ADD.to_owned(), pets_page::adding(a)),
        Sheet::Setup => ("Setup and readiness".to_owned(), {
            let query = RwSignal::new(String::new());
            view! {{filter(query,"Filter gaps")}{move||a.read(|s|ops::setup(a,s,&query.get()))}}.into_any()
        }),
        Sheet::Limits => (
            "Fleet status".to_owned(),
            view! {{queue::summary(a)}{ops::limits_strip(a)}{move||a.read(|s|ops::limits(a,s))}}.into_any(),
        ),
        Sheet::NewIssue => ("New issue".to_owned(), new_issue(a)),
        Sheet::Backlog => ("Backlog".to_owned(), backlog(a)),
        Sheet::Issue(repo, n) => (fmt::queue_key(&repo, n), issue::detail(a, repo, n)),
        Sheet::Event(seq) => (format!("Event #{seq}"), events::detail(a, seq)),
        Sheet::Lane(name) => ("Lane".to_owned(), lanes::detail(a, &name)),
        Sheet::Requests => ("Needs you".into(), asks::banner(a).into_any()),
        Sheet::Jobs => ("Jobs".into(), ops::page(a).into_any()),
        Sheet::Job(repo, job) => (
            job.clone(),
            (move || a.read(|s| ops::detail(a, s, &repo, &job))).into_any(),
        ),
    }
}
pub(super) fn container(a: App) -> impl IntoView {
    move || {
        a.sheets.with(|open|open.last().cloned()).map(|route|{
        let previous=html(document().active_element());
        let dialog=NodeRef::<leptos::html::Dialog>::new();
        let is_lane=matches!(route,Sheet::Lane(_));
        let (title,content)=untrack(||body(a,route));
        let show_back=a.sheets.with_untracked(|open|open.len()>1);
        let outside=StoredValue::new(false);
        Effect::new(move |_|if let Some(el)=dialog.get(){drop(el.show_modal());});
        let saved=StoredValue::new_local(previous);
        on_cleanup(move||{
            if let Some(Some(el))=saved.try_get_value(){drop(el.focus());}
        });
        view!{<dialog node_ref=dialog class:lane-dialog=is_lane aria-labelledby="sheet-title"
            on:cancel=move|e:web_sys::Event|{e.prevent_default();a.dismiss();}
            on:pointerdown=move|e|outside.set_value(event_target::<web_sys::Element>(&e).tag_name()=="DIALOG")
            on:click=move|e|{if outside.get_value() && event_target::<web_sys::Element>(&e).tag_name()=="DIALOG"{a.dismiss();}}>
            <div class="sheet"><div class="sheet-heading">
            {show_back.then(||view!{<button on:click=move|_|a.dismiss()>"‹ Back"</button>})}
            <h2 id="sheet-title">{title}</h2><button on:click=move|_|a.dismiss()>"Close"</button></div>
            {move||(!a.error.with(String::is_empty)).then(||view!{<div role="alert" class="bad">{a.error.get()}</div>})}
            {content}
            {toast(a)}
            </div>
        </dialog>}
    })
    }
}
fn filter(q: RwSignal<String>, label: &'static str) -> impl IntoView {
    view! {<input type="search" placeholder=label aria-label=label prop:value=move||q.get() on:input=move|e|q.set(event_target_value(&e))/>}
}
fn tick(picked: bool) -> Option<AnyView> {
    picked.then(|| icon(Icon::Check).into_any())
}
fn repo_group(a: App, choice: RepoFilter) -> impl IntoView {
    let label = choice.label().to_owned();
    let current = choice.clone();
    let picked = Memo::new(move |_| a.repo.with(|v| *v == current));
    view! {<button class="link" aria-current=move||picked.get().then_some("true") on:click=move|_|a.select_repo(choice.clone())>
    {label}{move||tick(picked.get())}</button>}
}
fn repositories(a: App) -> AnyView {
    let query = RwSignal::new(String::new());
    view!{{filter(query,"Filter repositories")}
        <div class="actions">{repo_group(a,RepoFilter::Active)}{repo_group(a,RepoFilter::All)}</div>
        {move||a.read(|s|{
            let q=query.get();
            let group = |r:&drover_client::RepoStatus| if r.paused {"Paused"} else if fleet::has_work(s,r) {"Active"} else {"Idle"};
            let sections=["Active","Idle","Paused"].into_iter().filter_map(|label| {
                let rows=s.status.iter().flat_map(|v|&v.repos).filter(|r|group(r)==label&&contains(&r.name,&q)).map(|r|{
                    let choice=RepoFilter::One(r.name.clone());
                    let picked=a.repo.with(|v|*v==choice);
                    let info=format!("{} queued · {} in flight · {} slots · {} asks · {} unlinked PRs",r.queued,r.in_flight,r.effective_cap,r.open_asks,r.external_prs.len());
                    view!{<div class="split item"><button class="stretch" aria-current=picked.then_some("true") on:click=move|_|a.select_repo(choice.clone())>
                        <b>{icon(Icon::Repo)}{r.name.clone()}{tick(picked)}</b>{machines::repo_host(&r.provider).map(badge)}<small>{info}</small></button>{ops::pause(a,&r.name,r.paused)}</div>}.into_any()
                }).collect();
                section(view!{<h3>{label}</h3>},rows)
            }).collect();
            rows_or(sections,"No matching repositories")
        })}
    }.into_any()
}
fn settings(a: App) -> AnyView {
    view!{
        <h3>"Appearance"</h3>
        <div class="actions">{[("system","System"),("clean-light","Light"),("clean-dark","Dark")].into_iter().map(|(k,label)|
            pressed(label,move||a.appearance.get()==k,move||a.appearance.set(k.to_owned()))
        ).collect_view()}</div>
        <h3>"Alerts"</h3>
        {alerts::control(a)}
        <label>"Snooze requests for "<select aria-label="Snooze requests" prop:value=move||a.snooze_minutes.get().to_string() on:change=move|e|{
            let minutes=event_target_value(&e).parse::<u32>().unwrap_or(15).clamp(1,1440);
            a.snooze_minutes.set(minutes);save("snooze-mins",&minutes.to_string());
        }>{[5,15,30,60,120,240,480,1440].map(|n|view!{<option value=n>{n}" minutes"</option>}).collect_view()}</select></label>
        <button on:click=move|_|asks::snooze(a,BTreeMap::clear)>"Clear snoozes"</button>
        {pets_page::entry(a)}
        <h3>"Fleet"</h3>
        <div class="actions">{opens(a,Sheet::Limits,"Limits and quotas")}{opens(a,Sheet::Setup,"Setup and readiness")}</div>
        <h3>"Shortcuts"</h3>
        <p>"1–3 switch tabs · 4 opens Jobs · / searches · Esc closes · ← and → browse attachments"</p>
        <small>"Install Drover from your browser’s app menu or choose Share → Add to Home Screen on iPhone."</small>
    }.into_any()
}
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
fn new_issue(a: App) -> AnyView {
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
fn enqueue(a: App, repo: String, issue: u64, close: bool, spike: bool) {
    let req = QueueAddRequest::backlog(repo, issue, "ui".to_owned(), spike);
    a.action(async move { api().queue_add(&req).await }, "Added to queue", close);
}
fn backlog(a: App) -> AnyView {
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

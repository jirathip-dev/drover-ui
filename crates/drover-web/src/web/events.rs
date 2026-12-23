use super::{
    App, ForgeItem, Icon, Sheet, api, clipboard, contains, empty, fmt, forge_url, icon, link, model, rich, selected,
    spawn_local, tone,
};
use drover_client::{DEFAULT_MAX_PAGINATED_EVENTS, EventRecord, EventsQuery};
use leptos::prelude::*;
use model::EventFilter;

pub(super) fn page(a: App) -> impl IntoView {
    let filter = RwSignal::new(EventFilter::All);
    view! {
        <div class="chips" aria-label="Event groups">{EventFilter::ALL.into_iter().map(|group|view!{
            <button aria-pressed=move||selected(filter.get()==group) on:click=move|_|filter.set(group)>{group.label()}</button>
        }).collect_view()}</div>
        {move||a.read(|s|{
            let repo=a.repo.get();let query=a.query.get();let group=filter.get();
            let rows=s.events.iter().filter(|e|(repo.is_empty()||e.repo==repo)&&model::event_matches_filter(e,group)
                &&(query.is_empty()||contains(&format!("{} {} {} {}#{}",e.kind,e.actor,e.data,e.repo,e.issue.unwrap_or_default()),&query)))
                .map(|e|row(a,e,s.fetched_at)).collect::<Vec<_>>();
            if rows.is_empty(){empty("No matching events. Earlier events may match.")}else{rows.into_any()}
        })}
        {move||a.options().older.get().then(||view!{<button class="more" disabled=move||a.options().page_busy.get() on:click=move|_|more(a)>
        {move||if a.options().page_busy.get(){"Loading…"}else{"Load earlier events"}}</button>})}
    }
}
fn more(a: App) {
    if a.options().page_busy.get_untracked() {
        return;
    }
    a.options().page_busy.set(true);
    let (cursor, generation) = a
        .board
        .with_untracked(|b| (b.snapshot.events.last().map(|e| e.seq), b.events_history_gen));
    spawn_local(async move {
        let query = EventsQuery {
            before_seq: cursor,
            limit: Some(100),
            ..EventsQuery::default()
        };
        let mut result = api().events(&query).await;
        if let (Some(before), Ok(items)) = (cursor, &result)
            && !items.is_empty()
            && items.iter().all(|e| e.seq >= before)
        {
            result = api()
                .events(&EventsQuery {
                    limit: Some(500),
                    ..EventsQuery::default()
                })
                .await;
        }
        a.options().page_busy.set(false);
        if a.board.with_untracked(|b| b.events_history_gen) != generation {
            return;
        }
        match result {
            Ok(events) => a.board.update(|b| {
                let outcome = b.apply_older_events_page(&events, DEFAULT_MAX_PAGINATED_EVENTS);
                a.options().older.set(!outcome.exhausted && events.len() >= 100);
            }),
            Err(e) => a.message(&e.to_string()),
        }
    });
}
pub(super) fn row(a: App, e: &EventRecord, ts: i64) -> AnyView {
    let (target, detail, t) = model::event_summary(e);
    let (primary, secondary) = if detail.is_empty() {
        (target, String::new())
    } else {
        (detail, target)
    };
    let id = e.seq;
    view! {<button class="item" on:click=move|_|a.show(Sheet::Event(id))>
    <div class="grow"><strong>{primary}</strong><div class="meta">
    <span class=tone(t)>{secondary}</span>{e.actor.clone()}
    {model::event_pr_number(e).map(|n|view!{<span class="link">{icon(Icon::Pull)}{format!("PR #{n}")}</span>})}
    {model::event_sha(e).map(|v|view!{<code>{v.chars().take(8).collect::<String>()}</code>})}</div></div>
    <small>{fmt::fmt_age(e.ts,ts)}</small></button>}
    .into_any()
}
pub(super) fn diff(a: App, repo: String, num: u64) -> AnyView {
    let patch = RwSignal::new(None::<Result<String, String>>);
    let busy = RwSignal::new(false);
    let load = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let repo = repo.clone();
        spawn_local(async move {
            let result = api()
                .pr_diff(&repo, num)
                .await
                .map(|p| p.diff)
                .map_err(|e| e.to_string());
            if !patch.is_disposed() {
                busy.set(false);
                patch.set(Some(result));
            }
        });
    };
    view!{<button class="link" on:click=load disabled=move||busy.get()>{icon(Icon::Pull)}{format!("Load PR #{num} diff")}</button>
        {move||patch.with(|data|match data{
            Some(Ok(text)) if text.is_empty()=>empty("No changes"),
            Some(Ok(text))=>{
                let stats=model::diff_stats(text);
                view!{<small>{format!("{} files · +{} −{}",stats.files,stats.additions,stats.deletions)}</small>{rich::patch(a,text)}}.into_any()
            }
            Some(Err(message))=>empty(message),
            None=>().into_any(),
        })}
    }.into_any()
}
pub(super) fn detail(a: App, seq: i64) -> AnyView {
    let Some(e) = a
        .board
        .with_untracked(|b| b.snapshot.events.iter().find(|e| e.seq == seq).cloned())
    else {
        return empty("Event no longer available");
    };
    let (title, summary, t) = model::event_summary(&e);
    let raw = serde_json::to_string_pretty(&e).unwrap_or_default();
    let repo = e.repo.clone();
    let payload = e
        .data
        .as_object()
        .into_iter()
        .flat_map(|d| d.iter())
        .filter(|(k, _)| !matches!(k.as_str(), "summary" | "title"))
        .map(|(key, value)| {
            let text = value.as_str().map_or_else(
                || serde_json::to_string_pretty(value).unwrap_or_default(),
                str::to_owned,
            );
            let output = if key == "diff" {
                rich::patch(a, &text)
            } else if value.is_string() {
                rich::text(a, &text, key == "tail")
            } else {
                view! {<pre>{text}</pre>}.into_any()
            };
            view! {<h3>{key.clone()}</h3>{output}}
        })
        .collect_view();
    let lane = model::event_lane_name(&e).map(str::to_owned);
    let pr = model::event_pr_number(&e);
    let link_pr = pr.map(|n| pr_information(a, &repo, n));
    view!{<h3 class=tone(t)>{title}</h3><div class="meta">{format!("{} · {} · Event #{seq}",e.actor,fmt::day_bucket(e.ts))}</div>
        {rich::text(a,&summary,false)}<div class="actions">
        {e.issue.map(|n|{let repo=repo.clone();view!{<button on:click=move|_|a.show(Sheet::Issue(repo.clone(),n))>{format!("Issue #{n}")}</button>}})}
        {lane.map(|name|view!{<button on:click=move|_|a.show(Sheet::Lane(name.clone()))>"View lane"</button>})}
        </div>{link_pr}{payload}
        <details><summary>"Raw JSON"</summary><pre>{raw.clone()}</pre><button on:click=move|_|clipboard(a,&raw)>"Copy JSON"</button></details>
    }.into_any()
}
fn pr_information(a: App, repo: &str, num: u64) -> AnyView {
    let data = RwSignal::new(None::<drover_client::HostPr>);
    let name = repo.to_owned();
    spawn_local(async move {
        if let Ok(prs) = api().repo_prs(&name, false).await
            && !data.is_disposed()
        {
            data.set(prs.into_iter().find(|p| p.number == num));
        }
    });
    let repo_name = repo.to_owned();
    view!{{move||data.get().map(|p|view!{
        <h3>{link(p.title,&a.read(|s|forge_url(s,ForgeItem::Pull,&repo_name,num,Some(&p.url))))}</h3><div class="meta">{p.state}{icon(Icon::Branch)}{p.head_branch}" → "{p.base_branch}</div>
        {rich::text(a,&p.body,false)}
    })}{diff(a,repo.to_owned(),num)}}.into_any()
}

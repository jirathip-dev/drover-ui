use super::{
    App, ForgeItem, Icon, Sheet, api, clipboard, contains, empty, fmt, forge_url, icon, link, model, opens, pressed,
    pull_tag, rich, rows_or, short_sha, spawn_local, tone,
};
use drover_client::{ClientError, DEFAULT_MAX_PAGINATED_EVENTS, EventRecord, EventsQuery};
use leptos::prelude::*;
use model::EventFilter;

pub(super) fn page(a: App) -> impl IntoView {
    let filter = RwSignal::new(EventFilter::All);
    let chip = |group: EventFilter| pressed(group.label(), move || filter.get() == group, move || filter.set(group));
    view! {
        <div class="chips" aria-label="Event groups">{EventFilter::ALL.into_iter().map(chip).collect_view()}</div>
        {move||a.read(|s|{
            let repo=a.repo.get();let query=a.query.get();let group=filter.get();
            let rows=s.events.iter().filter(|e|(repo.is_empty()||e.repo==repo)&&model::event_matches_filter(e,group)
                &&contains(&format!("{} {} {} {}#{}",e.kind,e.actor,e.data,e.repo,e.issue.unwrap_or_default()),&query))
                .map(|e|row(a,e,s.fetched_at)).collect();
            rows_or(rows,"No matching events. Earlier events may match.")
        })}
        {move||a.older.get().then(||view!{<button class="more" disabled=move||a.page_busy.get() on:click=move|_|more(a)>
        {move||if a.page_busy.get(){"Loading…"}else{"Load earlier events"}}</button>})}
    }
}
pub(super) async fn fetch(
    repo: Option<String>,
    before_seq: Option<i64>,
    limit: usize,
) -> Result<Vec<EventRecord>, ClientError> {
    let query = EventsQuery {
        repo,
        before_seq,
        limit: Some(limit),
        ..EventsQuery::default()
    };
    api().events(&query).await
}
fn more(a: App) {
    if a.page_busy.get_untracked() {
        return;
    }
    a.page_busy.set(true);
    let cursor = a.read_untracked(|s| s.events.last().map(|e| e.seq));
    let generation = a.generation();
    spawn_local(async move {
        let mut result = fetch(None, cursor, 100).await;
        if let (Some(before), Ok(items)) = (cursor, &result)
            && !items.is_empty()
            && items.iter().all(|e| e.seq >= before)
        {
            result = fetch(None, None, 500).await;
        }
        a.page_busy.set(false);
        if a.generation() != generation {
            return;
        }
        match result {
            Ok(events) => a.board.update(|b| {
                let outcome = b.apply_older_events_page(&events, DEFAULT_MAX_PAGINATED_EVENTS);
                a.older.set(!outcome.exhausted && events.len() >= 100);
            }),
            Err(e) => a.message(&e.to_string()),
        }
    });
}
pub(super) fn row(a: App, e: &EventRecord, ts: i64) -> AnyView {
    let (target, detail, t) = model::event_summary(e);
    let (primary, secondary) = if detail.is_empty() {
        (target, detail)
    } else {
        (detail, target)
    };
    let id = e.seq;
    view! {<button class="item" on:click=move|_|a.show(Sheet::Event(id))>
    <div class="grow"><strong>{primary}</strong><div class="meta">
    <span class=tone(t)>{secondary}</span>{e.actor.clone()}
    {model::event_pr_number(e).map(pull_tag)}
    {model::event_sha(e).map(short_sha)}</div></div>
    <small>{fmt::fmt_age(e.ts,ts)}</small></button>}
    .into_any()
}
pub(super) fn diff(a: App, repo: String, num: u64) -> AnyView {
    let patch = RwSignal::new(None::<Result<String, String>>);
    let busy = RwSignal::new(false);
    let full = a.read_untracked(|s| forge_url(s, ForgeItem::Diff, &repo, num, None));
    let load = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let repo = repo.clone();
        spawn_local(async move {
            let result = api().pr_diff(&repo, num).await;
            busy.set(false);
            patch.set(Some(result.map(|p| p.diff).map_err(|e| e.to_string())));
        });
    };
    view!{<button class="link" on:click=load disabled=move||busy.get()>{icon(Icon::Pull)}{format!("Load PR #{num} diff")}</button>
        {move||patch.with(|data|match data{
            Some(Ok(text)) if text.is_empty()=>empty("No changes"),
            Some(Ok(text))=>rich::patch(a,text,&full),
            Some(Err(message))=>empty(message),
            None=>().into_any(),
        })}
    }.into_any()
}
pub(super) fn detail(a: App, seq: i64) -> AnyView {
    let Some(e) = a.read_untracked(|s| s.events.iter().find(|e| e.seq == seq).cloned()) else {
        return empty("Event no longer available");
    };
    let (title, summary, t) = model::event_summary(&e);
    let raw = serde_json::to_string_pretty(&e).unwrap_or_default();
    let repo = e.repo.clone();
    let pull = model::event_pr_number(&e);
    let full = a.read_untracked(|s| forge_url(s, ForgeItem::Diff, &repo, pull.unwrap_or_default(), None));
    let fields = e.data.as_object().into_iter().flatten();
    let payload = fields
        .filter(|(k, _)| !matches!(k.as_str(), "summary" | "title"))
        .map(|(key, value)| {
            let text = value.as_str().map_or_else(
                || serde_json::to_string_pretty(value).unwrap_or_default(),
                str::to_owned,
            );
            let output = if key == "diff" {
                rich::patch(a, &text, &full)
            } else if value.is_string() {
                rich::text(a, &text, key == "tail")
            } else {
                view! {<pre>{text}</pre>}.into_any()
            };
            view! {<h3>{key.clone()}</h3>{output}}
        })
        .collect_view();
    let lane = model::event_lane_name(&e).map(|name| opens(a, Sheet::Lane(name.to_owned()), "View lane"));
    let issue = e
        .issue
        .map(|n| opens(a, Sheet::Issue(repo.clone(), n), format!("Issue #{n}")));
    let link_pr = pull.map(|n| pr_information(a, &repo, n));
    view!{<h3 class=tone(t)>{title}</h3><div class="meta">{format!("{} · {} · Event #{seq}",e.actor,fmt::day_bucket(e.ts))}</div>
        {rich::text(a,&summary,false)}<div class="actions">
        {issue}{lane}
        </div>{link_pr}{payload}
        <details><summary>"Raw JSON"</summary><pre>{raw.clone()}</pre><button on:click=move|_|clipboard(a,&raw)>"Copy JSON"</button></details>
    }.into_any()
}
fn pr_information(a: App, repo: &str, num: u64) -> AnyView {
    let data = RwSignal::new(None::<drover_client::HostPr>);
    let name = repo.to_owned();
    spawn_local(async move {
        if let Ok(prs) = api().repo_prs(&name, false).await {
            data.set(prs.into_iter().find(|p| p.number == num));
        }
    });
    let repo_name = repo.to_owned();
    view!{{move||data.get().map(|p|view!{
        <h3>{link(p.title,&a.read(|s|forge_url(s,ForgeItem::Pull,&repo_name,num,Some(&p.url))))}</h3><div class="meta">{p.state}{icon(Icon::Branch)}{p.head_branch}" → "{p.base_branch}</div>
        {rich::text(a,&p.body,false)}
    })}{diff(a,repo.to_owned(),num)}}.into_any()
}

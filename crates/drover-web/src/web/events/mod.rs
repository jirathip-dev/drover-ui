use super::{
    App, ForgeItem, Icon, Sheet, Tab, api, clipboard, empty, ev, fleet, fmt, forge_url, icon, link, listen, model, now,
    opens, pressed, pull_tag, rich, short_sha, soft, spawn_local, state_end, state_word, tone,
};
use drover_client::{
    BoardSnapshot, BoardState, ClientError, DEFAULT_MAX_PAGINATED_EVENTS, EventRecord, EventsQuery, merge_events,
};
use drover_presentation::signal;
use fmt::events::{EventLoad, EventScope, EventsEnd, SEARCH_PAUSE_MS};
use leptos::prelude::*;
use model::EventFilter;
use std::time::Duration;

const PAGE: usize = 100;
const NEAR_END: i32 = 800;

#[derive(Debug, Clone, Default)]
pub(super) struct OlderEvents {
    scope: EventScope,
    rows: Vec<EventRecord>,
    cursor: Option<i64>,
    end: EventsEnd,
    busy: bool,
    turn: u64,
}

impl OlderEvents {
    fn show(&mut self, scope: EventScope) {
        *self = Self {
            scope,
            turn: self.turn.wrapping_add(1),
            ..Self::default()
        };
    }

    pub(super) fn restart(&mut self) {
        self.show(self.scope.clone());
    }

    pub(super) fn at_risk(&self, board: &BoardState, incoming: usize) -> Vec<EventRecord> {
        let events = &board.snapshot.events;
        if board.max_events == 0 || events.len() + incoming <= board.max_events {
            return Vec::new();
        }
        events.iter().filter(|e| self.scope.matches(e)).cloned().collect()
    }

    pub(super) fn keep_dropped(&mut self, mut at_risk: Vec<EventRecord>, board: &BoardSnapshot) {
        let oldest = board.events.last().map_or(i64::MIN, |e| e.seq);
        at_risk.retain(|e| e.seq < oldest);
        if at_risk.is_empty() {
            return;
        }
        if self.scope.is_everything() {
            if self.end == EventsEnd::History {
                self.end = EventsEnd::More;
            }
        } else if self.cursor.is_some() || self.busy {
            self.keep(&at_risk);
        }
    }

    fn keep(&mut self, rows: &[EventRecord]) {
        self.rows = merge_events(&self.rows, rows);
        if self.rows.len() >= DEFAULT_MAX_PAGINATED_EVENTS {
            self.rows.truncate(DEFAULT_MAX_PAGINATED_EVENTS);
            self.end = EventsEnd::Full;
        }
    }

    fn shown(&self, board: &BoardSnapshot) -> Vec<EventRecord> {
        let live: Vec<_> = board.events.iter().filter(|e| self.scope.matches(e)).cloned().collect();
        if self.rows.is_empty() {
            live
        } else {
            merge_events(&live, &self.rows)
        }
    }

    fn find(&self, seq: i64) -> Option<EventRecord> {
        self.rows.iter().find(|e| e.seq == seq).cloned()
    }

    fn before(&self, board: &BoardSnapshot) -> Option<i64> {
        board.events.last().map(|e| e.seq).into_iter().chain(self.cursor).min()
    }

    fn wants_more(&self, board: &BoardSnapshot, shown: usize, near_end: bool) -> bool {
        !self.busy && self.before(board).is_some() && self.end.loads_by_itself(shown, near_end)
    }
}

pub(super) fn page(a: App) -> impl IntoView {
    let filter = RwSignal::new(EventFilter::All);
    let chip = |group: EventFilter| pressed(group.label(), move || filter.get() == group, move || filter.set(group));
    let scope = Memo::new(move |_| a.read(|s| EventScope::new(a.repo_view(s), filter.get().label(), &a.query.get())));
    Effect::new(move |_| a.older.update(|older| older.show(scope.get())));
    Effect::new(move |_| {
        a.older.track();
        a.board.track();
        request_animation_frame(move || follow(a));
    });
    listen(ev::scroll, move |_| follow(a));
    on_cleanup(move || a.older.update(|older| older.show(EventScope::default())));
    view! {
        <div class="chips" aria-label="Event groups">{EventFilter::ALL.into_iter().map(chip).collect_view()}</div>
        {move||a.read(|s|a.older.with(|older|{
            let current=scope.with(|scope|*scope==older.scope);
            let rows=if current{older.shown(s)}else{Vec::new()};
            if !rows.is_empty(){
                soft(rows.iter().map(|e|row(a,e,s.fetched_at)).collect()).into_any()
            }else if !current||older.busy||older.wants_more(s,0,false){
                empty("Loading older events…")
            }else if a.repo_view(s).none_active(){
                ().into_any()
            }else{
                empty("No matching events")
            }
        }))}
        {move||a.older.with(|older|older.end.note(now()).map(|note|view!{<p class="empty" role="status">{note}</p>}))}
        {move||a.older.with(|older|older.end.can_load().then(||{
            let label=if older.busy{"Loading older events…"}else{older.end.button()};
            view!{<button class="more" disabled=older.busy on:click=move|_|load(a)>{label}</button>}
        }))}
    }
}

pub(super) async fn fetch(repo: String, limit: usize) -> Result<Vec<EventRecord>, ClientError> {
    let query = EventsQuery {
        repo: Some(repo),
        limit: Some(limit),
        ..EventsQuery::default()
    };
    api().events(&query).await
}

fn near_end() -> bool {
    document()
        .document_element()
        .is_some_and(|page| page.scroll_height() - page.scroll_top() - page.client_height() < NEAR_END)
}

fn follow(a: App) {
    let wanted = a.tab.get_untracked() == Tab::Events
        && a.older.with_untracked(|older| {
            !older.busy && a.read_untracked(|s| older.wants_more(s, older.shown(s).len(), near_end()))
        });
    if wanted {
        load(a);
    }
}

fn load(a: App) {
    let before = a.older.with_untracked(|older| {
        let free = !older.busy && older.end.can_load();
        a.read_untracked(|s| older.before(s)).filter(|_| free)
    });
    let Some(before) = before else {
        return;
    };
    a.older.update(|older| {
        older.busy = true;
        older.end = EventsEnd::More;
    });
    let (scope, turn) = a.older.with_untracked(|older| (older.scope.clone(), older.turn));
    let pause = if scope.is_search() { SEARCH_PAUSE_MS } else { 0 };
    let load = EventLoad::new(scope, Some(before), PAGE);
    set_timeout(move || spawn_local(run(a, load, turn)), Duration::from_millis(pause));
}

async fn run(a: App, mut load: EventLoad, turn: u64) {
    let current = move || a.older.with_untracked(|older| older.turn == turn);
    while let Some(query) = load.request() {
        if !current() {
            return;
        }
        let result = api().events(&query).await;
        if !current() {
            return;
        }
        match result {
            Ok(page) => receive(a, &mut load, page),
            Err(e) => {
                a.read_failed(&e);
                return a.older.update(|older| {
                    older.busy = false;
                    older.end = EventsEnd::Failed;
                });
            }
        }
    }
    a.older.update(|older| {
        older.busy = false;
        if older.end != EventsEnd::Full {
            older.end = load.end().unwrap_or_default();
        }
    });
}

fn receive(a: App, load: &mut EventLoad, page: Vec<EventRecord>) {
    let rows = load.accept(page);
    if a.older.with_untracked(|older| older.scope.is_everything()) {
        let full = a.board.try_update(|b| {
            b.apply_older_events_page(&rows, DEFAULT_MAX_PAGINATED_EVENTS)
                .cap_reached
        });
        if full.unwrap_or_default() {
            a.older.update(|older| older.end = EventsEnd::Full);
        }
    } else {
        a.older.update(|older| {
            older.cursor = load.cursor();
            older.keep(&rows);
        });
    }
}

pub(super) fn row(a: App, e: &EventRecord, ts: i64) -> AnyView {
    let row = a.read_untracked(|s| {
        let title = e.issue.map(|n| fleet::issue_title(s, &e.repo, n));
        signal::event_row(e, title.as_deref())
    });
    let id = e.seq;
    view! {<button class="item compact-row" title=row.title.clone() on:click=move|_|a.show(Sheet::Event(id))>
        <div class="grow"><strong class="headline">{row.title.clone()}</strong>
            <div class="meta">{state_word(&row.signal)}<span class="reference">{row.reference}</span>{row.pr.map(pull_tag)}</div></div>
        {state_end(row.signal,None,fmt::fmt_age(e.ts,ts))}
    </button>}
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
    let live = a.read_untracked(|s| s.events.iter().find(|e| e.seq == seq).cloned());
    let Some(e) = live.or_else(|| a.older.with_untracked(|older| older.find(seq))) else {
        return empty("Event no longer available");
    };
    let row = signal::event_row(&e, None);
    let mark = row.signal;
    let sha = model::event_sha(&e).map(short_sha);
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
    let facts = [e.kind, e.actor, fmt::day_bucket(e.ts), format!("Event #{seq}")];
    let facts = facts
        .into_iter()
        .filter(|fact| !fact.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    view!{<h3 class=tone(mark.tone)>{icon(mark.icon)}{format!("{} · {}",mark.label,row.reference)}</h3><div class="meta">{facts}{sha}</div>
        {rich::text(a,&row.text,false)}<div class="actions">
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

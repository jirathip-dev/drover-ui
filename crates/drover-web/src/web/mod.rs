use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Duration;

use drover_client::presentation::forge::{self, ForgeItem};
use drover_client::presentation::{self as fmt, Tone, board as model, fleet};
use drover_client::{BoardSnapshot, BoardState, ClientError, ConnectionState, DroverClient, LiveStream, ReducerAction};
use leptos::{ev, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;

use crate::preferences::{Tab, hours, scheme};
use fmt::transcript::safe_link;

mod alerts;
mod asks;
mod build;
mod events;
mod lanes;
mod ops;
mod queue;
mod rich;
mod sheets;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sheet {
    Repos,
    View,
    Limits,
    Setup,
    Settings,
    NewIssue,
    Backlog,
    Issue(String, u64),
    Event(i64),
    Lane(String),
    Jobs,
    Requests,
    Job(String, String),
}

#[derive(Clone, Copy)]
struct Options {
    snoozed: RwSignal<BTreeMap<String, i64>>,
    snooze_minutes: RwSignal<u32>,
    appearance: RwSignal<String>,
    gallery: RwSignal<Option<(Vec<String>, usize)>>,
    older: RwSignal<bool>,
    page_busy: RwSignal<bool>,
    jobs: RwSignal<HashSet<String>>,
    submitting: RwSignal<usize>,
    dirty: RwSignal<bool>,
    jobs_query: RwSignal<String>,
    queued_only: RwSignal<bool>,
    epics: RwSignal<bool>,
    new_build: RwSignal<bool>,
    build_ids: RwSignal<[Option<String>; 3]>,
    drafts: RwSignal<BTreeMap<String, String>>,
}

#[derive(Clone, Copy)]
struct App {
    options: StoredValue<Options>,
    board: RwSignal<BoardState>,
    tab: RwSignal<Tab>,
    repo: RwSignal<String>,
    query: RwSignal<String>,
    sheet: RwSignal<Option<Sheet>>,
    stack: RwSignal<Vec<Sheet>>,
    notice: RwSignal<String>,
    error: RwSignal<String>,
    refreshing: RwSignal<bool>,
    pending: RwSignal<bool>,
    request: RwSignal<bool>,
    fresh_at: RwSignal<i64>,
    clock: RwSignal<i64>,
    hours: RwSignal<u64>,
    session: RwSignal<u64>,
}
fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}
fn load(key: &str) -> String {
    storage()
        .and_then(|s| s.get_item(&format!("drover.{key}")).ok().flatten())
        .unwrap_or_default()
}
fn save(key: &str, value: &str) {
    if let Some(s) = storage() {
        drop(s.set_item(&format!("drover.{key}"), value));
    }
}
fn forge_url(s: &BoardSnapshot, kind: ForgeItem, repo: &str, n: u64, url: Option<&str>) -> String {
    let host = window().location().hostname().unwrap_or_default();
    forge::board_item_url(s, kind, repo, n, url, &load("anvilUi"), &host)
}
fn now() -> i64 {
    js_sys::Date::new_0()
        .get_time()
        .div_euclid(1000.0)
        .to_string()
        .parse()
        .unwrap_or_default()
}
fn confirm(question: &str) -> bool {
    window().confirm_with_message(question).unwrap_or_default()
}
fn focus(id: &str) {
    if let Some(el) = document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        drop(el.focus());
    }
}
fn writing() -> bool {
    document().active_element().is_some_and(|e| {
        e.closest("input,textarea,select,[contenteditable]")
            .ok()
            .flatten()
            .is_some()
    })
}
fn tone(t: Tone) -> &'static str {
    match t {
        Tone::Ok => "good",
        Tone::Warn => "warn",
        Tone::Bad => "bad",
        Tone::Accent => "link",
        Tone::Purple => "role",
        Tone::Cyan => "model",
        Tone::Muted => "muted",
    }
}
fn empty(text: &str) -> AnyView {
    view! {<p class="empty">{text.to_owned()}</p>}.into_any()
}
fn link(label: impl Into<String>, raw: &str) -> AnyView {
    let label = label.into();
    if let Some(url) = safe_link(raw) {
        view! {<a class="link" href=url target="_blank" rel="noopener noreferrer">{label}</a>}.into_any()
    } else {
        view! {<span>{label}</span>}.into_any()
    }
}
fn rhythm(phase: fmt::work::Phase) -> &'static str {
    use fmt::work::Rhythm;
    match phase.rhythm {
        Rhythm::Wave => "wave",
        Rhythm::Steps => "stepped",
        Rhythm::Breathe => "breathe",
    }
}

fn activity(running: bool) -> AnyView {
    if running {
        view! {<span class="activity" aria-hidden="true"><i/><i/><i/></span>}.into_any()
    } else {
        view! {<span class="dot" aria-hidden="true">"●"</span>}.into_any()
    }
}
fn selected(a: bool) -> &'static str {
    if a { "true" } else { "false" }
}
fn contains(s: &str, filter: &str) -> bool {
    filter.is_empty() || s.to_lowercase().contains(&filter.to_lowercase())
}
fn pref(key: &'static str, default: bool) -> RwSignal<bool> {
    let initial = match load(key).as_str() {
        "1" => true,
        "0" => false,
        _ => default,
    };
    let value = RwSignal::new(initial);
    Effect::new(move |_| save(key, if value.get() { "1" } else { "0" }));
    value
}
fn manual_copy(app: App, text: &str) {
    drop(window().prompt_with_message_and_default("Copy this text", text));
    app.message("Clipboard unavailable. Copy the selected text.");
}
fn clipboard(app: App, text: &str) {
    let navigator = window().navigator();
    let supported =
        js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|v| !v.is_undefined() && !v.is_null());
    if !supported {
        manual_copy(app, text);
        return;
    }
    let promise = navigator.clipboard().write_text(text);
    let text = text.to_owned();
    spawn_local(async move {
        if wasm_bindgen_futures::JsFuture::from(promise).await.is_ok() {
            app.message("Copied");
        } else {
            manual_copy(app, &text);
        }
    });
}
fn api() -> DroverClient {
    DroverClient::default()
}

impl App {
    fn options(self) -> Options {
        self.options.get_value()
    }
    fn new() -> Self {
        let hash = window().location().hash().unwrap_or_default();
        let saved_tab = load("tab");
        let route = if hash.is_empty() { &saved_tab } else { &hash };
        let tab = Tab::select(route);
        let jobs = Tab::opens_jobs(route);
        if jobs {
            normalize_jobs_route();
            save("tab", tab.id());
        }
        Self {
            board: RwSignal::new(BoardState::default()),
            options: StoredValue::new(Options {
                snoozed: RwSignal::new(serde_json::from_str(&load("ask-snooze")).unwrap_or_default()),
                snooze_minutes: RwSignal::new(load("snooze-mins").parse::<u32>().unwrap_or(15).clamp(1, 1440)),
                appearance: RwSignal::new(scheme(&load("scheme")).to_string()),
                gallery: RwSignal::new(None),
                older: RwSignal::new(true),
                page_busy: RwSignal::new(false),
                jobs: RwSignal::new(HashSet::new()),
                submitting: RwSignal::new(0),
                dirty: RwSignal::new(false),
                jobs_query: RwSignal::new(String::new()),
                queued_only: RwSignal::new(false),
                epics: pref("epic-group", false),
                new_build: RwSignal::new(false),
                build_ids: RwSignal::new([None, None, None]),
                drafts: RwSignal::new(BTreeMap::new()),
            }),
            tab: RwSignal::new(tab),
            repo: RwSignal::new(String::new()),
            query: RwSignal::new(String::new()),
            sheet: RwSignal::new(jobs.then_some(Sheet::Jobs)),
            stack: RwSignal::new(Vec::new()),
            notice: RwSignal::new(String::new()),
            error: RwSignal::new(String::new()),
            refreshing: RwSignal::new(false),
            pending: RwSignal::new(false),
            request: RwSignal::new(false),
            fresh_at: RwSignal::new(0),
            clock: RwSignal::new(now()),
            hours: RwSignal::new(hours(&load("done-hours"))),
            session: RwSignal::new(0),
        }
    }
    fn read<T>(self, f: impl FnOnce(&BoardSnapshot) -> T) -> T {
        self.board.with(|state| f(&state.snapshot))
    }
    fn recent(self) -> bool {
        self.clock.get().saturating_sub(self.fresh_at.get()) <= fleet::STALE_SECONDS
            && self
                .board
                .with(|b| b.connection == ConnectionState::Live && !b.stale && b.last_error.is_none())
    }
    fn can_leave(self) -> bool {
        if self.sheet.with_untracked(Option::is_none) {
            return true;
        }
        if self.request.get_untracked() || self.options().submitting.get_untracked() != 0 {
            self.message("Waiting for the current action to finish");
            return false;
        }
        !self.options().dirty.get_untracked() || confirm("Discard unsaved changes?")
    }
    fn dismiss(self) {
        if self.can_leave() {
            sheets::back(self);
        }
    }
    fn open_jobs(self) {
        if self.tab.get_untracked() != Tab::Queue {
            self.navigate(Tab::Queue);
        }
        if self.tab.get_untracked() == Tab::Queue {
            self.show(Sheet::Jobs);
        }
    }
    fn show(self, sheet: Sheet) {
        if self.sheet.with_untracked(|v| v.as_ref() == Some(&sheet)) || !self.can_leave() {
            return;
        }
        if sheet == Sheet::Jobs {
            self.options().jobs_query.set(String::new());
        }
        self.options().dirty.set(false);
        self.session.update(|v| *v = v.wrapping_add(1));
        self.error.set(String::new());
        if let Some(current) = self.sheet.get_untracked()
            && current != sheet
        {
            self.stack.update(|h| h.push(current));
        }
        self.sheet.set(Some(sheet));
    }
    fn close(self) {
        self.options().dirty.set(false);
        self.session.update(|v| *v = v.wrapping_add(1));
        self.stack.set(Vec::new());
        self.sheet.set(None);
        self.error.set(String::new());
    }
    fn message(self, msg: &str) {
        let text = msg.to_owned();
        self.notice.set(text.clone());
        set_timeout(
            move || {
                if self.notice.get_untracked() == text {
                    self.notice.set(String::new());
                }
            },
            Duration::from_secs(5),
        );
    }
    fn action<F, T>(self, future: F, caption: &'static str, close: bool)
    where
        F: Future<Output = Result<T, ClientError>> + 'static,
    {
        if self.request.get_untracked() {
            self.message("Another action is still running");
            return;
        }
        self.error.set(String::new());
        self.request.set(true);
        let token = self.session.get_untracked();
        spawn_local(async move {
            let result = future.await;
            self.request.set(false);
            match result {
                Ok(_) => {
                    if close && self.session.get_untracked() == token {
                        sheets::back(self);
                    }
                    self.message(caption);
                    self.refresh();
                }
                Err(e) => {
                    self.error.set(e.to_string());
                    self.message(&e.to_string());
                }
            }
        });
    }
    fn navigate(self, tab: Tab) {
        if !self.can_leave() {
            drop(window().location().set_hash(self.tab.get_untracked().id()));
            return;
        }
        if self.sheet.get_untracked().is_some() {
            self.close();
        }
        self.tab.set(tab);
        self.query.set(String::new());
        save("tab", tab.id());
        if window().location().hash().unwrap_or_default().trim_start_matches('#') != tab.id() {
            drop(window().location().set_hash(tab.id()));
        }
        window().scroll_to_with_x_and_y(0., 0.);
    }
    fn connection(self, next: ConnectionState) {
        self.board.update(|b| {
            b.reduce(ReducerAction::ConnectionChanged(next));
        });
    }
    fn refresh(self) {
        if self.refreshing.get_untracked() {
            self.pending.set(true);
            return;
        }
        self.refreshing.set(true);
        let lookback = self.hours.get_untracked();
        spawn_local(async move {
            let client = api();
            let result = client.fetch_board_snapshot(lookback, 250).await;
            if self.hours.get_untracked() == lookback {
                match result {
                    Ok(snap) => {
                        let status_id = snap
                            .status
                            .as_ref()
                            .and_then(|s| s.ui_build.as_ref())
                            .and_then(serde_json::Value::as_str);
                        build::observe(self, 0, client.build_header().as_deref());
                        build::observe(self, 1, status_id);
                        let previous = self.board.with_untracked(|b| b.events_history_gen);
                        self.board.update(|b| {
                            b.reduce(ReducerAction::SnapshotReceived(snap));
                        });
                        if previous != self.board.with_untracked(|b| b.events_history_gen) {
                            self.options().older.set(true);
                        }
                        self.fresh_at.set(now());
                    }
                    Err(error) => self.board.update(|b| {
                        b.stale = true;
                        b.reduce(ReducerAction::ErrorOccurred(error.to_string()));
                    }),
                }
            }
            self.refreshing.set(false);
            if self.pending.get_untracked() {
                self.pending.set(false);
                self.refresh();
            }
        });
    }
    fn select_repo(self, name: &str) {
        if !self.can_leave() {
            return;
        }
        self.repo.set(name.to_owned());
        self.query.set(String::new());
        if self.sheet.get_untracked().is_some() {
            self.close();
        }
    }
    fn switch_image(self, direction: isize) {
        self.options().gallery.update(|g| {
            if let Some((images, index)) = g
                && !images.is_empty()
            {
                *index = (*index + images.len()).saturating_add_signed(direction) % images.len();
            }
        });
    }
}

fn start_live(a: App) {
    a.connection(ConnectionState::Connecting);
    let stream = LiveStream::listen(
        move || {
            a.connection(ConnectionState::Live);
            a.refresh();
        },
        move || a.connection(ConnectionState::Reconnecting),
        move || a.refresh(),
    );
    if stream.is_err() {
        a.connection(ConnectionState::Offline);
    }
    let stream = StoredValue::new_local(stream);
    on_cleanup(move || stream.dispose());
    a.refresh();
    let timer = set_interval_with_handle(
        move || {
            if document().hidden() {
                return;
            }
            a.clock.set(now());
            if now().saturating_sub(a.fresh_at.get_untracked()) >= 20 {
                a.refresh();
            }
        },
        Duration::from_secs(5),
    )
    .ok();
    on_cleanup(move || {
        if let Some(handle) = timer {
            handle.clear();
        }
    });
    register_shortcuts(a);
}
fn normalize_jobs_route() {
    if let Ok(history) = window().history() {
        drop(history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some("#queue")));
    }
}
fn register_shortcuts(a: App) {
    let routing = window_event_listener(ev::hashchange, move |_| {
        let hash = window().location().hash().unwrap_or_default();
        if Tab::opens_jobs(&hash) {
            normalize_jobs_route();
            a.open_jobs();
            return;
        }
        let tab = Tab::select(&hash);
        if a.tab.get_untracked() != tab {
            a.navigate(tab);
        }
    });
    let front = window_event_listener(ev::focus, move |_| a.refresh());
    let keys = window_event_listener(ev::keydown, move |e| {
        if e.meta_key() || e.ctrl_key() || e.alt_key() || e.is_composing() {
            return;
        }
        let key = e.key();
        if a.options().gallery.with_untracked(Option::is_some) {
            match key.as_str() {
                "ArrowLeft" => a.switch_image(-1),
                "ArrowRight" => a.switch_image(1),
                "Escape" => a.options().gallery.set(None),
                _ => return,
            }
        } else if key == "Escape" && a.sheet.with_untracked(Option::is_some) {
            a.dismiss();
        } else if key == "Escape" && writing() {
            if let Some(el) = document()
                .active_element()
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            {
                drop(el.blur());
            }
        } else if writing() || a.sheet.with_untracked(Option::is_some) {
            return;
        } else if key == "/" {
            focus("search");
        } else if key == "4" {
            a.open_jobs();
        } else if let Some(tab) = key
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| Tab::ALL.get(i))
        {
            a.navigate(*tab);
        } else {
            return;
        }
        e.prevent_default();
    });
    on_cleanup(move || {
        keys.remove();
        front.remove();
        routing.remove();
    });
}

fn search(a: App) -> impl IntoView {
    view! {<input id="search" type="search" placeholder=move||match a.tab.get(){Tab::Queue=>"Filter issues, repos or labels",Tab::Lanes=>"Filter lanes, models or repos",Tab::Events=>"Search events, actors or payloads"} aria-label="Search" prop:value=move||a.query.get() on:input=move|e|a.query.set(event_target_value(&e))/>}
}

fn filters(a: App) -> impl IntoView {
    view! {<button class="repo-select" on:click=move|_|a.show(Sheet::Repos)
        aria-label=move||format!("Select repository · {}",a.repo.with(|v|if v.is_empty(){"All repos".into()}else{v.clone()}))>
        <span>{move||a.repo.with(|v|if v.is_empty(){"All repos".into()}else{v.clone()})}</span>" ▾"
    </button>}
}

fn readiness(a: App) -> impl IntoView {
    let gaps = Memo::new(move |_| {
        a.read(|s| {
            s.setup
                .as_ref()
                .map_or(0, |v| fmt::ops::normalize_setup(Some(v), &s.issues).total)
        })
    });
    let label = move || match gaps.get() {
        0 => "Setup".to_owned(),
        1 => "Setup · 1 gap".to_owned(),
        n => format!("Setup · {n} gaps"),
    };
    view! {<button on:click=move|_|a.show(Sheet::Setup) class:warn=move||gaps.get().ne(&0) aria-label=label title=label>
      {icon(Icon::Setup)}
      {move||(gaps.get()>0).then(||gaps.get())}
    </button>}
}

fn navigation(a: App) -> impl IntoView {
    let item = move |tab: Tab| {
        view! {<button aria-pressed=move||selected(a.tab.get()==tab) on:click=move|_|a.navigate(tab)>{icon(match tab{Tab::Queue=>Icon::Queue,Tab::Events=>Icon::Events,Tab::Lanes=>Icon::Lanes})}{tab.title()}</button>}
    };
    view! {<header>
        <h1>{move||a.tab.get().title()}</h1>
        <nav class="tabs" aria-label="Primary">{Tab::ALL.into_iter().map(item).collect_view()}</nav>
        <div class="tools">
            <button class="live" aria-label="Fleet status" title="Fleet status, limits and quotas" class:good=move||a.recent() on:click=move|_|a.show(Sheet::Limits)>{move||if a.recent(){"● Live"}else if a.board.with(|b|b.stale){"● Stale"}else{"● Connecting"}}</button>
            {move||{let n=a.board.with(|b|b.open_asks().len()); (n>0).then(||view!{
                <button class="warn" aria-label=format!("{n} needs you") on:click=move|_|a.show(Sheet::Requests)>{icon(Icon::Alert)}{n}<span class="wide">"needs you"</span></button>
            })}}
            <button on:click=move|_|a.refresh() aria-label="Refresh" title="Refresh" disabled=move||a.refreshing.get()>{icon(Icon::Refresh)}</button>
            {readiness(a)}<button aria-label="Settings" title="Settings" on:click=move|_|a.show(Sheet::Settings)>{icon(Icon::Settings)}</button>
        </div>
    </header>}
}

pub fn app() -> impl IntoView {
    let a = App::new();
    start_live(a);
    build::listen(a);
    Effect::new(move |_| {
        let theme = a.options().appearance.get();
        save("scheme", &theme);
        if let Some(root) = document().document_element() {
            drop(root.set_attribute("data-theme", &theme));
        }
    });
    view! {
        {navigation(a)}
        <main>
        {move||a.board.with(|b|b.last_error.clone()).map(|msg|view!{<div role="alert" class="warn">{msg}" "<button on:click=move|_|a.refresh()>"Retry"</button></div>})}
        {move||a.options().new_build.get().then(||view!{<button on:click=move|_|drop(window().location().reload())>"Update available · Reload"</button>})}

        {move||a.board.with(|b|b.snapshot.status.is_none()&&b.last_error.is_none()).then(||empty("Loading fleet…"))}
        {move||(a.tab.get()!=Tab::Queue).then(||view!{
            <div class="searchbar">{filters(a)}{search(a)}
                {(a.tab.get()==Tab::Lanes).then(||view!{<button on:click=move|_|ops::drive(a)>"Drive now"</button>})}
            </div>
        })}
        {move||match a.tab.get(){Tab::Queue=>queue::page(a).into_any(),Tab::Events=>events::page(a).into_any(),Tab::Lanes=>lanes::page(a).into_any()}}
        </main>
        {sheets::container(a)}
        {asks::gallery(a)}
        {move||(!a.notice.with(String::is_empty)).then(||view!{<div role="status" class="toast">{a.notice.get()}</div>})}
    }
}

use drover_client::icons::{self, Icon};
fn icon(key: Icon) -> impl IntoView {
    view! {<svg class="icon" width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d=icons::named(key)/></svg>}
}

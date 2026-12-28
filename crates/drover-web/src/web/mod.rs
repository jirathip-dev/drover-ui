use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Duration;

use drover_client::{BoardSnapshot, BoardState, ClientError, ConnectionState, DroverClient, LiveStream, ReducerAction};
use drover_presentation::forge::{self, ForgeItem};
use drover_presentation::look::TabBar;
use drover_presentation::machines::{self, Badge};
use drover_presentation::repos::{RepoFilter, RepoView};
use drover_presentation::signal::Signal;
use drover_presentation::testing;
use drover_presentation::toast::{ToastCause, ToastSlot};
use drover_presentation::work::Phase;
use drover_presentation::{self as fmt, Tone, board as model, fleet};
use leptos::{ev, leptos_dom::helpers::IntervalHandle, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;

use crate::preferences::{Tab, hours, scheme};
use fmt::transcript::safe_link;

mod alerts;
mod asks;
mod build;
mod events;
mod fleet_page;
mod lanes;
mod ops;
mod pets;
mod pets_page;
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
    Pets,
    AddPet,
    NewIssue,
    Backlog,
    Issue(String, u64),
    Event(i64),
    Lane(String),
    Jobs,
    Requests,
    Job(String, String),
}

#[derive(Default)]
struct AppState {
    snoozed: RwSignal<BTreeMap<String, i64>>,
    snooze_minutes: RwSignal<u32>,
    appearance: RwSignal<String>,
    gallery: RwSignal<Option<(Vec<String>, usize)>>,
    older: RwSignal<events::OlderEvents>,
    pets: pets::Gallery,
    shown: RwSignal<Option<pets_page::Shown>>,
    jobs: RwSignal<HashSet<String>>,
    submitting: RwSignal<usize>,
    dirty: RwSignal<bool>,
    jobs_query: RwSignal<String>,
    queued_only: RwSignal<bool>,
    epics: RwSignal<bool>,
    new_build: RwSignal<bool>,
    build_ids: RwSignal<[Option<String>; 3]>,
    drafts: RwSignal<BTreeMap<String, String>>,
    board: RwSignal<BoardState>,
    tab: RwSignal<Tab>,
    repo: RwSignal<RepoFilter>,
    query: RwSignal<String>,
    sheets: RwSignal<Vec<Sheet>>,
    notice: RwSignal<ToastSlot>,
    error: RwSignal<String>,
    refreshing: RwSignal<bool>,
    pending: RwSignal<bool>,
    request: RwSignal<bool>,
    fresh_at: RwSignal<i64>,
    clock: RwSignal<i64>,
    hours: RwSignal<u64>,
    session: RwSignal<u64>,
}
type App = &'static AppState;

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
    let seconds = js_sys::Date::now().div_euclid(1000.0);
    seconds.to_string().parse().unwrap_or_default()
}
fn hash() -> String {
    window().location().hash().unwrap_or_default()
}
fn confirm(question: &str) -> bool {
    window().confirm_with_message(question).unwrap_or_default()
}
fn html(element: Option<web_sys::Element>) -> Option<web_sys::HtmlElement> {
    element?.dyn_into().ok()
}
fn writing() -> bool {
    document().active_element().is_some_and(|e| {
        e.closest("input,textarea,select,[contenteditable]")
            .is_ok_and(|field| field.is_some())
    })
}
fn every(secs: u64, tick: impl Fn() + 'static) {
    let visible = move || {
        if !document().hidden() {
            tick();
        }
    };
    let timer = set_interval_with_handle(visible, Duration::from_secs(secs)).ok();
    on_cleanup(move || timer.iter().for_each(IntervalHandle::clear));
}
fn listen<E: ev::EventDescriptor + 'static>(event: E, act: impl Fn(E::EventType) + 'static)
where
    E::EventType: JsCast,
{
    let listener = window_event_listener(event, act);
    on_cleanup(move || listener.remove());
}
fn tone(t: Tone) -> &'static str {
    match t {
        Tone::Ok => "good",
        Tone::Need => "need",
        Tone::Bad => "bad",
        Tone::Accent => "link",
        Tone::Blue => "build",
        Tone::Pink => "fix",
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
fn pressed(
    label: impl IntoView + 'static,
    on: impl Fn() -> bool + Send + Sync + 'static,
    act: impl Fn() + 'static,
) -> AnyView {
    view! {<button aria-pressed=move||selected(on()) on:click=move|_|act()>{label}</button>}.into_any()
}
fn opens(a: App, sheet: Sheet, label: impl IntoView + 'static) -> AnyView {
    view! {<button on:click=move|_|a.show(sheet.clone())>{label}</button>}.into_any()
}
fn badge(on: Badge) -> AnyView {
    view! {<span class="badge" role="img" aria-label=on.spoken.clone() title=on.spoken>{on.icon.map(icon)}<span>{on.label}</span></span>}
        .into_any()
}
fn captioned(on: Badge) -> AnyView {
    view! {<span role="img" aria-label=on.spoken>{on.caption}" "{on.icon.map(icon)}{on.label}</span>}.into_any()
}
fn state_end(mark: Signal, phase: Option<Phase>, age: String) -> AnyView {
    let motion = phase.map_or_else(String::new, |phase| format!(" {} moving", rhythm(phase)));
    let cycle = phase.map(|phase| format!("{}ms", phase.cycle_ms));
    view! {<span class="state-end">
        <span class=format!("phase-icon {}{motion}",tone(mark.tone)) role="img" aria-label=mark.label.clone() title=mark.label
            style:--cycle=cycle>{icon(mark.icon)}</span>
        {(!age.is_empty()).then(||view!{<small class="age">{age}</small>})}
    </span>}
    .into_any()
}
fn state_word(mark: &Signal) -> Option<AnyView> {
    let word = mark.word.clone()?;
    Some(view! {<b class=format!("word {}",tone(mark.tone)) aria-hidden="true">{word}</b>}.into_any())
}
fn pull_tag(number: u64) -> AnyView {
    view! {<span class="link">{icon(Icon::Pull)}{format!("PR #{number}")}</span>}.into_any()
}
fn short_sha(sha: &str) -> AnyView {
    view! {<code>{sha.chars().take(8).collect::<String>()}</code>}.into_any()
}
fn rows_or(rows: Vec<AnyView>, message: &str) -> AnyView {
    if rows.is_empty() {
        empty(message)
    } else {
        rows.into_any()
    }
}
fn section(heading: impl IntoView + 'static, rows: Vec<AnyView>) -> Option<AnyView> {
    soft(rows).map(|rows| view! {<section>{heading}{rows}</section>}.into_any())
}
fn soft(rows: Vec<AnyView>) -> Option<AnyView> {
    (!rows.is_empty()).then(|| view! {<div class="soft">{rows}</div>}.into_any())
}
fn toast(a: App) -> impl IntoView {
    let text = move || a.notice.with(|slot| slot.current().map(|toast| toast.text.clone()));
    move || {
        text().map(|text| {
            view! {<div class="toast"><span role="status">{text}</span>
            <button aria-label="Dismiss notice" on:click=move|_|a.edit_toast(ToastSlot::dismiss)>"×"</button></div>}
        })
    }
}
fn pref(key: &'static str, default: bool) -> RwSignal<bool> {
    let value = RwSignal::new(match load(key).as_str() {
        "1" => true,
        "0" => false,
        _ => default,
    });
    Effect::new(move |_| save(key, if value.get() { "1" } else { "0" }));
    value
}
fn clipboard(a: App, text: &str) {
    let navigator = window().navigator();
    let supported = js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|v| v.is_truthy());
    let copied = supported.then(|| navigator.clipboard().write_text(text));
    let text = text.to_owned();
    spawn_local(async move {
        if let Some(promise) = copied
            && wasm_bindgen_futures::JsFuture::from(promise).await.is_ok()
        {
            a.message("Copied", Tone::Ok);
        } else {
            drop(window().prompt_with_message_and_default("Copy this text", &text));
            a.message("Clipboard unavailable. Copy the selected text.", Tone::Muted);
        }
    });
}
fn api() -> DroverClient {
    DroverClient::default()
}

impl AppState {
    fn new() -> App {
        let (hash, saved) = (hash(), load("tab"));
        let route = if hash.is_empty() { &saved } else { &hash };
        let tab = Tab::select(route);
        let jobs = Tab::opens_jobs(route);
        if jobs {
            normalize_jobs_route();
            save("tab", tab.id());
        }
        Box::leak(Box::new(Self {
            snoozed: RwSignal::new(serde_json::from_str(&load("ask-snooze")).unwrap_or_default()),
            snooze_minutes: RwSignal::new(load("snooze-mins").parse::<u32>().unwrap_or(15).clamp(1, 1440)),
            appearance: RwSignal::new(scheme(&load("scheme")).to_string()),
            epics: pref("epic-group", false),
            tab: RwSignal::new(tab),
            sheets: RwSignal::new(jobs.then_some(Sheet::Jobs).into_iter().collect()),
            clock: RwSignal::new(now()),
            hours: RwSignal::new(hours(&load("done-hours"))),
            ..Self::default()
        }))
    }
    fn read<T>(&self, f: impl FnOnce(&BoardSnapshot) -> T) -> T {
        self.board.with(|state| f(&state.snapshot))
    }
    fn read_untracked<T>(&self, f: impl FnOnce(&BoardSnapshot) -> T) -> T {
        self.board.with_untracked(|state| f(&state.snapshot))
    }
    fn repo_view(&self, s: &BoardSnapshot) -> RepoView {
        self.repo.with(|filter| filter.view(s))
    }
    fn selected_repo(&self) -> String {
        self.repo.with_untracked(|v| v.repo().unwrap_or_default().to_owned())
    }
    fn generation(&self) -> u64 {
        self.board.with_untracked(|b| b.events_history_gen)
    }
    fn recent(&self) -> bool {
        let live = |b: &BoardState| b.connection == ConnectionState::Live && !b.stale && b.last_error.is_none();
        self.clock.get().saturating_sub(self.fresh_at.get()) <= fleet::STALE_SECONDS && self.board.with(live)
    }
    fn can_leave(&'static self) -> bool {
        if self.sheets.with_untracked(Vec::is_empty) {
            return true;
        }
        if self.request.get_untracked() || self.submitting.get_untracked() != 0 {
            self.message("Waiting for the current action to finish", Tone::Muted);
            return false;
        }
        !self.dirty.get_untracked() || confirm("Discard unsaved changes?")
    }
    fn dismiss(&'static self) {
        if self.can_leave() {
            self.back();
        }
    }
    fn turn(&'static self, change: impl FnOnce(&mut Vec<Sheet>)) {
        pets_page::leave(self);
        self.dirty.set(false);
        self.session.update(|v| *v = v.wrapping_add(1));
        self.error.set(String::new());
        self.sheets.update(change);
    }
    fn back(&'static self) {
        self.turn(|open| drop(open.pop()));
    }
    fn close(&'static self) {
        self.turn(Vec::clear);
    }
    fn open_jobs(&'static self) {
        if self.tab.get_untracked() != Tab::Queue {
            self.navigate(Tab::Queue);
        }
        if self.tab.get_untracked() == Tab::Queue {
            self.show(Sheet::Jobs);
        }
    }
    fn show(&'static self, sheet: Sheet) {
        if self.sheets.with_untracked(|open| open.last() == Some(&sheet)) || !self.can_leave() {
            return;
        }
        if sheet == Sheet::Jobs {
            self.jobs_query.set(String::new());
        }
        self.turn(|open| open.push(sheet));
    }
    fn message(&'static self, text: &str, tone: Tone) {
        self.show_toast(text, tone, ToastCause::Notice);
    }
    fn read_failed(&'static self, error: &ClientError) {
        self.show_toast(&error.to_string(), Tone::Bad, ToastCause::BoardRead);
    }
    fn show_toast(&'static self, text: &str, tone: Tone, cause: ToastCause) {
        let shown = self.notice.try_update(|slot| slot.show(text, tone, cause));
        if let Some(id) = shown {
            let expire = move || self.edit_toast(|slot| slot.expire(id));
            set_timeout(expire, fmt::toast::toast_timeout(tone));
        }
    }
    fn edit_toast(&self, edit: impl FnOnce(&mut ToastSlot) -> bool) {
        self.notice.try_maybe_update(|slot| (edit(slot), ()));
    }
    fn action<F, T>(&'static self, future: F, caption: &'static str, close: bool)
    where
        F: Future<Output = Result<T, ClientError>> + 'static,
    {
        let token = self.session.get_untracked();
        let reply = async move { future.await.inspect_err(|e| self.message(&e.to_string(), Tone::Bad)) };
        self.run(reply, move |_| {
            if close && self.session.get_untracked() == token {
                self.back();
            }
            self.message(caption, Tone::Ok);
            self.refresh();
        });
    }
    fn run<F, T>(&'static self, future: F, done: impl FnOnce(T) + 'static)
    where
        F: Future<Output = Result<T, ClientError>> + 'static,
    {
        if self.request.get_untracked() {
            self.message("Another action is still running", Tone::Muted);
            return;
        }
        self.error.set(String::new());
        self.request.set(true);
        spawn_local(async move {
            let result = future.await;
            self.request.set(false);
            match result {
                Ok(reply) => done(reply),
                Err(e) => self.error.set(e.to_string()),
            }
        });
    }
    fn navigate(&'static self, tab: Tab) {
        if !self.can_leave() {
            drop(window().location().set_hash(self.tab.get_untracked().id()));
            return;
        }
        self.close();
        self.tab.set(tab);
        self.query.set(String::new());
        save("tab", tab.id());
        if hash().trim_start_matches('#') != tab.id() {
            drop(window().location().set_hash(tab.id()));
        }
        window().scroll_to_with_x_and_y(0., 0.);
    }
    fn filter(&'static self) {
        if self.tab.get_untracked() == Tab::Fleet {
            self.navigate(Tab::Queue);
            request_animation_frame(focus_search);
        } else {
            focus_search();
        }
    }
    fn reduce(&self, action: ReducerAction) {
        self.board.update(|b| {
            b.reduce(action);
        });
    }
    fn connection(&self, next: ConnectionState) {
        self.reduce(ReducerAction::ConnectionChanged(next));
    }
    fn receive(&'static self, snap: BoardSnapshot, header: Option<&str>) {
        let status = snap.status.as_ref().and_then(|s| s.ui_build.as_ref()?.as_str());
        build::observe(self, 0, header);
        build::observe(self, 1, status);
        let previous = self.generation();
        let at_risk = self
            .board
            .with_untracked(|b| self.older.with_untracked(|older| older.at_risk(b, snap.events.len())));
        self.reduce(ReducerAction::SnapshotReceived(snap));
        if previous != self.generation() {
            self.older.update(events::OlderEvents::restart);
        } else if !at_risk.is_empty() {
            self.older
                .update(|older| self.read_untracked(|s| older.keep_dropped(at_risk, s)));
        }
        self.board
            .with_untracked(|board| self.edit_toast(|slot| slot.recover(board)));
        self.fresh_at.set(now());
    }
    fn refresh(&'static self) {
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
                    Ok(snap) => self.receive(snap, client.build_header().as_deref()),
                    Err(error) => {
                        self.board.update(|b| b.stale = true);
                        self.reduce(ReducerAction::ErrorOccurred(error.to_string()));
                    }
                }
            }
            self.refreshing.set(false);
            if self.pending.try_update(std::mem::take).unwrap_or_default() {
                self.refresh();
            }
        });
    }
    fn select_repo(&'static self, filter: RepoFilter) {
        if self.can_leave() {
            self.repo.set(filter);
            self.query.set(String::new());
            self.close();
        }
    }
    fn switch_image(&self, direction: isize) {
        self.gallery.update(|g| {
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
    every(5, move || {
        a.clock.set(now());
        if now().saturating_sub(a.fresh_at.get_untracked()) >= 20 {
            a.refresh();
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
    listen(ev::hashchange, move |_| {
        let hash = hash();
        if Tab::opens_jobs(&hash) {
            normalize_jobs_route();
            a.open_jobs();
        } else if a.tab.get_untracked() != Tab::select(&hash) {
            a.navigate(Tab::select(&hash));
        }
    });
    listen(ev::focus, move |_| a.refresh());
    listen(ev::keydown, move |e| {
        if e.meta_key() || e.ctrl_key() || e.alt_key() || e.is_composing() {
            return;
        }
        let gallery = a.gallery.with_untracked(Option::is_some);
        let sheet = !a.sheets.with_untracked(Vec::is_empty);
        match e.key().as_str() {
            "ArrowLeft" if gallery => a.switch_image(-1),
            "ArrowRight" if gallery => a.switch_image(1),
            "Escape" if gallery => a.gallery.set(None),
            _ if gallery => return,
            "Escape" if sheet => a.dismiss(),
            "Escape" if writing() => drop(html(document().active_element()).map(|el| el.blur())),
            _ if sheet || writing() => return,
            "/" => a.filter(),
            "1" => a.navigate(Tab::Fleet),
            "2" => a.navigate(Tab::Queue),
            "3" => a.navigate(Tab::Events),
            "4" => a.navigate(Tab::Lanes),
            "5" => a.open_jobs(),
            _ => return,
        }
        e.prevent_default();
    });
}

fn focus_search() {
    drop(html(document().get_element_by_id("search")).map(|el| el.focus()));
}
fn search(a: App, hint: &'static str) -> impl IntoView {
    view! {<input id="search" type="search" placeholder=hint aria-label="Search" prop:value=move||a.query.get() on:input=move|e|a.query.set(event_target_value(&e))/>}
}

fn filters(a: App) -> impl IntoView {
    let name = move || a.repo.with(|filter| filter.label().to_owned());
    view! {<button class="repo-select" on:click=move|_|a.show(Sheet::Repos)
        aria-label=move||format!("Select repository · {}",name())>
        <span>{name}</span>" ▾"
    </button>}
}

fn hidden_repos(a: App) -> impl IntoView {
    let notice = Memo::new(move |_| a.read(|s| a.repo_view(s).notice()));
    move || {
        notice.get().map(|hidden| {
            view! {<p class="hidden-repos" class:empty=hidden.none_active>{hidden.text}" · "
            <button class="link" on:click=move|_|a.repo.set(RepoFilter::All)>{hidden.action}</button></p>}
        })
    }
}

fn readiness(a: App) -> impl IntoView {
    let gaps = Memo::new(move |_| {
        a.read(|s| {
            s.setup.as_ref().map_or((0, false), |v| {
                let setup = fmt::ops::normalize_setup(Some(v), &s.issues);
                (setup.total, setup.required > 0)
            })
        })
    });
    let label = move || match gaps.get().0 {
        0 => "Setup".to_owned(),
        1 => "Setup · 1 gap".to_owned(),
        n => format!("Setup · {n} gaps"),
    };
    view! {<button on:click=move|_|a.show(Sheet::Setup) class:bad=move||gaps.get().1 aria-label=label title=label>
      {icon(Icon::Setup)}
      {move||(gaps.get().0>0).then(||gaps.get().0)}
    </button>}
}

fn scrolled(bar: TabBar) -> TabBar {
    document().document_element().map_or(bar, |page| {
        let furthest = page.scroll_height().saturating_sub(page.client_height());
        bar.scrolled(page.scroll_top().into(), furthest.into())
    })
}

fn navigation(a: App) -> impl IntoView {
    let bar = RwSignal::new(TabBar::default());
    listen(ev::scroll, move |_| {
        let next = scrolled(bar.get_untracked());
        if next != bar.get_untracked() {
            bar.set(next);
        }
    });
    let lanes = Memo::new(move |_| a.read(testing::lanes_count));
    let count = move || {
        let count = Some(lanes.get()).filter(|count| *count > 0)?;
        Some(view! {<span class="count" role="img" aria-label=testing::count_label(count)>{count}</span>})
    };
    let item = move |tab: Tab| {
        let glyph = match tab {
            Tab::Fleet => Icon::Fleet,
            Tab::Queue => Icon::Queue,
            Tab::Events => Icon::Events,
            Tab::Lanes => Icon::Lanes,
        };
        pressed(
            (icon(glyph), tab.title(), (tab == Tab::Lanes).then_some(count)),
            move || a.tab.get() == tab,
            move || a.navigate(tab),
        )
    };
    view! {<header class:under=move||bar.get().under_title>
        <h1>{move||a.tab.get().title()}</h1>
        <nav class="tabs" class:small=move||bar.get().small aria-label="Primary">{Tab::ALL.into_iter().map(item).collect_view()}</nav>
        <div class="tools">
            <button class="live" aria-label="Fleet status" title="Fleet status, limits and quotas" class:good=move||a.recent() on:click=move|_|a.show(Sheet::Limits)>{move||if a.recent(){"● Live"}else if a.board.with(|b|b.stale){"● Stale"}else{"● Connecting"}}</button>
            {move||{let n=a.board.with(|b|b.open_asks().len()); (n>0).then(||view!{
                <button class="need" aria-label=format!("{n} needs you") on:click=move|_|a.show(Sheet::Requests)>{icon(Icon::Alert)}{n}<span class="wide">"needs you"</span></button>
            })}}
            <button on:click=move|_|a.refresh() aria-label="Refresh" title="Refresh" disabled=move||a.refreshing.get()>{icon(Icon::Refresh)}</button>
            {readiness(a)}<button aria-label="Settings" title="Settings" on:click=move|_|a.show(Sheet::Settings)>{icon(Icon::Settings)}</button>
        </div>
    </header>}
}

pub fn app() -> impl IntoView {
    let a = AppState::new();
    start_live(a);
    build::listen(a);
    Effect::new(move |_| {
        let theme = a.appearance.get();
        save("scheme", &theme);
        if let Some(root) = document().document_element() {
            drop(root.set_attribute("data-theme", &theme));
        }
    });
    view! {
        {navigation(a)}
        <main>
        {move||a.board.with(|b|b.last_error.clone()).map(|msg|view!{<div role="alert">{msg}" "<button on:click=move|_|a.refresh()>"Retry"</button></div>})}
        {move||a.new_build.get().then(||view!{<button on:click=move|_|drop(window().location().reload())>"Update available · Reload"</button>})}

        {move||(a.tab.get()!=Tab::Fleet&&a.board.with(|b|b.snapshot.status.is_none()&&b.last_error.is_none())).then(||empty("Loading fleet…"))}
        {move||matches!(a.tab.get(),Tab::Events|Tab::Lanes).then(||view!{
            <div class="searchbar">{filters(a)}{search(a,if a.tab.get()==Tab::Lanes{"Filter lanes, models or repos"}else{"Search events, actors or payloads"})}
                {(a.tab.get()==Tab::Lanes).then(||view!{<button on:click=move|_|ops::drive(a)>"Drive now"</button>})}
            </div>
            {hidden_repos(a)}
        })}
        {move||match a.tab.get(){Tab::Fleet=>fleet_page::page(a).into_any(),Tab::Queue=>queue::page(a).into_any(),Tab::Events=>events::page(a).into_any(),Tab::Lanes=>lanes::page(a).into_any()}}
        </main>
        {sheets::container(a)}
        {asks::gallery(a)}
        {toast(a)}
    }
}

use drover_client::icons::{self, Icon};
fn icon(key: Icon) -> impl IntoView {
    view! {<svg class="icon" width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d=icons::named(key)/></svg>}
}

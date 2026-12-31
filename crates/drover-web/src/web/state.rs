use super::shell::{focus_search, normalize_jobs_route};
use super::{
    BTreeMap, BoardSnapshot, ClientError, ReducerAction, Tab, Tone, api, build, confirm, events, fleet, fmt, hash,
    load, now, pets, pets_page, pref, save, spawn_local,
};
use crate::preferences::{hours, scheme};
use drover_client::{BoardState, ConnectionState};
use drover_presentation::repos::{RepoFilter, RepoView};
use drover_presentation::toast::{ToastCause, ToastSlot};
use leptos::prelude::*;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sheet {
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
pub(super) struct AppState {
    pub(super) snoozed: RwSignal<BTreeMap<String, i64>>,
    pub(super) snooze_minutes: RwSignal<u32>,
    pub(super) appearance: RwSignal<String>,
    pub(super) gallery: RwSignal<Option<(Vec<String>, usize)>>,
    pub(super) older: RwSignal<events::OlderEvents>,
    pub(super) pets: pets::Gallery,
    pub(super) shown: RwSignal<Option<pets_page::Shown>>,
    pub(super) jobs: RwSignal<HashSet<String>>,
    pub(super) submitting: RwSignal<usize>,
    pub(super) dirty: RwSignal<bool>,
    pub(super) jobs_query: RwSignal<String>,
    pub(super) queued_only: RwSignal<bool>,
    pub(super) epics: RwSignal<bool>,
    pub(super) new_build: RwSignal<bool>,
    pub(super) build_ids: RwSignal<[Option<String>; 3]>,
    pub(super) drafts: RwSignal<BTreeMap<String, String>>,
    pub(super) board: RwSignal<BoardState>,
    pub(super) tab: RwSignal<Tab>,
    pub(super) repo: RwSignal<RepoFilter>,
    pub(super) query: RwSignal<String>,
    pub(super) sheets: RwSignal<Vec<Sheet>>,
    pub(super) notice: RwSignal<ToastSlot>,
    pub(super) error: RwSignal<String>,
    pub(super) refreshing: RwSignal<bool>,
    pub(super) pending: RwSignal<bool>,
    pub(super) request: RwSignal<bool>,
    pub(super) fresh_at: RwSignal<i64>,
    pub(super) clock: RwSignal<i64>,
    pub(super) hours: RwSignal<u64>,
    pub(super) session: RwSignal<u64>,
}
pub(super) type App = &'static AppState;
impl AppState {
    pub(super) fn new() -> App {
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
    pub(super) fn read<T>(&self, f: impl FnOnce(&BoardSnapshot) -> T) -> T {
        self.board.with(|state| f(&state.snapshot))
    }
    pub(super) fn read_untracked<T>(&self, f: impl FnOnce(&BoardSnapshot) -> T) -> T {
        self.board.with_untracked(|state| f(&state.snapshot))
    }
    pub(super) fn repo_view(&self, s: &BoardSnapshot) -> RepoView {
        self.repo.with(|filter| filter.view(s))
    }
    pub(super) fn selected_repo(&self) -> String {
        self.repo.with_untracked(|v| v.repo().unwrap_or_default().to_owned())
    }
    fn generation(&self) -> u64 {
        self.board.with_untracked(|b| b.events_history_gen)
    }
    pub(super) fn recent(&self) -> bool {
        let live = |b: &BoardState| b.connection == ConnectionState::Live && !b.stale && b.last_error.is_none();
        self.clock.get().saturating_sub(self.fresh_at.get()) <= fleet::STALE_SECONDS && self.board.with(live)
    }
    pub(super) fn can_leave(&'static self) -> bool {
        if self.sheets.with_untracked(Vec::is_empty) {
            return true;
        }
        if self.request.get_untracked() || self.submitting.get_untracked() != 0 {
            self.message("Waiting for the current action to finish", Tone::Muted);
            return false;
        }
        !self.dirty.get_untracked() || confirm("Discard unsaved changes?")
    }
    pub(super) fn dismiss(&'static self) {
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
    pub(super) fn back(&'static self) {
        self.turn(|open| drop(open.pop()));
    }
    fn close(&'static self) {
        self.turn(Vec::clear);
    }
    pub(super) fn open_jobs(&'static self) {
        if self.tab.get_untracked() != Tab::Queue {
            self.navigate(Tab::Queue);
        }
        if self.tab.get_untracked() == Tab::Queue {
            self.show(Sheet::Jobs);
        }
    }
    pub(super) fn show(&'static self, sheet: Sheet) {
        if self.sheets.with_untracked(|open| open.last() == Some(&sheet)) || !self.can_leave() {
            return;
        }
        if sheet == Sheet::Jobs {
            self.jobs_query.set(String::new());
        }
        self.turn(|open| open.push(sheet));
    }
    pub(super) fn message(&'static self, text: &str, tone: Tone) {
        self.show_toast(text, tone, ToastCause::Notice);
    }
    pub(super) fn read_failed(&'static self, error: &ClientError) {
        self.show_toast(&error.to_string(), Tone::Bad, ToastCause::BoardRead);
    }
    fn show_toast(&'static self, text: &str, tone: Tone, cause: ToastCause) {
        let shown = self.notice.try_update(|slot| slot.show(text, tone, cause));
        if let Some(id) = shown {
            let expire = move || self.edit_toast(|slot| slot.expire(id));
            set_timeout(expire, fmt::toast::toast_timeout(tone));
        }
    }
    pub(super) fn edit_toast(&self, edit: impl FnOnce(&mut ToastSlot) -> bool) {
        self.notice.try_maybe_update(|slot| (edit(slot), ()));
    }
    pub(super) fn action<F, T>(&'static self, future: F, caption: &'static str, close: bool)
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
    pub(super) fn run<F, T>(&'static self, future: F, done: impl FnOnce(T) + 'static)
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
    pub(super) fn navigate(&'static self, tab: Tab) {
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
    pub(super) fn filter(&'static self) {
        if self.tab.get_untracked() == Tab::Fleet {
            self.navigate(Tab::Queue);
            request_animation_frame(focus_search);
        } else {
            focus_search();
        }
    }
    pub(super) fn reduce(&self, action: ReducerAction) {
        self.board.update(|b| {
            b.reduce(action);
        });
    }
    pub(super) fn connection(&self, next: ConnectionState) {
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
    pub(super) fn refresh(&'static self) {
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
    pub(super) fn select_repo(&'static self, filter: RepoFilter) {
        if self.can_leave() {
            self.repo.set(filter);
            self.query.set(String::new());
            self.close();
        }
    }
    pub(super) fn switch_image(&self, direction: isize) {
        self.gallery.update(|g| {
            if let Some((images, index)) = g
                && !images.is_empty()
            {
                *index = (*index + images.len()).saturating_add_signed(direction) % images.len();
            }
        });
    }
}

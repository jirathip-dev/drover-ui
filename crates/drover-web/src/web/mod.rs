use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use drover_client::icons::{self, Icon};
use drover_client::{BoardSnapshot, ClientError, ReducerAction};
use drover_presentation::forge::ForgeItem;
use drover_presentation::machines::{self, Badge};
use drover_presentation::{self as fmt, Tone, board as model, fleet};
use leptos::{ev, prelude::*, task::spawn_local};

use crate::preferences::Tab;
use page::{api, clipboard, confirm, every, forge_url, hash, html, listen, load, now, pref, save, writing};
use parts::{
    activity, badge, captioned, contains, empty, filter, icon, link, opens, pressed, pull_tag, rhythm, rows_or,
    section, selected, short_sha, soft, state_end, state_word, tone,
};
use shell::{filters, hidden_repos, navigation, search, start_live, toast};
use state::{App, AppState, Sheet};

mod alerts;
mod asks;
mod backlog;
mod build;
mod events;
mod fleet_page;
mod issue;
mod lanes;
mod ops;
mod page;
mod parts;
mod pets;
mod pets_page;
mod queue;
mod repos;
mod rich;
mod settings;
mod sheets;
mod shell;
mod state;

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

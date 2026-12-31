use super::{App, Icon, Sheet, Tab, ev, every, fmt, hash, html, icon, listen, now, pressed, writing};
use drover_client::{ConnectionState, LiveStream};
use drover_presentation::look::TabBar;
use drover_presentation::repos::RepoFilter;
use drover_presentation::testing;
use drover_presentation::toast::ToastSlot;
use leptos::prelude::*;

pub(super) fn toast(a: App) -> impl IntoView {
    let text = move || a.notice.with(|slot| slot.current().map(|toast| toast.text.clone()));
    move || {
        text().map(|text| {
            view! {<div class="toast"><span role="status">{text}</span>
            <button aria-label="Dismiss notice" on:click=move|_|a.edit_toast(ToastSlot::dismiss)>"×"</button></div>}
        })
    }
}
pub(super) fn start_live(a: App) {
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
pub(super) fn normalize_jobs_route() {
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
pub(super) fn focus_search() {
    drop(html(document().get_element_by_id("search")).map(|el| el.focus()));
}
pub(super) fn search(a: App, hint: &'static str) -> impl IntoView {
    view! {<input id="search" type="search" placeholder=hint aria-label="Search" prop:value=move||a.query.get() on:input=move|e|a.query.set(event_target_value(&e))/>}
}
pub(super) fn filters(a: App) -> impl IntoView {
    let name = move || a.repo.with(|filter| filter.label().to_owned());
    view! {<button class="repo-select" on:click=move|_|a.show(Sheet::Repos)
        aria-label=move||format!("Select repository · {}",name())>
        <span>{name}</span>" ▾"
    </button>}
}
pub(super) fn hidden_repos(a: App) -> impl IntoView {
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
pub(super) fn navigation(a: App) -> impl IntoView {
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

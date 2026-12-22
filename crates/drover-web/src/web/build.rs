use super::{App, Duration, spawn_local, writing};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{RequestCache, RequestInit, Response};

async fn fingerprint() -> Option<String> {
    let init = RequestInit::new();
    init.set_cache(RequestCache::NoStore);
    let response = JsFuture::from(window().fetch_with_str_and_init("/build-id.txt", &init))
        .await
        .ok()?
        .dyn_into::<Response>()
        .ok()?;
    if !response.ok() {
        return None;
    }
    let id = JsFuture::from(response.text().ok()?)
        .await
        .ok()?
        .as_string()?
        .trim()
        .to_owned();
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}
fn update(a: App, id: &str) {
    let Some(store) = window().session_storage().ok().flatten() else {
        return;
    };
    let key = format!("drover.reloads:{id}");
    let attempts = store
        .get_item(&key)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or_default();
    if attempts < 3
        && !writing()
        && a.sheet.with_untracked(Option::is_none)
        && a.options().gallery.with_untracked(Option::is_none)
        && a.options()
            .drafts
            .with_untracked(|items| items.values().all(String::is_empty))
        && !a.request.get_untracked()
        && a.options().submitting.get_untracked() == 0
        && store.set_item(&key, &(attempts + 1).to_string()).is_ok()
    {
        drop(window().location().reload());
    }
}
pub(super) fn observe(a: App, channel: usize, marker: Option<&str>) {
    let Some(id) = marker.map(str::trim).filter(|id| !id.is_empty() && id.len() <= 128) else {
        return;
    };
    let ids = a.options().build_ids;
    let known = ids.with_untracked(|values| values.get(channel).cloned().flatten());
    match known {
        Some(previous) if previous != id && !a.options().new_build.get_untracked() => {
            a.options().new_build.set(true);
            update(a, id);
        }
        None => ids.update(|v| {
            if let Some(slot) = v.get_mut(channel) {
                *slot = Some(id.to_owned());
            }
        }),
        _ => {}
    }
}

pub(super) fn listen(a: App) {
    let secs = super::load("uiProbeSecs").parse::<u64>().unwrap_or(300).min(86400);
    if secs == 0 {
        return;
    }
    let check = move || {
        if document().hidden() {
            return;
        }
        spawn_local(async move {
            if let Some(id) = fingerprint().await
                && !a.board.is_disposed()
            {
                observe(a, 2, Some(&id));
            }
        });
    };
    check();
    let timer = set_interval_with_handle(check, Duration::from_secs(secs)).ok();
    on_cleanup(move || {
        if let Some(t) = timer {
            t.clear();
        }
    });
}

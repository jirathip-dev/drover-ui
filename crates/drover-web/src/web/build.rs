use super::{App, every, spawn_local, writing};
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
    let saved = store.get_item(&key).ok().flatten();
    let attempts = saved.and_then(|v| v.parse::<u8>().ok()).unwrap_or_default();
    if attempts < 3
        && !writing()
        && a.sheets.with_untracked(Vec::is_empty)
        && a.gallery.with_untracked(Option::is_none)
        && a.drafts.with_untracked(|items| items.values().all(String::is_empty))
        && !a.request.get_untracked()
        && a.submitting.get_untracked() == 0
        && store.set_item(&key, &(attempts + 1).to_string()).is_ok()
    {
        drop(window().location().reload());
    }
}
pub(super) fn observe(a: App, channel: usize, marker: Option<&str>) {
    let Some(id) = marker.map(str::trim).filter(|id| !id.is_empty() && id.len() <= 128) else {
        return;
    };
    let changed = a.build_ids.try_update(|ids| {
        let slot = ids.get_mut(channel)?;
        Some(slot.get_or_insert_with(|| id.to_owned()) != id)
    });
    if changed.flatten().unwrap_or_default() && !a.new_build.get_untracked() {
        a.new_build.set(true);
        update(a, id);
    }
}

pub(super) fn listen(a: App) {
    let secs = super::load("uiProbeSecs").parse::<u64>().unwrap_or(300).min(86400);
    if secs == 0 {
        return;
    }
    let check = move || {
        spawn_local(async move {
            if let Some(id) = fingerprint().await {
                observe(a, 2, Some(&id));
            }
        });
    };
    if !document().hidden() {
        check();
    }
    every(secs, check);
}

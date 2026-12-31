use super::{App, BoardSnapshot, Duration, ForgeItem, Tone, spawn_local};
use drover_client::DroverClient;
use drover_presentation::forge;
use leptos::{ev, leptos_dom::helpers::IntervalHandle, prelude::*};
use wasm_bindgen::JsCast;

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}
pub(super) fn load(key: &str) -> String {
    storage()
        .and_then(|s| s.get_item(&format!("drover.{key}")).ok().flatten())
        .unwrap_or_default()
}
pub(super) fn save(key: &str, value: &str) {
    if let Some(s) = storage() {
        drop(s.set_item(&format!("drover.{key}"), value));
    }
}
pub(super) fn forge_url(s: &BoardSnapshot, kind: ForgeItem, repo: &str, n: u64, url: Option<&str>) -> String {
    let host = window().location().hostname().unwrap_or_default();
    forge::board_item_url(s, kind, repo, n, url, &load("anvilUi"), &host)
}
pub(super) fn now() -> i64 {
    let seconds = js_sys::Date::now().div_euclid(1000.0);
    seconds.to_string().parse().unwrap_or_default()
}
pub(super) fn hash() -> String {
    window().location().hash().unwrap_or_default()
}
pub(super) fn confirm(question: &str) -> bool {
    window().confirm_with_message(question).unwrap_or_default()
}
pub(super) fn html(element: Option<web_sys::Element>) -> Option<web_sys::HtmlElement> {
    element?.dyn_into().ok()
}
pub(super) fn writing() -> bool {
    document().active_element().is_some_and(|e| {
        e.closest("input,textarea,select,[contenteditable]")
            .is_ok_and(|field| field.is_some())
    })
}
pub(super) fn every(secs: u64, tick: impl Fn() + 'static) {
    let visible = move || {
        if !document().hidden() {
            tick();
        }
    };
    let timer = set_interval_with_handle(visible, Duration::from_secs(secs)).ok();
    on_cleanup(move || timer.iter().for_each(IntervalHandle::clear));
}
pub(super) fn listen<E: ev::EventDescriptor + 'static>(event: E, act: impl Fn(E::EventType) + 'static)
where
    E::EventType: JsCast,
{
    let listener = window_event_listener(event, act);
    on_cleanup(move || listener.remove());
}
pub(super) fn pref(key: &'static str, default: bool) -> RwSignal<bool> {
    let value = RwSignal::new(match load(key).as_str() {
        "1" => true,
        "0" => false,
        _ => default,
    });
    Effect::new(move |_| save(key, if value.get() { "1" } else { "0" }));
    value
}
pub(super) fn clipboard(a: App, text: &str) {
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
pub(super) fn api() -> DroverClient {
    DroverClient::default()
}

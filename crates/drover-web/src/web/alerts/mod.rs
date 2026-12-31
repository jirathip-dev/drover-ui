use super::{App, Duration, Tone, api, empty, spawn_local};
use js_sys::{Promise, Reflect, Uint8Array};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Notification, NotificationPermission, PushManager, PushSubscription, PushSubscriptionOptionsInit,
    ServiceWorkerRegistration,
};

type Result<T> = std::result::Result<T, &'static str>;
const DENIED: &str = "Notifications blocked. Enable alerts in browser settings.";
const INVALID: &str = "Push notifications unavailable on this browser";
fn supported() -> bool {
    let win = window();
    ["PushManager", "Notification"]
        .iter()
        .all(|k| Reflect::has(&win, &JsValue::from_str(k)).unwrap_or_default())
        && Reflect::has(&win.navigator(), &JsValue::from_str("serviceWorker")).unwrap_or_default()
}
async fn wait(promise: Promise) -> Result<JsValue> {
    let mut timer = None;
    let timeout = Promise::new(&mut |_, reject| {
        let expire = move || drop(reject.call1(&JsValue::NULL, &"timeout".into()));
        timer = set_timeout_with_handle(expire, Duration::from_secs(6)).ok();
    });
    let result = JsFuture::from(Promise::race(&js_sys::Array::of2(&promise, &timeout))).await;
    if let Some(handle) = timer {
        handle.clear();
    }
    result.map_err(|v| {
        if v.as_string().as_deref() == Some("timeout") {
            "Push request timed out"
        } else {
            "Push request failed"
        }
    })
}
async fn subscription(manager: &PushManager) -> Result<Option<PushSubscription>> {
    let raw = wait(manager.get_subscription().map_err(|_| INVALID)?).await?;
    Ok(raw.is_truthy().then(|| raw.unchecked_into()))
}
async fn current() -> Result<Option<PushSubscription>> {
    let workers = window().navigator().service_worker();
    let registration = wait(workers.get_registration_with_document_url("/")).await?;
    if !registration.is_truthy() {
        return Ok(None);
    }
    let r: ServiceWorkerRegistration = registration.unchecked_into();
    subscription(&r.push_manager().map_err(|_| INVALID)?).await
}
fn device_label() -> &'static str {
    let agent = window().navigator().user_agent().unwrap_or_default();
    ["iPhone", "iPad", "Android", "Mac", "Windows", "Linux"]
        .into_iter()
        .find(|name| agent.contains(name))
        .unwrap_or("browser")
}
async fn remove(sub: &PushSubscription) -> Result<()> {
    let removed = wait(sub.unsubscribe().map_err(|_| INVALID)?).await?;
    (removed.as_bool() == Some(true))
        .then_some(())
        .ok_or("Unable to remove this subscription")
}
fn bytes(key: &str) -> Result<Uint8Array> {
    let base = key.replace('-', "+").replace('_', "/");
    let binary = window().atob(&base).map_err(|_| "Invalid push key")?;
    let data: Vec<_> = binary.chars().filter_map(|v| u8::try_from(v).ok()).collect();
    Ok(Uint8Array::from(data.as_slice()))
}
fn delivering(status: &serde_json::Value) -> bool {
    status.get("enabled").and_then(serde_json::Value::as_bool) == Some(true)
}
async fn save_subscription(sub: &PushSubscription) -> Result<bool> {
    let serialized = js_sys::JSON::stringify(sub)
        .map_err(|_| INVALID)?
        .as_string()
        .ok_or(INVALID)?;
    let mut data: serde_json::Value = serde_json::from_str(&serialized).map_err(|_| INVALID)?;
    let obj = data.as_object_mut().ok_or(INVALID)?;
    obj.insert("actor".to_owned(), "ui".into());
    obj.insert("label".to_owned(), device_label().into());
    let status = api()
        .push_subscription(&data, false)
        .await
        .map_err(|_| "Could not save subscription")?;
    Ok(delivering(&status))
}
async fn enable(permission: Option<Promise>) -> Result<bool> {
    if let Some(p) = permission
        && JsFuture::from(p).await.ok().and_then(|v| v.as_string()).as_deref() != Some("granted")
    {
        return Err(DENIED);
    }
    let workers = window().navigator().service_worker();
    wait(workers.register("/sw.js")).await?;
    let ready: ServiceWorkerRegistration = wait(workers.ready().map_err(|_| INVALID)?).await?.unchecked_into();
    let manager = ready.push_manager().map_err(|_| INVALID)?;
    let key = api().push_key().await.map_err(|_| "Cannot load server push key")?;
    let options = PushSubscriptionOptionsInit::new();
    options.set_user_visible_only(true);
    let raw = key
        .get("key")
        .and_then(serde_json::Value::as_str)
        .filter(|k| !k.is_empty())
        .ok_or("Server push key missing")?;
    options.set_application_server_key_opt_u8_array(Some(&bytes(raw)?));
    let existing = subscription(&manager).await?;
    let sub: PushSubscription = wait(manager.subscribe_with_options(&options).map_err(|_| INVALID)?)
        .await?
        .unchecked_into();
    let result = save_subscription(&sub).await;
    if result.is_err() && existing.is_none() {
        let _rollback = remove(&sub).await;
    }
    result
}
async fn disable() -> Result<()> {
    if let Some(sub) = current().await? {
        let data = serde_json::json!({"endpoint":sub.endpoint(),"actor":"ui"});
        api()
            .push_subscription(&data, true)
            .await
            .map_err(|_| "Could not remove alerts on the server")?;
        remove(&sub).await?;
    }
    Ok(())
}
#[derive(Copy, Clone, PartialEq)]
enum State {
    Waiting,
    Off,
    On(bool),
    Error(&'static str),
}
fn probe(st: RwSignal<State>) {
    st.set(State::Waiting);
    spawn_local(async move {
        let current = current().await;
        let key = api().push_key().await;
        let enabled = key.as_ref().is_ok_and(delivering);
        let next = match current {
            Ok(Some(_)) => State::On(enabled),
            Ok(None) if key.is_ok() => State::Off,
            Ok(None) => State::Error("Alert server unavailable"),
            Err(msg) => State::Error(msg),
        };
        st.set(next);
    });
}
pub(super) fn control(a: App) -> AnyView {
    if !supported() {
        return empty("Push alerts require a supported browser or installed Home Screen app.");
    }
    let st = RwSignal::new(State::Waiting);
    probe(st);
    let toggle = move |_| {
        let on = match st.get_untracked() {
            State::Error(_) => {
                probe(st);
                return;
            }
            State::Waiting => return,
            State::On(_) => false,
            State::Off => true,
        };
        let mut permission = None;
        if on && Notification::permission() != NotificationPermission::Granted {
            let Ok(request) = Notification::request_permission() else {
                st.set(State::Error(DENIED));
                return;
            };
            permission = Some(request);
        }
        st.set(State::Waiting);
        spawn_local(async move {
            let result = if on {
                enable(permission).await.map(State::On)
            } else {
                disable().await.map(|()| State::Off)
            };
            if let Err(msg) = result {
                a.message(msg, Tone::Bad);
            }
            st.set(result.unwrap_or_else(State::Error));
        });
    };
    view!{<div class="between"><span>{move||match st.get(){
        State::Waiting=>"Checking notifications…",State::On(true)=>"Alerts on",State::On(false)=>"Saved · server delivery off",
        State::Off=>"Alerts off",State::Error(e)=>e,
    }}</span><button disabled=move||st.get()==State::Waiting on:click=toggle>{move||match st.get(){
        State::On(_)=>"Disable alerts",State::Off=>"Enable alerts",State::Waiting=>"Please wait",State::Error(_)=>"Retry",
    }}</button></div>}.into_any()
}

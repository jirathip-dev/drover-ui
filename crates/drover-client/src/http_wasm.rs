use js_sys::{Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, EventSource, ReadableStreamDefaultReader, RequestCache, RequestInit, RequestMode, RequestRedirect,
    Response, UrlSearchParams, Window,
};

use super::{API_PREFIX, ClientError, DEFAULT_TIMEOUT_SECS, MAX_BODY, extract_error_message};

/// Browser requests always go to the current Drover origin.
#[derive(Debug, Default, Clone)]
pub struct DroverClient {
    build: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    pub(super) closed_epics: super::ClosedEpics,
}

pub(super) struct Method(&'static str);
impl Method {
    pub(super) const GET: Self = Self("GET");
    pub(super) const POST: Self = Self("POST");
    pub(super) const DELETE: Self = Self("DELETE");
}

fn network(value: &JsValue) -> ClientError {
    let message = Reflect::get(value, &"message".into())
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| "Drover is unreachable".into());
    ClientError::Network {
        message,
        offline: false,
    }
}

struct Deadline {
    window: Window,
    abort: AbortController,
    handle: i32,
    _alarm: Closure<dyn FnMut()>,
}

impl Deadline {
    fn start() -> Result<Self, ClientError> {
        let window = web_sys::window().ok_or_else(|| ClientError::Local {
            message: "No browser window".into(),
        })?;
        let abort = AbortController::new().map_err(|e| network(&e))?;
        let ctl = abort.clone();
        let alarm = Closure::once(move || ctl.abort());
        let handle = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                alarm.as_ref().unchecked_ref(),
                i32::try_from(DEFAULT_TIMEOUT_SECS * 1000).unwrap_or(60000),
            )
            .map_err(|e| network(&e))?;
        Ok(Self {
            window,
            abort,
            handle,
            _alarm: alarm,
        })
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.handle);
        self.abort.abort();
    }
}

async fn read_body(response: &Response) -> Result<Vec<u8>, ClientError> {
    let Some(stream) = response.body() else {
        return Ok(Vec::new());
    };
    let reader: ReadableStreamDefaultReader = stream
        .get_reader()
        .dyn_into()
        .map_err(Into::into)
        .map_err(|e| network(&e))?;
    let mut bytes = Vec::new();
    loop {
        let result = JsFuture::from(reader.read()).await.map_err(|e| network(&e))?;
        if Reflect::get(&result, &"done".into())
            .map_err(|e| network(&e))?
            .is_truthy()
        {
            break;
        }
        let chunk = Uint8Array::new(&Reflect::get(&result, &"value".into()).map_err(|e| network(&e))?);
        let len = usize::try_from(chunk.length()).unwrap_or(usize::MAX);
        if bytes.len().saturating_add(len) > MAX_BODY {
            return Err(if response.ok() {
                ClientError::Decode {
                    message: format!("response exceeds {MAX_BODY} bytes"),
                }
            } else {
                ClientError::Http {
                    status: response.status(),
                    message: extract_error_message(&bytes),
                }
            });
        }
        bytes.extend_from_slice(&chunk.to_vec());
    }
    Ok(bytes)
}

impl DroverClient {
    /// Server build marker reported by this client's successful responses.
    #[must_use]
    pub fn build_header(&self) -> Option<String> {
        self.build.borrow().clone()
    }

    pub(super) async fn send_bytes(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, ClientError> {
        let mut url = format!("{API_PREFIX}{path}");
        if !query.is_empty() {
            let params = UrlSearchParams::new().map_err(|e| network(&e))?;
            for (key, value) in query {
                params.append(key, value);
            }
            url.push('?');
            url.push_str(&String::from(params.to_string()));
        }
        let deadline = Deadline::start()?;
        let init = RequestInit::new();
        init.set_mode(RequestMode::SameOrigin);
        init.set_redirect(RequestRedirect::Error);
        init.set_cache(RequestCache::NoStore);
        init.set_method(method.0);
        init.set_signal(Some(&deadline.abort.signal()));
        if let Some(payload) = body {
            let headers = web_sys::Headers::new().map_err(|e| network(&e))?;
            headers
                .set("Content-Type", "application/json")
                .map_err(|e| network(&e))?;
            init.set_headers_headers(&headers);
            init.set_body(&Uint8Array::from(payload.as_slice()).into());
        }
        let response: Response = JsFuture::from(deadline.window.fetch_with_str_and_init(&url, &init))
            .await
            .map_err(|e| network(&e))?
            .dyn_into()
            .map_err(|e| network(&e))?;
        let bytes = read_body(&response).await?;
        if !response.ok() {
            return Err(ClientError::Http {
                status: response.status(),
                message: extract_error_message(&bytes),
            });
        }
        if let Ok(Some(id)) = response.headers().get("x-build") {
            *self.build.borrow_mut() = Some(id);
        }
        Ok(bytes)
    }
}

/// The browser handles SSE retries. Keep callback ownership scoped to the mounted board.
pub struct LiveStream {
    source: EventSource,
    _open: Closure<dyn FnMut()>,
    _failed: Closure<dyn FnMut()>,
    update: Closure<dyn FnMut()>,
}

impl LiveStream {
    /// Listen to the server's named update events, fetching a fresh snapshot on reconnect.
    pub fn listen(
        on_open: impl FnMut() + 'static,
        on_error: impl FnMut() + 'static,
        on_update: impl FnMut() + 'static,
    ) -> Result<Self, ClientError> {
        let source = EventSource::new("/api/v1/stream").map_err(|e| network(&e))?;
        let open = Closure::<dyn FnMut()>::new(on_open);
        let failed = Closure::<dyn FnMut()>::new(on_error);
        let update = Closure::<dyn FnMut()>::new(on_update);
        source
            .add_event_listener_with_callback("update", update.as_ref().unchecked_ref())
            .map_err(|e| network(&e))?;
        source.set_onopen(Some(open.as_ref().unchecked_ref()));
        source.set_onerror(Some(failed.as_ref().unchecked_ref()));
        Ok(Self {
            source,
            _open: open,
            _failed: failed,
            update,
        })
    }
}
impl Drop for LiveStream {
    fn drop(&mut self) {
        self.source.set_onopen(None);
        self.source.set_onerror(None);
        let _removed = self
            .source
            .remove_event_listener_with_callback("update", self.update.as_ref().unchecked_ref());
        self.source.close();
    }
}

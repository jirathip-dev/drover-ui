#[cfg(any(target_arch = "wasm32", test))]
mod builds;
#[cfg(any(target_arch = "wasm32", test))]
mod preferences;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod web_props;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    use leptos::prelude::*;
    use wasm_bindgen::JsCast;
    if let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("app"))
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        root.set_text_content(None);
        mount_to(root, web::app).forget();
    }
}

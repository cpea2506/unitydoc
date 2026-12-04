//! Small helpers for talking to the page and to rustdoc's own script (`main.js`).

use js_sys::{Function, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Event, EventTarget, Window};

pub fn window() -> Window {
    web_sys::window().expect("code that runs in a browser page has a window")
}

pub fn document() -> Document {
    window().document().expect("a browser page has a document")
}

/// `object[key]`, or `undefined` when there is no such property.
pub fn get(object: &JsValue, key: &str) -> JsValue {
    Reflect::get(object, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

/// Call `object.method()`. `None` when there is no such method or it throws.
pub fn call(object: &JsValue, method: &str) -> Option<JsValue> {
    get(object, method).dyn_into::<Function>().ok()?.call0(object).ok()
}

/// The value as JSON text. Moving the text across once is much cheaper than reading a large
/// object one property at a time from WebAssembly.
pub fn to_json(value: &JsValue) -> Option<String> {
    js_sys::JSON::stringify(value).ok()?.as_string()
}

/// Run `action` once, after `milliseconds`. Returns the handle for `cancel_timeout`.
pub fn after(milliseconds: i32, action: impl FnOnce() + 'static) -> i32 {
    let callback = Closure::once_into_js(action);

    window()
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.unchecked_ref(),
            milliseconds,
        )
        .unwrap_or(0)
}

pub fn cancel_timeout(handle: i32) {
    window().clear_timeout_with_handle(handle);
}

/// Call `handler` for every `event` on `target`, for as long as the page lives.
pub fn listen(target: &EventTarget, event: &str, handler: impl FnMut(Event) + 'static) {
    let handler = Closure::<dyn FnMut(Event)>::new(handler);

    // The listener is meant to stay, so the closure is leaked on purpose.
    let _ = target.add_event_listener_with_callback(event, handler.as_ref().unchecked_ref());
    handler.forget();
}

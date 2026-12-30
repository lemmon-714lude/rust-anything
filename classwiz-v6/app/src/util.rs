//! Small helpers shared by the v6 app modules.

use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::*;

pub fn win_window() -> Window {
    web_sys::window().expect("window")
}

pub fn document() -> Document {
    win_window().document().expect("document")
}

pub fn by_id(id: &str) -> Option<Element> {
    document().get_element_by_id(id)
}

pub fn html_by_id(id: &str) -> Option<HtmlElement> {
    by_id(id).and_then(|e| e.dyn_into::<HtmlElement>().ok())
}

pub fn now_ms() -> f64 {
    match win_window().performance() {
        Some(p) => p.now(),
        None => js_sys::Date::now(),
    }
}

pub fn clamp(v: f64, a: f64, b: f64) -> f64 {
    if v < a {
        a
    } else if v > b {
        b
    } else {
        v
    }
}

pub fn get_prop(obj: &JsValue, key: &str) -> JsValue {
    Reflect::get(obj, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

pub fn set_prop(obj: &JsValue, key: &str, value: JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), &value);
}

/// `el.closest(selector)` as an optional element.
pub fn closest(el: &Element, selector: &str) -> Option<Element> {
    let f: Function = get_prop(el.as_ref(), "closest").dyn_into().ok()?;
    let found = f.call1(el.as_ref(), &JsValue::from_str(selector)).ok()?;
    if found.is_null() || found.is_undefined() {
        None
    } else {
        found.dyn_into::<Element>().ok()
    }
}

/// Sleep for `ms` milliseconds without blocking the page.
pub fn sleep(ms: i32) -> impl std::future::Future<Output = ()> {
    let promise = Promise::new(&mut |resolve, _reject| {
        let cb = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        });
        let _ = win_window().set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.unchecked_ref(),
            ms,
        );
    });
    async move {
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}

/// Yield to the event loop for one task.
pub fn next_task() -> impl std::future::Future<Output = ()> {
    let promise = Promise::resolve(&JsValue::UNDEFINED);
    async move {
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}

/// Run `f` once after `ms` milliseconds. Returns the timeout handle.
pub fn set_timeout_once(ms: i32, f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    win_window()
        .set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms)
        .unwrap_or(0)
}

pub fn clear_timeout(handle: i32) {
    win_window().clear_timeout_with_handle(handle);
}

/// `array.forEach` over a JS array-like value.
pub fn to_element_array(value: &JsValue) -> Vec<Element> {
    let len = get_prop(value, "length").as_f64().unwrap_or(0.0) as u32;
    let mut out = Vec::new();
    for i in 0..len {
        let item = get_prop(value, &i.to_string());
        if let Ok(el) = item.dyn_into::<Element>() {
            out.push(el);
        }
    }
    out
}


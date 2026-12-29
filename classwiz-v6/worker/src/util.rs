//! Small helpers: console, timers and a macrotask yield.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub fn log(s: &str) {
    web_sys::console::log_1(&JsValue::from_str(s));
}

pub fn warn(s: &str) {
    web_sys::console::warn_1(&JsValue::from_str(s));
}

pub fn error(s: &str) {
    web_sys::console::error_1(&JsValue::from_str(s));
}

fn global_fn(name: &str) -> Option<Function> {
    Reflect::get(&js_sys::global(), &JsValue::from_str(name))
        .ok()
        .and_then(|v| v.dyn_into::<Function>().ok())
}

/// One-shot timer using the worker global `setTimeout`.
pub fn set_timeout<F: FnOnce() + 'static>(f: F, ms: i32) {
    let cb = Closure::once_into_js(f);
    if let Some(st) = global_fn("setTimeout") {
        let _ = st.call2(&js_sys::global(), cb.unchecked_ref(), &JsValue::from_f64(ms as f64));
    }
}

/// Sleep for `ms` milliseconds.
pub fn sleep(ms: i32) -> impl Future<Output = ()> {
    let p = Promise::new(&mut move |resolve, _reject| {
        let resolve = resolve.clone();
        set_timeout(
            move || {
                let _ = resolve.call0(&JsValue::UNDEFINED);
            },
            ms,
        );
    });
    async move {
        let _ = wasm_bindgen_futures::JsFuture::from(p).await;
    }
}

// Macrotask yield with a dedicated MessageChannel, like the v4 worker's
// `__cwYield`: a posted message is handled after the queued worker messages,
// without the 4 ms timer clamp of nested setTimeout calls.
//
// Each running engine (one execute loop) owns its own yielder, so several
// engines in this worker never lose each other's wake-ups.

pub struct Yielder {
    port2: web_sys::MessagePort,
    waker: RefCell<Option<Waker>>,
}

impl Yielder {
    pub fn new() -> Rc<Yielder> {
        let mc = web_sys::MessageChannel::new().expect("MessageChannel");
        let port1 = mc.port1();
        let port2 = mc.port2();
        let y = Rc::new(Yielder {
            port2: port2.clone(),
            waker: RefCell::new(None),
        });
        let y2 = y.clone();
        let on = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |_ev: web_sys::MessageEvent| {
            if let Some(waker) = y2.waker.borrow_mut().take() {
                waker.wake();
            }
        });
        port1.set_onmessage(Some(on.as_ref().unchecked_ref()));
        on.forget();
        let _ = port1.start();
        y
    }

    /// Yield to the worker event loop so queued messages (keys, frame
    /// requests) are handled before the execute loop continues.
    pub fn yield_now(self: &Rc<Self>) -> YieldFuture {
        YieldFuture {
            y: self.clone(),
            posted: false,
        }
    }
}

pub struct YieldFuture {
    y: Rc<Yielder>,
    posted: bool,
}

impl Future for YieldFuture {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.posted {
            return Poll::Ready(());
        }
        self.posted = true;
        *self.y.waker.borrow_mut() = Some(cx.waker().clone());
        // If the waker was already taken by a stale message, post again.
        let _ = self.y.port2.post_message(&JsValue::from_f64(0.0));
        Poll::Pending
    }
}

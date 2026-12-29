//! A small client for the Comlink message protocol.
//!
//! The v5 app talks to the unchanged v4 engine worker (`simworker`) without
//! loading Comlink's JavaScript: this module sends the same messages that
//! `Comlink.wrap(worker)` would send, and reads the same replies.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_channel::oneshot;
use js_sys::{Array, Object};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{MessageEvent, MessagePort, Worker};

use crate::util::{get_prop, set_prop};

type Pending = Rc<RefCell<HashMap<String, oneshot::Sender<JsValue>>>>;

const APPLY: u32 = 2;
const CONSTRUCT: u32 = 3;

const WIRE_RAW: u32 = 0;
const WIRE_HANDLER: u32 = 3;

fn next_id() -> String {
    thread_local! {
        static COUNTER: Cell<u64> = const { Cell::new(0) };
    }
    COUNTER.with(|c| {
        let v = c.get() + 1;
        c.set(v);
        format!("cw5-{:x}-{:x}", js_sys::Math::random().to_bits(), v)
    })
}

fn handle_reply(pending: &Pending, data: JsValue) {
    if !data.is_object() {
        return;
    }
    if let Some(id) = get_prop(&data, "id").as_string() {
        if let Some(tx) = pending.borrow_mut().remove(&id) {
            let _ = tx.send(data);
        }
    }
}

fn error_text(v: &JsValue) -> String {
    if get_prop(v, "isError").as_bool() == Some(true) {
        let inner = get_prop(v, "value");
        let msg = get_prop(&inner, "message");
        if let Some(m) = msg.as_string() {
            return m;
        }
    }
    if let Some(s) = v.as_string() {
        return s;
    }
    format!("{v:?}")
}

fn decode_reply(data: &JsValue) -> Result<JsValue, String> {
    let typ = get_prop(data, "type").as_f64().unwrap_or(WIRE_RAW as f64) as u32;
    match typ {
        WIRE_RAW => Ok(get_prop(data, "value")),
        WIRE_HANDLER => {
            let name = get_prop(data, "name").as_string().unwrap_or_default();
            let value = get_prop(data, "value");
            match name.as_str() {
                "throw" => Err(error_text(&value)),
                "proxy" => Ok(value),
                other => Err(format!("unexpected Comlink handler `{other}`")),
            }
        }
        other => Err(format!("unexpected Comlink reply type {other}")),
    }
}

fn wire_argument(value: JsValue) -> JsValue {
    let w = Object::new();
    set_prop(w.as_ref(), "type", JsValue::from_f64(WIRE_RAW as f64));
    set_prop(w.as_ref(), "value", value);
    w.into()
}

/// A remote object reached over a MessagePort (the engine instance).
pub struct Remote {
    port: MessagePort,
    pending: Pending,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
}

impl Remote {
    fn new(port: MessagePort) -> Remote {
        let pending: Pending = Rc::new(RefCell::new(HashMap::new()));
        let p = pending.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
            handle_reply(&p, ev.data());
        });
        port.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        Remote {
            port,
            pending,
            _on_message: on_message,
        }
    }

    fn send(&self, typ: u32, path: &[&str], args: Vec<JsValue>) -> oneshot::Receiver<JsValue> {
        let id = next_id();
        let (tx, rx) = oneshot::channel();
        self.pending.borrow_mut().insert(id.clone(), tx);

        let msg = Object::new();
        set_prop(msg.as_ref(), "id", JsValue::from_str(&id));
        set_prop(msg.as_ref(), "type", JsValue::from_f64(typ as f64));
        let path_arr = Array::new();
        for p in path {
            path_arr.push(&JsValue::from_str(p));
        }
        set_prop(msg.as_ref(), "path", path_arr.into());
        if typ == APPLY {
            let list = Array::new();
            for a in args {
                list.push(&wire_argument(a));
            }
            set_prop(msg.as_ref(), "argumentList", list.into());
        }
        let _ = self.port.post_message(msg.as_ref());
        rx
    }

    /// Call a method of the remote object.
    pub async fn call(&self, path: &[&str], args: Vec<JsValue>) -> Result<JsValue, String> {
        match self.send(APPLY, path, args).await {
            Ok(data) => decode_reply(&data),
            Err(_) => Err("the engine closed its connection".to_string()),
        }
    }
}

/// Construct the worker's exposed class and wrap the object it returns.
///
/// `Comlink.expose(class { ... })` answers a `CONSTRUCT` message with a
/// transferred MessagePort that carries the instance's methods.
pub async fn construct_on_worker(worker: &Worker) -> Result<Remote, String> {
    let pending: Pending = Rc::new(RefCell::new(HashMap::new()));
    let p = pending.clone();
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
        handle_reply(&p, ev.data());
    });
    worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));

    let id = next_id();
    let (tx, rx) = oneshot::channel();
    pending.borrow_mut().insert(id.clone(), tx);

    let msg = Object::new();
    set_prop(msg.as_ref(), "id", JsValue::from_str(&id));
    set_prop(
        msg.as_ref(),
        "type",
        JsValue::from_f64(CONSTRUCT as f64),
    );
    let path_arr = Array::new();
    set_prop(msg.as_ref(), "path", path_arr.into());
    let list = Array::new();
    set_prop(msg.as_ref(), "argumentList", list.into());
    worker
        .post_message(msg.as_ref())
        .map_err(|e| format!("postMessage failed: {e:?}"))?;

    let data = match rx.await {
        Ok(d) => d,
        Err(_) => return Err("the worker closed during start-up".to_string()),
    };
    let typ = get_prop(&data, "type").as_f64().unwrap_or(WIRE_RAW as f64) as u32;
    if typ != WIRE_HANDLER {
        return Err("the worker returned no engine instance".to_string());
    }
    let name = get_prop(&data, "name").as_string().unwrap_or_default();
    if name != "proxy" {
        if name == "throw" {
            return Err(error_text(&get_prop(&data, "value")));
        }
        return Err(format!("unexpected Comlink handler `{name}`"));
    }
    let port: MessagePort = get_prop(&data, "value")
        .dyn_into::<MessagePort>()
        .map_err(|_| "the worker did not transfer its port".to_string())?;
    on_message.forget();
    Ok(Remote::new(port))
}


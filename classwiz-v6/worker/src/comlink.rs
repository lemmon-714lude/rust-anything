//! Comlink v4 server, in Rust.
//!
//! The v6 app (Rust, in the page) speaks the same Comlink wire protocol the
//! v4 worker did. This module implements the worker side:
//!  - on the worker global (`self`): CONSTRUCT (type 3) creates a new engine
//!    and returns a `proxy` handler carrying one port of a fresh MessageChannel;
//!  - on that port: GET (0), SET (1), APPLY (2), ENDPOINT (4), RELEASE (5);
//!  - replies are `{id, type: 0, value}` or a thrown error
//!    `{id, type: 3, name: "throw", value: {isError: true, value: {message, ...}}}`.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{MessageChannel, MessageEvent, MessagePort};

use crate::ft::{self, Sim};
use crate::util as u;

const WIRE_RAW: f64 = 0.0;
const WIRE_THROW: f64 = 3.0;

fn get(v: &JsValue, key: &str) -> JsValue {
    Reflect::get(v, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

fn set(o: &Object, key: &str, v: &JsValue) {
    let _ = Reflect::set(o, &JsValue::from_str(key), v);
}

fn global_fn(scope: &JsValue, name: &str) -> Option<Function> {
    Reflect::get(scope, &JsValue::from_str(name))
        .ok()
        .and_then(|v| v.dyn_into::<Function>().ok())
}

fn reply_ok(port: &MessagePort, id: &JsValue, value: &JsValue) {
    let msg = Object::new();
    set(&msg, "id", id);
    set(&msg, "type", &JsValue::from_f64(WIRE_RAW));
    set(&msg, "value", value);
    let _ = port.post_message(&msg.into());
}

fn reply_throw(port: &MessagePort, id: &JsValue, message: &str) {
    let inner = Object::new();
    set(&inner, "message", &JsValue::from_str(message));
    set(&inner, "name", &JsValue::from_str("Error"));
    set(&inner, "stack", &JsValue::from_str(message));
    let value = Object::new();
    set(&value, "isError", &JsValue::from_bool(true));
    set(&value, "value", &inner.into());
    let msg = Object::new();
    set(&msg, "id", id);
    set(&msg, "type", &JsValue::from_f64(WIRE_THROW));
    set(&msg, "name", &JsValue::from_str("throw"));
    set(&msg, "value", &value.into());
    let _ = port.post_message(&msg.into());
}

fn arg_i(args: &[JsValue], i: usize) -> i32 {
    args.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0) as i32
}

fn arg_s(args: &[JsValue], i: usize) -> String {
    args.get(i)
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

/// Dispatch one engine method call (synchronous part of the Comlink server).
fn dispatch(engine: &Rc<RefCell<Sim>>, method: &str, args: &[JsValue]) -> Result<JsValue, String> {
    let mut s = engine.borrow_mut();
    match method {
        "Init" => {
            let id = arg_s(args, 0);
            Ok(JsValue::from_f64(s.init(&id) as f64))
        }
        "GetFrame" => match s.get_frame() {
            None => Ok(JsValue::NULL),
            Some((p, sym)) => {
                let o = Object::new();
                let arr = Uint8Array::from(&p[..]);
                set(&o, "p", &arr.into());
                set(&o, "s", &JsValue::from_str(&sym));
                Ok(o.into())
            }
        },
        "ResetCalculator" => {
            s.reset_calculator();
            Ok(JsValue::UNDEFINED)
        }
        "Close" => {
            s.close();
            u::set_timeout(|| {
                let g = js_sys::global();
                if let Some(close) = global_fn(&g, "close") {
                    let _ = close.call0(&g);
                }
            }, 0);
            Ok(JsValue::UNDEFINED)
        }
        "Version" => Ok(JsValue::from_str("v1.1.6")),
        "LibVersion" => Ok(JsValue::from_str(&s.lib_version())),
        "RomVersion" => Ok(JsValue::from_str(&s.rom_version())),
        "SimulatorIsRunning" => Ok(JsValue::from_bool(s.simulator_running())),
        "SetKey" => {
            let ki = arg_i(args, 0);
            let ko = arg_i(args, 1);
            Ok(JsValue::from_f64(s.set_key(ki, ko) as f64))
        }
        "OnKey" => {
            s.on_key();
            Ok(JsValue::UNDEFINED)
        }
        "QR_Reset" => {
            s.set_key(4, 16);
            Ok(JsValue::UNDEFINED)
        }
        "SetHardwareKey" => {
            let name = arg_s(args, 0);
            let sep = arg_s(args, 1);
            Ok(JsValue::from_str(&s.set_hardware_key(&name, &sep)))
        }
        "GetDisplaySVG" => Ok(JsValue::from_str(&s.display_svg())),
        "GetSymbolState" => Ok(JsValue::from_str(&s.symbol_state())),
        "GetQRCode" => Ok(JsValue::from_str(&s.get_qr_code())),
        "LoadRAM" => {
            let a = arg_s(args, 0);
            let b = arg_s(args, 1);
            Ok(JsValue::from_f64(s.load_ram(&a, &b) as f64))
        }
        "SaveRAM" => {
            let name = arg_s(args, 0);
            Ok(JsValue::from_str(&s.save_ram(&name)))
        }
        "KeyLogStart" => {
            s.keylog_start();
            Ok(JsValue::UNDEFINED)
        }
        "KeyLogStop" => {
            s.keylog_stop();
            Ok(JsValue::UNDEFINED)
        }
        "KeyLogGetHtml" => Ok(JsValue::from_str(&s.keylog_html())),
        "KeyLogGetText" => Ok(JsValue::from_str(&s.keylog_text())),
        "TestReadDataMemory" | "TestWriteDataMemory" | "TestSetLogKey" => Ok(JsValue::from_f64(1.0)),
        "TestGetScreenSVG" | "TestGetScreenBMP" | "TestGetSymbolState" => Ok(JsValue::from_str("")),
        "TestSetFirefox" => Ok(JsValue::UNDEFINED),
        "TestGetKeyQueueLength" => Ok(JsValue::from_f64(-1.0)),
        other => Err(format!("Engine has no method `{other}`")),
    }
}

fn handle_port(engine: &Rc<RefCell<Sim>>, port: &MessagePort, data: JsValue) {
    if !data.is_object() {
        return;
    }
    let id = get(&data, "id");
    let typ = get(&data, "type").as_f64().unwrap_or(0.0) as u32;
    let path = get(&data, "path");
    match typ {
        2 => {
            // APPLY: path is ["method"], argumentList is [{type, value}, ...]
            let method = {
                let p: JsValue = path;
                let name: JsValue = if p.is_string() {
                    p
                } else if Array::is_array(&p) {
                    let arr: Array = p.unchecked_into();
                    arr.get(arr.length().saturating_sub(1))
                } else {
                    JsValue::UNDEFINED
                };
                name.as_string().unwrap_or_default()
            };
            let args_val = get(&data, "argumentList");
            let args_arr: Array = if Array::is_array(&args_val) {
                args_val.unchecked_into()
            } else {
                Array::new()
            };
            let mut args: Vec<JsValue> = Vec::with_capacity(args_arr.length() as usize);
            for a in args_arr.iter() {
                if a.is_object() && get(&a, "type").as_f64().unwrap_or(1.0) == 0.0 {
                    args.push(get(&a, "value"));
                } else {
                    args.push(a);
                }
            }
            match dispatch(engine, &method, &args) {
                Ok(v) => reply_ok(port, &id, &v),
                Err(e) => reply_throw(port, &id, &e),
            }
        }
        4 => {} // ENDPOINT (no answer expected)
        5 => {
            // RELEASE: acknowledge, stop the engine and close the port
            reply_ok(port, &id, &JsValue::UNDEFINED);
            engine.borrow_mut().close();
            let _ = port.close();
        }
        0 | 1 => {
            // GET / SET on the engine object itself are not used by the app
            reply_ok(port, &id, &JsValue::UNDEFINED);
        }
        _ => reply_ok(port, &id, &JsValue::UNDEFINED),
    }
}

/// Handle a message on the worker global (`self`): only CONSTRUCT is expected.
fn handle_main(data: JsValue) {
    if !data.is_object() {
        return;
    }
    let id = get(&data, "id");
    let typ = get(&data, "type").as_f64().unwrap_or(0.0) as u32;
    if typ != 3 {
        return;
    }
    let engine = ft::spawn_engine();
    let mc = match MessageChannel::new() {
        Ok(m) => m,
        Err(_) => return,
    };
    let port1 = mc.port1();
    let port2 = mc.port2();
    let p1 = port1.clone();
    let eng = engine.clone();
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
        handle_port(&eng, &p1, ev.data());
    });
    port1.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    let _ = port1.start();

    let reply = Object::new();
    set(&reply, "id", &id);
    set(&reply, "type", &JsValue::from_f64(3.0));
    set(&reply, "name", &JsValue::from_str("proxy"));
    set(&reply, "value", &port2);
    let g = js_sys::global();
    if let Some(post) = global_fn(&g, "postMessage") {
        let transfer: JsValue = Array::of1(&port2).into();
        let _ = post.call2(&g, &reply.into(), &transfer);
    }
}

/// Install the Comlink server on the worker global scope.
pub fn boot() {
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(|ev: MessageEvent| {
        handle_main(ev.data());
    });
    let g = js_sys::global();
    if let Some(add) = global_fn(&g, "addEventListener") {
        let _ = add.call2(&g, &JsValue::from_str("message"), on_message.as_ref());
    }
    on_message.forget();
}

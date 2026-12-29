//! Engine worker management: start one unchanged `simworker` per model and
//! speak to it through the Comlink protocol implemented in `comlink.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Blob, BlobPropertyBag, Event, Url, Worker};

use crate::comlink::{construct_on_worker, Remote};
use crate::util::{by_id, get_prop, next_task, now_ms};

pub const LCD_W: usize = 192;
pub const LCD_H: usize = 63;
pub const LCD_PIXELS: usize = LCD_W * LCD_H;

#[derive(Clone, Default)]
pub struct EngineInfo {
    pub ms: f64,
    pub ver: String,
    pub rom: String,
}

pub struct Frame {
    pub p: Vec<u8>,
    pub s: String,
}

pub struct Engine {
    worker: Worker,
    api: Remote,
    _on_error: Closure<dyn FnMut(Event)>,
    _on_message_error: Closure<dyn FnMut(Event)>,
}

pub struct EngineEntry {
    pub engine: Rc<Engine>,
    pub frame: RefCell<Option<Vec<u8>>>,
    pub info: RefCell<EngineInfo>,
}

thread_local! {
    static WORKER_URL: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn worker_url() -> Result<String, String> {
    WORKER_URL.with(|slot| {
        if let Some(url) = slot.borrow().as_ref() {
            return Ok(url.clone());
        }
        let src = by_id("worker-src")
            .and_then(|el| el.text_content())
            .unwrap_or_default();
        if src.len() < 4096 {
            return Err("worker source is missing (script#worker-src was stripped)".to_string());
        }
        let parts = js_sys::Array::new();
        parts.push(&JsValue::from_str(&src));
        let bag = BlobPropertyBag::new();
        bag.set_type("text/javascript");
        let blob = Blob::new_with_str_sequence_and_options(&parts, &bag)
            .map_err(|e| format!("blob failed: {e:?}"))?;
        let url = Url::create_object_url_with_blob(&blob)
            .map_err(|e| format!("object URL failed: {e:?}"))?;
        *slot.borrow_mut() = Some(url.clone());
        Ok(url)
    })
}

async fn wait_running(api: &Remote, ms: f64) -> bool {
    let t0 = now_ms();
    let mut i = 0u32;
    while now_ms() - t0 < ms {
        match api.call(&["SimulatorIsRunning"], Vec::new()).await {
            Ok(v) => {
                if v.as_bool() == Some(true) {
                    return true;
                }
            }
            Err(_) => return false,
        }
        i += 1;
        if i > 400 {
            break;
        }
        next_task().await;
        if (i & 7) == 0 {
            next_task().await;
        }
    }
    false
}

impl Engine {
    pub async fn get_frame(&self) -> Result<Option<Frame>, String> {
        let v = self.api.call(&["GetFrame"], Vec::new()).await?;
        if v.is_null() || v.is_undefined() {
            return Ok(None);
        }
        let p = Uint8Array::new(&get_prop(&v, "p")).to_vec();
        let s = get_prop(&v, "s").as_string().unwrap_or_default();
        Ok(Some(Frame { p, s }))
    }

    /// Fire-and-forget key event: the engine applies it to its key queue.
    pub fn set_key(self: &Rc<Self>, ki: i32, ko: i32) {
        let engine = self.clone();
        spawn_local(async move {
            let _ = engine
                .api
                .call(
                    &["SetKey"],
                    vec![JsValue::from_f64(ki as f64), JsValue::from_f64(ko as f64)],
                )
                .await;
        });
    }

    pub async fn reset_calculator(&self) -> Result<(), String> {
        self.api.call(&["ResetCalculator"], Vec::new()).await.map(|_| ())
    }

    pub async fn lib_version(&self) -> Result<String, String> {
        let v = self.api.call(&["LibVersion"], Vec::new()).await?;
        Ok(v.as_string().unwrap_or_else(|| "?".to_string()))
    }

    pub async fn rom_version(&self) -> Result<String, String> {
        let v = self.api.call(&["RomVersion"], Vec::new()).await?;
        Ok(v.as_string().unwrap_or_default())
    }

    pub fn terminate(&self) {
        self.worker.terminate();
    }
}

/// Start an engine worker for one model and wait until it reports running.
pub async fn spawn_engine(id: &str) -> Result<Rc<EngineEntry>, String> {
    let url = worker_url()?;
    let worker = Worker::new(&url).map_err(|e| format!("Worker failed: {e:?}"))?;

    let on_error = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
        let msg = get_prop(e.as_ref(), "message")
            .as_string()
            .unwrap_or_else(|| "unknown".to_string());
        crate::app::on_engine_dead(&format!("Worker error: {msg}"));
    });
    worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));

    let on_message_error = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
        crate::app::on_engine_dead("Worker message error");
    });
    worker.set_onmessageerror(Some(on_message_error.as_ref().unchecked_ref()));

    let api = match construct_on_worker(&worker).await {
        Ok(api) => api,
        Err(e) => {
            worker.terminate();
            return Err(e);
        }
    };

    let rc = match api.call(&["Init"], vec![JsValue::from_str(id)]).await {
        Ok(v) => v.as_f64().unwrap_or(-1.0),
        Err(e) => {
            worker.terminate();
            return Err(format!("Init failed: {e}"));
        }
    };
    if rc != 0.0 {
        worker.terminate();
        return Err(format!("ROM load failed (Init returned {rc})"));
    }
    if !wait_running(&api, 7000.0).await {
        worker.terminate();
        return Err("engine never reported running".to_string());
    }

    Ok(Rc::new(EngineEntry {
        engine: Rc::new(Engine {
            worker,
            api,
            _on_error: on_error,
            _on_message_error: on_message_error,
        }),
        frame: RefCell::new(None),
        info: RefCell::new(EngineInfo::default()),
    }))
}

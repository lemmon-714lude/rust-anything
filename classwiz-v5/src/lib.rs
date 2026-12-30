//! ClassWiz Offline Emulator v5 — Rust/WebAssembly app layer.
//!
//! The v4 presentation shell (HTML, CSS, model faces, keypad) and the
//! unchanged simulation worker (simworker v1.1.6 with the Casio firmware)
//! are kept as data. Everything the v4 app script did — boot, engine pool,
//! Comlink client, LCD canvas renderer, keypad, keyboard, panel, theme,
//! zoom/pan, self-test, debug object — lives here in Rust.

mod app;
mod comlink;
mod engine;
mod models;
mod util;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    app::boot();
    Ok(())
}

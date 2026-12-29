//! ClassWiz Offline Emulator v6 — Rust/WebAssembly engine worker.
//!
//! This worker is the whole `simworker` of v4/v5 rebuilt in Rust:
//!  - Comlink v4 server (`comlink.rs`),
//!  - the v4 offline network shim and Emscripten runtime surface
//!    (`emscripten.rs`),
//!  - the simulator core loader/caller (`simlib.rs`),
//!  - the engine class Ft: init, reset, execute loop, keys, VRAM/frame,
//!    QR, RAM load/save, key logs (`ft.rs`),
//!  - the assets (simulator core, firmware ROMs, key logs) are embedded in
//!    this wasm (`assets.rs`).
//!
//! The only non-Rust code that runs is the Casio simulator core
//! (`assets/simlib.wasm`, a compiled vendor library) and the Casio firmware
//! ROMs (`assets/roms/*.dat`), which are data.

mod assets;
mod comlink;
mod emscripten;
mod ft;
mod simlib;
mod util;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() {
    comlink::boot();
}

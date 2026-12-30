# ClassWiz Offline Emulator v6 (everything in Rust)

`991_classwiz_emulator_v6.html` is the v4 offline emulator rebuilt with **both sides of the page in
Rust → WebAssembly**: the app layer *and* the engine worker (simworker v1.1.6 replacement). The v4
HTML/CSS shell, model faces and keypad stay as they were, so the page is still one self-contained
offline file.

## What changed from v5

| v5 | v6 |
| --- | --- |
| app in Rust, worker still v4 JavaScript (`worker-src`) | worker rewritten in Rust (`worker/src/*.rs`, `classwiz-v6-worker`) |
| worker script embedded as JS source | worker wasm + wasm-bindgen glue embedded, plus a tiny bootstrap |
| worker fetches `simlib.wasm`, `core.dat`, `keylog.json` | `assets/` embedded into the worker wasm (`include_bytes!` / `include_str!`) |
| offline `fetch` shim in JS | Emscripten runtime surface + offline shim in Rust (`worker/src/emscripten.rs`) |
| Comlink `expose(class Ft)` in JS | Comlink v4 server implemented in Rust (`worker/src/comlink.rs`) |
| v4 keylog/auto-start glue JS | ported to Rust (`worker/src/ft.rs`, `assets/keylogs/*.json`) |
| settings key `classwiz.v5.ui` | `classwiz.v6.ui` |

The worker module reimplements the v4 Ft layer in Rust: the simulator core driver (`simlib.rs`),
memory/config tables, `Init`/`Reset`/`SetKey`/`GetFrame`/`GetDisplaySVG`/`GetSymbolState`/`GetQRCode`/
`LoadRAM`/`SaveRAM`/key logging, the interrupt table setup, the key-process loop and execute loop
(`ft.rs`), the Emscripten imports the core expects (`emscripten.rs`) and the offline token shim.

### What is still not Rust source

Two kinds of vendor data are embedded as raw bytes and driven from Rust; they are not writable as Rust:

- `assets/simlib.wasm` – the compiled Casio simulator core library (221,429 bytes). It is a prebuilt
  WebAssembly binary (kept as a byte asset, instantiated and called from Rust through `js_sys`).
- `assets/roms/*.dat` – the firmware ROM images (`FY505`, `EY005`, `CY234`), loaded into the core.

The only JavaScript in the output file is the wasm-bindgen glue for the two wasm modules (generated
by the Rust toolchain) and a tiny bootstrap that decodes the embedded wasm bytes and starts the
worker and the app. All application, worker, engine-driver and asset-embedding code is Rust.

## Layout

- `Cargo.toml` – cargo workspace (`app`, `worker`), shared release profile (`opt-level = "s"`, LTO, `panic = abort`)
- `app/src/*.rs` – page app (same structure as v5: `app`, `comlink`, `engine`, `models`, `util`)
- `worker/src/lib.rs` – worker entry (`wasm_bindgen(start)` → `comlink::boot`)
- `worker/src/assets.rs` – `simlib.wasm`, ROMs, keylogs, model data embedded at compile time
- `worker/src/simlib.rs` – instantiates `simlib.wasm` (imports a..H, exports object `I`, table `oa`) and wraps its exports
- `worker/src/emscripten.rs` – Emscripten/embind import stubs, heap, stdio, offline token fetch shim
- `worker/src/ft.rs` – the Ft port: configs, interrupts, load/save, VRAM → pixels, symbols, QR, key log, execute loop
- `worker/src/comlink.rs` – Comlink v4 server (apply/construct, proxies, errors) matching the v4 API
- `worker/src/util.rs` – console, timers, sleep, per-engine message-channel yielder
- `assets/models.json`, `assets/keylogs/*.json`, `assets/roms/*.dat`, `assets/simlib.wasm`
- `build.py` – builds both wasm modules and writes the single-file HTML to the repo root
- `../991_classwiz_emulator_v6.html` – built output

## Build

Requirements: Rust with `wasm32-unknown-unknown` and `wasm-bindgen-cli` 0.2.131 (the version locked in `Cargo.lock`).

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131
python3 build.py            # reads ../991_classwiz_emulator_v4.html from the repo root
# or: python3 build.py path/to/v4.html --out /some/file.html
```

`build.py` builds `app` and `worker` for `wasm32-unknown-unknown`, runs `wasm-bindgen --target no-modules`
for each, then writes the v4 shell with the worker source (glue + bootstrap), the base64 app wasm and
glue, and the v6 banner/title. Output defaults to `../991_classwiz_emulator_v6.html`.

## Notes

- Each running engine (three models are prewarmed) owns its own yield channel, so several engines in
  one worker never lose each other's wake-ups.
- Background browser tabs throttle timers to about 1 Hz, so key-to-screen lag measured in a hidden tab
  is ~1 s; in the visible tab it is the same few milliseconds as v5.
- `window.CW` debug API and the on-page self-test work as in v5.

## Licence

AGPL-3.0, same as v4. This is not a Casio product.

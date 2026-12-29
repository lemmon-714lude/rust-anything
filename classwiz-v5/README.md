# ClassWiz Offline Emulator v5 (Rust rebuild)

`991_classwiz_emulator_v5.html` is the v4 offline emulator rebuilt with its app layer in **Rust → WebAssembly**.
The v4 engine (simworker v1.1.6, firmware ROMs, model faces, HTML/CSS shell, keypad) is unchanged, so the
calculator behaviour is identical; only the presentation/app code that v4 wrote in JavaScript is now Rust.

## What changed from v4

| v4 | v5 |
| --- | --- |
| `app2.js` (v4 app logic) | `src/*.rs` compiled to wasm (`wasm-bindgen`, `--target no-modules`) |
| Comlink client in JS | Comlink wire protocol reimplemented in Rust (`src/comlink.rs`) |
| `MODELS` object inline in JS | `assets/models.json` (`include_str!`) |
| settings key `classwiz.v4.ui` | `classwiz.v5.ui` |
| `window.CW` debug API in JS | `window.CW` reimplemented in Rust (`src/app.rs`) |

Unchanged: the embedded worker script (`<script id="worker-src">`), the boot/engine protocol, CSP and
no-network behaviour, the AGPL-3.0 notice and the "not a Casio product" notice.

The wasm binary is embedded as base64 in the single HTML file, so the page stays one self-contained file.

## Layout

- `src/lib.rs` – entry (`wasm_bindgen(start)` → `app::boot`)
- `src/app.rs` – UI, state, keypad, LCD canvas, panels, keyboard map, self-test, `window.CW`
- `src/comlink.rs` – Comlink protocol over the worker `MessagePort`
- `src/engine.rs` – worker blob URL, engine spawn/pool, `GetFrame`, `SetKey`
- `src/models.rs` – model table from `assets/models.json`
- `src/util.rs` – small DOM/time helpers
- `assets/models.json` – the three model faces (fx-9910CW, fx-991CW, fx-991EX), copied from v4
- `build.py` – builds the wasm and writes the single-file HTML to the repo root
- `../991_classwiz_emulator_v5.html` – built output (next to v4)

## Build

Requirements: Rust with `wasm32-unknown-unknown` and `wasm-bindgen-cli` 0.2.131 (the version locked in `Cargo.lock`).

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131
python3 build.py            # reads ../991_classwiz_emulator_v4.html from the repo root
# or: python3 build.py path/to/v4.html --out /some/file.html
```

`build.py` takes the v4 HTML as the base (shell + worker), removes v4's two app `<script>` blocks, updates
the banner/title, appends the base64 wasm, the wasm-bindgen glue and a small bootstrap that decodes the
wasm and starts it. Output defaults to `../991_classwiz_emulator_v5.html` (repo root).

## Licence

AGPL-3.0, same as v4. This is not a Casio product.

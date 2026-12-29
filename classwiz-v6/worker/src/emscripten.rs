//! The emscripten / embind host surface of the simulator core, in Rust.
//!
//! The v4 worker ran the core through the Emscripten JS runtime. Here the 34
//! imports the core needs are implemented directly:
//!  - `fd_write` / `fd_read` / `fd_seek` / `fd_close`: stdout/stderr to the
//!    console, no stdin, no files;
//!  - `environ_*`, `tzset_js`: empty environment, UTC;
//!  - `resize_heap`, `memcpy_js`: memory helpers;
//!  - `start_fetch` / `fetch_free`: the offline network shim. The only URL the
//!    core ever requests is the licence token (`/classwiz/api/token/<hex>`),
//!    which is answered locally with a synthetic JSON body. Every other URL
//!    fails, like the v4 offline shim;
//!  - embind/emval registration: the core uses the plain C API only, so these
//!    are inert stubs that log once if the core ever calls them.

use crate::simlib;
use crate::util as u;
use js_sys::{Date, Reflect};
use wasm_bindgen::prelude::*;

thread_local! {
    static EMBIND_SEEN: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn embind(name: &'static str) {
    EMBIND_SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if !seen.contains(&name) {
            seen.push(name);
            u::warn(&format!(
                "[cw-worker] embind runtime call `{name}` ignored (core uses the C API only)"
            ));
        }
    });
}

pub fn assert_fail(e: i32, r: i32, t: i32, o: i32) {
    let s = simlib::current();
    let msg = match s {
        Some(s) => {
            let cond = s.cstr(e as u32);
            let file = if r != 0 { s.cstr(r as u32) } else { "unknown filename".to_string() };
            let func = if o != 0 { s.cstr(o as u32) } else { "unknown function".to_string() };
            format!("Assertion failed: {cond}, at: {file} {t} {func}")
        }
        None => "Assertion failed".to_string(),
    };
    u::error(&format!("[cw-worker] {msg}"));
    wasm_bindgen::throw_str(&msg);
}

pub fn cxa_throw(e: i32, _ptype: i32, _pdtor: i32) {
    let s = simlib::current();
    let what = match s {
        Some(s) => s.cstr(s.ru32(e as u32)),
        None => String::new(),
    };
    u::error(&format!("[cw-worker] C++ exception: {what}"));
    wasm_bindgen::throw_str("C++ exception");
}

pub fn abort() {
    u::error("[cw-worker] abort()");
    wasm_bindgen::throw_str("abort");
}

pub fn environ_sizes_get(a: i32, b: i32) -> i32 {
    if let Some(s) = simlib::current() {
        s.wu32(a as u32, 0);
        s.wu32(b as u32, 0);
    }
    0
}

pub fn tzset_js(a: i32, b: i32, c: i32, d: i32) {
    if let Some(s) = simlib::current() {
        s.wu32(a as u32, 0);
        s.wu32(b as u32, 0);
        s.w8(c as u32, 0);
        s.w8(d as u32, 0);
    }
}

pub fn memcpy_js(dest: i32, src: i32, len: i32) {
    if len <= 0 {
        return;
    }
    if let Some(s) = simlib::current() {
        let data = s.read(src as u32, len as u32);
        s.write(dest as u32, &data);
    }
}

pub fn resize_heap(need: i32) -> i32 {
    let Some(s) = simlib::current() else {
        return 0;
    };
    let cur = js_sys::Uint8Array::new(&s.memory.buffer()).length();
    let want = (need as u32).max(cur);
    let pages = want.saturating_sub(cur).div_ceil(65536).max(1);
    let grow = match Reflect::get(&s.memory, &JsValue::from_str("grow")) {
        Ok(g) => g.unchecked_into::<js_sys::Function>(),
        Err(_) => return 0,
    };
    match grow.call1(&s.memory, &JsValue::from_f64(pages as f64)) {
        Ok(v) if !v.is_undefined() && !v.is_null() => 1,
        _ => 0,
    }
}

pub fn fd_write(fd: i32, iov: i32, iovcnt: i32, pnum: i32) -> i32 {
    let Some(s) = simlib::current() else {
        return 0;
    };
    let mut out: Vec<u8> = Vec::new();
    let mut total: u32 = 0;
    for i in 0..iovcnt {
        let base = iov as u32 + 8 * i as u32;
        let ptr = s.ru32(base);
        let len = s.ru32(base + 4);
        out.extend_from_slice(&s.read(ptr, len));
        total += len;
    }
    let text = String::from_utf8_lossy(&out);
    let text = text.trim_end_matches('\n');
    if fd == 2 {
        u::error(&format!("[cw-sim] {text}"));
    } else {
        u::log(&format!("[cw-sim] {text}"));
    }
    s.wu32(pnum as u32, total);
    0
}

pub fn fd_read(_fd: i32, _iov: i32, _iovcnt: i32, pnum: i32) -> i32 {
    // no stdin: report 0 bytes read (EOF), like the offline shim
    if let Some(s) = simlib::current() {
        s.wu32(pnum as u32, 0);
    }
    0
}

pub fn fd_seek(_fd: i32, lo: i32, hi: i32, _whence: i32, pnew: i32) -> i32 {
    if let Some(s) = simlib::current() {
        s.wu32(pnew as u32, lo as u32);
        s.wu32(pnew as u32 + 4, hi as u32);
    }
    70 // ESPIPE-like: no seekable streams
}

pub fn fetch_free(e: i32) {
    if let Some(s) = simlib::current() {
        s.wu32(e as u32, 0);
    }
}

/// Extract the hex token from `.../classwiz/api/token/<hex>`.
fn token_from_url(url: &str) -> Option<String> {
    let parts: Vec<&str> = url.split("/classwiz/api/token/").collect();
    if parts.len() != 2 {
        return None;
    }
    let hex = parts[1];
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex.to_string())
}

fn token_body(hex: &str) -> String {
    let exp = (Date::now().round() as i64) + 30 * 24 * 3600 * 1000;
    format!("{{\"expired_in\":{exp},\"token\":\"{hex}\",\"paid_status\":1}}")
}

/// Complete a fetch with a synthetic token response.
fn finish_token(e: i32, body: String, callbacks: (u32, u32, u32)) {
    let (onrsc, onsuccess, _onerror) = callbacks;
    let Some(s) = simlib::current() else {
        return;
    };
    let len = body.len() as u32;
    let ptr = s.malloc(len);
    s.write(ptr, body.as_bytes());
    s.wu32(e as u32, 1);
    s.wu32(e as u32 + 12, ptr);
    s.wi64(e as u32 + 16, len as f64);
    s.wi64(e as u32 + 24, 0.0);
    s.wi64(e as u32 + 32, len as f64);
    s.wu16(e as u32 + 40, 4); // readyState DONE
    s.wu16(e as u32 + 42, 200);
    s.write(e as u32 + 44, b"OK\0");
    s.call_table_1(onrsc, e);
    s.call_table_1(onsuccess, e);
}

fn finish_error(e: i32, callbacks: (u32, u32, u32)) {
    let (onrsc, _onsuccess, onerror) = callbacks;
    let Some(s) = simlib::current() else {
        return;
    };
    s.wu32(e as u32, 1);
    s.wu32(e as u32 + 12, 0);
    s.wi64(e as u32 + 16, 0.0);
    s.wi64(e as u32 + 24, 0.0);
    s.wi64(e as u32 + 32, 0.0);
    s.wu16(e as u32 + 40, 4);
    s.wu16(e as u32 + 42, 0);
    s.write(e as u32 + 44, b"\0");
    s.call_table_1(onrsc, e);
    s.call_table_1(onerror, e);
}

/// `_emscripten_start_fetch`: answer the token request locally; fail everything
/// else (the build is offline, no network request leaves the worker).
pub fn start_fetch(e: i32) -> i32 {
    let Some(s) = simlib::current() else {
        return e;
    };
    let attr = e as u32 + 108;
    let onsuccess = s.ru32(attr + 36);
    let onerror = s.ru32(attr + 40);
    let onrsc = s.ru32(attr + 48);
    let flags = s.ru32(attr + 52);
    let url_ptr = s.ru32(e as u32 + 8);
    let url = if url_ptr != 0 { s.cstr(url_ptr) } else { String::new() };
    let method_ptr = s.ru32(attr);
    let _method = if method_ptr != 0 { s.cstr(method_ptr) } else { String::new() };
    let sync = (flags & 64) != 0;
    let callbacks = (onrsc, onsuccess, onerror);

    match token_from_url(&url) {
        Some(hex) => {
            let body = token_body(&hex);
            let url2 = url.clone();
            let run = move || {
                u::log(&format!(
                    "[cw-worker] token request served offline (synthetic 200): {url2}"
                ));
                finish_token(e, body, callbacks);
            };
            if sync {
                run();
            } else {
                u::set_timeout(run, 100);
            }
        }
        None => {
            let run = move || {
                u::warn(&format!("[cw-worker] fetch blocked (offline): {url}"));
                finish_error(e, callbacks);
            };
            if sync {
                run();
            } else {
                u::set_timeout(run, 100);
            }
        }
    }
    e
}

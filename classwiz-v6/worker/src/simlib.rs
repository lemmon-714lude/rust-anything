//! Loader and call layer for the Casio simulator core (`simlib.wasm`).
//!
//! The core is a WebAssembly module with 34 imports (emscripten runtime
//! functions) and 45 exports (C API). The imports are implemented in Rust in
//! `emscripten.rs`; this module builds the import object, instantiates the
//! module synchronously and wraps the exported C functions.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::WebAssembly as W;
use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use crate::emscripten;

use crate::assets;

thread_local! {
    static SIMLIB: RefCell<Option<Rc<Simlib>>> = const { RefCell::new(None) };
}

/// The live simulator core, if instantiated.
pub fn current() -> Option<Rc<Simlib>> {
    SIMLIB.with(|s| s.borrow().clone())
}

pub struct Simlib {
    pub exports: Object,
    pub memory: W::Memory,
    pub table: W::Table,
}

fn set(obj: &Object, key: &str, val: JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), &val);
}

/// Build the 34 emscripten imports (`a`..`H`) as JS functions.
macro_rules! set_fn {
    ($env:expr, $key:expr, || -> $ret:ty $body:block) => {{
        let f = Closure::wrap(Box::new(move || -> $ret { $body }) as Box<dyn FnMut() -> $ret>)
            .into_js_value();
        set(&$env, $key, f);
    }};
    ($env:expr, $key:expr, |$($arg:ident : $ty:ty),*| -> $ret:ty $body:block) => {{
        let f = Closure::wrap(Box::new(move |$($arg: $ty),*| -> $ret { $body })
            as Box<dyn FnMut($($ty),*) -> $ret>)
        .into_js_value();
        set(&$env, $key, f);
    }};
}

fn build_imports() -> Object {
    let env = Object::new();

    // a __embind_register_memory_view
    set_fn!(env, "a", |_a: i32, _b: i32, _c: i32| -> () { emscripten::embind("register_memory_view") });
    // b __emval_decref
    set_fn!(env, "b", |_a: i32| -> () {});
    // c __embind_register_integer
    set_fn!(env, "c", |_a: i32, _b: i32, _c: i32, _d: i32, _e: i32| -> () { emscripten::embind("register_integer") });
    // d __emval_run_destructors
    set_fn!(env, "d", |_a: i32| -> () {});
    // e __emval_as
    set_fn!(env, "e", |_a: i32, _b: i32, _c: i32| -> f64 { emscripten::embind("as"); 0.0 });
    // f ___assert_fail
    set_fn!(env, "f", |a: i32, b: i32, c: i32, d: i32| -> () { emscripten::assert_fail(a, b, c, d) });
    // g __emval_get_property
    set_fn!(env, "g", |_a: i32, _b: i32| -> i32 { emscripten::embind("get_property"); 0 });
    // h __embind_register_std_wstring
    set_fn!(env, "h", |_a: i32, _b: i32, _c: i32| -> () { emscripten::embind("register_std_wstring") });
    // i __emval_get_module_property
    set_fn!(env, "i", |_a: i32| -> i32 { emscripten::embind("get_module_property"); 0 });
    // j __emval_take_value
    set_fn!(env, "j", |_a: i32, _b: i32| -> i32 { emscripten::embind("take_value"); 0 });
    // k __emval_new_cstring
    set_fn!(env, "k", |_a: i32| -> i32 { emscripten::embind("new_cstring"); 0 });
    // l __emval_instanceof
    set_fn!(env, "l", |_a: i32, _b: i32| -> i32 { emscripten::embind("instanceof"); 0 });
    // m __emval_get_global
    set_fn!(env, "m", |_a: i32| -> i32 { emscripten::embind("get_global"); 0 });
    // n _fd_write
    set_fn!(env, "n", |fd: i32, iov: i32, iovcnt: i32, pnum: i32| -> i32 { emscripten::fd_write(fd, iov, iovcnt, pnum) });
    // o __embind_register_std_string
    set_fn!(env, "o", |_a: i32, _b: i32| -> () { emscripten::embind("register_std_string") });
    // p __embind_register_float
    set_fn!(env, "p", |_a: i32, _b: i32, _c: i32| -> () { emscripten::embind("register_float") });
    // q __embind_register_function
    set_fn!(env, "q", |_a: i32, _b: i32, _c: i32, _d: i32, _e: i32, _f: i32, _g: i32| -> () { emscripten::embind("register_function") });
    // r ___cxa_throw
    set_fn!(env, "r", |a: i32, b: i32, c: i32| -> () { emscripten::cxa_throw(a, b, c) });
    // s _fd_seek
    set_fn!(env, "s", |fd: i32, lo: i32, hi: i32, whence: i32, pnew: i32| -> i32 { emscripten::fd_seek(fd, lo, hi, whence, pnew) });
    // t __embind_register_bigint
    set_fn!(env, "t", |_a: i32, _b: i32, _c: i32, _d: i32, _e: i32, _f: i32, _g: i32| -> () { emscripten::embind("register_bigint") });
    // u _environ_get
    set_fn!(env, "u", |_a: i32, _b: i32| -> i32 { 0 });
    // v _environ_sizes_get
    set_fn!(env, "v", |a: i32, b: i32| -> i32 { emscripten::environ_sizes_get(a, b) });
    // w __abort_js
    set_fn!(env, "w", || -> () { emscripten::abort() });
    // x _emscripten_resize_heap
    set_fn!(env, "x", |n: i32| -> i32 { emscripten::resize_heap(n) });
    // y __tzset_js
    set_fn!(env, "y", |a: i32, b: i32, c: i32, d: i32| -> () { emscripten::tzset_js(a, b, c, d) });
    // z _fd_close
    set_fn!(env, "z", |_fd: i32| -> i32 { 0 });
    // A _fd_read
    set_fn!(env, "A", |fd: i32, iov: i32, iovcnt: i32, pnum: i32| -> i32 { emscripten::fd_read(fd, iov, iovcnt, pnum) });
    // B __emscripten_memcpy_js
    set_fn!(env, "B", |dest: i32, src: i32, len: i32| -> () { emscripten::memcpy_js(dest, src, len) });
    // C __embind_register_emval
    set_fn!(env, "C", |_a: i32| -> () { emscripten::embind("register_emval") });
    // D __embind_register_bool
    set_fn!(env, "D", |_a: i32, _b: i32, _c: i32, _d: i32| -> () { emscripten::embind("register_bool") });
    // E __embind_register_void
    set_fn!(env, "E", |_a: i32, _b: i32| -> () { emscripten::embind("register_void") });
    // F __emscripten_fetch_free
    set_fn!(env, "F", |e: i32| -> () { emscripten::fetch_free(e) });
    // G _emscripten_start_fetch
    set_fn!(env, "G", |e: i32| -> i32 { emscripten::start_fetch(e) });
    // H _emscripten_is_main_browser_thread
    set_fn!(env, "H", || -> i32 { 0 });

    let imports = Object::new();
    set(&imports, "a", env.into());
    imports
}

impl Simlib {
    /// Instantiate the simulator core (idempotent).
    pub fn ensure() -> Rc<Simlib> {
        if let Some(s) = current() {
            return s;
        }
        let bytes = Uint8Array::from(assets::SIMLIB_WASM);
        let module = W::Module::new(&bytes).expect("simlib.wasm: compile failed");
        let imports = build_imports();
        let instance = W::Instance::new(&module, &imports).expect("simlib.wasm: instantiate failed");
        let exports: Object = Reflect::get(&instance, &JsValue::from_str("exports"))
            .expect("exports")
            .unchecked_into();
        let memory: W::Memory = Reflect::get(&exports, &JsValue::from_str("I"))
            .expect("memory")
            .unchecked_into();
        let table: W::Table = Reflect::get(&exports, &JsValue::from_str("oa"))
            .expect("table")
            .unchecked_into();
        let s = Rc::new(Simlib {
            exports,
            memory,
            table,
        });
        SIMLIB.with(|c| *c.borrow_mut() = Some(s.clone()));
        // static constructors (wasm-bindgen/embind init)
        s.call("J", &[]);
        s
    }

    fn buffer(&self) -> Uint8Array {
        Uint8Array::new(&self.memory.buffer())
    }

    pub fn read(&self, addr: u32, len: u32) -> Vec<u8> {
        if len == 0 {
            return Vec::new();
        }
        self.buffer().subarray(addr, addr + len).to_vec()
    }

    pub fn write(&self, addr: u32, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.buffer()
            .subarray(addr, addr + data.len() as u32)
            .copy_from(data);
    }

    pub fn w8(&self, addr: u32, v: u8) {
        self.write(addr, &[v]);
    }

    pub fn ru32(&self, addr: u32) -> u32 {
        let b = self.read(addr, 4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    pub fn wu32(&self, addr: u32, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }

    pub fn wu16(&self, addr: u32, v: u16) {
        self.write(addr, &v.to_le_bytes());
    }

    /// emscripten `writeI53ToI64`: write a JS number as little-endian i64.
    pub fn wi64(&self, addr: u32, v: f64) {
        let lo = (v as i64 as u64 & 0xffff_ffff) as u32;
        let hi = ((v - lo as f64) / 4_294_967_296.0) as i64 as u32;
        let mut b = [0u8; 8];
        b[..4].copy_from_slice(&lo.to_le_bytes());
        b[4..].copy_from_slice(&hi.to_le_bytes());
        self.write(addr, &b);
    }

    /// Read a NUL-terminated UTF-8 string from core memory.
    pub fn cstr(&self, addr: u32) -> String {
        if addr == 0 {
            return String::new();
        }
        let end = self.buffer().length();
        if addr >= end {
            return String::new();
        }
        let mut out = self.read(addr, end - addr);
        if let Some(pos) = out.iter().position(|b| *b == 0) {
            out.truncate(pos);
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Copy a Rust string into core memory as a NUL-terminated C string.
    /// Returns the pointer; free it with `free`.
    pub fn alloc_cstr(&self, s: &str) -> u32 {
        let bytes = s.as_bytes();
        let p = self.malloc(bytes.len() as u32 + 1);
        self.write(p, bytes);
        self.w8(p + bytes.len() as u32, 0);
        p
    }

    pub fn call(&self, name: &str, args: &[JsValue]) -> JsValue {
        let f = match Reflect::get(&self.exports, &JsValue::from_str(name)) {
            Ok(f) => f.unchecked_into::<Function>(),
            Err(_) => {
                crate::util::error(&format!("[cw-worker] missing simlib export `{name}`"));
                return JsValue::UNDEFINED;
            }
        };
        let a = Array::new();
        for v in args {
            a.push(v);
        }
        f.apply(&JsValue::NULL, &a).unwrap_or(JsValue::UNDEFINED)
    }

    /// Call an exported C function with i32 arguments, get an i32 back.
    pub fn call_i(&self, name: &str, args: &[i32]) -> i32 {
        let vargs: Vec<JsValue> = args.iter().map(|x| JsValue::from(*x)).collect();
        let r = self.call(name, &vargs);
        if let Some(n) = r.as_f64() {
            n as i32
        } else if let Some(n) = r.as_string() {
            // i64-ish returns are not used; keep a safe fallback
            n.parse::<f64>().unwrap_or(-1.0) as i32
        } else {
            -1
        }
    }

    pub fn malloc(&self, len: u32) -> u32 {
        self.call_i("pa", &[len as i32]) as u32
    }

    pub fn free(&self, ptr: u32) {
        self.call_i("qa", &[ptr as i32]);
    }

    /// Call a wasm table entry (a wasm function pointer) with one i32 argument.
    pub fn call_table_1(&self, idx: u32, arg: i32) {
        if idx == 0 {
            return;
        }
        match self.table.get(idx) {
            Ok(f) => {
                let f: Function = f.unchecked_into();
                let _ = f.call1(&JsValue::NULL, &JsValue::from(arg));
            }
            Err(_) => {}
        }
    }
}

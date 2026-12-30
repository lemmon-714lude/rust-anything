//! The v5 app: DOM, canvas LCD, engine pool, input, panel and self-test.
//! This is the Rust rebuild of the v4 app script (`app2.js`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::*;

use crate::engine::{spawn_engine, EngineEntry, EngineInfo, LCD_PIXELS, LCD_W};
use crate::models::{self, Model, Models};
use crate::util::*;

pub const BUILD_NAME: &str = "ClassWiz Offline Emulator";
pub const BUILD_VERSION: &str = "v6";
pub const BUILD_DATE: &str = "2026-12-29";
pub const BUILD_ENGINE: &str = "v1.1.6";

const LS_UI: &str = "classwiz.v6.ui";

/// 0 = LCD background (transparent), 1 = #AAAAAA, 2 = #555555, 3 = #000000.
const PALETTE: [[u8; 4]; 4] = [
    [0, 0, 0, 0],
    [170, 170, 170, 255],
    [85, 85, 85, 255],
    [0, 0, 0, 255],
];

struct Settings {
    model: String,
    theme: String,
    sound: bool,
    trim: bool,
    zoom: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            model: "FY505".to_string(),
            theme: "dark".to_string(),
            sound: false,
            trim: true,
            zoom: 1.0,
        }
    }
}

struct Drag {
    x: f64,
    y: f64,
    px: f64,
    py: f64,
    id: i32,
}

pub struct App {
    // elements
    container: HtmlElement,
    screen_el: HtmlElement,
    indicator_el: Element,
    ind_ey: Element,
    ind_cy: Element,
    keypad_el: HtmlElement,
    chips_el: HtmlElement,
    status_el: HtmlElement,
    dot_el: Element,
    boot_el: HtmlElement,
    topbar_el: HtmlElement,
    help_el: Element,
    panel_el: Element,
    // lcd
    off_canvas: HtmlCanvasElement,
    off_ctx: CanvasRenderingContext2d,
    lcd_canvas: HtmlCanvasElement,
    lcd_ctx: CanvasRenderingContext2d,
    img_data: ImageData,
    img_buf: Vec<u8>,
    lcd_rows: usize,
    last_pixels: Vec<u8>,
    need_paint: bool,
    force_paint: bool,
    last_paint_at: f64,
    key_at: f64,
    last_key_latency: f64,
    last_frame_lag: f64,
    // model
    models: Models,
    name_index: HashMap<String, [i32; 2]>,
    name_rev: HashMap<(i32, i32), String>,
    active_keypad: Option<Element>,
    indicator_els: Vec<Element>,
    indicator_names: Vec<String>,
    last_sym: String,
    // settings
    settings: Settings,
    // engine
    pool: HashMap<String, Rc<EngineEntry>>,
    current_id: Option<String>,
    current: Option<Rc<EngineEntry>>,
    running: bool,
    boot_token: u32,
    dead_reported: bool,
    engine_info: EngineInfo,
    warm_busy: bool,
    // ui dynamic
    toast_el: Option<HtmlElement>,
    toast_timer: Option<i32>,
    errbar: Option<HtmlElement>,
    err_msg: Option<Element>,
    watchdog: Option<i32>,
    actx: Option<AudioContext>,
    warn_budget: u32,
    sound_btn: Option<HtmlElement>,
    // layout
    fit_scale: f64,
    pan_x: f64,
    pan_y: f64,
    drag: Option<Drag>,
    wheel_acc: f64,
    // tick
    tick_timer: Option<i32>,
    tick_busy: bool,
    frame_cost: f64,
    consecutive_errors: u32,
    activity_until: f64,
    // hud
    hud_el: Option<HtmlElement>,
    hud_frames: u32,
    hud_t0: f64,
    // self test
    selftest_running: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let app = borrow.as_mut().expect("app is initialised");
        f(app)
    })
}

fn try_with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|slot| slot.borrow_mut().as_mut().map(f))
}

/* -------------------------------------------------------------------- boot */

pub fn boot() {
    let doc = document();
    let win = win_window();

    let container = html_by_id("container").expect("#container");
    let screen_el = html_by_id("screen").expect("#screen");
    let indicator_el = by_id("indicators").expect("#indicators");
    let ind_ey = by_id("indEY").expect("#indEY");
    let ind_cy = by_id("indCY").expect("#indCY");
    let keypad_el = html_by_id("keypad").expect("#keypad");
    let chips_el = html_by_id("chips").expect("#chips");
    let status_el = html_by_id("status").expect("#status");
    let dot_el = by_id("dot").expect("#dot");
    let boot_el = html_by_id("boot").expect("#boot");
    let topbar_el = html_by_id("topbar").expect("#topbar");
    let help_el = by_id("help").expect("#help");
    let panel_el = help_el
        .query_selector(".panel")
        .ok()
        .flatten()
        .expect("#help .panel");

    let off_canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .ok()
        .and_then(|e| e.dyn_into().ok())
        .expect("offscreen canvas");
    off_canvas.set_width(LCD_W as u32);
    off_canvas.set_height(crate::engine::LCD_H as u32);
    let off_ctx: CanvasRenderingContext2d = off_canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into().ok())
        .expect("2d context");
    let img_data: ImageData = {
        let f: Function = get_prop(off_ctx.as_ref(), "createImageData")
            .dyn_into()
            .expect("createImageData");
        f.call2(
            off_ctx.as_ref(),
            &JsValue::from_f64(LCD_W as f64),
            &JsValue::from_f64(crate::engine::LCD_H as f64),
        )
        .ok()
        .and_then(|v| v.dyn_into().ok())
        .expect("ImageData")
    };

    let lcd_canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .ok()
        .and_then(|e| e.dyn_into().ok())
        .expect("lcd canvas");
    lcd_canvas.set_id("lcd");
    let _ = lcd_canvas.set_attribute("aria-hidden", "true");
    let _ = screen_el.append_child(lcd_canvas.as_ref());
    let lcd_ctx: CanvasRenderingContext2d = lcd_canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into().ok())
        .expect("lcd 2d context");

    let _ = status_el.set_attribute("role", "status");

    let app = App {
        container,
        screen_el,
        indicator_el,
        ind_ey,
        ind_cy,
        keypad_el,
        chips_el,
        status_el,
        dot_el,
        boot_el,
        topbar_el,
        help_el,
        panel_el,
        off_canvas,
        off_ctx,
        lcd_canvas,
        lcd_ctx,
        img_data,
        img_buf: vec![0; LCD_PIXELS * 4],
        lcd_rows: 61,
        last_pixels: vec![0; LCD_PIXELS],
        need_paint: false,
        force_paint: true,
        last_paint_at: 0.0,
        key_at: 0.0,
        last_key_latency: 0.0,
        last_frame_lag: 0.0,
        models: models::load(),
        name_index: HashMap::new(),
        name_rev: HashMap::new(),
        active_keypad: None,
        indicator_els: Vec::new(),
        indicator_names: Vec::new(),
        last_sym: String::new(),
        settings: Settings::default(),
        pool: HashMap::new(),
        current_id: None,
        current: None,
        running: false,
        boot_token: 0,
        dead_reported: false,
        engine_info: EngineInfo::default(),
        warm_busy: false,
        toast_el: None,
        toast_timer: None,
        errbar: None,
        err_msg: None,
        watchdog: None,
        actx: None,
        warn_budget: 24,
        sound_btn: None,
        fit_scale: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
        drag: None,
        wheel_acc: 0.0,
        tick_timer: None,
        tick_busy: false,
        frame_cost: 0.0,
        consecutive_errors: 0,
        activity_until: 0.0,
        hud_el: None,
        hud_frames: 0,
        hud_t0: now_ms(),
        selftest_running: false,
    };

    APP.with(|slot| *slot.borrow_mut() = Some(app));

    with_app(|a| {
        a.load_settings();
        a.apply_theme();
        a.size_canvas();
        a.build_tools();
        a.build_panel();
        a.wire_events();
    });

    let model = with_app(|a| {
        if a.settings.model.is_empty() {
            "FY505".to_string()
        } else {
            a.settings.model.clone()
        }
    });
    start_model(model, false);

    if win_window()
        .location()
        .search()
        .map(|s| s.contains("debug=1"))
        .unwrap_or(false)
    {
        with_app(|a| a.toggle_hud(true));
    }

    install_cw();
    let _ = (doc, win);
}

/* ---------------------------------------------------------------- settings */

impl App {
    fn load_settings(&mut self) {
        let storage = win_window().local_storage().ok().flatten();
        if let Some(st) = storage {
            if let Ok(Some(raw)) = st.get_item(LS_UI) {
                if let Ok(v) = js_sys::JSON::parse(&raw) {
                    if let Some(s) = get_prop(&v, "model").as_string() {
                        self.settings.model = s;
                    }
                    if let Some(s) = get_prop(&v, "theme").as_string() {
                        self.settings.theme = s;
                    }
                    if let Some(b) = get_prop(&v, "sound").as_bool() {
                        self.settings.sound = b;
                    }
                    if let Some(b) = get_prop(&v, "trim").as_bool() {
                        self.settings.trim = b;
                    }
                    if let Some(z) = get_prop(&v, "zoom").as_f64() {
                        self.settings.zoom = z;
                    }
                }
            }
        }
        if !self.models.by_id.contains_key(&self.settings.model) {
            self.settings.model = "FY505".to_string();
        }
        if !(self.settings.zoom >= 0.5 && self.settings.zoom <= 3.0) {
            self.settings.zoom = 1.0;
        }
    }

    fn save_settings(&self) {
        let obj = Object::new();
        set_prop(obj.as_ref(), "model", JsValue::from_str(&self.settings.model));
        set_prop(obj.as_ref(), "theme", JsValue::from_str(&self.settings.theme));
        set_prop(
            obj.as_ref(),
            "sound",
            JsValue::from_bool(self.settings.sound),
        );
        set_prop(obj.as_ref(), "trim", JsValue::from_bool(self.settings.trim));
        set_prop(
            obj.as_ref(),
            "zoom",
            JsValue::from_f64(self.settings.zoom),
        );
        if let Ok(text) = js_sys::JSON::stringify(obj.as_ref()) {
            if let Some(storage) = win_window().local_storage().ok().flatten() {
                let _ = storage.set_item(LS_UI, text.as_string().unwrap_or_default().as_str());
            }
        }
    }

    fn apply_theme(&self) {
        let _ = document()
            .document_element()
            .map(|e| e.set_attribute("data-theme", &self.settings.theme));
    }

    pub fn warn_once(&mut self, tag: &str, err: &str) {
        if self.warn_budget == 0 {
            return;
        }
        self.warn_budget -= 1;
        web_sys::console::warn_1(&JsValue::from_str(&format!(
            "[classwiz] {tag}: {err}"
        )));
        if self.warn_budget == 0 {
            web_sys::console::warn_1(&JsValue::from_str(
                "[classwiz] further warnings suppressed",
            ));
        }
    }

    /* ------------------------------------------------------------------ lcd */

    fn size_canvas(&mut self) {
        let rect = self.screen_el.get_bounding_client_rect();
        let dpr = win_window().device_pixel_ratio();
        let mut cw = (rect.width() * dpr).round();
        if !(cw > 0.0) {
            return;
        }
        cw = clamp(cw, LCD_W as f64, (LCD_W * 8) as f64);
        let ch = (cw * self.lcd_rows as f64 / LCD_W as f64).round();
        if self.lcd_canvas.width() as f64 != cw || self.lcd_canvas.height() as f64 != ch {
            self.lcd_canvas.set_width(cw as u32);
            self.lcd_canvas.set_height(ch as u32);
            self.blit();
        }
    }

    fn draw_pixels(&mut self) {
        let rows = self.lcd_rows;
        let n = LCD_W * rows;
        for i in 0..n {
            let lv = self.last_pixels[i] as usize;
            let o = i * 4;
            if lv == 0 {
                self.img_buf[o + 3] = 0;
                continue;
            }
            let c = PALETTE.get(lv).copied().unwrap_or(PALETTE[3]);
            self.img_buf[o] = c[0];
            self.img_buf[o + 1] = c[1];
            self.img_buf[o + 2] = c[2];
            self.img_buf[o + 3] = 255;
        }
        let data = get_prop(self.img_data.as_ref(), "data");
        let view = Uint8Array::new_with_byte_offset_and_length(
            &get_prop(&data, "buffer").unchecked_into::<js_sys::ArrayBuffer>(),
            0,
            (n * 4) as u32,
        );
        view.set(&Uint8Array::from(&self.img_buf[..n * 4]), 0);
        let f: Function = get_prop(self.off_ctx.as_ref(), "putImageData")
            .dyn_into()
            .expect("putImageData");
        let _ = f.call3(
            self.off_ctx.as_ref(),
            self.img_data.as_ref(),
            &JsValue::from_f64(0.0),
            &JsValue::from_f64(0.0),
        );
        self.blit();
        self.last_paint_at = now_ms();
        if self.key_at > 0.0 {
            self.last_key_latency = self.last_paint_at - self.key_at;
            self.key_at = 0.0;
        }
    }

    fn blit(&mut self) {
        let w = self.lcd_canvas.width() as f64;
        let h = self.lcd_canvas.height() as f64;
        self.lcd_ctx.clear_rect(0.0, 0.0, w, h);
        self.lcd_ctx.set_image_smoothing_enabled(false);
        let _ = self
            .lcd_ctx
            .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                &self.off_canvas,
                0.0,
                0.0,
                LCD_W as f64,
                self.lcd_rows as f64,
                0.0,
                0.0,
                w,
                h,
            );
    }

    fn pixels_changed(&self, px: &[u8]) -> bool {
        let n = LCD_W * self.lcd_rows;
        let m = n.min(px.len()).min(self.last_pixels.len());
        for i in 0..m {
            if px[i] != self.last_pixels[i] {
                return true;
            }
        }
        false
    }

    fn set_loading(&self, dim: bool) {
        let _ = self.screen_el.class_list().toggle("loading");
        if dim {
            let _ = self.screen_el.class_list().add_1("loading");
        }
    }

    /* ----------------------------------------------------------------- status */

    fn set_status(&mut self, text: &str, kind: &str) {
        if self.status_el.text_content().as_deref() == Some(text)
            && self.boot_el.get_attribute("data-kind").as_deref().unwrap_or("") == kind
        {
            return;
        }
        self.status_el.set_text_content(Some(text));
        let _ = self.boot_el.set_attribute("data-kind", kind);
        let _ = self.boot_el.class_list().toggle("err");
        if kind == "err" {
            let _ = self.boot_el.class_list().add_1("err");
        }
        let dot_class = match kind {
            "wait" | "ok" | "err" => kind,
            _ => "",
        };
        let _ = self.dot_el.set_attribute("class", dot_class);
    }

    fn clear_watchdog(&mut self) {
        if let Some(h) = self.watchdog.take() {
            clear_timeout(h);
        }
    }

    fn start_watchdog(&mut self, token: u32) {
        self.clear_watchdog();
        let handle = set_timeout_once(30000, move || {
            let fire = try_with_app(|a| {
                if token == a.boot_token && !a.running {
                    a.set_status(
                        "Still starting after 30 s — boot appears to have failed.",
                        "err",
                    );
                    a.show_errbar(true, Some("The engine did not start within 30 seconds."));
                    true
                } else {
                    false
                }
            });
            let _ = fire;
        });
        self.watchdog = Some(handle);
    }

    fn toast(&mut self, msg: &str) {
        if self.toast_el.is_none() {
            if let Ok(el) = document().create_element("div") {
                if let Ok(el) = el.dyn_into::<HtmlElement>() {
                    el.set_id("toast");
                    let _ = el.set_attribute("role", "status");
                    let _ = el.set_attribute("aria-live", "polite");
                    self.toast_el = Some(el);
                }
            }
            if let Some(el) = &self.toast_el {
                let body = document().body();
                if let Some(body) = body {
                    let _ = body.append_child(el.as_ref());
                }
            }
        }
        if let Some(el) = &self.toast_el {
            el.set_text_content(Some(msg));
            let _ = el.style().set_property("opacity", "1");
        }
        if let Some(t) = self.toast_timer.take() {
            clear_timeout(t);
        }
        let handle = set_timeout_once(2600, || {
            let _ = try_with_app(|a| {
                if let Some(el) = &a.toast_el {
                    let _ = el.style().set_property("opacity", "0");
                }
            });
        });
        self.toast_timer = Some(handle);
    }

    fn ensure_errbar(&mut self) {
        if self.errbar.is_some() {
            return;
        }
        let Ok(el) = document().create_element("div") else {
            return;
        };
        let Ok(errbar) = el.dyn_into::<HtmlElement>() else {
            return;
        };
        errbar.set_id("errbar");
        let _ = errbar.set_attribute("role", "alert");
        errbar.set_hidden(true);

        let msg = document()
            .create_element("span")
            .ok()
            .expect("span");
        let _ = errbar.append_child(&msg);

        if let Ok(btn_el) = document().create_element("button") {
            if let Some(btn) = btn_el.dyn_ref::<HtmlElement>() {
                let _ = btn.set_attribute("type", "button");
                btn.set_text_content(Some("Retry"));
                let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
                    restart_engine();
                });
                let _ = btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
                cb.forget();
                let _ = errbar.append_child(btn.as_ref());
            }
        }

        if let Some(body) = document().body() {
            let _ = body.append_child(errbar.as_ref());
        }
        self.err_msg = Some(msg);
        self.errbar = Some(errbar);
    }

    fn show_errbar(&mut self, show: bool, msg: Option<&str>) {
        self.ensure_errbar();
        if let (Some(m), Some(el)) = (msg, &self.err_msg) {
            el.set_text_content(Some(m));
        }
        if let Some(b) = &self.errbar {
            b.set_hidden(!show);
        }
    }

    /* ------------------------------------------------------------- key sound */

    fn click_sound(&mut self) {
        if !self.settings.sound {
            return;
        }
        let mut err: Option<String> = None;
        if self.actx.is_none() {
            match web_sys::AudioContext::new() {
                Ok(ctx) => self.actx = Some(ctx),
                Err(e) => err = Some(format!("{e:?}")),
            }
        }
        if err.is_none() {
            if let Some(ctx) = self.actx.as_ref() {
                let r: Result<(), JsValue> = (|| {
                    if get_prop(ctx.as_ref(), "state").as_string().as_deref() == Some("suspended") {
                        let _ = ctx.resume();
                    }
                    let osc = ctx.create_oscillator()?;
                    let g = ctx.create_gain()?;
                    osc.set_type(OscillatorType::Square);
                    osc.frequency().set_value(1320.0);
                    let t = ctx.current_time();
                    let gain = g.gain();
                    gain.set_value_at_time(0.0001, t)?;
                    gain.exponential_ramp_to_value_at_time(0.045, t + 0.004)?;
                    gain.exponential_ramp_to_value_at_time(0.0001, t + 0.05)?;
                    osc.connect_with_audio_node(&g)?;
                    g.connect_with_audio_node(&ctx.destination())?;
                    osc.start_with_when(t)?;
                    osc.stop_with_when(t + 0.06)?;
                    Ok(())
                })();
                if let Err(e) = r {
                    err = Some(format!("{e:?}"));
                }
            }
        }
        if let Some(e) = err {
            self.warn_once("sound", &e);
        }
    }

    /* --------------------------------------------------------------- keypad */

    fn pretty_key_name(n: &str) -> String {
        let mapped = match n {
            "[SHIFT]" => Some("SHIFT"),
            "[ALPHA]" => Some("ALPHA"),
            "[AC]" => Some("AC"),
            "[DEL]" => Some("DEL"),
            "[EXE]" => Some("EXE"),
            "[=]" => Some("equals"),
            "[+]" => Some("plus"),
            "[-]" => Some("minus"),
            "[*]" => Some("times"),
            "[/]" => Some("divide"),
            "[(]" => Some("open bracket"),
            "[)]" => Some("close bracket"),
            "[.]" => Some("decimal point"),
            "[x^2]" => Some("x squared"),
            "[^]" => Some("power"),
            "[Square Root]" => Some("square root"),
            "[sin]" => Some("sin"),
            "[cos]" => Some("cos"),
            "[tan]" => Some("tan"),
            "[ln]" => Some("natural log"),
            "[log(a,b)]" => Some("log"),
            "[Integral]" => Some("integral"),
            "[Ans]" => Some("Ans"),
            "[STO]" => Some("STO"),
            "[M+]" => Some("M plus"),
            "[CALC]" => Some("CALC"),
            "[MENU]" => Some("MENU"),
            "[HOME]" => Some("HOME"),
            "[ON]" => Some("ON"),
            "[OPTN]" => Some("OPTN"),
            "[CATALOG]" => Some("CATALOG"),
            "[TOOLS]" => Some("TOOLS"),
            "[BACK]" => Some("BACK"),
            "[VARIABLE]" => Some("variable"),
            "[FUNCTION]" => Some("f x"),
            "[SETTINGS]" => Some("SETTINGS"),
            "[FORMAT]" => Some("FORMAT"),
            "[S<>D]" => Some("S to D"),
            "[d/c]" => Some("fraction"),
            "[*10^x]" => Some("times ten to the x"),
            "[Up]" => Some("up"),
            "[Down]" => Some("down"),
            "[Left]" => Some("left"),
            "[Right]" => Some("right"),
            "[PAGEUP]" => Some("page up"),
            "[PAGEDOWN]" => Some("page down"),
            _ => None,
        };
        if let Some(s) = mapped {
            return s.to_string();
        }
        if n.starts_with('[') && n.ends_with(']') && n.len() > 2 {
            return n[1..n.len() - 1].to_string();
        }
        n.to_string()
    }

    fn label_keys(&self, kp: &Element) {
        let Ok(list) = kp.query_selector_all("[data-ki]") else {
            return;
        };
        for el in to_element_array(list.as_ref()) {
            let ki = el.get_attribute("data-ki");
            let ko = el.get_attribute("data-ko");
            let (Some(ki), Some(ko)) = (ki, ko) else {
                continue;
            };
            let (Ok(ki_n), Ok(ko_n)) = (ki.parse::<i32>(), ko.parse::<i32>()) else {
                continue;
            };
            let nm = self.name_rev.get(&(ki_n, ko_n));
            let _ = el.set_attribute("role", "button");
            let _ = el.set_attribute("tabindex", "0");
            let label = match nm {
                Some(n) => App::pretty_key_name(n),
                None => format!("key {ki} {ko}"),
            };
            let _ = el.set_attribute("aria-label", &label);
            if nm.is_some() {
                let _ = el.set_attribute("title", &label);
            }
        }
    }

    fn apply_model_ui(&mut self, id: &str) {
        let Some(m) = self.models.by_id.get(id) else {
            return;
        };
        let m: Model = m.clone();
        let _ = self
            .container
            .style()
            .set_property("background-image", &format!("url(\"{}\")", m.face));
        let _ = self
            .container
            .style()
            .set_property("width", &format!("{}px", m.size[0]));
        let _ = self
            .container
            .style()
            .set_property("height", &format!("{}px", m.size[1]));

        let kids = self.keypad_el.children();
        for i in 0..kids.length() {
            if let Some(el) = kids.item(i) {
                if let Some(h) = el.dyn_ref::<HtmlElement>() {
                    let _ = h.style().set_property("display", "none");
                }
            }
        }
        let kp_id = format!("keypad{}", m.ui);
        self.active_keypad = by_id(&kp_id);
        if let Some(kp) = &self.active_keypad {
            if let Some(h) = kp.dyn_ref::<HtmlElement>() {
                let _ = h.style().set_property("display", "");
            }
        }

        self.lcd_rows = if self.settings.trim { 61 } else { 63 };
        let _ = self
            .screen_el
            .style()
            .set_property("left", &format!("{}px", m.screen[0]));
        let _ = self
            .screen_el
            .style()
            .set_property("top", &format!("{}px", m.screen[1]));
        let _ = self
            .screen_el
            .style()
            .set_property("width", &format!("{}px", m.screen[2]));
        let _ = self.screen_el.style().set_property(
            "height",
            &format!(
                "{:.1}px",
                m.screen[2] * self.lcd_rows as f64 / LCD_W as f64
            ),
        );

        let _ = self.indicator_el.set_attribute("class", &m.ui);
        let _ = self
            .ind_ey
            .dyn_ref::<HtmlElement>()
            .map(|h| h.style().set_property("display", if m.ui == "EY" { "" } else { "none" }));
        let _ = self
            .ind_cy
            .dyn_ref::<HtmlElement>()
            .map(|h| h.style().set_property("display", if m.ui == "CY" { "" } else { "none" }));

        let group = if m.ui == "EY" {
            self.ind_ey.clone()
        } else {
            self.ind_cy.clone()
        };
        let children = group.children();
        let mut inds = Vec::new();
        for i in 0..children.length() {
            if let Some(el) = children.item(i) {
                if let Some(h) = el.dyn_ref::<HtmlElement>() {
                    let _ = h.style().set_property("opacity", "0");
                }
                inds.push(el);
            }
        }
        self.indicator_els = inds;
        self.indicator_names = m.indicators.clone();

        self.name_index = m.names.iter().cloned().collect();
        self.name_rev.clear();
        for (name, k) in &m.names {
            self.name_rev.entry((k[0], k[1])).or_insert_with(|| name.clone());
        }
        self.label_keys_active();

        document().set_title(&format!(
            "{} — {} {}",
            m.label, BUILD_NAME, BUILD_VERSION
        ));
    }

    fn label_keys_active(&self) {
        if let Some(kp) = &self.active_keypad {
            self.label_keys(kp);
        }
    }

    fn apply_indicators(&mut self, state: &str) {
        if state == self.last_sym {
            return;
        }
        self.last_sym = state.to_string();
        let bytes = state.as_bytes();
        let n = bytes.len().min(self.indicator_els.len());
        for (i, el) in self.indicator_els.iter().enumerate() {
            let opacity = if i < n && bytes[i] == b'1' { "1" } else { "0" };
            if let Some(h) = el.dyn_ref::<HtmlElement>() {
                let _ = h.style().set_property("opacity", opacity);
            }
        }
    }

    /* --------------------------------------------------------------- layout */

    fn layout(&mut self) {
        let Some(id) = self.current_id.clone() else {
            return;
        };
        let Some(m) = self.models.by_id.get(&id) else {
            return;
        };
        let size = m.size;
        let bar = self.topbar_el.offset_height() as f64;
        let root = document().document_element().map(|e| e.dyn_ref::<HtmlElement>().cloned()).flatten();
        let vw = root.as_ref().map(|r| r.client_width() as f64).unwrap_or(0.0);
        let vh = root.as_ref().map(|r| r.client_height() as f64).unwrap_or(0.0);
        let avail_w = (vw - 16.0).max(120.0);
        let avail_h = (vh - bar - 16.0).max(120.0);
        self.fit_scale = (avail_w / size[0]).min(avail_h / size[1]);
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.apply_transform();
    }

    fn apply_transform(&mut self) {
        let Some(id) = self.current_id.clone() else {
            return;
        };
        let Some(m) = self.models.by_id.get(&id) else {
            return;
        };
        let size = m.size;
        let bar = self.topbar_el.offset_height() as f64;
        let root = document().document_element().map(|e| e.dyn_ref::<HtmlElement>().cloned()).flatten();
        let vw = root.as_ref().map(|r| r.client_width() as f64).unwrap_or(0.0);
        let vh = root.as_ref().map(|r| r.client_height() as f64).unwrap_or(0.0);
        let s = clamp(self.fit_scale * self.settings.zoom, 0.12, 6.0);
        let w = size[0] * s;
        let h = size[1] * s;
        let x = clamp((vw - w) / 2.0 + self.pan_x, -(w - 48.0), vw - 48.0);
        let y = clamp(
            bar + (vh - bar - h) / 2.0 + self.pan_y,
            bar - (h - 48.0),
            vh - 48.0,
        );
        let _ = self.container.style().set_property(
            "transform",
            &format!("translate({x:.1}px,{y:.1}px) scale({s:.4})"),
        );
        self.size_canvas();
    }

    /* ---------------------------------------------------------------- chips */

    fn build_chips(&mut self) {
        self.chips_el.set_inner_html("");
        let ids = self.models.order.clone();
        for id in ids {
            let label = self
                .models
                .by_id
                .get(&id)
                .map(|m| m.label.clone())
                .unwrap_or_default();
            let on = self.current_id.as_deref() == Some(id.as_str());
            let Ok(el) = document().create_element("button") else {
                continue;
            };
            let Ok(btn) = el.dyn_into::<HtmlElement>() else {
                continue;
            };
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("data-model", &id);
            let class = if on { "chip on" } else { "chip" };
            let _ = btn.set_attribute("class", class);
            let _ = btn.set_attribute("aria-pressed", if on { "true" } else { "false" });
            btn.set_text_content(Some(&label));
            let _ = btn.set_attribute("title", &id);
            let _ = self.chips_el.append_child(btn.as_ref());
        }
    }

    /* ---------------------------------------------------------------- panel */

    fn build_panel(&mut self) {
        self.panel_el.set_inner_html(&panel_html());

        let panel = self.panel_el.clone();
        let click = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(btn) = target.and_then(|t| closest(&t, "button[data-act]")) else {
                return;
            };
            let Some(act) = btn.get_attribute("data-act") else {
                return;
            };
            match act.as_str() {
                "reset" => reset_model(),
                "zoomout" => with_app(|a| a.set_zoom(a.settings.zoom - 0.25)),
                "zoomin" => with_app(|a| a.set_zoom(a.settings.zoom + 0.25)),
                "fit" => with_app(|a| a.set_zoom(1.0)),
                "full" => toggle_fullscreen(),
                "copy" => copy_screen(),
                "selftest" => self_test(),
                "restart" => restart_engine(),
                _ => {}
            }
        });
        let _ = panel
            .add_event_listener_with_callback("click", click.as_ref().unchecked_ref());
        click.forget();

        let panel2 = self.panel_el.clone();
        let change = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(target) = target else {
                return;
            };
            let opt = target.get_attribute("data-opt").unwrap_or_default();
            let input = target.dyn_ref::<HtmlInputElement>();
            let on = input.map(|i| i.checked()).unwrap_or(false);
            match opt.as_str() {
                "sound" => with_app(|a| {
                    a.settings.sound = on;
                    if on {
                        a.click_sound();
                    }
                    a.save_settings();
                }),
                "trim" => with_app(|a| {
                    a.settings.trim = on;
                    if let Some(id) = a.current_id.clone() {
                        a.apply_model_ui(&id);
                        a.layout();
                        a.force_paint = true;
                    }
                    a.save_settings();
                }),
                _ => {}
            }
        });
        let _ = panel2
            .add_event_listener_with_callback("change", change.as_ref().unchecked_ref());
        change.forget();
    }

    fn build_tools(&mut self) {
        if by_id("tools").is_some() {
            return;
        }
        let Ok(el) = document().create_element("div") else {
            return;
        };
        let Ok(tools) = el.dyn_into::<HtmlElement>() else {
            return;
        };
        tools.set_id("tools");

        // theme
        if let Some(b) = add_toolbar_button(&tools, "\u{25D1}", "Toggle light / dark", || {
            with_app(|a| {
                a.settings.theme = if a.settings.theme == "light" {
                    "dark".to_string()
                } else {
                    "light".to_string()
                };
                a.apply_theme();
                a.save_settings();
            });
        }) {
            self.sound_btn = self.sound_btn.take();
            let _ = b;
        }

        // key click
        if let Some(btn) = add_toolbar_button(&tools, "\u{266A}", "Toggle key click", || {
            with_app(|a| {
                a.settings.sound = !a.settings.sound;
                a.save_settings();
                if let Some(b) = &a.sound_btn {
                    let _ = b.style().set_property(
                        "opacity",
                        if a.settings.sound { "1" } else { ".55" },
                    );
                }
                if a.settings.sound {
                    a.click_sound();
                }
            });
        }) {
            let _ = btn.style().set_property(
                "opacity",
                if self.settings.sound { "1" } else { ".55" },
            );
            self.sound_btn = Some(btn);
        }

        add_toolbar_button(&tools, "\u{26F6}", "Fullscreen", toggle_fullscreen);

        if let Some(parent) = self.help_el.parent_node() {
            let _ = parent.insert_before(tools.as_ref(), Some(&self.help_el));
        } else {
            let _ = self.topbar_el.append_child(tools.as_ref());
        }
    }

    fn update_panel(&mut self) {
        let Some(id) = self.current_id.clone() else {
            return;
        };
        let Some(m) = self.models.by_id.get(&id) else {
            return;
        };
        if let Some(info) = by_id("pinfo") {
            info.set_inner_html(&format!(
                "{} · ROM <code>{}</code> · screen {}×{}",
                m.label, id, LCD_W, self.lcd_rows
            ));
        }
        if let Some(z) = by_id("pzoom") {
            z.set_text_content(Some(&format!("{}%", (self.settings.zoom * 100.0).round())));
        }
        if let Ok(Some(s)) = self.panel_el.query_selector("input[data-opt=\"sound\"]") {
            if let Some(i) = s.dyn_ref::<HtmlInputElement>() {
                i.set_checked(self.settings.sound);
            }
        }
        if let Ok(Some(t)) = self.panel_el.query_selector("input[data-opt=\"trim\"]") {
            if let Some(i) = t.dyn_ref::<HtmlInputElement>() {
                i.set_checked(self.settings.trim);
            }
        }
    }

    fn set_zoom(&mut self, z: f64) {
        self.settings.zoom = clamp((z * 100.0).round() / 100.0, 0.75, 2.5);
        self.save_settings();
        self.apply_transform();
        self.update_panel();
    }

    /* ---------------------------------------------------------------- input */

    fn resolve_key(&self, key: &str) -> Option<[i32; 2]> {
        let candidates = kbmapping(key)?;
        for name in candidates {
            if let Some(k) = self.name_index.get(*name) {
                return Some(*k);
            }
        }
        None
    }

    fn press_key(&mut self, ki: i32, ko: i32, flash_ms: i32) {
        if !self.running {
            return;
        }
        let Some(entry) = self.current.clone() else {
            return;
        };
        entry.engine.set_key(ki, ko);
        self.key_at = now_ms();
        self.kick_tick();
        self.click_sound();
        if flash_ms != 0 {
            let delay = if flash_ms > 0 { flash_ms } else { 110 };
            if let Some(kp) = &self.active_keypad {
                let sel = format!("[data-ki=\"{ki}\"][data-ko=\"{ko}\"]");
                if let Ok(Some(el)) = kp.query_selector(&sel) {
                    let _ = el.class_list().add_1("active");
                    set_timeout_once(delay, move || {
                        let _ = el.class_list().remove_1("active");
                    });
                }
            }
        }
    }

    fn press_key_by_name(&mut self, name: &str) -> bool {
        let Some(k) = self.name_index.get(name).copied() else {
            return false;
        };
        self.press_key(k[0], k[1], 110);
        true
    }

    fn clear_highlights(&self) {
        if let Ok(list) = self.keypad_el.query_selector_all(".active") {
            for el in to_element_array(list.as_ref()) {
                let _ = el.class_list().remove_1("active");
            }
        }
    }

    fn wire_events(&mut self) {
        let win = win_window();
        let doc = document();

        // keypad pointerdown
        let keypad_target: EventTarget = self.keypad_el.clone().into();
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(el) = target.and_then(|t| closest(&t, "[data-ki]")) else {
                return;
            };
            let (Some(ki), Some(ko)) = (
                el.get_attribute("data-ki"),
                el.get_attribute("data-ko"),
            ) else {
                return;
            };
            let (Ok(ki), Ok(ko)) = (ki.parse::<i32>(), ko.parse::<i32>()) else {
                return;
            };
            if let Some(h) = el.dyn_ref::<HtmlElement>() {
                let _ = h.focus();
            }
            let _ = el.class_list().add_1("active");
            with_app(|a| a.press_key(ki, ko, 0));
        });
        let _ = keypad_target
            .add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
        cb.forget();

        // clear highlights
        let doc_ev: EventTarget = doc.clone().into();
        let win_ev: EventTarget = win.clone().into();
        let highlight_targets: [(EventTarget, &str); 4] = [
            (doc_ev.clone(), "pointerup"),
            (doc_ev.clone(), "pointercancel"),
            (win_ev.clone(), "blur"),
            (win_ev.clone(), "keyup"),
        ];
        for (target, name) in highlight_targets {
            let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
                let _ = try_with_app(|a| a.clear_highlights());
            });
            let _ = target.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref());
            cb.forget();
        }

        // keypad keydown (Enter / Space on a focused key)
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(el) = target.and_then(|t| closest(&t, "[data-ki]")) else {
                return;
            };
            let key = event.key();
            if key != "Enter" && key != " " && key != "Spacebar" {
                return;
            }
            event.prevent_default();
            event.stop_propagation();
            let (Some(ki), Some(ko)) = (
                el.get_attribute("data-ki"),
                el.get_attribute("data-ko"),
            ) else {
                return;
            };
            let (Ok(ki), Ok(ko)) = (ki.parse::<i32>(), ko.parse::<i32>()) else {
                return;
            };
            with_app(|a| a.press_key(ki, ko, 120));
        });
        let _ = keypad_target
            .add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
        cb.forget();

        // window keydown: keyboard map
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            if event.ctrl_key() || event.alt_key() || event.meta_key() {
                return;
            }
            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
            if let Some(t) = &target {
                if closest(t, "[data-ki]").is_some() {
                    return;
                }
                if closest(
                    t,
                    "button,select,input,textarea,summary,a,[contenteditable]",
                )
                .is_some()
                {
                    return;
                }
            }
            let key = event.key();
            if key == "Tab" {
                return;
            }
            if key == "Escape" {
                let help = by_id("help");
                if let Some(h) = help.and_then(|e| e.dyn_into::<HtmlDetailsElement>().ok()) {
                    if h.open() {
                        h.set_open(false);
                        return;
                    }
                }
            }
            let mut k = with_app(|a| a.resolve_key(&key));
            if k.is_none() {
                if let Some(base) = base_key_from_code(&event.code()) {
                    k = with_app(|a| a.resolve_key(&base));
                }
            }
            let Some(k) = k else {
                return;
            };
            if event.repeat() && !is_repeatable(&key) {
                event.prevent_default();
                return;
            }
            event.prevent_default();
            let code = event.code();
            if event.shift_key()
                && (code.starts_with("Digit") || code.starts_with("Numpad") || code.starts_with("Key"))
            {
                with_app(|a| {
                    a.press_key_by_name("[SHIFT]");
                });
            }
            with_app(|a| a.press_key(k[0], k[1], 110));
        });
        let win_target: EventTarget = win.clone().into();
        let _ = win_target
            .add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
        cb.forget();

        // wheel: scroll menus
        let wheel_cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let _ = try_with_app(|a| {
                if !a.running || a.name_index.is_empty() {
                    return;
                }
                e.prevent_default();
                let dy = get_prop(e.as_ref(), "deltaY").as_f64().unwrap_or(0.0);
                a.wheel_acc += dy;
                const STEP: f64 = 42.0;
                let mut guard = 0;
                while a.wheel_acc.abs() >= STEP && guard < 6 {
                    guard += 1;
                    let up = a.wheel_acc < 0.0;
                    a.wheel_acc -= if up { -STEP } else { STEP };
                    a.press_key_by_name(if up { "[Up]" } else { "[Down]" });
                }
            });
        });
        let container_target: EventTarget = self.container.clone().into();
        {
            let add: Function = get_prop(container_target.as_ref(), "addEventListener")
                .dyn_into()
                .unwrap();
            let opts = Object::new();
            set_prop(opts.as_ref(), "passive", JsValue::from_bool(false));
            let _ = add.call3(
                container_target.as_ref(),
                &JsValue::from_str("wheel"),
                wheel_cb.as_ref(),
                opts.as_ref(),
            );
        }
        wheel_cb.forget();

        // pan when zoomed
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
            if let Some(t) = &target {
                if closest(t, "[data-ki]").is_some() {
                    return;
                }
            }
            let pid = e.pointer_id();
            let x = e.client_x() as f64;
            let y = e.client_y() as f64;
            let capture = with_app(|a| {
                if a.settings.zoom <= 1.001 {
                    return None;
                }
                a.drag = Some(Drag {
                    x,
                    y,
                    px: a.pan_x,
                    py: a.pan_y,
                    id: pid,
                });
                Some(a.container.clone())
            });
            if let Some(container) = capture {
                let _ = container.set_pointer_capture(pid);
            }
        });
        let _ = container_target
            .add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
        cb.forget();

        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let pid = e.pointer_id();
            let (x, y) = (e.client_x() as f64, e.client_y() as f64);
            with_app(|a| {
                let Some(d) = &a.drag else {
                    return;
                };
                if d.id != pid {
                    return;
                }
                a.pan_x = d.px + (x - d.x);
                a.pan_y = d.py + (y - d.y);
                a.apply_transform();
            });
        });
        let _ = container_target
            .add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref());
        cb.forget();

        for name in ["pointerup", "pointercancel"] {
            let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
                with_app(|a| a.drag = None);
            });
            let _ = container_target.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref());
            cb.forget();
        }

        // resize / orientation / visual viewport
        let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
            with_app(|a| a.layout());
        });
        let _ = win_target.add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        cb.forget();

        let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
            set_timeout_once(120, || {
                with_app(|a| a.layout());
            });
        });
        let _ = win_target.add_event_listener_with_callback(
            "orientationchange",
            cb.as_ref().unchecked_ref(),
        );
        cb.forget();

        let vv = get_prop(win.as_ref(), "visualViewport");
        if !vv.is_null() && !vv.is_undefined() {
            if let Ok(add) = get_prop(&vv, "addEventListener").dyn_into::<Function>() {
                let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
                    with_app(|a| a.layout());
                });
                let _ = add.call2(&vv, &JsValue::from_str("resize"), cb.as_ref());
                cb.forget();
            }
        }

        // visibility: repaint on return
        let doc_target: EventTarget = doc.clone().into();
        let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
            if !document().hidden() {
                with_app(|a| {
                    a.force_paint = true;
                    a.schedule_tick();
                });
            }
        });
        let _ = doc_target
            .add_event_listener_with_callback("visibilitychange", cb.as_ref().unchecked_ref());
        cb.forget();

        // help open / close
        let help_target: EventTarget = self.help_el.clone().into();
        let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
            if let Some(h) = by_id("help").and_then(|e| e.dyn_into::<HtmlDetailsElement>().ok()) {
                if h.open() {
                    with_app(|a| a.update_panel());
                }
            }
        });
        let _ = help_target.add_event_listener_with_callback("toggle", cb.as_ref().unchecked_ref());
        cb.forget();

        let root: EventTarget = doc
            .document_element()
            .map(|e| e.dyn_into::<EventTarget>())
            .unwrap_or(Ok(doc.clone().into()))
            .unwrap();
        let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let help = by_id("help");
            let Some(help) = help else {
                return;
            };
            let open = help
                .dyn_ref::<HtmlDetailsElement>()
                .map(|h| h.open())
                .unwrap_or(false);
            if !open {
                return;
            }
            let target = e.target().and_then(|t| t.dyn_into::<Node>().ok());
            if let Some(t) = target {
                if help.contains(Some(&t)) {
                    return;
                }
            }
            if let Some(h) = help.dyn_ref::<HtmlDetailsElement>() {
                h.set_open(false);
            }
        });
        let _ = root.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();

        // chips: delegated click
        let chips_target: EventTarget = self.chips_el.clone().into();
        let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(btn) = target.and_then(|t| closest(&t, "button[data-model]")) else {
                return;
            };
            let Some(id) = btn.get_attribute("data-model") else {
                return;
            };
            let is_current = with_app(|a| a.current_id.as_deref() == Some(id.as_str()));
            if is_current {
                if let Some(h) = btn.dyn_ref::<HtmlElement>() {
                    let _ = h.blur();
                }
            } else {
                start_model(id, false);
            }
        });
        let _ = chips_target
            .add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    /* ------------------------------------------------------------- polling */

    fn kick_tick(&mut self) {
        self.activity_until = now_ms() + 600.0;
        if let Some(h) = self.tick_timer.take() {
            clear_timeout(h);
        }
        self.schedule_tick();
    }

    fn schedule_tick(&mut self) {
        if self.tick_timer.is_some() {
            return;
        }
        let hot = now_ms() < self.activity_until;
        let delay = if document().hidden() {
            500
        } else if hot {
            3
        } else if self.frame_cost > 14.0 {
            33
        } else {
            16
        };
        let h = set_timeout_once(delay, || {
            let _ = try_with_app(|a| {
                a.tick_timer = None;
            });
            tick();
        });
        self.tick_timer = Some(h);
    }

    fn update_hud(&mut self) {
        self.hud_frames += 1;
        let t = now_ms();
        if t - self.hud_t0 < 500.0 {
            return;
        }
        let fps = (self.hud_frames as f64 * 1000.0 / (t - self.hud_t0)).round();
        self.hud_frames = 0;
        self.hud_t0 = t;
        if let Some(el) = &self.hud_el {
            el.set_text_content(Some(&format!(
                "poll {:.1} ms · {} ticks/s · {} rows · {} engine(s)",
                self.frame_cost,
                fps,
                self.lcd_rows,
                self.pool.len()
            )));
        }
    }

    fn toggle_hud(&mut self, on: bool) {
        if on && self.hud_el.is_none() {
            if let Ok(el) = document().create_element("div") {
                if let Ok(el) = el.dyn_into::<HtmlElement>() {
                    el.set_id("hud");
                    let _ = el.set_attribute(
                        "style",
                        "position:fixed;left:8px;bottom:8px;z-index:50;font:11px ui-monospace,monospace;color:#9fe6b0;background:rgba(0,0,0,.72);padding:4px 7px;border-radius:6px;pointer-events:none",
                    );
                    if let Some(body) = document().body() {
                        let _ = body.append_child(el.as_ref());
                    }
                    self.hud_el = Some(el);
                }
            }
        }
        if !on {
            if let Some(el) = self.hud_el.take() {
                let _ = el.remove();
            }
        }
    }

    /* ----------------------------------------------------------- pre-warm */

    fn schedule_pre_warm(&mut self) {
        if self.warm_busy {
            return;
        }
        let mem = get_prop(win_window().navigator().as_ref(), "deviceMemory")
            .as_f64()
            .unwrap_or(8.0);
        let cores = get_prop(win_window().navigator().as_ref(), "hardwareConcurrency")
            .as_f64()
            .unwrap_or(8.0);
        if mem <= 2.0 || cores < 4.0 {
            return;
        }
        let pending: Vec<String> = self
            .models
            .order
            .iter()
            .filter(|id| !self.pool.contains_key(*id) && self.current_id.as_deref() != Some(id.as_str()))
            .cloned()
            .collect();
        if pending.is_empty() {
            return;
        }
        self.warm_busy = true;
        spawn_local(async move {
            sleep(700).await;
            with_app(|a| {
                a.warm_busy = false;
            });
            let id = pending[0].clone();
            let skip = with_app(|a| {
                a.pool.contains_key(&id) || a.current_id.as_deref() == Some(id.as_str())
            });
            if skip {
                with_app(|a| a.schedule_pre_warm());
                return;
            }
            let t0 = now_ms();
            match spawn_engine(&id).await {
                Ok(entry) => {
                    let ver_now = with_app(|a| a.engine_info.ver.clone());
                    let dup = with_app(|a| {
                        if a.pool.contains_key(&id) {
                            true
                        } else {
                            *entry.frame.borrow_mut() = Some(vec![0; LCD_PIXELS]);
                            *entry.info.borrow_mut() = EngineInfo {
                                ms: (now_ms() - t0).round(),
                                ver: ver_now.clone(),
                                rom: String::new(),
                            };
                            a.pool.insert(id.clone(), entry.clone());
                            false
                        }
                    });
                    if dup {
                        entry.engine.terminate();
                        with_app(|a| a.schedule_pre_warm());
                        return;
                    }
                    // grab the first frame and ROM name
                    if let Ok(Some(f)) = entry.engine.get_frame().await {
                        if let Some(slot) = entry.frame.borrow_mut().as_mut() {
                            *slot = f.p;
                        }
                    }
                    if let Ok(rom) = entry.engine.rom_version().await {
                        entry.info.borrow_mut().rom = rom;
                    }
                    with_app(|a| a.schedule_pre_warm());
                }
                Err(e) => {
                    with_app(|a| a.warn_once(&format!("prewarm {id}"), &e));
                    with_app(|a| a.schedule_pre_warm());
                }
            }
        });
    }
}

/* ------------------------------------------------------------ toolbar button */

fn add_toolbar_button(
    parent: &HtmlElement,
    label: &str,
    title: &str,
    on_click: impl Fn() + 'static,
) -> Option<HtmlElement> {
    let el = document().create_element("button").ok()?;
    let b = el.dyn_into::<HtmlElement>().ok()?;
    let _ = b.set_attribute("type", "button");
    b.set_text_content(Some(label));
    let _ = b.set_attribute("title", title);
    let _ = b.set_attribute("aria-label", title);
    let cb = Closure::<dyn FnMut(Event)>::new(move |_e: Event| on_click());
    let _ = b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
    cb.forget();
    let _ = parent.append_child(b.as_ref());
    Some(b)
}

/* ----------------------------------------------------------------- panel HTML */

fn panel_html() -> String {
    [
        format!("<b>{BUILD_NAME} <span style=\"opacity:.6\">{BUILD_VERSION}</span></b>"),
        "<div class=\"muted\" id=\"pinfo\">…</div>".to_string(),
        "<hr>".to_string(),
        "<b>Memory</b>".to_string(),
        "<div class=\"muted\">Every model keeps its own engine alive while this tab is open, so switching models never loses your work and switching back is instant.</div>".to_string(),
        "<div class=\"row\">".to_string(),
        "  <button type=\"button\" data-act=\"reset\">Reset this model</button>".to_string(),
        "  <button type=\"button\" data-act=\"restart\">Restart engine</button>".to_string(),
        "</div>".to_string(),
        "<hr>".to_string(),
        "<b>Display</b>".to_string(),
        "<div class=\"row\">".to_string(),
        "  <button type=\"button\" data-act=\"zoomout\" aria-label=\"Zoom out\">−</button>".to_string(),
        "  <span id=\"pzoom\" class=\"muted\">100%</span>".to_string(),
        "  <button type=\"button\" data-act=\"zoomin\" aria-label=\"Zoom in\">+</button>".to_string(),
        "  <button type=\"button\" data-act=\"fit\">Fit</button>".to_string(),
        "  <button type=\"button\" data-act=\"full\">Fullscreen</button>".to_string(),
        "</div>".to_string(),
        "<div class=\"row\"><label><input type=\"checkbox\" data-opt=\"trim\"> Use 61 LCD rows</label></div>".to_string(),
        "<div class=\"row\"><label><input type=\"checkbox\" data-opt=\"sound\"> Key click</label></div>".to_string(),
        "<hr>".to_string(),
        "<b>Tools</b>".to_string(),
        "<div class=\"row\">".to_string(),
        "  <button type=\"button\" data-act=\"copy\">Copy screen</button>".to_string(),
        "  <button type=\"button\" data-act=\"selftest\">Self-test</button>".to_string(),
        "</div>".to_string(),
        "<pre id=\"pout\" hidden></pre>".to_string(),
        "<hr>".to_string(),
        "<b>Keyboard</b>".to_string(),
        "<div><kbd>Enter</kbd>/<kbd>=</kbd> EXE · <kbd>Space</kbd> AC · <kbd>Esc</kbd> BACK</div>".to_string(),
        "<div><kbd>F1</kbd>/<kbd>q</kbd> SHIFT · <kbd>F2</kbd>/<kbd>a</kbd> ALPHA · <kbd>F3</kbd> MENU</div>".to_string(),
        "<div><kbd>F4</kbd> ON · <kbd>F5</kbd>/<kbd>o</kbd> OPTN · <kbd>Arrows</kbd> cursor</div>".to_string(),
        "<div><kbd>Shift</kbd> + key = second function · <kbd>Tab</kbd> moves focus normally</div>".to_string(),
        "<div class=\"muted\">Numpad works. Wheel scrolls menus. Drag the face to pan when zoomed.</div>".to_string(),
        "<hr>".to_string(),
        format!("<div class=\"muted\">Engine {BUILD_ENGINE} · AGPL-3.0 · firmware © CASIO COMPUTER CO., LTD.<br>For studying and learning only. Not a Casio product.</div>"),
    ]
    .join("")
}

/* ------------------------------------------------------------ keyboard maps */

fn kbmapping(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        " " => &["[AC]"],
        "F1" | "q" | "Q" => &["[SHIFT]"],
        "F2" | "a" | "A" => &["[ALPHA]", "[VARIABLE]"],
        "F3" | "Home" => &["[MENU]", "[HOME]"],
        "F4" => &["[ON]"],
        "F5" | "o" | "O" => &["[OPTN]", "[CATALOG]", "[TOOLS]"],
        "Escape" | "b" | "B" => &["[BACK]", "[AC]"],
        "=" => &["[=]", "[EXE]"],
        "Enter" => &["[EXE]", "[=]"],
        "Delete" | "Backspace" => &["[DEL]"],
        "ArrowUp" => &["[Up]"],
        "ArrowDown" => &["[Down]"],
        "ArrowLeft" => &["[Left]"],
        "ArrowRight" => &["[Right]"],
        "PageUp" => &["[PAGEUP]"],
        "PageDown" => &["[PAGEDOWN]"],
        "n" | "N" => &["[Ans]"],
        "g" | "G" => &["[FORMAT]", "[S<>D]"],
        "e" | "E" => &["[*10^x]"],
        "s" | "S" => &["[sin]"],
        "c" | "C" => &["[cos]"],
        "t" | "T" => &["[tan]"],
        "d" | "D" => &["[d/c]"],
        "r" | "R" => &["[Square Root]"],
        "i" | "I" => &["[x^2]"],
        "l" | "L" => &["[log(a,b)]"],
        "^" | "p" | "P" => &["[^]"],
        "h" | "H" => &["[ln]"],
        "w" | "W" => &["[SETTINGS]", "[MENU]"],
        "v" | "V" => &["[VARIABLE]", "[ALPHA]"],
        "u" | "U" => &["[TOOLS]", "[OPTN]"],
        "f" | "F" => &["[FUNCTION]"],
        "j" | "J" => &["[STO]"],
        "m" | "M" => &["[M+]"],
        "y" | "Y" => &["[Integral]"],
        "k" | "K" => &["[CALC]"],
        "(" => &["[(]"],
        ")" => &["[)]"],
        "+" => &["[+]"],
        "-" => &["[-]"],
        "*" => &["[*]"],
        "/" => &["[/]"],
        "." => &["[.]"],
        "0" => &["[0]"],
        "1" => &["[1]"],
        "2" => &["[2]"],
        "3" => &["[3]"],
        "4" => &["[4]"],
        "5" => &["[5]"],
        "6" => &["[6]"],
        "7" => &["[7]"],
        "8" => &["[8]"],
        "9" => &["[9]"],
        "x" | "X" => &["[x]"],
        _ => return None,
    })
}

fn is_repeatable(key: &str) -> bool {
    matches!(
        key,
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "PageUp" | "PageDown" | "Backspace" | "Delete"
    )
}

fn base_key_from_code(code: &str) -> Option<String> {
    if code.len() == 6 && code.starts_with("Digit") {
        let rest = &code[5..];
        if rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(rest.to_string());
        }
    }
    if code.len() == 7 && code.starts_with("Numpad") {
        let rest = &code[6..];
        if rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(rest.to_string());
        }
    }
    if code.len() == 4 && code.starts_with("Key") {
        let rest = &code[3..];
        if rest.chars().all(|c| c.is_ascii_uppercase()) {
            return Some(rest.to_ascii_lowercase());
        }
    }
    None
}

/* -------------------------------------------------------------- engine flow */

pub fn on_engine_dead(msg: &str) {
    let _ = try_with_app(|a| {
        if a.dead_reported {
            return;
        }
        a.dead_reported = true;
        a.running = false;
        a.set_status(msg, "err");
        a.show_errbar(
            true,
            Some(&format!(
                "{msg} The engine can be restarted without reloading."
            )),
        );
    });
}

fn drop_engine(entry: &Rc<EngineEntry>) {
    entry.engine.terminate();
}

pub fn start_model(id: String, force: bool) {
    spawn_local(async move {
        start_model_inner(id, force).await;
    });
}

async fn start_model_inner(id: String, force: bool) {
    let known = with_app(|a| a.models.by_id.contains_key(&id));
    if !known {
        return;
    }
    let already = with_app(|a| a.current_id.as_deref() == Some(id.as_str()) && a.running && !force);
    if already {
        return;
    }

    let (token, model) = with_app(|a| {
        a.boot_token += 1;
        let token = a.boot_token;
        a.current_id = Some(id.clone());
        a.running = false;
        a.dead_reported = false;
        a.settings.model = id.clone();
        a.save_settings();
        a.apply_model_ui(&id);
        a.build_chips();
        a.layout();
        a.clear_watchdog();
        a.show_errbar(false, None);
        let label = a
            .models
            .by_id
            .get(&id)
            .map(|m| m.label.clone())
            .unwrap_or_else(|| id.clone());
        (token, label)
    });

    // instant path: this model already has a live engine
    let cached = if force {
        None
    } else {
        with_app(|a| a.pool.get(&id).cloned())
    };
    if let Some(cached) = cached {
        with_app(|a| {
            a.current = Some(cached.clone());
            a.running = true;
            let frame = cached.frame.borrow().clone();
            a.last_pixels = frame.unwrap_or_else(|| vec![0; LCD_PIXELS]);
            a.last_sym.clear();
            a.force_paint = true;
            a.need_paint = false;
            a.draw_pixels();
            a.set_loading(false);
            a.engine_info = cached.info.borrow().clone();
            a.set_status(&format!("Running · {model} · ready"), "ok");
            a.kick_tick();
            a.update_panel();
            a.schedule_pre_warm();
        });
        return;
    }

    // slow path: paint the last known screen while the engine starts
    let stale = with_app(|a| a.pool.get(&id).and_then(|e| e.frame.borrow().clone()));
    with_app(|a| {
        if let Some(f) = stale {
            a.last_pixels = f;
            a.draw_pixels();
        } else {
            a.last_pixels.fill(0);
        }
        a.last_sym.clear();
        a.need_paint = false;
        a.force_paint = true;
        let _ = a.screen_el.class_list().add_1("loading");
        a.set_status(&format!("Loading {model}…"), "wait");
    });

    let t0 = now_ms();
    let mut attempt = 0;
    let mut ok = false;
    let mut last_err: Option<String> = None;

    while attempt < 2 && !ok {
        attempt += 1;
        with_app(|a| a.start_watchdog(token));
        match spawn_engine(&id).await {
            Ok(entry) => {
                let same = with_app(|a| {
                    if token != a.boot_token {
                        false
                    } else {
                        a.clear_watchdog();
                        true
                    }
                });
                if !same {
                    drop_engine(&entry);
                    return;
                }
                let mut ver = "?".to_string();
                if let Ok(v) = entry.engine.lib_version().await {
                    ver = v;
                }
                let mut rom = String::new();
                if let Ok(r) = entry.engine.rom_version().await {
                    rom = r;
                }
                with_app(|a| {
                    *entry.frame.borrow_mut() = Some(vec![0; LCD_PIXELS]);
                    *entry.info.borrow_mut() = EngineInfo {
                        ms: (now_ms() - t0).round(),
                        ver: ver.clone(),
                        rom: rom.clone(),
                    };
                    a.pool.insert(id.clone(), entry.clone());
                    a.current = Some(entry.clone());
                    a.running = true;
                    a.engine_info = entry.info.borrow().clone();
                });
                ok = true;
            }
            Err(err) => {
                last_err = Some(err.clone());
                let same = with_app(|a| {
                    a.clear_watchdog();
                    token == a.boot_token
                });
                if !same {
                    return;
                }
                with_app(|a| {
                    a.warn_once(&format!("boot {id} attempt {attempt}"), &err);
                    let pooled = a.pool.remove(&id);
                    if let Some(e) = pooled {
                        drop_engine(&e);
                        if a.current.as_ref().map(|c| Rc::ptr_eq(c, &e)).unwrap_or(false) {
                            a.current = None;
                        }
                    }
                });
                sleep(120).await;
                let same = with_app(|a| token == a.boot_token);
                if !same {
                    return;
                }
            }
        }
    }

    if !ok {
        let mut msg = last_err.unwrap_or_else(|| "unknown error".to_string());
        if win_window()
            .location()
            .protocol()
            .map(|p| p == "file:")
            .unwrap_or(false)
        {
            msg.push_str(" — this build starts its engine from a blob: URL; if your browser blocks that for files opened directly from disk, serve the file over http:// instead.");
        }
        with_app(|a| {
            a.running = false;
            a.set_status(&format!("Boot failed — {msg}"), "err");
            a.show_errbar(true, Some(&format!("Could not start {model}: {msg}")));
        });
        return;
    }

    let (ver, ms, entry) = with_app(|a| {
        a.set_loading(false);
        let info = a.engine_info.clone();
        a.set_status(
            &format!(
                "Running · {model} · engine {} · {} ms",
                info.ver, info.ms as i64
            ),
            "ok",
        );
        a.force_paint = true;
        a.kick_tick();
        a.update_panel();
        a.schedule_pre_warm();
        (info.ver, info.ms, a.current.clone())
    });
    let _ = (ver, ms);
    if let Some(entry) = entry {
        if let Ok(Some(f)) = entry.engine.get_frame().await {
            with_app(|a| {
                a.last_pixels = f.p;
                a.draw_pixels();
            });
        }
    }
}

pub fn restart_engine() {
    spawn_local(async move {
        with_app(|a| {
            a.show_errbar(false, None);
            let ids: Vec<String> = a.pool.keys().cloned().collect();
            for id in ids {
                if let Some(e) = a.pool.remove(&id) {
                    drop_engine(&e);
                }
            }
            a.current = None;
            a.running = false;
        });
        let id = with_app(|a| {
            a.current_id
                .clone()
                .or_else(|| {
                    if a.settings.model.is_empty() {
                        None
                    } else {
                        Some(a.settings.model.clone())
                    }
                })
                .unwrap_or_else(|| "FY505".to_string())
        });
        start_model_inner(id, true).await;
    });
}

fn tick() {
    spawn_local(async {
        tick_inner().await;
    });
}

async fn tick_inner() {
    let ready = with_app(|a| {
        if a.tick_busy || a.current.is_none() || !a.running {
            a.schedule_tick();
            return false;
        }
        a.tick_busy = true;
        true
    });
    if !ready {
        return;
    }
    let (entry, token) = with_app(|a| (a.current.clone().unwrap(), a.boot_token));
    let t0 = now_ms();
    let res = entry.engine.get_frame().await;
    let mut dead = false;
    with_app(|a| {
        if token == a.boot_token {
            match &res {
                Ok(Some(frame)) => {
                    let changed = a.force_paint || a.pixels_changed(&frame.p);
                    if changed {
                        if a.key_at > 0.0 {
                            a.last_frame_lag = now_ms() - a.key_at;
                        }
                        a.last_pixels = frame.p.clone();
                        if let Some(slot) = entry.frame.borrow_mut().as_mut() {
                            *slot = frame.p.clone();
                        }
                        a.force_paint = false;
                        if !document().hidden() {
                            a.draw_pixels();
                        } else {
                            a.need_paint = true;
                        }
                    }
                    a.apply_indicators(&frame.s);
                    a.consecutive_errors = 0;
                    let _ = a.screen_el.class_list().remove_1("loading");
                    a.frame_cost = a.frame_cost * 0.8 + (now_ms() - t0) * 0.2;
                }
                Ok(None) => {}
                Err(e) => {
                    a.consecutive_errors += 1;
                    a.warn_once("frame", e);
                    if a.consecutive_errors >= 8 {
                        dead = true;
                    }
                }
            }
        }
        if a.key_at > 0.0 && now_ms() - a.key_at > 500.0 {
            a.key_at = 0.0;
        }
        a.tick_busy = false;
        a.update_hud();
        a.schedule_tick();
    });
    if dead {
        on_engine_dead("The engine stopped responding.");
    }
}

/* ------------------------------------------------------------------ actions */

pub fn reset_model() {
    spawn_local(async move {
        let entry = with_app(|a| a.current.clone());
        let Some(entry) = entry else {
            return;
        };
        let label = with_app(|a| {
            a.current_id
                .as_ref()
                .and_then(|id| a.models.by_id.get(id))
                .map(|m| m.label.clone())
                .unwrap_or_default()
        });
        match entry.engine.reset_calculator().await {
            Ok(()) => with_app(|a| {
                a.force_paint = true;
                a.toast(&format!("Reset {label}"));
            }),
            Err(e) => with_app(|a| {
                a.warn_once("reset", &e);
                a.toast("Reset failed");
            }),
        }
    });
}

pub fn toggle_fullscreen() {
    let doc = document();
    let result: Result<(), JsValue> = if let Some(el) = doc.fullscreen_element() {
        let _ = el;
        doc.exit_fullscreen();
        Ok(())
    } else {
        match doc.document_element() {
            Some(root) => match root.dyn_ref::<HtmlElement>() {
                Some(h) => h.request_fullscreen().map(|_| ()),
                None => Ok(()),
            },
            None => Ok(()),
        }
    };
    if let Err(e) = result {
        with_app(|a| a.warn_once("fullscreen", &format!("{e:?}")));
    }
    set_timeout_once(250, || {
        with_app(|a| a.layout());
    });
}

fn canvas_to_blob(canvas: &HtmlCanvasElement) -> Promise {
    Promise::new(&mut |resolve, _reject| {
        let cb = Closure::once_into_js(move |blob: JsValue| {
            let _ = resolve.call1(&JsValue::UNDEFINED, &blob);
        });
        if let Ok(f) = get_prop(canvas.as_ref(), "toBlob").dyn_into::<Function>() {
            let _ = f.call1(canvas.as_ref(), cb.unchecked_ref());
        }
    })
}

pub fn copy_screen() {
    spawn_local(async move {
        let (canvas, id) = with_app(|a| (a.lcd_canvas.clone(), a.current_id.clone()));
        let blob = JsFuture::from(canvas_to_blob(&canvas)).await.ok();
        let Some(blob) = blob else {
            with_app(|a| a.toast("Could not copy the screen"));
            return;
        };
        if blob.is_null() || blob.is_undefined() {
            with_app(|a| a.toast("Could not copy the screen"));
            return;
        }
        // try the clipboard first
        let mut copied = false;
        let nav = win_window().navigator();
        let clipboard = get_prop(nav.as_ref(), "clipboard");
        if !clipboard.is_null() && !clipboard.is_undefined() {
            let make_item = Function::new_with_args("blob", "return new ClipboardItem({ 'image/png': blob });");
            match make_item.call1(&JsValue::UNDEFINED, &blob) {
                Ok(item) => {
                    if let Ok(write) = get_prop(&clipboard, "write").dyn_into::<Function>() {
                        let arr = Array::new();
                        arr.push(&item);
                        match write.call1(&clipboard, &arr) {
                            Ok(p) => {
                                let promise: Result<Promise, _> = p.dyn_into();
                                if let Ok(p) = promise {
                                    if JsFuture::from(p).await.is_ok() {
                                        copied = true;
                                    }
                                }
                            }
                            Err(_) => {}
                        }
                    }
                }
                Err(_) => {}
            }
        }
        if copied {
            with_app(|a| a.toast("Screen copied to clipboard"));
            return;
        }
        // fallback: download a PNG
        let download = format!("{}-screen.png", id.unwrap_or_else(|| "lcd".to_string()));
        let url = Url::create_object_url_with_blob(
            blob.dyn_ref::<Blob>().expect("Blob from toBlob"),
        )
        .unwrap_or_default();
        if let Ok(a_el) = document().create_element("a") {
            if let Some(a_html) = a_el.dyn_ref::<HtmlElement>() {
                let _ = a_html.set_attribute("href", &url);
                let _ = a_html.set_attribute("download", &download);
                a_html.click();
                let u = url.clone();
                set_timeout_once(4000, move || {
                    let _ = Url::revoke_object_url(&u);
                });
                with_app(|a| a.toast("Screen downloaded"));
                return;
            }
        }
        with_app(|a| a.toast("Could not copy the screen"));
    });
}

/* ----------------------------------------------------------------- self test */

pub fn self_test() {
    let busy = with_app(|a| {
        if a.selftest_running {
            true
        } else {
            a.selftest_running = true;
            false
        }
    });
    if busy {
        return;
    }
    spawn_local(async {
        self_test_inner().await;
        with_app(|a| a.selftest_running = false);
    });
}

async fn self_test_inner() {
    let Some(out) = by_id("pout").and_then(|e| e.dyn_into::<HtmlElement>().ok()) else {
        return;
    };
    out.set_hidden(false);
    out.set_text_content(Some("Running…"));
    let running = with_app(|a| a.running);
    if !running {
        out.set_text_content(Some("Not running — cannot self-test."));
        return;
    }

    let mut results: Vec<String> = Vec::new();

    async fn step(
        results: &mut Vec<String>,
        label: &str,
        names: &[&str],
        expect_change: bool,
    ) {
        let pre = with_app(|a| a.last_pixels.clone());
        let mut used = 0;
        for name in names {
            let k = with_app(|a| a.name_index.get(*name).copied());
            if let Some(k) = k {
                with_app(|a| a.press_key(k[0], k[1], 0));
                used += 1;
                sleep(110).await;
            }
        }
        if used == 0 {
            results.push(format!("SKIP  {label} (no such key on this model)"));
            return;
        }
        let mut changed = false;
        for _ in 0..5 {
            if changed {
                break;
            }
            sleep(130).await;
            let now = with_app(|a| a.last_pixels.clone());
            if now != pre {
                changed = true;
            }
        }
        let ok = if expect_change { changed } else { true };
        results.push(format!("{}  {label}", if ok { "PASS" } else { "FAIL" }));
    }

    let exe_name = with_app(|a| {
        if a.name_index.contains_key("[EXE]") {
            "[EXE]"
        } else {
            "[=]"
        }
    });
    step(&mut results, "AC", &["[AC]"], false).await;
    step(&mut results, "type 1", &["[1]"], true).await;
    step(&mut results, "type + 2", &["[+]", "[2]"], true).await;
    step(&mut results, "= evaluates", &[exe_name], true).await;
    step(&mut results, "AC again", &["[AC]"], true).await;

    let (ver, ms, rom, cost, rows, engines) = with_app(|a| {
        (
            if a.engine_info.ver.is_empty() {
                "?".to_string()
            } else {
                a.engine_info.ver.clone()
            },
            a.engine_info.ms,
            a.engine_info.rom.clone(),
            a.frame_cost,
            a.lcd_rows,
            a.pool.keys().cloned().collect::<Vec<_>>().join(", "),
        )
    });
    results.push(format!("INFO  engine {ver} · boot {} ms", ms as i64));
    results.push(format!(
        "INFO  firmware {}",
        if rom.is_empty() { "(none)" } else { &rom }
    ));
    results.push(format!(
        "INFO  poll round trip ~{cost:.1} ms · {rows} rows"
    ));
    results.push(format!("INFO  live engines: {engines}"));

    let fails = results.iter().filter(|r| r.starts_with("FAIL")).count();
    let tail = if fails > 0 {
        format!("{fails} check(s) failed.")
    } else {
        "All checks passed.".to_string()
    };
    out.set_text_content(Some(&format!("{}\n\n{tail}", results.join("\n"))));
    with_app(|a| {
        if fails > 0 {
            a.toast(&format!("Self-test: {fails} failed"));
        } else {
            a.toast("Self-test passed");
        }
    });
}

/* --------------------------------------------------------------- debug (CW) */

fn fn_js(f: impl FnMut() -> JsValue + 'static) -> Function {
    Closure::<dyn FnMut() -> JsValue>::new(f)
        .into_js_value()
        .dyn_into::<Function>()
        .expect("function")
}

fn define_getter(obj: &Object, name: &str, f: impl FnMut() -> JsValue + 'static) {
    let desc = Object::new();
    set_prop(desc.as_ref(), "get", fn_js(f).into());
    set_prop(desc.as_ref(), "configurable", JsValue::from_bool(true));
    let _ = js_sys::Object::define_property(obj, &JsValue::from_str(name), &desc);
}

fn install_cw() {
    let cw = Object::new();
    let build = Object::new();
    set_prop(build.as_ref(), "name", JsValue::from_str(BUILD_NAME));
    set_prop(build.as_ref(), "version", JsValue::from_str(BUILD_VERSION));
    set_prop(build.as_ref(), "date", JsValue::from_str(BUILD_DATE));
    set_prop(build.as_ref(), "engine", JsValue::from_str(BUILD_ENGINE));
    set_prop(build.as_ref(), "base", JsValue::from_str("v4 shell + Rust simworker v1.1.6"));
    set_prop(cw.as_ref(), "build", build.into());

    define_getter(&cw, "state", || {
        try_with_app(|a| {
            let st = Object::new();
            set_prop(st.as_ref(), "running", JsValue::from_bool(a.running));
            set_prop(
                st.as_ref(),
                "currentId",
                a.current_id
                    .as_ref()
                    .map(|s| JsValue::from_str(s))
                    .unwrap_or(JsValue::NULL),
            );
            let label = a
                .current_id
                .as_ref()
                .and_then(|id| a.models.by_id.get(id))
                .map(|m| m.label.clone());
            set_prop(
                st.as_ref(),
                "model",
                label.map(|s| JsValue::from_str(&s)).unwrap_or(JsValue::NULL),
            );
            set_prop(st.as_ref(), "rows", JsValue::from_f64(a.lcd_rows as f64));
            set_prop(st.as_ref(), "zoom", JsValue::from_f64(a.settings.zoom));
            set_prop(
                st.as_ref(),
                "frameMs",
                JsValue::from_f64((a.frame_cost * 10.0).round() / 10.0),
            );
            set_prop(st.as_ref(), "bootMs", JsValue::from_f64(a.engine_info.ms));
            set_prop(
                st.as_ref(),
                "engine",
                JsValue::from_str(if a.engine_info.ver.is_empty() {
                    "?"
                } else {
                    &a.engine_info.ver
                }),
            );
            set_prop(
                st.as_ref(),
                "firmware",
                JsValue::from_str(&a.engine_info.rom),
            );
            let engines = Array::new();
            for k in a.pool.keys() {
                engines.push(&JsValue::from_str(k));
            }
            set_prop(st.as_ref(), "engines", engines.into());
            st.into()
        })
        .unwrap_or(JsValue::NULL)
    });

    define_getter(&cw, "pixels", || {
        try_with_app(|a| Uint8Array::from(&a.last_pixels[..]).into()).unwrap_or(JsValue::NULL)
    });
    define_getter(&cw, "symbols", || {
        try_with_app(|a| JsValue::from_str(&a.last_sym)).unwrap_or(JsValue::NULL)
    });
    define_getter(&cw, "lastPaintAt", || {
        try_with_app(|a| JsValue::from_f64(a.last_paint_at)).unwrap_or(JsValue::NULL)
    });
    define_getter(&cw, "frameCost", || {
        try_with_app(|a| JsValue::from_f64(a.frame_cost)).unwrap_or(JsValue::NULL)
    });
    define_getter(&cw, "latency", || {
        try_with_app(|a| JsValue::from_f64((a.last_key_latency * 10.0).round() / 10.0))
            .unwrap_or(JsValue::NULL)
    });
    define_getter(&cw, "frameLag", || {
        try_with_app(|a| JsValue::from_f64((a.last_frame_lag * 10.0).round() / 10.0))
            .unwrap_or(JsValue::NULL)
    });

    set_prop(
        cw.as_ref(),
        "press",
        fn_js(|| JsValue::NULL).into(),
    );
    let press = Closure::<dyn FnMut(JsValue) -> JsValue>::new(|name: JsValue| {
        let name = name.as_string().unwrap_or_default();
        JsValue::from_bool(try_with_app(|a| a.press_key_by_name(&name)).unwrap_or(false))
    })
    .into_js_value();
    set_prop(cw.as_ref(), "press", press);

    let start = Closure::<dyn FnMut(JsValue, JsValue)>::new(|id: JsValue, force: JsValue| {
        if let Some(id) = id.as_string() {
            start_model(id, force.as_bool().unwrap_or(false));
        }
    })
    .into_js_value();
    set_prop(cw.as_ref(), "startModel", start);

    let restart = Closure::<dyn FnMut()>::new(|| restart_engine()).into_js_value();
    set_prop(cw.as_ref(), "restart", restart);

    let reset = Closure::<dyn FnMut()>::new(|| reset_model()).into_js_value();
    set_prop(cw.as_ref(), "reset", reset);

    let selftest = Closure::<dyn FnMut()>::new(|| self_test()).into_js_value();
    set_prop(cw.as_ref(), "selfTest", selftest);

    let hud = Closure::<dyn FnMut(JsValue)>::new(|on: JsValue| {
        let on = on.as_bool().unwrap_or(false);
        with_app(|a| a.toggle_hud(on));
    })
    .into_js_value();
    set_prop(cw.as_ref(), "hud", hud);

    set_prop(&win_window(), "CW", cw.into());
    let _ = Reflect::get(&win_window(), &JsValue::from_str("CW"));
    let _ = Promise::resolve(&JsValue::UNDEFINED);
    let _ = Uint8Array::new(&JsValue::UNDEFINED);
}

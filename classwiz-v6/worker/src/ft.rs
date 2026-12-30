//! The engine: a Rust port of the v4 worker engine (simworker v1.1.6, "Ft").
//!
//! It drives the Casio simulator core (`simlib.wasm`) through its C API:
//! memory set-up, firmware load, reset, the execute/yield loop, key handling,
//! display read-out (VRAM reconstruction and frame export) and the QR/key-log
//! helpers. Everything that v4 kept in JavaScript (the Ft class, its timers
//! and the frame conversion) lives here in Rust.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use wasm_bindgen_futures::spawn_local;

use crate::assets;
use crate::simlib::Simlib;
use crate::util as u;

/// Wait-flag bit address in the data memory (release / key-ready interrupt).
const WAIT_BIT_ADR: i32 = 61460;

#[allow(dead_code)]
pub struct Cfg {
    pub ddsymbol_adr: i32,
    pub ddtop_adr: i32,
    pub dd_lower_adr: i32,
    pub dd_upper_adr: i32,
    pub ddl: i32,
    pub ki_adr: i32,
    pub ko_adr: i32,
    pub name_adr: i32,
    pub name_len: i32,
    pub version_adr: i32,
    pub version_len: i32,
    pub sum_adr: i32,
    pub sum_len: i32,
    pub qr_datatop_adr: i32,
    pub stoptype_adr: i32,
    pub stop_acbreak: u8,
    pub stop_acbreak2: u8,
    pub stop_ddout: u8,
    pub stop_dooff: u8,
    pub stop_getkey: u8,
    pub stop_qr_in: u8,
    pub stop_qr_in3: u8,
    pub stop_qr_out: u8,
    pub u8_dummysize: i32,
    pub usrdata_topadr: i32,
    pub usrdata_len: i32,
    pub wait_ladr: i32,
    pub wait_uadr: i32,
    pub register_moder: i32,
    pub stop_keyrelease_bit: i32,
    pub stop_release_bit: i32,
    pub vram_height: i32,
    pub vram_width: i32,
    pub vram_line: i32,
    pub vram_width_dummy: i32,
    pub vram_buf_size: usize,
    pub vram_dotstart: i32,
}

/// FY / EY / EY2 machines (192x63, two 4-bit planes of 2048 bytes).
pub const CFG_FY: Cfg = Cfg {
    ddsymbol_adr: 63488,
    ddtop_adr: 63520,
    dd_lower_adr: 63488,
    dd_upper_adr: 561152,
    ddl: 2048,
    ki_adr: 560641,
    ko_adr: 560642,
    name_adr: 466926,
    name_len: 6,
    version_adr: 466932,
    version_len: 2,
    sum_adr: 466934,
    sum_len: 2,
    qr_datatop_adr: 567296,
    stoptype_adr: 560640,
    stop_acbreak: 2,
    stop_acbreak2: 8,
    stop_ddout: 4,
    stop_dooff: 3,
    stop_getkey: 1,
    stop_qr_in: 5,
    stop_qr_in3: 7,
    stop_qr_out: 6,
    u8_dummysize: 256,
    usrdata_topadr: 36864,
    usrdata_len: 16384,
    wait_ladr: 61472,
    wait_uadr: 61473,
    register_moder: 61520,
    stop_keyrelease_bit: 1,
    stop_release_bit: 5,
    vram_height: 63,
    vram_width: 192,
    vram_line: 256,
    vram_width_dummy: 256,
    vram_buf_size: 16384,
    vram_dotstart: 256,
};

/// CY machines (192x63, symbol VRAM of 2048 bytes, 4-bit pixels).
pub const CFG_CY: Cfg = Cfg {
    ddsymbol_adr: 63488,
    ddtop_adr: 63520,
    dd_lower_adr: 63488,
    dd_upper_adr: 561152,
    ddl: 2048,
    ki_adr: 298497,
    ko_adr: 298498,
    name_adr: 262126,
    name_len: 6,
    version_adr: 262132,
    version_len: 2,
    sum_adr: 262134,
    sum_len: 2,
    qr_datatop_adr: 305152,
    stoptype_adr: 298496,
    stop_acbreak: 2,
    stop_acbreak2: 8,
    stop_ddout: 4,
    stop_dooff: 3,
    stop_getkey: 1,
    stop_qr_in: 5,
    stop_qr_in3: 7,
    stop_qr_out: 6,
    u8_dummysize: 256,
    usrdata_topadr: 53248,
    usrdata_len: 8192,
    wait_ladr: 61472,
    wait_uadr: 61473,
    register_moder: 61520,
    stop_keyrelease_bit: 1,
    stop_release_bit: 5,
    vram_height: 63,
    vram_width: 192,
    vram_line: 32,
    vram_width_dummy: 256,
    vram_buf_size: 16384,
    vram_dotstart: 32,
};

/// ES machines (96x31, 512-byte monochrome VRAM).
pub const CFG_ES: Cfg = Cfg {
    ddsymbol_adr: 63488,
    ddtop_adr: 63504,
    dd_lower_adr: 63488,
    dd_upper_adr: 561152,
    ddl: 512,
    ki_adr: 36353,
    ko_adr: 36354,
    name_adr: 131060,
    name_len: 6,
    version_adr: 131066,
    version_len: 2,
    sum_adr: 131068,
    sum_len: 2,
    qr_datatop_adr: 305152,
    stoptype_adr: 36352,
    stop_acbreak: 2,
    stop_acbreak2: 8,
    stop_ddout: 4,
    stop_dooff: 3,
    stop_getkey: 1,
    stop_qr_in: 5,
    stop_qr_in3: 7,
    stop_qr_out: 6,
    u8_dummysize: 256,
    usrdata_topadr: 32768,
    usrdata_len: 2584,
    wait_ladr: 61472,
    wait_uadr: 61473,
    register_moder: 61520,
    stop_keyrelease_bit: 1,
    stop_release_bit: 5,
    vram_height: 31,
    vram_width: 96,
    vram_line: 16,
    vram_width_dummy: 128,
    vram_buf_size: 0,
    vram_dotstart: 16,
};

/// Interrupt table for the FY/EY/CY models (18 entries):
/// (index, grp, bit, flag addr, flag bit, name).
const IRQ_BIG: &[(i32, i32, i32, i32, i32, &str)] = &[
    (8, 0, 0, 61460, 0, "WDTINT"),
    (10, 61456, 1, 61460, 1, "XI0INT"),
    (12, 61456, 2, 61460, 2, "XI1INT"),
    (14, 61456, 3, 61460, 3, "XI2INT"),
    (16, 61456, 4, 61460, 4, "XI3INT"),
    (18, 61456, 5, 61460, 5, "TM0INT"),
    (20, 61456, 6, 61460, 6, "L256SINT"),
    (22, 61456, 7, 61460, 7, "L1024SINT"),
    (24, 61457, 0, 61461, 0, "L4096SINT"),
    (26, 61457, 1, 61461, 1, "L16384SINT"),
    (28, 61457, 2, 61461, 2, "SIO0INT"),
    (30, 61457, 3, 61461, 3, "I2C0INT"),
    (32, 61457, 4, 61461, 4, "I2C1INT"),
    (34, 61457, 5, 61461, 5, "BENDINT"),
    (36, 61457, 6, 61461, 6, "BLOWINT"),
    (38, 61457, 7, 61461, 7, "RTCINT"),
    (40, 61458, 0, 61462, 0, "AL0INT"),
    (42, 61458, 1, 61462, 1, "AL1INT"),
];

/// Interrupt table for the ES models (13 entries).
const IRQ_SMALL: &[(i32, i32, i32, i32, i32, &str)] = &[
    (8, 0, 0, 61460, 0, "WDTINT"),
    (10, 61456, 1, 61460, 1, "XI0INT"),
    (12, 61456, 2, 61460, 2, "XI1INT"),
    (14, 61456, 3, 61460, 3, "XI2INT"),
    (16, 61456, 4, 61460, 4, "XI3INT"),
    (18, 61456, 5, 61460, 5, "TM0INT"),
    (20, 61456, 6, 61460, 6, "L256SINT"),
    (22, 61456, 7, 61460, 7, "L1024SINT"),
    (24, 61457, 0, 61461, 0, "L4096SINT"),
    (26, 61457, 1, 61461, 1, "L16384SINT"),
    (28, 61457, 2, 61461, 2, "SIO0INT"),
    (30, 61457, 3, 61461, 3, "I2C0INT"),
    (32, 61457, 4, 61461, 4, "I2C1INT"),
];

const SYMBOLS_CY: &[usize] = &[7, 15, 23, 31, 47, 55, 63, 71, 79, 87, 95, 103, 111, 127, 135, 143, 151, 159, 175, 183];
const SYMBOLS_EY: &[usize] = &[15, 31, 39, 47, 55, 63, 71, 87, 95, 103, 111, 119, 135, 143, 151, 159, 175, 183];
const SYMBOLS_EY2: &[usize] = &[15, 31, 39, 47, 55, 63, 71, 79, 0, 95, 103, 111, 0, 127, 135, 143, 151, 159];
const SYMBOLS_ES: &[usize] = &[3, 5, 11, 14, 17, 25, 32, 41, 46, 58, 62, 67, 71, 74, 81, 84, 88, 91];

// ---------------------------------------------------------------------------
// low-level memory helpers (the "wrapper" layer of v4)
// ---------------------------------------------------------------------------

/// Read `len` bytes of code memory. Returns (rc, data); rc == 0 is success.
fn read_code_memory(q: &Simlib, addr: i32, len: i32) -> (i32, Vec<u8>) {
    let p = q.malloc(len as u32);
    let rc = q.call_i("$", &[addr, len, p as i32]);
    let data = if rc == 0 { q.read(p, len as u32) } else { vec![0u8; len as usize] };
    q.free(p);
    (rc, data)
}

/// Write code memory; `data.len()` must be >= len.
/// Read `len` bytes of data memory. Returns (rc, data); rc == 0 is success.
fn read_data_memory(q: &Simlib, addr: i32, len: i32) -> (i32, Vec<u8>) {
    let p = q.malloc(len as u32);
    let rc = q.call_i("ba", &[addr, len, p as i32]);
    let data = if rc == 0 { q.read(p, len as u32) } else { vec![0u8; len as usize] };
    q.free(p);
    (rc, data)
}

/// Write data memory; `data.len()` must be >= len.
fn write_data_memory(q: &Simlib, addr: i32, len: i32, data: &[u8]) -> i32 {
    if (data.len() as i32) < len {
        return 1;
    }
    let p = q.malloc(len as u32);
    q.write(p, &data[..len as usize]);
    let rc = q.call_i("ca", &[addr, len, p as i32]);
    q.free(p);
    rc
}

fn write_data_byte(q: &Simlib, addr: i32, val: u8) {
    write_data_memory(q, addr, 1, &[val]);
}

fn write_bit_data_memory(q: &Simlib, addr: i32, bit: i32, val: i32) -> i32 {
    q.call_i("da", &[addr, bit, val])
}

fn write_reg(q: &Simlib, reg: i32, val: i32) -> i32 {
    q.call_i("fa", &[reg, val])
}

/// Load the firmware ROM into the core.
fn load_hex_file(q: &Simlib, name: &str, data: &[u8]) -> i32 {
    let name_ptr = q.alloc_cstr(name);
    let p = q.malloc(data.len() as u32);
    q.write(p, data);
    let rc = q.call_i("T", &[name_ptr as i32, p as i32, data.len() as i32]);
    q.free(p);
    q.free(name_ptr);
    rc
}

// ---------------------------------------------------------------------------
// engine state
// ---------------------------------------------------------------------------

pub struct Sim {
    lib: Option<Rc<Simlib>>,
    model_type: String,
    is_cy_or_es: bool,
    cfg: Option<&'static Cfg>,
    vram: Vec<u8>,
    lower: Vec<u8>,
    upper: Vec<u8>,
    kiko: VecDeque<(i32, i32)>,
    ac_break: bool,
    keylog_map: Option<serde_json::Map<String, serde_json::Value>>,
    log_key_to_kiko: HashMap<String, (i32, i32)>,
    keylog: Vec<serde_json::Value>,
    keylog_enabled: bool,
    simulator_running: bool,
    sim_running: bool,
    qr: String,
    qr_version: i32,
    closed: bool,
}

impl Sim {
    pub fn new() -> Sim {
        Sim {
            lib: None,
            model_type: String::new(),
            is_cy_or_es: false,
            cfg: None,
            vram: Vec::new(),
            lower: Vec::new(),
            upper: Vec::new(),
            kiko: VecDeque::new(),
            ac_break: false,
            keylog_map: None,
            log_key_to_kiko: HashMap::new(),
            keylog: Vec::new(),
            keylog_enabled: false,
            simulator_running: false,
            sim_running: false,
            qr: String::new(),
            qr_version: 0,
            closed: false,
        }
    }

    fn cfg(&self) -> &'static Cfg {
        self.cfg.unwrap_or(&CFG_FY)
    }

    // -- Init ---------------------------------------------------------------

    pub fn init(&mut self, id: &str) -> i32 {
        let mut mt: String = id.chars().take(2).collect();
        match id {
            "CY845" | "CY846" | "GY45A" | "GY45B" | "GY45C" => mt = "ES".to_string(),
            "EY091" => mt = "EY2".to_string(),
            _ => {}
        }
        self.is_cy_or_es = mt == "CY" || mt == "ES";
        self.model_type = mt.clone();
        self.cfg = Some(if self.is_cy_or_es {
            if mt == "ES" {
                &CFG_ES
            } else {
                &CFG_CY
            }
        } else {
            &CFG_FY
        });
        let cfg = self.cfg();
        if self.is_cy_or_es {
            self.vram = vec![0u8; cfg.ddl as usize];
            self.lower = Vec::new();
            self.upper = Vec::new();
        } else {
            self.vram = vec![0u8; cfg.vram_buf_size];
            self.lower = vec![0u8; cfg.ddl as usize];
            self.upper = vec![0u8; cfg.ddl as usize];
        }

        let Some(rom) = assets::rom(id) else {
            u::error(&format!("[cw-worker] no embedded ROM for model `{id}`"));
            return 1;
        };

        // key log table (embedded)
        self.keylog_map = assets::keylog(id).and_then(|s| match serde_json::from_str::<serde_json::Value>(s) {
            Ok(serde_json::Value::Object(m)) => Some(m),
            _ => None,
        });
        if let Some(map) = &self.keylog_map {
            for (k, v) in map {
                if let Some(arr) = v.as_array() {
                    if arr.len() >= 3 {
                        if let Some(name) = arr[2].as_str() {
                            let mut parts = k.split(',');
                            let ki = parts.next().and_then(|s| s.trim().parse::<i32>().ok());
                            let ko = parts.next().and_then(|s| s.trim().parse::<i32>().ok());
                            if let (Some(ki), Some(ko)) = (ki, ko) {
                                self.log_key_to_kiko.insert(name.to_string(), (ki, ko));
                            }
                        }
                    }
                }
            }
        }

        let q = Simlib::ensure();
        self.lib = Some(q.clone());

        q.call_i("Q", &[1]); // SetMemoryModel(1)
        match self.model_type.as_str() {
            "CY" => {
                q.call_i("M", &[0, 262143]);
                q.call_i("N", &[53248, 589823]);
                q.call_i("O", &[0, 53247]);
                q.call_i("S", &[0]);
            }
            "FY" | "EY" | "EY2" => {
                q.call_i("M", &[0, 524287]);
                q.call_i("N", &[36864, 1638399]);
                q.call_i("O", &[0, 36863]);
                q.call_i("S", &[1]);
            }
            "ES" => {
                q.call_i("M", &[0, 196607]);
                q.call_i("N", &[32768, 589823]);
                q.call_i("O", &[0, 32767]);
            }
            _ => {}
        }
        q.call_i("P", &[0]); // SetCodeMemoryDefaultCode(0)

        let table = if self.model_type == "ES" { IRQ_SMALL } else { IRQ_BIG };
        for (i, e) in table.iter().enumerate() {
            let name_ptr = q.alloc_cstr(e.5);
            q.call_i("R", &[i as i32, e.0, e.1, e.2, e.3, e.4, name_ptr as i32]);
            q.free(name_ptr);
        }

        let dummy = vec![0u8; cfg.u8_dummysize as usize + 4];
        write_data_memory(&q, cfg.stoptype_adr - 1, cfg.u8_dummysize, &dummy);
        load_hex_file(&q, id, rom);
        write_data_byte(&q, cfg.register_moder, 0);

        self.reset_with(&q);
        for r in 0..16 {
            write_reg(&q, r, 0);
        }
        self.simulator_running = false;
        self.sim_start_with(&q);
        0
    }

    // -- reset --------------------------------------------------------------

    fn reset_with(&mut self, q: &Simlib) {
        let cfg = self.cfg();
        write_data_byte(q, cfg.ki_adr, 0);
        write_data_byte(q, cfg.ko_adr, 0);
        for b in self.vram.iter_mut() {
            *b = 0;
        }
        if self.is_cy_or_es {
            write_data_memory(q, cfg.ddsymbol_adr, cfg.ddl, &self.vram);
        } else {
            for b in self.lower.iter_mut() {
                *b = 0;
            }
            for b in self.upper.iter_mut() {
                *b = 0;
            }
            write_data_memory(q, cfg.dd_lower_adr, cfg.ddl, &self.lower);
            write_data_memory(q, cfg.dd_upper_adr, cfg.ddl, &self.upper);
        }
        q.call_i("_", &[]); // SimReset
        self.qr.clear();
    }

    pub fn reset_calculator(&mut self) {
        if let Some(q) = self.lib.clone() {
            self.reset_with(&q);
        }
    }

    // -- execute loop -------------------------------------------------------

    fn sim_start_with(&mut self, q: &Simlib) {
        self.sim_running = true;
        let (_, code) = read_code_memory(q, 0, 4);
        let lo = code[0] as i32 + 256 * code[1] as i32;
        let hi = code[2] as i32 + 256 * code[3] as i32;
        write_reg(q, 30, lo);
        write_reg(q, 16, hi);
    }

    fn get_key(&mut self) -> Option<(i32, i32)> {
        let k = self.kiko.pop_front();
        k
    }

    fn key_buff_clear(&mut self) {
        self.kiko.clear();
    }

    /// `_AcBreak`: true when the next queued key is the AC-break combination.
    fn take_ac_break(&mut self) -> bool {
        let k = self.get_key();
        k == Some((4, 16))
    }

    /// Rebuild `_vram` from the core data memory. Returns 0 on success.
    fn get_vram(&mut self, q: &Simlib) -> i32 {
        let cfg = self.cfg();
        if self.is_cy_or_es {
            let (rc, data) = read_data_memory(q, cfg.ddsymbol_adr, cfg.ddl);
            if rc == 0 {
                self.vram[..data.len()].copy_from_slice(&data);
            }
            return rc;
        }
        let (mut rc, lo) = read_data_memory(q, cfg.dd_lower_adr, cfg.ddl);
        if rc == 0 {
            self.lower[..lo.len()].copy_from_slice(&lo);
        }
        if rc == 0 {
            let (rc2, up) = read_data_memory(q, cfg.dd_upper_adr, cfg.ddl);
            rc = rc2;
            if rc2 == 0 {
                self.upper[..up.len()].copy_from_slice(&up);
            }
        }
        if rc == 0 {
            for b in self.vram.iter_mut() {
                *b = 0;
            }
            let rows = cfg.vram_height + 1;
            let bytes_per_row = cfg.vram_width / 8;
            let gap = cfg.vram_width_dummy - cfg.vram_width;
            let gap_bytes = (cfg.vram_width_dummy - cfg.vram_width) / 8;
            let mut i: usize = 0;
            let mut s: usize = 0;
            for _ in 0..rows {
                for _ in 0..bytes_per_row {
                    let l = self.lower[i];
                    let h = self.upper[i];
                    i += 1;
                    let mut mask: u16 = 128;
                    for _ in 0..8 {
                        if l as u16 & mask != 0 {
                            self.vram[s] |= 1;
                        }
                        if h as u16 & mask != 0 {
                            self.vram[s] |= 2;
                        }
                        s += 1;
                        mask >>= 1;
                    }
                }
                i += gap_bytes as usize;
                s += gap as usize;
            }
        }
        rc
    }

    /// Export the visible frame as flat pixel bytes (0..3).
    pub fn get_frame(&mut self) -> Option<(Vec<u8>, String)> {
        let q = self.lib.clone()?;
        let cfg = self.cfg();
        if self.get_vram(&q) != 0 {
            return None;
        }
        let w = cfg.vram_width as usize;
        let h = cfg.vram_height as usize;
        let off = cfg.vram_dotstart as usize;
        let line = cfg.vram_line as usize;
        let mut out = vec![0u8; w * h];
        if self.is_cy_or_es {
            let bpr = w >> 3;
            for y in 0..h {
                let rb = off + y * line;
                let ob = y * w;
                for b in 0..bpr {
                    let v = self.vram[rb + b];
                    if v == 0 {
                        continue;
                    }
                    let base = ob + (b << 3);
                    for k in 0..8 {
                        if (v >> (7 - k)) & 1 != 0 {
                            out[base + k] = 3;
                        }
                    }
                }
            }
        } else {
            for y in 0..h {
                let rb = off + y * line;
                let ob = y * w;
                for x in 0..w {
                    let v = self.vram[rb + x];
                    if v != 0 {
                        out[ob + x] = v;
                    }
                }
            }
        }
        let s = self.symbol_state();
        Some((out, s))
    }

    pub fn symbol_state(&self) -> String {
        let table: &[usize] = match self.model_type.as_str() {
            "CY" => SYMBOLS_CY,
            "EY" => SYMBOLS_EY,
            "EY2" => SYMBOLS_EY2,
            "FY" => SYMBOLS_EY,
            "ES" => SYMBOLS_ES,
            _ => &[],
        };
        let src: &[u8] = if self.is_cy_or_es { &self.vram } else { &self.lower };
        let mut t = String::with_capacity(table.len());
        for off in table {
            let byte = off / 8;
            let shift = off % 8;
            let v = src.get(byte).copied().unwrap_or(0);
            let shifted = (v as u16) << shift;
            t.push(if shifted & 128 != 0 { '1' } else { '0' });
        }
        t
    }

    // -- API methods --------------------------------------------------------

    pub fn set_key(&mut self, ki: i32, ko: i32) -> i32 {
        self.kiko.push_back((ki, ko));
        self.keylog_push(ki, ko);
        0
    }

    fn keylog_push(&mut self, ki: i32, ko: i32) {
        if let Some(map) = &self.keylog_map {
            if self.keylog_enabled {
                let key = format!("{ki},{ko}");
                if let Some(entry) = map.get(&key) {
                    self.keylog.push(entry.clone());
                }
            }
        }
    }

    /// Returns "" when the key is unknown, else the ki/ko pair joined by `sep`.
    pub fn set_hardware_key(&mut self, name: &str, sep: &str) -> String {
        let mut map = match self.log_key_to_kiko.get(name) {
            Some(v) => Some(*v),
            None if name == "[ON]" => Some((0, 0)),
            None => None,
        };
        if map.is_none() && !name.is_empty() {
            u::error(&format!("{name} not found"));
        }
        match map.take() {
            Some((ki, ko)) => {
                self.set_key(ki, ko);
                format!("{ki}{sep}{ko}")
            }
            None => String::new(),
        }
    }

    pub fn on_key(&mut self) {
        self.key_buff_clear();
        self.reset_calculator();
    }

    pub fn lib_version(&self) -> String {
        match &self.lib {
            Some(q) => {
                let p = q.call_i("L", &[]);
                q.cstr(p as u32)
            }
            None => "unknown".to_string(),
        }
    }

    pub fn rom_version(&self) -> String {
        let Some(q) = self.lib.clone() else {
            return "unknown".to_string();
        };
        let cfg = self.cfg();
        let (_, name) = read_code_memory(&q, cfg.name_adr, cfg.name_len);
        let (_, ver) = read_code_memory(&q, cfg.version_adr, cfg.version_len);
        let (_, sum) = read_code_memory(&q, cfg.sum_adr, cfg.sum_len);
        let name = String::from_utf8_lossy(&name);
        let ver = String::from_utf8_lossy(&ver);
        let hex = if sum.len() >= 2 {
            format!("{:x}{:x}", sum[0], sum[1])
        } else {
            String::new()
        };
        format!("{name} {ver} ({hex})")
    }

    pub fn display_svg(&mut self) -> String {
        let q = match self.lib.clone() {
            Some(q) => q,
            None => return String::new(),
        };
        let cfg = self.cfg();
        let pad = if self.model_type == "ES" { 1 } else { 0 };
        let mut t = format!(
            "<svg viewBox=\"{} {} {} {}\" xmlns=\"http://www.w3.org/2000/svg\">",
            -pad,
            -pad,
            cfg.vram_width + 2 * pad,
            cfg.vram_height + 2 * pad
        );
        if self.get_vram(&q) == 0 {
            if self.is_cy_or_es {
                for y in 0..cfg.vram_height {
                    let r = cfg.vram_dotstart + y * cfg.vram_line;
                    for b in 0..cfg.vram_width / 8 {
                        let v = self.vram[(r + b) as usize];
                        let sx = 8 * b;
                        for k in 0..8 {
                            if (v as i32) & (1 << (7 - k)) != 0 {
                                t.push_str(&format!(
                                    "<rect x=\"{}\" y=\"{y}\" width=\"1\" height=\"1\" fill=\"black\"/>",
                                    sx + k
                                ));
                            }
                        }
                    }
                }
            } else {
                let colors = ["", "#AAAAAA", "#555555", "#000000"];
                for y in 0..cfg.vram_height {
                    let r = cfg.vram_dotstart + y * cfg.vram_line;
                    for x in 0..cfg.vram_width {
                        let v = self.vram[(r + x) as usize] as usize;
                        if v > 0 && v < 4 {
                            t.push_str(&format!(
                                "<rect x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\" fill=\"{}\"/>",
                                colors[v]
                            ));
                        }
                    }
                }
            }
        }
        t.push_str("</svg>");
        t
    }

    pub fn get_qr_code(&self) -> String {
        self.qr.clone()
    }

    pub fn load_ram(&mut self, a: &str, b: &str) -> i32 {
        let Some(q) = self.lib.clone() else {
            return 1;
        };
        let pa = q.alloc_cstr(a);
        let pb = q.alloc_cstr(b);
        let rc = q.call_i("ma", &[pa as i32, pb as i32]);
        q.free(pa);
        q.free(pb);
        self.simulator_running = false;
        rc
    }

    pub fn save_ram(&self, name: &str) -> String {
        let Some(q) = self.lib.clone() else {
            return String::new();
        };
        let pa = q.alloc_cstr(name);
        let p = q.call_i("na", &[pa as i32]);
        q.free(pa);
        q.cstr(p as u32)
    }

    pub fn keylog_start(&mut self) {
        self.keylog.clear();
        self.keylog_enabled = true;
    }

    pub fn keylog_stop(&mut self) {
        self.keylog_enabled = false;
    }

    pub fn keylog_html(&self) -> String {
        let mut t = String::from("<div class=\"keylog\">\n");
        for r in &self.keylog {
            let class = r.get(0).and_then(|v| v.as_str()).unwrap_or("");
            let html = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
            t.push_str(&format!("<span class=\"{class}\">{html}</span>"));
        }
        t.push_str("\n</div>\n");
        t
    }

    pub fn keylog_text(&self) -> String {
        let mut t = String::new();
        for r in &self.keylog {
            let text = r.get(2).and_then(|v| v.as_str()).unwrap_or("");
            t.push_str(text);
            t.push('\n');
        }
        t
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.sim_running = false;
        self.lib = None;
        self.simulator_running = false;
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn simulator_running(&self) -> bool {
        self.simulator_running
    }
}

// ---------------------------------------------------------------------------
// async execute loop (driven by the engine itself)
// ---------------------------------------------------------------------------

async fn key_process(sim: &Rc<RefCell<Sim>>, q: &Simlib) {
    let (ki_adr, ko_adr, keyrelease_bit, release_bit) = {
        let c = sim.borrow().cfg();
        (c.ki_adr, c.ko_adr, c.stop_keyrelease_bit, c.stop_release_bit)
    };
    let mut t = 0i32;
    let mut r = 0i32;
    let mut n = 0;
    let mut bit = release_bit;
    while n < 36 {
        let key = sim.borrow_mut().get_key();
        if let Some((ki, ko)) = key {
            t = ki;
            r = ko;
            bit = keyrelease_bit;
            if ki == 0 && ko == 0 {
                sim.borrow_mut().on_key();
                return;
            }
            break;
        }
        u::sleep(2).await;
        n += 1;
    }
    write_data_byte(q, ki_adr, t as u8);
    write_data_byte(q, ko_adr, r as u8);
    write_bit_data_memory(q, WAIT_BIT_ADR, bit, 1);
}

fn ac_break_core(sim: &Rc<RefCell<Sim>>, q: &Simlib, flag: bool) {
    if flag {
        let mut s = sim.borrow_mut();
        let _ = s.get_vram(q);
        s.ac_break = true;
    }
    let (broke, stoptype_adr, release_bit) = {
        let mut s = sim.borrow_mut();
        let b = s.take_ac_break();
        if b {
            s.ac_break = false;
            s.key_buff_clear();
        }
        let c = s.cfg();
        (b, c.stoptype_adr, c.stop_release_bit)
    };
    write_data_byte(q, stoptype_adr, if broke { 1 } else { 0 });
    write_bit_data_memory(q, WAIT_BIT_ADR, release_bit, 1);
}

fn qr_in(sim: &Rc<RefCell<Sim>>, q: &Simlib, version: i32) {
    let qr_top = sim.borrow().cfg().qr_datatop_adr;
    let mut r = String::new();
    let mut off = 0i32;
    loop {
        let (_, t) = read_data_memory(q, qr_top + off, 4096 + 1);
        let mut count = 0i32;
        for b in &t {
            if *b == 0 {
                break;
            }
            r.push(*b as char);
            count += 1;
        }
        if count < 4096 {
            break;
        }
        off += count;
    }
    {
        let mut s = sim.borrow_mut();
        s.qr = r;
        s.qr_version = version;
    }
    write_bit_data_memory(q, WAIT_BIT_ADR, sim.borrow().cfg().stop_release_bit, 1);
}

async fn sim_start_callback(sim: &Rc<RefCell<Sim>>, q: &Simlib, status: i32) {
    match status {
        1 => u::log("SimWrapper: STATUS_HALT"),
        2 => {
            sim.borrow_mut().simulator_running = true;
            let cfg = sim.borrow().cfg();
            let (_, t) = read_data_memory(q, cfg.stoptype_adr, 1);
            let stop = t.first().copied().unwrap_or(0);
            if stop == cfg.stop_getkey {
                key_process(sim, q).await;
            } else if stop == cfg.stop_acbreak {
                ac_break_core(sim, q, true);
            } else if stop == cfg.stop_acbreak2 {
                ac_break_core(sim, q, false);
            } else if stop == cfg.stop_dooff {
                write_bit_data_memory(q, WAIT_BIT_ADR, cfg.stop_release_bit, 1);
            } else if stop == cfg.stop_ddout {
                {
                    let mut s = sim.borrow_mut();
                    let _ = s.get_vram(q);
                }
                write_bit_data_memory(q, WAIT_BIT_ADR, cfg.stop_release_bit, 1);
            } else if stop == cfg.stop_qr_in {
                qr_in(sim, q, 11);
            } else if stop == cfg.stop_qr_in3 {
                qr_in(sim, q, 3);
            } else if stop == cfg.stop_qr_out {
                sim.borrow_mut().qr.clear();
                write_bit_data_memory(q, WAIT_BIT_ADR, cfg.stop_release_bit, 1);
            } else {
                // _WaitProcess
                write_data_byte(q, cfg.ki_adr, 0);
                write_data_byte(q, cfg.ko_adr, 0);
                write_bit_data_memory(q, WAIT_BIT_ADR, cfg.stop_release_bit, 1);
            }
        }
        3 => u::log("SimWrapper: STATUS_INSTERR"),
        4 => u::log("SimWrapper: STATUS_PCERR"),
        _ => {}
    }
}

async fn execute_loop(sim: Rc<RefCell<Sim>>) {
    let yielder = u::Yielder::new();
    loop {
        let q = {
            let s = sim.borrow();
            if s.closed || !s.sim_running {
                break;
            }
            match s.lib.clone() {
                Some(q) => q,
                None => break,
            }
        };
        q.call_i("Y", &[]); // ExecuteWhileRun
        let status = q.call_i("V", &[]); // GetSimRun
        sim_start_callback(&sim, &q, status).await;
        if sim.borrow().is_closed() {
            break;
        }
        yielder.yield_now().await;
    }
}

/// Create an engine, start its execute loop and return it.
pub fn spawn_engine() -> Rc<RefCell<Sim>> {
    let sim = Rc::new(RefCell::new(Sim::new()));
    spawn_local(execute_loop(sim.clone()));
    sim
}

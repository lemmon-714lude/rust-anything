//! Assets embedded in the worker wasm: the simulator core, firmware ROMs and
//! key log tables. No asset is fetched over the network.

/// The Casio simulator core (compiled C library, the only non-Rust code that
/// runs; it is driven like a CPU emulator library from Rust).
pub const SIMLIB_WASM: &[u8] = include_bytes!("../../assets/simlib.wasm");

pub fn rom(id: &str) -> Option<&'static [u8]> {
    match id {
        "FY505" => Some(include_bytes!("../../assets/roms/FY505.dat")),
        "EY005" => Some(include_bytes!("../../assets/roms/EY005.dat")),
        "CY234" => Some(include_bytes!("../../assets/roms/CY234.dat")),
        _ => None,
    }
}

pub fn keylog(id: &str) -> Option<&'static str> {
    match id {
        "FY505" => Some(include_str!("../../assets/keylogs/FY505.json")),
        "EY005" => Some(include_str!("../../assets/keylogs/EY005.json")),
        "CY234" => Some(include_str!("../../assets/keylogs/CY234.json")),
        _ => None,
    }
}

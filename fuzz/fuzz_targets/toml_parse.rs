//! E8: the TOML parser of declarative screens: any text must parse or fail,
//! never panic.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_ui::declarative::toml;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("toml_parse", data);
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = toml::parse(text);
});

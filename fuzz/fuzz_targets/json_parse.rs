//! E8: the JSON parser of declarative screens: any text must parse or fail,
//! and what parses must print and parse again to the same value.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_ui::declarative::json::Json;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("json_parse", data);
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(value) = Json::parse(text) {
        let again = Json::parse(&value.to_text());
        assert_eq!(again.ok(), Some(value));
    }
});

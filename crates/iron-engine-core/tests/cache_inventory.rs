//! The caches of the crate are in the guardian's inventory, and a memory
//! notice empties them without changing what is drawn.
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{decode_cache_stats, decode_cached, encode_bmp};
use iron_engine_core::text::layout::TextLayout;
use iron_engine_runtime::guardian::{self, CacheReport, Pressure};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The decode cache is one per process: one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn line(name: &str) -> CacheReport {
    guardian::caches()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the inventory"))
}

/// An image of one gray.
fn bmp(side: u32, level: u8) -> Vec<u8> {
    encode_bmp(side, side, &vec![level; (side * side * 4) as usize], true)
}

#[test]
fn a_memory_notice_empties_the_text_caches_and_text_shapes_the_same() {
    let _alone = alone();
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): filling the text caches needs one");
        return;
    }
    let before = TextLayout::shape("Memory notice", 16);
    for i in 0..200 {
        let _ = TextLayout::shape(&format!("Line number {i} of a long list"), 14);
    }
    let held = line("text.layout");
    assert!(held.usage.bytes > 10_000, "{held:?}");
    assert!(held.usage.budget_bytes.unwrap() >= held.usage.bytes);
    assert!(held.usage.misses.unwrap() >= 200);

    let freed = guardian::memory_pressure(Pressure::Critical);
    let after = line("text.layout");
    assert_eq!(after.usage.bytes, 0, "{after:?}");
    assert_eq!(after.usage.entries, 0);
    assert!(freed as u64 >= held.usage.bytes);
    assert!(after.reclaimed_bytes >= held.usage.bytes);
    let again = TextLayout::shape("Memory notice", 16);
    assert_eq!(
        format!("{:?}", again.glyphs),
        format!("{:?}", before.glyphs)
    );
}

#[test]
fn in_the_background_the_most_recent_texts_stay() {
    let _alone = alone();
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): filling the text caches needs one");
        return;
    }
    guardian::memory_pressure(Pressure::Critical);
    let _ = TextLayout::shape("On screen", 16);
    let small = line("text.layout").usage.bytes;
    guardian::memory_pressure(Pressure::Moderate);
    assert_eq!(
        line("text.layout").usage.bytes,
        small,
        "under a quarter of the budget"
    );
}

#[test]
fn images_on_screen_stay_and_the_others_go() {
    let _alone = alone();
    let shown = decode_cached(&bmp(64, 10)).unwrap();
    drop(decode_cached(&bmp(64, 20)).unwrap());
    assert_eq!(line("image.decode").usage.entries, 2);
    guardian::memory_pressure(Pressure::Moderate);
    let left = line("image.decode").usage;
    assert_eq!((left.entries, left.bytes), (1, 64 * 64 * 4));
    let decodes = decode_cache_stats().decodes;
    let again = decode_cached(&bmp(64, 10)).unwrap();
    assert!(std::sync::Arc::ptr_eq(&again.pixels, &shown.pixels));
    assert_eq!(decode_cache_stats().decodes, decodes, "no second decode");
}

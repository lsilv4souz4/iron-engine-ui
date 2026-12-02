//! HCT solver against Google's reference implementation.
//!
//! `tests/data/hct_reference.txt` was generated with
//! `@material/material-color-utilities` 0.3.0 (`Hct.from(h, c, t).toInt()`)
//! on a grid of 72 hues x 12 chromas x 15 tones. The port is exact: all
//! 12,960 colors are the reference's, channel for channel.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::{Argb, Hct, TonalPalette};

fn reference() -> Vec<(f64, f64, f64, Argb)> {
    include_str!("data/hct_reference.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let argb = u32::from_str_radix(f[3], 16).unwrap();
            (
                f[0].parse().unwrap(),
                f[1].parse().unwrap(),
                f[2].parse().unwrap(),
                Argb(argb),
            )
        })
        .collect()
}

#[test]
fn solver_is_material_color_utilities_on_every_reference_color() {
    let table = reference();
    assert_eq!(table.len(), 72 * 12 * 15);
    let mut different = Vec::new();
    for &(h, c, t, expected) in &table {
        let got = Hct::from_hct(h, c, t).argb();
        if got != expected {
            different.push(format!(
                "h={h} c={c} t={t}: {} != MCU {}",
                got.to_hex(),
                expected.to_hex()
            ));
        }
        assert_eq!(TonalPalette::from_hue_and_chroma(h, c).tone(t), got);
        assert_eq!(Hct::argb_of(h, c, t), got);
    }
    assert!(
        different.is_empty(),
        "{} of {} differ from the MCU, first: {:?}",
        different.len(),
        table.len(),
        different.first()
    );
}

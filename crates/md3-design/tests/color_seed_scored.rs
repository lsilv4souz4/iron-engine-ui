//! `extract_seed_colors_scored` (QuantizerCelebi + Score) against Google's
//! reference on synthetic images.
//!
//! Expected values generated with `@material/material-color-utilities` 0.3.0:
//! `Score.score(QuantizerCelebi.quantize(pixels, 128), {desired: 4})`, with the
//! same image formulas below.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::quantizer::{
    extract_seed_color, extract_seed_colors_scored, quantize_celebi, score_colors,
};
use md3_design::color::Argb;

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    Argb::from_rgb(r, g, b).0
}

fn hex(v: &[Argb]) -> Vec<u32> {
    v.iter().map(|c| c.0).collect()
}

#[test]
fn solid_color_is_its_own_seed() {
    let img = vec![rgb(220, 30, 40); 4096];
    assert_eq!(hex(&extract_seed_colors_scored(&img, 4)), [0xffdc1e28]);
}

#[test]
fn two_colors_ranked_by_proportion() {
    let img: Vec<u32> = (0..10000)
        .map(|i| {
            if i % 10 < 7 {
                rgb(30, 80, 200)
            } else {
                rgb(240, 140, 20)
            }
        })
        .collect();
    assert_eq!(
        hex(&extract_seed_colors_scored(&img, 4)),
        [0xff1e50c8, 0xfff08c14]
    );
    // `desired` limits the list.
    assert_eq!(hex(&extract_seed_colors_scored(&img, 1)), [0xff1e50c8]);
}

#[test]
fn grayscale_falls_back_to_google_blue() {
    let img: Vec<u32> = (0..4096u32)
        .map(|i| {
            let v = (i % 256) as u8;
            rgb(v, v, v)
        })
        .collect();
    assert_eq!(hex(&extract_seed_colors_scored(&img, 4)), [0xff4285f4]);
    assert_eq!(hex(&extract_seed_colors_scored(&[], 4)), [0xff4285f4]);
}

#[test]
fn small_colorful_area_beats_dominant_gray() {
    let img: Vec<u32> = (0..10000)
        .map(|i| {
            if i % 20 == 0 {
                rgb(40, 170, 60)
            } else {
                rgb(128, 128, 128)
            }
        })
        .collect();
    assert_eq!(hex(&extract_seed_colors_scored(&img, 4)), [0xff28aa3c]);
}

#[test]
fn four_hue_stripes_match_reference_order() {
    let stripes = [
        rgb(200, 40, 40),
        rgb(40, 160, 60),
        rgb(40, 60, 200),
        rgb(230, 200, 30),
    ];
    let img: Vec<u32> = (0..64 * 64).map(|i| stripes[(i % 64) / 16]).collect();
    assert_eq!(
        hex(&extract_seed_colors_scored(&img, 4)),
        [0xffc82828, 0xff283cc8, 0xff28a03c, 0xffe6c81e]
    );
}

#[test]
fn gradient_matches_reference_within_jitter() {
    // The MCU's TS code picks the initial k-means assignment with Math.random();
    // in 3 runs it gave fff61280, ff2{b,c,f}f980, ff1{2,3}0680, fff4ca80.
    let img: Vec<u32> = (0..64 * 64u32)
        .map(|i| rgb(((i % 64) * 4) as u8, ((i / 64) * 4) as u8, 128))
        .collect();
    let got = extract_seed_colors_scored(&img, 4);
    let expected = [
        Argb(0xfff61280),
        Argb(0xff2cf980),
        Argb(0xff120680),
        Argb(0xfff4ca80),
    ];
    assert_eq!(got.len(), 4);
    for (g, e) in got.iter().zip(expected) {
        let d = g
            .r()
            .abs_diff(e.r())
            .max(g.g().abs_diff(e.g()))
            .max(g.b().abs_diff(e.b()));
        assert!(d <= 4, "{} vs {}", g.to_hex(), e.to_hex());
    }
}

#[test]
fn quantizer_ignores_translucent_pixels_and_counts_population() {
    let mut img = vec![rgb(30, 80, 200); 300];
    img.extend(std::iter::repeat_n(rgb(240, 140, 20), 100));
    img.extend(std::iter::repeat_n(0x80ff_0000, 1000)); // translucent red
    let q = quantize_celebi(&img, 128);
    assert_eq!(q.len(), 2);
    assert_eq!(q.iter().map(|(_, n)| n).sum::<u32>(), 400);
    assert!(q.contains(&(Argb::from_rgb(30, 80, 200), 300)));
    assert!(quantize_celebi(&img, 0).is_empty());
    assert_eq!(hex(&score_colors(&[], 4)), [0xff4285f4]);
}

#[test]
fn deterministic_across_calls_and_old_function_unchanged() {
    let img: Vec<u32> = (0..64 * 64u32)
        .map(|i| rgb(((i % 64) * 4) as u8, ((i / 64) * 4) as u8, 128))
        .collect();
    assert_eq!(
        extract_seed_colors_scored(&img, 4),
        extract_seed_colors_scored(&img, 4)
    );
    // The old heuristic is still the same function, with the same result.
    let solid = vec![rgb(220, 30, 40); 4096];
    assert_eq!(extract_seed_color(&solid), Argb::from_rgb(220, 30, 40));
}

//! Colour science fixes, each with the test that failed before its fix.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::quantizer::{extract_seed_colors_scored, quantize_celebi};
use md3_design::color::{
    contrast_ratio, readable_foreground, Argb, ContrastLevel, DynamicScheme, Hct, TonalPalette,
    Variant,
};

const SEEDS: [u32; 8] = [
    0xFF67_50A4,
    0xFF42_85F4,
    0xFFFF_DE3F,
    0xFF00_897B,
    0xFF80_8080,
    0xFFE9_1E63,
    0xFF00_0000,
    0xFFFF_FFFF,
];

const VARIANTS: [Variant; 9] = [
    Variant::TonalSpot,
    Variant::Neutral,
    Variant::Vibrant,
    Variant::Expressive,
    Variant::Fidelity,
    Variant::Content,
    Variant::Rainbow,
    Variant::FruitSalad,
    Variant::Monochrome,
];

const CONTRASTS: [ContrastLevel; 4] = [
    ContrastLevel::Reduced,
    ContrastLevel::Standard,
    ContrastLevel::Medium,
    ContrastLevel::High,
];

// ------------------------------------------------------------ case 1

/// A 3000 x 2400 picture that is almost all near-white. The Wu quantizer
/// squared its channel sums (250 x 7.2 million) in `i64`, which overflows:
/// a panic in debug and a wrapped, meaningless variance in release.
#[test]
fn a_large_near_white_picture_is_quantized_without_overflow() {
    let white = Argb::from_rgb(250, 250, 250);
    let red = Argb::from_rgb(230, 20, 30);
    let blue = Argb::from_rgb(20, 40, 230);
    let mut pixels = vec![white.0; 3000 * 2400];
    pixels.extend(std::iter::repeat_n(red.0, 100));
    pixels.extend(std::iter::repeat_n(blue.0, 100));

    let mut quantized = quantize_celebi(&pixels, 128);
    quantized.sort_by_key(|(_, population)| std::cmp::Reverse(*population));
    assert_eq!(quantized.first(), Some(&(white, 3000 * 2400)));
    assert!(quantized.contains(&(red, 100)), "{quantized:?}");
    assert!(quantized.contains(&(blue, 100)), "{quantized:?}");
    assert_eq!(quantized.len(), 3);

    // 100 pixels in 7.2 million are below the 1% the score asks of a hue, and
    // the near-white has no chroma: the Material fallback blue, not a panic.
    assert_eq!(extract_seed_colors_scored(&pixels, 4), [Argb(0xFF42_85F4)]);
}

// ------------------------------------------------------------ case 2

/// (a) The alias roles follow the roles they alias when the floor rewrites them.
#[test]
fn the_text_contrast_floor_keeps_the_alias_roles_in_step() {
    let mut rewritten = 0;
    for seed in SEEDS {
        for variant in VARIANTS {
            for dark in [false, true] {
                for contrast in CONTRASTS {
                    for floor in [4.5, 7.0, 15.0] {
                        let mut scheme =
                            DynamicScheme::from_seed_variant(Argb(seed), variant, dark, contrast);
                        let before = scheme;
                        scheme.ensure_text_contrast(floor);
                        let context = format!("{seed:08X} {variant:?} {dark} {contrast:?} {floor}");
                        assert_eq!(scheme.background, scheme.surface, "{context}");
                        assert_eq!(scheme.on_background, scheme.on_surface, "{context}");
                        assert_eq!(scheme.surface_tint, scheme.primary, "{context}");
                        rewritten += usize::from(
                            before.surface != scheme.surface
                                || before.on_surface != scheme.on_surface
                                || before.primary != scheme.primary,
                        );
                    }
                }
            }
        }
    }
    // The test means something only if the floor did rewrite those roles.
    assert!(rewritten > 100, "only {rewritten} schemes were rewritten");
}

/// (b) One tolerance rule: a foreground whose ratio is the minimum up to
/// rounding (1e-9) is sufficient for `readable_foreground` as it is for the
/// scheme's own check.
#[test]
fn readable_foreground_and_the_scheme_share_one_tolerance() {
    let background = Argb::from_rgb(0x67, 0x50, 0xA4);
    let preferred = Argb::from_rgb(0xF0, 0xE8, 0xFF);
    let ratio = contrast_ratio(background, preferred).unwrap();
    assert!(ratio > 4.0 && ratio < 8.0, "{ratio}");
    // Inside the tolerance: kept.
    assert_eq!(
        readable_foreground(background, preferred, ratio + 5e-10),
        Some(preferred)
    );
    // Outside it: replaced by black or white.
    assert_ne!(
        readable_foreground(background, preferred, ratio + 1e-6),
        Some(preferred)
    );
    // The fallback obeys the same rule.
    let white = contrast_ratio(Argb::BLACK, Argb::WHITE).unwrap();
    assert_eq!(white, 21.0);
    let mid = Argb::from_rgb(119, 119, 119);
    let best = contrast_ratio(mid, Argb::BLACK)
        .unwrap()
        .max(contrast_ratio(mid, Argb::WHITE).unwrap());
    assert!(readable_foreground(mid, mid, best + 5e-10).is_some());
    assert!(readable_foreground(mid, mid, best + 1e-6).is_none());
}

/// The floor as it was before the fix (the 101-tone search and its tolerance),
/// over the public fields; the aliases are then set as the fixed code sets them.
fn legacy_ensure_text_contrast(scheme: &mut DynamicScheme, minimum: f64) -> bool {
    fn background_for(background: Argb, foreground: Argb, minimum: f64) -> Argb {
        if contrast_ratio(background, foreground).is_some_and(|r| r + 1e-9 >= minimum) {
            return background;
        }
        let hct = Hct::from_argb(background);
        (0..=100)
            .filter_map(|tone| {
                let color = Hct::from_hct(hct.hue(), hct.chroma(), f64::from(tone)).argb();
                contrast_ratio(color, foreground)
                    .filter(|r| *r + 1e-9 >= minimum)
                    .map(|_| ((f64::from(tone) - hct.tone()).abs(), color))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(background, |(_, color)| color)
    }
    fn pair(background: &mut Argb, foreground: &mut Argb, minimum: f64) {
        if let Some(color) = readable_foreground(*background, *foreground, minimum) {
            *foreground = color;
        } else {
            let black = contrast_ratio(*background, Argb::BLACK).unwrap_or(0.0);
            let white = contrast_ratio(*background, Argb::WHITE).unwrap_or(0.0);
            *foreground = if black >= white {
                Argb::BLACK
            } else {
                Argb::WHITE
            };
            *background = background_for(*background, *foreground, minimum);
        }
    }
    let s = scheme;
    pair(&mut s.primary, &mut s.on_primary, minimum);
    pair(
        &mut s.primary_container,
        &mut s.on_primary_container,
        minimum,
    );
    pair(&mut s.secondary, &mut s.on_secondary, minimum);
    pair(
        &mut s.secondary_container,
        &mut s.on_secondary_container,
        minimum,
    );
    pair(&mut s.tertiary, &mut s.on_tertiary, minimum);
    pair(
        &mut s.tertiary_container,
        &mut s.on_tertiary_container,
        minimum,
    );
    pair(&mut s.error, &mut s.on_error, minimum);
    pair(&mut s.error_container, &mut s.on_error_container, minimum);
    pair(&mut s.surface, &mut s.on_surface, minimum);
    pair(&mut s.surface_variant, &mut s.on_surface_variant, minimum);
    pair(&mut s.inverse_surface, &mut s.inverse_on_surface, minimum);
    for background in [
        &mut s.surface_container_lowest,
        &mut s.surface_container_low,
        &mut s.surface_container,
        &mut s.surface_container_high,
        &mut s.surface_container_highest,
    ] {
        *background = background_for(*background, s.on_surface, minimum);
    }
    s.background = s.surface;
    s.on_background = s.on_surface;
    s.surface_tint = s.primary;
    s.text_contrast_pairs()
        .iter()
        .all(|(_, background, foreground)| {
            contrast_ratio(*background, *foreground).is_some_and(|r| r + 1e-9 >= minimum)
        })
}

/// (c) The direct search for the background tone picks the colour the
/// 101-tone search picked, for every role, and reports the same verdict.
#[test]
fn the_background_tone_search_matches_the_exhaustive_one() {
    let mut moved = 0;
    for seed in SEEDS {
        for variant in VARIANTS {
            for dark in [false, true] {
                for contrast in [ContrastLevel::Standard, ContrastLevel::High] {
                    for floor in [1.0, 3.0, 4.5, 7.0, 10.0, 15.0, 21.0] {
                        let built =
                            DynamicScheme::from_seed_variant(Argb(seed), variant, dark, contrast);
                        let (mut new, mut old) = (built, built);
                        let met_new = new.ensure_text_contrast(floor);
                        let met_old = legacy_ensure_text_contrast(&mut old, floor);
                        let context = format!("{seed:08X} {variant:?} {dark} {contrast:?} {floor}");
                        assert_eq!(met_new, met_old, "{context}");
                        assert_eq!(new, old, "{context}");
                        moved += usize::from(
                            new.surface_container != built.surface_container
                                || new.primary != built.primary,
                        );
                    }
                }
            }
        }
    }
    assert!(moved > 100, "only {moved} schemes had a background moved");
}

/// (d) The list of pairs is the same list, in the same order.
#[test]
fn the_text_contrast_pairs_are_the_sixteen_pairs() {
    let s = DynamicScheme::from_seed_color(Argb(SEEDS[0]), false, ContrastLevel::Standard);
    let pairs = s.text_contrast_pairs();
    let names: Vec<&str> = pairs.iter().map(|(name, _, _)| *name).collect();
    assert_eq!(
        names,
        [
            "primary",
            "primary_container",
            "secondary",
            "secondary_container",
            "tertiary",
            "tertiary_container",
            "error",
            "error_container",
            "surface",
            "surface_variant",
            "surface_lowest",
            "surface_low",
            "surface_container",
            "surface_high",
            "surface_highest",
            "inverse_surface",
        ]
    );
    assert_eq!(pairs[0], ("primary", s.primary, s.on_primary));
    assert_eq!(
        pairs[9],
        ("surface_variant", s.surface_variant, s.on_surface_variant)
    );
    assert_eq!(
        pairs[12],
        ("surface_container", s.surface_container, s.on_surface)
    );
    assert_eq!(
        pairs[15],
        ("inverse_surface", s.inverse_surface, s.inverse_on_surface)
    );
}

// ------------------------------------------------------------ case 3

/// `build` solves each tone once and reads the default error palette from a
/// table: every role is still the palette's tone, also for palettes that are
/// not the ones a seed gives (a custom error palette, repeated palettes).
#[test]
fn every_built_role_is_its_palette_tone() {
    let p = TonalPalette::from_hue_and_chroma;
    let sets = [
        [
            p(270.0, 48.0),
            p(270.0, 16.0),
            p(330.0, 24.0),
            p(270.0, 6.0),
            p(270.0, 8.0),
            p(25.0, 84.0),
        ],
        [
            p(120.0, 60.0),
            p(120.0, 60.0),
            p(120.0, 60.0),
            p(120.0, 60.0),
            p(120.0, 60.0),
            p(120.0, 60.0),
        ],
        [
            p(10.0, 0.0),
            p(50.0, 200.0),
            p(200.0, 30.0),
            p(90.0, 4.0),
            p(90.0, 4.0),
            p(350.0, 70.0),
        ],
    ];
    for [primary, secondary, tertiary, neutral, neutral_variant, error] in sets {
        for dark in [false, true] {
            for contrast in CONTRASTS {
                let s = DynamicScheme::build(
                    dark,
                    contrast,
                    Variant::TonalSpot,
                    primary,
                    secondary,
                    tertiary,
                    neutral,
                    neutral_variant,
                    error,
                );
                let c = contrast.value();
                let accent = if dark {
                    [
                        80.0 + 10.0 * c,
                        20.0 - 10.0 * c,
                        30.0 - 10.0 * c,
                        90.0 + 5.0 * c,
                    ]
                } else {
                    [40.0 - 10.0 * c, 100.0, 90.0 - 10.0 * c, 30.0 - 20.0 * c]
                };
                let accents = [
                    (
                        primary,
                        [
                            s.primary,
                            s.on_primary,
                            s.primary_container,
                            s.on_primary_container,
                        ],
                    ),
                    (
                        secondary,
                        [
                            s.secondary,
                            s.on_secondary,
                            s.secondary_container,
                            s.on_secondary_container,
                        ],
                    ),
                    (
                        tertiary,
                        [
                            s.tertiary,
                            s.on_tertiary,
                            s.tertiary_container,
                            s.on_tertiary_container,
                        ],
                    ),
                    (
                        error,
                        [s.error, s.on_error, s.error_container, s.on_error_container],
                    ),
                ];
                for (palette, roles) in accents {
                    for (role, tone) in roles.into_iter().zip(accent) {
                        assert_eq!(role, palette.tone(tone), "{dark} {contrast:?} {tone}");
                    }
                }
                let fixed = [
                    (
                        primary,
                        [
                            s.primary_fixed,
                            s.primary_fixed_dim,
                            s.on_primary_fixed,
                            s.on_primary_fixed_variant,
                        ],
                    ),
                    (
                        secondary,
                        [
                            s.secondary_fixed,
                            s.secondary_fixed_dim,
                            s.on_secondary_fixed,
                            s.on_secondary_fixed_variant,
                        ],
                    ),
                    (
                        tertiary,
                        [
                            s.tertiary_fixed,
                            s.tertiary_fixed_dim,
                            s.on_tertiary_fixed,
                            s.on_tertiary_fixed_variant,
                        ],
                    ),
                ];
                for (palette, roles) in fixed {
                    for (role, tone) in roles.into_iter().zip([90.0, 80.0, 10.0, 30.0]) {
                        assert_eq!(role, palette.tone(tone));
                    }
                }
                assert_eq!(
                    s.inverse_primary,
                    primary.tone(if dark { 40.0 } else { 80.0 })
                );
                assert_eq!(s.surface_tint, s.primary);
                assert_eq!(s.background, s.surface);
                assert_eq!(s.on_background, s.on_surface);
                let surfaces = if dark {
                    [6.0, 6.0, 24.0, 4.0, 10.0, 12.0, 17.0, 22.0, 90.0, 20.0]
                } else {
                    [98.0, 87.0, 98.0, 100.0, 96.0, 94.0, 92.0, 90.0, 20.0, 95.0]
                };
                let roles = [
                    s.surface,
                    s.surface_dim,
                    s.surface_bright,
                    s.surface_container_lowest,
                    s.surface_container_low,
                    s.surface_container,
                    s.surface_container_high,
                    s.surface_container_highest,
                    s.inverse_surface,
                    s.inverse_on_surface,
                ];
                for (role, tone) in roles.into_iter().zip(surfaces) {
                    assert_eq!(role, neutral.tone(tone), "{dark} {tone}");
                }
                let (on_surface, variant, on_variant, outline, outline_variant) = if dark {
                    (
                        90.0 + 10.0 * c,
                        30.0,
                        80.0 + 10.0 * c,
                        60.0 + 10.0 * c,
                        30.0 + 10.0 * c,
                    )
                } else {
                    (
                        10.0 - 10.0 * c,
                        90.0,
                        30.0 - 10.0 * c,
                        50.0 - 10.0 * c,
                        80.0 - 10.0 * c,
                    )
                };
                assert_eq!(s.on_surface, neutral.tone(on_surface));
                assert_eq!(s.surface_variant, neutral_variant.tone(variant));
                assert_eq!(s.on_surface_variant, neutral_variant.tone(on_variant));
                assert_eq!(s.outline, neutral_variant.tone(outline));
                assert_eq!(s.outline_variant, neutral_variant.tone(outline_variant));
            }
        }
    }
}

// ------------------------------------------------------------ cases 5 and 6

/// The solve-only entry is the colour of `from_hct`, without the measurement.
#[test]
fn argb_of_is_the_colour_of_from_hct() {
    for hue in (0..360).step_by(7) {
        for chroma in [0.0, 4.0, 16.0, 48.0, 84.0, 200.0] {
            for tone in [0.0, 1.0, 10.0, 37.5, 50.0, 80.0, 99.0, 100.0] {
                let hue = f64::from(hue);
                assert_eq!(
                    Hct::argb_of(hue, chroma, tone),
                    Hct::from_hct(hue, chroma, tone).argb()
                );
                assert_eq!(
                    Hct::argb_of(hue, chroma, tone),
                    TonalPalette::from_hue_and_chroma(hue, chroma).tone(tone)
                );
            }
        }
    }
    // Out-of-range input, as before: tone clamps, hue wraps, negative chroma is grey.
    assert_eq!(Hct::argb_of(30.0, 50.0, 150.0), Argb::WHITE);
    assert_eq!(Hct::argb_of(30.0, 50.0, -5.0), Argb::BLACK);
    assert_eq!(
        Hct::argb_of(-330.0, 50.0, 50.0),
        Hct::argb_of(30.0, 50.0, 50.0)
    );
    assert_eq!(
        Hct::argb_of(30.0, -1.0, 50.0),
        Hct::argb_of(30.0, 0.0, 50.0)
    );
}

/// A NaN in a request counts as 0, like a tone below the range; an infinite
/// hue has no direction and counts as 0 too. Before the fix these fell through
/// the solver into an arbitrary saturated colour.
#[test]
fn a_non_finite_request_has_a_defined_colour() {
    let nan = f64::NAN;
    assert_eq!(
        Hct::from_hct(nan, 50.0, 50.0),
        Hct::from_hct(0.0, 50.0, 50.0)
    );
    assert_eq!(
        Hct::from_hct(f64::INFINITY, 50.0, 50.0),
        Hct::from_hct(0.0, 50.0, 50.0)
    );
    assert_eq!(
        Hct::from_hct(f64::NEG_INFINITY, 50.0, 50.0),
        Hct::from_hct(0.0, 50.0, 50.0)
    );
    assert_eq!(
        Hct::from_hct(120.0, nan, 50.0),
        Hct::from_hct(120.0, 0.0, 50.0)
    );
    assert_eq!(Hct::from_hct(120.0, 50.0, nan).argb(), Argb::BLACK);
    assert_eq!(Hct::from_hct(nan, nan, nan).argb(), Argb::BLACK);
    // Infinite chroma and tone already had a meaning: the most chroma the
    // display has, and the ends of the tone range.
    assert_eq!(
        Hct::from_hct(120.0, f64::INFINITY, 50.0),
        Hct::from_hct(120.0, 1000.0, 50.0)
    );
    assert_eq!(
        Hct::from_hct(120.0, 50.0, f64::INFINITY).argb(),
        Argb::WHITE
    );
    assert_eq!(
        Hct::from_hct(120.0, 50.0, f64::NEG_INFINITY).argb(),
        Argb::BLACK
    );

    let palette = TonalPalette::from_hue_and_chroma(270.0, 48.0);
    assert_eq!(palette.tone(nan), Argb::BLACK);
    assert_eq!(palette.get_hct(nan).argb(), Argb::BLACK);
    assert_eq!(Hct::argb_of(nan, 50.0, 50.0), Hct::argb_of(0.0, 50.0, 50.0));

    let mut hct = Hct::from_hct(120.0, 40.0, 50.0);
    hct.set_tone(nan);
    assert_eq!(hct.argb(), Argb::BLACK);
}

// ------------------------------------------------------------ case 7

/// FNV-1a over the quantizer's answer: colours and populations, in order.
fn fingerprint(quantized: &[(Argb, u32)]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for (colour, population) in quantized {
        for byte in colour
            .0
            .to_le_bytes()
            .into_iter()
            .chain(population.to_le_bytes())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    hash
}

fn pictures() -> [Vec<u32>; 4] {
    [
        // Every pixel a different colour.
        (0..96u32 * 96)
            .map(|i| 0xFF00_0000 | (i.wrapping_mul(2_654_435_761) >> 8))
            .collect(),
        // The picture of `bench_r49`, smaller: runs and a few hundred colours.
        (0..128u32 * 128)
            .map(|i| {
                let (x, y) = (i % 128, i / 128);
                0xFF00_0000 | ((x / 4 * 8) << 16) | ((y / 4 * 8) << 8) | ((x + y) / 8 * 8)
            })
            .collect(),
        // A smooth gradient with some translucent pixels, which do not count.
        (0..200u32 * 100)
            .map(|i| {
                let (x, y) = (i % 200, i / 200);
                let alpha = if i % 37 == 0 { 0x80 } else { 0xFF };
                (alpha << 24) | ((x * 255 / 199) << 16) | ((y * 255 / 99) << 8) | (255 - x)
            })
            .collect(),
        // Five flat colours of very different areas.
        (0..10_000u32)
            .map(|i| match i % 100 {
                0..=59 => 0xFF10_2030,
                60..=84 => 0xFFE0_4020,
                85..=94 => 0xFF20_C060,
                95..=98 => 0xFFF0_F0F0,
                _ => 0xFF80_20C0,
            })
            .collect(),
    ]
}

/// The quantizer's cost work (the pixel hash, the flat distance table, the
/// single moment table) leaves its answers as they were: fingerprints taken
/// with the code before that work.
#[test]
fn the_quantizer_answers_are_the_ones_before_the_cost_work() {
    let got: Vec<(usize, u64)> = pictures()
        .iter()
        .flat_map(|picture| {
            [128, 16].map(|max| {
                let quantized = quantize_celebi(picture, max);
                (quantized.len(), fingerprint(&quantized))
            })
        })
        .collect();
    assert_eq!(got, EXPECTED_QUANTIZED, "{got:#x?}");
}

const EXPECTED_QUANTIZED: [(usize, u64); 8] = [
    (128, 0x7C8C_8850_8B1C_8CA4),
    (16, 0x43D6_537A_A479_8342),
    (128, 0x04FE_42AF_6100_520A),
    (16, 0xB085_B12B_50C3_E7EA),
    (128, 0x9971_F0ED_AFF5_846B),
    (16, 0x8CF6_5F83_3A76_D907),
    (5, 0x7B59_9100_9195_1214),
    (5, 0x7B59_9100_9195_1214),
];

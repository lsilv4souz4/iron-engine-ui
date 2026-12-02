//! Every colour role of `DynamicScheme`, for 6 seeds x 9 variants x
//! dark/light x 4 contrast levels, against a snapshot taken before the
//! performance work on the colour module. A performance change must leave
//! every one of these colours exactly as it was.
//!
//! `tests/data/scheme_snapshot_r49.txt` holds the schemes as built by
//! `DynamicScheme::from_seed_variant`; `scheme_contrast_snapshot_r49.txt`
//! holds the same schemes after `ensure_text_contrast` with the floor the
//! theme applies (7.0 at high contrast, 4.5 otherwise), without the three
//! alias roles (`background`, `on_background`, `surface_tint`), which
//! now follow their source roles and which have their own test.
//!
//! To regenerate after a deliberate colour change (native only):
//! `UPDATE_SNAPSHOTS=1 cargo test -p md3-design --test color_scheme_snapshot_r49`.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::{Argb, ContrastLevel, DynamicScheme, Variant};
use std::fmt::Write as _;

const SEEDS: [u32; 6] = [
    0xFF67_50A4,
    0xFF42_85F4,
    0xFFFF_DE3F,
    0xFF00_897B,
    0xFF80_8080,
    0xFFE9_1E63,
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

/// Every public `Argb` field of the scheme, by name. The destructuring has
/// no `..`, so a new role does not compile until it is listed.
fn roles(scheme: &DynamicScheme) -> Vec<(&'static str, Argb)> {
    let DynamicScheme {
        is_dark: _,
        contrast_level: _,
        variant: _,
        primary_palette: _,
        secondary_palette: _,
        tertiary_palette: _,
        neutral_palette: _,
        neutral_variant_palette: _,
        error_palette: _,
        primary,
        on_primary,
        primary_container,
        on_primary_container,
        inverse_primary,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        surface_dim,
        surface_bright,
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        inverse_surface,
        inverse_on_surface,
        outline,
        outline_variant,
        shadow,
        scrim,
        surface_tint,
        background,
        on_background,
    } = *scheme;
    vec![
        ("primary", primary),
        ("on_primary", on_primary),
        ("primary_container", primary_container),
        ("on_primary_container", on_primary_container),
        ("inverse_primary", inverse_primary),
        ("primary_fixed", primary_fixed),
        ("primary_fixed_dim", primary_fixed_dim),
        ("on_primary_fixed", on_primary_fixed),
        ("on_primary_fixed_variant", on_primary_fixed_variant),
        ("secondary", secondary),
        ("on_secondary", on_secondary),
        ("secondary_container", secondary_container),
        ("on_secondary_container", on_secondary_container),
        ("secondary_fixed", secondary_fixed),
        ("secondary_fixed_dim", secondary_fixed_dim),
        ("on_secondary_fixed", on_secondary_fixed),
        ("on_secondary_fixed_variant", on_secondary_fixed_variant),
        ("tertiary", tertiary),
        ("on_tertiary", on_tertiary),
        ("tertiary_container", tertiary_container),
        ("on_tertiary_container", on_tertiary_container),
        ("tertiary_fixed", tertiary_fixed),
        ("tertiary_fixed_dim", tertiary_fixed_dim),
        ("on_tertiary_fixed", on_tertiary_fixed),
        ("on_tertiary_fixed_variant", on_tertiary_fixed_variant),
        ("error", error),
        ("on_error", on_error),
        ("error_container", error_container),
        ("on_error_container", on_error_container),
        ("surface", surface),
        ("on_surface", on_surface),
        ("surface_variant", surface_variant),
        ("on_surface_variant", on_surface_variant),
        ("surface_dim", surface_dim),
        ("surface_bright", surface_bright),
        ("surface_container_lowest", surface_container_lowest),
        ("surface_container_low", surface_container_low),
        ("surface_container", surface_container),
        ("surface_container_high", surface_container_high),
        ("surface_container_highest", surface_container_highest),
        ("inverse_surface", inverse_surface),
        ("inverse_on_surface", inverse_on_surface),
        ("outline", outline),
        ("outline_variant", outline_variant),
        ("shadow", shadow),
        ("scrim", scrim),
        ("surface_tint", surface_tint),
        ("background", background),
        ("on_background", on_background),
    ]
}

const ALIASES: [&str; 3] = ["surface_tint", "background", "on_background"];

/// One line per scheme: its inputs, then `role=AARRGGBB` for every role.
fn render(with_contrast_floor: bool) -> String {
    let mut out = String::new();
    for seed in SEEDS {
        for variant in VARIANTS {
            for dark in [false, true] {
                for contrast in CONTRASTS {
                    let mut scheme =
                        DynamicScheme::from_seed_variant(Argb(seed), variant, dark, contrast);
                    write!(out, "{seed:08X} {variant:?} dark={dark} {contrast:?}").unwrap();
                    if with_contrast_floor {
                        let floor = if contrast == ContrastLevel::High {
                            7.0
                        } else {
                            4.5
                        };
                        let met = scheme.ensure_text_contrast(floor);
                        write!(out, " met={met}").unwrap();
                    }
                    for (name, colour) in roles(&scheme) {
                        if with_contrast_floor && ALIASES.contains(&name) {
                            continue;
                        }
                        write!(out, " {name}={:08X}", colour.0).unwrap();
                    }
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn check(name: &str, snapshot: &str, actual: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name);
        std::fs::write(path, actual).unwrap();
        return;
    }
    let expected: Vec<&str> = snapshot.lines().collect();
    let got: Vec<&str> = actual.lines().collect();
    assert_eq!(got.len(), 6 * 9 * 2 * 4, "{name}: scheme count");
    assert_eq!(expected.len(), got.len(), "{name}: snapshot line count");
    for (index, (expected, got)) in expected.iter().zip(&got).enumerate() {
        if expected != got {
            let changed: Vec<String> = expected
                .split(' ')
                .zip(got.split(' '))
                .filter(|(a, b)| a != b)
                .map(|(a, b)| format!("{a} -> {b}"))
                .collect();
            panic!(
                "{name} line {}: {}\n  changed: {}",
                index + 1,
                got.split(" primary=").next().unwrap_or_default(),
                changed.join(", ")
            );
        }
    }
}

#[test]
fn every_role_of_every_scheme_is_the_snapshot() {
    check(
        "scheme_snapshot_r49.txt",
        include_str!("data/scheme_snapshot_r49.txt"),
        &render(false),
    );
}

#[test]
fn every_role_after_the_text_contrast_floor_is_the_snapshot() {
    check(
        "scheme_contrast_snapshot_r49.txt",
        include_str!("data/scheme_contrast_snapshot_r49.txt"),
        &render(true),
    );
}

#[test]
fn the_snapshot_lists_all_49_roles() {
    let scheme = DynamicScheme::from_seed_color(Argb(SEEDS[0]), false, ContrastLevel::Standard);
    assert_eq!(roles(&scheme).len(), 49);
}

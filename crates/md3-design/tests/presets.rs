//! Theme preset table (ids, names, variants and application).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::collections::HashSet;

use md3_design::color::{ContrastLevel, Variant};
use md3_design::presets::PRESETS;
use md3_design::{DesignConfig, ThemeManager, ThemePreset, MATERIAL3_SEED};

fn is_snake_case(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !id.ends_with('_')
        && !id.contains("__")
}

#[test]
fn there_are_at_least_30_presets_and_baseline_comes_first() {
    assert!(PRESETS.len() >= 30, "found {} presets", PRESETS.len());
    assert_eq!(ThemePreset::all().len(), PRESETS.len());
    assert_eq!(ThemePreset::all().first().map(|p| p.id), Some("baseline"));
}

#[test]
fn ids_are_unique_and_snake_case() {
    let mut seen = HashSet::new();
    for preset in ThemePreset::all() {
        assert!(is_snake_case(preset.id), "invalid id: {:?}", preset.id);
        assert!(seen.insert(preset.id), "duplicate id: {:?}", preset.id);
    }
}

#[test]
fn names_are_non_empty_and_unique() {
    let mut seen = HashSet::new();
    for preset in ThemePreset::all() {
        assert!(
            !preset.name.trim().is_empty(),
            "empty name for {}",
            preset.id
        );
        assert!(
            seen.insert(preset.name),
            "duplicate name: {:?}",
            preset.name
        );
    }
}

#[test]
fn every_variant_is_used_by_some_preset() {
    let variants = [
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
    for variant in variants {
        assert!(
            ThemePreset::all().iter().any(|p| p.variant == variant),
            "no preset uses {variant:?}"
        );
    }
}

#[test]
fn at_least_four_presets_have_medium_or_high_contrast() {
    let count = ThemePreset::all()
        .iter()
        .filter(|p| matches!(p.contrast, ContrastLevel::Medium | ContrastLevel::High))
        .count();
    assert!(count >= 4, "found {count} medium/high presets");
}

#[test]
fn find_returns_the_matching_preset() {
    assert_eq!(ThemePreset::find("ocean").map(|p| p.name), Some("Ocean"));
    assert_eq!(
        ThemePreset::find("baseline").map(|p| p.id),
        Some("baseline")
    );
    assert!(ThemePreset::find("missing").is_none());
    assert!(ThemePreset::find("").is_none());
}

#[test]
fn every_preset_applies_its_seed_variant_and_contrast() {
    for preset in ThemePreset::all() {
        let mut theme = ThemeManager::new(preset.seed, false, ContrastLevel::Standard);
        preset.apply(&mut theme);
        assert_eq!(theme.seed_color(), preset.seed, "seed of {}", preset.id);
        assert_eq!(theme.variant(), preset.variant, "variant of {}", preset.id);
        assert_eq!(
            theme.config().contrast,
            preset.contrast,
            "contrast of {}",
            preset.id
        );
    }
}

#[test]
fn preset_config_keeps_light_dark_choice() {
    for preset in ThemePreset::all() {
        let dark = preset.config(DesignConfig::default().with_dark(true));
        assert!(dark.dark, "dark flag lost for {}", preset.id);
    }
}

#[test]
fn default_design_config_is_unchanged() {
    let config = DesignConfig::default();
    assert_eq!(config.seed, MATERIAL3_SEED);
    assert_eq!(config.variant, Variant::TonalSpot);
}

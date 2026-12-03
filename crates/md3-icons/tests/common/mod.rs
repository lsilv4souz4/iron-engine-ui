//! Shared helpers for the subset tests (E57.7). Test-only code.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use md3_icons::{MaterialSymbol, MATERIAL_SYMBOLS};

/// The three font styles of the embedded Material Symbols fonts.
pub const STYLES: [&str; 3] = ["Outlined", "Rounded", "Sharp"];

/// The full embedded font of `style` (the 9 to 15 MB file in the style's own package).
pub fn full(style: &str) -> Vec<u8> {
    let path = format!(
        "{}/../md3-icons-{}/assets/{style}.ttf",
        env!("CARGO_MANIFEST_DIR"),
        style.to_lowercase()
    );
    std::fs::read(path).unwrap()
}

/// Fixed sample sets of `n` symbols (10, 50 or 200): every k-th entry of the
/// sorted catalog, so the sets are reproducible and not chosen by taste.
/// They are a uniform sample, not a list of icons an app uses.
pub fn sample(n: usize) -> Vec<&'static MaterialSymbol> {
    let step = match n {
        10 => 430,
        50 => 86,
        _ => 21,
    };
    MATERIAL_SYMBOLS.iter().step_by(step).take(n).collect()
}

pub fn codepoints(set: &[&MaterialSymbol]) -> Vec<char> {
    set.iter().map(|s| s.codepoint).collect()
}

//! Quantizer and image scoring for dynamic color extraction (Material Seed Color)

use crate::color::hct::Hct;
use crate::color::srgb::Argb;
use std::collections::HashMap;

/// Extracts a seed color from an ARGB pixel buffer.
///
/// A light, in-house heuristic: a 5-bit-per-channel histogram over up to ~1000
/// samples, scored by proportion and chroma. It is not the Celebi/Wu quantizer nor
/// the Score of the Material Color Utilities. Returns the true mean of the colors
/// of the winning group, not the group's truncated color.
pub fn extract_seed_color(pixels: &[u32]) -> Argb {
    if pixels.is_empty() {
        return Argb::from_rgb(0x67, 0x50, 0xA4); // the default MD3 purple
    }

    // A simplified histogram over a sample
    // bucket -> (count, sum r, sum g, sum b)
    let mut counts: HashMap<u32, (u32, u64, u64, u64)> = HashMap::new();
    let step = (pixels.len() / 1000).max(1);

    for &pix in pixels.iter().step_by(step) {
        let argb = Argb(pix);
        if argb.a() < 128 {
            continue; // very transparent pixels do not count
        }
        // Drop the 3 low bits of each channel to group similar tones
        let quantized = Argb::from_rgb(argb.r() & 0xF8, argb.g() & 0xF8, argb.b() & 0xF8).0;
        let entry = counts.entry(quantized).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        entry.1 += u64::from(argb.r());
        entry.2 += u64::from(argb.g());
        entry.3 += u64::from(argb.b());
    }

    // Score the candidates, favoring chroma and a fair share of the picture
    let mut best_color = Argb::from_rgb(0x67, 0x50, 0xA4);
    let mut max_score = -1.0;

    let mut buckets: Vec<_> = counts.into_iter().collect();
    buckets.sort_unstable_by_key(|(key, _)| *key); // deterministic tie-break
    for (_, (count, r, g, b)) in buckets {
        let n = u64::from(count.max(1));
        let argb = Argb::from_rgb((r / n) as u8, (g / n) as u8, (b / n) as u8);
        let hct = Hct::from_argb(argb);
        let chroma = hct.chroma();
        let tone = hct.tone();

        // Leave out near-blacks, near-whites and colorless tones
        if tone < 10.0 || tone > 90.0 || chroma < 8.0 {
            continue;
        }

        // The score: share of the sample and chroma
        let proportion = count as f64 / (pixels.len() / step) as f64;
        let score = proportion * 0.7 + (chroma / 120.0).min(1.0) * 0.3;

        if score > max_score {
            max_score = score;
            best_color = argb;
        }
    }

    best_color
}

/// Quantizes the image with the Celebi method of Material Color Utilities (Wu for
/// the initial clusters, refined by weighted k-means in L*a*b*).
///
/// Only opaque pixels (alpha 255) are used. Returns up to `max_colors` pairs
/// (color, pixel count), without repeated colors. An empty image or one with no
/// opaque pixels returns an empty list. The MCU uses `max_colors = 128` to extract the
/// seed color.
pub fn quantize_celebi(pixels: &[u32], max_colors: usize) -> Vec<(Argb, u32)> {
    crate::color::celebi::quantize_celebi(pixels, max_colors)
}

/// Scores quantized colors with the `Score` of Material Color Utilities and
/// returns up to `desired` seed colors, from best to worst, with well-separated
/// hues (at least 15°).
///
/// Discards colors with almost no chroma (< 5) or of a rare hue (< 1% of the image
/// in the ±15° neighborhood). If nothing is left, returns only the MCU's fallback
/// blue (`#4285F4`).
pub fn score_colors(colors_to_population: &[(Argb, u32)], desired: usize) -> Vec<Argb> {
    crate::color::celebi::score(colors_to_population, desired)
}

/// Extracts seed colors from an image with Google's official method
/// (`QuantizerCelebi` with 128 colors + `Score`), the same as
/// the Material Color Utilities' `sourceColorFromImage`.
///
/// Unlike [`extract_seed_color`] (own lightweight heuristic, kept
/// as is): this one walks all opaque pixels and is slower, but
/// picks the same seed as Material You. The first item is the main
/// seed; the list is never empty (with no candidates, you get the blue `#4285F4`).
pub fn extract_seed_colors_scored(pixels: &[u32], desired: usize) -> Vec<Argb> {
    score_colors(&quantize_celebi(pixels, 128), desired)
}

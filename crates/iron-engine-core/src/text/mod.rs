//! # iron_engine_ui Text module
//!
//! FontDB and Swash integration for text measurement and MD3 typography.

pub mod atlas;
pub mod cluster_raster;
pub mod diff;
pub mod edit;
pub mod effects;
pub mod font_system;
pub mod hyphenation;
pub mod layout;
pub(crate) mod linebreak;
pub mod opentype;
pub mod quads;
pub mod suggest;

pub use atlas::{AtlasStats, CachedGlyph, GlyphAtlas};
pub use cluster_raster::{
    cluster_rasterizer, install_cluster_rasterizer, ClusterBitmap, ClusterRasterizer,
};
pub use font_system::{
    install_font_discovery, install_font_file_reader, register_embedded_font, DefaultFontDiscovery,
    FontBytes, FontDiscovery, FontLoadError, FontPlatform, FontSourceConfig, FontSystem,
};
pub use layout::TextCacheBudgetError;
use unicode_segmentation::UnicodeSegmentation;

/// Splits the text into a list of slices (&str) representing Unicode extended grapheme clusters (UAX #29).
pub fn grapheme_clusters(s: &str) -> Vec<&str> {
    UnicodeSegmentation::graphemes(s, true).collect()
}

/// Returns the real count of visual graphemes in the text.
pub fn grapheme_count(s: &str) -> usize {
    UnicodeSegmentation::graphemes(s, true).count()
}

/// Returns the byte offset of the grapheme before the given position.
pub fn prev_grapheme_boundary(s: &str, cursor_chars: usize) -> usize {
    let clusters = grapheme_clusters(s);
    if cursor_chars == 0 || clusters.is_empty() {
        0
    } else {
        cursor_chars.saturating_sub(1).min(clusters.len())
    }
}

/// Returns the next grapheme index.
pub fn next_grapheme_boundary(s: &str, cursor_chars: usize) -> usize {
    let count = grapheme_count(s);
    (cursor_chars + 1).min(count)
}

/// Removes the grapheme cluster before the cursor position (correct Backspace).
pub fn remove_grapheme_before(s: &str, cursor_idx: usize) -> (String, usize) {
    let clusters = grapheme_clusters(s);
    if cursor_idx == 0 || clusters.is_empty() {
        return (s.to_string(), 0);
    }
    let target_idx = cursor_idx.saturating_sub(1).min(clusters.len() - 1);
    let mut result = String::with_capacity(s.len());
    for (i, cluster) in clusters.iter().enumerate() {
        if i != target_idx {
            result.push_str(cluster);
        }
    }
    (result, target_idx)
}

/// Removes the grapheme cluster at the cursor position (correct Delete).
pub fn remove_grapheme_at(s: &str, cursor_idx: usize) -> String {
    let clusters = grapheme_clusters(s);
    if cursor_idx >= clusters.len() {
        return s.to_string();
    }
    let mut result = String::with_capacity(s.len());
    for (i, cluster) in clusters.iter().enumerate() {
        if i != cursor_idx {
            result.push_str(cluster);
        }
    }
    result
}

/// Inserts a text at a grapheme boundary and returns the new string and the new cursor position (in grapheme count).
/// If the inserted text merges with the previous grapheme (such as a Unicode combining mark),
/// the new cursor reflects the real grapheme count of the resulting prefix, avoiding invalid indices.
pub fn insert_at_grapheme_boundary(
    original: &str,
    cursor_col: usize,
    text: &str,
) -> (String, usize) {
    let clusters = grapheme_clusters(original);
    let col = cursor_col.min(clusters.len());

    let mut prefix = String::new();
    for cluster in clusters.iter().take(col) {
        prefix.push_str(cluster);
    }
    prefix.push_str(text);

    let mut new_string = String::with_capacity(original.len() + text.len());
    new_string.push_str(&prefix);
    for cluster in clusters.iter().skip(col) {
        new_string.push_str(cluster);
    }

    let total_count = grapheme_count(&new_string);
    let new_cursor = grapheme_count(&prefix).min(total_count);
    (new_string, new_cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_insert_at_grapheme_boundary_combining_mark() {
        let (res, cursor) = insert_at_grapheme_boundary("e", 1, "\u{0301}");
        assert_eq!(res, "e\u{0301}");
        assert_eq!(cursor, 1);
    }

    #[test]
    fn test_insert_at_grapheme_boundary_regular() {
        let (res, cursor) = insert_at_grapheme_boundary("hello", 2, "x");
        assert_eq!(res, "hexllo");
        assert_eq!(cursor, 3);
    }
}

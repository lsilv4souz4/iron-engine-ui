//! The per-platform font family lists: primary faces, emoji faces and the
//! fallback order.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

/// Basic Latin coverage required from a primary face (rejects symbol fonts).
pub(super) const PRIMARY_PROBE: &str = "AaZz09";

/// Platform family order for the primary face. Windows keeps the historical
/// order (Segoe UI, Roboto, Arial), then the generic sans-serif.
pub(super) fn primary_families() -> &'static [&'static str] {
    let platform = font_system::font_platform();
    if platform == FontPlatform::Windows {
        &["Segoe UI", "Roboto", "Arial"]
    } else if platform == FontPlatform::Apple {
        // Never SF or New York (FONTES_E_ICONES.md, rule 2).
        &["Helvetica Neue", "Helvetica", "Roboto", "Arial"]
    } else if platform == FontPlatform::Android {
        &["Roboto", "Noto Sans", "Droid Sans"]
    } else {
        &[
            "Roboto",
            "Noto Sans",
            "Cantarell",
            "Ubuntu",
            "DejaVu Sans",
            "Liberation Sans",
            "Arial",
        ]
    }
}

/// Families tried, in order, for emoji clusters before any database scan.
pub(super) const EMOJI_FAMILIES: &[&str] = &[
    "Segoe UI Emoji",
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Twemoji Mozilla",
    "EmojiOne Color",
    "Segoe UI Symbol",
    "Noto Emoji",
];

/// Families tried, in order, for other uncovered clusters before a database scan.
pub(super) fn fallback_families() -> &'static [&'static str] {
    let platform = font_system::font_platform();
    if platform == FontPlatform::Windows {
        &[
            "Segoe UI",
            "Segoe UI Symbol",
            "Segoe UI Historic",
            "Nirmala UI",
            "Microsoft YaHei UI",
            "Microsoft YaHei",
            "Yu Gothic UI",
            "Malgun Gothic",
            "Microsoft JhengHei UI",
            "Leelawadee UI",
            "Ebrima",
            "Gadugi",
            "Myanmar Text",
            "Javanese Text",
            "Mongolian Baiti",
            "Microsoft Himalaya",
            "Sylfaen",
            "Cambria Math",
            "Segoe UI Emoji",
        ]
    } else if platform == FontPlatform::Apple {
        &[
            "Helvetica Neue",
            "PingFang SC",
            "Hiragino Sans",
            "Apple SD Gothic Neo",
            "Geeza Pro",
            "Arial Hebrew",
            "Kohinoor Devanagari",
            "Thonburi",
            "Apple Symbols",
            "Apple Color Emoji",
        ]
    } else {
        &[
            "Noto Sans",
            "Noto Sans CJK SC",
            "Noto Sans CJK JP",
            "Noto Sans Arabic",
            "Noto Sans Hebrew",
            "Noto Sans Devanagari",
            "Noto Sans Thai",
            "Noto Sans Symbols",
            "Noto Sans Symbols2",
            "DejaVu Sans",
            "Noto Color Emoji",
        ]
    }
}

//! Row of the results list (`PaletteRow`).

use super::*;

/// How the result rows show a command's shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShortcutStyle {
    /// Plain text on the right of the row (`Ctrl+K`, `⌘K`).
    #[default]
    Text,
    /// Keycaps drawn by [`Md3Kbd`](crate::widgets::Md3Kbd).
    Kbd,
}

/// A row of the result list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteRow {
    /// Section title (never active).
    Header(String),
    /// Command item.
    Item(PaletteItem),
}

impl PaletteRow {
    pub(super) fn key(&self, salt: u64) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ salt;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        match self {
            Self::Header(title) => {
                eat(b"h");
                eat(title.as_bytes());
            }
            Self::Item(item) => {
                eat(b"i");
                eat(&(item.source as u64).to_le_bytes());
                eat(item.id.as_bytes());
            }
        }
        h
    }
}

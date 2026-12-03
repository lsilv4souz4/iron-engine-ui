//! Palette result items, sources (`PaletteSource`) and ordering.

use super::*;

/// One result of a [`PaletteSource`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaletteItem {
    /// Id inside its source.
    pub id: String,
    /// Displayed title of the item.
    pub title: String,
    /// Section of the item.
    pub section: String,
    /// Shortcut text shown on the right.
    pub shortcut: Option<String>,
    /// Optional icon of the item.
    pub icon: Option<&'static str>,
    /// Whether the item is enabled.
    pub enabled: bool,
    /// Fuzzy score (0 for an empty query).
    pub score: i32,
    /// Byte offsets of the matched characters of `title` (bold).
    pub positions: Vec<usize>,
    /// Tie-break: position in the source.
    pub order: usize,
    /// Index of the source in the palette (set by the palette).
    pub source: usize,
}

/// A provider of palette items (P-31). The [`CommandRegistry`] is the
/// default one.
pub trait PaletteSource {
    /// Appends the items matching `text` (all of them for an empty text).
    fn query(&self, text: &str, out: &mut Vec<PaletteItem>);
    /// Runs an item this source produced. `true` when something ran.
    fn run(&self, _item: &PaletteItem) -> bool {
        false
    }
}

impl PaletteSource for CommandRegistry {
    fn query(&self, text: &str, out: &mut Vec<PaletteItem>) {
        self.query_with(text, iron_engine_core::core::keyboard::key_platform(), out);
    }
    fn run(&self, item: &PaletteItem) -> bool {
        CommandRegistry::run(self, &item.id)
    }
}

impl CommandRegistry {
    /// [`PaletteSource::query`] with the shortcut text of `platform`.
    pub fn query_with(&self, text: &str, platform: KeyPlatform, out: &mut Vec<PaletteItem>) {
        let mut guard = self.inner.borrow_mut();
        let inner = &mut *guard;
        inner.query.clear();
        inner.query.extend(fold_query(text));
        if inner.query.is_empty() {
            out.extend(
                inner
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| Self::item(e, i, platform)),
            );
            return;
        }
        let mut positions = Vec::new();
        for (order, entry) in inner.entries.iter().enumerate() {
            let title = fuzzy_match_prepared(
                &inner.query,
                &entry.title,
                &mut inner.scratch,
                Some(&mut positions),
            );
            let keyword = entry
                .keywords
                .iter()
                .filter_map(|k| fuzzy_match_prepared(&inner.query, k, &mut inner.scratch, None))
                .max()
                .map(|s| s - KEYWORD_PENALTY);
            let score = match (title, keyword) {
                (Some(t), Some(k)) if k > t => {
                    positions.clear();
                    k
                }
                (Some(t), _) => t,
                (None, Some(k)) => {
                    positions.clear();
                    k
                }
                (None, None) => continue,
            };
            let mut item = Self::item(entry, order, platform);
            item.score = score;
            item.positions = std::mem::take(&mut positions);
            out.push(item);
        }
    }
}

/// Ranks matched items: score, then shorter title, then source order.
pub fn rank_items(items: &mut [PaletteItem]) {
    items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.title.len().cmp(&b.title.len()))
            .then(a.source.cmp(&b.source))
            .then(a.order.cmp(&b.order))
    });
}

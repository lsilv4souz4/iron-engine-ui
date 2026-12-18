//! Test tags: a fixed name a test finds a widget by, whatever the language
//! of its label or the id it got in this run (like Compose's `testTag` or the
//! web's `data-testid`). The accessibility tree and the MCP server report it.
//!
//! The registry lives on the UI thread and only holds what the app tagged.
//! It keeps the newest [`MAX_TAGS`] tags, so a screen rebuilt over and over
//! does not grow it without bound.

use crate::core::widget::{Widget, WidgetId};
use std::cell::RefCell;

/// Tags kept at most (the oldest go first).
pub const MAX_TAGS: usize = 4096;

iron_thread_store::thread_store! {
    static TAGS: RefCell<Vec<(WidgetId, String)>> = const { RefCell::new(Vec::new()) };
}

/// Gives widget `id` the test tag `tag` (replacing an earlier one).
pub fn set_test_tag(id: WidgetId, tag: impl Into<String>) {
    let tag = tag.into();
    TAGS.with(|tags| {
        let mut tags = tags.borrow_mut();
        tags.retain(|(other, _)| *other != id);
        if tags.len() >= MAX_TAGS {
            tags.remove(0);
        }
        tags.push((id, tag));
    });
}

/// The test tag of widget `id`, if it has one.
pub fn test_tag(id: WidgetId) -> Option<String> {
    TAGS.with(|tags| {
        tags.borrow()
            .iter()
            .find(|(other, _)| *other == id)
            .map(|(_, tag)| tag.clone())
    })
}

/// Widgets tagged `tag`, newest first (a rebuilt screen tags new widgets).
pub fn widgets_tagged(tag: &str) -> Vec<WidgetId> {
    TAGS.with(|tags| {
        tags.borrow()
            .iter()
            .rev()
            .filter(|(_, t)| t == tag)
            .map(|(id, _)| *id)
            .collect()
    })
}

/// `.with_test_tag("save")` on any widget.
pub trait TestTagExt: Widget + Sized {
    /// Tags this widget for tests (see the [module](self) docs).
    fn with_test_tag(self, tag: impl Into<String>) -> Self {
        set_test_tag(self.id(), tag);
        self
    }
}

impl<W: Widget + Sized> TestTagExt for W {}

#[cfg(test)]
mod tests {
    use super::*;

    // Tag names of their own: on wasm32 every test shares this thread's
    // registry, and other tests tag widgets "save".
    #[test]
    fn tags_are_found_replaced_and_bounded() {
        set_test_tag(WidgetId(9_000_001), "tag-test-save");
        set_test_tag(WidgetId(9_000_002), "tag-test-save");
        assert_eq!(
            widgets_tagged("tag-test-save"),
            vec![WidgetId(9_000_002), WidgetId(9_000_001)]
        );
        set_test_tag(WidgetId(9_000_001), "tag-test-cancel");
        assert_eq!(
            test_tag(WidgetId(9_000_001)).as_deref(),
            Some("tag-test-cancel")
        );
        assert_eq!(widgets_tagged("tag-test-save"), vec![WidgetId(9_000_002)]);
        for i in 0..MAX_TAGS as u64 + 10 {
            set_test_tag(WidgetId(10_000_000 + i), "tag-test-many");
        }
        assert_eq!(widgets_tagged("tag-test-many").len(), MAX_TAGS);
        assert_eq!(test_tag(WidgetId(9_000_002)), None);
    }
}

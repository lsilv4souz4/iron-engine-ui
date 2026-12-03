//! The `VirtualItemProvider` that mounts one `DiffRowView` per visible row.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

/// Feeds the virtual list from the shared model.
pub(super) struct RowProvider {
    pub(super) model: Rc<RefCell<Model>>,
}

impl VirtualItemProvider for RowProvider {
    fn len(&self) -> usize {
        self.model.try_borrow().map_or(0, |m| m.rows.len())
    }

    fn key(&self, index: usize) -> u64 {
        self.model
            .try_borrow()
            .ok()
            .and_then(|m| m.rows.get(index).map(|r| r.key()))
            .unwrap_or(index as u64)
    }

    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let row = self
            .model
            .try_borrow()
            .ok()
            .and_then(|m| m.rows.get(index).copied())
            .unwrap_or(Row::Header(usize::MAX));
        Box::new(DiffRowView {
            id: WidgetId::next(),
            row,
            model: self.model.clone(),
            retained: iron_engine_core::core::dirty::Retained::new(),
        })
    }

    fn accessibility_summary(&self, index: usize) -> String {
        self.model
            .try_borrow()
            .map(|m| m.summary(index))
            .unwrap_or_default()
    }
}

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

    fn estimate_height(&self, index: usize) -> f32 {
        let mut height = [0.0];
        self.estimate_heights(index, &mut height);
        let [height] = height;
        height
    }

    /// The exact heights: the rows are laid out with the same ones.
    fn estimate_heights(&self, start: usize, out: &mut [f32]) {
        let Ok(model) = self.model.try_borrow() else {
            return;
        };
        out.fill(model.row_height());
        let rows = model.rows.get(start..).unwrap_or_default();
        for (height, row) in out.iter_mut().zip(rows) {
            if matches!(row, Row::Fold { .. }) {
                *height = model.height_of(*row);
            }
        }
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

    /// A fold takes the presses `fold_near` sends to it.
    fn finger_reach(&self, index: usize) -> (f32, f32) {
        self.model
            .try_borrow()
            .map_or((0.0, 0.0), |m| m.fold_reach(index))
    }

    /// Only a folded run opens; a line of code is text.
    fn is_activatable(&self, index: usize) -> bool {
        self.model
            .try_borrow()
            .is_ok_and(|m| matches!(m.rows.get(index), Some(Row::Fold { .. })))
    }
}

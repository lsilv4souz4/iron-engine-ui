//! Provider for the mounted tree rows (`TreeRows`).

use super::*;

pub(super) struct TreeRows {
    pub(super) shared: Rc<RefCell<TreeShared>>,
}

impl VirtualItemProvider for TreeRows {
    fn len(&self) -> usize {
        self.shared.borrow().rows.len()
    }
    fn key(&self, index: usize) -> u64 {
        let s = self.shared.borrow();
        s.rows
            .get(index)
            .map(|r| s.provider.key(r.id))
            .unwrap_or(u64::MAX - index as u64)
    }
    fn estimate_height(&self, _: usize) -> f32 {
        self.shared.borrow().row_height()
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let node = self
            .shared
            .borrow()
            .rows
            .get(index)
            .map(|r| r.id)
            .unwrap_or_default();
        Box::new(TreeRowWidget {
            id: WidgetId::next(),
            node,
            shared: self.shared.clone(),
            in_grid: false,
            style: None,
            retained: Retained::new(),
        })
    }
    fn accessibility_summary(&self, index: usize) -> String {
        let s = self.shared.borrow();
        s.rows
            .get(index)
            .map(|r| s.provider.label(r.id))
            .unwrap_or_default()
    }
    fn is_disabled(&self, index: usize) -> bool {
        let s = self.shared.borrow();
        s.rows
            .get(index)
            .is_some_and(|r| s.provider.is_disabled(r.id))
    }
}

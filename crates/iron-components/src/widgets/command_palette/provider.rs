//! Provider of the palette's virtualized rows and assembly of the row widget.

use super::*;

pub(super) struct PaletteProvider {
    pub(super) state: Rc<RefCell<PaletteState>>,
}

impl VirtualItemProvider for PaletteProvider {
    fn len(&self) -> usize {
        self.state.borrow().rows.len()
    }
    fn key(&self, index: usize) -> u64 {
        self.state
            .borrow()
            .keys
            .get(index)
            .copied()
            .unwrap_or(index as u64)
    }
    fn estimate_height(&self, _: usize) -> f32 {
        self.state.borrow().row
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let mut row = PaletteRowWidget {
            id: WidgetId::next(),
            key: self.key(index),
            state: self.state.clone(),
            metrics: UiMetrics::default(),
            kbd: Vec::new(),
        };
        row.sync_kbd();
        Box::new(row)
    }
    fn accessibility_summary(&self, index: usize) -> String {
        match self.state.borrow().rows.get(index) {
            Some(PaletteRow::Header(title)) => title.clone(),
            Some(PaletteRow::Item(item)) => match &item.shortcut {
                Some(shortcut) => format!("{}, {}", item.title, shortcut),
                None => item.title.clone(),
            },
            None => String::new(),
        }
    }
    fn is_disabled(&self, index: usize) -> bool {
        match self.state.borrow().rows.get(index) {
            Some(PaletteRow::Item(item)) => !item.enabled,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- palette

pub(super) type RunCallback = Rc<dyn Fn(&PaletteItem)>;

/// Visits the widget `id` under `root` mutably. `true` when found.
pub(super) fn with_widget(
    root: &mut (dyn Widget + 'static),
    id: WidgetId,
    f: &mut dyn FnMut(&mut (dyn Widget + 'static)),
) -> bool {
    if root.id() == id {
        f(root);
        return true;
    }
    let mut done = false;
    root.visit_children_mut(&mut |child| {
        if !done {
            done = with_widget(child, id, f);
        }
    });
    done
}

//! Palette state shared between the field, the list and the widget (`PaletteState`).

use super::*;

#[derive(Default, Debug)]
pub(super) struct PaletteState {
    pub(super) rows: Vec<PaletteRow>,
    pub(super) keys: Vec<u64>,
    pub(super) active: Option<usize>,
    pub(super) query: String,
    pub(super) requery: bool,
    pub(super) list_stale: bool,
    pub(super) active_stale: bool,
    pub(super) activate: Option<usize>,
    pub(super) active_virtual: Option<WidgetId>,
    pub(super) list_id: Option<WidgetId>,
    pub(super) page: usize,
    /// Height of a result row (dp): the theme's `palette` group, taken at
    /// the last layout.
    pub(super) row: f32,
    pub(super) items: usize,
    /// Text or keycaps for the shortcuts.
    pub(super) shortcut_style: ShortcutStyle,
    /// Platform the shortcut texts were written for.
    pub(super) platform: KeyPlatform,
}

impl PaletteState {
    pub(super) fn selectable(&self, i: usize) -> bool {
        matches!(self.rows.get(i), Some(PaletteRow::Item(_)))
    }
    pub(super) fn first(&self) -> Option<usize> {
        (0..self.rows.len()).find(|i| self.selectable(*i))
    }
    pub(super) fn last(&self) -> Option<usize> {
        (0..self.rows.len()).rev().find(|i| self.selectable(*i))
    }
    /// Moves the active row by `delta` selectable rows, clamped.
    pub(super) fn step(&mut self, delta: isize) {
        let Some(current) = self.active else {
            self.active = if delta >= 0 {
                self.first()
            } else {
                self.last()
            };
            self.active_stale = true;
            return;
        };
        let mut index = current;
        let mut remaining = delta.unsigned_abs();
        let mut i = current;
        while remaining > 0 {
            let next = if delta > 0 {
                i.checked_add(1).filter(|n| *n < self.rows.len())
            } else {
                i.checked_sub(1)
            };
            let Some(n) = next else {
                break;
            };
            i = n;
            if self.selectable(i) {
                index = i;
                remaining -= 1;
            }
        }
        if index != current {
            self.active = Some(index);
            self.active_stale = true;
        }
    }
    pub(super) fn set_active(&mut self, active: Option<usize>) {
        if self.active != active {
            self.active = active;
        }
        self.active_stale = true;
    }
}

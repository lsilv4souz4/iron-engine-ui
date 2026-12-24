//! Keyboard.

use super::*;

impl<S: PlotSpec> Md3Plot<S> {
    // ----------------------------------------------------------- keyboard

    pub(super) fn move_active(&mut self, step: isize) -> bool {
        let (rows, _) = self.spec.dims();
        if rows == 0 {
            return false;
        }
        let (r, c) = match self.active {
            Some(a) => a,
            None => (if step < 0 { rows } else { usize::MAX }, 0),
        };
        let next = if r == usize::MAX {
            0
        } else {
            (r as isize + step).clamp(0, rows as isize - 1) as usize
        };
        // A row with no item (an ignored sankey link, a zero
        // treemap leaf) is skipped in the direction of the step, then in the
        // other; landing on it made the active item vanish.
        let forward = step >= 0;
        let ahead = |from: usize| -> Option<usize> {
            if forward {
                (from..rows).find(|i| self.row_has_item(*i))
            } else {
                (0..=from).rev().find(|i| self.row_has_item(*i))
            }
        };
        let behind = |from: usize| -> Option<usize> {
            if forward {
                (0..from).rev().find(|i| self.row_has_item(*i))
            } else {
                (from + 1..rows).find(|i| self.row_has_item(*i))
            }
        };
        let Some(next) = ahead(next).or_else(|| behind(next)) else {
            return false;
        };
        let c = self.column_with(next, c);
        self.set_active(Some((next, c)));
        true
    }

    fn row_has_item(&self, r: usize) -> bool {
        (0..self.spec.dims().1).any(|c| self.spec.has_item(r, c))
    }

    pub(super) fn column_with(&self, r: usize, prefer: usize) -> usize {
        if self.spec.has_item(r, prefer) {
            return prefer;
        }
        (0..self.spec.dims().1)
            .find(|c| self.spec.has_item(r, *c))
            .unwrap_or(0)
    }

    pub(super) fn switch_column(&mut self, delta: isize) -> bool {
        let (rows, cols) = self.spec.dims();
        if cols < 2 || rows == 0 {
            return false;
        }
        let (r, c) = self.active.unwrap_or((0, 0));
        let mut c = c as isize;
        for _ in 0..cols {
            c = (c + delta).rem_euclid(cols as isize);
            if self.spec.has_item(r, c as usize) {
                self.set_active(Some((r, c as usize)));
                return true;
            }
        }
        false
    }

    pub(super) fn key(&mut self, key_code: u32) -> bool {
        use iron_engine_core::core::keyboard::KeyCode;
        let Some(k) = KeyCode::from_vk(key_code) else {
            return false;
        };
        match k {
            // On an x axis that runs from the right, the left arrow
            // goes to the next item (it is on the left).
            KeyCode::ArrowRight if self.x_mirrored(&self.spec.axes()) => self.move_active(-1),
            KeyCode::ArrowLeft if self.x_mirrored(&self.spec.axes()) => self.move_active(1),
            KeyCode::ArrowRight => self.move_active(1),
            KeyCode::ArrowLeft => self.move_active(-1),
            KeyCode::PageDown => self.move_active(10),
            KeyCode::PageUp => self.move_active(-10),
            KeyCode::Home => {
                self.active = None;
                self.move_active(1)
            }
            KeyCode::End => {
                self.active = None;
                self.move_active(-1)
            }
            KeyCode::ArrowDown => self.switch_column(1),
            KeyCode::ArrowUp => self.switch_column(-1),
            KeyCode::Escape => self.active.take().is_some(),
            _ => false,
        }
    }
}

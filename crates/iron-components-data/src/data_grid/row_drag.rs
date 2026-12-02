//! Dragging rows of the data grid to reorder them.
//!
//! A press on a row that moves mostly vertically past the slop becomes a
//! row drag (a mostly horizontal one is the cell range selection, as
//! before); a line between rows shows where it lands. Ctrl+Up/Down move the
//! focused row by one. The provider's [`RowProvider::move_row`] is asked
//! first; the `with_row_drag` callback runs after every move. Rows can be
//! dragged only in the provider's order: with a sort, a filter, groups or
//! cards the press selects as before.

use super::*;

impl Md3DataGrid {
    /// Lets the user drag rows to reorder them (and move the focused
    /// row with Ctrl+Up/Down). `callback(from, to)` receives provider row
    /// indices: `from` the row that moved and `to` its index afterwards.
    pub fn with_row_drag(mut self, callback: impl Fn(usize, usize) + 'static) -> Self {
        self.row_drag = Some(Rc::new(callback));
        self
    }

    /// Rows show in the provider's order: no sort, filter, groups or cards.
    pub(super) fn row_drag_allowed(&self) -> bool {
        if self.row_drag.is_none() || self.built_cards || !self.sort.is_empty() {
            return false;
        }
        let data = self.data.borrow();
        data.entries.is_none() && data.order.len() == data.provider.len()
    }

    /// Insertion point (page view index, `len` = after the last row) for a
    /// pointer at `y`.
    pub(super) fn row_drop_view(&self, y: f32) -> usize {
        let len = self.page_range().len();
        let Some(list) = self.body() else {
            return len;
        };
        let vp = list.viewport();
        if y < vp.y {
            return 0;
        }
        let i = list.index_at_screen_y(y);
        if i >= len {
            return len;
        }
        let r = list.item_rect(i);
        if y > r.y + r.height * 0.5 {
            i + 1
        } else {
            i
        }
    }

    /// The line painted where the dragged row lands.
    pub(super) fn row_move_line(&self) -> Option<LayoutRect> {
        let Some(HeaderDrag::RowMove { y, .. }) = self.drag else {
            return None;
        };
        let list = self.body()?;
        let vp = list.viewport();
        let len = self.page_range().len();
        let to = self.row_drop_view(y);
        let line_y = if to < len {
            list.item_rect(to).y
        } else if len > 0 {
            let last = list.item_rect(len - 1);
            last.y + last.height
        } else {
            vp.y
        };
        let line = LayoutRect::new(vp.x, line_y - 1.0, vp.width, 2.0);
        let line = line.intersect(vp.inset(0.0, -1.0));
        (!line.is_empty()).then_some(line)
    }

    /// Drops the row dragged from page view `from` at the pointer `y`.
    pub(super) fn drop_row(&mut self, from: usize, y: f32) {
        let to = self.row_drop_view(y);
        self.move_row_view(from, to);
    }

    /// Moves page view `from` so it lands before page view `to` (`to` may be
    /// the row count). Provider indices follow the page.
    pub(super) fn move_row_view(&mut self, from: usize, to: usize) {
        let page = self.page_range();
        let len = page.len();
        if from >= len || to > len || to == from || to == from + 1 {
            return;
        }
        let from_row = page.start + from;
        let to_row = page.start + if to > from { to - 1 } else { to };
        let accepted = self.data.borrow_mut().provider.move_row(from_row, to_row);
        if accepted {
            self.refresh();
            self.move_focus(to_row - page.start + 1, self.focus_col);
            announce(
                fill(
                    self.strings.grid_row_moved_template,
                    &[(to_row + 1).to_string().as_str()],
                ),
                AccessibleLive::Polite,
            );
        }
        if let Some(cb) = self.row_drag.clone() {
            cb(from_row, to_row);
        }
    }

    /// Ctrl+Up/Down: moves the focused row by one.
    pub(super) fn move_row_by(&mut self, key: KeyCode) -> EventResponse {
        if !self.row_drag_allowed() || self.focus_row == 0 {
            return EventResponse::Ignored;
        }
        let view = self.focus_row - 1;
        let len = self.page_range().len();
        match key {
            KeyCode::ArrowUp if view > 0 => self.move_row_view(view, view - 1),
            KeyCode::ArrowDown if view + 1 < len => self.move_row_view(view, view + 2),
            KeyCode::ArrowUp | KeyCode::ArrowDown => {}
            _ => return EventResponse::Ignored,
        }
        EventResponse::Consumed
    }
}

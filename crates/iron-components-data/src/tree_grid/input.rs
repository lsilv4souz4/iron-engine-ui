//! Keyboard, pointer and type-ahead search of `Md3TreeGrid`.

use super::*;

impl Md3TreeGrid {
    /// Type-ahead search over the labels of the visible rows, as in
    /// `Md3TreeView` (the same repeated letter cycles through those starting with it).
    pub(super) fn type_ahead(&mut self, c: char) -> EventResponse {
        self.type_ahead
            .push(c, iron_engine_core::time::Instant::now());
        let found = {
            let s = self.shared.borrow();
            self.type_ahead.find_map(s.rows.len(), s.focus, |i| {
                s.rows
                    .get(i)
                    .filter(|r| !s.provider.is_disabled(r.id))
                    .map(|r| s.provider.label(r.id))
            })
        };
        if let Some(i) = found {
            self.focus_at(Some(i), self.focus_col);
        }
        EventResponse::Consumed
    }

    pub(super) fn focus_at(&mut self, row: Option<usize>, col: usize) {
        let len = self.visible_len();
        self.focus_col = col.min(self.total_cols().saturating_sub(1));
        self.ensure_col_visible(self.focus_col);
        match row {
            None => self.on_header = true,
            Some(r) if len > 0 => {
                self.on_header = false;
                let r = r.min(len - 1);
                self.shared.borrow_mut().focus = r;
                self.focus_body();
            }
            Some(_) => self.on_header = true,
        }
        self.ensure_ids();
    }

    pub(super) fn select(&mut self, index: usize) {
        let mut events = Vec::new();
        {
            let mut s = self.shared.borrow_mut();
            let Some(node) = s.rows.get(index).map(|r| r.id) else {
                return;
            };
            if s.provider.is_disabled(node) {
                return;
            }
            match s.selection {
                TreeSelection::None => return,
                TreeSelection::Single => {
                    if s.selected.contains(&node) {
                        return;
                    }
                    for old in s.selected.drain() {
                        events.push((old, false));
                    }
                    s.selected.insert(node);
                    events.push((node, true));
                }
                TreeSelection::Multi => {
                    if s.selected.remove(&node) {
                        events.push((node, false));
                    } else {
                        s.selected.insert(node);
                        events.push((node, true));
                    }
                }
            }
        }
        if let Some(body) = self.body_mut() {
            body.mark_paint();
        }
        if let Some(cb) = self.on_select.clone() {
            for (node, on) in events {
                cb(node, on);
            }
        }
    }

    pub(super) fn toggle(&mut self, index: usize) {
        let checkboxes = self.shared.borrow().checkboxes;
        if checkboxes {
            let changed = self.shared.borrow_mut().toggle_check(index);
            if let Some(body) = self.body_mut() {
                body.mark_paint();
            }
            if let (Some((node, state)), Some(cb)) = (changed, self.on_check.clone()) {
                cb(node, state);
            }
        } else {
            self.select(index);
        }
    }

    pub(super) fn activate(&mut self, index: usize) {
        let Some(node) = self.visible_node(index) else {
            return;
        };
        if self.shared.borrow().provider.is_disabled(node) {
            return;
        }
        match self.on_activate.clone() {
            Some(cb) => cb(node),
            None => {
                let open = !self.is_expanded(node);
                self.expand(index, open);
            }
        }
    }

    pub(super) fn expand_siblings(&mut self) -> EventResponse {
        let siblings: Vec<NodeId> = {
            let s = self.shared.borrow();
            if s.rows.get(s.focus).is_none() {
                return EventResponse::Ignored;
            }
            let siblings: Vec<NodeId> = s
                .rows
                .siblings_of(s.focus)
                .into_iter()
                .filter_map(|i| s.rows.get(i))
                .filter(|r| r.branch && !s.is_open(r.id))
                .map(|r| r.id)
                .collect();
            siblings
        };
        let reduced = self.reduced;
        let mut changed = Vec::new();
        for node in siblings {
            if self.shared.borrow_mut().set_expanded(node, true, reduced) {
                changed.push(node);
            }
        }
        if !changed.is_empty() {
            self.after_nodes_changed(&changed);
            if let Some(cb) = self.on_expand.clone() {
                for node in changed {
                    cb(node, true);
                }
            }
        }
        EventResponse::Consumed
    }

    /// Rows per page. In fixed mode it keeps `floor(height / row_height)`;
    /// in variable height it counts the rows that start inside the view, by the geometry
    /// of the list (`index_at` from the current top to the bottom edge).
    pub(super) fn rows_per_page(&self) -> usize {
        self.body().map_or(1, |l| {
            let h = l.viewport().height;
            if self.cols.borrow().variable.is_none() {
                return ((h / self.row_height.max(1.0)).floor() as usize).max(1);
            }
            let top = l.scroll_offset();
            let first = l.index_at_precise(top);
            let bottom = l.index_at_precise(top + f64::from(h));
            bottom.saturating_sub(first).max(1)
        })
    }

    /// Right/Left of the tree: `true` when handled (expanded, collapsed
    /// or went to the child or the parent).
    pub(super) fn tree_horizontal(&mut self, right: bool, to_child: bool) -> bool {
        let (focus, row, expanded) = {
            let s = self.shared.borrow();
            let Some(row) = s.rows.get(s.focus) else {
                return false;
            };
            (s.focus, row, s.is_open(row.id))
        };
        if right {
            if row.branch && !expanded {
                self.expand(focus, true);
                return true;
            }
            if to_child && row.branch {
                let child = self
                    .shared
                    .borrow()
                    .rows
                    .get(focus + 1)
                    .is_some_and(|r| r.level == row.level + 1);
                if child {
                    let col = self.focus_col;
                    self.focus_at(Some(focus + 1), col);
                }
                return true;
            }
            false
        } else {
            if row.branch && expanded {
                self.expand(focus, false);
                return true;
            }
            let parent = self.shared.borrow().rows.parent_of(focus);
            match parent {
                Some(parent) => {
                    let col = self.focus_col;
                    self.focus_at(Some(parent), col);
                    true
                }
                None => to_child,
            }
        }
    }

    pub(super) fn handle_key(&mut self, key: KeyCode, shift: bool, ctrl: bool) -> EventResponse {
        let len = self.visible_len();
        let multi = self.shared.borrow().selection == TreeSelection::Multi;
        let last_col = self.total_cols().saturating_sub(1);
        let col = self.focus_col;
        let tree_col = self.tree_col();
        let row = (!self.on_header).then(|| self.shared.borrow().focus);
        let last_row = len.saturating_sub(1);
        let page = self.rows_per_page();
        let down = |r: Option<usize>, n: usize| match r {
            None => Some(n.saturating_sub(1).min(last_row)),
            Some(r) => Some((r + n).min(last_row)),
        };
        let up = |r: Option<usize>, n: usize| match r {
            None => None,
            Some(r) if r >= n => Some(r - n),
            Some(_) => None,
        };
        // Ctrl+arrows move the focused node (drag and drop enabled).
        if ctrl
            && self.drop.is_some()
            && row.is_some()
            && matches!(
                key,
                KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight
            )
        {
            return self.keyboard_move(key);
        }
        match key {
            KeyCode::ArrowDown if len > 0 => self.focus_at(down(row, 1), col),
            KeyCode::ArrowUp => {
                // Row mode stays in the body; cell mode reaches the header.
                let target = up(row, 1);
                if self.row_nav && target.is_none() {
                    self.focus_at(Some(0), col);
                } else {
                    self.focus_at(target, col);
                }
            }
            KeyCode::PageDown if len > 0 => self.focus_at(down(row, page), col),
            KeyCode::PageUp => {
                let target = up(row, page).or(Some(0)).filter(|_| row.is_some());
                self.focus_at(target, col);
            }
            KeyCode::ArrowRight if self.row_nav => {
                if row.is_some() {
                    self.tree_horizontal(true, true);
                }
            }
            KeyCode::ArrowLeft if self.row_nav => {
                if row.is_some() {
                    self.tree_horizontal(false, true);
                }
            }
            KeyCode::ArrowRight => {
                let handled = row.is_some() && col == tree_col && self.tree_horizontal(true, false);
                if !handled {
                    self.focus_at(row, (col + 1).min(last_col));
                }
            }
            KeyCode::ArrowLeft => {
                let handled =
                    row.is_some() && col == tree_col && self.tree_horizontal(false, false);
                if !handled {
                    self.focus_at(row, col.saturating_sub(1));
                }
            }
            KeyCode::Home if ctrl || self.row_nav => {
                if len > 0 {
                    self.focus_at(Some(0), col);
                }
            }
            KeyCode::End if ctrl || self.row_nav => {
                if len > 0 {
                    self.focus_at(Some(last_row), col);
                }
            }
            KeyCode::Home => self.focus_at(row, 0),
            KeyCode::End => self.focus_at(row, last_col),
            // F2, or Enter on an editable cell, opens the editor (the data
            // grid's keys); Enter elsewhere activates the row.
            KeyCode::F2 if row.is_some() => {
                self.begin_edit();
            }
            KeyCode::Enter => match row {
                None => self.toggle_sort(col),
                Some(r) => {
                    let editable = !self.row_nav
                        && !shift
                        && self
                            .visible_node(r)
                            .is_some_and(|node| self.is_editable_cell(node, col));
                    if editable {
                        self.begin_edit();
                    } else {
                        self.activate(r);
                    }
                }
            },
            // Ctrl+A selects every row; Shift+Space extends the
            // range from the anchor (multi selection only).
            KeyCode::A if ctrl => {
                if !multi {
                    return EventResponse::Ignored;
                }
                self.select_all();
            }
            KeyCode::Space if shift && multi => {
                if let Some(r) = row {
                    let from = self.anchor.unwrap_or(r);
                    self.select_range(from, r);
                }
            }
            KeyCode::Space => {
                if let Some(r) = row {
                    self.anchor = Some(r);
                    self.toggle(r);
                }
            }
            KeyCode::ArrowDown | KeyCode::PageDown => {}
            _ => return EventResponse::Ignored,
        }
        // Shift with a vertical move extends the range from the
        // anchor (the row the move started on, when there is none yet).
        let vertical = matches!(
            key,
            KeyCode::ArrowDown
                | KeyCode::ArrowUp
                | KeyCode::PageDown
                | KeyCode::PageUp
                | KeyCode::Home
                | KeyCode::End
        );
        if shift && multi && vertical && !self.on_header {
            if let Some(from) = row {
                let to = self.shared.borrow().focus;
                let anchor = *self.anchor.get_or_insert(from);
                self.select_range(anchor, to);
            }
        }
        EventResponse::Consumed
    }

    pub(super) fn col_at(&self, x: f32) -> Option<usize> {
        self.col_rects
            .iter()
            .position(|r| x >= r.x && x < r.x + r.width)
    }

    pub(super) fn view_row_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.body()?;
        let vp = list.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        let i = list.index_at_screen_y(y);
        (i < list.len()).then(|| self.list_to_row(i))
    }

    /// Pointer click at (`x`, `y`): header sorts; a row focuses and, by the
    /// part hit, expands, toggles the checkbox or selects. With multi
    /// selection, Shift selects the range from the anchor and Ctrl toggles
    /// the row without touching the rest.
    pub(super) fn click(&mut self, x: f32, y: f32, shift: bool, ctrl: bool) -> EventResponse {
        let Some(col) = self.col_at(x) else {
            return EventResponse::Ignored;
        };
        if self.header_rect.contains_point(x, y) {
            self.focus_at(None, col);
            self.toggle_sort(col);
            return EventResponse::Consumed;
        }
        let Some(index) = self.view_row_at(x, y) else {
            return EventResponse::Ignored;
        };
        let (node, chevron, checkbox) = {
            let s = self.shared.borrow();
            let Some(row) = s.rows.get(index) else {
                return EventResponse::Ignored;
            };
            let cell_x = self.col_rects.get(col).map_or(0.0, |r| r.x);
            let local = x - cell_x - s.content_x(&row);
            let tree = col == self.tree_col();
            (
                row.id,
                tree && row.branch && (0.0..s.glyph() + 4.0).contains(&local),
                tree && s.checkboxes && (s.glyph() + 4.0..2.0 * s.glyph() + 12.0).contains(&local),
            )
        };
        if self.shared.borrow().provider.is_disabled(node) {
            return EventResponse::Consumed;
        }
        self.focus_at(Some(index), col);
        if chevron {
            let open = !self.is_expanded(node);
            self.expand(index, open);
        } else if checkbox {
            self.toggle(index);
        } else {
            let multi = self.shared.borrow().selection == TreeSelection::Multi;
            if shift && multi {
                let from = self.anchor.unwrap_or(index);
                self.select_range(from, index);
            } else {
                self.anchor = Some(index);
                self.select(index);
            }
            if !shift && !ctrl {
                if let Some(cb) = self.on_activate.clone() {
                    cb(node);
                }
            }
        }
        EventResponse::Consumed
    }
}

//! Selection, focus, keyboard and pointer.

use super::*;

impl Md3DataGrid {
    // -------------------------------------------------------------- selection

    pub(super) fn recount_page_selection(&mut self) {
        self.selection_recounts += 1;
        let data = self.data.borrow();
        self.page_selected = if self.selected.is_empty() {
            0
        } else {
            (0..data.page.len())
                .filter_map(|v| data.row_at(v))
                .filter(|r| self.selected.contains(&data.provider.key(*r)))
                .count()
        };
    }

    /// The selection changed; `page_selected` was already adjusted by the caller:
    /// without recounting the page on each toggle.
    pub(super) fn notify_selection(&mut self) {
        if let Some(body) = self.body_mut() {
            body.mark_paint();
        }
        if let Some(cb) = self.on_selection.clone() {
            cb(&self.selected_keys());
        }
    }

    /// Toggles (multiple) or chooses (single) the row at page position `view`.
    pub fn toggle_row(&mut self, view: usize) {
        // A group row is not a provider row; its hash key never enters
        // the selection the owner receives.
        if self.data.borrow().group_at(view).is_some() {
            return;
        }
        let Some(key) = self.row_key(view) else {
            return;
        };
        // Data row of the page (groups do not count in `page_selected`).
        let is_row = self.data.borrow().row_at(view).is_some();
        match self.mode {
            ListSelection::None => return,
            ListSelection::Single => {
                if self.selected.contains(&key) {
                    return;
                }
                self.selected.clear();
                self.selected.insert(key);
                // Only this row stays marked.
                self.page_selected = usize::from(is_row);
            }
            ListSelection::Multi => {
                if self.selected.remove(&key) {
                    if is_row {
                        self.page_selected = self.page_selected.saturating_sub(1);
                    }
                } else {
                    self.selected.insert(key);
                    if is_row {
                        self.page_selected += 1;
                    }
                }
            }
        }
        self.notify_selection();
    }

    /// "Select all" of the page: marks all, or unmarks if they were all marked.
    pub fn toggle_page_selection(&mut self) {
        if self.mode != ListSelection::Multi {
            return;
        }
        let all = self.select_all_state() == AccessibleToggled::True;
        let keys: Vec<u64> = {
            let data = self.data.borrow();
            (0..data.page.len())
                .filter_map(|v| data.row_at(v))
                .map(|r| data.provider.key(r))
                .collect()
        };
        let count = keys.len();
        for key in keys {
            if all {
                self.selected.remove(&key);
            } else {
                self.selected.insert(key);
            }
        }
        self.page_selected = if all { 0 } else { count };
        self.notify_selection();
    }

    /// Marks the data rows between the focus rows `from` and `to`
    /// (1-based, as `focus_row`; the header is 0). Without `extend` the rows of
    /// the page outside the interval are unmarked first; with it they stay.
    /// Group rows never enter the selection.
    pub(super) fn select_row_interval(&mut self, from: usize, to: usize, extend: bool) {
        if self.mode != ListSelection::Multi {
            return;
        }
        let lo = from.min(to).max(1) - 1;
        let hi = from.max(to).max(1) - 1;
        let (inside, page): (Vec<u64>, Vec<u64>) = {
            let data = self.data.borrow();
            let inside = (lo..=hi)
                .filter_map(|v| data.row_at(v).map(|r| data.provider.key(r)))
                .collect();
            let page = (0..data.page.len())
                .filter_map(|v| data.row_at(v).map(|r| data.provider.key(r)))
                .collect();
            (inside, page)
        };
        if !extend {
            for key in &page {
                self.selected.remove(key);
            }
        }
        self.selected.extend(inside);
        self.recount_page_selection();
        self.notify_selection();
    }

    pub(super) fn row_key(&self, view: usize) -> Option<u64> {
        let data = self.data.borrow();
        if let Some(g) = data.group_at(view) {
            return Some(g.key());
        }
        data.row_at(view).map(|r| data.provider.key(r))
    }

    pub(super) fn is_row_selected(&self, view: usize) -> bool {
        self.row_key(view)
            .is_some_and(|k| self.selected.contains(&k))
    }

    // ---------------------------------------------------------------- foco

    /// Rows per page. In fixed mode keeps `floor(height / row_height)`;
    /// in variable height counts the rows that start within the view, by the list
    /// geometry (`index_at` from the current top to the bottom edge).
    pub(super) fn rows_per_page(&self) -> usize {
        self.body().map_or(1, |l| {
            let h = l.viewport().height;
            if self.data.borrow().variable_rows.is_none() {
                return ((h / self.row_height.max(1.0)).floor() as usize).max(1);
            }
            let top = l.scroll_offset();
            let first = l.index_at_precise(top);
            let bottom = l.index_at_precise(top + f64::from(h));
            bottom.saturating_sub(first).max(1)
        })
    }

    /// Moves focus to the cell (row, column), bringing the row and the column
    /// into view. Clears the range selection.
    pub fn focus_cell_at(&mut self, row: usize, col: usize) {
        self.anchor = None;
        self.move_focus(row, col);
    }

    /// Moves focus keeping the range anchor.
    pub(super) fn move_focus(&mut self, row: usize, col: usize) {
        let rows = self.page_range().len();
        self.focus_row = row.min(rows);
        self.focus_col = col.min(self.total_cols().saturating_sub(1));
        if self.focus_row > 0 {
            let r = self.focus_row - 1;
            if let Some(list) = self.body_mut() {
                list.focus_item(r);
            }
        }
        self.remember_focus_key();
        self.ensure_col_visible(self.focus_col);
        self.ensure_focus_ids();
    }

    /// Level 2 header keys: resize, move and the menu.
    pub(super) fn header_key(&mut self, key: KeyCode, shift: bool, ctrl: bool, alt: bool) -> bool {
        let Some(dc) = self.data_col(self.focus_col) else {
            return false;
        };
        match key {
            KeyCode::ArrowLeft | KeyCode::ArrowRight if ctrl && shift => {
                let delta = if key == KeyCode::ArrowLeft { -1 } else { 1 };
                if let Some(id) = self.columns.get(dc).map(|c| c.id.clone()) {
                    self.move_column(&id, delta);
                }
                true
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight if shift => {
                if self.columns.get(dc).is_some_and(|c| c.resizable) {
                    let w = self.data.borrow().widths.get(dc).copied().unwrap_or(0.0);
                    let step = if key == KeyCode::ArrowLeft {
                        -KEY_RESIZE_STEP
                    } else {
                        KEY_RESIZE_STEP
                    };
                    self.set_width_dc(dc, w + step);
                    self.notify_column_state();
                    let w = self.data.borrow().widths.get(dc).copied().unwrap_or(0.0);
                    if let Some(c) = self.columns.get(dc) {
                        announce(
                            fill(
                                self.strings.grid_column_width_template,
                                &[c.title.as_str(), format!("{w:.0}").as_str()],
                            ),
                            AccessibleLive::Polite,
                        );
                    }
                }
                true
            }
            KeyCode::ArrowDown if alt => {
                self.open_column_menu(dc);
                true
            }
            _ => false,
        }
    }

    /// Opens the column menu by keyboard (focus goes to the button).
    pub(super) fn open_column_menu(&mut self, dc: usize) {
        // A column outside the window has no menu button yet.
        if let Some(gc) = self.gc_of(dc) {
            self.ensure_col_visible(gc);
        }
        let Some(id) = self
            .menu_ids
            .iter()
            .find(|(d, _)| *d == dc)
            .map(|(_, id)| *id)
        else {
            return;
        };
        let rect = self.widget_rects.get(&id).copied().unwrap_or_default();
        let enter = DomEvent::new(DomEventKind::KeyDown {
            key_code: KeyCode::Enter.vk(),
            shift: false,
            ctrl: false,
            alt: false,
        });
        if self.built_cards {
            return;
        }
        let lead = self.lead();
        if let Some(header) = self.content.get_mut(lead) {
            header.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
            header.dispatch_event_to_target(id, &enter, rect);
        }
        iron_engine_core::core::interaction::request_focus_after_layout(id);
    }

    pub(super) fn handle_key(
        &mut self,
        key: KeyCode,
        shift: bool,
        ctrl: bool,
        alt: bool,
    ) -> EventResponse {
        if !ctrl && !shift && self.group_key(key) {
            return EventResponse::Consumed;
        }
        // Ctrl+Up/Down move the focused row (row drag enabled).
        if ctrl
            && !shift
            && !alt
            && self.row_drag.is_some()
            && matches!(key, KeyCode::ArrowUp | KeyCode::ArrowDown)
        {
            let response = self.move_row_by(key);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        if let Some(response) = self.edit_shortcut(key, shift, ctrl) {
            return response;
        }
        if self.focus_row == 0 && self.header_key(key, shift, ctrl, alt) {
            return EventResponse::Consumed;
        }
        if !ctrl && self.range_key(key, shift) {
            return EventResponse::Consumed;
        }
        let rows = self.page_range().len();
        let last_col = self.total_cols().saturating_sub(1);
        let (r, c) = (self.focus_row, self.focus_col);
        // APG range shortcuts.
        if rows > 0 && !alt {
            let range = match key {
                // Ctrl+Shift+Home/End extend the range to the first/last cell.
                KeyCode::Home if ctrl && shift => Some(((r.max(1), c), (1, 0))),
                KeyCode::End if ctrl && shift => Some(((r.max(1), c), (rows, last_col))),
                // Ctrl+Space: whole column; Shift+Space: whole row.
                KeyCode::Space if ctrl && !shift => Some(((1, c), (rows, c))),
                KeyCode::Space if shift && !ctrl && r > 0 => Some(((r, 0), (r, last_col))),
                // Ctrl+A also marks the range of all cells.
                KeyCode::A if ctrl && !shift => Some(((1, 0), (rows, last_col))),
                _ => None,
            };
            if let Some((anchor, focus)) = range {
                if key == KeyCode::A
                    && self.mode == ListSelection::Multi
                    && self.select_all_state() != AccessibleToggled::True
                {
                    self.toggle_page_selection();
                }
                if key == KeyCode::Space
                    && shift
                    && self.mode != ListSelection::None
                    && !self.is_row_selected(r - 1)
                {
                    self.toggle_row(r - 1);
                }
                let keep_anchor = matches!(key, KeyCode::Home | KeyCode::End);
                let anchor = if keep_anchor {
                    *self.anchor.get_or_insert(anchor)
                } else {
                    anchor
                };
                self.anchor = Some(anchor);
                self.move_focus(focus.0, focus.1);
                let (rr, cc) = self.range_cells();
                announce(
                    fill(
                        self.strings.grid_cells_selected_template,
                        &[(rr.len() * cc.len()).to_string().as_str()],
                    ),
                    AccessibleLive::Polite,
                );
                return EventResponse::Consumed;
            }
        }
        let target = match key {
            KeyCode::ArrowUp => (r.saturating_sub(1), c),
            KeyCode::ArrowDown => ((r + 1).min(rows), c),
            KeyCode::ArrowLeft => (r, c.saturating_sub(1)),
            KeyCode::ArrowRight => (r, (c + 1).min(last_col)),
            KeyCode::Home if ctrl => (0, 0),
            KeyCode::End if ctrl => (rows, last_col),
            KeyCode::Home => (r, 0),
            KeyCode::End => (r, last_col),
            KeyCode::PageDown => ((r + self.rows_per_page()).min(rows), c),
            KeyCode::PageUp => {
                let step = self.rows_per_page();
                (if r > step { r - step } else { r.min(1) }, c)
            }
            KeyCode::A if ctrl => {
                if self.mode == ListSelection::Multi
                    && self.select_all_state() != AccessibleToggled::True
                {
                    self.toggle_page_selection();
                }
                return EventResponse::Consumed;
            }
            KeyCode::Space => {
                if r == 0 {
                    if self.data_col(c).is_none() {
                        self.toggle_page_selection();
                    }
                } else {
                    self.toggle_row(r - 1);
                }
                return EventResponse::Consumed;
            }
            KeyCode::Enter => {
                match (r, self.data_col(c)) {
                    (0, None) => self.toggle_page_selection(),
                    (0, Some(dc)) => self.toggle_sort(dc, shift),
                    (_, None) => self.toggle_row(r - 1),
                    (_, Some(_)) => {
                        if let (Some(row), Some(cb)) =
                            (self.row_at(r - 1), self.on_row_activate.clone())
                        {
                            cb(row);
                        }
                    }
                }
                return EventResponse::Consumed;
            }
            _ => return EventResponse::Ignored,
        };
        self.focus_cell_at(target.0, target.1);
        EventResponse::Consumed
    }

    pub(super) fn col_at(&self, x: f32) -> Option<usize> {
        let (mx, mw) = self.mid_band;
        let in_mid = x >= mx && x < mx + mw;
        let data = self.data.borrow();
        self.col_rects.iter().enumerate().position(|(i, r)| {
            let mid = data.band_of(i) == 1;
            mid == in_mid && x >= r.x && x < r.x + r.width
        })
    }

    /// Data column whose header's right edge is under `x`.
    pub(super) fn resize_edge_at(&self, x: f32) -> Option<usize> {
        let data = self.data.borrow();
        self.col_rects.iter().enumerate().find_map(|(gc, r)| {
            let dc = (*data.grid_cols.get(gc)?)?;
            if !self.columns.get(dc)?.resizable {
                return None;
            }
            let edge = r.x + r.width;
            let (bx, bw) = self.band_clip(gc);
            let inside = edge >= bx - RESIZE_GRIP && edge <= bx + bw + RESIZE_GRIP;
            ((x - edge).abs() <= RESIZE_GRIP && inside).then_some(dc)
        })
    }

    pub(super) fn click(&mut self, x: f32, y: f32, shift: bool, ctrl: bool) -> EventResponse {
        if std::mem::take(&mut self.suppress_click) {
            return EventResponse::Consumed;
        }
        let Some(col) = self.col_at(x) else {
            return EventResponse::Ignored;
        };
        if self.header_rect.contains_point(x, y) {
            self.focus_cell_at(0, col);
            match self.data_col(col) {
                None => self.toggle_page_selection(),
                Some(dc) => self.toggle_sort(dc, shift),
            }
            return EventResponse::Consumed;
        }
        let Some(view) = self.view_row_at(x, y) else {
            return EventResponse::Ignored;
        };
        self.move_focus(view + 1, col);
        if let Some((_, _, expanded)) = self.group_row(view) {
            self.set_group_expanded(view, !expanded);
            return EventResponse::Consumed;
        }
        match self.mode {
            // Shift+click marked the interval on the press
            // (`pointer_down`); the click does not repeat it.
            ListSelection::Multi if shift => {}
            // Ctrl toggles this row in any column; the checkbox column
            // toggles it without a modifier.
            ListSelection::Multi if ctrl || self.data_col(col).is_none() => {
                self.toggle_row(view);
            }
            ListSelection::Single => self.toggle_row(view),
            _ => {}
        }
        EventResponse::Consumed
    }

    pub(super) fn pointer_down(
        &mut self,
        x: f32,
        y: f32,
        shift: bool,
        ctrl: bool,
    ) -> EventResponse {
        self.suppress_click = false;
        if self.editing.is_some() && !self.commit_edit() {
            self.cancel_edit();
        }
        if !self.header_rect.contains_point(x, y) {
            let in_bar = self
                .horizontal_bar()
                .is_some_and(|(track, _)| track.contains_point(x, y));
            if let (false, Some(view), Some(col)) = (in_bar, self.view_row_at(x, y), self.col_at(x))
            {
                if shift {
                    let focus = (self.focus_row.max(1), self.focus_col);
                    self.anchor.get_or_insert(focus);
                } else {
                    self.anchor = Some((view + 1, col));
                }
                self.move_focus(view + 1, col);
                // Shift+press marks the rows from the anchor to this
                // one, here and not on the click: a multi-cell press suppresses
                // the click that follows it.
                if shift && self.group_row(view).is_none() {
                    let from = self.anchor.map_or(view + 1, |a| a.0);
                    self.select_row_interval(from, view + 1, ctrl);
                }
                // With row drag, the press waits for the slop to
                // tell a vertical row move from a horizontal range.
                if !shift && self.row_drag_allowed() && self.group_row(view).is_none() {
                    self.drag = Some(HeaderDrag::RowPending {
                        view,
                        start: (x, y),
                    });
                } else {
                    self.selecting = true;
                }
                return EventResponse::Handled;
            }
        }
        if let Some((track, _)) = self.horizontal_bar() {
            if track.contains_point(x, y) {
                self.drag = Some(HeaderDrag::Scroll {
                    start_x: x,
                    start_scroll: self.scroll_x(),
                });
                return EventResponse::Consumed;
            }
        }
        if !self.header_rect.contains_point(x, y) {
            return EventResponse::Ignored;
        }
        if let Some(dc) = self.resize_edge_at(x) {
            let start_w = self.data.borrow().widths.get(dc).copied().unwrap_or(0.0);
            self.drag = Some(HeaderDrag::Resize {
                dc,
                start_x: x,
                start_w,
            });
            return EventResponse::Consumed;
        }
        if let Some(dc) = self.col_at(x).and_then(|gc| self.data_col(gc)) {
            self.drag = Some(HeaderDrag::Pending { dc, start_x: x });
        }
        EventResponse::Ignored
    }

    pub(super) fn pointer_move(&mut self, x: f32, y: f32) -> Option<EventResponse> {
        if self.selecting {
            if let (Some(view), Some(col)) = (self.view_row_at(x, y), self.col_at(x)) {
                if (view + 1, col) != (self.focus_row, self.focus_col) {
                    self.move_focus(view + 1, col);
                }
            }
            return Some(EventResponse::Consumed);
        }
        let drag = self.drag?;
        match drag {
            HeaderDrag::Resize {
                dc,
                start_x,
                start_w,
            } => {
                self.set_width_dc(dc, start_w + x - start_x);
            }
            HeaderDrag::Pending { dc, start_x } => {
                if (x - start_x).abs() < drag_threshold_dp() {
                    return Some(EventResponse::Ignored);
                }
                self.drag = Some(HeaderDrag::Reorder { dc, x });
            }
            HeaderDrag::RowPending { view, start } => {
                let (dx, dy) = (x - start.0, y - start.1);
                let slop = drag_threshold_dp();
                if dx.abs() < slop && dy.abs() < slop {
                    return Some(EventResponse::Ignored);
                }
                if dy.abs() >= dx.abs() {
                    self.drag = Some(HeaderDrag::RowMove { view, y });
                    self.start_row_session(view, x, y);
                } else {
                    // Mostly sideways: the cell range selection, as before.
                    self.drag = None;
                    self.selecting = true;
                    if let (Some(view), Some(col)) = (self.view_row_at(x, y), self.col_at(x)) {
                        self.move_focus(view + 1, col);
                    }
                }
            }
            HeaderDrag::RowMove { view, .. } => self.drag = Some(HeaderDrag::RowMove { view, y }),
            HeaderDrag::Reorder { dc, .. } => self.drag = Some(HeaderDrag::Reorder { dc, x }),
            HeaderDrag::Scroll {
                start_x,
                start_scroll,
            } => {
                let (_, w) = self.mid_band;
                let max = self.max_scroll_x();
                let ratio = if w > 0.0 { (w + max) / w } else { 1.0 };
                self.set_scroll_x(start_scroll + (x - start_x) * ratio);
            }
        }
        Some(EventResponse::Consumed)
    }

    pub(super) fn pointer_up(&mut self, x: f32) -> EventResponse {
        if std::mem::take(&mut self.selecting) {
            let (rows, cols) = self.range_cells();
            if rows.len() * cols.len() > 1 {
                self.suppress_click = true;
                let n = rows.len() * cols.len();
                announce(
                    fill(
                        self.strings.grid_cells_selected_template,
                        &[n.to_string().as_str()],
                    ),
                    AccessibleLive::Polite,
                );
            }
            return EventResponse::Handled;
        }
        let Some(drag) = self.drag.take() else {
            return EventResponse::Ignored;
        };
        match drag {
            HeaderDrag::Reorder { dc, .. } => {
                self.suppress_click = true;
                self.drop_column(dc, x);
            }
            HeaderDrag::Resize { .. } => {
                self.suppress_click = true;
                self.notify_column_state();
            }
            HeaderDrag::Scroll { .. } => self.suppress_click = true,
            HeaderDrag::Pending { .. } | HeaderDrag::RowPending { .. } => {
                return EventResponse::Ignored
            }
            HeaderDrag::RowMove { view, y } => {
                self.suppress_click = true;
                // A target outside the grid may have taken the row.
                let here = drag_target().is_none_or(|target| target == self.id);
                release_unrouted_drag(self.id);
                if here {
                    self.drop_row(view, y);
                }
            }
        }
        EventResponse::Consumed
    }

    /// Target of a reorder at `x`: the column of the same band under the
    /// pointer, and whether the dragged one lands after it.
    pub(super) fn drop_target(&self, dc: usize, x: f32) -> Option<(usize, bool)> {
        let pin = self.pins.get(dc).copied().unwrap_or_default();
        let data = self.data.borrow();
        let mut best: Option<(usize, bool, f32)> = None;
        for (gc, r) in self.col_rects.iter().enumerate() {
            let Some(Some(other)) = data.grid_cols.get(gc) else {
                continue;
            };
            if self.pins.get(*other) != Some(&pin) {
                continue;
            }
            let center = r.x + r.width * 0.5;
            let distance = (x - center).abs();
            if best.is_none_or(|(_, _, d)| distance < d) {
                best = Some((*other, x > center, distance));
            }
        }
        best.map(|(o, after, _)| (o, after))
    }

    pub(super) fn drop_column(&mut self, dc: usize, x: f32) {
        let Some((other, after)) = self.drop_target(dc, x) else {
            return;
        };
        if other == dc {
            return;
        }
        self.move_before_or_after(dc, other, after);
    }

    pub(super) fn view_row_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.body()?;
        let vp = list.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        let i = list.index_at_screen_y(y);
        (i < list.len()).then_some(i)
    }

    pub(super) fn sync_paginator(&mut self) {
        let changes = self.paginator().map_or(0, Md3Paginator::change_count);
        if changes != self.paginator_changes {
            self.paginator_changes = changes;
            self.update_page();
            self.focus_row = self.focus_row.min(self.page_range().len());
            if let Some(list) = self.body_mut() {
                list.scroll_to(0.0);
            }
            self.after_data_change();
            self.announce_count();
        }
    }

    pub(super) fn announce_count(&self) {
        let text = self.count_text();
        announce(text, AccessibleLive::Polite);
    }

    /// "50.000 linhas" (pt-BR) (or "1–25 de 50.000 linhas" with pagination; with a
    /// filter, the count is that of the filtered rows).
    pub fn count_text(&self) -> String {
        if let Some(p) = self.paginator() {
            return p.range_text();
        }
        let s = self.strings;
        let locale = self.data.borrow().locale;
        let n = self.visible_row_count();
        let noun = match locale.plural(n as f64) {
            PluralCategory::One => s.row_one,
            _ => s.row_other,
        };
        let count = NumberFormat::for_locale(locale)
            .with_fraction_digits(0, 0)
            .format(n as f64);
        fill(s.grid_row_count_template, &[count.as_str(), noun])
    }
}

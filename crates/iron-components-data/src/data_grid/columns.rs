//! Width, pinning, order and swapping of columns.

use super::*;

impl Md3DataGrid {
    // --------------------------------------------------------------- columns

    /// Chosen width (like the drag one), clamped to `[min, max]`.
    pub fn set_column_width(&mut self, id: &str, width: f32) {
        if let Some(dc) = self.dc_of(id) {
            self.set_width_dc(dc, width);
            self.notify_column_state();
        }
    }

    pub(super) fn set_width_dc(&mut self, dc: usize, width: f32) {
        // A width that is not a finite number (NaN, infinity) is not a width:
        // it is refused here, the one place widths are chosen, and the
        // previous width stays.
        if !width.is_finite() {
            return;
        }
        let Some(column) = self.columns.get(dc) else {
            return;
        };
        let w = width
            .clamp(column.min_width, column.max_width.max(column.min_width))
            .round();
        if self.user_widths.get(dc).copied().flatten() == Some(w)
            && self.data.borrow().widths.get(dc) == Some(&w)
        {
            return;
        }
        if let Some(slot) = self.user_widths.get_mut(dc) {
            *slot = Some(w);
        }
        self.relayout_columns();
    }

    /// Pins the column to the left, to the right, or returns it to the middle. The pinning
    /// goes to the end of the new band.
    pub fn set_column_pin(&mut self, id: &str, pin: ColumnPin) {
        let Some(dc) = self.dc_of(id) else {
            return;
        };
        if self.pins.get(dc) == Some(&pin) {
            return;
        }
        if let Some(slot) = self.pins.get_mut(dc) {
            *slot = pin;
        }
        let focus = self.data_col(self.focus_col);
        self.relayout_columns();
        self.refocus_column(focus);
        self.notify_column_state();
        let title = self
            .columns
            .get(dc)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let s = self.strings;
        let text = match pin {
            ColumnPin::Left => fill(s.grid_pinned_left_template, &[title.as_str()]),
            ColumnPin::Right => fill(s.grid_pinned_right_template, &[title.as_str()]),
            ColumnPin::None => fill(s.grid_unpinned_template, &[title.as_str()]),
        };
        announce(text, AccessibleLive::Polite);
    }

    /// Hides or shows the column (the last visible one cannot be hidden).
    pub fn set_column_hidden(&mut self, id: &str, hidden: bool) {
        let Some(dc) = self.dc_of(id) else {
            return;
        };
        if self.hidden.get(dc) == Some(&hidden) {
            return;
        }
        let visible = self.hidden.iter().filter(|h| !**h).count();
        if hidden && visible <= 1 {
            return;
        }
        if let Some(slot) = self.hidden.get_mut(dc) {
            *slot = hidden;
        }
        let focus = self.data_col(self.focus_col);
        self.relayout_columns();
        self.refocus_column(focus);
        self.notify_column_state();
        if let Some(column) = self.columns.get(dc) {
            let s = self.strings;
            let verb = if hidden {
                s.grid_verb_hidden
            } else {
                s.grid_verb_visible
            };
            announce(
                fill(
                    s.grid_column_visibility_template,
                    &[column.title.as_str(), verb],
                ),
                AccessibleLive::Polite,
            );
        }
    }

    /// Moves the column `delta` positions within its band (hidden ones do not
    /// count). Returns `true` if it moved.
    pub fn move_column(&mut self, id: &str, delta: isize) -> bool {
        let Some(dc) = self.dc_of(id) else {
            return false;
        };
        let pin = self.pins.get(dc).copied().unwrap_or_default();
        let peers: Vec<usize> = self
            .display
            .iter()
            .copied()
            .filter(|d| {
                self.pins.get(*d) == Some(&pin) && !self.hidden.get(*d).copied().unwrap_or(false)
            })
            .collect();
        let Some(at) = peers.iter().position(|d| *d == dc) else {
            return false;
        };
        let target = at as isize + delta;
        if target < 0 || target as usize >= peers.len() || delta == 0 {
            return false;
        }
        let Some(&other) = peers.get(target as usize) else {
            return false;
        };
        self.move_before_or_after(dc, other, delta > 0);
        true
    }

    /// Places `dc` right after (`after`) or before `other` in the display.
    pub(super) fn move_before_or_after(&mut self, dc: usize, other: usize, after: bool) {
        self.display.retain(|d| *d != dc);
        let Some(pos) = self.display.iter().position(|d| *d == other) else {
            self.display.push(dc);
            return;
        };
        self.display.insert(if after { pos + 1 } else { pos }, dc);
        self.relayout_columns();
        self.refocus_column(Some(dc));
        self.notify_column_state();
        if let (Some(column), Some(gc)) = (self.columns.get(dc), self.gc_of(dc)) {
            announce(
                fill(
                    self.strings.grid_column_moved_template,
                    &[column.title.as_str(), (gc + 1).to_string().as_str()],
                ),
                AccessibleLive::Polite,
            );
        }
    }

    pub(super) fn refocus_column(&mut self, dc: Option<usize>) {
        if let Some(gc) = dc.and_then(|d| self.gc_of(d)) {
            self.focus_col = gc;
            self.ensure_col_visible(gc);
        }
    }

    /// Current state of the columns (to save with [`ColumnState::encode`]).
    pub fn column_state(&self) -> ColumnState {
        ColumnState {
            columns: self
                .display
                .iter()
                .filter_map(|dc| {
                    let c = self.columns.get(*dc)?;
                    Some(ColumnStateEntry {
                        id: c.id.clone(),
                        width: self.user_widths.get(*dc).copied().flatten(),
                        pin: self.pins.get(*dc).copied().unwrap_or_default(),
                        hidden: self.hidden.get(*dc).copied().unwrap_or(false),
                    })
                })
                .collect(),
            sort: self.sort_keys(),
            filters: self
                .filters
                .iter()
                .enumerate()
                .filter_map(|(dc, f)| Some((self.columns.get(dc)?.id.clone(), f.clone()?)))
                .collect(),
            group_by: self.group_by(),
        }
    }

    /// Applies a column state: the columns it names come in its order;
    /// the ones it does not name come after, in the current state; unknown ids
    /// are ignored.
    pub fn set_column_state(&mut self, state: &ColumnState) {
        let mut display = Vec::with_capacity(self.columns.len());
        for entry in &state.columns {
            let Some(dc) = self.dc_of(&entry.id) else {
                continue;
            };
            if display.contains(&dc) {
                continue;
            }
            display.push(dc);
            if let Some(c) = self.columns.get(dc) {
                // A width that is not finite is refused: the column keeps the
                // width it has (the same rule as `set_width_dc`).
                let w = match entry.width {
                    Some(w) if w.is_finite() => {
                        Some(w.clamp(c.min_width, c.max_width.max(c.min_width)))
                    }
                    Some(_) => self.user_widths.get(dc).copied().flatten(),
                    None => None,
                };
                if let Some(slot) = self.user_widths.get_mut(dc) {
                    *slot = w;
                }
            }
            if let Some(slot) = self.pins.get_mut(dc) {
                *slot = entry.pin;
            }
            if let Some(slot) = self.hidden.get_mut(dc) {
                *slot = entry.hidden;
            }
        }
        for dc in self.display.clone() {
            if !display.contains(&dc) {
                display.push(dc);
            }
        }
        self.display = display;
        if self.hidden.iter().all(|h| *h) {
            if let Some(h) = self.hidden.first_mut() {
                *h = false;
            }
        }
        self.filters.fill(None);
        for (id, filter) in &state.filters {
            if let Some(dc) = self.dc_of(id) {
                if let Some(slot) = self.filters.get_mut(dc) {
                    *slot = Some(filter.clone()).filter(ColumnFilter::is_active);
                }
            }
        }
        self.relayout_columns();
        // `set_sort` filters, sorts and remounts.
        self.set_sort(state.sort.clone());
        let groups: Vec<&str> = state.group_by.iter().map(String::as_str).collect();
        self.set_group_by(&groups);
        self.update_page();
        self.sync_body(false);
        self.after_data_change();
    }

    pub(super) fn notify_column_state(&self) {
        if let Some(cb) = self.on_column_state.clone() {
            cb(&self.column_state());
        }
    }

    // ------------------------------------------- columns at run time

    /// Swaps the set of columns preserving, by id, the user's width,
    /// pinning, hiding, display order, sorting,
    /// filter and grouping of those that remain. New columns get the
    /// default of their own [`Column`] and enter the display right after the
    /// previous neighbor in `new`. Returns `true` if a column with
    /// sorting, filter or grouping was removed (the view needs to be rebuilt).
    ///
    /// The column vector is shared with the body through `GridData` (already
    /// behind `Rc<RefCell<_>>`); swapping the `Rc` on both sides is enough for
    /// every read to see the new set.
    pub(super) fn resize_column_state(&mut self, new: Vec<Column>) -> bool {
        // Old index of each new column (by id).
        let old_of: Vec<Option<usize>> = new
            .iter()
            .map(|c| self.columns.iter().position(|o| o.id == c.id))
            .collect();
        let mut new_of: Vec<Option<usize>> = vec![None; self.columns.len()];
        for (ndc, odc) in old_of.iter().enumerate() {
            if let Some(slot) = odc.and_then(|o| new_of.get_mut(o)) {
                *slot = Some(ndc);
            }
        }
        let n = new.len();
        let mut pins = Vec::with_capacity(n);
        let mut hidden = Vec::with_capacity(n);
        let mut user_widths = Vec::with_capacity(n);
        let mut filters = Vec::with_capacity(n);
        let mut arrows = Vec::with_capacity(n);
        let mut header_ids = Vec::with_capacity(n + 1);
        for (c, odc) in new.iter().zip(&old_of) {
            arrows.push(ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.01));
            match *odc {
                Some(o) => {
                    pins.push(self.pins.get(o).copied().unwrap_or(c.pin));
                    hidden.push(self.hidden.get(o).copied().unwrap_or(c.hidden));
                    user_widths.push(self.user_widths.get(o).copied().flatten());
                    filters.push(self.filters.get(o).cloned().flatten());
                    header_ids.push(
                        self.header_ids
                            .get(o)
                            .copied()
                            .unwrap_or_else(WidgetId::next),
                    );
                }
                None => {
                    pins.push(c.pin);
                    hidden.push(c.hidden);
                    user_widths.push(None);
                    filters.push(None);
                    header_ids.push(WidgetId::next());
                }
            }
        }
        // The last id is the checkbox one.
        header_ids.push(
            self.header_ids
                .last()
                .copied()
                .unwrap_or_else(WidgetId::next),
        );
        // Display order: the old order of the survivors; each new column goes after
        // the previous one in `new` (or at the start).
        let mut display: Vec<usize> = self
            .display
            .iter()
            .filter_map(|o| new_of.get(*o).copied().flatten())
            .collect();
        for (ndc, odc) in old_of.iter().enumerate() {
            if odc.is_some() {
                continue;
            }
            let at = ndc
                .checked_sub(1)
                .and_then(|prev| display.iter().position(|d| *d == prev))
                .map_or(0, |p| p + 1);
            display.insert(at.min(display.len()), ndc);
        }
        if !hidden.is_empty() && hidden.iter().all(|h| *h) {
            if let Some(h) = hidden.first_mut() {
                *h = false;
            }
        }
        let map = |o: usize| new_of.get(o).copied().flatten();
        let lost_view = self.sort.iter().any(|(c, _)| map(*c).is_none())
            || self.group_by.iter().any(|c| map(*c).is_none())
            || self
                .filters
                .iter()
                .enumerate()
                .any(|(o, f)| f.is_some() && map(o).is_none());
        self.sort = self
            .sort
            .iter()
            .filter_map(|(c, d)| Some((map(*c)?, *d)))
            .collect();
        self.group_by = self.group_by.iter().filter_map(|c| map(*c)).collect();
        self.filter_open = self.filter_open.and_then(map);
        let focus = self.data_col(self.focus_col).and_then(map);
        self.pins = pins;
        self.hidden = hidden;
        self.user_widths = user_widths;
        self.filters = filters;
        self.arrows = arrows;
        for (c, d) in self.sort.clone() {
            if let Some(a) = self.arrows.get_mut(c) {
                a.snap_to(angle_of(d));
            }
        }
        self.header_ids = header_ids;
        self.display = display;
        self.filter_cache = None;
        self.anchor = None;
        // The accessibility keys of the cells use the column index.
        self.cell_ids.clear();
        self.id_cells.clear();
        let columns = Rc::new(new);
        {
            let mut data = self.data.borrow_mut();
            data.columns = columns.clone();
            data.provider.reconcile(&columns);
            data.widths = vec![COLUMN_MIN_DP; n];
            data.footer.clear();
        }
        self.footer_fresh.set(false);
        self.columns = columns;
        self.compute_auto_widths();
        self.resolve_columns();
        if let Some(gc) = focus.and_then(|d| self.gc_of(d)) {
            self.focus_col = gc;
        }
        self.focus_col = self.focus_col.min(self.total_cols().saturating_sub(1));
        lost_view
    }

    /// Swaps the whole set of columns, preserving by id the
    /// width, pinning, hiding, display order and filter of those
    /// that remain (see `replace_columns`). The vector order only decides the
    /// positions of new columns; the user's display order is kept.
    pub fn set_columns(&mut self, columns: Vec<Column>) {
        // A grid without columns has no focus or header: ignore.
        if columns.is_empty() {
            return;
        }
        self.replace_columns(columns);
    }

    /// Inserts a column at position `at` (at the end if `None` or if it
    /// goes past the end). Does nothing if a column with the same id already exists.
    pub fn add_column(&mut self, column: Column, at: Option<usize>) {
        if self.columns.iter().any(|c| c.id == column.id) {
            return;
        }
        let mut next = (*self.columns).clone();
        let at = at.unwrap_or(next.len()).min(next.len());
        next.insert(at, column);
        self.replace_columns(next);
    }

    /// Removes the column `id`. Returns `false` (no change) if the id
    /// does not exist or if it is the only column; `true` if it removed it.
    pub fn remove_column(&mut self, id: &str) -> bool {
        if self.columns.len() <= 1 || self.dc_of(id).is_none() {
            return false;
        }
        let next: Vec<Column> = self
            .columns
            .iter()
            .filter(|c| c.id != id)
            .cloned()
            .collect();
        self.replace_columns(next);
        true
    }

    /// Number of data columns (excluding the checkbox one).
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Applies a new set of columns and rebuilds what depends on it,
    /// with the same tail as the by-id mutators (`relayout_columns` and
    /// `notify_column_state`).
    pub(super) fn replace_columns(&mut self, new: Vec<Column>) {
        // The editor and the popover point to old column indices.
        self.cancel_edit();
        self.close_filter();
        let footer_before = self.has_footer();
        let lost_view = self.resize_column_state(new);
        if lost_view {
            self.apply_sort();
            self.update_page();
            self.sync_body(false);
            self.recount_page_selection();
        }
        if footer_before != self.has_footer() {
            self.rebuild();
        } else {
            self.relayout_columns();
        }
        self.notify_column_state();
    }
}

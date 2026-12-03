//! Sorting, filters and menu commands.

use super::*;
use iron_engine_core::core::graph::ListPatch;

impl Md3DataGrid {
    // ------------------------------------------------------------- sorting

    /// Replaces the sort keys (unknown ids are ignored).
    pub fn set_sort(&mut self, keys: Vec<SortKey>) {
        self.sort = keys
            .iter()
            .filter_map(|k| {
                let c = self.columns.iter().position(|col| col.id == k.column)?;
                Some((c, k.direction))
            })
            .collect();
        for (c, d) in self.sort.clone() {
            if let Some(a) = self.arrows.get_mut(c) {
                a.snap_to(angle_of(d));
            }
        }
        self.resort();
    }

    /// Click (or Enter) on the header of data column `c`: ascending,
    /// descending, unsorted. `additive` (Shift) keeps the other keys.
    pub fn toggle_sort(&mut self, c: usize, additive: bool) {
        if !self.columns.get(c).is_some_and(|col| col.sortable) {
            return;
        }
        let current = self.sort.iter().position(|(col, _)| *col == c);
        let next = match current.and_then(|i| self.sort.get(i)).map(|(_, d)| *d) {
            None => Some(SortDirection::Ascending),
            Some(SortDirection::Ascending) => Some(SortDirection::Descending),
            Some(SortDirection::Descending) => None,
        };
        if !additive {
            self.sort.retain(|(col, _)| *col == c);
        }
        match (self.sort.iter().position(|(col, _)| *col == c), next) {
            (Some(i), Some(d)) => {
                if let Some(entry) = self.sort.get_mut(i) {
                    entry.1 = d;
                }
            }
            (Some(i), None) => {
                self.sort.remove(i);
            }
            (None, Some(d)) => self.sort.push((c, d)),
            (None, None) => {}
        }
        if let (Some(a), Some(d)) = (self.arrows.get_mut(c), next) {
            if current.is_none() {
                a.snap_to(angle_of(d));
            } else {
                a.set_target(angle_of(d));
            }
        }
        self.resort();
        self.notify_column_state();
    }

    pub(super) fn resort(&mut self) {
        self.apply_sort();
        self.after_data_change();
        if let Some(cb) = self.on_sort.clone() {
            cb(&self.sort_keys());
        }
        if self.built_cards {
            self.refresh_toolbar();
        }
        let text = match self
            .sort
            .first()
            .and_then(|(c, d)| Some((self.columns.get(*c)?, d)))
        {
            Some((col, SortDirection::Ascending)) => {
                fill(self.strings.grid_sort_asc_template, &[col.title.as_str()])
            }
            Some((col, SortDirection::Descending)) => {
                fill(self.strings.grid_sort_desc_template, &[col.title.as_str()])
            }
            None => self.strings.grid_sort_none.to_string(),
        };
        announce(text, AccessibleLive::Polite);
    }

    /// Filters the rows and sorts the permutation (stable); the values of the
    /// sort columns are read once per filtered row.
    pub(super) fn apply_sort(&mut self) {
        let start = iron_engine_core::time::Instant::now();
        let mut data = self.data.borrow_mut();
        let len = data.provider.len();
        let active: Vec<(usize, PreparedFilter)> = self
            .filters
            .iter()
            .enumerate()
            .filter_map(|(dc, f)| Some((dc, f.as_ref()?.prepared())))
            .collect();
        // A query that only narrows the last one (typing into a quick
        // filter) rescans the previous matches instead of every row.
        let cached = self
            .filter_cache
            .take()
            .filter(|c| c.len == len && filters_narrow(&c.filters, &self.filters))
            .map(|c| c.rows);
        let mut order: Vec<usize> = if active.is_empty() {
            (0..len).collect()
        } else {
            let candidates = cached.unwrap_or_else(|| (0..len).collect());
            self.filter_scanned += candidates.len() as u64;
            let rows: Vec<usize> = candidates
                .into_iter()
                .filter(|r| row_passes(&data, &active, *r))
                .collect();
            self.filter_cache = Some(FilterCache {
                filters: self.filters.clone(),
                len,
                rows: rows.clone(),
            });
            rows
        };
        if !self.sort.is_empty() {
            let keys: Vec<(SortColumn, SortDirection)> = self
                .sort
                .iter()
                .filter_map(|(c, d)| {
                    let id = &self.columns.get(*c)?.id;
                    Some((SortColumn::read(data.provider.as_ref(), &order, id), *d))
                })
                .collect();
            let mut idx: Vec<usize> = (0..order.len()).collect();
            let cmp = |a: &usize, b: &usize| -> Ordering {
                for (values, dir) in &keys {
                    let (Some(x), Some(y), Some(mut o)) =
                        (values.get(*a), values.get(*b), values.compare(*a, *b))
                    else {
                        continue;
                    };
                    let empty = matches!(x, CellValue::Empty) || matches!(y, CellValue::Empty);
                    if *dir == SortDirection::Descending && !empty {
                        o = o.reverse();
                    }
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                Ordering::Equal
            };
            sort_permutation(&mut idx, self.parallel_sort, cmp);
            order = idx
                .into_iter()
                .filter_map(|i| order.get(i).copied())
                .collect();
        }
        data.order = order;
        drop(data);
        self.last_sort_micros = start.elapsed().as_micros() as u64;
        self.apply_grouping();
    }

    /// Updates the visible order after a reactive provider changed
    /// (`patches`, in provider positions) without filtering and sorting every
    /// row again: positions of the other rows are shifted, and only the
    /// inserted, updated and moved rows are filtered and placed (binary
    /// search, ties by provider position like the stable sort). The result is
    /// the order [`apply_sort`](Self::apply_sort) would give. Returns the keys
    /// of the rows changed in place or added, or `None` for a `Reset`.
    /// An open editor follows its provider row through the patches
    /// (before the order is patched). A removed row cancels the edit.
    pub(super) fn shift_edit_row(&mut self, patches: &[ListPatch]) {
        let Some(row) = self.editing.as_ref().map(|s| s.row) else {
            return;
        };
        let moved = patches.iter().try_fold(row, shifted_row);
        match moved {
            None => self.cancel_edit(),
            Some(moved) => {
                if let Some(session) = self.editing.as_mut() {
                    session.row = moved;
                    let dc = session.dc;
                    self.data.borrow_mut().editing_cell = Some((moved, dc));
                }
            }
        }
    }

    /// After the whole list was replaced, the editor finds its row by
    /// id ([`RowProvider::row_of_key`]). A provider without ids, or an id
    /// that is gone, ends the edit without writing: what was being edited
    /// no longer exists, and editing again starts from a new selection.
    pub(super) fn find_edit_row_by_key(&mut self) {
        let Some((key, dc)) = self.editing.as_ref().map(|s| (s.key, s.dc)) else {
            return;
        };
        let found = self.data.borrow().provider.row_of_key(key);
        match found {
            Some(row) => {
                if let Some(session) = self.editing.as_mut() {
                    session.row = row;
                }
                self.data.borrow_mut().editing_cell = Some((row, dc));
            }
            None => self.cancel_edit(),
        }
    }

    /// After the order is patched, the editor goes to its row's new
    /// place on the page, scrolled into view (the edit is the user's focus).
    /// A row that left the page (filtered out, sorted elsewhere) commits the
    /// edit, like a scroll that takes it out of view.
    pub(super) fn place_edit_row(&mut self) {
        let Some(row) = self.editing.as_ref().map(|s| s.row) else {
            return;
        };
        let view = (0..self.page_range().len()).find(|v| self.row_at(*v) == Some(row));
        match view {
            Some(view) => {
                self.focus_row = view + 1;
                if !self.built_cards {
                    if let Some(list) = self.body_mut() {
                        list.focus_item(view);
                    }
                }
                self.follow_editor();
            }
            None => {
                if !self.commit_edit() {
                    self.cancel_edit();
                }
            }
        }
    }

    pub(super) fn patch_order(&mut self, patches: &[ListPatch]) -> Option<Vec<u64>> {
        let active: Vec<(usize, PreparedFilter)> = self
            .filters
            .iter()
            .enumerate()
            .filter_map(|(dc, f)| Some((dc, f.as_ref()?.prepared())))
            .collect();
        let mut data = self.data.borrow_mut();
        let mut order = std::mem::take(&mut data.order);
        // Provider rows to filter and place again, in current positions.
        let mut touched: Vec<usize> = Vec::new();
        for patch in patches {
            match *patch {
                ListPatch::Insert { index, count } => {
                    for r in order.iter_mut().chain(touched.iter_mut()) {
                        *r = shifted_row(*r, patch).unwrap_or(*r);
                    }
                    touched.extend(index..index + count);
                }
                ListPatch::Remove { index, count } => {
                    let end = index + count;
                    order.retain(|r| !(index..end).contains(r));
                    touched.retain(|r| !(index..end).contains(r));
                    for r in order.iter_mut().chain(touched.iter_mut()) {
                        if *r >= end {
                            *r -= count;
                        }
                    }
                }
                ListPatch::Move { to, .. } => {
                    for r in order.iter_mut().chain(touched.iter_mut()) {
                        *r = shifted_row(*r, patch).unwrap_or(*r);
                    }
                    touched.push(to);
                }
                ListPatch::Update { index, .. } => touched.push(index),
                ListPatch::Reset => {
                    data.order = order;
                    return None;
                }
            }
        }
        touched.sort_unstable();
        touched.dedup();
        let len = data.provider.len();
        touched.retain(|r| *r < len);
        order.retain(|r| touched.binary_search(r).is_err());
        let keys: Vec<(usize, SortDirection)> = self.sort.clone();
        let columns = self.columns.clone();
        for &row in &touched {
            if !row_passes(&data, &active, row) {
                continue;
            }
            let at = if keys.is_empty() {
                order.partition_point(|r| *r < row)
            } else {
                order.partition_point(|r| {
                    compare_rows(data.provider.as_ref(), &columns, &keys, *r, row) == Ordering::Less
                })
            };
            order.insert(at, row);
        }
        let changed = touched.iter().map(|r| data.provider.key(*r)).collect();
        data.order = order;
        drop(data);
        self.apply_grouping();
        Some(changed)
    }

    // --------------------------------------------------------------- filtros

    /// Replaces the column filter (`None` or an inactive filter removes it),
    /// refilters (with sorting and pagination) and announces the count.
    pub fn set_filter(&mut self, id: &str, filter: Option<ColumnFilter>) {
        let Some(dc) = self.dc_of(id) else {
            return;
        };
        self.set_filter_dc(dc, filter, true);
    }

    pub(super) fn set_filter_dc(
        &mut self,
        dc: usize,
        filter: Option<ColumnFilter>,
        rebuild_quick: bool,
    ) {
        let filter = filter.filter(ColumnFilter::is_active);
        if self.filters.get(dc) == Some(&filter) {
            return;
        }
        if let Some(slot) = self.filters.get_mut(dc) {
            *slot = filter;
        }
        self.refilter();
        // The header shows the filter mark and the menu offers "clear".
        let header = self.build_header();
        self.put_header(header);
        if rebuild_quick && self.quick_filter {
            let quick = self.build_quick_filter();
            self.put_quick_filter(quick);
        }
        self.notify_column_state();
    }

    /// Removes all filters.
    pub fn clear_filters(&mut self) {
        if self.filters.iter().all(Option::is_none) {
            return;
        }
        self.filters.fill(None);
        self.refilter();
        self.relayout_columns();
        self.notify_column_state();
    }

    pub(super) fn refilter(&mut self) {
        self.apply_sort();
        if let Some(p) = self.paginator_mut() {
            p.set_page(0);
        }
        self.update_page();
        self.sync_body(false);
        if let Some(list) = self.body_mut() {
            list.scroll_to(0.0);
        }
        self.after_data_change();
        let text = self.filter_count_text();
        announce(text, AccessibleLive::Polite);
    }

    /// "120 de 50.000 linhas" (pt-BR) with a filter; otherwise as [`Self::count_text`].
    pub fn filter_count_text(&self) -> String {
        let shown = self.visible_row_count();
        let total = self.row_count();
        if self.filters.iter().all(Option::is_none) {
            return self.count_text();
        }
        let s = self.strings;
        let locale = self.data.borrow().locale;
        let fmt = NumberFormat::for_locale(locale).with_fraction_digits(0, 0);
        let noun = match locale.plural(total as f64) {
            PluralCategory::One => s.row_one,
            _ => s.row_other,
        };
        let shown_text = fmt.format(shown as f64);
        let total_text = format!("{} {}", s.of_word, fmt.format(total as f64));
        fill(
            s.grid_count_filtered_template,
            &[shown_text.as_str(), total_text.as_str(), noun],
        )
    }

    /// Opens the column filter popover (needs the column menu).
    pub fn open_filter(&mut self, id: &str) {
        if let Some(dc) = self.dc_of(id) {
            self.open_filter_dc(dc);
        }
    }

    pub(super) fn open_filter_dc(&mut self, dc: usize) {
        let Some(column) = self.columns.get(dc) else {
            return;
        };
        let Some(kind) = column.filter else {
            return;
        };
        if !self.column_menu {
            return;
        }
        let mut draft = FilterDraft {
            column: dc,
            ..FilterDraft::default()
        };
        let current = self.filters.get(dc).cloned().flatten();
        let data = self.data.borrow();
        let num = |v: Option<f64>| {
            v.map(|v| number_edit_text(v, data.locale))
                .unwrap_or_default()
        };
        let date = |d: Option<CalendarDate>| {
            d.map(|d| DateFormat::short(&data.calendar).format(d))
                .unwrap_or_default()
        };
        match (kind, current) {
            (_, Some(ColumnFilter::Text { mode, value })) => {
                draft.mode = Some(mode);
                draft.text = value;
            }
            (_, Some(ColumnFilter::NumberRange { min, max })) => {
                draft.min = num(min);
                draft.max = num(max);
            }
            (_, Some(ColumnFilter::DateRange { from, to })) => {
                draft.from = date(from);
                draft.to = date(to);
            }
            _ => {}
        }
        if kind == FilterKind::Values {
            let chosen = match self.filters.get(dc) {
                Some(Some(ColumnFilter::Values(set))) => Some(set.clone()),
                _ => None,
            };
            // Todos os valores, ordenados; a vista limita o que mostra.
            draft.values = distinct_values(&data, dc, usize::MAX)
                .into_iter()
                .map(|v| {
                    let on = chosen.as_ref().is_none_or(|s| s.contains(&v));
                    (v, on)
                })
                .collect();
        }
        drop(data);
        *self.filter_draft.borrow_mut() = draft;
        self.filter_open = Some(dc);
        let header = self.build_header();
        self.put_header(header);
        self.filter_ctrl.open();
    }

    pub(super) fn close_filter(&mut self) {
        self.filter_ctrl.close();
    }

    /// Reads the popover draft and applies the filter.
    pub(super) fn apply_draft(&mut self) {
        let (dc, filter) = {
            let draft = self.filter_draft.borrow();
            let dc = draft.column;
            let Some(kind) = self.columns.get(dc).and_then(|c| c.filter) else {
                return;
            };
            let data = self.data.borrow();
            let num = |t: &str| parse_number(t, data.locale);
            let date = |t: &str| DateFormat::short(&data.calendar).parse(t);
            let filter = match kind {
                FilterKind::Text => Some(ColumnFilter::Text {
                    mode: draft.mode.unwrap_or(TextMatch::Contains),
                    value: draft.text.clone(),
                }),
                FilterKind::Number => Some(ColumnFilter::NumberRange {
                    min: num(&draft.min),
                    max: num(&draft.max),
                }),
                FilterKind::Date => Some(ColumnFilter::DateRange {
                    from: date(&draft.from),
                    to: date(&draft.to),
                }),
                FilterKind::Values => {
                    let on = draft.current_on();
                    (!on.iter().all(|o| *o)).then(|| {
                        ColumnFilter::Values(
                            draft
                                .values
                                .iter()
                                .zip(&on)
                                .filter(|(_, on)| **on)
                                .map(|((v, _), _)| v.clone())
                                .collect(),
                        )
                    })
                }
            };
            (dc, filter)
        };
        self.close_filter();
        self.set_filter_dc(dc, filter, true);
    }

    /// Handles the requests from the menus, quick filters and the popover.
    pub(super) fn drain_commands(&mut self) -> bool {
        let commands: Vec<GridCommand> = std::mem::take(&mut *self.commands.borrow_mut());
        let any = !commands.is_empty();
        for command in commands {
            match command {
                GridCommand::Menu(dc, item) => self.menu_command(dc, &item),
                GridCommand::View(view) => {
                    self.set_view(view);
                    // A toggle button flips itself on click: show the real view.
                    self.refresh_toolbar();
                }
                GridCommand::SortBy(dc) => self.toggle_sort(dc, false),
                GridCommand::QuickFilter(dc, text) => {
                    let filter = ColumnFilter::Text {
                        mode: TextMatch::Contains,
                        value: text,
                    };
                    self.set_filter_dc(dc, Some(filter), false);
                }
                GridCommand::ApplyFilter => self.apply_draft(),
                GridCommand::FilterSearch(text) => {
                    {
                        let mut draft = self.filter_draft.borrow_mut();
                        let on = draft.current_on();
                        for ((_, slot), value) in draft.values.iter_mut().zip(on) {
                            *slot = value;
                        }
                        draft.search = text;
                    }
                    let header = self.build_header();
                    self.put_header(header);
                }
                GridCommand::ClearFilterDraft => {
                    let dc = self.filter_draft.borrow().column;
                    self.close_filter();
                    self.set_filter_dc(dc, None, true);
                }
            }
        }
        if self.filter_open.is_some() && !self.filter_ctrl.is_open() {
            // Closed by Escape or a click outside: keep the popover mounted
            // until it has faded; the next header rebuild drops it.
        }
        any
    }

    pub(super) fn menu_command(&mut self, dc: usize, item: &str) {
        let Some(id) = self.columns.get(dc).map(|c| c.id.clone()) else {
            return;
        };
        match item {
            "filter" => self.open_filter_dc(dc),
            "clear-filter" => self.set_filter_dc(dc, None, true),
            "pin-left" => self.set_column_pin(&id, ColumnPin::Left),
            "pin-right" => self.set_column_pin(&id, ColumnPin::Right),
            "unpin" => self.set_column_pin(&id, ColumnPin::None),
            "export" => {
                // The dialog answers on its own thread; the outcome is the file.
                let dialogs = iron_controls::widget_kit::services::FileDialogService::new();
                // On the web the CSV leaves as a browser download.
                // (Only there: on desktop the CSV would be built for nothing.)
                if cfg!(target_arch = "wasm32")
                    && dialogs
                        .download_text(&self.csv_file_name(), "text/csv", &self.export_csv())
                        .is_ok()
                {
                    return;
                }
                if let Err(e) = self.export_csv_to_file(&dialogs, |_| {}) {
                    self.report_error(GridError::Export(e));
                }
            }
            "export-xlsx" => self.export_xlsx_command(),
            "group" => {
                let mut ids = self.group_by();
                ids.push(id.clone());
                let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                self.set_group_by(&ids);
            }
            "ungroup" => {
                let ids: Vec<String> = self.group_by().into_iter().filter(|g| *g != id).collect();
                let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                self.set_group_by(&ids);
            }
            "hide" => self.set_column_hidden(&id, true),
            "show-all" if self.hidden.iter().any(|h| *h) => {
                self.hidden.fill(false);
                self.relayout_columns();
                self.notify_column_state();
                announce(
                    self.strings.grid_all_columns_visible,
                    AccessibleLive::Polite,
                );
            }
            _ => {}
        }
    }
}

/// Up to `limit` distinct texts of the column, in order.
pub(super) fn distinct_values(data: &GridData, dc: usize, limit: usize) -> Vec<String> {
    let Some(column) = data.columns.get(dc) else {
        return Vec::new();
    };
    let mut set = BTreeSet::new();
    for r in 0..data.provider.len() {
        set.insert(data.format(column, &data.provider.cell(r, &column.id)));
        if set.len() >= limit {
            break;
        }
    }
    set.into_iter().collect()
}

/// Content of the filter popover of column `dc`.
pub(super) fn filter_content(
    data: &GridData,
    dc: usize,
    draft: &Rc<RefCell<FilterDraft>>,
    commands: &CommandQueue,
) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.style.width = CssValue::Dp(280.0);
    let Some(column) = data.columns.get(dc) else {
        return Box::new(col);
    };
    let text_field = |label: &str, value: String, write: fn(&mut FilterDraft, String)| {
        let draft = draft.clone();
        Md3TextField::new(label)
            .with_value(value)
            .with_on_change(move |t| write(&mut draft.borrow_mut(), t.to_string()))
    };
    let current = draft.borrow();
    match column.filter {
        Some(FilterKind::Text) | None => {
            let d = draft.clone();
            let mut mode = Md3Select::new(
                data.strings.grid_filter_compare_label,
                [data.strings.contains, data.strings.equals],
            )
            .with_on_change(move |i| {
                d.borrow_mut().mode = Some(if i == 1 {
                    TextMatch::Equals
                } else {
                    TextMatch::Contains
                });
            });
            let index = usize::from(current.mode == Some(TextMatch::Equals));
            let _ = mode.set_selected_index(Some(index));
            col.add_child(mode);
            col.add_child(text_field(
                data.strings.grid_filter_value,
                current.text.clone(),
                |d, t| d.text = t,
            ));
        }
        Some(FilterKind::Number) => {
            col.add_child(text_field(
                data.strings.min_label,
                current.min.clone(),
                |d, t| d.min = t,
            ));
            col.add_child(text_field(
                data.strings.max_label,
                current.max.clone(),
                |d, t| d.max = t,
            ));
        }
        Some(FilterKind::Date) => {
            col.add_child(text_field(
                data.strings.grid_filter_from,
                current.from.clone(),
                |d, t| d.from = t,
            ));
            col.add_child(text_field(
                data.strings.grid_filter_to,
                current.to.clone(),
                |d, t| d.to = t,
            ));
        }
        Some(FilterKind::Values) => {
            // Search inside the filter; Enter applies the search. It only appears
            // when there are more values than the list shows (up to 200 values the
            // popover stays as before).
            let queue = commands.clone();
            let searchable =
                current.values.len() > FILTER_VALUES_SHOWN || !current.search.is_empty();
            if searchable {
                col.add_child(
                    Md3TextField::new(data.strings.grid_filter_search)
                        .with_value(current.search.clone())
                        .with_on_submit(move |t| {
                            queue
                                .borrow_mut()
                                .push(GridCommand::FilterSearch(t.to_string()))
                        }),
                );
            }
            let matching = current.matching();
            let shown: Vec<usize> = matching.iter().copied().take(FILTER_VALUES_SHOWN).collect();
            if shown.len() < current.values.len() {
                // No silent cut: says how many appear out of how many.
                col.add_child(
                    Md3Text::new(format!("{} / {}", shown.len(), current.values.len()))
                        .with_role(TypeRole::LabelSmall),
                );
            }
            let mut list = FlexContainer::col();
            list.style.max_height = CssValue::Dp(240.0);
            let mut checks = Vec::with_capacity(shown.len());
            for (value, on) in shown.iter().filter_map(|&i| current.values.get(i)) {
                let state = iron_engine_core::core::graph::Signal::new_unscoped(if *on {
                    CheckState::Checked
                } else {
                    CheckState::Unchecked
                });
                checks.push(state);
                let label = if value.is_empty() {
                    data.strings.grid_empty_cell_marker.to_string()
                } else {
                    value.clone()
                };
                let mut row = FlexContainer::row()
                    .with_child(Md3Checkbox::new(state).with_label(label.clone()))
                    .with_child(Md3Text::new(label).with_role(TypeRole::BodyMedium));
                row.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
                row.style.gap_col = CssValue::Dp(8.0);
                list.add_child(row);
            }
            col.add_child(list);
            drop(current);
            let mut d = draft.borrow_mut();
            d.checks = checks;
            d.shown = shown;
            drop(d);
            return finish_filter_content(col, commands, data.strings);
        }
    }
    drop(current);
    finish_filter_content(col, commands, data.strings)
}

/// "Limpar" and "Aplicar" buttons at the end of the filter popover.
pub(super) fn finish_filter_content(
    mut col: FlexContainer,
    commands: &CommandQueue,
    strings: &UiStrings,
) -> Box<dyn Widget> {
    let clear = commands.clone();
    let apply = commands.clone();
    let mut actions = FlexContainer::row()
        .with_child(
            Md3Button::new(strings.clear, ButtonVariant::Text)
                .with_on_click(move || clear.borrow_mut().push(GridCommand::ClearFilterDraft)),
        )
        .with_child(
            Md3Button::new(strings.grid_filter_apply, ButtonVariant::Filled)
                .with_on_click(move || apply.borrow_mut().push(GridCommand::ApplyFilter)),
        );
    actions.style.justify_content = Some(iron_engine_core::layout::JustifyContent::FlexEnd);
    actions.style.gap_col = CssValue::Dp(8.0);
    col.add_child(actions);
    Box::new(col)
}

/// Whether provider row `row` passes every active filter.
fn row_passes(data: &GridData, active: &[(usize, PreparedFilter)], row: usize) -> bool {
    active.iter().all(|(dc, f)| {
        let Some(column) = data.columns.get(*dc) else {
            return true;
        };
        let value = data.provider.cell(row, &column.id);
        // An ASCII text cell under a text filter is compared in
        // place. The text of such a cell is the value itself (no formatter),
        // so no formatted copy and no lowercase copy are made per row.
        if let (PreparedFilter::Text(mode, needle), CellValue::Text(text), None) =
            (f, &value, column.formatter.as_ref())
        {
            if text.is_ascii() && needle.is_ascii() {
                return ascii_text_matches(*mode, needle, text);
            }
        }
        let text = if f.needs_text() {
            data.format(column, &value)
        } else {
            String::new()
        };
        f.matches(&value, &text)
    })
}

/// The text filter on ASCII texts, without copies: the same answer as
/// lowercasing both sides, because ASCII lowercasing keeps the length and
/// the needle is already lowercase. `needle` must be ASCII.
fn ascii_text_matches(mode: TextMatch, needle: &str, text: &str) -> bool {
    match mode {
        TextMatch::Equals => text.eq_ignore_ascii_case(needle),
        TextMatch::Contains => {
            let (hay, pat) = (text.as_bytes(), needle.as_bytes());
            pat.is_empty()
                || hay
                    .windows(pat.len())
                    .any(|window| window.eq_ignore_ascii_case(pat))
        }
    }
}

/// How provider rows `a` and `b` compare under the sort `keys`, by the
/// rule of [`Md3DataGrid::apply_sort`] (empty values stay last in both
/// directions); ties by provider position, like its stable sort.
fn compare_rows(
    provider: &dyn RowProvider,
    columns: &[Column],
    keys: &[(usize, SortDirection)],
    a: usize,
    b: usize,
) -> Ordering {
    for (c, dir) in keys {
        let Some(column) = columns.get(*c) else {
            continue;
        };
        let pair = SortColumn::from_values(vec![
            provider.cell(a, &column.id),
            provider.cell(b, &column.id),
        ]);
        let (Some(x), Some(y), Some(mut o)) = (pair.get(0), pair.get(1), pair.compare(0, 1)) else {
            continue;
        };
        let empty = matches!(x, CellValue::Empty) || matches!(y, CellValue::Empty);
        if *dir == SortDirection::Descending && !empty {
            o = o.reverse();
        }
        if o != Ordering::Equal {
            return o;
        }
    }
    a.cmp(&b)
}

/// Where provider row `row` is after `patch` (`None`: it was removed).
pub(super) fn shifted_row(row: usize, patch: &ListPatch) -> Option<usize> {
    match *patch {
        ListPatch::Insert { index, count } if row >= index => Some(row + count),
        ListPatch::Remove { index, count } if row >= index => {
            (row >= index + count).then(|| row - count)
        }
        ListPatch::Move { from, to } => Some(if row == from {
            to
        } else if from < to && row > from && row <= to {
            row - 1
        } else if to < from && row >= to && row < from {
            row + 1
        } else {
            row
        }),
        _ => Some(row),
    }
}

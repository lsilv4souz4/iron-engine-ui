//! Structure, row assembly and horizontal scrolling.

use super::*;

impl Md3DataGrid {
    // ------------------------------------------------------------ estrutura

    pub(super) fn rebuild(&mut self) {
        // The editor lives in `content`, rebuilt below.
        self.editing = None;
        self.data.borrow_mut().editing_cell = None;
        self.compute_auto_widths();
        self.toolbar_id = None;
        self.built_cards = self.wants_cards();
        if self.built_cards {
            self.rebuild_cards();
        } else {
            self.rebuild_table();
        }
        if self.view_toggle {
            // The bar is the first child: every other index is offset by
            // `lead()`.
            let bar = self.build_toolbar();
            self.content.insert(0, bar);
        } else {
            self.toolbar_id = None;
            self.toggle_ids = None;
        }
        self.paginator_changes = 0;
        self.update_page();
        self.sync_body(true);
        self.focus_col = self.focus_col.min(self.total_cols().saturating_sub(1));
    }

    /// Content of the table view: `[header, quick filter?, body,
    /// footer?, pager?]`.
    fn rebuild_table(&mut self) {
        self.resolve_columns();
        self.sync_window(true);
        let header = self.build_header();
        let body = self.build_body();
        self.content = vec![header];
        if self.quick_filter {
            let quick = self.build_quick_filter();
            self.content.push(quick);
        }
        self.content.push(body);
        if self.has_footer() {
            // The totals are computed when first needed (layout or a query):
            // builder chains that regroup or re-sort right away do not pay
            // for a footer they replace.
            self.content.push(Box::new(
                iron_engine_core::core::widget::FlexContainer::row(),
            ));
            self.footer_widget_stale = true;
        }
        self.parked = None;
        self.body_state = BodyState::Rows;
        if let Some((size, sizes)) = self.paginated.clone() {
            let locale = self.data.borrow().locale;
            let paginator = Md3Paginator::new(Pagination::new(size, self.visible_row_count()))
                .with_page_sizes(sizes)
                .with_locale(locale);
            self.content.push(Box::new(paginator));
        }
    }

    /// Replaces the mounted header (table view only).
    pub(super) fn put_header(&mut self, header: Box<dyn Widget>) {
        if self.built_cards {
            return;
        }
        let lead = self.lead();
        if let Some(h) = self.content.get_mut(lead) {
            *h = header;
        }
    }

    /// Replaces the mounted quick-filter row (table view only).
    pub(super) fn put_quick_filter(&mut self, quick: Box<dyn Widget>) {
        if self.built_cards || !self.quick_filter {
            return;
        }
        let lead = self.lead();
        if let Some(q) = self.content.get_mut(1 + lead) {
            *q = quick;
        }
    }

    pub(super) fn compute_auto_widths(&mut self) {
        let style = self.metrics.type_style(TypeRole::TitleSmall);
        let menu = if self.column_menu {
            self.metrics.components().data_grid.menu
        } else {
            0.0
        };
        let widths = self
            .columns
            .iter()
            .map(|c| {
                (styled_text_width(&c.title, &style)
                    + 2.0 * self.metrics.components().data_grid.cell_padding
                    + self.metrics.components().data_grid.arrow
                    + 8.0
                    + menu)
                    .max(96.0)
            })
            .collect();
        self.data.borrow_mut().auto_widths = widths;
    }

    /// Headers built so far (cost diagnostics).
    #[doc(hidden)]
    pub fn header_build_count(&self) -> u64 {
        self.header_builds
    }

    /// O(page) recounts of the selection so far (cost diagnostics).
    #[doc(hidden)]
    pub fn selection_recount_count(&self) -> u64 {
        self.selection_recounts
    }

    /// Rows tested by the filters so far (cost diagnostics).
    #[doc(hidden)]
    pub fn filter_rows_scanned(&self) -> u64 {
        self.filter_scanned
    }

    /// Accessibility ids stored for rows and cells.
    #[doc(hidden)]
    pub fn accessibility_id_count(&self) -> usize {
        self.row_ids.len() + self.cell_ids.len()
    }

    /// Grid order, bands and widths from the column state and the
    /// available width.
    pub(super) fn resolve_columns(&mut self) {
        let checkbox = self.checkbox();
        let mut data = self.data.borrow_mut();
        let visible: Vec<usize> = self
            .display
            .iter()
            .copied()
            .filter(|dc| !self.hidden.get(*dc).copied().unwrap_or(false))
            .collect();
        let pin = |dc: &usize| self.pins.get(*dc).copied().unwrap_or_default();
        let left: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|d| pin(d) == ColumnPin::Left)
            .collect();
        let mid: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|d| pin(d) == ColumnPin::None)
            .collect();
        let right: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|d| pin(d) == ColumnPin::Right)
            .collect();
        let mut grid_cols: Vec<GridCol> = Vec::with_capacity(visible.len() + 1);
        if checkbox {
            grid_cols.push(None);
        }
        grid_cols.extend(left.iter().map(|d| Some(*d)));
        grid_cols.extend(mid.iter().map(|d| Some(*d)));
        grid_cols.extend(right.iter().map(|d| Some(*d)));
        data.bands = [left.len() + usize::from(checkbox), mid.len(), right.len()];
        let ordered: Vec<usize> = left.iter().chain(&mid).chain(&right).copied().collect();
        let requests: Vec<(WidthRequest, f32, f32)> = ordered
            .iter()
            .filter_map(|dc| {
                let column = self.columns.get(*dc)?;
                let request = match (self.user_widths.get(*dc).copied().flatten(), column.width) {
                    (Some(w), _) => WidthRequest::Exact(w),
                    (None, ColumnWidth::Fixed(w)) => WidthRequest::Exact(w),
                    (None, ColumnWidth::Auto) => {
                        WidthRequest::Exact(data.auto_widths.get(*dc).copied().unwrap_or(96.0))
                    }
                    (None, ColumnWidth::Flex(f)) => WidthRequest::Flex(f),
                };
                Some((request, column.min_width, column.max_width))
            })
            .collect();
        let available = self.viewport_w
            - if checkbox {
                self.metrics.components().data_grid.checkbox_column
            } else {
                0.0
            };
        let resolved = resolve_widths(&requests, available);
        for (dc, w) in ordered.iter().zip(resolved) {
            if let Some(slot) = data.widths.get_mut(*dc) {
                *slot = w;
            }
        }
        data.grid_cols = grid_cols;
    }

    pub(super) fn build_header(&mut self) -> Box<dyn Widget> {
        self.header_builds += 1;
        self.menu_ids.clear();
        let menu = self.column_menu;
        let commands = self.commands.clone();
        let filter_open = self.filter_open;
        let ctrl = self.filter_ctrl.clone();
        let draft = self.filter_draft.clone();
        let pins = self.pins.clone();
        let filtered: Vec<bool> = self.filters.iter().map(Option::is_some).collect();
        let grouped = self.group_by.clone();
        let mut menu_ids = Vec::new();
        let header = {
            let data = self.data.borrow();
            data.banded(CssValue::Dp(self.header_height), &mut |data, gc| {
                let Some(dc) = gc else {
                    return Box::new(GridTextCell::new(
                        String::new(),
                        CellAlign::Start,
                        checkbox_style(data),
                    ));
                };
                let style = fixed_cell_style(data.col_width(gc));
                if !menu {
                    return Box::new(GridTextCell::new(String::new(), CellAlign::Start, style));
                }
                let Some(column) = data.columns.get(dc) else {
                    return Box::new(GridTextCell::new(String::new(), CellAlign::Start, style));
                };
                let mut cell = FlexContainer::new(style);
                let mut spacer = FlexDivStyle::row();
                spacer.flex_grow = 1.0;
                spacer.height = CssValue::Percent(100.0);
                let spacer = GridTextCell::new(String::new(), CellAlign::Start, spacer);
                if filter_open == Some(dc) {
                    let content = filter_content(data, dc, &draft, &commands);
                    cell.add_child(
                        Md3Popover::from_boxed(spacer, content)
                            .with_trigger(PopoverTrigger::Manual)
                            .with_controller(ctrl.clone())
                            .with_side(AnchorSide::Bottom, AnchorAlign::Start)
                            .with_label(fill(
                                data.strings.grid_filter_label_template,
                                &[column.title.as_str()],
                            ))
                            .with_max_width(320.0),
                    );
                } else {
                    cell.add_child(spacer);
                }
                let queue = commands.clone();
                let button = Md3MenuButton::new(
                    "⋮",
                    column_menu_items(
                        column,
                        pins.get(dc).copied().unwrap_or_default(),
                        filtered.get(dc).copied().unwrap_or(false),
                        grouped.contains(&dc),
                        data.strings,
                    ),
                )
                .with_variant(ButtonVariant::Text)
                .with_accessible_label(fill(
                    data.strings.grid_column_options_template,
                    &[column.title.as_str()],
                ))
                .with_on_selected(move |id| {
                    iron_engine_core::core::reentrancy::with_mut(
                        &queue,
                        "data_grid.column_menu",
                        |q| {
                            q.push(GridCommand::Menu(dc, id.to_string()));
                        },
                    );
                });
                menu_ids.push((dc, button.id()));
                let mut slot = FlexContainer::row().with_child(button);
                slot.style.width = CssValue::Dp(self.metrics.components().data_grid.menu);
                slot.style.flex_shrink = 0.0;
                slot.style.justify_content = Some(iron_engine_core::layout::JustifyContent::Center);
                cell.add_child(slot);
                Box::new(cell)
            })
        };
        self.menu_ids = menu_ids;
        Box::new(header)
    }

    pub(super) fn build_quick_filter(&self) -> Box<dyn Widget> {
        let commands = self.commands.clone();
        let filters = &self.filters;
        let data = self.data.borrow();
        let height = self.metrics.row_height(48.0, 20.0, 16.0);
        let row = data.banded(CssValue::Dp(height), &mut |data, gc| {
            let style = match gc {
                None => checkbox_style(data),
                Some(_) => fixed_cell_style(data.col_width(gc)),
            };
            let Some(dc) = gc else {
                return Box::new(GridTextCell::new(String::new(), CellAlign::Start, style));
            };
            let Some(column) = data.columns.get(dc).filter(|c| c.filter.is_some()) else {
                return Box::new(GridTextCell::new(String::new(), CellAlign::Start, style));
            };
            let value = match filters.get(dc) {
                Some(Some(ColumnFilter::Text { value, .. })) => value.clone(),
                _ => String::new(),
            };
            let queue = commands.clone();
            let label = fill(
                data.strings.grid_filter_field_template,
                &[column.title.as_str()],
            );
            let mut field = Md3TextField::new(label.clone())
                .with_placeholder(label)
                .with_value(value)
                .with_on_change(move |text| {
                    iron_engine_core::core::reentrancy::with_mut(
                        &queue,
                        "data_grid.quick_filter",
                        |q| {
                            q.push(GridCommand::QuickFilter(dc, text.to_string()));
                        },
                    );
                });
            field.set_inline(true);
            let mut cell = FlexContainer::new(style).with_child(field);
            cell.style.padding_left = CssValue::Dp(8.0);
            cell.style.padding_right = CssValue::Dp(8.0);
            Box::new(cell)
        });
        Box::new(row)
    }

    pub(super) fn build_body(&self) -> Box<dyn Widget> {
        let mut list = VirtualList::new(
            BodyRows {
                data: self.data.clone(),
            },
            match self.data.borrow().variable_rows {
                Some(_) => ItemExtent::Variable,
                None => ItemExtent::Fixed(self.row_height),
            },
        )
        .with_focusable(false)
        .with_roles(AccessibilityRole::Grid, AccessibilityRole::Row);
        list.style.height = CssValue::Auto;
        list.style.flex_grow = 1.0;
        list.style.flex_shrink = 1.0;
        Box::new(list)
    }

    /// Rebuilds the header, quick filter and mounted rows after a
    /// column change (width, order, pinning, visibility).
    pub(super) fn relayout_columns(&mut self) {
        self.resolve_columns();
        self.clamp_scroll();
        self.sync_window(true);
        self.remount_columns();
    }

    /// Column window of the middle band for scroll `scroll`,
    /// by the band width from the last layout. Without a layout (zero width),
    /// mounts all columns.
    pub(super) fn column_window(&self, scroll: f32) -> ColumnWindow {
        let data = self.data.borrow();
        let mid = data.band_range(1);
        let m = mid.len();
        let view = self.header_rect.width - data.band_width(0) - data.band_width(2);
        if self.header_rect.width <= 0.0 || view <= 0.0 || m == 0 {
            return ColumnWindow {
                first: 0,
                last: m,
                left_spacer: 0.0,
                visible: 0..m,
            };
        }
        let mut starts = Vec::with_capacity(m + 1);
        let mut x = 0.0;
        let mut first = None;
        let mut last = 0;
        for (i, gc) in mid.filter_map(|g| data.grid_cols.get(g)).enumerate() {
            let w = data.col_width(*gc);
            starts.push(x);
            if first.is_none() && x + w > scroll {
                first = Some(i);
            }
            if x < scroll + view {
                last = i + 1;
            }
            x += w;
        }
        starts.push(x);
        let vfirst = first.unwrap_or(m - 1).min(m - 1);
        let vlast = last.max(vfirst + 1).min(m);
        let start = vfirst.saturating_sub(self.column_overscan);
        let end = (vlast + self.column_overscan).min(m);
        ColumnWindow {
            first: start,
            last: end,
            left_spacer: starts.get(start).copied().unwrap_or(0.0),
            visible: vfirst..vlast,
        }
    }

    /// Recomputes the column window. `true` when the mounted
    /// columns changed (the caller remounts header, filter, rows and
    /// footer). Without `force`, a scroll of less than half a column since the
    /// last swap does not remount while the current window covers the visible area.
    pub(super) fn sync_window(&mut self, force: bool) -> bool {
        let scroll = self.scroll_x();
        let want = self.column_window(scroll);
        let mut data = self.data.borrow_mut();
        let mid = data.band_range(1);
        let cur = data.mounted_range(1);
        let (cur_first, cur_last) = (cur.start - mid.start, cur.end - mid.start);
        if want.first == cur_first && want.last == cur_last {
            data.win = want.first..want.last;
            data.win_left = want.left_spacer;
            return false;
        }
        if !force {
            let covers = cur_first <= want.visible.start && want.visible.end <= cur_last;
            let half = mid
                .clone()
                .nth(want.visible.start)
                .and_then(|g| data.grid_cols.get(g))
                .map_or(0.0, |gc| data.col_width(*gc) * 0.5);
            if covers && (scroll - self.win_scroll).abs() < half {
                return false;
            }
        }
        data.win = want.first..want.last;
        data.win_left = want.left_spacer;
        drop(data);
        self.win_scroll = scroll;
        true
    }

    /// Columns mounted beyond the viewport on each side of the middle band
    /// (default [`COLUMN_OVERSCAN`]).
    pub fn with_column_overscan(mut self, columns: usize) -> Self {
        self.column_overscan = columns;
        if self.sync_window(true) {
            self.remount_columns();
        }
        self
    }

    /// Data columns mounted now (pinned and the middle window),
    /// in grid order. Diagnostics and tests.
    #[doc(hidden)]
    pub fn mounted_column_ids(&self) -> Vec<String> {
        let data = self.data.borrow();
        (0..3)
            .flat_map(|b| data.mounted_range(b))
            .filter_map(|g| data.grid_cols.get(g).copied().flatten())
            .filter_map(|dc| self.columns.get(dc).map(|c| c.id.clone()))
            .collect()
    }

    /// Rebuilds the header, quick filter, mounted rows and footer for the
    /// current columns and window.
    pub(super) fn remount_columns(&mut self) {
        if self.built_cards {
            // Shown columns set the card lines and height: remount the cards.
            self.rebuild_keep_page();
            return;
        }
        self.put_header(Box::new(FlexContainer::row()));
        let header = self.build_header();
        self.put_header(header);
        if self.quick_filter {
            let quick = self.build_quick_filter();
            self.put_quick_filter(quick);
        }
        self.focus_col = self.focus_col.min(self.total_cols().saturating_sub(1));
        self.clamp_scroll();
        self.invalidate_rows();
        self.refresh_footer();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Remounts the mounted rows: a row's content depends on columns,
    /// values, editing and groups, which the row key does not capture, so the
    /// old rows are discarded before `VirtualList::invalidate` (which
    /// would reuse those with the same key).
    pub(super) fn invalidate_rows(&mut self) {
        fn remount(list: &mut VirtualList) {
            if let Some(content) = list
                .children_mut()
                .first_mut()
                .and_then(|c| c.downcast_mut::<FlexContainer>())
            {
                content.children.clear();
            }
            list.invalidate();
        }
        if let Some(list) = self.body_mut() {
            remount(list);
        } else if let Some(list) = self
            .parked
            .as_mut()
            .and_then(|p| p.as_any_mut().downcast_mut::<VirtualList>())
        {
            remount(list);
        }
    }

    /// Only the available width changed. The new widths are
    /// applied in place to the header, quick filter, mounted rows and
    /// footer, without rebuilding menus or remounting rows.
    pub(super) fn relayout_widths(&mut self) {
        let before = self.data.borrow().widths.clone();
        self.resolve_columns();
        let same = self.data.borrow().widths == before;
        // A new column window remounts; same window restyles.
        let moved = self.sync_window(true);
        if moved || (!same && !self.restyle_lines()) {
            self.clamp_scroll();
            self.remount_columns();
            return;
        }
        self.clamp_scroll();
    }

    /// Reapplies the resolved widths to all mounted rows; `false`
    /// if any does not have the shape of the current columns.
    pub(super) fn restyle_lines(&mut self) -> bool {
        let data = self.data.clone();
        let data = data.borrow();
        let mut ok = true;
        let footer = self.footer_index();
        let lead = self.lead();
        let quick = self.quick_filter.then_some(1 + lead);
        for (i, child) in self.content.iter_mut().enumerate() {
            if i == lead || Some(i) == quick || Some(i) == footer {
                ok &= restyle_line(child.as_mut(), &data);
            }
        }
        let body_index = self.body_index();
        let lists = self
            .content
            .get_mut(body_index)
            .into_iter()
            .chain(self.parked.as_mut());
        for list in lists {
            if !list.is::<VirtualList>() {
                continue;
            }
            for content in list.children_mut() {
                for row in content.children_mut() {
                    for line in row.children_mut() {
                        ok &= restyle_line(line.as_mut(), &data);
                    }
                }
            }
        }
        ok
    }

    pub(super) fn placeholder(&self, state: BodyState) -> Box<dyn Widget> {
        let mut body = FlexContainer::col();
        body.style.width = CssValue::Percent(100.0);
        body.style.flex_grow = 1.0;
        body.style.flex_shrink = 1.0;
        body.style.min_height = CssValue::Dp(0.0);
        match state {
            BodyState::Loading => {
                for _ in 0..self.loading_rows {
                    let mut row = FlexContainer::row().with_child(Md3Skeleton::text(1));
                    row.style.width = CssValue::Percent(100.0);
                    row.style.height = CssValue::Dp(self.row_height);
                    row.style.flex_shrink = 0.0;
                    row.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
                    row.style.padding_left =
                        CssValue::Dp(self.metrics.components().data_grid.cell_padding);
                    row.style.padding_right =
                        CssValue::Dp(self.metrics.components().data_grid.cell_padding);
                    body = body.with_child(row);
                }
            }
            _ => {
                body.style.justify_content = Some(iron_engine_core::layout::JustifyContent::Center);
                body.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
                body.style.padding_top = CssValue::Dp(24.0);
                body.style.padding_bottom = CssValue::Dp(24.0);
                if let Some(build) = &self.empty_state {
                    body = body.with_child(build());
                    return Box::new(body);
                }
                body = body.with_child(
                    Md3Text::new(
                        self.empty_text
                            .clone()
                            .unwrap_or_else(|| self.strings.grid_no_rows.to_string()),
                    )
                    .with_role(TypeRole::BodyMedium),
                );
            }
        }
        Box::new(body)
    }

    /// Chooses the body (rows, empty or loading); `force` rebuilds the
    /// placeholder even without a state change.
    pub(super) fn sync_body(&mut self, force: bool) {
        let state = if self.loading || self.data.borrow().provider.is_loading() {
            BodyState::Loading
        } else if self.visible_row_count() == 0 {
            BodyState::Empty
        } else {
            BodyState::Rows
        };
        if state == self.body_state && !(force && state != BodyState::Rows) {
            return;
        }
        let bi = self.body_index();
        if self.content.len() <= bi {
            return;
        }
        if state == BodyState::Rows {
            if let Some(list) = self.parked.take() {
                if let Some(slot) = self.content.get_mut(bi) {
                    *slot = list;
                }
            }
        } else {
            let placeholder = self.placeholder(state);
            let Some(slot) = self.content.get_mut(bi) else {
                return;
            };
            let old = std::mem::replace(slot, placeholder);
            if self.body_state == BodyState::Rows {
                self.parked = Some(old);
            }
        }
        self.body_state = state;
    }

    pub(super) fn update_page(&mut self) {
        let total = self.data.borrow().view_len();
        let page = match self.paginator_mut() {
            Some(p) => {
                p.set_total(total);
                p.pagination().visible_range()
            }
            None => 0..total,
        };
        self.data.borrow_mut().page = page;
        self.recount_page_selection();
    }

    pub(super) fn after_data_change(&mut self) {
        self.recount_page_selection();
        let len = self.page_range().len();
        self.focus_row = self.focus_row.min(len);
        self.invalidate_rows();
        // The range anchor never outlives the rows it pointed at.
        if self.anchor.is_some_and(|(row, _)| row > len) {
            self.anchor = None;
        }
        if self.focus_row > 0 {
            let row = self.focus_row - 1;
            let item = if self.built_cards {
                self.card_focus = row;
                row / self.card_columns().max(1)
            } else {
                row
            };
            if let Some(list) = self.body_mut() {
                // Focusing the row must not move the scroll; only the
                // person scrolls (the list reveals the focused row, so the
                // offset is put back).
                let offset = list.scroll_offset();
                list.focus_item(item);
                if list.scroll_offset() != offset {
                    list.scroll_to_precise(offset);
                }
            }
        }
        self.remember_focus_key();
    }

    /// Records the key of the focused row (see `focus_key`).
    pub(super) fn remember_focus_key(&mut self) {
        self.focus_key = (self.focus_row > 0)
            .then(|| {
                self.row_key(self.focus_row - 1)
                    .map(|k| (self.focus_row, k))
            })
            .flatten();
    }

    /// Drops from the selection the keys of rows the provider no longer
    /// has, and tells the owner once. Skipped while the provider loads (its
    /// rows are not all there yet). Returns whether anything was dropped.
    fn prune_selection(&mut self) -> bool {
        if self.selected.is_empty() {
            return false;
        }
        let live: HashSet<u64> = {
            let data = self.data.borrow();
            if data.provider.is_loading() {
                return false;
            }
            (0..data.provider.len())
                .map(|r| data.provider.key(r))
                .collect()
        };
        let before = self.selected.len();
        self.selected.retain(|k| live.contains(k));
        self.selected.len() != before
    }

    /// The view row (1 onward) now showing the row with key `key`.
    pub(super) fn view_row_of_key(&self, key: u64) -> Option<usize> {
        let data = self.data.borrow();
        (0..data.page.len())
            .find(|v| data.row_at(*v).is_some_and(|r| data.provider.key(r) == key))
            .map(|v| v + 1)
    }

    /// The provider changed (new rows, loading finished): filters,
    /// reorders, repaginates and remounts the window. The selection and the
    /// focus follow their rows by [`RowProvider::key`]; a selected row that
    /// is gone leaves the selection (one selection notice), and a focused row
    /// that is gone hands the focus to the row now in its place.
    pub fn refresh(&mut self) {
        self.refreshes += 1;
        self.filter_cache = None;
        // An open edit follows its row by key (or ends) before the
        // rows move under it.
        self.follow_edit_row();
        let pruned = self.prune_selection();
        self.apply_sort();
        self.update_page();
        if let Some((row, key)) = self.focus_key {
            if self.focus_row == row {
                if let Some(now) = self.view_row_of_key(key) {
                    self.focus_row = now;
                }
            }
        }
        self.sync_body(false);
        self.after_data_change();
        if pruned {
            self.notify_selection();
        }
        self.announce_count();
        // The edit's row may have a new place on the page.
        self.place_edit_row();
    }

    /// Changes the provider and calls [`Md3DataGrid::refresh`].
    pub fn update_provider<R>(&mut self, f: impl FnOnce(&mut dyn RowProvider) -> R) -> R {
        let out = f(self.data.borrow_mut().provider.as_mut());
        self.refresh();
        out
    }

    /// Turns the body's skeleton rows on or off (besides [`RowProvider::is_loading`]).
    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
        self.sync_body(false);
    }

    // ------------------------------------------------------ rolagem lateral

    pub(super) fn clamp_scroll(&mut self) {
        let max = self.max_scroll_x();
        let data = self.data.borrow();
        let x = data.scroll_x.get().clamp(0.0, max);
        data.scroll_x.set(x);
    }

    /// Scrolls the middle band (clamped to the limits of the last layout).
    pub fn set_scroll_x(&mut self, x: f32) -> bool {
        let max = self.max_scroll_x();
        let x = if x.is_finite() {
            x.clamp(0.0, max)
        } else {
            0.0
        };
        let old = self.scroll_x();
        if (x - old).abs() < 0.01 {
            return false;
        }
        self.data.borrow().scroll_x.set(x);
        self.compute_col_rects();
        // A new column window remounts header, filter, rows and
        // footer; within the window the scroll stays paint-only.
        if self.sync_window(false) {
            self.remount_columns();
            self.compute_col_rects();
        }
        true
    }

    /// Brings grid column `gc` (of the middle band) into view.
    pub(super) fn ensure_col_visible(&mut self, gc: usize) {
        let (band, offset, width) = {
            let data = self.data.borrow();
            let band = data.band_of(gc);
            let range = data.band_range(1);
            let offset: f32 = range
                .clone()
                .take_while(|i| *i < gc)
                .filter_map(|i| data.grid_cols.get(i))
                .map(|c| data.col_width(*c))
                .sum();
            let width = data.grid_cols.get(gc).map_or(0.0, |c| data.col_width(*c));
            (band, offset, width)
        };
        if band != 1 || self.mid_band.1 <= 0.0 {
            return;
        }
        let x = self.scroll_x();
        let view = self.mid_band.1;
        if offset < x {
            self.set_scroll_x(offset);
        } else if offset + width > x + view {
            self.set_scroll_x(offset + width - view);
        }
    }

    /// Rectangles of the columns from the widths, bands and
    /// scroll (the same computation as the flex layout of the bands).
    pub(super) fn compute_col_rects(&mut self) {
        let h = self.header_rect;
        let data = self.data.borrow();
        let left = data.band_width(0);
        let right = data.band_width(2);
        let mid_w = (h.width - left - right).max(0.0);
        let mid_x = h.x + left;
        let scroll = data.scroll_x.get();
        let mut rects = Vec::with_capacity(data.grid_cols.len());
        for band in 0..3 {
            let mut x = match band {
                0 => h.x,
                1 => mid_x - scroll,
                _ => mid_x + mid_w,
            };
            for gc in data.band_range(band).filter_map(|i| data.grid_cols.get(i)) {
                let w = data.col_width(*gc);
                rects.push(LayoutRect::new(x, h.y, w, h.height));
                x += w;
            }
        }
        drop(data);
        self.col_rects = rects;
        self.mid_band = (mid_x, mid_w);
    }

    /// Visible horizontal range (x, width) of grid column `gc`.
    pub(super) fn band_clip(&self, gc: usize) -> (f32, f32) {
        let band = self.data.borrow().band_of(gc);
        let h = self.header_rect;
        match band {
            1 => self.mid_band,
            0 => (h.x, self.mid_band.0 - h.x),
            _ => {
                let start = self.mid_band.0 + self.mid_band.1;
                (start, h.x + h.width - start)
            }
        }
    }

    pub(super) fn horizontal_bar(&self) -> Option<(LayoutRect, LayoutRect)> {
        let max = self.max_scroll_x();
        if max <= 0.0 {
            return None;
        }
        let vp = self.body()?.viewport();
        let (x, w) = self.mid_band;
        if w <= 0.0 || vp.height <= self.metrics.components().data_grid.hscroll {
            return None;
        }
        let track = LayoutRect::new(
            x,
            vp.y + vp.height - self.metrics.components().data_grid.hscroll,
            w,
            self.metrics.components().data_grid.hscroll,
        );
        let content = w + max;
        let thumb_w = (w * w / content).max(24.0).min(w);
        let thumb_x = x + (w - thumb_w) * (self.scroll_x() / max);
        Some((track, LayoutRect::new(thumb_x, track.y + 2.0, thumb_w, 4.0)))
    }
}

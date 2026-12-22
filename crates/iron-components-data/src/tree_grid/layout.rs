//! Columns, horizontal scrolling and row height of `Md3TreeGrid`.

use super::*;

impl Md3TreeGrid {
    /// Recomputes the automatic width of each column from its title.
    pub(super) fn measure_columns(&self) {
        let style = self.metrics.type_style(TypeRole::TitleSmall);
        let mut cols = self.cols.borrow_mut();
        let widths = cols
            .columns
            .iter()
            .map(|c| {
                (styled_text_width(&c.title, &style)
                    + 2.0 * self.metrics.components().data_grid.cell_padding
                    + self.metrics.components().data_grid.arrow
                    + 8.0)
                    .max(96.0)
            })
            .collect();
        cols.auto_widths = widths;
    }

    /// Header row (one empty cell per column, with the current width).
    pub(super) fn header_row(&self) -> FlexContainer {
        let cols = self.cols.borrow();
        cols.line(CssValue::Dp(self.header_height), &mut |_, style| {
            Box::new(GridTextCell::new(String::new(), CellAlign::Start, style))
        })
    }

    /// Builds the header and the body again; the body keeps the scroll
    /// `offset` (exact, see `VirtualList::scroll_offset`).
    pub(super) fn rebuild(&mut self, offset: f64) {
        // The editor's holder goes with the old children.
        self.drop_edit();
        self.measure_columns();
        self.resolve_h_widths();
        self.sync_h_window(true);
        let header = self.header_row();
        let mut list = VirtualList::new(
            TreeGridRows {
                shared: self.shared.clone(),
                cols: self.cols.clone(),
            },
            match self.cols.borrow().variable {
                Some(_) => ItemExtent::Variable,
                None => ItemExtent::Fixed(self.row_height),
            },
        )
        .with_focusable(false)
        .with_roles(AccessibilityRole::TreeGrid, AccessibilityRole::Row);
        list.style.height = CssValue::Auto;
        list.style.flex_grow = 1.0;
        list.style.flex_shrink = 1.0;
        list.scroll_to_precise(offset);
        if let Some(wake) = &self.wake {
            list.set_wakeup_notifier(wake.clone());
        }
        self.content = vec![Box::new(header), Box::new(list)];
        // The paginator under the body, when asked for.
        if let Some(mut paginator) = self.make_paginator() {
            if let Some(wake) = &self.wake {
                paginator.set_wakeup_notifier(wake.clone());
            }
            self.content.push(Box::new(paginator));
            self.paginator_changes = 0;
            self.cols.borrow_mut().page = self.paginator().map(|p| p.pagination().visible_range());
        } else {
            self.cols.borrow_mut().page = None;
        }
    }

    pub(super) fn body(&self) -> Option<&VirtualList> {
        self.content.get(1)?.as_any().downcast_ref()
    }

    pub(super) fn body_mut(&mut self) -> Option<&mut VirtualList> {
        self.content.get_mut(1)?.as_any_mut().downcast_mut()
    }

    // ------------------------------------- horizontal scroll, height

    /// Opt-in horizontal scrolling (off by default). When on, the
    /// columns have resolved widths (flex splits what is left, never below
    /// the minimum), the content scrolls with Shift+wheel or the horizontal wheel, and only the
    /// window of visible columns (plus the overscan) is mounted.
    pub fn with_horizontal_scroll(mut self, on: bool) -> Self {
        self.cols.borrow_mut().h = on.then(HScroll::new);
        let offset = self.body().map_or(0.0, VirtualList::scroll_offset);
        self.rebuild(offset);
        self.focus_body();
        self
    }

    /// Horizontal scrolling is on.
    pub fn has_horizontal_scroll(&self) -> bool {
        self.cols.borrow().h.is_some()
    }

    /// Columns mounted beyond the viewport on each side (default
    /// [`COLUMN_OVERSCAN`]); only with horizontal scrolling.
    pub fn with_column_overscan(mut self, columns: usize) -> Self {
        if let Some(h) = self.cols.borrow_mut().h.as_mut() {
            h.overscan = columns;
        }
        if self.sync_h_window(true) {
            self.remount_h();
        }
        self
    }

    /// Horizontal offset in dp (0 without horizontal scrolling).
    pub fn scroll_x(&self) -> f32 {
        self.cols
            .borrow()
            .h
            .as_ref()
            .map_or(0.0, |h| h.offset.get())
    }

    /// Largest horizontal offset from the last layout.
    pub fn max_scroll_x(&self) -> f32 {
        self.cols.borrow().h.as_ref().map_or(0.0, |h| {
            (h.content_width() - self.header_rect.width).max(0.0)
        })
    }

    /// Scrolls the columns (clamped to the limits of the last layout). `false` without
    /// horizontal scrolling or without change.
    pub fn set_scroll_x(&mut self, x: f32) -> bool {
        let max = self.max_scroll_x();
        let x = if x.is_finite() {
            x.clamp(0.0, max)
        } else {
            0.0
        };
        {
            let cols = self.cols.borrow();
            let Some(h) = cols.h.as_ref() else {
                return false;
            };
            if (x - h.offset.get()).abs() < 0.01 {
                return false;
            }
            h.offset.set(x);
        }
        if self.sync_h_window(false) {
            self.remount_h();
        }
        self.compute_h_rects();
        self.retained.mark(Dirty::PAINT);
        true
    }

    /// Ids of the columns mounted now (diagnostics and tests).
    #[doc(hidden)]
    pub fn mounted_column_ids(&self) -> Vec<String> {
        let cols = self.cols.borrow();
        let range = cols
            .h
            .as_ref()
            .map_or(0..cols.columns.len(), HScroll::mounted);
        range
            .filter_map(|c| cols.columns.get(c).map(|col| col.id.clone()))
            .collect()
    }

    /// Row height (as in the data grid). `Variable` measures
    /// each mounted row starting from the estimate.
    pub fn with_row_height(mut self, height: RowHeight) -> Self {
        self.row_height_mode = Some(height);
        self.apply_row_height();
        let offset = self.body().map_or(0.0, VirtualList::scroll_offset);
        self.rebuild(offset);
        self.focus_body();
        self
    }

    /// Row height mode.
    pub fn row_height_mode(&self) -> RowHeight {
        self.row_height_mode
            .unwrap_or(RowHeight::Fixed(self.row_height))
    }

    /// As in the data grid, a touch window raises the rows to a
    /// touch target.
    pub(super) fn apply_row_height(&mut self) {
        let base = self.metrics.row_height(52.0, 20.0, 16.0);
        let floor = if self.touch {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        let (h, variable) = match self.row_height_mode {
            None => (base.max(floor), None),
            Some(RowHeight::Fixed(h)) => (finite_dp(h, base).max(floor), None),
            Some(RowHeight::Variable { estimate }) => {
                let e = finite_dp(estimate, base).max(floor);
                (e, Some(e))
            }
        };
        self.row_height = h;
        self.cols.borrow_mut().variable = variable;
    }

    /// Widths resolved by the header width of the last layout.
    pub(super) fn resolve_h_widths(&mut self) {
        let available = self.header_rect.width;
        let mut cols = self.cols.borrow_mut();
        if cols.h.is_none() {
            return;
        }
        let requests: Vec<(WidthRequest, f32, f32)> = cols
            .columns
            .iter()
            .enumerate()
            .map(|(c, col)| {
                let auto = cols.auto_widths.get(c).copied().unwrap_or(96.0);
                let request = match col.width {
                    ColumnWidth::Fixed(w) => WidthRequest::Exact(w),
                    ColumnWidth::Auto => WidthRequest::Exact(auto),
                    ColumnWidth::Flex(f) => WidthRequest::Flex(f),
                };
                (request, col.min_width, col.max_width)
            })
            .collect();
        let widths = resolve_widths(&requests, available);
        if let Some(h) = cols.h.as_mut() {
            h.widths = widths;
            let max = (h.content_width() - available).max(0.0);
            h.offset.set(h.offset.get().clamp(0.0, max));
        }
    }

    /// Recomputes the column window; `true` when the mounted ones changed.
    pub(super) fn sync_h_window(&mut self, force: bool) -> bool {
        let view = self.header_rect.width;
        let mut cols = self.cols.borrow_mut();
        let Some(h) = cols.h.as_mut() else {
            return false;
        };
        let scroll = h.offset.get();
        let (want, left, visible) = h.window(scroll, view);
        let cur = h.mounted();
        if want == cur {
            h.win = want;
            h.left = left;
            return false;
        }
        if !force {
            let covers = cur.start <= visible.start && visible.end <= cur.end;
            let half = h.widths.get(visible.start).map_or(0.0, |w| w * 0.5);
            if covers && (scroll - h.win_scroll).abs() < half {
                return false;
            }
        }
        h.win = want;
        h.left = left;
        h.win_scroll = scroll;
        true
    }

    /// Remounts header and rows for the current window.
    pub(super) fn remount_h(&mut self) {
        let header: Box<dyn Widget> = Box::new(self.header_row());
        if let Some(slot) = self.content.get_mut(0) {
            *slot = header;
        }
        self.invalidate_rows();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Rectangles of the columns by scroll (all, mounted or not).
    pub(super) fn compute_h_rects(&mut self) {
        let h = self.header_rect;
        let cols = self.cols.borrow();
        let Some(hs) = cols.h.as_ref() else {
            return;
        };
        let mut x = h.x - hs.offset.get();
        let rects = hs
            .widths
            .iter()
            .map(|w| {
                let r = LayoutRect::new(x, h.y, *w, h.height);
                x += w;
                r
            })
            .collect();
        drop(cols);
        self.col_rects = rects;
    }

    /// Brings column `c` into view (only with horizontal scrolling).
    pub(super) fn ensure_col_visible(&mut self, c: usize) {
        let (offset, width) = {
            let cols = self.cols.borrow();
            let Some(h) = cols.h.as_ref() else {
                return;
            };
            let offset: f32 = h.widths.iter().take(c).sum();
            (offset, h.widths.get(c).copied().unwrap_or(0.0))
        };
        let view = self.header_rect.width;
        if view <= 0.0 {
            return;
        }
        let x = self.scroll_x();
        if offset < x {
            self.set_scroll_x(offset);
        } else if offset + width > x + view {
            self.set_scroll_x(offset + width - view);
        }
    }
}

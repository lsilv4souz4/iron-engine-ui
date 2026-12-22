//! Accessibility and paint helpers.

use super::*;

/// The name a grid cell announces: its text, or the localized empty
/// marker when it has none (an empty or custom-drawn cell), so the screen
/// reader never lands on a nameless cell.
pub(crate) fn cell_name(text: String, strings: &UiStrings) -> String {
    if text.trim().is_empty() {
        strings.grid_empty_cell_marker.to_string()
    } else {
        text
    }
}

impl Md3DataGrid {
    // ------------------------------------------------------- acessibilidade

    pub(super) fn ensure_focus_ids(&mut self) {
        let visible = self.visible_rows();
        let focus = self.focus_row.checked_sub(1);
        let keys: Vec<u64> = visible
            .chain(focus)
            .filter_map(|v| self.row_key(v))
            .collect();
        // Cell ids only for mounted columns (pinned bands, the
        // middle window) and the focused one, as rows only keep ids on screen.
        let cols: Vec<usize> = {
            let data = self.data.borrow();
            (0..self.total_cols())
                .filter(|c| *c == self.focus_col || data.win_of(*c).is_some())
                .collect()
        };
        let cols: Vec<usize> = cols.into_iter().map(|c| self.col_key(c)).collect();
        // Only the rows on screen (and the focused one) keep ids; the
        // maps stay bounded however far the grid scrolls.
        if self.row_ids.len() > keys.len() || self.cell_ids.len() > keys.len() * cols.len() {
            self.row_ids.retain(|k, _| keys.contains(k));
            let id_cells = &mut self.id_cells;
            self.cell_ids.retain(|(k, c), id| {
                let keep = keys.contains(k) && cols.contains(c);
                if !keep {
                    id_cells.remove(id);
                }
                keep
            });
        }
        for key in keys {
            self.row_ids.entry(key).or_insert_with(WidgetId::next);
            for c in &cols {
                let id_cells = &mut self.id_cells;
                self.cell_ids.entry((key, *c)).or_insert_with(|| {
                    let id = WidgetId::next();
                    id_cells.insert(id, (key, *c));
                    id
                });
            }
        }
    }

    /// Rows of the page that appear in the body viewport.
    pub(super) fn visible_rows(&self) -> Range<usize> {
        let Some(list) = self.body() else {
            return 0..0;
        };
        let vp = list.viewport();
        let range = list.mounted_range();
        let first = range
            .clone()
            .find(|i| !list.item_rect(*i).intersect(vp).is_empty())
            .unwrap_or(range.start);
        let last = range
            .clone()
            .rev()
            .find(|i| !list.item_rect(*i).intersect(vp).is_empty())
            .map_or(first, |l| l + 1);
        first..last.max(first)
    }

    pub(super) fn cell_rect(&self, row: usize, col: usize) -> Option<LayoutRect> {
        let c = self.col_rects.get(col)?;
        if row == 0 {
            return Some(LayoutRect::new(
                c.x,
                self.header_rect.y,
                c.width,
                self.header_rect.height,
            ));
        }
        let list = self.body()?;
        let r = list.item_rect(row - 1);
        Some(LayoutRect::new(c.x, r.y, c.width, r.height))
    }

    /// Clip of the band of column `col` over `rect`.
    pub(super) fn clip_to_band(&self, col: usize, rect: LayoutRect) -> LayoutRect {
        let (x, w) = self.band_clip(col);
        rect.intersect(LayoutRect::new(x, rect.y, w.max(0.0), rect.height))
    }

    /// The part of the body viewport where column `col` shows (its
    /// pinned band, or the scrolled middle).
    fn band_viewport(&self, col: usize, vp: LayoutRect) -> LayoutRect {
        let (x, w) = self.band_clip(col);
        vp.intersect(LayoutRect::new(x, vp.y, w.max(0.0), vp.height))
    }

    pub(super) fn row_nodes(&self, view: usize, out: &mut Vec<AccessibleNode>) {
        let Some(list) = self.body() else {
            return;
        };
        let Some(key) = self.row_key(view) else {
            return;
        };
        let Some(row_id) = self.row_ids.get(&key) else {
            return;
        };
        let vp = list.viewport();
        let row_rect = list.item_rect(view);
        let page_start = self.page_range().start;
        let aria_row = page_start + view + 1;
        let selected = self.selected.contains(&key);
        let data = self.data.borrow();
        let mut row_node = AccessibleNode::new(*row_id, AccessibilityRole::Row, row_rect)
            .within(vp)
            .with_label(list.item_summary(view))
            .with_cell(aria_row, 0)
            .with_selected(selected);
        if let Some(g) = data.group_at(view) {
            row_node = row_node.with_level(g.level + 1).with_expanded(g.expanded);
        }
        out.push(row_node);
        let row = data.row_at(view).unwrap_or(usize::MAX);
        let first = data.grid_cols.iter().find_map(|gc| *gc);
        for col in 0..data.grid_cols.len() {
            let Some(id) = self.cell_ids.get(&(key, self.col_key(col))) else {
                continue;
            };
            let rect = self.cell_rect(view + 1, col).unwrap_or(row_rect);
            let mut node = AccessibleNode::new(*id, AccessibilityRole::GridCell, rect)
                .within(self.band_viewport(col, vp))
                .with_cell(aria_row, col)
                .with_selected(selected || self.in_range(view, col));
            // Boolean cell: toggle state (`toggled`), not text.
            if let (true, Some(dc)) = (
                row != usize::MAX,
                data.grid_cols.get(col).copied().flatten(),
            ) {
                if let Some(column) = data.columns.get(dc) {
                    if let CellValue::Bool(on) = data.provider.cell(row, &column.id) {
                        node = node.with_toggled(on);
                    }
                }
            }
            let edited = self.editing.as_ref().filter(|s| {
                Some(s.dc) == data.grid_cols.get(col).copied().flatten() && s.row == row
            });
            if let Some(error) = edited.and_then(|s| s.error.clone()) {
                node = node.with_invalid(true).with_description(Some(error));
            }
            node = match data.grid_cols.get(col).copied().flatten() {
                Some(dc) => node.with_label(cell_name(
                    data.view_cell_text(view, dc, Some(dc) == first),
                    self.strings,
                )),
                None => node
                    .with_label(self.strings.grid_select_row)
                    .with_toggled(AccessibleToggled::from(selected)),
            };
            out.push(node);
        }
    }

    pub(super) fn draw_checkbox(
        &self,
        cell: LayoutRect,
        clip: LayoutRect,
        state: AccessibleToggled,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let b = LayoutRect::new(
            cell.x + (cell.width - self.metrics.components().data_grid.check) * 0.5,
            cell.y + (cell.height - self.metrics.components().data_grid.check) * 0.5,
            self.metrics.components().data_grid.check,
            self.metrics.components().data_grid.check,
        );
        let on = state != AccessibleToggled::False;
        out.push(GpuPrimitiveInstance {
            bounds: b.to_array(),
            clip_bounds: clip.intersect(b).to_array(),
            corner_radii: [2.0; 4], // geometry: data-grid cell mark
            bg_color: if on {
                s.primary.to_linear_f32_rgba()
            } else {
                [0.0; 4]
            },
            border_color: if on {
                s.primary.to_linear_f32_rgba()
            } else {
                s.on_surface_variant.to_linear_f32_rgba()
            },
            notch_data: [0.0, 0.0, 2.0, 0.0],
            ..Default::default()
        });
        if state == AccessibleToggled::Mixed {
            let bar = LayoutRect::new(b.x + 4.0, b.y + 8.0, 10.0, 2.0);
            out.push(GpuPrimitiveInstance {
                bounds: bar.to_array(),
                clip_bounds: clip.intersect(bar).to_array(),
                bg_color: s.on_primary.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
    }

    /// Vertical dividers of the pinned bands (only when there is a pinned band).
    pub(super) fn band_dividers(&self) -> Vec<f32> {
        let data = self.data.borrow();
        let mut xs = Vec::new();
        let pinned_left = data
            .band_range(0)
            .any(|i| data.grid_cols.get(i).is_some_and(Option::is_some));
        if pinned_left && data.bands[1] > 0 {
            xs.push(self.mid_band.0);
        }
        if data.bands[2] > 0 {
            xs.push(self.mid_band.0 + self.mid_band.1);
        }
        xs
    }

    /// Forwards an event to an inner widget (menus, filters, popover).
    pub(super) fn forward(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let mut response = EventResponse::Ignored;
        for child in &mut self.content {
            response = child.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                break;
            }
        }
        response
    }

    /// Real widgets of the headers and the quick filter (menus, popover,
    /// fields), for the semantic tree.
    pub(super) fn visit_interactive<'a>(
        widget: &'a dyn Widget,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()> {
        let structural = widget.as_any().is::<FlexContainer>()
            || widget.as_any().is::<ScrollBand>()
            || widget.as_any().is::<GridTextCell>();
        if !structural {
            return visit(widget);
        }
        for child in widget.children() {
            Self::visit_interactive(child.as_ref(), visit)?;
        }
        std::ops::ControlFlow::Continue(())
    }
}

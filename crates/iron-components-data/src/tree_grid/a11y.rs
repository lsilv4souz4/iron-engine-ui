//! Accessibility of `Md3TreeGrid`: virtual ids and accessibility tree nodes.

use super::*;

impl Md3TreeGrid {
    /// Virtual ids of the mounted rows and of the focused one (the others are dropped).
    pub(super) fn ensure_ids(&mut self) {
        let range = self.mounted_rows();
        let (keys, cols): (Vec<u64>, usize) = {
            let s = self.shared.borrow();
            let focus = (!s.rows.is_empty()).then_some(s.focus);
            let keys = range
                .chain(focus)
                .filter_map(|i| s.rows.get(i).map(|r| s.provider.key(r.id)))
                .collect();
            (keys, self.total_cols())
        };
        self.row_ids.retain(|k, _| keys.contains(k));
        self.cell_ids.retain(|(k, _), _| keys.contains(k));
        for key in keys {
            self.row_ids.entry(key).or_insert_with(WidgetId::next);
            for c in 0..cols {
                self.cell_ids.entry((key, c)).or_insert_with(WidgetId::next);
            }
        }
    }

    pub(super) fn cell_rect(&self, index: Option<usize>, col: usize) -> Option<LayoutRect> {
        let c = self.col_rects.get(col)?;
        match index {
            None => Some(LayoutRect::new(
                c.x,
                self.header_rect.y,
                c.width,
                self.header_rect.height,
            )),
            Some(i) => {
                let r = self.row_rect(i)?;
                Some(LayoutRect::new(c.x, r.y, c.width, r.height))
            }
        }
    }

    pub(super) fn row_nodes(&self, index: usize, out: &mut Vec<AccessibleNode>) {
        let Some(list) = self.body() else {
            return;
        };
        // A focused row on another page has no node to show.
        let Some(at) = self.row_to_list(index) else {
            return;
        };
        let s = self.shared.borrow();
        let Some(row) = s.rows.get(index) else {
            return;
        };
        let key = s.provider.key(row.id);
        let Some(row_id) = self.row_ids.get(&key) else {
            return;
        };
        let vp = list.viewport();
        let rect = list.item_rect(at);
        let aria_row = index + 2;
        let selected = s.selected.contains(&row.id);
        let disabled = s.provider.is_disabled(row.id);
        let focused_row = s.focused && !self.on_header && s.focus == index;
        let mut node = AccessibleNode::new(*row_id, AccessibilityRole::Row, rect)
            .within(vp)
            .with_label(list.item_summary(at))
            .with_cell(aria_row, 0)
            .with_level(row.level)
            .with_position(row.pos, row.size)
            .with_disabled(disabled)
            .with_focusable(self.row_nav && !disabled)
            .with_focused(self.row_nav && focused_row);
        if row.branch {
            node = node.with_expanded(s.expanded.contains(&row.id));
        }
        if row.loading {
            node = node.with_busy(true);
        }
        if s.selection != TreeSelection::None {
            node = node.with_selected(selected);
        }
        out.push(node);
        let cols = self.cols.borrow();
        for c in 0..cols.columns.len() {
            let Some(id) = self.cell_ids.get(&(key, c)) else {
                continue;
            };
            let cell = self.cell_rect(Some(index), c).unwrap_or(rect);
            let mut node = AccessibleNode::new(*id, AccessibilityRole::GridCell, cell)
                .within(vp)
                .with_cell(aria_row, c)
                .with_label(crate::data_grid::accessibility::cell_name(
                    cols.text(&s, row.id, c),
                    UiStrings::of(cols.locale),
                ))
                .with_focusable(!self.row_nav && !disabled)
                .with_focused(!self.row_nav && focused_row && self.focus_col == c);
            if c == cols.tree && s.checkboxes {
                node = node.with_toggled(match s.check_state(row.id) {
                    CheckState::Checked => AccessibleToggled::True,
                    CheckState::Unchecked => AccessibleToggled::False,
                    CheckState::Indeterminate => AccessibleToggled::Mixed,
                });
            }
            out.push(node);
        }
    }

    pub(super) fn sort_of(&self, c: usize) -> Option<SortDirection> {
        self.sort.filter(|(col, _)| *col == c).map(|(_, d)| d)
    }
}

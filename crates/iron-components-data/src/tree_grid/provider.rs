//! Provider for the tree grid body rows (`TreeGridRows`).

use super::*;

/// Body rows: the tree cell plus the text cells.
pub(super) struct TreeGridRows {
    pub(super) shared: Rc<RefCell<TreeShared>>,
    pub(super) cols: Rc<RefCell<GridCols>>,
}

impl VirtualItemProvider for TreeGridRows {
    fn len(&self) -> usize {
        let total = self.shared.borrow().rows.len();
        self.cols.borrow().page_len(total)
    }
    fn estimate_height(&self, _index: usize) -> f32 {
        self.cols.borrow().variable.unwrap_or(52.0)
    }
    fn key(&self, index: usize) -> u64 {
        let s = self.shared.borrow();
        let index = self.cols.borrow().page_start() + index;
        s.rows
            .get(index)
            .map(|r| s.provider.key(r.id))
            .unwrap_or(u64::MAX - index as u64)
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let s = self.shared.borrow();
        let cols = self.cols.borrow();
        let index = cols.page_start() + index;
        let Some(node) = s.rows.get(index).map(|r| r.id) else {
            let mut line = FlexContainer::row();
            line.style.width = CssValue::Percent(100.0);
            line.style.height = CssValue::Percent(100.0);
            return Box::new(line);
        };
        let shared = self.shared.clone();
        let mut line = cols.line(CssValue::Percent(100.0), &mut |c, style| {
            if c == cols.tree {
                Box::new(TreeRowWidget::grid_cell(node, shared.clone(), style))
            } else if cols.editing == Some((node, c)) {
                // The editor floats over this cell.
                Box::new(GridTextCell::new(String::new(), CellAlign::Start, style))
            } else if let Some(build) = cols.columns.get(c).and_then(|col| col.cell.as_ref()) {
                // `Column::with_cell` in the treegrid receives the
                // node id (the row index changes with every expansion).
                let mut cell = FlexContainer::new(style)
                    .with_child_box(build(usize::try_from(node).unwrap_or(usize::MAX)));
                cell.style.padding_left =
                    CssValue::Dp(s.metrics.components().data_grid.cell_padding);
                cell.style.padding_right =
                    CssValue::Dp(s.metrics.components().data_grid.cell_padding);
                cell.style.justify_content = Some(match cols.align(&s, node, c) {
                    CellAlign::Start => iron_engine_core::layout::JustifyContent::FlexStart,
                    CellAlign::Center => iron_engine_core::layout::JustifyContent::Center,
                    CellAlign::End => iron_engine_core::layout::JustifyContent::FlexEnd,
                });
                Box::new(cell)
            } else {
                Box::new(GridTextCell::new(
                    cols.text(&s, node, c),
                    cols.align(&s, node, c),
                    style,
                ))
            }
        });
        // Variable height grows the line from the estimate.
        if let Some(estimate) = cols.variable {
            line.style.height = CssValue::Auto;
            line.style.min_height = CssValue::Dp(estimate);
        }
        Box::new(line)
    }
    fn accessibility_summary(&self, index: usize) -> String {
        let s = self.shared.borrow();
        let cols = self.cols.borrow();
        let index = cols.page_start() + index;
        let Some(node) = s.rows.get(index).map(|r| r.id) else {
            return String::new();
        };
        (0..cols.columns.len())
            .map(|c| cols.text(&s, node, c))
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn is_disabled(&self, index: usize) -> bool {
        let s = self.shared.borrow();
        let index = self.cols.borrow().page_start() + index;
        s.rows
            .get(index)
            .is_some_and(|r| s.provider.is_disabled(r.id))
    }
}

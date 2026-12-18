//! Columns, tree column and locale shared by the rows and the grid (`GridCols`).

use super::*;

/// Columns, tree column and locale, shared by the rows and the grid.
pub(super) struct GridCols {
    pub(super) columns: Vec<Column>,
    pub(super) tree: usize,
    pub(super) auto_widths: Vec<f32>,
    pub(super) locale: Locale,
    pub(super) calendar: CalendarLocale,
    /// Opt-in horizontal scrolling (`None` = flex columns, as before).
    pub(super) h: Option<HScroll>,
    /// Variable height (estimate) or `None` (fixed).
    pub(super) variable: Option<f32>,
    /// The page of visible rows the body shows (`None`: all of them).
    pub(super) page: Option<Range<usize>>,
    /// The cell under the open editor (node, column): drawn empty.
    pub(super) editing: Option<(NodeId, usize)>,
}

impl GridCols {
    /// First visible row on the page (0 without pagination).
    pub(super) fn page_start(&self) -> usize {
        self.page.as_ref().map_or(0, |p| p.start)
    }

    /// Rows the body lists, given `total` visible rows.
    pub(super) fn page_len(&self, total: usize) -> usize {
        match &self.page {
            None => total,
            Some(p) => p.end.min(total).saturating_sub(p.start),
        }
    }

    pub(super) fn style(&self, c: usize) -> FlexDivStyle {
        column_style(
            self.columns.get(c).map(|col| col.width),
            self.auto_widths.get(c).copied().unwrap_or(96.0),
        )
    }

    /// A row (header or body). With horizontal scrolling, the window cells
    /// sit in a [`ScrollBand`] with the total content width.
    pub(super) fn line(
        &self,
        height: CssValue,
        make: &mut dyn FnMut(usize, FlexDivStyle) -> Box<dyn Widget>,
    ) -> FlexContainer {
        let mut line = FlexContainer::row();
        line.style.width = CssValue::Percent(100.0);
        line.style.height = height;
        line.style.flex_shrink = 0.0;
        match &self.h {
            None => {
                for c in 0..self.columns.len() {
                    line.add_child_box(make(c, self.style(c)));
                }
            }
            Some(h) => {
                let mut inner = FlexContainer::row();
                inner.style.width = CssValue::Dp(h.content_width());
                inner.style.height = CssValue::Percent(100.0);
                inner.style.flex_shrink = 0.0;
                if h.left > 0.0 {
                    inner.style.padding_left = CssValue::Dp(h.left);
                }
                for c in h.mounted() {
                    let w = h.widths.get(c).copied().unwrap_or(96.0);
                    inner.add_child_box(make(c, fixed_cell_style(w)));
                }
                line.add_child(ScrollBand::new(inner, h.offset.clone()));
            }
        }
        line
    }

    pub(super) fn text(&self, shared: &TreeShared, node: NodeId, c: usize) -> String {
        let Some(column) = self.columns.get(c) else {
            return String::new();
        };
        if c == self.tree {
            return shared.provider.label(node);
        }
        format_cell(
            column,
            &shared.provider.cell(node, &column.id),
            self.locale,
            &self.calendar,
        )
    }

    pub(super) fn align(&self, shared: &TreeShared, node: NodeId, c: usize) -> CellAlign {
        let Some(column) = self.columns.get(c) else {
            return CellAlign::Start;
        };
        column.align.unwrap_or_else(|| {
            let numeric = c != self.tree
                && matches!(
                    shared.provider.cell(node, &column.id),
                    CellValue::Number(_) | CellValue::Integer(_)
                );
            if numeric {
                CellAlign::End
            } else {
                CellAlign::Start
            }
        })
    }
}

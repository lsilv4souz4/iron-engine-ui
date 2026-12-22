//! Cell and row widgets: [`ScrollBand`], [`GridTextCell`], `BodyRows`.

use super::*;

/// Middle band of a row: clips the children and shifts them by the shared
/// horizontal scroll (paint only; the layout does not change).
#[derive(Debug)]
pub(crate) struct ScrollBand {
    pub(super) id: WidgetId,
    pub(super) style: FlexDivStyle,
    pub(super) children: Vec<Box<dyn Widget>>,
    pub(super) offset: Rc<Cell<f32>>,
    /// The offset is paint-only, so the layout is retained.
    pub(super) retained: RetainedContainer,
}

impl ScrollBand {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(crate) fn new(inner: FlexContainer, offset: Rc<Cell<f32>>) -> Self {
        let mut style = FlexDivStyle::row();
        style.width = CssValue::Dp(0.0);
        style.min_width = CssValue::Dp(0.0);
        style.height = CssValue::Percent(100.0);
        style.flex_grow = 1.0;
        style.flex_shrink = 1.0;
        Self {
            id: WidgetId::next(),
            style,
            children: vec![Box::new(inner)],
            offset,
            retained: RetainedContainer::new(),
        }
    }
}

impl Widget for ScrollBand {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        (-self.offset.get(), 0.0)
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &self.style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let children: Vec<iron_engine_core::layout::NodeId> = self
            .children
            .iter_mut()
            .map(|c| c.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &children);
        self.retained
            .record(engine, start, node, ctx, &self.style, key)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

pub(super) fn checkbox_style(data: &GridData) -> FlexDivStyle {
    let mut s = FlexDivStyle::row();
    s.width = CssValue::Dp(data.col_width(None));
    s.height = CssValue::Percent(100.0);
    s.flex_shrink = 0.0;
    s
}

/// Text of a cell (or the empty space of a column). Not a click
/// target: the grid decides the cell by position.
#[derive(Debug)]
pub struct GridTextCell {
    pub(super) id: WidgetId,
    pub(super) text: String,
    pub(super) align: CellAlign,
    pub(super) style: FlexDivStyle,
    pub(super) metrics: UiMetrics,
    /// Indent and chevron (expanded?) of a group row.
    pub(super) indent: f32,
    pub(super) chevron: Option<bool>,
    /// Immutable after mount (only the width is restyled, and
    /// marked), so rows of text cells settle clean.
    pub(super) retained: Retained,
}

impl GridTextCell {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(crate) fn new(text: String, align: CellAlign, style: FlexDivStyle) -> Self {
        Self {
            id: WidgetId::next(),
            text,
            align,
            style,
            metrics: UiMetrics::default(),
            indent: 0.0,
            chevron: None,
            retained: Retained::new(),
        }
    }

    with_id_builder!();
    pub(super) fn with_group(mut self, indent: f32, expanded: bool) -> Self {
        self.indent = indent;
        self.chevron = Some(expanded);
        self
    }
    /// Text of the cell.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Widget for GridTextCell {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // `recall` also compares `ctx`, so the metrics read below are current.
        if let Some(node) = self.retained.recall(engine, ctx, &self.style, 0) {
            return node;
        }
        self.metrics = ctx.ui_metrics;
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained
            .record(engine, start, node, ctx, &self.style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.text.is_empty() {
            return;
        }
        let style = self.metrics.type_style(TypeRole::BodyMedium);
        let mut inner = LayoutRect::new(
            rect.x + self.metrics.components().data_grid.cell_padding,
            rect.y,
            (rect.width - 2.0 * self.metrics.components().data_grid.cell_padding).max(0.0),
            rect.height,
        );
        if let Some(expanded) = self.chevron {
            let x = inner.x + self.indent;
            let path = if expanded {
                CHEVRON_DOWN_PATH
            } else {
                CHEVRON_RIGHT_PATH
            };
            out.push(TextDrawCommand::vector_path(
                path,
                x,
                rect.y + (rect.height - self.metrics.components().data_grid.chevron) * 0.5,
                self.metrics.components().data_grid.chevron as u32,
                theme.scheme().on_surface_variant.to_linear_f32_rgba(),
                clip.intersect(inner).to_array(),
            ));
            let shift = self.indent + self.metrics.components().data_grid.chevron + 4.0;
            inner = LayoutRect::new(
                inner.x + shift,
                inner.y,
                (inner.width - shift).max(0.0),
                inner.height,
            );
        }
        let x = match self.align {
            CellAlign::Start => inner.x,
            CellAlign::Center => {
                inner.x + ((inner.width - styled_text_width(&self.text, &style)) * 0.5).max(0.0)
            }
            CellAlign::End => {
                inner.x + (inner.width - styled_text_width(&self.text, &style)).max(0.0)
            }
        };
        out.push(styled_label_command(
            &self.text,
            x,
            rect,
            &style,
            theme.scheme().on_surface,
            clip.intersect(inner),
        ));
    }
}

/// Body rows for the `VirtualList`.
pub(super) struct BodyRows {
    pub(super) data: Rc<RefCell<GridData>>,
}

impl VirtualItemProvider for BodyRows {
    fn len(&self) -> usize {
        self.data.borrow().page.len()
    }
    /// Hint from the provider or an estimate (only in variable height).
    fn estimate_height(&self, index: usize) -> f32 {
        let data = self.data.borrow();
        let estimate = data.variable_rows.unwrap_or(52.0);
        data.row_at(index)
            .and_then(|r| data.provider.row_height_hint(r))
            .map_or(estimate, |h| finite_dp(h, estimate))
    }
    /// The same, borrowing the data once per block.
    fn estimate_heights(&self, start: usize, out: &mut [f32]) {
        let data = self.data.borrow();
        let estimate = data.variable_rows.unwrap_or(52.0);
        for (k, h) in out.iter_mut().enumerate() {
            *h = data
                .row_at(start + k)
                .and_then(|r| data.provider.row_height_hint(r))
                .map_or(estimate, |h| finite_dp(h, estimate));
        }
    }
    fn key(&self, index: usize) -> u64 {
        let data = self.data.borrow();
        if let Some(g) = data.group_at(index) {
            return g.key();
        }
        data.row_at(index)
            .map_or(index as u64, |r| data.provider.key(r))
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let data = self.data.borrow();
        if let Some(g) = data.group_at(index).cloned() {
            let first = data.grid_cols.iter().find_map(|gc| *gc);
            let line = data.banded(CssValue::Percent(100.0), &mut |data, gc| {
                let Some(c) = gc else {
                    return Box::new(GridTextCell::new(
                        String::new(),
                        CellAlign::Start,
                        checkbox_style(data),
                    ));
                };
                let style = fixed_cell_style(data.col_width(gc));
                let is_first = Some(c) == first;
                let text = data.view_cell_text(index, c, is_first);
                let cell = GridTextCell::new(text, data.align(c, None), style);
                Box::new(if is_first {
                    let mut cell =
                        cell.with_group(g.level as f32 * data.grid_m.group_indent, g.expanded);
                    cell.align = CellAlign::Start;
                    cell
                } else {
                    cell
                })
            });
            return Box::new(data.size_body_line(line, index));
        }
        let Some(row) = data.row_at(index) else {
            let mut line = FlexContainer::row();
            line.style.width = CssValue::Percent(100.0);
            line.style.height = CssValue::Percent(100.0);
            return Box::new(line);
        };
        let line = data.banded(CssValue::Percent(100.0), &mut |data, gc| match gc {
            None => Box::new(GridTextCell::new(
                String::new(),
                CellAlign::Start,
                checkbox_style(data),
            )),
            Some(c) => {
                let style = fixed_cell_style(data.col_width(gc));
                let Some(column) = data.columns.get(c) else {
                    return Box::new(GridTextCell::new(String::new(), CellAlign::Start, style));
                };
                match &column.cell {
                    Some(build) => {
                        let mut cell = FlexContainer::new(style).with_child_box(build(row));
                        cell.style.padding_left = CssValue::Dp(data.grid_m.cell_padding);
                        cell.style.padding_right = CssValue::Dp(data.grid_m.cell_padding);
                        cell.style.justify_content = Some(match data.align(c, Some(row)) {
                            CellAlign::Start => iron_engine_core::layout::JustifyContent::FlexStart,
                            CellAlign::Center => iron_engine_core::layout::JustifyContent::Center,
                            CellAlign::End => iron_engine_core::layout::JustifyContent::FlexEnd,
                        });
                        Box::new(cell)
                    }
                    None if data.editing_cell == Some((row, c)) => {
                        Box::new(GridTextCell::new(String::new(), CellAlign::Start, style))
                    }
                    None => Box::new(GridTextCell::new(
                        data.cell_text(row, c),
                        data.align(c, Some(row)),
                        style,
                    )),
                }
            }
        });
        Box::new(data.size_body_line(line, index))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        let data = self.data.borrow();
        let first = data.grid_cols.iter().find_map(|gc| *gc);
        data.grid_cols
            .iter()
            .filter_map(|gc| gc.map(|c| data.view_cell_text(index, c, Some(c) == first)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

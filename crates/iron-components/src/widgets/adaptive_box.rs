//! Responsive row/column composition using the actual allocated width.
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::{
    core::{
        dirty::{Dirty, DirtyFlags, RetainedContainer},
        widget::{FlexContainer, WidgetId},
        ThemeManager, Widget,
    },
    css::{flexbox::FlexDivStyle, values::CssContext},
    layout::{LayoutEngine, LayoutRect},
    scene::instance::GpuPrimitiveInstance,
};
#[derive(Debug)]
/// Box that stacks its children in a column when the width falls below the breakpoint.
pub struct AdaptiveBox {
    /// Flex style of the box.
    pub style: FlexDivStyle,
    /// Width, in dp, below which the children are stacked.
    pub breakpoint: f32,
    inner: FlexContainer,
    width: Option<f32>,
    dirty: bool,
    /// Retained layout of the container. The direction (stacked or not) is part of the
    /// style compared by `recall`, so the width needs no mark.
    retained: RetainedContainer,
}
impl AdaptiveBox {
    /// Creates the box with the given breakpoint.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(breakpoint: f32) -> Self {
        Self {
            style: FlexDivStyle::row()
                .with_width(iron_engine_core::css::values::CssValue::Percent(100.0)),
            breakpoint,
            inner: FlexContainer::row(),
            width: None,
            dirty: false,
            retained: RetainedContainer::new(),
        }
    }
    /// Adds a child to the box (builder).
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.inner.add_child(child);
        self
    }
    /// Adds a child to the box.
    pub fn add_child(&mut self, child: impl Widget + 'static) {
        self.inner.add_child(child);
        self.retained.mark(Dirty::LAYOUT);
    }
    /// Whether the children are stacked in the current layout.
    pub fn is_stacked(&self) -> bool {
        self.width.is_some_and(|width| width < self.breakpoint)
    }
}
impl Widget for AdaptiveBox {
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let before = self.is_stacked();
        self.width = boxes.get(&self.id()).map(|r| r.width);
        self.dirty = false;
        let child = self.inner.prepare_layout(boxes);
        if before != self.is_stacked() {
            self.retained.mark(Dirty::LAYOUT);
        }
        before != self.is_stacked() || child
    }
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.inner.children())
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(self.inner.children())
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        self.inner.style = self.style.clone();
        self.inner.style.direction = if self.is_stacked() {
            iron_engine_core::layout::FlexDirection::Column
        } else {
            iron_engine_core::layout::FlexDirection::Row
        };
        let style = self.inner.style.clone();
        let key = RetainedContainer::children_key(self.inner.children());
        if self.retained.clean(self.inner.children()) {
            if let Some(node) = self.retained.recall(e, c, &style, key) {
                return node;
            }
        }
        let start = e.slot_cursor();
        let node = self.inner.laid_out(e, c);
        self.retained.record(e, start, node, c, &style, key)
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
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        let before = self.is_stacked();
        self.width = boxes.get(&self.id()).map(|r| r.width);
        self.dirty |= before != self.is_stacked();
        if self.dirty {
            self.retained.mark(Dirty::LAYOUT);
        }
        self.inner.update_layout_boxes(boxes);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let changed = std::mem::take(&mut self.dirty);
        let child = iron_engine_core::core::widget::tick_child(&mut self.inner, dt);
        changed || child
    }
}

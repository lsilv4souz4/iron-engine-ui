//! [`GridContainer`], the CSS Grid twin of
//! [`FlexContainer`](crate::core::widget::FlexContainer), on the same
//! retained-layout contract (clean subtree keeps its nodes, zero work idle).

use crate::layout::NodeId;

use crate::core::dirty::{Dirty, DirtyFlags, LayoutMemo};
use crate::core::theme::ThemeManager;
use crate::core::widget::{tick_child, EventResponse, Widget, WidgetId};
use crate::css::grid::{GridItem, GridStyle};
use crate::css::values::CssContext;
use crate::js::events::DomEvent;
use crate::layout::engine::{LayoutEngine, LayoutRect};
use crate::scene::instance::GpuPrimitiveInstance;

/// Layout container with `display: grid`. Paints nothing itself.
///
/// ```
/// use iron_engine_core::core::GridContainer;
/// use iron_engine_core::css::{GridItem, GridStyle};
/// # use iron_engine_core::core::FlexContainer;
/// let grid = GridContainer::new(GridStyle::auto_fill(160.0).with_gap(12.0))
///     .with_child(FlexContainer::col())
///     .with_placed_child(FlexContainer::col(), GridItem::new().column_span(2));
/// # let _ = grid;
/// ```
#[derive(Debug)]
pub struct GridContainer {
    id: WidgetId,
    style: GridStyle,
    children: Vec<Box<dyn Widget>>,
    placements: Vec<Option<GridItem>>,
    child_node_ids: Vec<NodeId>,
    child_slots: crate::core::widget::child_slots::ChildSlots,
    flags: DirtyFlags,
    memo: Option<LayoutMemo>,
    /// Grid style of the memo (the memo itself keys only the box style).
    memo_grid: Option<GridStyle>,
    clean_record: crate::core::dirty::SubtreeRecord,
    idle_record: crate::core::dirty::SubtreeRecord,
    place_record: crate::core::dirty::SubtreeRecord,
}

impl GridContainer {
    /// Grid container with the given style and no children.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(style: GridStyle) -> Self {
        Self {
            id: WidgetId::next(),
            style,
            children: Vec::new(),
            placements: Vec::new(),
            child_node_ids: Vec::new(),
            child_slots: Default::default(),
            flags: DirtyFlags::new(),
            memo: None,
            memo_grid: None,
            clean_record: crate::core::dirty::SubtreeRecord::new(),
            idle_record: crate::core::dirty::SubtreeRecord::new(),
            place_record: crate::core::dirty::SubtreeRecord::new(),
        }
    }

    /// Current style.
    pub fn style(&self) -> &GridStyle {
        &self.style
    }

    /// Replaces the style (marks the layout dirty when it changed).
    pub fn set_style(&mut self, style: GridStyle) {
        if self.style != style {
            self.style = style;
            self.flags.mark(Dirty::LAYOUT);
        }
    }

    /// Adds an auto-placed child.
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self.placements.push(None);
        self
    }

    /// Adds an already boxed auto-placed child.
    pub fn with_child_box(mut self, child: Box<dyn Widget>) -> Self {
        self.children.push(child);
        self.placements.push(None);
        self
    }

    /// Adds a child with an explicit placement (`grid-column`/`grid-row`).
    pub fn with_placed_child(mut self, child: impl Widget + 'static, item: GridItem) -> Self {
        self.children.push(Box::new(child));
        self.placements.push(Some(item));
        self
    }

    /// Adds a child after mounting (marks the layout dirty).
    pub fn add_child(&mut self, child: Box<dyn Widget>, item: Option<GridItem>) {
        self.children.push(child);
        self.placements.push(item);
        self.flags.mark(Dirty::LAYOUT);
    }

    /// Changes the placement of child `index` (marks the layout dirty).
    pub fn set_placement(&mut self, index: usize, item: Option<GridItem>) {
        if let Some(slot) = self.placements.get_mut(index) {
            if *slot != item {
                *slot = item;
                self.flags.mark(Dirty::LAYOUT);
            }
        }
    }

    fn children_signature(&self) -> u64 {
        crate::core::dirty::RetainedContainer::children_key(&self.children)
    }
}

impl Widget for GridContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(&self.flags)
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        if self.flags.is_dirty(Dirty::LAYOUT) {
            return false;
        }
        self.clean_record.holds(
            &self.children,
            self.children_signature(),
            "clean",
            |child| child.retained_layout() && child.layout_clean(),
        )
    }

    fn ignores_position(&self) -> bool {
        self.place_record.holds(
            &self.children,
            self.children_signature(),
            "position",
            |child| child.ignores_position(),
        )
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn paint_subtree_cacheable(&self) -> bool {
        true
    }

    fn tick_idle(&self) -> bool {
        if self.flags.needs_tick() {
            return false;
        }
        // The record is keyed by the mark counter, which every mark, every
        // global invalidation and every wake advance, so a `true` here
        // cannot outlive a change (debug builds check it).
        self.idle_record
            .holds(&self.children, self.children_signature(), "idle", |child| {
                child.dirty_flags().is_some() && child.tick_idle()
            })
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        if !active {
            self.flags.settle_tick();
        }
        active
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let key = self.children_signature();
        if self.layout_clean() && self.memo_grid.as_ref() == Some(&self.style) {
            if let Some(node) = LayoutMemo::recall(&self.memo, engine, ctx, &self.style.base, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_slots.lay_out(
            &mut self.children,
            &mut self.child_node_ids,
            false,
            engine,
            ctx,
        );
        for (index, &node) in self.child_node_ids.iter().enumerate() {
            // A child's placement lives in its own node's style.
            if let Some(item) = self.placements.get(index).copied().flatten() {
                if let Some(mut style) = engine.node_style(node) {
                    item.apply(&mut style);
                    let _ = engine.set_style(node, style);
                }
            }
        }
        let node = engine.create_grid_node(&self.style, ctx);
        let _ = engine.set_children(node, &self.child_node_ids);
        self.memo = Some(LayoutMemo::record(
            engine,
            start,
            node,
            ctx,
            &self.style.base,
            key,
        ));
        self.memo_grid = Some(self.style.clone());
        self.flags.clear(Dirty::LAYOUT);
        node
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let _ = (rect, clip, theme, instances);
    }

    fn handle_event(&mut self, _event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        for child in &self.children {
            if visit(child.as_ref()).is_break() {
                return;
            }
        }
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

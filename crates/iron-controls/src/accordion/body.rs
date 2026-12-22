//! Body of an accordion section (`ExpansionBody`).

use super::*;

/// Body of an expandable section: padding around the caller's content and,
/// when the section toggles, a group named by the title (the `controls`
/// target of the header).
#[derive(Debug)]
pub(crate) struct ExpansionBody {
    pub(super) id: WidgetId,
    pub(super) label: String,
    pub(super) region: bool,
    pub(super) padding: [f32; 4],
    pub(super) children: Vec<Box<dyn Widget>>,
    pub(super) child_nodes: Vec<NodeId>,
    pub(super) retained: RetainedContainer,
}

impl Widget for ExpansionBody {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let [top, right, bottom, left] = self.padding;
        let mut style = FlexDivStyle::col().with_padding(top, right, bottom, left);
        style.flex_shrink = 0.0;
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            let node = child.laid_out(engine, ctx);
            self.child_nodes.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.region.then(|| {
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.label.clone())
        })
    }
}

// ------------------------------------------------------------------ section

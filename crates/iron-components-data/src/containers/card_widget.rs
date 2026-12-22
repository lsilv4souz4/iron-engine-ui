//! Widget implementation of `Md3Card`.

use super::*;

impl Widget for Md3Card {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(&self.children) && self.fade.is_idle(|| self.interaction_state())
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let state = self.interaction_state();
        let fading = self.fade.tick(|| state, dt);
        iron_engine_core::core::dirty::tick_children(&mut self.children, dt) | fading
    }
    fn paint_subtree_cacheable(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let state = self.interaction_state();
        if self
            .fade
            .sync(self.style_slot(), &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT);
        }
        // A clean subtree (no mark, every descendant retained) keeps its nodes.
        let style = self.layout_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }

        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());

        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let resolved = self.resolved(theme, rect.height);
        let instance =
            iron_controls::widget_kit::style::paint_surface(theme, &resolved, rect, clip, 1.0);
        match &self.box_style {
            Some(style) => style.paint(instance, instances),
            None => instances.push(instance),
        }
    }

    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.box_style.as_ref().and_then(|s| s.group_effects())
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.tracks_hover() {
            return EventResponse::Ignored;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        let response = match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let prev = self.is_hovered;
                self.is_hovered = inside;
                if prev != self.is_hovered {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.is_hovered {
                    self.is_hovered = false;
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            _ => EventResponse::Ignored,
        };
        // The state style fades in `tick`: the mark has the containers above
        // visit the card again.
        if response != EventResponse::Ignored && self.fade.is_styled() {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

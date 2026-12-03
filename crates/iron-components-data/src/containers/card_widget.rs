//! Widget implementation of `Md3Card`.

use super::*;

impl Widget for Md3Card {
    iron_engine_core::retained_container!(retained, children);
    fn paint_subtree_cacheable(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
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
            let child_node = child.layout(engine, ctx);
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
        let s = theme.scheme();
        let elev = self.resolve_elevation();
        let bg_color = self.container_color(theme);
        let border_color = if self.variant == CardVariant::Outlined {
            s.outline_variant
        } else {
            Argb::TRANSPARENT
        };

        let instance = GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: self.corner_radii.to_array(),
            bg_color: bg_color.to_linear_f32_rgba(),
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: border_color.to_linear_f32_rgba(),
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            notch_data: [
                0.0,
                0.0,
                if self.variant == CardVariant::Outlined {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            ..Default::default()
        }
        .with_elevation(elev);
        match &self.box_style {
            Some(style) => style.paint(instance, instances),
            None => instances.push(instance),
        }
    }

    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.box_style.as_ref().and_then(|s| s.group_effects())
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.hover_lift {
            return EventResponse::Ignored;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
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
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

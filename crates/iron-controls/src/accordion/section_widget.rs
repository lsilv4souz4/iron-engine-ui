//! Widget implementation of `ExpansionSection`.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Widget for ExpansionSection {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(self.visible())
    }

    fn tick_idle(&self) -> bool {
        self.retained.idle(self.visible())
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.height.set_motion(&ctx.motion);
        self.chevron.set_motion(&ctx.motion);
        self.sync_props();
        let header = self.look.header_height(&ctx.ui_metrics, self.two_line);
        let visible = self.body_visible();
        self.natural = !visible || !self.height.is_active() || !self.measured;
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        if !self.natural {
            let h = header + self.body_height();
            style.height = CssValue::Dp(h);
            style.min_height = CssValue::Dp(h);
            style.max_height = CssValue::Dp(h);
        }
        let key = RetainedContainer::children_key(self.visible());
        if self.retained.clean(self.visible()) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        let count = self.visible_len();
        for child in self.children.get_mut(..count).unwrap_or_default() {
            let node = child.laid_out(engine, ctx);
            self.child_nodes.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        let count = self.visible_len();
        for child in self.children.get_mut(..count).unwrap_or_default() {
            again |= child.prepare_layout(boxes);
        }
        if count > 1 && self.natural {
            if let Some(body) = boxes.get(&self.body_id) {
                let first = !self.measured;
                self.content_height = body.height.max(0.0);
                self.measured = true;
                if first && self.height.is_active() {
                    // Measured at the natural size: lay out again clamped.
                    self.retained.mark(Dirty::LAYOUT);
                    again = true;
                }
            }
        }
        again
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(surface) = self.surface(rect, clip, theme) {
            out.push(surface);
        }
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.visible()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        let count = self.visible_len();
        self.children.get_mut(..count).unwrap_or_default()
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        let Some(action) = self.header_mut().and_then(|h| h.pending.take()) else {
            return;
        };
        match action {
            HeaderAction::Toggle if !self.grouped => self.user_toggle(),
            _ if self.grouped => self.pending = Some(action),
            _ => {}
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.expanded_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.height.set_reduced_motion(reduced);
        self.chevron.set_reduced_motion(reduced);
        self.sync_header();
        self.retained.mark(Dirty::LAYOUT);
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let changed = self.sync_props();
        let (was_moving, was_turning) = (self.height.is_active(), self.chevron.is_active());
        self.height.tick(dt);
        self.chevron.tick(dt);
        if was_moving {
            // The height changed (or settled): lay out again.
            self.retained.mark(Dirty::LAYOUT);
        }
        if was_moving || was_turning {
            self.sync_header();
        }
        // The settling frame still reports activity, so the final layout
        // (natural height, or the body removed) is drawn.
        let mut active = changed || was_moving || was_turning;
        let count = self.visible_len();
        for child in self.children.get_mut(..count).unwrap_or_default() {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        match self.look {
            ExpansionLook::ListItem | ExpansionLook::Disclosure => None,
            ExpansionLook::Panel | ExpansionLook::Fieldset | ExpansionLook::Card => Some(
                AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                    .with_label(self.title.clone())
                    .with_disabled(self.disabled),
            ),
        }
    }
}

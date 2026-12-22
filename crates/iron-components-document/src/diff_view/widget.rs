//! The `Widget` implementation of `Md3DiffView`.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;
use iron_controls::widget_kit::menu_nodes::{link_trigger, MenuNodes as _};
use iron_engine_core::layout::engine::LayoutBoxes;

impl Widget for Md3DiffView {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }

    fn tick_idle(&self) -> bool {
        // A pending long press needs the tick its timer asks for.
        self.job.is_none() && !self.long_press.is_pending() && self.retained.idle(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.assemble(ctx.strings(), &ctx.ui_metrics);
        self.sync_context(ctx);
        if let Some(bind) = &self.mode_bind {
            if let Some(mode) = bind.take() {
                let focus_line = self.focused_line();
                let changed = match self.model.try_borrow_mut() {
                    Ok(mut model) if model.mode != mode => {
                        model.mode = mode;
                        model.rebuild();
                        true
                    }
                    _ => false,
                };
                if changed {
                    self.refresh_list(focus_line);
                    self.sync_toolbar();
                }
            }
        }
        self.take_inputs();
        self.start_compute();
        self.poll_job();
        self.apply_commands();
        let style = self.style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let mut nodes = Vec::with_capacity(self.children.len());
        for child in &mut self.children {
            nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        if let Some(own) = boxes.get(&self.id) {
            self.own_box = *own;
        }
        let mut again = false;
        for child in &mut self.children {
            again |= child.prepare_layout(boxes);
        }
        // The horizontal extents follow the list's width, the mode and the
        // widest line.
        let width = self.list().map_or(0.0, |l| l.viewport().width);
        if width > 0.0 {
            let moved = self
                .model
                .try_borrow_mut()
                .is_ok_and(|mut m| m.update_hscroll(width));
            if moved {
                self.repaint_rows();
            }
        }
        // A rebuilt view returns to the line and the scroll it had, once its
        // rows exist and the list knows its size.
        if self.row_count() > 0 && boxes.contains_key(&self.list_id) {
            if let Some((focus, scroll)) = self.pending_view.take() {
                if let Some(list) = self.list_mut() {
                    list.focus_item(focus);
                    list.scroll_to_precise(scroll);
                }
                again = true;
            }
            if width > 0.0 {
                if let Some(x) = self.pending_x.take() {
                    self.set_scroll_x(x);
                }
            }
        }
        again
    }

    /// Orders its own chrome above its content.
    fn is_stacking_context(&self) -> bool {
        true
    }
    /// The horizontal thumbs of the panes cover the lines but stay in the
    /// base layer: a sibling painted later (a panel over the view) covers
    /// them.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let (Some(list), Ok(model)) = (self.list(), self.model.try_borrow()) {
            // The list's box from layout, moved to where this view is painted
            // now (an ancestor's scroll shifts the paint, not the layout).
            let laid = list.viewport();
            let vp = LayoutRect::new(
                laid.x + rect.x - self.own_box.x,
                laid.y + rect.y - self.own_box.y,
                laid.width,
                laid.height,
            )
            .intersect(rect);
            for (_, column) in model.panes(vp) {
                if let Some(thumb) = Self::h_thumb(&model, column) {
                    out.push(GpuPrimitiveInstance {
                        bounds: thumb.to_array(),
                        clip_bounds: clip.intersect(vp).to_array(),
                        corner_radii: [2.0; 4], // geometry: diff gutter mark
                        bg_color: theme.scheme().outline.with_alpha(150).to_linear_f32_rgba(),
                        ..Default::default()
                    });
                }
            }
        }
    }

    fn render_overlay(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The menu, over everything (the overlay gets the window viewport).
        if self.menu.is_open() {
            self.menu_viewport.set(clip);
            let menu = self.placed_menu(clip);
            menu.render(menu.bounds(), clip, theme, out);
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        out.push(shape(
            rect,
            clip,
            [12.0; 4],
            s.surface,
            s.outline_variant,
            1.0,
        ));
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        for bind in &self.binds {
            bind.set_wake(wake.clone());
        }
        Bind::wake(self.mode_bind.as_ref(), &wake);
        self.wake = Some(wake.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.poll_job();
        let mut active = self.poll_long_press();
        for child in &mut self.children {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        active
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if target == self.id || target == self.list_id {
            if let Some(response) = self
                .route_menu(event, rect)
                .or_else(|| self.own_event(event))
            {
                self.apply_commands();
                if response != EventResponse::Ignored {
                    self.retained.mark(Dirty::PAINT);
                }
                return response;
            }
        }
        let response = if target == self.id {
            self.handle_event(event, rect)
        } else {
            let mut response = EventResponse::Ignored;
            for child in &mut self.children {
                response = child.dispatch_event_to_target(target, event, rect);
                if response != EventResponse::Ignored {
                    break;
                }
            }
            response
        };
        self.apply_commands();
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let label = self.model.try_borrow().map_or("", |m| m.strings.diff_label);
        // The view opens its menu and keeps the focus while it is open: it
        // controls the menu and points to the lit item.
        let link = self.menu.is_open().then(|| {
            self.placed_menu(self.menu_viewport.get())
                .menu_link(&mut |k: &[usize]| self.menu_ids.id(k))
        });
        let node = link_trigger(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect).with_label(label),
            link,
        );
        Some(match link {
            Some(link) => link.lead_focus(node),
            None => node,
        })
    }

    fn virtual_accessibility_nodes(&self, _rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        if self.menu.is_open() {
            let menu = self.placed_menu(self.menu_viewport.get());
            let label = self.model.try_borrow().map_or("", |m| m.strings.menu);
            let mut id_of = |k: &[usize]| self.menu_ids.id(k);
            menu.push_menu_nodes(label, &mut id_of, &mut nodes);
        }
        nodes
    }

    fn has_open_popup(&self) -> bool {
        self.menu.is_open()
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        self.menu.is_open()
    }

    fn render_overlay_text(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.menu.is_open() {
            let menu = self.placed_menu(clip);
            menu.render_text(menu.bounds(), clip, theme, out);
        }
    }

    /// The open menu answers the pointer under the list's id: the list keeps
    /// the keyboard focus, so pressing an item does not blur it.
    fn collect_overlay_hit_boxes(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        if self.menu.is_open() {
            self.menu_viewport.set(clip);
            let menu = self.placed_menu(clip);
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.list_id,
                rect: menu.bounds(),
                clip,
                z_layer: 10,
                is_focusable: true,
            });
        }
    }
}

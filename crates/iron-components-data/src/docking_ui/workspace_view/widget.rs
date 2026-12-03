//! Structure of `DockWorkspaceView` and the widget implementation.

use super::*;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::keyboard::vk;

/// Master Workspace widget that hosts the entire docking layout.
#[derive(Debug)]
pub struct DockWorkspaceView {
    pub(super) recreate_missing_on_restore: bool,
    pub(super) persistence: Option<super::super::persistence::DockPersistenceBinding>,
    pub(super) direct_floating_panels:
        std::collections::HashSet<iron_engine_core::docking::PanelId>,
    pub(super) id: WidgetId,
    /// Workspace model.
    pub model: WorkspaceModel,
    /// Panel registry.
    pub registry: PanelRegistry,
    /// Ongoing drag session, if any.
    pub drag_session: Option<DockDragSession>,
    pub(super) last_rect: LayoutRect,
    /// Widgets of the workspace tree.
    pub tree_widget: Vec<Box<dyn Widget>>,
    /// Internal floating windows.
    pub floating_windows: Vec<Md3InternalWindow>,
    /// Drop targets in hit order: floating windows from the top of the
    /// stack down, then the docked root. The first match is the visible one.
    pub(super) group_rects: Vec<(NodeIndex, LayoutRect)>,
    /// Pending undock to a native window: panel id, title and position.
    pub pending_undock_to_native:
        Option<(iron_engine_core::docking::PanelId, String, LogicalPoint)>,
    /// Optional shared model.
    pub shared_model: Option<std::sync::Arc<std::sync::Mutex<WorkspaceModel>>>,
    /// Decision 3: layout undo/redo, when a controller is attached.
    pub(super) history: Option<super::history::ViewHistory>,
    /// Observers of close notices that reached this dock.
    pub(super) close_observers: CloseObservers,
    /// Retained layout. The workspace is clean when its docked tree
    /// and its floating windows are, and its own layout was recorded with
    /// the current [`layout_key`](Self::layout_key). Every entry point
    /// (events, shortcuts, the tick that serves persistence and history)
    /// compares that key before and after and marks a change; the public
    /// fields of a mounted workspace are only reached through `downcast_mut`,
    /// which marks everything; the persistence and history controllers mark
    /// the workspace when the app queues a request.
    pub(super) retained: RetainedContainer,
    /// The key the last layout was recorded with.
    pub(super) recorded_key: std::cell::Cell<Option<u64>>,
    /// The app language of the last layout, for the screen-reader notices
    /// sent from events.
    pub(super) locale: std::cell::Cell<iron_engine_core::locale::Locale>,
}

impl Widget for DockWorkspaceView {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.tree_widget)
            && self
                .floating_windows
                .iter()
                .all(|win| win.retained_layout() && win.layout_clean())
            && self.recorded_key.get() == Some(self.layout_key())
    }
    /// Idle when the docked tree and the windows are, and no persistence
    /// answer is awaited (a worker's reply is taken by `tick`).
    fn tick_idle(&self) -> bool {
        self.retained.idle(&self.tree_widget)
            && self
                .floating_windows
                .iter()
                .all(|win| win.dirty_flags().is_some() && win.tick_idle())
            && self
                .persistence
                .as_ref()
                .is_none_or(|binding| binding.idle())
            && self
                .history
                .as_ref()
                .is_none_or(|view| view.controller.state.borrow().request.is_none())
    }
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        let mut found = false;
        for child in &mut self.tree_widget {
            found |= child.request_keyboard_reveal(target);
        }
        for win in &mut self.floating_windows {
            if !win.is_minimized {
                found |= win.request_keyboard_reveal(target);
            }
        }
        found
    }
    fn handle_global_shortcut(
        &mut self,
        event: &DomEvent,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        self.marking(|view| {
            if let Some(response) = view.history_shortcut(event) {
                return response;
            }
            let response = view.global_shortcut_inner(event, boxes);
            if response != EventResponse::Ignored {
                view.record_history(true);
            }
            response
        })
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.set_history_wakeup(wakeup.clone());
        self.set_wakeup_notifier_inner(wakeup);
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.marking(|view| {
            let response = view.handle_event_inner(event, rect);
            view.record_history(Self::ends_gesture(event));
            response
        })
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.marking(|view| {
            let response = view.dispatch_event_inner(target, event, rect);
            view.record_history(Self::ends_gesture(event));
            response
        })
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.marking(|view| {
            let changed = view.tick_inner(dt);
            view.tick_history() || changed
        })
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        for child in &mut self.tree_widget {
            child.set_reduced_motion(reduced);
        }
        for window in &mut self.floating_windows {
            window.set_reduced_motion(reduced);
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.locale.set(ctx.locale);
        if let Some(binding) = &self.persistence {
            binding.sync_locale(ctx.locale);
        }
        // The node is a plain layout style; what the layout reads
        // besides the children goes in the key of the record.
        let probe = iron_engine_core::css::flexbox::FlexDivStyle::col();
        let key = self.layout_key();
        if self.layout_clean() {
            if let Some(node) = self.retained.recall(engine, ctx, &probe, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child_node = if let Some(root) = self.tree_widget.first_mut() {
            root.layout(engine, ctx)
        } else {
            engine.fallback_leaf_node()
        };

        for win in &mut self.floating_windows {
            // Minimized chrome still receives current metrics; its content stays suspended.
            let _ = win.layout(engine, ctx);
        }

        // Own container of DockWorkspaceView: fills 100% of the available area
        let style = iron_engine_core::layout::LayoutStyle {
            display: iron_engine_core::layout::Display::Flex,
            // The engine needs every container to be
            // the containing block of its absolute children.
            position_type: iron_engine_core::layout::PositionType::Relative,
            flex_direction: iron_engine_core::layout::FlexDirection::Column,
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Percent(100.0),
                height: iron_engine_core::layout::Length::Percent(100.0),
            },
            flex_grow: 1.0,
            ..Default::default()
        };

        let node = engine.new_container_node(style, &[child_node]);
        self.recorded_key.set(Some(key));
        self.retained.record(engine, start, node, ctx, &probe, key)
    }

    fn update_layout_boxes(&mut self, box_map: &HashMap<WidgetId, LayoutRect>) {
        if let Some(r) = box_map.get(&self.id) {
            self.last_rect = *r;
            for win in &mut self.floating_windows {
                let bounds = LayoutRect::new(r.x + win.x, r.y + win.y, win.width, win.height);
                win.update_content_geometry(bounds);
            }
        }
        self.update_group_rects(box_map);
        for child in self.children_mut() {
            child.update_layout_boxes(box_map);
        }
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.drag_session.is_some() {
            return Some(self.id);
        }
        for win in &self.floating_windows {
            if let Some(id) = win.active_capture_widget() {
                return Some(id);
            }
        }
        None
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut HashMap<WidgetId, LayoutRect>,
    ) {
        let clip = clip.intersect(rect);
        for (index, win) in self.floating_windows.iter().enumerate() {
            let r = LayoutRect::new(
                rect.x + win.x,
                rect.y + win.y,
                win.width,
                if win.is_minimized {
                    win.titlebar_height()
                } else {
                    win.height
                },
            );
            let base = 1000 + (index as u32).saturating_mul(100);
            hits.push(WidgetHitBox {
                geometry: None,
                id: win.id(),
                rect: r,
                clip: clip.intersect(r),
                z_layer: base,
                is_focusable: false,
            });
            boxes.insert(win.id(), r);
            let start = hits.len();
            win.collect_content_boxes(r, clip, hits, boxes);
            for hit in hits.iter_mut().skip(start) {
                hit.z_layer = base + 1 + hit.z_layer.min(98);
            }
        }
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let eff = clip.intersect(rect);
        let s = theme.scheme();

        // Workspace background
        instances.push(GpuPrimitiveInstance {
            bounds: [rect.x, rect.y, rect.width, rect.height],
            clip_bounds: eff.to_array(),
            corner_radii: [0.0; 4],
            bg_color: s.surface.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: [0.0; 4],
            ripple_data: [0.0; 4],
            shadow_data: [0.0; 4],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let clip = clip.intersect(rect);
        // 1. Janelas flutuantes MDI
        for win in &self.floating_windows {
            let win_rect = LayoutRect {
                x: rect.x + win.x,
                y: rect.y + win.y,
                width: win.width,
                height: if win.is_minimized {
                    win.titlebar_height()
                } else {
                    win.height
                },
            };
            win.render(win_rect, clip, theme, instances);
        }

        // 2. Overlay of the drag in progress, drawn on top of all panels and windows
        if let Some(drag) = &self.drag_session {
            let mut dummy_texts = Vec::new();
            drag.render_overlay(rect, theme, instances, &mut dummy_texts);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let clip = clip.intersect(rect);
        // 1. Texts and buttons of the floating MDI windows ordered by Z layer
        for (i, win) in self.floating_windows.iter().enumerate() {
            let win_rect = LayoutRect {
                x: rect.x + win.x,
                y: rect.y + win.y,
                width: win.width,
                height: if win.is_minimized {
                    win.titlebar_height()
                } else {
                    win.height
                },
            };

            // Windows above in Z-order that occlude this lower window
            let occluders: Vec<LayoutRect> = self
                .floating_windows
                .iter()
                .skip(i + 1)
                .map(|hw| LayoutRect {
                    x: rect.x + hw.x,
                    y: rect.y + hw.y,
                    width: hw.width,
                    height: if hw.is_minimized {
                        hw.titlebar_height()
                    } else {
                        hw.height
                    },
                })
                .collect();

            let mut win_texts = Vec::new();
            win.render_text(win_rect, clip, theme, &mut win_texts);

            // Filter and clip text commands so that upper windows
            // strictly occlude both primitives and texts of lower windows.
            // Partial occlusion splits the clipping rectangle to keep visible slices (e.g. the tail of titles).
            for cmd in win_texts {
                let initial_clip = LayoutRect::new(
                    cmd.clip_bounds[0],
                    cmd.clip_bounds[1],
                    cmd.clip_bounds[2],
                    cmd.clip_bounds[3],
                );
                let mut visible_rects = vec![initial_clip];

                for occ in &occluders {
                    let mut next_rects = Vec::new();
                    for r in visible_rects {
                        next_rects.extend(subtract_rect(r, *occ));
                    }
                    visible_rects = next_rects;
                    if visible_rects.is_empty() {
                        break;
                    }
                }

                for r in visible_rects {
                    if r.width > 0.0 && r.height > 0.0 {
                        let mut sub_cmd = cmd.clone();
                        sub_cmd.clip_bounds = r.to_array();
                        text_commands.push(sub_cmd);
                    }
                }
            }
        }

        // 2. Text of the drag overlay on top of everything
        if let Some(drag) = &self.drag_session {
            let mut dummy_instances = Vec::new();
            drag.render_overlay(rect, theme, &mut dummy_instances, text_commands);
        }
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if !overlay {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            return;
        }
        let clip = clip.intersect(rect);
        // Paint a complete floating window before the next one. Its text must
        // belong to the backdrop sampled by materials in a higher window.
        for win in &self.floating_windows {
            let r = LayoutRect::new(
                rect.x + win.x,
                rect.y + win.y,
                win.width,
                if win.is_minimized {
                    win.titlebar_height()
                } else {
                    win.height
                },
            );
            let mut p = Vec::new();
            let mut t = Vec::new();
            win.render(r, clip, theme, &mut p);
            win.render_text(r, clip, theme, &mut t);
            win.ordered_paint(r, clip, theme, &p, &t, false, out);
        }
        if let Some(drag) = &self.drag_session {
            let mut p = Vec::new();
            let mut t = Vec::new();
            drag.render_overlay(rect, theme, &mut p, &mut t);
            iron_engine_core::scene::paint::append_paint(out, &p, &t);
        }
    }
    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        // Whenever a child handles an event, apply pending tab actions
        self.marking(Self::poll_and_apply_tab_actions);
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.tree_widget
    }

    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.tree_widget
            .iter()
            .map(|w| w.as_ref())
            .chain(self.floating_windows.iter().map(|w| w as &dyn Widget))
            .collect()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.tree_widget
    }
    /// Docked tree and MDI windows, for lookups such as `find_workspace_mut`.
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in &mut self.tree_widget {
            visit(child.as_mut());
        }
        for window in &mut self.floating_windows {
            visit(window);
        }
    }
    fn is_close_boundary(&self) -> bool {
        true
    }
    fn on_descendant_closed(
        &mut self,
        notice: &iron_engine_core::core::close::CloseNotice,
    ) -> iron_engine_core::core::close::ClosePropagation {
        for observer in self.close_observers.0.clone() {
            observer(notice);
        }
        iron_engine_core::core::close::ClosePropagation::Stop
    }
}

impl DockWorkspaceView {
    /// What the workspace's own layout reads besides the docked
    /// tree's marks: the docked root and each floating window (identity,
    /// frame and state; the content geometry is placed from the frame after
    /// a layout, so a moved window lays out again).
    pub(super) fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        RetainedContainer::children_key(&self.tree_widget).hash(&mut hasher);
        self.floating_windows.len().hash(&mut hasher);
        for win in &self.floating_windows {
            win.id().hash(&mut hasher);
            win.child.as_ref().map(|child| child.id()).hash(&mut hasher);
            for value in [win.x, win.y, win.width, win.height] {
                value.to_bits().hash(&mut hasher);
            }
            (win.is_minimized, win.is_maximized).hash(&mut hasher);
        }
        hasher.finish()
    }
    /// What only the paint reads: the drag in progress (its overlay).
    fn paint_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.drag_session.is_some().hash(&mut hasher);
        if let Some(drag) = &self.drag_session {
            for value in [drag.current_pos.x, drag.current_pos.y] {
                value.to_bits().hash(&mut hasher);
            }
            format!("{:?}", drag.active_candidate).hash(&mut hasher);
        }
        hasher.finish()
    }
    /// Runs an entry point and marks what it changed: the layout
    /// (docked tree, windows) or only the paint (the drag overlay).
    fn marking<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        let (layout, paint) = (self.layout_key(), self.paint_key());
        let result = run(self);
        if self.layout_key() != layout {
            self.retained.mark(Dirty::ALL);
        } else if self.paint_key() != paint {
            self.retained.mark(Dirty::PAINT);
        }
        result
    }
    fn ends_gesture(event: &DomEvent) -> bool {
        matches!(
            event.kind,
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel
        )
    }
    fn global_shortcut_inner(
        &mut self,
        event: &DomEvent,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if let DomEventKind::KeyDown {
            ctrl: true,
            key_code,
            shift,
            alt,
        } = event.kind
        {
            if key_code == vk::Tab {
                return self.handle_event(event, boxes.get(&self.id).copied().unwrap_or_default());
            }
            if self.floating_windows.is_empty() {
                return EventResponse::Ignored;
            }
            match key_code {
                vk::ArrowLeft..=vk::ArrowDown if alt => {
                    if let Some(win) = self.floating_windows.last_mut() {
                        if win.is_minimized || win.is_maximized {
                            return EventResponse::Consumed;
                        }
                        let (dx, dy) = match key_code {
                            vk::ArrowLeft => (-16.0, 0.0),
                            vk::ArrowRight => (16.0, 0.0),
                            vk::ArrowUp => (0.0, -16.0),
                            _ => (0.0, 16.0),
                        };
                        if shift {
                            win.width = (win.width + dx).max(win.min_width);
                            win.height = (win.height + dy).max(win.min_height);
                        } else {
                            win.x = (win.x + dx).clamp(0.0, (self.last_rect.width - 48.0).max(0.0));
                            win.y = (win.y + dy).clamp(
                                0.0,
                                (self.last_rect.height - win.titlebar_height()).max(0.0),
                            );
                        }
                    }
                }
                vk::F6 => {
                    if self.floating_windows.len() > 1 {
                        if shift {
                            if let Some(win) = self.floating_windows.pop() {
                                self.floating_windows.insert(0, win);
                            }
                        } else {
                            let win = self.floating_windows.remove(0);
                            self.floating_windows.push(win);
                        }
                    }
                }
                vk::F4 => {
                    if let Some(win) = self.floating_windows.last_mut() {
                        win.close_requested = true;
                    }
                }
                vk::F9 => {
                    if let Some(win) = self.floating_windows.last_mut() {
                        win.is_minimized = !win.is_minimized;
                    }
                }
                vk::F10 => {
                    if let Some(win) = self.floating_windows.last_mut() {
                        win.is_maximized = !win.is_maximized;
                    }
                }
                _ => return EventResponse::Ignored,
            }
            self.poll_mdi_controls();
            self.sync_state_to_model();
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }

    fn set_wakeup_notifier_inner(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(binding) = &mut self.persistence {
            binding.set_wakeup(wakeup.clone());
        }
        for child in &mut self.tree_widget {
            child.set_wakeup_notifier(wakeup.clone());
        }
        for window in &mut self.floating_windows {
            window.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn tick_inner(&mut self, dt: f32) -> bool {
        let mut changed = false;
        if let Some(mut binding) = self.persistence.take() {
            changed = binding.tick(self);
            self.persistence = Some(binding);
        }
        // Through the scheduler, so idle subtrees are not visited
        // and a subtree that stops reports idle.
        for child in &mut self.tree_widget {
            changed |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        for window in &mut self.floating_windows {
            changed |= iron_engine_core::core::widget::tick_child(window, dt);
        }
        changed
    }

    fn dispatch_event_inner(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        fn owns(widget: &dyn Widget, id: WidgetId) -> bool {
            widget.id() == id
                || widget
                    .children()
                    .iter()
                    .any(|child| owns(child.as_ref(), id))
        }
        if let Some(index) = self
            .floating_windows
            .iter()
            .position(|win| owns(win, target))
        {
            let Some(win) = self.floating_windows.get_mut(index) else {
                return EventResponse::Ignored;
            };
            let response = win.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                if matches!(event.kind, DomEventKind::PointerDown { .. }) {
                    let win = self.floating_windows.remove(index);
                    self.floating_windows.push(win);
                }
                self.poll_and_apply_tab_actions();
                self.poll_mdi_controls();
                if matches!(event.kind, DomEventKind::PointerUp { .. }) {
                    self.sync_state_to_model();
                }
            }
            return response;
        }
        if self.id() == target {
            return self.handle_event(event, rect);
        }
        for child in &mut self.tree_widget {
            let response = child.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                self.poll_and_apply_tab_actions();
                // A divider released through the hit-test path projects its
                // ratio onto the model (as `handle_event` does), so the model
                // and the history see the drag.
                if matches!(event.kind, DomEventKind::PointerUp { .. }) {
                    self.sync_state_to_model();
                }
                return response;
            }
        }
        EventResponse::Ignored
    }

    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.last_rect = rect;

        // 0. Global keyboard shortcuts for workspace navigation
        if let DomEventKind::KeyDown {
            key_code,
            ctrl,
            shift,
            ..
        } = event.kind
        {
            if ctrl && key_code == vk::Tab && self.cycle_tab(!shift).is_some() {
                return EventResponse::Consumed;
            }
            if ctrl
                && (key_code == vk::W || key_code == vk::F8)
                && self.close_active_tab().is_some()
            {
                return EventResponse::Consumed;
            }
        }

        // 1. Dispatch first to the floating windows (top of the Z-order first)
        let num_floating = self.floating_windows.len();
        for i in (0..num_floating).rev() {
            let win_rect = {
                let Some(win) = self.floating_windows.get(i) else {
                    continue;
                };
                LayoutRect {
                    x: rect.x + win.x,
                    y: rect.y + win.y,
                    width: win.width,
                    height: if win.is_minimized {
                        win.titlebar_height()
                    } else {
                        win.height
                    },
                }
            };
            let Some(win) = self.floating_windows.get_mut(i) else {
                continue;
            };
            let res = win.handle_event(event, win_rect);
            if res == EventResponse::Consumed {
                // On click, raise the selected window to the top
                if let DomEventKind::PointerDown { .. } = event.kind {
                    let win = self.floating_windows.remove(i);
                    self.floating_windows.push(win);
                }
                if let DomEventKind::PointerUp { .. } = event.kind {
                    self.sync_state_to_model();
                }
                return EventResponse::Consumed;
            }
        }

        let (pos, is_cancel) = match event.kind {
            DomEventKind::PointerDown { x, y, .. } => (LogicalPoint::new(x, y), false),
            DomEventKind::PointerMove { x, y } => (LogicalPoint::new(x, y), false),
            DomEventKind::PointerUp { x, y, .. } => (LogicalPoint::new(x, y), false),
            DomEventKind::PointerCancel => (LogicalPoint::new(0.0, 0.0), true),
            _ => (LogicalPoint::new(0.0, 0.0), false),
        };

        // 2. Handle the active drag (drag and drop)
        if let Some(drag) = &mut self.drag_session {
            match event.kind {
                DomEventKind::PointerMove { .. } => {
                    drag.update_pointer(pos, self.last_rect, &self.group_rects);
                    return EventResponse::Consumed;
                }
                DomEventKind::PointerUp { .. } => {
                    let cand = drag.active_candidate.clone();
                    let source = drag.panel.clone();
                    let title = drag.panel_title.clone();
                    let start_pos = drag.start_pos;
                    let curr_pos = drag.current_pos;
                    self.drag_session = None;

                    if let Some(c) = cand {
                        let docked = source.clone();
                        if self.apply_noted(DockCommand::DockPanel {
                            source_panel: source,
                            target_group: c.target_group,
                            zone: c.zone,
                        }) {
                            // Announced only once the model accepted the dock.
                            self.announce_panel_docked(&docked);
                        }
                        self.rebuild_widget_tree();
                    } else {
                        let dx = curr_pos.x - start_pos.x;
                        let dy = curr_pos.y - start_pos.y;
                        if dx * dx + dy * dy > 225.0 {
                            // A native undock only when the host opens
                            // native windows; otherwise nothing would take the
                            // request and it would block restore and undo.
                            if !self.last_rect.contains_point(curr_pos.x, curr_pos.y)
                                && iron_engine_core::core::host_window::native_windows_supported()
                            {
                                // Dropped outside the main window -> undock to a secondary native window
                                self.pending_undock_to_native = Some((source, title, curr_pos));
                            } else {
                                // Dropped inside the free area -> floating MDI window
                                // Floating bounds are relative to the
                                // workspace, while the pointer is in window
                                // coordinates. Keep the window inside the area.
                                let ws = self.last_rect;
                                let (width, height) = (
                                    400.0f32.min(ws.width.max(1.0)),
                                    300.0f32.min(ws.height.max(1.0)),
                                );
                                let max_x = (ws.width - width - 10.0).max(10.0);
                                let max_y = (ws.height - height - 10.0).max(10.0);
                                self.apply_noted(DockCommand::FloatPanel {
                                    panel: source,
                                    bounds: iron_engine_core::docking::model::DockRect {
                                        x: (curr_pos.x - ws.x - 100.0).clamp(10.0, max_x),
                                        y: (curr_pos.y - ws.y - 20.0).clamp(10.0, max_y),
                                        width,
                                        height,
                                    },
                                });
                                // The creation applies the content
                                // minimum too, as `resize_floating` does later.
                                if let Some(window) = self.model.floating.last() {
                                    let id = window.id;
                                    let _ = self.model.resize_floating(id, width, height);
                                }
                                self.rebuild_widget_tree();
                            }
                        }
                    }
                    return EventResponse::Consumed;
                }
                DomEventKind::PointerCancel => {
                    self.drag_session = None;
                    return EventResponse::Consumed;
                }
                DomEventKind::KeyDown {
                    key_code: iron_controls::widget_kit::expressive_support::KEY_ESCAPE,
                    ..
                } => {
                    self.drag_session = None;
                    return EventResponse::Consumed;
                }
                _ => {}
            }
            if is_cancel {
                self.drag_session = None;
                return EventResponse::Consumed;
            }
        }

        // 3. Dispatch recursively to the splits and tabs
        let mut consumed = false;
        if let Some(root) = self.tree_widget.first_mut() {
            let res = root.handle_event(event, rect);
            if res == EventResponse::Consumed {
                consumed = true;
            }
        }

        // Apply any pending tab action (selection, closing, start of a drag)
        self.poll_and_apply_tab_actions();

        if let DomEventKind::PointerUp { .. } = event.kind {
            self.sync_state_to_model();
        }
        // A key that moved a divider (or any key a widget took)
        // is written to the model too, so a rebuild keeps the new proportion.
        if consumed && matches!(event.kind, DomEventKind::KeyDown { .. }) {
            self.sync_state_to_model();
        }

        if consumed {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }
}

/// Observers of close notices that reached a dock.
#[derive(Default)]
pub(super) struct CloseObservers(pub(super) Vec<CloseObserver>);

/// One observer of close notices.
pub(super) type CloseObserver = std::rc::Rc<dyn Fn(&iron_engine_core::core::close::CloseNotice)>;

impl std::fmt::Debug for CloseObservers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CloseObservers({})", self.0.len())
    }
}

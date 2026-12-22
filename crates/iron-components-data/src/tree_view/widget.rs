//! Structure of the `Md3TreeView` and the widget implementation.

use super::*;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;

pub(super) type NodeBool = Rc<dyn Fn(NodeId, bool)>;
pub(super) type NodeOnly = Rc<dyn Fn(NodeId)>;
pub(super) type NodeCheck = Rc<dyn Fn(NodeId, CheckState)>;

/// Virtualized MD3 tree over a [`TreeProvider`] (see the module).
pub struct Md3TreeView {
    pub(super) id: WidgetId,
    pub(super) style: FlexDivStyle,
    pub(super) list: Vec<Box<dyn Widget>>,
    pub(super) shared: Rc<RefCell<TreeShared>>,
    /// Tree label (a fixed text or a signal, followed by the inner list);
    /// `None` uses the theme locale's.
    pub(super) label: Option<Prop<String>>,
    pub(super) strings: &'static UiStrings,
    pub(super) row_height: f32,
    pub(super) bounds: LayoutRect,
    /// No layout box was delivered (the container does not forward
    /// `update_layout_boxes`): the rect of each event stands in for it.
    pub(super) boxes_missing: bool,
    pub(super) type_ahead: TypeAhead,
    pub(super) expanded_bind: Option<Bind<Vec<NodeId>>>,
    pub(super) on_expand: Option<NodeBool>,
    pub(super) on_select: Option<NodeBool>,
    pub(super) on_activate: Option<NodeOnly>,
    pub(super) on_check: Option<NodeCheck>,
    pub(super) reduced: bool,
    pub(super) wake: Option<HostWake>,
    /// The view's own node only stacks the list (style, CSS context
    /// and the list's id are the whole key).
    pub(super) retained: RetainedContainer,
    /// Drag and drop enabled; told after every move.
    pub(super) drop: Option<DropCallback>,
    /// The press that may be (or is) a drag.
    pub(super) drag: Option<TreeDragState>,
    /// The click that follows a drop must not select.
    pub(super) suppress_click: bool,
    /// State style of the rows set on this view (the shared state keeps the
    /// copy the rows read).
    pub(super) item_style: iron_controls::widget_kit::style::StyleOverride,
}

impl std::fmt::Debug for Md3TreeView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TreeView")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("shared", &self.shared.borrow())
            .finish_non_exhaustive()
    }
}

impl Md3TreeView {
    /// Per-instance style of the rows.
    pub fn item_style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.item_style
    }

    /// Per-instance style of the rows: what `style` sets at rest (fill,
    /// border, corners, elevation) replaces what each row paints by itself,
    /// and its state patches (hovered, focused, selected, ...) go over the
    /// theme's, for this view only.
    #[must_use]
    pub fn with_item_style(
        mut self,
        style: iron_controls::widget_kit::style::StyleOverride,
    ) -> Self {
        self.item_style = style;
        self.shared.borrow_mut().item_style = style;
        self
    }

    /// Changes the per-instance style of the rows and repaints, only if it
    /// changed.
    pub fn set_item_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.item_style != style {
            self.item_style = style;
            self.shared.borrow_mut().item_style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Follows the row under the pointer while the rows have state patches,
    /// and schedules a tick so their style follows the event.
    fn note_row_state(&mut self, event: &DomEvent) {
        if !self.shared.borrow().rows_fade.is_styled() {
            return;
        }
        let hovered = match event.kind {
            DomEventKind::PointerMove { .. } => {
                let index = self.hit(event.client_x, event.client_y).map(|(i, _)| i);
                let s = self.shared.borrow();
                let hovered = index.and_then(|i| s.rows.get(i)).map(|row| row.id);
                if hovered == s.hovered {
                    return;
                }
                hovered
            }
            DomEventKind::PointerLeave => None,
            _ => self.shared.borrow().hovered,
        };
        self.shared.borrow_mut().hovered = hovered;
        self.retained.mark(Dirty::PAINT);
    }

    /// The events of the tree, whoever the target was.
    fn on_event(&mut self, event: &DomEvent) -> EventResponse {
        self.note_row_state(event);
        match event.kind {
            DomEventKind::Focus => {
                self.shared.borrow_mut().focused = true;
                let focus = self.focus_index();
                self.focus_row(focus);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.shared.borrow_mut().focused = false;
                EventResponse::Handled
            }
            // Numpad `*`.
            DomEventKind::KeyDown {
                key_code: vk::NumpadMultiply,
                ..
            } => self.expand_siblings(),
            DomEventKind::KeyDown { key_code, ctrl, .. } => match KeyCode::from_vk(key_code) {
                Some(KeyCode::Escape) if self.drag.is_some() => {
                    self.abandon_drag();
                    EventResponse::Consumed
                }
                // Ctrl+A is not a move: it selects, with or without drop.
                Some(key) if ctrl && self.drop.is_some() && !matches!(key, KeyCode::A) => {
                    self.keyboard_move(key)
                }
                Some(key) => self.handle_key_ctrl(key, ctrl),
                None => EventResponse::Ignored,
            },
            DomEventKind::PointerDown { .. }
            | DomEventKind::PointerMove { .. }
            | DomEventKind::PointerUp { .. }
            | DomEventKind::PointerCancel
            | DomEventKind::DragOver
            | DomEventKind::DragEnter
            | DomEventKind::DragLeave
            | DomEventKind::Drop
            | DomEventKind::DragEnd { .. } => self.drag_pointer(event),
            DomEventKind::Click if std::mem::take(&mut self.suppress_click) => {
                EventResponse::Consumed
            }
            DomEventKind::TextInput(ref text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some('*'), None) => self.expand_siblings(),
                    (Some(c), None) if !c.is_whitespace() && !c.is_control() => self.type_ahead(c),
                    _ => EventResponse::Ignored,
                }
            }
            DomEventKind::Click => self.click(event.client_x, event.client_y),
            DomEventKind::AccessibilityItem { target, activate } => {
                let found = {
                    let s = self.shared.borrow();
                    let list = self.list();
                    let found = s.rows.iter().position(|r| {
                        list.and_then(|l| l.virtual_id(s.provider.key(r.id))) == Some(target)
                    });
                    found
                };
                let Some(index) = found else {
                    return EventResponse::Ignored;
                };
                self.focus_row(index);
                if activate {
                    self.activate(index);
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3TreeView {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.list)
    }
    /// `tick` syncs the expansion signal (marks through `marking`), polls
    /// replies and moves chevrons/spinner (`motion_idle`) and ticks the list.
    fn tick_idle(&self) -> bool {
        self.expanded_bind.as_ref().is_none_or(|b| !b.has_pending())
            && !self.drag.is_some_and(|d| d.active)
            && self.shared.borrow().motion_idle(self.reduced)
            && self.retained.idle(&self.list)
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.drag.is_some_and(|d| d.active) {
            return Some(self.id);
        }
        self.list.iter().find_map(|c| c.active_capture_widget())
    }
    /// Focus ring, chevrons and selection come from shared state that is not
    /// marked: paint every frame, as before the view had dirty flags.
    fn retains_paint(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.shared.borrow_mut().set_motion(&ctx.motion);
        let strings = ctx.strings();
        if !std::ptr::eq(self.strings, strings) {
            self.strings = strings;
            let offset = self.scroll_offset();
            self.rebuild_list(offset);
        }
        self.sync_bind();
        let height = {
            let mut s = self.shared.borrow_mut();
            s.metrics = ctx.ui_metrics;
            s.indent = ctx.ui_metrics.components().tree_indent;
            s.row_height()
        };
        if (height - self.row_height).abs() > 0.01 {
            self.row_height = height;
            let offset = self.scroll_offset();
            self.rebuild_list(offset);
        }
        let restyled = {
            let mut s = self.shared.borrow_mut();
            let style = s.item_style;
            let changed = s
                .rows_fade
                .sync(md3_design::app_style::StyleSlot::DataRow, &style, ctx);
            if changed {
                s.hovered = None;
            }
            changed
        };
        if restyled {
            self.retained.mark(Dirty::PAINT);
        }
        let mut style = self.style.clone();
        style.min_height = CssValue::Dp(0.0);
        let key = RetainedContainer::children_key(&self.list);
        if self.retained.clean(&self.list) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let children: Vec<iron_engine_core::layout::NodeId> = self
            .list
            .iter_mut()
            .map(|c| c.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &children);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.list
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.list
    }

    /// Rows are presentation: assistive technology sees the virtual items.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        Vec::new()
    }

    fn visit_semantic_children<'a>(
        &'a self,
        _visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
    }

    fn is_focusable(&self) -> bool {
        self.visible_len() > 0
    }

    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` paints the focus ring around the focused row.
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    /// Orders its own chrome above its content.
    fn is_stacking_context(&self) -> bool {
        true
    }
    /// The focus ring covers the rows but stays in the base layer: a
    /// sibling painted later (a panel over the tree) covers it.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (focused, focus) = {
            let s = self.shared.borrow();
            (s.focused, s.focus)
        };
        let mounted = self
            .list()
            .is_some_and(|l| l.mounted_range().contains(&focus));
        // Focus-visible.
        if focused && mounted && iron_engine_core::core::interaction::focus_visible() {
            let ring = self.row_rect(focus);
            out.push(
                iron_controls::widget_kit::expressive_support::focus_ring_instance(
                    ring.inset(2.0, 1.0),
                    clip.intersect(rect),
                    md3_design::tokens::CornerRole::Full,
                    theme,
                ),
            );
        }
    }

    /// The dragged row follows the pointer above the page.
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(drag) = &self.drag {
            let s = self.shared.borrow();
            let mounted = self.list().map_or(0..0, VirtualList::mounted_range);
            drag.paint(
                &s,
                |i| mounted.contains(&i).then(|| self.row_rect(i)),
                |row| s.content_x(row),
                clip.intersect(rect),
                theme,
                out,
            );
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.paint_ghost_label(rect, clip, theme, out);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.adopt_event_rect(rect);
        self.on_event(event)
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if let DomEventKind::Wheel { .. } = event.kind {
            return match self.list.first_mut() {
                Some(list) => list.dispatch_event_to_target(target, event, rect),
                None => EventResponse::Ignored,
            };
        }
        // `rect` is the target's: the tree's own only when it is the target
        // (a row sends its row rect).
        if target == self.id {
            return self.handle_event(event, rect);
        }
        if self.owns(target) {
            return self.on_event(event);
        }
        EventResponse::Ignored
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.bounds = boxes.get(&self.id).copied().unwrap_or_default();
        if boxes.contains_key(&self.id) {
            self.boxes_missing = false;
        }
        for child in &mut self.list {
            child.update_layout_boxes(boxes);
        }
    }

    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        Bind::wake(self.expanded_bind.as_ref(), &wake);
        self.shared.borrow().notify.set_host(wake.clone());
        self.wake = Some(wake.clone());
        for child in &mut self.list {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        let mut s = self.shared.borrow_mut();
        for spring in s.chevrons.values_mut() {
            spring.set_reduced_motion(reduced);
        }
        s.chevrons.retain(|_, spring| spring.is_active());
        s.rows_fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.sync_bind();
        // Replies wake the host through `ReplyNotify`: poll only then.
        let arrived = self.shared.borrow().notify.take();
        let changed = if arrived {
            self.shared.borrow_mut().poll_nodes()
        } else {
            Vec::new()
        };
        if !changed.is_empty() {
            self.after_nodes_changed(&changed);
            active = true;
        }
        let reduced = self.reduced;
        active |= self.shared.borrow_mut().tick_motion(dt, reduced);
        for child in &mut self.list {
            active |= tick_child(child.as_mut(), dt);
        }
        active |= self.drag_tick(dt);
        let fading = {
            let mut s = self.shared.borrow_mut();
            let hot = if s.rows_fade.is_styled() {
                s.hot_row()
            } else {
                None
            };
            s.rows_fade.tick(|| hot, dt)
        };
        if fading {
            self.retained.mark(Dirty::PAINT);
            active = true;
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let s = self.shared.borrow();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Tree, rect)
            .with_label(self.label_text())
            .with_focusable(!s.rows.is_empty())
            .with_focused(s.focused)
            .with_multiselectable(s.selection == TreeSelection::Multi)
            .with_busy(!s.pending.is_empty());
        if s.focused {
            if let Some(row) = s.rows.get(s.focus) {
                let key = s.provider.key(row.id);
                node.active_descendant = self.list().and_then(|l| l.virtual_id(key));
            }
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
        let Some(list) = self.list() else {
            return Vec::new();
        };
        let window = list.mounted_range();
        let focus = self.focus_index();
        let mut nodes: Vec<AccessibleNode> =
            window.clone().filter_map(|i| self.item_node(i)).collect();
        if !window.contains(&focus) {
            if let Some(node) = self.item_node(focus) {
                nodes.push(node);
            }
        }
        nodes
    }
}

//! Generic Flexbox container that composes child widgets with the layout engine.

use super::*;
use crate::core::keyboard::KeyCode;
use crate::core::scroll_controller::{
    chain_wheel, paint_scrollbars, NoSnap, ScrollController, ScrollWake, ScrollbarInteraction,
    ScrollbarStyle, WheelClaim,
};
use crate::js::events::DomEventKind;
use crate::layout::engine::LayoutBoxes;
use crate::layout::Overflow;

/// The scrolling state of a container whose content exceeds its box
/// (`Overflow::Auto` or `Scroll`). Created only when something overflows and
/// dropped again when everything fits, so a container at rest keeps no state.
#[derive(Debug)]
struct AutoScroll {
    scroll: ScrollController,
    bar: ScrollbarInteraction,
    style: ScrollbarStyle,
    bounds: LayoutRect,
    /// Descendant to bring into view at the next layout.
    reveal: Option<WidgetId>,
    /// The marks this container's own scroll makes.
    marks: crate::core::dirty::ScrollMarks,
}

impl AutoScroll {
    fn new(horizontal: bool, vertical: bool) -> Self {
        Self {
            scroll: ScrollController::new()
                .with_horizontal(horizontal)
                .with_vertical(vertical),
            bar: ScrollbarInteraction::default(),
            style: ScrollbarStyle::default(),
            bounds: LayoutRect::default(),
            reveal: None,
            marks: crate::core::dirty::ScrollMarks::new(),
        }
    }
}

/// Generic Flexbox container that composes multiple child widgets with the layout engine.
pub struct FlexContainer {
    id: WidgetId,
    /// Style of the container. After mounting, change it through `downcast_mut` (which
    /// marks the widget) or call [`Widget::mark_dirty`].
    pub style: FlexDivStyle,
    /// Children. After mounting, prefer `add_child*`; changing the list directly is
    /// noticed by the id signature, but not by the marks.
    pub children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    /// The nodes each child claimed in the last layout.
    child_slots: super::child_slots::ChildSlots,
    last_node_id: Option<NodeId>,
    flags: DirtyFlags,
    memo: Option<crate::core::dirty::LayoutMemo>,
    /// (mark counter, children signature) at which the subtree was clean.
    clean_record: crate::core::dirty::SubtreeRecord,
    /// Likewise for "all descendants are idle for `tick`".
    idle_record: crate::core::dirty::SubtreeRecord,
    place_record: crate::core::dirty::SubtreeRecord,
    /// Background, border, shadows and subtree effects of the box.
    box_style: Option<Box<crate::scene::BoxStyle>>,
    /// Cursor over the container and what inherits it.
    cursor: Option<crate::core::cursor::CursorIcon>,
    /// Present while the content exceeds the box on some axis.
    scroller: Option<Box<AutoScroll>>,
    /// A child starts before the box, where nothing scrolls to.
    starts_outside: bool,
    /// Host wake, for the scrollbar fade and the scroll springs.
    wake: Option<ScrollWake>,
    /// The node this container publishes (a named group, a table
    /// row…), if any.
    semantics: Option<Box<Semantics>>,
}

/// The role and accessible name a container publishes, and the reactive
/// source of the name.
#[derive(Debug)]
struct Semantics {
    role: crate::core::accessibility::AccessibilityRole,
    label: Option<String>,
    bind: Option<crate::core::prop::Bind<String>>,
}

impl FlexContainer {
    /// Creates a flex container with the given style and no children.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(style: FlexDivStyle) -> Self {
        Self {
            id: WidgetId::next(),
            style,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            child_slots: Default::default(),
            last_node_id: None,
            flags: DirtyFlags::new(),
            memo: None,
            clean_record: crate::core::dirty::SubtreeRecord::new(),
            idle_record: crate::core::dirty::SubtreeRecord::new(),
            place_record: crate::core::dirty::SubtreeRecord::new(),
            box_style: None,
            cursor: None,
            scroller: None,
            starts_outside: false,
            wake: None,
            semantics: None,
        }
    }

    /// Publishes the container as a group with this accessible name
    /// (`role=group`), so two copies of the same form or toolbar are told
    /// apart by the group they sit in. `label` may be a plain string or a
    /// graph `Signal<String>`/`Computed`. Without it the container publishes
    /// no node, as before.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_group_label(mut self, label: impl Into<crate::core::prop::Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        let bind = bind.map(|b| b.marking(self.flags.clone(), Dirty::PAINT));
        if let (Some(bind), Some(wake)) = (&bind, &self.wake) {
            bind.set_wake(wake.clone());
        }
        let role = self
            .semantics
            .as_deref()
            .map_or(crate::core::accessibility::AccessibilityRole::Group, |s| {
                s.role
            });
        self.semantics = Some(Box::new(Semantics {
            role,
            label: Some(label),
            bind,
        }));
        self
    }

    /// Publishes the container with this role (`Table`, `Row`…), named
    /// by [`with_group_label`](Self::with_group_label) when that is given too.
    pub fn with_accessible_role(
        mut self,
        role: crate::core::accessibility::AccessibilityRole,
    ) -> Self {
        match self.semantics.as_deref_mut() {
            Some(s) => s.role = role,
            None => {
                self.semantics = Some(Box::new(Semantics {
                    role,
                    label: None,
                    bind: None,
                }))
            }
        }
        self
    }

    /// The accessible name of the group, when the container is one.
    pub fn group_label(&self) -> Option<&str> {
        self.semantics.as_deref().and_then(|s| s.label.as_deref())
    }

    /// Applies a pending group name; true when it changed.
    fn sync_group_label(&mut self) -> bool {
        let Some(s) = self.semantics.as_deref_mut() else {
            return false;
        };
        let Some(label) = s.bind.as_ref().and_then(crate::core::prop::Bind::take) else {
            return false;
        };
        if s.label.as_deref() == Some(label.as_str()) {
            return false;
        }
        s.label = Some(label);
        self.flags.mark(Dirty::PAINT);
        true
    }

    /// How far the content is scrolled, `(x, y)` in dp; `(0, 0)`
    /// while nothing overflows or the style does not scroll.
    pub fn scroll_offset(&self) -> (f32, f32) {
        self.scroller
            .as_ref()
            .map_or((0.0, 0.0), |s| s.scroll.offset())
    }

    /// `true` when the content currently exceeds the box on some
    /// axis and the container scrolls it.
    pub fn is_scrolling(&self) -> bool {
        self.scroller
            .as_ref()
            .is_some_and(|s| s.scroll.can_scroll())
    }

    /// Whether the style asks the container to scroll its excess.
    fn scrolls(&self) -> bool {
        matches!(self.style.overflow, Overflow::Auto | Overflow::Scroll)
    }

    /// In a layout, compares the children's boxes with the
    /// container's. Content outside the box on an axis turns scrolling on for
    /// that axis; content that fits again drops the state. Boxes already carry
    /// the current paint shift, so the shift is added back before measuring.
    fn measure_overflow(&mut self, boxes: &LayoutBoxes) {
        let Some(own) = boxes.get(&self.id).copied() else {
            return;
        };
        let (shift_x, shift_y) = self
            .scroller
            .as_ref()
            .map_or((0.0, 0.0), |s| s.scroll.visual_offset());
        let (mut right, mut bottom) = (0.0_f32, 0.0_f32);
        let mut outside = false;
        for child in &self.children {
            if let Some(r) = boxes.get(&child.id()) {
                outside |= r.x - own.x + shift_x < -0.5 || r.y - own.y + shift_y < -0.5;
                right = right.max(r.x + r.width - own.x + shift_x);
                bottom = bottom.max(r.y + r.height - own.y + shift_y);
            }
        }
        if std::mem::replace(&mut self.starts_outside, outside) != outside {
            self.flags.mark(Dirty::PAINT);
        }
        let horizontal = right > own.width + 0.5;
        let vertical = bottom > own.height + 0.5;
        if !horizontal && !vertical {
            // Everything fits: back to a plain container, unless a spring is
            // still bringing the offset home.
            if self
                .scroller
                .as_ref()
                .is_some_and(|s| s.scroll.offset() != (0.0, 0.0) || s.scroll.is_animating())
            {
                if let Some(s) = &mut self.scroller {
                    s.scroll.set_horizontal(false);
                    s.scroll.set_vertical(false);
                    s.scroll
                        .set_extents((own.width, own.height), (right, bottom));
                    s.bounds = own;
                }
                self.flags.mark(Dirty::PAINT);
            } else if self.scroller.take().is_some() {
                self.flags.mark(Dirty::PAINT);
            }
            return;
        }
        if self.scroller.is_none() {
            // It no longer ignores its place: the answers kept are dropped.
            self.flags.mark(Dirty::PAINT);
        }
        let s = self
            .scroller
            .get_or_insert_with(|| Box::new(AutoScroll::new(horizontal, vertical)));
        s.scroll.set_horizontal(horizontal);
        s.scroll.set_vertical(vertical);
        s.bounds = own;
        if s.scroll
            .set_extents((own.width, own.height), (right, bottom))
        {
            self.flags.mark(Dirty::PAINT);
        }
    }

    /// Scrolls to the descendant that asked to be seen, once its box is
    /// known. Boxes carry the paint shift, so it is added back. Returns
    /// whether the offset changed.
    fn reveal_pending(&mut self, boxes: &LayoutBoxes) -> bool {
        let Some(s) = &mut self.scroller else {
            return false;
        };
        let Some(r) = s.reveal.take().and_then(|id| boxes.get(&id)) else {
            return false;
        };
        let (shift_x, shift_y) = s.scroll.visual_offset();
        let moved = s.scroll.reveal(LayoutRect::new(
            r.x - s.bounds.x + shift_x,
            r.y - s.bounds.y + shift_y,
            r.width,
            r.height,
        ));
        if moved {
            self.after_scroll();
        }
        moved
    }

    /// The offset changed: repaint and show the scrollbar.
    fn after_scroll(&mut self) {
        if let Some(s) = &mut self.scroller {
            s.bar.show(&s.style, self.wake.as_ref());
            s.marks.mark(&self.flags, Dirty::PAINT);
        }
    }

    /// Runs `ask` over the children, whose answers this container's own
    /// scroll does not change.
    fn ask_children(&self, ask: impl FnOnce(&Self) -> bool) -> bool {
        match &self.scroller {
            Some(s) => s.marks.inside(|| ask(self)),
            None => ask(self),
        }
    }

    fn owns(&self, target: WidgetId) -> bool {
        super::subtree_owns(self.id, &self.children, target)
    }

    /// Scrollbar pointer interaction (thumb drag, track click), like the
    /// scroll view's. `None` when the event is not for the bar.
    fn scrollbar_pointer(&mut self, target: WidgetId, event: &DomEvent) -> Option<EventResponse> {
        let owns = self.owns(target);
        let wake = self.wake.clone();
        let s = self.scroller.as_mut()?;
        let track = s.bounds;
        let response = match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                if !track.contains_point(x, y)
                    || ScrollbarInteraction::hit(&s.scroll, track, &s.style, x, y).is_none()
                    || !owns
                {
                    s.bar.take_click();
                    return None;
                }
                s.bar
                    .pointer_down(&mut s.scroll, track, &s.style, x, y, &NoSnap);
                s.bar.show(&s.style, wake.as_ref());
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } if s.bar.is_dragging() => {
                if s.bar.pointer_move(&mut s.scroll, track, &s.style, x, y) {
                    s.bar.show(&s.style, wake.as_ref());
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { button: 0, .. } if s.bar.is_dragging() => {
                s.bar.pointer_up();
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel if s.bar.is_dragging() => {
                s.bar.pointer_up();
                s.bar.take_click();
                EventResponse::Handled
            }
            DomEventKind::Click if owns && s.bar.take_click() => EventResponse::Consumed,
            _ => return None,
        };
        self.flags.mark(Dirty::PAINT);
        Some(response)
    }

    /// One pass of the wheel chain: the children first, then this container.
    fn wheel_pass(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if !matches!(event.kind, DomEventKind::Wheel { .. }) {
            return EventResponse::Ignored;
        }
        let id = self.id;
        let children = &mut self.children;
        let res = WheelClaim::offer_children(id, target, || {
            for child in children.iter_mut() {
                let res = child.dispatch_event_to_target(target, event, rect);
                if res != EventResponse::Ignored {
                    return res;
                }
            }
            EventResponse::Ignored
        });
        if res != EventResponse::Ignored {
            return res;
        }
        let Some(s) = self.scroller.as_mut() else {
            return EventResponse::Ignored;
        };
        // Only when the hit-test target is this container or inside it.
        let scrolled = WheelClaim::new(self.id, &self.children, target, s.bounds, event)
            .is_some_and(|claim| s.scroll.take_wheel(claim));
        if scrolled {
            self.after_scroll();
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }

    /// The pointer cursor over the container and over the
    /// descendants that have no cursor of their own (CSS `cursor`
    /// inheritance). A container with a cursor also takes part in the hit
    /// test, so its empty area shows the cursor too (like a CSS box); without
    /// one it stays transparent to the pointer, as before.
    pub fn with_cursor(mut self, cursor: crate::core::cursor::CursorIcon) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Replaces (or with `None` removes) the container's cursor. The
    /// next frame rebuilds the hit boxes.
    pub fn set_cursor(&mut self, cursor: Option<crate::core::cursor::CursorIcon>) {
        if self.cursor != cursor {
            self.cursor = cursor;
            self.flags.mark(Dirty::PAINT);
        }
    }

    /// The container's own cursor, if any.
    pub fn cursor(&self) -> Option<crate::core::cursor::CursorIcon> {
        self.cursor
    }

    /// Paints the container's box with `style` (backgrounds,
    /// gradients, border, shadows) and applies its subtree effects (filters,
    /// blend mode, mask, opacity) to the container and its children. Without
    /// a style the container paints nothing, as before.
    pub fn with_box_style(mut self, style: crate::scene::BoxStyle) -> Self {
        self.box_style = Some(Box::new(style));
        self
    }

    /// Replaces (or with `None` removes) the box style and marks the
    /// container for repaint.
    pub fn set_box_style(&mut self, style: Option<crate::scene::BoxStyle>) {
        self.box_style = style.map(Box::new);
        self.flags.mark(Dirty::PAINT);
    }

    /// The box style, if any.
    pub fn box_style(&self) -> Option<&crate::scene::BoxStyle> {
        self.box_style.as_deref()
    }

    /// Summarizes the children's ids: changes when the list changes, even without a mark.
    fn children_signature(&self) -> u64 {
        crate::core::dirty::RetainedContainer::children_key(&self.children)
    }

    /// Horizontal flex container (a row).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn row() -> Self {
        Self::new(FlexDivStyle::row())
    }

    /// Vertical flex container (a column).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn col() -> Self {
        Self::new(FlexDivStyle::col())
    }

    /// Fixed id (for example `WidgetId::from_key`), so a rebuilt
    /// container is the same piece to focus, gestures and diagnostics.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.id = id;
        self
    }

    /// Adds a child and returns the container.
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }

    /// Adds a child and marks the layout dirty.
    pub fn add_child(&mut self, child: impl Widget + 'static) {
        self.children.push(Box::new(child));
        self.flags.mark(Dirty::LAYOUT);
    }

    /// Adds an already boxed child and marks the layout dirty.
    pub fn add_child_box(&mut self, child: Box<dyn Widget>) {
        self.children.push(child);
        self.flags.mark(Dirty::LAYOUT);
    }

    /// Adds an already boxed child and returns the container.
    pub fn with_child_box(mut self, child: Box<dyn Widget>) -> Self {
        self.children.push(child);
        self
    }
}

impl Widget for FlexContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        // Scrolling needs no hit box of its own (pointer moves over its gaps
        // stay as cheap as the hit test): a wheel over a gap targets the
        // scroll area around it, whose children get the wheel as "below the
        // target" (`WheelClaim::offer_children`), so this one can claim it.
        self.cursor.is_some()
    }

    fn clips_children(&self) -> bool {
        match self.style.overflow {
            Overflow::Visible => false,
            Overflow::Hidden | Overflow::Scroll => true,
            // While the children fit there is nothing to cut, and a shadow
            // or a glow at the edge keeps its whole reach.
            Overflow::Auto => self.scroller.is_some() || self.starts_outside,
        }
    }

    fn child_paint_offset(&self) -> (f32, f32) {
        self.scroller
            .as_ref()
            .map_or((0.0, 0.0), |s| s.scroll.paint_offset())
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        for child in &mut self.children {
            super::place_child(child.as_mut(), boxes);
        }
        if let (Some(s), Some(own)) = (&mut self.scroller, boxes.get(&self.id)) {
            s.bounds = *own;
        }
    }

    /// The overflow is measured here, on the boxes of the layout: those of a
    /// paint went through the transforms, and a card that turns or grows
    /// for a moment is not content to scroll to.
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        for child in &mut self.children {
            again |= super::prepare_child(child.as_mut(), boxes);
        }
        if self.scrolls() {
            self.measure_overflow(boxes);
            if !again {
                again = self.reveal_pending(boxes);
            }
        } else if self.scroller.take().is_some() {
            self.flags.mark(Dirty::PAINT);
        }
        again
    }

    /// A container that scrolls brings the target into its box, after the
    /// scroll areas inside it did the same.
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        let inside = self.children.iter_mut().fold(false, |found, child| {
            child.request_keyboard_reveal(target) | found
        });
        let Some(s) = &mut self.scroller else {
            return inside;
        };
        let owns = |child: &dyn Widget| super::find_widget(child, target).is_some();
        if !self.children.iter().any(|child| owns(child.as_ref())) {
            return inside;
        }
        s.reveal = Some(target);
        // Resolved in `prepare_layout`, which runs only on a layout pass.
        self.flags.mark(Dirty::LAYOUT);
        true
    }

    fn set_wakeup_notifier(&mut self, wakeup: ScrollWake) {
        if let Some(s) = self.semantics.as_deref() {
            crate::core::prop::Bind::wake(s.bind.as_ref(), &wakeup);
        }
        self.wake = Some(wakeup.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if let Some(s) = &mut self.scroller {
            s.scroll.set_reduced_motion(reduced);
        }
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.scroller.as_ref().is_some_and(|s| s.bar.is_dragging()) {
            return Some(self.id);
        }
        self.children
            .iter()
            .find_map(|child| child.active_capture_widget())
    }

    /// A scrolling container orders its scrollbar above its content.
    fn is_stacking_context(&self) -> bool {
        self.scroller.is_some()
    }

    /// The scrollbar covers the content but stays in the base layer: a
    /// sibling painted later (a panel over the container) covers it.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(s) = &self.scroller {
            if s.scroll.can_scroll() {
                paint_scrollbars(&s.scroll, rect, clip, theme, &s.style, &s.bar, instances);
            }
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if self.scroller.is_some() {
            if let Some(response) = self.scrollbar_pointer(target, event) {
                return response;
            }
            match event.kind {
                DomEventKind::Wheel { .. } => {
                    return chain_wheel(|| self.wheel_pass(target, event, rect));
                }
                DomEventKind::ScrollEnd {
                    velocity_x,
                    velocity_y,
                } => {
                    let children = &mut self.children;
                    let child = WheelClaim::offer_children(self.id, target, || {
                        for c in children.iter_mut() {
                            let child = c.dispatch_event_to_target(target, event, rect);
                            if child != EventResponse::Ignored {
                                return child;
                            }
                        }
                        EventResponse::Ignored
                    });
                    let (vx, vy) = WheelClaim::end_velocity(
                        self.id,
                        &self.children,
                        target,
                        (velocity_x, velocity_y),
                    );
                    let mine = self
                        .scroller
                        .as_mut()
                        .is_some_and(|s| s.scroll.end_gesture(vx, vy, &NoSnap));
                    if mine {
                        self.after_scroll();
                    }
                    return child;
                }
                _ => {}
            }
        }
        if self.id == target {
            let response = self.handle_event(event, rect);
            if response != EventResponse::Ignored {
                self.flags.mark(Dirty::PAINT);
            }
            return response;
        }
        for child in &mut self.children {
            let res = child.dispatch_event_to_target(target, event, rect);
            if res != EventResponse::Ignored {
                self.on_child_event_handled(rect);
                return res;
            }
        }
        EventResponse::Ignored
    }

    fn cursor_at(
        &self,
        _point: crate::core::coords::LogicalPoint,
        _rect: LayoutRect,
    ) -> Option<crate::core::cursor::CursorIcon> {
        self.cursor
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
        self.ask_children(|this| {
            this.clean_record.holds(
                &this.children,
                this.children_signature(),
                "clean",
                |child| child.retained_layout() && child.layout_clean(),
            )
        })
    }

    /// A container that scrolls keeps its own place and moves its children.
    fn ignores_position(&self) -> bool {
        self.scroller.is_none()
            && self.place_record.holds(
                &self.children,
                self.children_signature(),
                "position",
                |child| child.ignores_position(),
            )
    }

    /// The scrollbar is painted by `render_raised`, and every change to it
    /// (offset, fade, pointer) marks `PAINT` explicitly, so a scrolling
    /// container without a box style stays a pure arrangement node: otherwise
    /// the scheduler would mark it on every tick a descendant animates
    ///, repainting the whole screen while a button hovers.
    fn paints_self(&self) -> bool {
        self.box_style.is_some()
    }

    fn paint_effects(&self) -> Option<&std::sync::Arc<crate::scene::GroupEffects>> {
        self.box_style.as_ref().and_then(|s| s.group_effects())
    }

    fn paint_subtree_cacheable(&self) -> bool {
        true
    }

    fn tick_idle(&self) -> bool {
        if self.flags.needs_tick() {
            return false;
        }
        // A new group name is applied by `tick`.
        if self
            .semantics
            .as_deref()
            .and_then(|s| s.bind.as_ref())
            .is_some_and(crate::core::prop::Bind::has_pending)
        {
            return false;
        }
        if self
            .scroller
            .as_ref()
            .is_some_and(|s| s.scroll.is_animating() || s.bar.waiting())
        {
            return false;
        }
        // The record is keyed by the mark counter, which every mark, every
        // global invalidation and every wake advance, so a `true` here
        // cannot outlive a change (debug builds check it).
        self.ask_children(|this| {
            this.idle_record
                .holds(&this.children, this.children_signature(), "idle", |child| {
                    child.dirty_flags().is_some() && child.tick_idle()
                })
        })
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.sync_group_label();
        let children = &mut self.children;
        let mut tick = || {
            children
                .iter_mut()
                .fold(false, |on, child| tick_child(child.as_mut(), dt) | on)
        };
        active |= match &self.scroller {
            Some(s) => s.marks.inside(tick),
            None => tick(),
        };
        if let Some(s) = &mut self.scroller {
            let before = s.scroll.visual_offset();
            let moving = s.scroll.tick(dt, &NoSnap);
            let reduced = s.scroll.reduced_motion();
            let bar = s.bar.tick(dt, &s.style, reduced);
            if before != s.scroll.visual_offset() {
                self.after_scroll();
            } else if bar {
                s.marks.mark(&self.flags, Dirty::PAINT);
            }
            active |= moving || bar;
        }
        if !active {
            self.flags.settle_tick();
        }
        active
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync_group_label();
        // A clean subtree (no mark, every descendant retained) keeps the nodes
        // it had; neither it nor its children are asked again.
        let key = self.children_signature();
        if self.layout_clean() {
            if let Some(node) =
                crate::core::dirty::LayoutMemo::recall(&self.memo, engine, ctx, &self.style, key)
            {
                self.last_node_id = Some(node);
                return node;
            }
        }
        let start = engine.slot_cursor();
        // When only some children changed (the record holds in all but
        // cleanliness), the clean ones get their nodes back without being
        // asked: one changed chip no longer makes its 199 siblings compare
        // their styles.
        let partial = !self.flags.is_dirty(Dirty::LAYOUT)
            && crate::core::dirty::LayoutMemo::holds(&self.memo, engine, ctx, &self.style, key);
        self.child_slots.lay_out(
            &mut self.children,
            &mut self.child_node_ids,
            partial,
            engine,
            ctx,
        );

        let parent_node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());

        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.last_node_id = Some(parent_node);
        self.memo = Some(crate::core::dirty::LayoutMemo::record(
            engine,
            start,
            parent_node,
            ctx,
            &self.style,
            key,
        ));
        self.flags.clear(Dirty::LAYOUT);
        parent_node
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let _ = theme;
        if let Some(style) = &self.box_style {
            // A bare box: transparent, square, no border; the style fills it.
            let base = GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: clip.to_array(),
                ..Default::default()
            };
            if !style.is_plain_box() {
                style.paint(base, instances);
            }
        }
    }

    /// The page keys reach a container that scrolls only as the scroll
    /// actions of assistive technology: it takes no keyboard focus.
    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        let DomEventKind::KeyDown { key_code, .. } = event.kind else {
            return EventResponse::Ignored;
        };
        let key = KeyCode::from_vk(key_code)
            .filter(|key| matches!(key, KeyCode::PageUp | KeyCode::PageDown));
        let moved = match (key, &mut self.scroller) {
            (Some(key), Some(s)) => s.scroll.handle_key(key),
            _ => false,
        };
        if !moved {
            return EventResponse::Ignored;
        }
        self.after_scroll();
        EventResponse::Consumed
    }

    /// The node the app asked for, or, while the content exceeds the box, a
    /// group; then with the offsets and their range. A container that neither
    /// has a name or role nor scrolls stays out of the tree.
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<crate::core::accessibility::AccessibleNode> {
        use crate::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleScroll};
        let semantics = self.semantics.as_deref();
        let scroll = self
            .scroller
            .as_ref()
            .filter(|s| s.scroll.can_scroll())
            .map(|s| {
                let ((x, y), (x_max, y_max)) = (s.scroll.offset(), s.scroll.max_offset());
                AccessibleScroll { x, x_max, y, y_max }
            });
        if semantics.is_none() && scroll.is_none() {
            return None;
        }
        let role = semantics.map_or(AccessibilityRole::Group, |s| s.role);
        let mut node = AccessibleNode::new(self.id, role, rect);
        node.label = semantics.and_then(|s| s.label.clone());
        node.scroll = scroll;
        Some(node)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }
    // Semantic children are exactly `children()`: visit without a Vec.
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

impl std::fmt::Debug for FlexContainer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlexContainer")
            .field("id", &self.id)
            .field("style", &self.style)
            .field("children", &self.children)
            .field("box_style", &self.box_style)
            .field("cursor", &self.cursor)
            .field("scroller", &self.scroller)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod r79_group_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::core::accessibility::AccessibilityRole;
    use crate::core::graph::Signal;

    fn rect() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 200.0, 100.0)
    }

    #[test]
    fn a_plain_container_publishes_no_node() {
        assert!(FlexContainer::col().accessibility_node(rect()).is_none());
    }

    #[test]
    fn a_named_container_is_a_group_with_that_name() {
        let node = FlexContainer::col()
            .with_group_label("Outlined")
            .accessibility_node(rect())
            .expect("a group node");
        assert_eq!(node.role, AccessibilityRole::Group);
        assert_eq!(node.label.as_deref(), Some("Outlined"));
        assert_eq!(node.bounds, rect());
    }

    #[test]
    fn a_container_can_publish_a_table_row() {
        let node = FlexContainer::row()
            .with_accessible_role(AccessibilityRole::Row)
            .accessibility_node(rect())
            .expect("a row node");
        assert_eq!(node.role, AccessibilityRole::Row);
        assert_eq!(node.label, None);
    }

    #[test]
    fn the_group_name_follows_its_signal() {
        let name = Signal::new("Outlined".to_owned());
        let mut c = FlexContainer::col().with_group_label(name);
        assert_eq!(c.group_label(), Some("Outlined"));
        name.set("Filled".to_owned());
        assert!(!c.tick_idle(), "a pending name keeps the container awake");
        c.tick(0.016);
        assert_eq!(c.group_label(), Some("Filled"));
        let node = c.accessibility_node(rect()).expect("node");
        assert_eq!(node.label.as_deref(), Some("Filled"));
    }
}

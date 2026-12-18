//! Routing of the drag session ([`crate::core::drag_drop`]): who is under
//! the pointer, who takes the payload, the drop, the end and the keyboard
//! walk. Nothing here runs unless a session is active.

use super::*;
use crate::core::drag_drop::{self, DragEffect, DragMode};
use crate::core::keyboard::vk;
use crate::js::events::DomEventKind;

/// Asks every widget with a box, in tree order, whether it takes the
/// payload (the session lists the ones that accept).
fn survey(widget: &mut dyn Widget, box_map: &HashMap<WidgetId, LayoutRect>) {
    if let Some(&rect) = box_map.get(&widget.id()) {
        if !rect.is_empty() {
            let event = DomEvent::with_coords(
                DomEventKind::DragOver,
                rect.x + rect.width * 0.5,
                rect.y + rect.height * 0.5,
            );
            widget.handle_event(&event, rect);
        }
    }
    widget.visit_children_mut(&mut |child| survey(child, box_map));
}

impl InteractionManager {
    /// Whether this manager routes the session in progress. The manager
    /// whose tree holds the source takes an unrouted session, whether or
    /// not the source has a layout box (a source scrolled out of a
    /// virtual list has none and still owns its drag).
    ///
    /// `ending` is set by the events that end a session (the release of
    /// the primary button, Escape, a cancelled interaction). At one of
    /// those an unrouted session whose source this tree does not hold is
    /// taken too when its input is this manager's: a pointer drag while
    /// this manager has the press in progress, a keyboard drag at the
    /// manager that got the key. The manager of the source's tree takes
    /// the session at its first event, so one still unrouted here has a
    /// source that left its tree, and nobody else would end it.
    fn owns_drag(&mut self, root: &dyn Widget, ending: bool) -> bool {
        let Some(serial) = drag_drop::serial() else {
            return false;
        };
        if self.drag_session == serial {
            return true;
        }
        let held = drag_drop::drag_source()
            .is_some_and(|source| crate::core::widget::find_widget(root, source).is_some());
        let orphan = ending
            && match drag_drop::drag_mode() {
                Some(DragMode::Pointer) => self.pointer_state != PointerState::Idle,
                Some(DragMode::Keyboard) => true,
                None => false,
            };
        if !held && !orphan {
            return false;
        }
        match drag_drop::claim() {
            Some(serial) => {
                self.drag_session = serial;
                self.drag_elsewhere = false;
                true
            }
            None => false,
        }
    }

    fn drag_leave(
        target: WidgetId,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        if let Some(&rect) = box_map.get(&target) {
            Self::dispatch_to_widget(root, target, &DomEvent::new(DomEventKind::DragLeave), rect);
        }
    }

    /// Moves the session from the target `prev` to `next`: the old one
    /// leaves, the new one enters. Returns whether anything changed.
    fn drag_retarget(
        prev: Option<(WidgetId, DragEffect)>,
        next: Option<(WidgetId, DragEffect)>,
        at: LogicalPoint,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if prev.map(|t| t.0) == next.map(|t| t.0) {
            drag_drop::set_target(next);
            return prev != next;
        }
        if let Some((old, _)) = prev {
            Self::drag_leave(old, root, box_map);
        }
        drag_drop::set_target(next);
        if let Some((new, _)) = next {
            if let Some(&rect) = box_map.get(&new) {
                let event = DomEvent::with_coords(DomEventKind::DragEnter, at.x, at.y)
                    .with_held_modifiers();
                Self::dispatch_to_widget(root, new, &event, rect);
            }
        }
        true
    }

    /// Routes the drag in progress over this window's tree with the pointer
    /// at `pos`: the widget under it and its ancestors are asked with
    /// `DragOver`, and the innermost that accepts becomes the target
    /// (`DragLeave` to the previous one, `DragEnter` to the new one).
    ///
    /// The manager calls it for its own pointer; a host calls it on the
    /// window under the pointer when a drag crosses windows. Returns whether
    /// the target or its effect changed. Does nothing without a session.
    ///
    /// A point outside the window ([`Self::set_window_bounds`]) is not over
    /// it: that is [`Self::drag_exit`]. The target's
    /// [`DropHint`](drag_drop::DropHint) is kept with it; a change of hint
    /// counts as a change. Routing a session the host drives is the host's
    /// word on it: it is no longer stale.
    pub fn drag_over(
        &mut self,
        pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !drag_drop::drag_active() {
            return false;
        }
        // The manager never routes a hosted session for its own pointer:
        // this is the host.
        drag_drop::renew_host_drag();
        if !self.in_window(pos, root.id(), box_map) {
            return self.drag_exit(root, box_map);
        }
        let prev = drag_drop::target();
        let prev_hint = drag_drop::drag_hint();
        drag_drop::begin_probe(pos, root.id());
        if let Some((id, rect)) = Self::hit_test(boxes, pos).map(|hit| (hit.id, hit.rect)) {
            let event =
                DomEvent::with_coords(DomEventKind::DragOver, pos.x, pos.y).with_held_modifiers();
            Self::dispatch_to_widget(root, id, &event, rect);
        }
        let answer = drag_drop::take_probe();
        let next = answer.map(|(id, effect, _)| (id, effect));
        let hint = answer.and_then(|(_, _, hint)| hint);
        let changed = Self::drag_retarget(prev, next, pos, root, box_map);
        drag_drop::set_hint(hint);
        changed || prev_hint != drag_drop::drag_hint()
    }

    /// The pointer of the drag in progress is not over this window: a
    /// target in this tree leaves. Hosts call it on every window but the
    /// one under the pointer. Returns whether the window has to repaint (a
    /// target left or the preview was here).
    pub fn drag_exit(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !drag_drop::drag_active() {
            return false;
        }
        let preview_left = drag_drop::clear_pointer_root(root.id());
        match drag_drop::target() {
            Some((old, _)) if box_map.contains_key(&old) => {
                Self::drag_leave(old, root, box_map);
                drag_drop::set_target(None);
                true
            }
            _ => preview_left,
        }
    }

    /// Releases the drag in progress on this window at `pos`: routes it once
    /// more and delivers `Drop` to the target. A host calls it on the window
    /// under the pointer when the release happens outside the source's
    /// window; the source's own manager then ends the session. Returns
    /// whether a target took the drop.
    pub fn drag_drop_at(
        &mut self,
        pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !drag_drop::drag_active() || drag_drop::dropped() {
            return false;
        }
        self.drag_over(pos, boxes, root, box_map);
        Self::deliver_drop(pos, root, box_map)
    }

    /// The window's area, in its logical pixels. A drag whose pointer is
    /// past it is outside the window: targets leave, and a release there is
    /// `DragEnd::outside`. Hosts set it on every layout; without it the
    /// root's box stands in, which is the window only when the root fills
    /// it.
    pub fn set_window_bounds(&mut self, bounds: LayoutRect) {
        self.window_bounds = Some(bounds);
    }

    /// The window's area ([`Self::set_window_bounds`]), if the host gave it.
    pub fn window_bounds(&self) -> Option<LayoutRect> {
        self.window_bounds
    }

    /// Whether `pos` is in the window: its bounds, or the box of the root
    /// `root` when the host gave none.
    fn in_window(
        &self,
        pos: LogicalPoint,
        root: WidgetId,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        self.window_bounds
            .or_else(|| box_map.get(&root).copied())
            .is_none_or(|window| window.contains_point(pos.x, pos.y))
    }

    /// Tells this manager that the pointer of the drag it routes is not over
    /// its window: over another window of the app (the host routes it there
    /// with [`Self::drag_over`]) or over none ([`Self::set_drag_outside`]).
    /// While set, the manager asks nothing of its own tree. Without a word
    /// from the host, a release outside this window
    /// ([`Self::set_window_bounds`]) is `DragEnd::outside`. The end of the session clears it.
    pub fn set_drag_elsewhere(&mut self, elsewhere: bool) {
        self.drag_elsewhere = elsewhere;
    }

    /// Tells this manager that the host found the pointer of the drag it
    /// routes over no window of the app: a release then ends the session
    /// with `DragEnd::outside`. The end of the session clears it.
    pub fn set_drag_outside(&mut self, outside: bool) {
        self.drag_outside = outside;
    }

    /// Whether the host found the pointer of the routed drag over no window.
    pub fn drag_outside(&self) -> bool {
        self.drag_outside
    }

    /// Whether the pointer of the routed drag is over another window.
    pub fn drag_elsewhere(&self) -> bool {
        self.drag_elsewhere
    }

    /// `Drop` to the current target, when it is in this tree. A target that
    /// ignores it is no target any more.
    fn deliver_drop(
        pos: LogicalPoint,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        let Some((target, _)) = drag_drop::target() else {
            return false;
        };
        let Some(&rect) = box_map.get(&target) else {
            return false;
        };
        let event = DomEvent::with_coords(DomEventKind::Drop, pos.x, pos.y).with_held_modifiers();
        if Self::dispatch_to_widget(root, target, &event, rect) == EventResponse::Ignored {
            Self::drag_leave(target, root, box_map);
            drag_drop::set_target(None);
            return false;
        }
        drag_drop::mark_dropped();
        crate::core::feedback::request_feedback(crate::core::feedback::FeedbackKind::Drop);
        true
    }

    /// Ends the session this manager routes: a target that did not get the
    /// drop leaves, the source hears `DragEnd` with the outcome.
    fn finish_drag(
        &mut self,
        cancelled: bool,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        let dropped = drag_drop::dropped();
        if !dropped {
            if let Some((target, _)) = drag_drop::target() {
                Self::drag_leave(target, root, box_map);
                drag_drop::set_target(None);
            }
        }
        let pointer = drag_drop::drag_mode() == Some(DragMode::Pointer);
        let position = if pointer {
            self.drag_pointer
        } else {
            drag_drop::drag_position().unwrap_or_default()
        };
        // Released over no window of the app: the host says so, or, with no
        // word of another window, outside this one.
        let outside = pointer
            && !dropped
            && !cancelled
            && (self.drag_outside
                || (!self.drag_elsewhere && !self.in_window(position, root.id(), box_map)));
        // The source hears the end while the session can still be read,
        // with an empty rect when it has no layout box.
        if let Some(source) = drag_drop::drag_source() {
            let end = DomEventKind::DragEnd {
                dropped,
                position,
                outside,
                cancelled: cancelled && !dropped,
            };
            Self::dispatch_to_widget(
                root,
                source,
                &DomEvent::with_coords(end, position.x, position.y),
                box_map.get(&source).copied().unwrap_or_default(),
            );
        }
        drag_drop::end();
        self.drag_session = 0;
        self.drag_elsewhere = false;
        self.drag_outside = false;
        EventResponse::Handled
    }

    /// Cancels the drag this manager routes (the target leaves, the source
    /// hears `DragEnd { cancelled: true, .. }`). Escape, a cancelled pointer
    /// and a window that loses the input do it through
    /// [`Self::cancel_interaction`]. Returns whether a drag was cancelled.
    pub fn cancel_drag(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !drag_drop::drag_active() || !self.owns_drag(root.as_ref(), true) {
            return false;
        }
        self.finish_drag(true, root, box_map);
        true
    }

    /// Session rule: the window of this manager lost the focus or was
    /// hidden (minimised, occluded, closed). Whatever started it, a drag this
    /// manager routes (or whose press or key is this manager's) is
    /// cancelled, and a target of a drag routed elsewhere leaves this tree.
    /// Hosts call it on every such event of every window; they cancel a
    /// session they drive themselves when its window is the one deactivated.
    /// Returns whether the window has to repaint.
    pub fn window_deactivated(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !drag_drop::drag_active() {
            return false;
        }
        let cancelled = self.cancel_drag(root, box_map);
        let left = self.drag_exit(root, box_map);
        cancelled || left
    }

    /// Whether this manager routes the drag in progress.
    pub fn routes_drag(&self) -> bool {
        self.drag_session != 0 && drag_drop::serial() == Some(self.drag_session)
    }

    /// A pointer move while a session is active. `true` when this manager
    /// routes it (the preview follows the pointer, so the window repaints).
    pub(super) fn drag_pointer_moved(
        &mut self,
        pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        if !self.owns_drag(root.as_ref(), false)
            || drag_drop::drag_mode() != Some(DragMode::Pointer)
        {
            return false;
        }
        self.drag_pointer = pos;
        if !self.drag_elsewhere {
            self.drag_over(pos, boxes, root, box_map);
        }
        if !self.touch_input {
            use crate::core::cursor::CursorIcon;
            self.cursor = match drag_drop::drag_effect() {
                Some(DragEffect::Move) => CursorIcon::Grabbing,
                Some(DragEffect::Copy) => CursorIcon::Copy,
                Some(DragEffect::Link) => CursorIcon::Alias,
                None => CursorIcon::NotAllowed,
            };
        }
        true
    }

    /// The primary button was released while a session is active: the drop
    /// goes to the target before the source sees its `PointerUp`.
    pub(super) fn drag_release_drop(
        &mut self,
        pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        self.host_drag_button(false, root, box_map);
        if !self.owns_drag(root.as_ref(), true) || drag_drop::drag_mode() != Some(DragMode::Pointer)
        {
            return false;
        }
        self.drag_pointer = pos;
        if !self.drag_elsewhere && !drag_drop::dropped() {
            self.drag_over(pos, boxes, root, box_map);
            Self::deliver_drop(pos, root, box_map);
        }
        true
    }

    /// After the release reached the source: the session ends.
    pub(super) fn drag_release_end(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if drag_drop::drag_active() && self.owns_drag(root.as_ref(), true) {
            self.finish_drag(false, root, box_map)
        } else {
            EventResponse::Ignored
        }
    }

    /// A press while a keyboard drag is in progress cancels it; a press
    /// while the host drives the session is [`Self::host_drag_button`].
    pub(super) fn drag_pressed(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        self.host_drag_button(true, root, box_map);
        if drag_drop::drag_mode() == Some(DragMode::Keyboard) {
            self.cancel_drag(root, box_map);
        }
    }

    /// Session rule: a pointer button of this window while the host drives
    /// the session. No window of the app sees the buttons while the
    /// operating system drags over it, so the gesture that carried the
    /// session is over and this tree's target leaves. A press cancels the
    /// session at once (the press may start a drag of the app). A release
    /// marks it stale: the host, which may still deliver the drop of that
    /// gesture, cancels it at its idle point unless it spoke since; a
    /// release that finds it stale already cancels it here.
    fn host_drag_button(
        &mut self,
        pressed: bool,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        if !drag_drop::drag_hosted() {
            return;
        }
        let over = drag_drop::mark_host_drag_stale() || pressed;
        self.drag_exit(root, box_map);
        if over {
            drag_drop::end_host_drag();
        }
    }

    /// A keyboard event while a session is active. `Some` when the drag took
    /// it: Escape always cancels; in a keyboard drag Tab, Shift+Tab and the
    /// arrows walk the targets, Enter or Space drop, and no other key
    /// reaches the tree.
    pub(super) fn drag_key(
        &mut self,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> Option<EventResponse> {
        let escape = matches!(
            event.kind,
            DomEventKind::KeyDown { key_code, .. } if key_code == vk::Escape
        );
        if !self.owns_drag(root.as_ref(), escape) {
            return None;
        }
        let keyboard = drag_drop::drag_mode() == Some(DragMode::Keyboard);
        let (key_code, shift) = match event.kind {
            DomEventKind::KeyDown {
                key_code, shift, ..
            } => (key_code, shift),
            DomEventKind::TextInput(_) | DomEventKind::ImePreedit(..) if keyboard => {
                return Some(EventResponse::Consumed);
            }
            _ => return None,
        };
        if key_code == vk::Escape {
            if keyboard {
                self.cancel_drag(root, box_map);
            } else {
                // The source also hears the cancelled press.
                self.cancel_interaction(root, box_map);
            }
            return Some(EventResponse::Consumed);
        }
        if !keyboard {
            return None;
        }
        match key_code {
            vk::Tab => self.drag_step(!shift, root, box_map),
            vk::ArrowRight | vk::ArrowDown => self.drag_step(true, root, box_map),
            vk::ArrowLeft | vk::ArrowUp => self.drag_step(false, root, box_map),
            vk::Enter | vk::Space
                if !crate::js::events::key_is_repeat() && drag_drop::target().is_some() =>
            {
                let pos = drag_drop::drag_position().unwrap_or_default();
                Self::deliver_drop(pos, root, box_map);
                self.finish_drag(false, root, box_map);
            }
            _ => {}
        }
        Some(EventResponse::Consumed)
    }

    /// After a keyboard event: a keyboard drag a widget just started rests
    /// its preview in this window.
    pub(super) fn drag_after_key(&mut self, root: &mut Box<dyn Widget>) {
        if drag_drop::drag_mode() == Some(DragMode::Keyboard)
            && drag_drop::serial() != Some(self.drag_session)
            && self.owns_drag(root.as_ref(), false)
        {
            let at = drag_drop::drag_position().unwrap_or_default();
            drag_drop::set_position(at, root.id());
        }
    }

    /// The keyboard walk: the next (or previous) widget that accepts the
    /// payload becomes the target, wrapping around. Targets are asked in
    /// tree order; the source itself and anything outside an open focus
    /// scope (a modal) are left out.
    fn drag_step(
        &mut self,
        forward: bool,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        let source = drag_drop::drag_source();
        drag_drop::begin_survey();
        survey(root.as_mut(), box_map);
        let mut targets = drag_drop::take_survey();
        targets.retain(|(id, _)| Some(*id) != source && box_map.contains_key(id));
        if let Some(scope) = root.keyboard_focus_scope() {
            if let Some(owner) = crate::core::widget::find_widget(root.as_ref(), scope.owner) {
                targets.retain(|(id, _)| crate::core::widget::find_widget(owner, *id).is_some());
            }
        }
        let count = targets.len();
        if count == 0 {
            return;
        }
        let prev = drag_drop::target();
        let at = prev.and_then(|(id, _)| targets.iter().position(|(t, _)| *t == id));
        let index = match (at, forward) {
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        let Some(&(id, effect)) = targets.get(index) else {
            return;
        };
        let rect = box_map.get(&id).copied().unwrap_or_default();
        let center = LogicalPoint::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        drag_drop::set_position(center, root.id());
        // The new target may publish its zone as it enters
        // (`accept_drag_with` in `DragEnter`): the old hint goes first.
        drag_drop::set_hint(None);
        Self::drag_retarget(prev, Some((id, effect)), center, root, box_map);
        root.request_keyboard_reveal(id);
    }

    /// Paints the preview of the drag in progress into the overlay layer of
    /// the window whose tree is `root`, when the pointer is over that
    /// window. Hosts call it once per scene, after the tree's own overlays;
    /// it returns at once without a session.
    pub fn paint_drag_preview(
        root: &dyn Widget,
        box_map: &HashMap<WidgetId, LayoutRect>,
        theme: &crate::core::theme::ThemeManager,
        viewport: LayoutRect,
        instances: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        text: &mut Vec<crate::core::widget::TextDrawCommand>,
    ) {
        if !drag_drop::drag_active() {
            return;
        }
        let source_here =
            drag_drop::drag_source().is_some_and(|source| box_map.contains_key(&source));
        drag_drop::paint_preview(root.id(), source_here, theme, viewport, instances, text);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::core::drag_drop::{
        accept_drag, drag_active, drag_data, drag_effect, drag_session, drag_snapshot, drag_target,
        drag_threshold_dp, start_drag, start_keyboard_drag, DragData, DragEffects, DragStart,
    };
    use crate::core::widget::FlexContainer;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<String>>>;

    /// A source (starts a drag of `payload`) and/or a target (accepts an
    /// `i32` payload when `accepts`), writing what it hears to the log.
    struct Part {
        id: WidgetId,
        name: &'static str,
        log: Log,
        source: bool,
        accepts: bool,
        effect: DragEffect,
        press: Option<LogicalPoint>,
        /// Answers with this hint.
        hint: Option<LayoutRect>,
    }

    impl std::fmt::Debug for Part {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Part({})", self.name)
        }
    }

    impl Part {
        fn new(id: u64, name: &'static str, log: &Log) -> Self {
            Self {
                id: WidgetId(id),
                name,
                log: log.clone(),
                source: false,
                accepts: false,
                effect: DragEffect::Move,
                press: None,
                hint: None,
            }
        }
        fn say(&self, what: impl std::fmt::Display) {
            self.log.borrow_mut().push(format!("{} {what}", self.name));
        }
        fn start(&self) -> DragStart {
            DragStart::new(DragData::new(7_i32).with_label("Seven")).with_effects(DragEffects::ALL)
        }
    }

    impl Widget for Part {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(
            &mut self,
            _: &mut crate::layout::engine::LayoutEngine,
            _: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            crate::layout::NodeId::PLACEHOLDER
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn is_focusable(&self) -> bool {
            self.source
        }
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            match event.kind {
                DomEventKind::PointerDown { x, y, button: 0 } if self.source => {
                    self.press = Some(LogicalPoint::new(x, y));
                    EventResponse::Consumed
                }
                DomEventKind::PointerMove { x, y } if self.source => {
                    let at = LogicalPoint::new(x, y);
                    if let Some(origin) = self.press {
                        if !drag_active() && origin.distance_to(at) >= drag_threshold_dp() {
                            start_drag(self.id, at, self.start());
                            self.say("start");
                        }
                    }
                    EventResponse::Handled
                }
                DomEventKind::PointerUp { .. } if self.source => {
                    self.press = None;
                    self.say("up");
                    EventResponse::Handled
                }
                DomEventKind::PointerCancel if self.source => {
                    self.press = None;
                    self.say("cancel");
                    EventResponse::Handled
                }
                DomEventKind::KeyDown {
                    key_code: vk::Space,
                    ..
                } if self.source => {
                    let at = LogicalPoint::new(rect.x, rect.y);
                    start_keyboard_drag(self.id, at, self.start());
                    self.say("pick");
                    EventResponse::Consumed
                }
                DomEventKind::DragOver if self.accepts => {
                    let takes = drag_data().is_some_and(|d| d.is::<i32>());
                    let won = takes
                        && match self.hint {
                            Some(area) => crate::core::drag_drop::accept_drag_with(
                                self.id,
                                self.effect,
                                crate::core::drag_drop::DropHint::area(area),
                            ),
                            None => accept_drag(self.id, self.effect),
                        };
                    if won && drag_target() == Some(self.id) {
                        self.say("over");
                    }
                    if takes {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::DragEnter => {
                    // A keyboard step only enters: the zone is told here.
                    if let (true, Some(area)) = (self.accepts, self.hint) {
                        crate::core::drag_drop::accept_drag_with(
                            self.id,
                            self.effect,
                            crate::core::drag_drop::DropHint::area(area),
                        );
                    }
                    self.say("enter");
                    EventResponse::Handled
                }
                DomEventKind::DragLeave => {
                    self.say("leave");
                    EventResponse::Handled
                }
                DomEventKind::Drop => {
                    let value = drag_data().and_then(|d| d.get::<i32>().copied());
                    self.say(format!("drop {value:?} {:?}", drag_effect()));
                    EventResponse::Consumed
                }
                DomEventKind::DragEnd {
                    dropped,
                    position,
                    outside,
                    cancelled,
                } => {
                    let how = if cancelled {
                        " cancelled".to_owned()
                    } else if outside {
                        format!(" outside at {},{}", position.x, position.y)
                    } else {
                        String::new()
                    };
                    self.say(format!("end {dropped}{how}"));
                    EventResponse::Handled
                }
                _ => EventResponse::Ignored,
            }
        }
    }

    struct Window {
        manager: InteractionManager,
        root: Box<dyn Widget>,
        hits: Vec<WidgetHitBox>,
        boxes: HashMap<WidgetId, LayoutRect>,
    }

    impl Window {
        /// A row of parts, each 100 dp wide, in the order given.
        fn new(root_id: u64, parts: Vec<Part>) -> Self {
            let mut boxes = HashMap::new();
            let mut hits = Vec::new();
            let mut root = FlexContainer::row().with_id(WidgetId(root_id));
            let width = 100.0 * parts.len() as f32;
            boxes.insert(WidgetId(root_id), LayoutRect::new(0.0, 0.0, width, 100.0));
            for (index, part) in parts.into_iter().enumerate() {
                let rect = LayoutRect::new(100.0 * index as f32, 0.0, 100.0, 100.0);
                boxes.insert(part.id, rect);
                hits.push(WidgetHitBox {
                    geometry: None,
                    id: part.id,
                    rect,
                    clip: rect,
                    z_layer: 0,
                    is_focusable: part.source,
                });
                root = root.with_child(part);
            }
            Self {
                manager: InteractionManager::new(),
                root: Box::new(root),
                hits,
                boxes,
            }
        }
        fn down(&mut self, x: f32) {
            self.manager.on_pointer_down(
                LogicalPoint::new(x, 50.0),
                0,
                &self.hits,
                &mut self.root,
                &self.boxes,
            );
        }
        fn mv(&mut self, x: f32) -> bool {
            self.manager.on_cursor_moved(
                LogicalPoint::new(x, 50.0),
                &self.hits,
                &mut self.root,
                &self.boxes,
            )
        }
        fn up(&mut self, x: f32) {
            self.manager.on_pointer_up(
                LogicalPoint::new(x, 50.0),
                0,
                &self.hits,
                &mut self.root,
                &self.boxes,
            );
        }
        fn key(&mut self, key_code: u32, shift: bool) -> EventResponse {
            let event = DomEvent::new(DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl: false,
                alt: false,
            });
            self.manager
                .dispatch_keyboard_event(&event, &mut self.root, &self.hits, &self.boxes)
        }
    }

    fn source(id: u64, log: &Log) -> Part {
        let mut part = Part::new(id, "source", log);
        part.source = true;
        part
    }

    fn target(id: u64, name: &'static str, log: &Log) -> Part {
        let mut part = Part::new(id, name, log);
        part.accepts = true;
        part
    }

    fn take(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.borrow_mut())
    }

    #[test]
    fn a_drag_enters_moves_leaves_and_drops_in_order() {
        let log = Log::default();
        let mut copy = target(3, "b", &log);
        copy.effect = DragEffect::Copy;
        let plain = Part::new(4, "plain", &log);
        let mut window = Window::new(1, vec![source(2, &log), copy, plain, target(5, "c", &log)]);
        let signals = drag_session();
        window.down(50.0);
        // Below the threshold nothing starts and no target is asked.
        window.mv(52.0);
        assert!(!drag_active());
        assert!(take(&log).is_empty());
        // Past it the session starts; the source accepts nothing.
        assert!(window.mv(60.0));
        assert!(drag_active() && signals.active.get());
        assert_eq!(take(&log), ["source start"]);
        assert_eq!(drag_target(), None);
        // Over `b`: it is asked, becomes the target and enters.
        window.mv(150.0);
        assert_eq!(take(&log), ["b enter"]);
        assert_eq!(signals.target.get(), Some(WidgetId(3)));
        assert_eq!(signals.effect.get(), Some(DragEffect::Copy));
        window.mv(160.0);
        assert_eq!(take(&log), ["b over"]);
        // Over a widget that takes nothing: `b` leaves.
        window.mv(250.0);
        assert_eq!(take(&log), ["b leave"]);
        assert_eq!(signals.target.get(), None);
        // Over `c` and released there: drop, then the source's release and end.
        window.mv(350.0);
        assert_eq!(take(&log), ["c enter"]);
        window.up(360.0);
        assert_eq!(
            take(&log),
            [
                "c over",
                "c drop Some(7) Some(Move)",
                "source up",
                "source end true"
            ]
        );
        assert!(!drag_active() && !signals.active.get());
        assert_eq!(window.manager.pointer_state, PointerState::Idle);
    }

    #[test]
    fn a_payload_of_another_type_is_not_accepted() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        take(&log);
        // Replace the payload's type: the same target now refuses.
        crate::core::drag_drop::end();
        window.manager.drag_session = 0;
        assert!(start_drag(
            WidgetId(2),
            LogicalPoint::new(60.0, 50.0),
            DragStart::new(DragData::new("text".to_owned()))
        ));
        window.mv(150.0);
        assert_eq!(drag_target(), None);
        window.up(150.0);
        assert_eq!(take(&log), ["source up", "source end false"]);
        assert!(!drag_active());
    }

    #[test]
    fn the_threshold_is_the_managers() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.manager.drag_threshold_dp = 30.0;
        window.down(10.0);
        assert_eq!(drag_threshold_dp(), 30.0);
        window.mv(35.0);
        assert!(!drag_active());
        window.mv(45.0);
        assert!(drag_active());
        window.up(45.0);
        assert!(!drag_active());
    }

    #[test]
    fn escape_and_a_cancelled_interaction_cancel_the_drag() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        take(&log);
        assert_eq!(window.key(vk::Escape, false), EventResponse::Consumed);
        assert_eq!(
            take(&log),
            ["b leave", "source end false cancelled", "source cancel"]
        );
        assert!(!drag_active());
        // The release that follows is an ordinary one.
        window.up(150.0);
        assert!(!take(&log).iter().any(|l| l.contains("drop")));

        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        take(&log);
        window
            .manager
            .cancel_interaction(&mut window.root, &window.boxes);
        assert_eq!(
            take(&log),
            ["b leave", "source end false cancelled", "source cancel"]
        );
        assert!(!drag_active());
    }

    #[test]
    fn a_source_without_a_layout_box_still_ends_its_drag() {
        let log = Log::default();
        // The box goes away before the manager routed the session.
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        assert!(drag_active());
        window.boxes.remove(&WidgetId(2));
        window.up(60.0);
        assert!(!drag_active(), "the release ends the session");
        assert!(take(&log).contains(&"source end false".to_owned()));
        assert_eq!(window.manager.drag_session, 0);

        // The box goes away while the manager routes the session.
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        take(&log);
        window.boxes.remove(&WidgetId(2));
        assert_eq!(window.key(vk::Escape, false), EventResponse::Consumed);
        assert_eq!(take(&log), ["b leave", "source end false cancelled"]);
        assert!(!drag_active());
    }

    #[test]
    fn a_session_whose_source_left_the_tree_ends_at_the_release() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        // The press is this manager's; the widget that starts the drag is
        // in no tree.
        window.down(50.0);
        assert!(start_drag(
            WidgetId(99),
            LogicalPoint::new(50.0, 50.0),
            DragStart::new(DragData::new(7_i32))
        ));
        window.up(150.0);
        assert!(!drag_active(), "the release ends the session");
        assert_eq!(window.manager.drag_session, 0);

        window.down(50.0);
        assert!(start_drag(
            WidgetId(99),
            LogicalPoint::new(50.0, 50.0),
            DragStart::new(DragData::new(7_i32))
        ));
        assert_eq!(window.key(vk::Escape, false), EventResponse::Consumed);
        assert!(!drag_active(), "Escape ends the session");

        window.down(50.0);
        assert!(start_drag(
            WidgetId(99),
            LogicalPoint::new(50.0, 50.0),
            DragStart::new(DragData::new(7_i32))
        ));
        window
            .manager
            .cancel_interaction(&mut window.root, &window.boxes);
        assert!(!drag_active(), "a cancelled interaction ends the session");

        // Without the press, another manager's pointer drag is left alone.
        let mut other = Window::new(10, vec![target(11, "far", &log)]);
        assert!(start_drag(
            WidgetId(99),
            LogicalPoint::new(50.0, 50.0),
            DragStart::new(DragData::new(7_i32))
        ));
        other
            .manager
            .cancel_interaction(&mut other.root, &other.boxes);
        assert!(drag_active());
        crate::core::drag_drop::end();
    }

    #[test]
    fn without_a_session_no_target_is_asked() {
        let log = Log::default();
        let mut plain_source = Part::new(2, "plain", &log);
        plain_source.accepts = true;
        let mut window = Window::new(1, vec![plain_source, target(3, "b", &log)]);
        window.down(50.0);
        window.mv(150.0);
        window.up(150.0);
        window.mv(50.0);
        assert!(take(&log).is_empty(), "no drag event without a session");
        assert!(!drag_active());
        assert_eq!(window.manager.drag_session, 0);
        assert!(drag_snapshot().is_none());
    }

    #[test]
    fn the_keyboard_picks_up_walks_the_targets_and_drops() {
        let log = Log::default();
        let mut window = Window::new(
            1,
            vec![
                source(2, &log),
                target(3, "b", &log),
                Part::new(4, "plain", &log),
                target(5, "c", &log),
            ],
        );
        window.manager.focused_widget = Some(WidgetId(2));
        assert_eq!(window.key(vk::Space, false), EventResponse::Consumed);
        assert_eq!(take(&log), ["source pick"]);
        assert_eq!(drag_snapshot().map(|s| s.mode), Some(DragMode::Keyboard));
        // Tab walks only the widgets that accept, wrapping around.
        window.key(vk::Tab, false);
        assert_eq!(take(&log), ["b enter"]);
        window.key(vk::ArrowRight, false);
        assert_eq!(take(&log), ["b leave", "c enter"]);
        window.key(vk::Tab, false);
        assert_eq!(take(&log), ["c leave", "b enter"]);
        window.key(vk::Tab, true);
        assert_eq!(take(&log), ["b leave", "c enter"]);
        // The focus never left the source and other keys reach nobody.
        assert_eq!(window.manager.focused_widget, Some(WidgetId(2)));
        assert_eq!(window.key(u32::from(b'A'), false), EventResponse::Consumed);
        assert!(take(&log).is_empty());
        // The preview rests on the target.
        assert_eq!(
            drag_snapshot().map(|s| s.position),
            Some(LogicalPoint::new(350.0, 50.0))
        );
        window.key(vk::Enter, false);
        assert_eq!(take(&log), ["c drop Some(7) Some(Move)", "source end true"]);
        assert!(!drag_active());

        // Escape cancels a keyboard drag; so does a press.
        window.key(vk::Space, false);
        window.key(vk::Tab, false);
        take(&log);
        window.key(vk::Escape, false);
        assert_eq!(take(&log), ["b leave", "source end false cancelled"]);
        window.key(vk::Space, false);
        take(&log);
        window.down(250.0);
        assert_eq!(take(&log), ["source end false cancelled"]);
        assert!(!drag_active());
    }

    #[test]
    fn a_drag_crosses_to_another_window_through_the_host_calls() {
        let log = Log::default();
        let mut first = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        let mut second = Window::new(10, vec![target(11, "far", &log)]);
        first.down(50.0);
        first.mv(60.0);
        first.mv(150.0);
        assert_eq!(take(&log), ["source start", "b enter"]);
        // The host finds the pointer over the second window: every other
        // window exits, the one under the pointer is routed.
        first.manager.set_drag_elsewhere(true);
        first.manager.drag_exit(&mut first.root, &first.boxes);
        let at = LogicalPoint::new(20.0, 20.0);
        second
            .manager
            .drag_over(at, &second.hits, &mut second.root, &second.boxes);
        assert_eq!(take(&log), ["b leave", "far enter"]);
        // The source window's own moves ask nothing of its tree meanwhile.
        first.mv(150.0);
        assert!(take(&log).is_empty());
        assert_eq!(drag_target(), Some(WidgetId(11)));
        // The preview belongs to the window under the pointer.
        let theme = crate::core::theme::ThemeManager::default();
        let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let (mut near, mut far, mut text) = (Vec::new(), Vec::new(), Vec::new());
        InteractionManager::paint_drag_preview(
            first.root.as_ref(),
            &first.boxes,
            &theme,
            viewport,
            &mut near,
            &mut text,
        );
        InteractionManager::paint_drag_preview(
            second.root.as_ref(),
            &second.boxes,
            &theme,
            viewport,
            &mut far,
            &mut text,
        );
        assert!(near.is_empty());
        assert_eq!(far.len(), 1);
        assert_eq!(text.len(), 1);
        // Released over the second window: it gets the drop, the source's
        // manager ends the session.
        assert!(second
            .manager
            .drag_drop_at(at, &second.hits, &mut second.root, &second.boxes));
        first.up(150.0);
        assert_eq!(
            take(&log),
            [
                "far over",
                "far drop Some(7) Some(Move)",
                "source up",
                "source end true"
            ]
        );
        assert!(!drag_active());
        assert!(!first.manager.drag_elsewhere());
    }

    #[test]
    fn a_release_outside_every_window_is_outside_and_says_where() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        assert_eq!(take(&log), ["source start", "b enter"]);
        // Past the window's box the drag is over no target and no preview.
        window.mv(500.0);
        assert_eq!(take(&log), ["b leave"]);
        let theme = crate::core::theme::ThemeManager::default();
        let (mut instances, mut text) = (Vec::new(), Vec::new());
        InteractionManager::paint_drag_preview(
            window.root.as_ref(),
            &window.boxes,
            &theme,
            LayoutRect::new(0.0, 0.0, 200.0, 100.0),
            &mut instances,
            &mut text,
        );
        assert!(instances.is_empty() && text.is_empty());
        window.up(520.0);
        let log_now = take(&log);
        assert_eq!(
            log_now.last().map(String::as_str),
            Some("source end false outside at 520,50")
        );
        assert!(!drag_active());

        // Over another window of the app (the host says so) it is not outside.
        window.down(50.0);
        window.mv(60.0);
        window.manager.set_drag_elsewhere(true);
        window.up(520.0);
        assert_eq!(
            take(&log).last().map(String::as_str),
            Some("source end false")
        );
        // Over no window (the host says so), wherever the release lands.
        window.down(50.0);
        window.mv(60.0);
        window.manager.set_drag_elsewhere(true);
        window.manager.set_drag_outside(true);
        window.up(150.0);
        assert_eq!(
            take(&log).last().map(String::as_str),
            Some("source end false outside at 150,50")
        );
        assert!(!window.manager.drag_outside() && !window.manager.drag_elsewhere());
        // Released inside the window over nothing: neither outside nor cancelled.
        let mut window = Window::new(1, vec![source(2, &log), Part::new(3, "plain", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.up(150.0);
        assert_eq!(
            take(&log).last().map(String::as_str),
            Some("source end false")
        );
    }

    #[test]
    fn a_target_hint_follows_the_routing_and_is_painted() {
        let log = Log::default();
        let zone = LayoutRect::new(100.0, 0.0, 50.0, 100.0);
        let mut zoned = target(3, "b", &log);
        zoned.hint = Some(zone);
        let mut window = Window::new(1, vec![source(2, &log), zoned, Part::new(4, "plain", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        assert_eq!(
            crate::core::drag_drop::drag_hint().map(|h| h.rect()),
            Some(zone)
        );
        let theme = crate::core::theme::ThemeManager::default();
        let viewport = LayoutRect::new(0.0, 0.0, 300.0, 100.0);
        let (mut instances, mut text) = (Vec::new(), Vec::new());
        InteractionManager::paint_drag_preview(
            window.root.as_ref(),
            &window.boxes,
            &theme,
            viewport,
            &mut instances,
            &mut text,
        );
        assert_eq!(instances.len(), 2, "the hint under the chip");
        assert_eq!(instances[0].bounds, zone.to_array());
        // Over a widget that takes nothing the hint goes with the target.
        window.mv(250.0);
        assert_eq!(crate::core::drag_drop::drag_hint(), None);
        window.up(250.0);
        assert!(!drag_active());
    }

    #[test]
    fn a_keyboard_step_keeps_the_zone_the_target_tells_as_it_enters() {
        let log = Log::default();
        let zone = LayoutRect::new(100.0, 0.0, 50.0, 100.0);
        let mut zoned = target(3, "b", &log);
        zoned.hint = Some(zone);
        let mut window = Window::new(1, vec![source(2, &log), zoned, target(4, "c", &log)]);
        window.manager.focused_widget = Some(WidgetId(2));
        window.key(vk::Space, false);
        window.key(vk::Tab, false);
        assert_eq!(take(&log), ["source pick", "b enter"]);
        assert_eq!(
            crate::core::drag_drop::drag_hint().map(|h| h.rect()),
            Some(zone)
        );
        // A target without a zone leaves none behind.
        window.key(vk::Tab, false);
        assert_eq!(crate::core::drag_drop::drag_hint(), None);
        window.key(vk::Escape, false);
        assert!(!drag_active());
    }

    #[test]
    fn a_window_that_loses_the_focus_or_hides_cancels_its_drag() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        take(&log);
        assert!(window
            .manager
            .window_deactivated(&mut window.root, &window.boxes));
        assert_eq!(take(&log), ["b leave", "source end false cancelled"]);
        assert!(!drag_active());
        assert!(!window
            .manager
            .window_deactivated(&mut window.root, &window.boxes));

        // A session the host drives: the target here leaves, the session
        // is the host's to end.
        let mut other = Window::new(10, vec![target(11, "far", &log)]);
        assert!(crate::core::drag_drop::start_host_drag(
            LogicalPoint::new(20.0, 20.0),
            DragStart::new(DragData::new(7_i32))
        ));
        other.manager.drag_over(
            LogicalPoint::new(20.0, 20.0),
            &other.hits,
            &mut other.root,
            &other.boxes,
        );
        assert_eq!(take(&log), ["far enter"]);
        assert!(other
            .manager
            .window_deactivated(&mut other.root, &other.boxes));
        assert_eq!(take(&log), ["far leave"]);
        assert!(drag_active());
        assert!(crate::core::drag_drop::end_host_drag());
    }

    #[test]
    fn a_host_session_left_open_by_its_host_ends_with_the_buttons_of_the_app() {
        let log = Log::default();
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        let files = || DragStart::new(DragData::new(7_i32)).with_effects(DragEffects::ALL);
        // Files hovered, then the host lost the end of the drag.
        assert!(crate::core::drag_drop::start_host_drag(
            LogicalPoint::new(150.0, 50.0),
            files()
        ));
        let at = LogicalPoint::new(150.0, 50.0);
        window
            .manager
            .drag_over(at, &window.hits, &mut window.root, &window.boxes);
        assert_eq!(take(&log), ["b enter"]);
        // A release of the app: the target leaves, the session is stale.
        window.up(250.0);
        assert_eq!(take(&log), ["b leave"]);
        assert!(drag_active() && crate::core::drag_drop::host_drag_stale());
        // The host routes it again: it is the host's again.
        window
            .manager
            .drag_over(at, &window.hits, &mut window.root, &window.boxes);
        assert!(!crate::core::drag_drop::host_drag_stale());
        window.up(250.0);
        assert!(drag_active(), "a live host session is kept");
        // Another release with no word of the host: the session ends.
        window.up(250.0);
        assert!(!drag_active());
        take(&log);

        // A press of the app ends it at once.
        assert!(crate::core::drag_drop::start_host_drag(at, files()));
        window
            .manager
            .drag_over(at, &window.hits, &mut window.root, &window.boxes);
        window.down(250.0);
        assert_eq!(take(&log), ["b enter", "b leave"]);
        assert!(!drag_active());

        // A press and a drag of the app on a session left open: the drag of
        // the app takes its place instead of being refused.
        assert!(crate::core::drag_drop::start_host_drag(at, files()));
        window.down(50.0);
        window.mv(60.0);
        assert_eq!(take(&log), ["source start"]);
        assert!(drag_active() && !crate::core::drag_drop::drag_hosted());
        assert_eq!(crate::core::drag_drop::drag_source(), Some(WidgetId(2)));
        window.mv(150.0);
        window.up(150.0);
        assert_eq!(
            take(&log),
            [
                "b enter",
                "b over",
                "b drop Some(7) Some(Move)",
                "source up",
                "source end true"
            ]
        );
        assert!(!drag_active());
    }

    #[test]
    fn outside_is_measured_against_the_window_not_the_root() {
        let log = Log::default();
        // The root is 200 wide; the window is 600 wide.
        let mut window = Window::new(1, vec![source(2, &log), target(3, "b", &log)]);
        window
            .manager
            .set_window_bounds(LayoutRect::new(0.0, 0.0, 600.0, 400.0));
        window.down(50.0);
        window.mv(60.0);
        window.mv(150.0);
        assert_eq!(take(&log), ["source start", "b enter"]);
        // Past the root, inside the window: over no target, still here.
        window.mv(400.0);
        assert_eq!(take(&log), ["b leave"]);
        let theme = crate::core::theme::ThemeManager::default();
        let (mut instances, mut text) = (Vec::new(), Vec::new());
        InteractionManager::paint_drag_preview(
            window.root.as_ref(),
            &window.boxes,
            &theme,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &mut instances,
            &mut text,
        );
        assert!(!instances.is_empty(), "the preview stays in the window");
        // Released there: not outside (docking would undock).
        window.up(400.0);
        assert_eq!(
            take(&log).last().map(String::as_str),
            Some("source end false")
        );
        // Past the window: outside.
        window.down(50.0);
        window.mv(60.0);
        window.up(700.0);
        assert_eq!(
            take(&log).last().map(String::as_str),
            Some("source end false outside at 700,50")
        );
        // A host routing at a point past the root: no spurious exit.
        assert!(crate::core::drag_drop::start_host_drag(
            LogicalPoint::new(150.0, 50.0),
            DragStart::new(DragData::new(7_i32)).with_effects(DragEffect::Copy)
        ));
        window.manager.drag_over(
            LogicalPoint::new(400.0, 50.0),
            &window.hits,
            &mut window.root,
            &window.boxes,
        );
        assert_eq!(
            crate::core::drag_drop::drag_snapshot().map(|s| s.position),
            Some(LogicalPoint::new(400.0, 50.0)),
            "the session is over this window"
        );
        assert!(crate::core::drag_drop::end_host_drag());
    }

    #[test]
    fn a_host_session_is_routed_dropped_and_heard_by_nobody_else() {
        let log = Log::default();
        let mut copy = target(3, "b", &log);
        copy.effect = DragEffect::Copy;
        let mut window = Window::new(1, vec![source(2, &log), copy]);
        assert!(crate::core::drag_drop::start_host_drag(
            LogicalPoint::new(150.0, 50.0),
            DragStart::new(DragData::new(7_i32)).with_effects(DragEffect::Copy)
        ));
        // The window's own pointer does not take a session the host drives.
        window.mv(150.0);
        assert!(take(&log).is_empty());
        assert!(!window.manager.routes_drag());
        let at = LogicalPoint::new(150.0, 50.0);
        window
            .manager
            .drag_over(at, &window.hits, &mut window.root, &window.boxes);
        assert_eq!(take(&log), ["b enter"]);
        assert!(window
            .manager
            .drag_drop_at(at, &window.hits, &mut window.root, &window.boxes));
        assert!(crate::core::drag_drop::end_host_drag());
        assert_eq!(take(&log), ["b over", "b drop Some(7) Some(Copy)"]);
        assert!(!drag_active());
    }
}

//! Pointer dispatch: movement, press, release and cursor exit.

use super::*;

impl InteractionManager {
    /// Handles cursor movement, updating hover, drag and capture states, and
    /// resolves the cursor ([`Self::cursor_icon`]).
    pub fn on_cursor_moved(
        &mut self,
        current_pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        let mut changed = self.cursor_moved(current_pos, boxes, root, box_map);
        let hovered = self.hovered_widget;
        self.update_cursor(root.as_ref(), current_pos, hovered, box_map);
        if crate::core::drag_drop::drag_active() {
            changed |= self.drag_pointer_moved(current_pos, boxes, root, box_map);
        }
        changed
    }

    fn cursor_moved(
        &mut self,
        current_pos: LogicalPoint,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        crate::js::events::set_pointer_is_touch(self.touch_input);
        // How far the press went, for the dropped-click report.
        if let PointerState::Pressed { origin, .. } | PointerState::Dragging { origin, .. } =
            self.pointer_state
        {
            self.press_travel = self.press_travel.max(origin.distance_to(current_pos));
        }
        // 1. Update the drag state machine
        if let PointerState::Pressed {
            target,
            origin,
            press_time,
        } = self.pointer_state
        {
            if origin.distance_to(current_pos) >= self.drag_threshold_dp {
                self.pointer_state = PointerState::Dragging {
                    target,
                    origin,
                    current: current_pos,
                };
            } else {
                self.pointer_state = PointerState::Pressed {
                    target,
                    origin,
                    press_time,
                };
            }
        } else if let PointerState::Dragging { target, origin, .. } = self.pointer_state {
            self.pointer_state = PointerState::Dragging {
                target,
                origin,
                current: current_pos,
            };
        }

        // 2. If a widget in the tree asked for an active capture (for example a workspace view or an MDI window being dragged)
        // A capture starts from a press, so the tree is only asked while a
        // button is down or a capture is held; plain hovering costs a hit-test.
        self.last_move = CursorMoveWork::default();
        if self.pointer_capture.is_some() || self.pointer_state != PointerState::Idle {
            self.last_move.capture_query = true;
            if let Some(cap_id) = root.active_capture_widget() {
                self.pointer_capture = Some(PointerCapture {
                    widget_id: cap_id,
                    origin: current_pos,
                });
            }
        }

        let mut visual_changed = false;

        // 3. If a capture is active, dispatch straight to the capturing widget
        if let Some(capture) = self.pointer_capture {
            if let Some(rect) = box_map.get(&capture.widget_id) {
                let ev = DomEvent::pointer_move(current_pos.x, current_pos.y).with_held_modifiers();
                self.last_move.dispatched = true;
                let res = Self::dispatch_to_widget(root, capture.widget_id, &ev, *rect);
                if res != EventResponse::Ignored {
                    visual_changed = true;
                }
                return visual_changed;
            }
        }

        // 3. Hit test for normal hover
        let hit = Self::hit_test(boxes, current_pos);
        let new_target = hit.map(|h| h.id);

        if new_target != self.hovered_widget {
            // The previous target must learn it lost the pointer, or
            // its hover state layer stays lit.
            // Moving between widgets that do not react to the
            // pointer (page background, scroll area) must not cost a frame;
            // only an enter or leave that some widget handles is a change.
            if let Some(old) = self.hovered_widget.take() {
                if let Some(rect) = box_map.get(&old) {
                    let res = Self::dispatch_to_widget(
                        root,
                        old,
                        &DomEvent::new(crate::js::events::DomEventKind::PointerLeave),
                        *rect,
                    );
                    visual_changed |= res != EventResponse::Ignored;
                }
            }
            if let Some(new) = new_target {
                if let Some(rect) = box_map.get(&new) {
                    let res = Self::dispatch_to_widget(
                        root,
                        new,
                        &DomEvent::new(crate::js::events::DomEventKind::PointerEnter),
                        *rect,
                    );
                    visual_changed |= res != EventResponse::Ignored;
                }
            }
            self.hovered_widget = new_target;
        }

        if let Some(target_id) = new_target {
            if let Some(rect) = box_map.get(&target_id) {
                let ev = DomEvent::pointer_move(current_pos.x, current_pos.y).with_held_modifiers();
                self.last_move.dispatched = true;
                let res = Self::dispatch_to_widget(root, target_id, &ev, *rect);
                if res != EventResponse::Ignored {
                    visual_changed = true;
                }
            }
        }

        visual_changed
    }

    /// Handles a mouse button click/press.
    pub fn on_pointer_down(
        &mut self,
        pos: LogicalPoint,
        button: u8,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        self.publish_focus_visible();
        crate::core::drag_drop::set_drag_threshold_dp(self.drag_threshold_dp);
        if crate::core::drag_drop::drag_active() {
            self.drag_pressed(root, box_map);
        }
        let response = self.pointer_down(pos, button, boxes, root, box_map);
        let under = self.pointer_hit(boxes, pos).map(|h| h.id);
        self.update_cursor(root.as_ref(), pos, under, box_map);
        response
    }

    fn pointer_down(
        &mut self,
        pos: LogicalPoint,
        button: u8,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        crate::js::events::set_pointer_is_touch(self.touch_input);
        // A press while Alt is held makes it Alt+click, not an Alt tap.
        self.alt_armed = false;
        // Any press is the user's say on focus: a restore waiting for a
        // closing modal's scrim to clear must not land after it.
        self.pending_focus_restore = None;
        // Focus-visible. A press (mouse, pen or finger) hides the
        // focus ring until the next key; the focus itself is unchanged here.
        if self.focus_visible {
            self.set_focus_visible(false);
            Self::repaint_focus(root.as_ref(), self.focused_widget);
        }
        // Non-modal surfaces that watch for a press outside them hear it
        // first; nothing they answer stops the press below.
        let mut response = Self::press_outside_watchers(pos, button, root, box_map);
        let hit = self.pointer_hit(boxes, pos);
        let Some(hit_box) = hit else {
            if let Some(old_id) = self.focused_widget.take() {
                if let Some(&rect) = box_map.get(&old_id) {
                    let blur_ev = DomEvent::new(crate::js::events::DomEventKind::Blur);
                    response =
                        response.merge(Self::dispatch_to_widget(root, old_id, &blur_ev, rect));
                }
            }
            return response;
        };

        let target_id = hit_box.id;
        // Which instance was pressed (see on_pointer_up).
        self.press_probe = crate::core::widget::find_widget(root.as_ref(), target_id)
            .map(|w| (target_id, super::instance_address(w)));
        self.press_travel = 0.0;
        self.press_boxes = super::hit_fingerprint(boxes);
        self.press_detached = false;
        self.press_dropped = None;
        self.pointer_state = PointerState::Pressed {
            target: target_id,
            origin: pos,
            press_time: Instant::now(),
        };

        if hit_box.is_focusable {
            // The user's own focus wins over a restore still waiting for a
            // layout (a popover that closed asked for its trigger): without
            // this the next layout takes focus away from the clicked field.
            super::focus_request::drop_deferred_focus_request(root.id());
            if self.focused_widget != Some(target_id) {
                // A press that gives the focus back from the overlay
                // to the widget it left by request (a popover's dismiss area
                // carries its anchor's id) brings back the ring it had, like
                // a restore by request would. The user choosing any other
                // widget forgets that way back.
                match self.program_focus_origin.take() {
                    Some(origin)
                        if origin.from == target_id && self.focused_widget == Some(origin.now) =>
                    {
                        self.restore_focus_visible(origin.visible);
                    }
                    Some(origin) if origin.from == target_id => {
                        self.program_focus_origin = Some(origin);
                    }
                    _ => {}
                }
                if let Some(old_id) = self.focused_widget.take() {
                    if let Some(&rect) = box_map.get(&old_id) {
                        let blur_ev = DomEvent::new(crate::js::events::DomEventKind::Blur);
                        response =
                            response.merge(Self::dispatch_to_widget(root, old_id, &blur_ev, rect));
                    }
                }
                self.focused_widget = Some(target_id);
                super::focus_request::FOCUS_NOW.with(|f| f.set(Some(target_id)));
                let focus_ev = DomEvent::new(crate::js::events::DomEventKind::Focus);
                response = response.merge(Self::dispatch_to_widget(
                    root,
                    target_id,
                    &focus_ev,
                    hit_box.rect,
                ));
            }
        } else if let Some(old_id) = self.focused_widget.take() {
            if let Some(&rect) = box_map.get(&old_id) {
                let blur_ev = DomEvent::new(crate::js::events::DomEventKind::Blur);
                response = response.merge(Self::dispatch_to_widget(root, old_id, &blur_ev, rect));
            }
        }

        let ev = DomEvent::pointer_down(pos.x, pos.y, button as u32).with_held_modifiers();
        let res = Self::dispatch_to_widget(root, target_id, &ev, hit_box.rect);

        // Se o widget consumiu ou solicitou captura, define pointer capture
        if res == EventResponse::Consumed {
            self.pointer_capture = Some(PointerCapture {
                widget_id: target_id,
                origin: pos,
            });
        }

        response.merge(res)
    }

    /// Sends `PointerDownOutside` to each owner of an outside-press watch
    /// ([`super::watch_outside_press`]) none of whose areas holds `pos`. Their
    /// answers only say whether something changed: `Handled` at most, so a
    /// watcher can never consume the press or take the capture.
    fn press_outside_watchers(
        pos: LogicalPoint,
        button: u8,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        let owners = super::outside_press::owners_outside(root.id(), pos.x, pos.y);
        let mut response = EventResponse::Ignored;
        for (owner, area) in owners {
            let rect = box_map.get(&owner).copied().unwrap_or(area);
            let ev =
                DomEvent::pointer_down_outside(pos.x, pos.y, button as u32).with_held_modifiers();
            if Self::dispatch_to_widget(root, owner, &ev, rect) != EventResponse::Ignored {
                response = EventResponse::Handled;
            }
        }
        response
    }

    /// The pointer left the window. Clears hover so no state layer
    /// stays lit; an active press or capture is kept until its release.
    /// Returns whether anything visual changed.
    pub fn on_cursor_left(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        // Outside the window the system draws its own cursor; the
        // next entry resolves ours again.
        if self.pointer_capture.is_none() && self.pointer_state == PointerState::Idle {
            self.cursor = crate::core::cursor::CursorIcon::Default;
        }
        let Some(id) = self.hovered_widget.take() else {
            return false;
        };
        Self::dispatch_to_widget(
            root,
            id,
            &DomEvent::new(crate::js::events::DomEventKind::PointerLeave),
            boxes.get(&id).copied().unwrap_or_default(),
        );
        self.hovered_path.clear();
        true
    }

    /// Tells `pressed` its press ended without a release on it
    /// (`PointerCancel`), so it leaves the pressed state. Nothing is sent to a
    /// widget that left the tree. Hover is also cleared by the widget, since
    /// the pointer is on something else.
    fn cancel_press_of(
        &mut self,
        pressed: WidgetId,
        pos: LogicalPoint,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        let Some(&rect) = box_map.get(&pressed) else {
            return EventResponse::Ignored;
        };
        let mut cancel = DomEvent::pointer_cancel();
        cancel.client_x = pos.x;
        cancel.client_y = pos.y;
        Self::dispatch_to_widget(root, pressed, &cancel, rect)
    }

    /// Handles a mouse button release, making sure a drag does not trigger an unintended click!
    pub fn on_pointer_up(
        &mut self,
        pos: LogicalPoint,
        button: u8,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        // A drag session: the target gets the drop before the source sees
        // its release, and the source hears the end after it.
        let dragging = button == 0
            && crate::core::drag_drop::drag_active()
            && self.drag_release_drop(pos, boxes, root, box_map);
        let mut response = self.pointer_up(pos, button, boxes, root, box_map);
        if dragging {
            response = response.merge(self.drag_release_end(root, box_map));
        }
        // The drag is over: the cursor is again the one of what is under it.
        let under = Self::hit_test(boxes, pos).map(|h| h.id);
        self.update_cursor(root.as_ref(), pos, under, box_map);
        response
    }

    fn pointer_up(
        &mut self,
        pos: LogicalPoint,
        button: u8,
        boxes: &[WidgetHitBox],
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        crate::js::events::set_pointer_is_touch(self.touch_input);
        let prev_state = std::mem::replace(&mut self.pointer_state, PointerState::Idle);
        let detached = std::mem::take(&mut self.press_detached);
        let dropped = self.press_dropped.take();
        let travel = std::mem::take(&mut self.press_travel);
        // The app rebuilt the pressed widget before the release; the
        // release reaches another instance and the click may be lost.
        // A detached press clicks only on the same instance.
        let mut same_instance = true;
        if let Some((id, address)) = self.press_probe.take() {
            let current =
                crate::core::widget::find_widget(root.as_ref(), id).map(super::instance_address);
            same_instance = current == Some(address);
            if current.is_some_and(|now| now != address) {
                iron_engine_runtime::observe::record_fault(
                    "target_rebuilt",
                    format!(
                        "widget {} was rebuilt between the press and the release",
                        id.0
                    ),
                );
            }
        }
        let capture = if let Some(cap_id) = root.active_capture_widget() {
            self.pointer_capture = None;
            Some(PointerCapture {
                widget_id: cap_id,
                origin: pos,
            })
        } else {
            self.pointer_capture.take()
        };

        let hit = self.pointer_hit(boxes, pos);
        let hit_target = hit.map(|h| h.id);

        let target_id = capture.map(|c| c.widget_id).or(hit_target);
        let report = DroppedClick {
            pos,
            button,
            hit: hit_target,
            capture: capture.map(|c| c.widget_id),
            travel,
            threshold: self.drag_threshold_dp,
            detached,
            same_instance,
            touch: self.touch_input,
        };
        // The widget that took the press, when it is not the one
        // that takes the release (no capture, a capture held by another
        // widget, or a release on nothing): it is told the press is over, so
        // no button, chip, tab or item stays drawn pressed.
        let pressed_elsewhere = match prev_state {
            PointerState::Pressed { target, .. } | PointerState::Dragging { target, .. }
                if target_id != Some(target) =>
            {
                Some(target)
            }
            _ => None,
        };
        let Some(tid) = target_id else {
            if button == 0 {
                if let Some((id, why)) = dropped {
                    report.record(why, "idle", Some(id), None);
                }
            }
            if let Some(pressed) = pressed_elsewhere {
                self.cancel_press_of(pressed, pos, root, box_map);
            }
            return EventResponse::Ignored;
        };

        let rect = box_map.get(&tid).copied().unwrap_or_default();
        let ev_up = DomEvent::pointer_up(pos.x, pos.y, button as u32).with_held_modifiers();
        let mut res = Self::dispatch_to_widget(root, tid, &ev_up, rect);
        if let Some(pressed) = pressed_elsewhere {
            res = res.merge(self.cancel_press_of(pressed, pos, root, box_map));
        }

        // Critical rule:
        // if it was Dragging (movement >= threshold), never fire a click.
        match prev_state {
            // Only the primary button activates; secondary, middle and
            // extra buttons deliver down/up events only.
            PointerState::Pressed { .. } | PointerState::Dragging { .. } if button != 0 => {}
            PointerState::Pressed {
                target: pressed_target,
                origin,
                press_time: _,
            } => {
                // Fire a click only if released on the same widget and the movement was below the threshold.
                if hit_target != Some(pressed_target) {
                    // Released elsewhere is a cancel; worth a report only when
                    // the pointer never moved (the hit boxes changed under it),
                    // the pressed widget is still there to be hit and it did
                    // not hold the capture while the boxes changed under it:
                    // one that took the press and the release and changed the
                    // boxes itself (a popup's dismiss area closing it) dropped
                    // nothing. With the boxes unchanged a capture
                    // that gets no click is a lost tap and is reported.
                    let still_hittable = boxes.iter().any(|h| h.id == pressed_target);
                    let held = capture.is_some_and(|c| c.widget_id == pressed_target);
                    let layout_changed = self.press_boxes != super::hit_fingerprint(boxes);
                    if travel < self.drag_threshold_dp
                        && still_hittable
                        && !(held && layout_changed)
                    {
                        report.record(
                            "released_elsewhere",
                            "pressed",
                            Some(pressed_target),
                            Some(origin),
                        );
                    }
                } else if origin.distance_to(pos) >= self.drag_threshold_dp {
                    report.record(
                        "moved_at_release",
                        "pressed",
                        Some(pressed_target),
                        Some(origin),
                    );
                } else if detached && !same_instance {
                    // A removed press never clicks a node mounted in its place.
                    report.record(
                        "target_replaced",
                        "pressed",
                        Some(pressed_target),
                        Some(origin),
                    );
                } else {
                    let ev_click = DomEvent::click(pos.x, pos.y).with_held_modifiers();
                    let click_rect = box_map.get(&pressed_target).copied().unwrap_or(rect);
                    res = res.merge(Self::dispatch_to_widget(
                        root,
                        pressed_target,
                        &ev_click,
                        click_rect,
                    ));

                    // Double click detection (< 300ms, < 4dp)
                    let now = Instant::now();
                    if let Some((last_id, last_pos, last_time)) = self.last_click {
                        if last_id == pressed_target
                            && last_pos.distance_to(pos) < self.double_click_slop_dp
                            && now.duration_since(last_time) <= self.double_click
                        {
                            let ev_dbl = DomEvent::double_click(pos.x, pos.y).with_held_modifiers();
                            res = res.merge(Self::dispatch_to_widget(
                                root,
                                pressed_target,
                                &ev_dbl,
                                click_rect,
                            ));
                            self.last_click = None;
                        } else {
                            self.last_click = Some((pressed_target, pos, now));
                        }
                    } else {
                        self.last_click = Some((pressed_target, pos, now));
                    }
                }
            }
            PointerState::Dragging { target, origin, .. } => {
                // Drag finished: no click fired. A drag that
                // ends back on its widget looks like a tap to the user.
                if hit_target == Some(target) {
                    report.record("dragged", "dragging", Some(target), Some(origin));
                }
            }
            PointerState::Idle => {
                if let Some((id, why)) =
                    dropped.filter(|(id, _)| button == 0 && hit_target == Some(*id))
                {
                    report.record(why, "idle", Some(id), None);
                }
            }
        }

        res
    }
}

/// What a release knew when it did not click, for the
/// `click_dropped` fault. Ids, positions and distances only: no text.
struct DroppedClick {
    pos: LogicalPoint,
    button: u8,
    hit: Option<WidgetId>,
    capture: Option<WidgetId>,
    travel: f32,
    threshold: f32,
    detached: bool,
    same_instance: bool,
    touch: bool,
}

impl DroppedClick {
    fn record(
        &self,
        reason: &str,
        state: &str,
        pressed: Option<WidgetId>,
        origin: Option<LogicalPoint>,
    ) {
        let id = |id: Option<WidgetId>| id.map_or_else(|| "-".to_owned(), |id| id.0.to_string());
        let origin = origin.map_or_else(|| "-".to_owned(), |o| format!("({:.1}, {:.1})", o.x, o.y));
        iron_engine_runtime::observe::record_fault(
            "click_dropped",
            format!(
                "{reason}: state {state}, pressed {}, hit {}, capture {}, button {}, origin {origin}, release ({:.1}, {:.1}), travel {:.1} dp of {:.1}, detached {}, same instance {}, touch {}",
                id(pressed),
                id(self.hit),
                id(self.capture),
                self.button,
                self.pos.x,
                self.pos.y,
                self.travel,
                self.threshold,
                self.detached,
                self.same_instance,
                self.touch,
            ),
        );
    }
}

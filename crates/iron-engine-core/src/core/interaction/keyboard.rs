//! Keyboard dispatch: key events, propagation and unhandled keys.

use super::focus_request::{FOCUS_CLEAR, KEY_EVENT_FOCUS};
use super::*;
use crate::core::keyboard::vk;

impl InteractionManager {
    /// Dispatches keyboard events or text input, giving priority to the focused component.
    pub fn dispatch_key_event(
        &mut self,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if let Some(target_id) = self.focused_widget {
            if let Some(&rect) = box_map.get(&target_id) {
                let res = Self::dispatch_to_widget(root, target_id, event, rect);
                if res != EventResponse::Ignored {
                    return res;
                }
            }
        }

        // If the focused widget did not consume it, hand it to the root widget for global shortcuts
        let root_rect = box_map.get(&root.id()).copied().unwrap_or_default();
        root.handle_event(event, root_rect)
    }

    /// The app rebuilt the focused widget and a key arrives before the
    /// next layout (which would adopt the focus). The new instance gets a
    /// Focus first, so the key is not dropped as if it were unfocused.
    fn focus_rebuilt_instance(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        let Some(id) = self.focused_widget else {
            self.key_instance = None;
            return;
        };
        let Some(address) =
            crate::core::widget::find_widget(root.as_ref(), id).map(instance_address)
        else {
            return;
        };
        let before = self.key_instance.replace((id, address));
        if before.is_some_and(|(was, at)| was == id && at != address) {
            Self::dispatch_to_widget(
                root,
                id,
                &DomEvent::new(crate::js::events::DomEventKind::Focus),
                box_map.get(&id).copied().unwrap_or_default(),
            );
        }
    }

    /// Tab belongs to traversal; Ctrl+Tab and Alt+Tab keep their shortcut meaning.
    /// While a drag session is active its keys come first (Escape cancels;
    /// a keyboard drag takes Tab, the arrows, Enter and Space).
    pub fn dispatch_keyboard_event(
        &mut self,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if crate::core::drag_drop::drag_active() {
            if let Some(response) = self.drag_key(event, root, box_map) {
                return response;
            }
        }
        let response = self.keyboard_event(event, root, boxes, box_map);
        if crate::core::drag_drop::drag_active() {
            self.drag_after_key(root);
        }
        response
    }

    fn keyboard_event(
        &mut self,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        self.publish_focus_visible();
        // A request left from outside a keyboard event is stale.
        let _ = take_focus_request();
        FOCUS_CLEAR.with(|c| c.set(false));
        // Alt alone counts only when released with nothing pressed
        // in between (Windows convention).
        match event.kind {
            crate::js::events::DomEventKind::KeyDown {
                key_code: vk::Alt,
                ctrl,
                ..
            } => self.alt_armed = !ctrl,
            crate::js::events::DomEventKind::KeyDown { .. } => self.alt_armed = false,
            crate::js::events::DomEventKind::KeyUp { key_code: vk::Alt }
                if !std::mem::take(&mut self.alt_armed) =>
            {
                return EventResponse::Ignored;
            }
            _ => {}
        }
        // Focus-visible. A key (not a modifier alone) or text typed
        // is keyboard input: the focused widget shows its ring from now on.
        if Self::shows_focus(event) && !self.focus_visible {
            self.set_focus_visible(true);
            Self::repaint_focus(root.as_ref(), self.focused_widget);
        }
        KEY_EVENT_FOCUS.with(|f| f.set(self.focused_widget));
        // One scope walk per key unless reconciling moved focus (a
        // blur may close a menu and with it its scope).
        let scope = root.keyboard_focus_scope();
        let scope = if self.reconcile_focus_in(root, boxes, box_map, false, scope.as_ref()) {
            root.keyboard_focus_scope()
        } else {
            scope
        };
        self.focus_rebuilt_instance(root, box_map);
        if scope.is_some()
            && matches!(
                event.kind,
                crate::js::events::DomEventKind::KeyDown {
                    key_code: vk::Escape,
                    ..
                }
            )
            && root.dismiss_active_modal()
        {
            return EventResponse::Consumed;
        }
        if matches!(
            event.kind,
            crate::js::events::DomEventKind::KeyDown {
                ctrl: true,
                key_code: vk::Tab | vk::F4 | vk::F6 | vk::F9 | vk::F10,
                ..
            } | crate::js::events::DomEventKind::KeyDown {
                ctrl: true,
                alt: true,
                key_code: vk::ArrowLeft..=vk::ArrowDown,
                ..
            }
        ) {
            if scope.is_some() {
                return EventResponse::Consumed;
            }
            let response = root.handle_global_shortcut(event, box_map);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        if let crate::js::events::DomEventKind::KeyDown {
            key_code: vk::Tab,
            shift,
            ctrl: false,
            alt: false,
        } = event.kind
        {
            // A focused widget with inner items (links of rich
            // text) gets Tab first; focus moves only when it ignores the key
            // (it went past the last item).
            if let Some((id, r)) = self
                .focused_widget
                .and_then(|id| box_map.get(&id).map(|r| (id, *r)))
            {
                let wants = crate::core::widget::find_widget(root.as_ref(), id)
                    .is_some_and(|w| w.wants_tab());
                if wants {
                    let response = Self::dispatch_to_widget(root, id, event, r);
                    if response != EventResponse::Ignored {
                        return response;
                    }
                }
            }
            let order = Self::tab_order(root.as_ref(), boxes, box_map, scope.as_ref());
            let next = if order.is_empty() {
                None
            } else {
                let index = self
                    .focused_widget
                    .and_then(|id| order.iter().position(|i| *i == id));
                let next = match (index, shift) {
                    (Some(i), false) => (i + 1) % order.len(),
                    (Some(i), true) => (i + order.len() - 1) % order.len(),
                    (None, false) => 0,
                    (None, true) => order.len() - 1,
                };
                order.get(next).copied()
            };
            self.set_keyboard_focus(next, root, box_map);
            if let Some(next) = next {
                if root.request_keyboard_reveal(next) {
                    self.pending_reveal = Some(next);
                }
            }
            return EventResponse::Consumed;
        }
        // Nothing above changed focus or modality on this path.
        self.reconcile_focus_in(root, boxes, box_map, false, scope.as_ref());
        // With spatial navigation on, an arrow the focused widget
        // ignores moves the focus by geometry.
        if self.spatial_navigation {
            if let Some(direction) = super::spatial::SpatialDirection::from_event(event) {
                return self.spatial_arrow(direction, event, root, boxes, box_map, scope.as_ref());
            }
        }
        // Text and activation never fall through to an unrelated control in a
        // workspace's global handler when the focused control ignores them.
        if matches!(
            event.kind,
            crate::js::events::DomEventKind::TextInput(_)
                | crate::js::events::DomEventKind::ImePreedit(..)
                | crate::js::events::DomEventKind::KeyDown {
                    key_code: vk::Enter | vk::Space,
                    ctrl: false,
                    alt: false,
                    ..
                }
        ) {
            let response = self
                .focused_widget
                .and_then(|id| box_map.get(&id).map(|r| (id, *r)))
                .map_or(EventResponse::Ignored, |(id, r)| {
                    Self::dispatch_to_widget(root, id, event, r)
                });
            self.apply_focus_request(root, boxes, box_map);
            return response;
        }
        let mut response = self.dispatch_key_event(event, root, box_map);
        // The single global shortcut rule (module docs): a key the
        // focused widget ignored bubbles outside a focus scope.
        if response == EventResponse::Ignored && scope.is_none() && Self::bubbles(event) {
            response = root.handle_global_shortcut(event, box_map);
        }
        self.apply_focus_request(root, boxes, box_map);
        response
    }

    /// Keyboard input that makes the focus ring show: any key down
    /// except a modifier or lock key alone (Shift, Ctrl, Alt, Caps Lock,
    /// Meta, Num Lock), and text (typed or committed by an input method).
    fn shows_focus(event: &DomEvent) -> bool {
        match event.kind {
            crate::js::events::DomEventKind::KeyDown { key_code, .. } => !matches!(
                key_code,
                vk::Shift
                    | vk::Control
                    | vk::Alt
                    | vk::CapsLock
                    | vk::MetaLeft
                    | vk::MetaRight
                    | vk::NumLock
            ),
            crate::js::events::DomEventKind::TextInput(_)
            | crate::js::events::DomEventKind::ImePreedit(..) => true,
            _ => false,
        }
    }

    /// Keys that bubble to [`Widget::handle_global_shortcut`] when the
    /// focused widget ignored them: any chord with Ctrl or Alt, F1 to F12 and
    /// an armed Alt release (unarmed ones were dropped on entry).
    fn bubbles(event: &DomEvent) -> bool {
        matches!(
            event.kind,
            crate::js::events::DomEventKind::KeyDown { ctrl: true, .. }
                | crate::js::events::DomEventKind::KeyDown { alt: true, .. }
                | crate::js::events::DomEventKind::KeyDown {
                    key_code: vk::F1..=vk::F12,
                    ..
                }
                | crate::js::events::DomEventKind::KeyUp { key_code: vk::Alt }
        )
    }

    /// The key press the app gets after the tree let it through.
    ///
    /// Call it after [`dispatch_keyboard_event`](Self::dispatch_keyboard_event)
    /// delivered the `KeyDown` (and the host its `TextInput`, if any), with
    /// `consumed` saying whether either was taken. `Some` only when:
    ///
    /// * nothing consumed it: the focused widget, the content's global
    ///   shortcuts, the `CommandRegistry` and F6 routing all come first, so
    ///   the app handler is the last step of the precedence chain;
    /// * no focus scope is active (modal, popover, open menu, palette), or
    ///   its owner lets keys through ([`Widget::passes_unhandled_keys`]);
    /// * the focused widget, if any, is not editing text
    ///   ([`Widget::ime_caret_area`] is `None`), so typing never triggers it.
    ///
    /// Space and Enter with nothing focused, or on a focused widget that
    /// ignores them, reach the app this way (play/pause of a video editor).
    pub fn unhandled_key(
        &self,
        event: &DomEvent,
        consumed: bool,
        root: &dyn Widget,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> Option<UnhandledKey> {
        let crate::js::events::DomEventKind::KeyDown {
            key_code,
            shift,
            ctrl,
            alt,
        } = event.kind
        else {
            return None;
        };
        if consumed || key_code == 0 {
            return None;
        }
        if let Some(scope) = root.keyboard_focus_scope() {
            let passes = crate::core::widget::find_widget(root, scope.owner)
                .is_some_and(|w| w.passes_unhandled_keys());
            if !passes {
                return None;
            }
        }
        if let Some(id) = self.focused_widget {
            let editing = crate::core::widget::find_widget(root, id).is_some_and(|w| {
                let rect = box_map.get(&id).copied().unwrap_or_default();
                // The focus held here is the truth: an editable text field
                // recreated by a rebuild may not know it is focused until its
                // next layout, and its letters must not become shortcuts.
                if w.ime_caret_area(rect).is_some() {
                    return true;
                }
                let text_field = w.accessibility_node(rect).is_some_and(|node| {
                    node.role == crate::core::accessibility::AccessibilityRole::TextField
                        && !node.is_disabled
                        && !node.text.as_ref().is_some_and(|t| t.readonly)
                });
                // A printable key reached the shortcut path while a text
                // field holds the focus: its instance lost track of it.
                let printable =
                    crate::core::keyboard::vk_types_text(key_code) && !ctrl && !alt;
                if text_field && printable {
                    iron_engine_runtime::observe::record_fault(
                        "shortcut_while_typing",
                        format!(
                            "key {key_code} reached the app's shortcuts while text field {} has the focus but is not editing",
                            id.0
                        ),
                    );
                }
                text_field
            });
            if editing {
                return None;
            }
        }
        Some(UnhandledKey {
            key_code,
            shift,
            ctrl,
            alt,
        })
    }
}

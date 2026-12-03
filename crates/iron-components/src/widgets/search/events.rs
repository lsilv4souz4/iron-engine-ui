//! Events of `Md3SearchBar`.

use super::*;

impl Md3SearchBar {
    pub(super) fn handle_event_inner(
        &mut self,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                self.selecting = false;
                self.edit.set_preedit(None);
                self.blink.stop();
                self.leave_list();
                return EventResponse::Handled;
            }
            _ if self.disabled => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                if self.expanded {
                    self.blink.restart(self.wake.as_ref());
                }
                return EventResponse::Handled;
            }
            _ => {}
        }
        if self.expanded {
            let anchor = if self.anchor.get().width > 0.0 {
                self.anchor.get()
            } else {
                rect
            };
            return self.handle_expanded(event, anchor);
        }
        let part = self.part_at(rect, false, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, part);
                if previous != part {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if part.is_some() => {
                self.pressed = part;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match part {
                Some(Part::Action(i)) => {
                    if let Some(cb) = &self.on_action {
                        cb(i);
                    }
                    EventResponse::Consumed
                }
                Some(_) => {
                    self.expand_by_user();
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                if let Some(i) = self.action_ids.iter().position(|id| *id == target) {
                    if activate {
                        if let Some(cb) = &self.on_action {
                            cb(i);
                        }
                    }
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::TextInput(ref text) => {
                let text = text.clone();
                self.expand_by_user();
                self.edit(move |s| s.insert(&text))
            }
            // An IME composition opens the view, like typing.
            DomEventKind::ImePreedit(ref text, _) if self.focused && !text.is_empty() => {
                let text = text.clone();
                self.expand_by_user();
                self.edit.set_preedit(Some(&text));
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetValue(ref value) => {
                if value.contains(['\n', '\r']) {
                    return EventResponse::Ignored;
                }
                if self.run(EditCommand::SetText(value.clone())).text_changed() {
                    self.report_query();
                }
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                self.expand_by_user();
                EventResponse::Consumed
            }
            // With focus, a key that types is text (the TextInput that follows
            // opens the view), not an application shortcut (the single rule
            // `vk_types_text`, with the numeric keypad and punctuation).
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if self.focused && iron_engine_core::core::keyboard::vk_types_text(key_code) => {
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

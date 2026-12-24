//! Input of `Md3SearchBar`: choices, insertion and keyboard.

use super::*;
use iron_engine_core::core::keyboard::vk;

impl Md3SearchBar {
    pub(super) fn edit(&mut self, f: impl FnOnce(&mut Self) -> bool) -> EventResponse {
        self.leave_list();
        if f(self) {
            self.report_query();
        }
        EventResponse::Consumed
    }

    pub(super) fn insert(&mut self, text: &str) -> bool {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.edit.set_preedit(None);
        if clean.is_empty() {
            return false;
        }
        self.run(EditCommand::Insert(clean)).text_changed()
    }

    pub(super) fn pick(&mut self, index: usize) -> EventResponse {
        if self.fill_query {
            if let Some(item) = self.list.items().get(index) {
                let headline = item.headline.clone();
                self.edit.set_preedit(None);
                let _ = self.run(EditCommand::SetText(headline));
                self.edit.set_cursor(self.edit.end(), false);
            }
        }
        if let Some(cb) = &self.on_suggestion {
            cb(index);
        }
        self.collapse_by_user();
        EventResponse::Consumed
    }

    pub(super) fn take_pick(&mut self) -> Option<EventResponse> {
        self.picked.take().map(|i| self.pick(i))
    }

    pub(super) fn ensure_focus_visible(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        let area = self.list_area(anchor, viewport);
        let rects = self
            .list
            .item_rects(LayoutRect::new(area.x, 0.0, area.width, 0.0));
        if let Some(r) = rects.get(self.list.focus_index()) {
            if r.y < self.scroll {
                self.scroll = r.y;
            } else if r.y + r.height > self.scroll + area.height {
                self.scroll = r.y + r.height - area.height;
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll(area));
    }

    pub(super) fn handle_expanded(
        &mut self,
        event: &DomEvent,
        anchor: LayoutRect,
    ) -> EventResponse {
        let viewport = self.viewport.get();
        let view = self.view_rect(anchor, viewport);
        let header = self.header_rect(view);
        let text = self.text_rect(header, true);
        let area = self.list_area(anchor, viewport);
        let list_rect = self.list_rect(anchor, viewport);
        let (x, y) = (event.client_x, event.client_y);
        let inside = view.contains_point(x, y);
        let part = self.part_at(header, true, x, y);
        let in_area = area.contains_point(x, y);
        match event.kind {
            DomEventKind::PointerMove { x, .. } if self.selecting => {
                let col = self.cursor_at(text, x);
                self.place_cursor(col, true);
                EventResponse::Consumed
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, part);
                let mut response = if previous != part {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                };
                if in_area {
                    response = response.merge(self.list.handle_event(event, list_rect));
                } else {
                    self.list
                        .handle_event(&DomEvent::new(DomEventKind::PointerLeave), list_rect);
                }
                response
            }
            DomEventKind::PointerLeave => {
                self.hovered = None;
                self.list.handle_event(event, list_rect);
                EventResponse::Handled
            }
            DomEventKind::PointerDown { .. } => {
                if in_area {
                    self.list.handle_event(event, list_rect);
                } else if part.is_some() {
                    self.pressed = part;
                    if part == Some(Part::Bar) {
                        // Dragging selects, like in the text field.
                        self.leave_list();
                        let col = self.cursor_at(text, x);
                        self.place_cursor(col, false);
                        self.selecting = true;
                    }
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                self.pressed = None;
                self.selecting = false;
                if in_area {
                    self.list.handle_event(event, list_rect);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                self.selecting = false;
                self.list.handle_event(event, list_rect);
                EventResponse::Handled
            }
            DomEventKind::Wheel { .. } if in_area => {
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                let next = (self.scroll + down).clamp(0.0, self.max_scroll(area));
                if (next - self.scroll).abs() > f32::EPSILON {
                    self.scroll = next;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => {
                if !inside {
                    self.collapse_by_user();
                    return EventResponse::Consumed;
                }
                if in_area {
                    self.list.handle_event(event, list_rect);
                    return self.take_pick().unwrap_or(EventResponse::Consumed);
                }
                match part {
                    Some(Part::Leading) => {
                        self.collapse_by_user();
                    }
                    Some(Part::Action(i)) => {
                        if let Some(cb) = &self.on_action {
                            cb(i);
                        }
                    }
                    Some(Part::Clear) => {
                        self.edit(|s| s.run(EditCommand::SetText(String::new())).text_changed());
                    }
                    Some(Part::Bar) => {
                        self.leave_list();
                        // The click that ends a drag keeps the selection.
                        if !self.edit.has_selection() {
                            let col = self.cursor_at(text, x);
                            self.place_cursor(col, false);
                        }
                    }
                    None => {}
                }
                EventResponse::Consumed
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                if target == self.back_id && activate {
                    self.collapse_by_user();
                    return EventResponse::Consumed;
                }
                if target == self.clear_id && activate {
                    return self
                        .edit(|s| s.run(EditCommand::SetText(String::new())).text_changed());
                }
                if let Some(i) = self.action_ids.iter().position(|id| *id == target) {
                    if activate {
                        if let Some(cb) = &self.on_action {
                            cb(i);
                        }
                    }
                    return EventResponse::Consumed;
                }
                if self.list.item_ids().contains(&target) {
                    self.list.handle_event(event, list_rect);
                    return self.take_pick().unwrap_or(EventResponse::Handled);
                }
                EventResponse::Ignored
            }
            DomEventKind::TextInput(ref text) => {
                let text = text.clone();
                self.edit(move |s| s.insert(&text))
            }
            DomEventKind::AccessibilitySetValue(ref value) => {
                if value.contains(['\n', '\r']) {
                    return EventResponse::Ignored;
                }
                let value = value.clone();
                self.edit.set_preedit(None);
                self.edit(move |s| s.run(EditCommand::SetText(value)).text_changed())
            }
            DomEventKind::ImePreedit(ref text, _) => {
                if !self.focused {
                    return EventResponse::Ignored;
                }
                self.leave_list();
                self.edit
                    .set_preedit((!text.is_empty()).then_some(text.as_str()));
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { .. } => self.handle_key(event, anchor),
            _ => EventResponse::Ignored,
        }
    }

    pub(super) fn handle_key(&mut self, event: &DomEvent, anchor: LayoutRect) -> EventResponse {
        let viewport = self.viewport.get();
        let list_rect = self.list_rect(anchor, viewport);
        let code = key_code(event);
        if code == Some(KEY_ESCAPE) {
            // Escape first cancels an IME composition.
            if self.edit.take_preedit().is_none() {
                self.collapse_by_user();
            }
            return EventResponse::Consumed;
        }
        if self.in_list {
            match code {
                Some(KEY_UP) if self.list.focus_index() == 0 => {
                    self.leave_list();
                    return EventResponse::Consumed;
                }
                Some(KEY_UP | KEY_DOWN | KEY_HOME | KEY_END | KEY_ENTER) | Some(vk::Space) => {
                    let response = self.list.handle_event(event, list_rect);
                    self.ensure_focus_visible(anchor, viewport);
                    return self.take_pick().unwrap_or(response);
                }
                _ => self.leave_list(),
            }
        }
        let (ctrl, alt) = match event.kind {
            DomEventKind::KeyDown { ctrl, alt, .. } => (ctrl, alt),
            _ => (false, false),
        };
        if let Some(code @ (67 | 86 | 88)) = code {
            if ctrl && !alt {
                return self.clipboard_shortcut(code);
            }
        }
        match code {
            Some(KEY_ENTER) => {
                if let Some(cb) = &self.on_submit {
                    cb(self.edit.line(0));
                }
                self.collapse_by_user();
                EventResponse::Consumed
            }
            Some(KEY_DOWN) if self.suggestions > 0 => {
                self.in_list = true;
                self.list
                    .handle_event(&DomEvent::new(DomEventKind::Focus), list_rect);
                self.ensure_focus_visible(anchor, viewport);
                EventResponse::Consumed
            }
            // The standard shortcuts of the editing core (arrows with Shift, Home,
            // End, Ctrl+A, delete word, undo/redo).
            _ => match self.prepared_command(event) {
                Some(
                    command @ (EditCommand::Backspace
                    | EditCommand::Delete
                    | EditCommand::DeleteWordBack
                    | EditCommand::DeleteWordForward),
                ) => self.edit(move |s| s.run(command).text_changed()),
                Some(command @ (EditCommand::Undo | EditCommand::Redo)) => {
                    if self.run(command).text_changed() {
                        self.leave_list();
                        self.report_query();
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                Some(command) => {
                    self.run(command);
                    EventResponse::Consumed
                }
                // Every key that types text (letters, digits, Space,
                // punctuation, the numeric keypad) is text: the TextInput
                // that follows inserts it, so it does not reach the app's
                // shortcuts. The same rule as the text field
                // (`vk_types_text`).
                None if code.is_some_and(iron_engine_core::core::keyboard::vk_types_text)
                    && !ctrl
                    && !alt =>
                {
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
        }
    }
}

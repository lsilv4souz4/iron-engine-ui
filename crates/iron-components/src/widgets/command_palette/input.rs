//! Palette search field (`PaletteInput`).

use super::*;

/// The search field: an [`Md3TextField`] with the combobox semantics and
/// the list keys (APG: focus stays here).
#[derive(Debug)]
pub(super) struct PaletteInput {
    pub(super) field: Md3TextField,
    pub(super) state: Rc<RefCell<PaletteState>>,
}

impl PaletteInput {
    pub(super) fn handle_key(&mut self, code: KeyCode) -> bool {
        let mut state = self.state.borrow_mut();
        let page = state.page.max(1) as isize;
        match code {
            KeyCode::ArrowDown => state.step(1),
            KeyCode::ArrowUp => state.step(-1),
            KeyCode::PageDown => state.step(page),
            KeyCode::PageUp => state.step(-page),
            KeyCode::Home => {
                let first = state.first();
                state.set_active(first);
            }
            KeyCode::End => {
                let last = state.last();
                state.set_active(last);
            }
            KeyCode::Enter => state.activate = state.active,
            _ => return false,
        }
        true
    }
}

impl Widget for PaletteInput {
    // One delegation for every method the input does not write (it
    // is the field's node: id, layout, marks, paint and focus are the
    // field's). Before, a hand-written list forwarded only some of them.
    iron_engine_core::delegate_widget! {
        field;
        fn tick_idle(&self) -> bool {
            self.field.tick_idle()
        }

        fn tick(&mut self, dt: f32) -> bool {
            iron_engine_core::core::widget::tick_child(&mut self.field, dt)
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            if self.field.preedit_text().is_none() {
                if let DomEventKind::KeyDown {
                    key_code,
                    ctrl: false,
                    alt: false,
                    ..
                } = event.kind
                {
                    if let Some(code) = KeyCode::from_vk(key_code) {
                        if self.handle_key(code) {
                            return EventResponse::Consumed;
                        }
                    }
                }
            }
            let before_len = self.field.value().len();
            let before = std::mem::take(&mut self.state.borrow_mut().query);
            let response = self.field.handle_event(event, rect);
            let mut state = self.state.borrow_mut();
            if self.field.value().len() != before_len || self.field.value() != before {
                state.query = self.field.value().to_owned();
                state.requery = true;
            } else {
                state.query = before;
            }
            response
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let mut node = self.field.accessibility_node(rect)?;
            node.role = AccessibilityRole::ComboBox;
            let state = self.state.borrow();
            node = node
                .with_has_popup(AccessibleHasPopup::ListBox)
                .with_expanded(true);
            if let Some(list) = state.list_id {
                node = node.with_controls(vec![list]);
            }
            node.active_descendant = state.active_virtual;
            Some(node)
        }
    }
}

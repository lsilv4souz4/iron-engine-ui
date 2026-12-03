//! Open, close, query and run through `Md3CommandPalette`.

use super::*;

impl Md3CommandPalette {
    /// Opens with an empty query (recents first).
    pub fn open(&mut self) {
        self.controller.open();
        self.sync();
    }

    /// Closes the palette.
    pub fn close(&mut self) {
        self.controller.close();
        self.sync();
    }

    /// Writes `text` in the field and filters (as if typed).
    pub fn set_query(&mut self, text: &str) {
        let input = self.input_id;
        let owned = text.to_owned();
        with_widget(&mut self.modal, input, &mut |w| {
            if let Some(input) = w.as_any_mut().downcast_mut::<PaletteInput>() {
                input.field.set_value(owned.clone());
                input
                    .field
                    .set_cursor_pos(iron_engine_core::text::grapheme_count(&owned));
                input.field.set_selection_anchor(None);
            }
        });
        {
            let mut state = self.state.borrow_mut();
            state.query = text.to_owned();
            state.requery = true;
        }
        self.sync();
    }

    /// Runs the active item (as Enter does).
    pub fn run_active(&mut self) -> bool {
        let active = self.state.borrow().active;
        self.state.borrow_mut().activate = active;
        let before = self.registry.last_run();
        self.sync();
        before != self.registry.last_run() || !self.is_open()
    }
}

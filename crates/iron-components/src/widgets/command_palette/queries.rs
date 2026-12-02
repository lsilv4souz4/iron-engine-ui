//! Reading the state of `Md3CommandPalette`.

use super::*;

impl Md3CommandPalette {
    /// Command registry.
    pub fn registry(&self) -> &CommandRegistry {
        &self.registry
    }
    /// Controller of the palette modal.
    pub fn controller(&self) -> &ModalController {
        &self.controller
    }
    /// Shortcuts that open the palette.
    pub fn open_shortcuts(&self) -> &[KeyChord] {
        &self.open_chords
    }
    /// Indicates whether the palette is open.
    pub fn is_open(&self) -> bool {
        self.controller.is_open()
    }
    /// Id of the search field (the focused combobox).
    pub fn input_id(&self) -> WidgetId {
        self.input_id
    }
    /// Id of the result listbox.
    pub fn list_id(&self) -> WidgetId {
        self.list_id
    }
    /// Height of the results list.
    pub fn list_height(&self) -> f32 {
        self.list_height
    }
    /// Current search text.
    pub fn query(&self) -> String {
        self.state.borrow().query.clone()
    }
    /// Every row (section headers included).
    pub fn rows(&self) -> Vec<PaletteRow> {
        self.state.borrow().rows.clone()
    }
    /// The items of the list, in order (no headers).
    pub fn results(&self) -> Vec<PaletteItem> {
        self.state
            .borrow()
            .rows
            .iter()
            .filter_map(|r| match r {
                PaletteRow::Item(item) => Some(item.clone()),
                PaletteRow::Header(_) => None,
            })
            .collect()
    }
    /// Index of the active row.
    pub fn active_index(&self) -> Option<usize> {
        self.state.borrow().active
    }
    /// The active item.
    pub fn active_item(&self) -> Option<PaletteItem> {
        let state = self.state.borrow();
        match state.active.and_then(|i| state.rows.get(i)) {
            Some(PaletteRow::Item(item)) => Some(item.clone()),
            _ => None,
        }
    }
}

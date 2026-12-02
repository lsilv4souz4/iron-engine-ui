//! Reading the state of `Md3SearchBar`.

use super::*;

impl Md3SearchBar {
    /// Text of the current query.
    pub fn query(&self) -> &str {
        self.edit.line(0)
    }

    /// The editing core (cursor, selection, composition, history).
    pub fn edit_state(&self) -> &TextEditState {
        &self.edit
    }

    /// There is something to undo.
    pub fn can_undo(&self) -> bool {
        self.edit.can_undo()
    }

    /// There is something to redo.
    pub fn can_redo(&self) -> bool {
        self.edit.can_redo()
    }

    /// Selected text, if any.
    pub fn selected_text(&self) -> Option<String> {
        self.edit.selected_text()
    }

    /// The caret is painted now (it blinks with focus under a host).
    pub fn caret_visible(&self) -> bool {
        self.blink.visible()
    }

    /// Indicates whether the search bar is expanded.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Current variant of the search bar.
    pub fn variant(&self) -> SearchViewVariant {
        self.variant
    }

    /// Number of suggestions.
    pub fn suggestion_count(&self) -> usize {
        self.suggestions
    }

    /// Widget ids of the suggestions.
    pub fn suggestion_ids(&self) -> &[WidgetId] {
        self.list.item_ids()
    }

    /// Widget ids of the actions.
    pub fn action_ids(&self) -> &[WidgetId] {
        &self.action_ids
    }

    /// Id of the clear button.
    pub fn clear_button_id(&self) -> WidgetId {
        self.clear_id
    }

    /// Id of the back button.
    pub fn back_button_id(&self) -> WidgetId {
        self.back_id
    }

    /// Index of the suggestion with keyboard focus, if focus is in the list.
    pub fn focused_suggestion(&self) -> Option<usize> {
        self.in_list.then(|| self.list.focus_index())
    }

    /// Opening progress (0 to 1).
    pub fn reveal_progress(&self) -> f32 {
        self.reveal.value()
    }
}

//! Reading the state of `Md3DocumentEditor`: text, selection, scrolling and export.

use super::*;

impl Md3DocumentEditor {
    /// Widget identifier.
    pub fn id(&self) -> WidgetId {
        self.id
    }
    /// Data model of the document.
    pub fn model(&self) -> &DocumentModel {
        &self.model
    }
    /// Plain text of the document, without formatting.
    pub fn plain_text(&self) -> String {
        self.model.plain_text()
    }
    /// Exports the document as HTML.
    pub fn to_html(&self) -> String {
        self.model.to_html()
    }
    /// Exports the document as Markdown.
    pub fn to_markdown(&self) -> String {
        self.model.to_markdown()
    }
    /// Exports the document as rich text.
    pub fn to_rich_text(&self) -> RichText {
        self.model.to_rich_text()
    }
    /// Replaces the whole document (clears the history).
    pub fn set_model(&mut self, model: DocumentModel) {
        // A model from the app is not an import to read again.
        self.import = None;
        self.replace_model(model);
    }
    /// `set_model` without forgetting the import (see `set_content_policy`).
    pub(super) fn replace_model(&mut self, model: DocumentModel) {
        self.model = model;
        self.anchor = RichPos::default();
        self.caret = RichPos::default();
        self.scroll_y = 0.0;
        self.node_ids.borrow_mut().clear();
        self.tables.borrow_mut().1.clear();
        self.reset_cache();
        self.refresh_matches();
        self.flags.mark(Dirty::PAINT);
    }
    /// Tells whether the document has focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }
    /// Current cursor position.
    pub fn caret(&self) -> RichPos {
        self.caret
    }
    /// Ordered selection (empty when caret = anchor).
    pub fn selection(&self) -> (RichPos, RichPos) {
        order(self.anchor, self.caret)
    }
    /// Selected text, or `None` with no selection.
    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection();
        (a != b).then(|| self.model.text_between(a, b))
    }
    /// Sets the selection between the anchor `anchor` and the cursor `caret`.
    pub fn set_selection(&mut self, anchor: RichPos, caret: RichPos) {
        self.anchor = self.model.clamp(anchor);
        self.caret = self.model.clamp(caret);
        self.sticky_x = None;
        self.typing_style = None;
        self.reveal_caret();
        self.flags.mark(Dirty::PAINT);
    }
    /// Selects all the content.
    pub fn select_all(&mut self) {
        self.set_selection(RichPos::default(), self.model.end());
    }
    /// Tells whether the cursor is currently visible (blinking).
    pub fn caret_visible(&self) -> bool {
        self.blink.visible()
    }
    /// Tells whether there are steps to undo.
    pub fn can_undo(&self) -> bool {
        self.model.can_undo()
    }
    /// Tells whether there are steps to redo.
    pub fn can_redo(&self) -> bool {
        self.model.can_redo()
    }
    /// Vertical offset (dp).
    pub fn scroll_offset(&self) -> f64 {
        self.scroll_y
    }
    /// Total height of the content (dp): measured for the paragraphs already
    /// laid out, estimated for the rest.
    pub fn content_height(&self) -> f64 {
        self.cache.borrow().heights.total()
    }
    /// Scrolls to `offset` (limited to the content).
    pub fn scroll_to(&mut self, offset: f64) {
        let view = self.text_view(self.view.get());
        self.ensure_cache(self.layout_width(view));
        let max = (self.content_height() - f64::from(view.height)).max(0.0);
        let y = offset.clamp(0.0, max);
        if (y - self.scroll_y).abs() > f64::EPSILON {
            self.scroll_y = y;
            self.flags.mark(Dirty::PAINT);
        }
    }
    /// Paragraphs painted in the last frame (`start..end`).
    pub fn visible_paragraphs(&self) -> std::ops::Range<usize> {
        let (a, b) = self.visible.get();
        a..b
    }
    /// Paragraphs laid out since creation (shows that virtual scrolling
    /// does not lay out the whole document).
    pub fn laid_out_paragraphs(&self) -> u64 {
        self.cache.borrow().laid_out
    }
}

//! Structure of `Md3DocumentEditor` (with `Debug` and `Default`).

use super::*;

/// Rich-text document editor (see the module).
pub struct Md3DocumentEditor {
    pub(super) id: WidgetId,
    pub(super) model: DocumentModel,
    pub(super) anchor: RichPos,
    pub(super) caret: RichPos,
    pub(super) sticky_x: Option<f32>,
    pub(super) typing_style: Option<SpanStyle>,
    pub(super) focused: bool,
    /// Not laid out yet: a rebuild may hand it the focus of the instance it replaces.
    pub(super) fresh: bool,
    pub(super) dragging: bool,
    pub(super) suppress_click: bool,
    pub(super) preedit: Option<String>,
    pub(super) scroll_y: f64,
    pub(super) scroll_x: f32,
    pub(super) wrap: bool,
    pub(super) readonly: bool,
    /// Layout style of the document container.
    pub style: FlexDivStyle,
    pub(super) metrics: UiMetrics,
    pub(super) strings: &'static UiStrings,
    pub(super) rtl: bool,
    pub(super) cache: RefCell<Cache>,
    pub(super) find: FindBar,
    pub(super) matches: Vec<(RichPos, RichPos)>,
    pub(super) blink: CaretBlink,
    pub(super) wake: Option<Wake>,
    /// The marks, also the retained layout (see `layout_clean`).
    pub(super) flags: Retained,
    /// Last painted area (viewport for keyboard commands).
    pub(super) view: Cell<LayoutRect>,
    pub(super) ime_area: Cell<Option<LayoutRect>>,
    /// What the app set over the derived text-input traits.
    pub(super) input_traits: iron_controls::widget_kit::text_input::TextInputOverrides,
    pub(super) visible: Cell<(usize, usize)>,
    pub(super) on_change: Option<ChangeHandler>,
    /// Stable ids of the accessibility nodes per block (raw blocks),
    /// forgotten when paragraphs enter or leave.
    pub(super) node_ids: RefCell<std::collections::HashMap<usize, WidgetId>>,
    /// Resolves the images of the `![alt](source)` blocks (the same function as
    /// `Md3Markdown`).
    pub(super) resolver: Option<crate::rich_text::ImageResolver>,
    /// Image and size of each source already resolved (`None`: no
    /// image for it).
    pub(super) images: RefCell<std::collections::HashMap<String, Option<ImageEntry>>>,
    /// Images painted in the last frame (source and rectangle).
    pub(super) painted_images: RefCell<Vec<(String, LayoutRect)>>,
    /// Esc inside code released Tab (the next Tab leaves the editor).
    pub(super) tab_released: bool,
    /// Tables found in the document revision (start, end, columns).
    pub(super) tables: RefCell<(u64, Vec<table::TableInfo>)>,
    /// The rules for what an import (Markdown or HTML) lets through.
    pub(super) policy: ContentPolicy,
    /// The text the document was read from and the model revision it
    /// had then. While the model is still at that revision (nothing edited), a
    /// new policy reads the text again; after an edit it never does, so the
    /// user's work is not lost.
    pub(super) import: Option<(Import, u64)>,
    /// The screen-reader text, rebuilt only when the model
    /// revision changes.
    pub(super) a11y_text: RefCell<Option<super::widget::A11yText>>,
}

/// What a document editor was imported from (see `Md3DocumentEditor::import`).
#[derive(Debug, Clone)]
pub(super) enum Import {
    Markdown(String),
    Html(String),
}

impl std::fmt::Debug for Md3DocumentEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DocumentEditor")
            .field("id", &self.id)
            .field("paragraphs", &self.model.len())
            .field("caret", &self.caret)
            .field("anchor", &self.anchor)
            .field("scroll_y", &self.scroll_y)
            .finish_non_exhaustive()
    }
}

impl Default for Md3DocumentEditor {
    fn default() -> Self {
        Self::new()
    }
}

/// Image of a block `![alt](source)` and its natural size.
pub(super) type ImageEntry = (iron_controls::image::Md3Image, (f32, f32));

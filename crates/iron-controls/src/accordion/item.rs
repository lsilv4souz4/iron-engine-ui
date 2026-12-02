//! Accordion item (`AccordionItem`).

use super::*;

/// One section of an [`Md3Accordion`].
#[derive(Debug)]
pub struct AccordionItem {
    pub(super) title: String,
    pub(super) child: Box<dyn Widget>,
    pub(super) supporting: Option<String>,
    pub(super) icon: Option<String>,
    pub(super) disabled: bool,
    pub(super) expanded: bool,
}

impl AccordionItem {
    /// Creates the item with a title and content.
    pub fn new(title: impl Into<String>, child: impl Widget + 'static) -> Self {
        Self {
            title: title.into(),
            child: Box::new(child),
            supporting: None,
            icon: None,
            disabled: false,
            expanded: false,
        }
    }

    /// Second line of the header (Body Medium).
    pub fn with_supporting_text(mut self, text: impl Into<String>) -> Self {
        self.supporting = Some(text.into());
        self
    }

    /// Leading Material Symbol by name (for example `"settings"`).
    pub fn with_leading_icon(mut self, name: impl Into<String>) -> Self {
        self.icon = Some(name.into());
        self
    }

    with_disabled_builder!(
        /// Sets whether the item is disabled.
        field disabled
    );

    /// Initially open (overridden by [`Md3Accordion::with_expanded`]).
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

//! Data model of the panel and mega menus.

use super::*;

/// A section of the [`Md3PanelMenu`].
#[derive(Debug, Clone, PartialEq)]
pub struct PanelMenuSection {
    /// Label of the panel menu section.
    pub label: String,
    /// Items shown inside the section.
    pub items: Vec<Md3MenuItem>,
    /// Optional icon of the section.
    pub icon: Option<String>,
    /// Whether the section starts expanded.
    pub expanded: bool,
}

impl PanelMenuSection {
    /// Creates a section with a label and items, collapsed by default.
    pub fn new(label: impl Into<String>, items: Vec<Md3MenuItem>) -> Self {
        Self {
            label: label.into(),
            items,
            icon: None,
            expanded: false,
        }
    }

    /// Sets the section icon (builder).
    pub fn with_icon(mut self, name: impl Into<String>) -> Self {
        self.icon = Some(name.into());
        self
    }

    /// Sets whether the section starts expanded (builder).
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

// ------------------------------------------------------------------ MegaMenu

/// A column (group) of the mega menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MegaMenuColumn {
    /// Title of the mega menu column.
    pub title: String,
    /// Items of the column.
    pub items: Vec<Md3MenuItem>,
}

impl MegaMenuColumn {
    /// Creates a column with a title and items.
    pub fn new(title: impl Into<String>, items: Vec<Md3MenuItem>) -> Self {
        Self {
            title: title.into(),
            items,
        }
    }
}

/// A top-level category of the mega menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MegaMenuCategory {
    /// Label of the mega menu category.
    pub label: String,
    /// Columns of the category.
    pub columns: Vec<MegaMenuColumn>,
}

impl MegaMenuCategory {
    /// Creates a category with a label and columns.
    pub fn new(label: impl Into<String>, columns: Vec<MegaMenuColumn>) -> Self {
        Self {
            label: label.into(),
            columns,
        }
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.columns.iter().any(|c| c.items.iter().any(focusable))
    }
}

/// Geometry of the open panel.
#[derive(Debug, Clone)]
pub(super) struct MegaGeometry {
    pub(super) panel: LayoutRect,
    /// Per column: rectangle of the title and rectangle of the item list.
    pub(super) columns: Vec<(LayoutRect, LayoutRect)>,
    /// Natural content height (the panel is limited to the viewport).
    pub(super) height: f32,
}

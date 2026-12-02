//! Variants and actions of the search bar.

pub(super) const CARET_WIDTH: f32 = 2.0;

/// Variant of the search view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchViewVariant {
    #[default]
    /// Search bar fixed at the top of the screen.
    Docked,
    /// Search screen occupying the whole area.
    FullScreen,
}

/// Action at the right of the field: icon or text avatar.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchAction {
    /// Label of the action.
    pub label: String,
    /// Optional icon of the action.
    pub icon: Option<&'static str>,
    /// Optional avatar text of the action.
    pub avatar: Option<String>,
}

impl SearchAction {
    /// Icon button; `label` is the accessible name.
    pub fn icon(icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: Some(icon),
            avatar: None,
        }
    }

    /// 30 dp avatar with the initials.
    pub fn avatar(text: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            avatar: Some(text.into()),
        }
    }
}

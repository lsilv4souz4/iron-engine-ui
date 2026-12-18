//! # Explicit Error Handling in the UI Engine
//!
//! Eliminates silent failures and dummy nodes with structured error types and `Result` propagation.

#[derive(Debug, Clone, PartialEq, Eq)]
/// Errors of the UI engine.
#[non_exhaustive]
pub enum UiError {
    /// Layout failure, with a message.
    LayoutError(String),
    /// Rendering failure, with a message.
    RenderError(String),
    /// Font loading or shaping failure, with a message.
    FontError(String),
    /// A widget id that does not exist in the tree.
    WidgetNotFound(u64),
    /// Error reported by the docking layer.
    DockingError(String),
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LayoutError(s) => write!(f, "Layout engine error: {}", s),
            Self::RenderError(s) => write!(f, "Rendering pipeline error: {}", s),
            Self::FontError(s) => write!(f, "Typography/font error: {}", s),
            Self::WidgetNotFound(id) => write!(f, "Widget with id {} not found", id),
            Self::DockingError(s) => write!(f, "Docking subsystem error: {}", s),
        }
    }
}

impl std::error::Error for UiError {}

impl From<crate::layout::LayoutError> for UiError {
    fn from(err: crate::layout::LayoutError) -> Self {
        Self::LayoutError(format!("{:?}", err))
    }
}

// The conversion lives next to `UiError` (orphan rule) while the
// widget tree itself still has no docking types.
impl From<crate::docking::InvariantError> for UiError {
    fn from(err: crate::docking::InvariantError) -> Self {
        Self::DockingError(err.to_string())
    }
}

/// Result whose error type is `UiError`.
pub type UiResult<T> = Result<T, UiError>;

//! Enums of the MDI windows: resize handle, buttons and corner.

/// Resize handle of a floating MDI window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowResizeEdge {
    /// Left edge.
    Left,
    /// Right edge.
    Right,
    /// Top edge.
    Top,
    /// Bottom edge.
    Bottom,
    /// Top-left corner.
    TopLeft,
    /// Top-right corner.
    TopRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom-right corner.
    BottomRight,
}

/// Title bar button of [`Md3InternalWindow`](super::Md3InternalWindow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowControl {
    /// Close button.
    Close,
    /// Maximize button.
    Maximize,
    /// Minimize button.
    Minimize,
}

impl WindowControl {
    /// All title bar buttons, in display order.
    pub const ALL: [Self; 3] = [Self::Close, Self::Maximize, Self::Minimize];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Resize handle of the window.
pub enum ResizeCorner {
    /// Right edge.
    Right,
    /// Bottom edge.
    Bottom,
    /// Bottom-right corner.
    BottomRight,
}

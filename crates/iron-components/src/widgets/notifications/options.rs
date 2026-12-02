//! Toast stack position and notification duration.

use super::*;

/// Where the stack sits in the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToastPosition {
    /// Top start corner (left in LTR).
    TopStart,
    /// Top center.
    TopCenter,
    /// Top end corner (right in LTR).
    TopEnd,
    /// Bottom start corner (left in LTR).
    BottomStart,
    /// Bottom center.
    BottomCenter,
    #[default]
    /// Bottom end corner (right in LTR; default).
    BottomEnd,
}

impl ToastPosition {
    /// All positions, in declaration order.
    pub const ALL: [ToastPosition; 6] = [
        Self::TopStart,
        Self::TopCenter,
        Self::TopEnd,
        Self::BottomStart,
        Self::BottomCenter,
        Self::BottomEnd,
    ];

    /// Whether the position is at the top.
    pub fn is_top(self) -> bool {
        matches!(self, Self::TopStart | Self::TopCenter | Self::TopEnd)
    }
}

/// Requested duration. `Auto` uses the severity default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum NotificationDuration {
    #[default]
    /// Uses the severity's default deadline.
    Auto,
    /// No deadline: stays until dismissed.
    Indefinite,
    /// Closes after the given time.
    After(Duration),
}

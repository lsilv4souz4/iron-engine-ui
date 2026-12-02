//! How the mobile shell arranges itself for each window size (Android shell).
//! Pure function: the decision is testable without a window, and the shell only queries it when measuring.

/// Shell arrangement for the current window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arrangement {
    /// Stacked column: the content takes the full width, one section below the other. Tools
    /// open in bottom sheets.
    Phone,
    /// Short, wide window: the content splits into side-by-side columns. Tools also
    /// open in bottom sheets.
    Landscape,
    /// Wide window: the content stays on the left and a fixed side panel shows the tool, instead
    /// of sheets.
    Tablet,
}

/// Smallest width (dp) at which the window stops being a "phone" (Material 3 Medium class).
/// Matches the boundary of `md3_design::tokens::WindowSizeClass::from_width` (Compact < 600).
pub const MEDIUM_WIDTH: f32 = 600.0;
/// Width (dp) from which the fixed side panel fits (Expanded class). Matches the
/// boundary of `md3_design::tokens::WindowSizeClass::from_width` (Expanded from 840).
pub const EXPANDED_WIDTH: f32 = 840.0;
/// Below this height (dp) the window is a phone on its side: stacking everything does not fit. It is the
/// boundary of the Compact height class of Material 3 / Compose (< 480 dp).
pub const SHORT_HEIGHT: f32 = 480.0;

/// Arrangement for a window of `width` × `height` dp.
#[must_use]
pub fn arrange(width: f32, height: f32) -> Arrangement {
    if width < MEDIUM_WIDTH {
        Arrangement::Phone
    } else if height < SHORT_HEIGHT {
        Arrangement::Landscape
    } else if width >= EXPANDED_WIDTH {
        Arrangement::Tablet
    } else {
        Arrangement::Phone
    }
}

impl Arrangement {
    /// Whether tools open in bottom sheets. In the tablet arrangement the tool
    /// appears in a fixed side panel, so this returns `false`.
    #[must_use]
    pub fn uses_bottom_sheets(self) -> bool {
        match self {
            Self::Phone | Self::Landscape => true,
            Self::Tablet => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_phone_stacks() {
        assert_eq!(arrange(411.0, 914.0), Arrangement::Phone);
        assert_eq!(arrange(360.0, 640.0), Arrangement::Phone);
    }

    #[test]
    fn landscape_phone_splits_columns() {
        assert_eq!(arrange(914.0, 411.0), Arrangement::Landscape);
        assert_eq!(arrange(640.0, 360.0), Arrangement::Landscape);
    }

    #[test]
    fn tablet_gets_side_panel() {
        assert_eq!(arrange(1280.0, 800.0), Arrangement::Tablet);
        assert_eq!(arrange(1024.0, 600.0), Arrangement::Tablet);
    }

    #[test]
    fn narrow_tablet_portrait_stacks_as_phone() {
        assert_eq!(arrange(800.0, 1280.0), Arrangement::Phone);
    }

    /// Decision 9: the Compact height boundary is 480 dp (Material 3 / Compose).
    #[test]
    fn short_height_boundary_is_480dp() {
        assert_eq!(arrange(900.0, 479.0), Arrangement::Landscape);
        assert_eq!(arrange(900.0, 480.0), Arrangement::Tablet);
        assert_eq!(arrange(700.0, 490.0), Arrangement::Phone);
    }

    #[test]
    fn uses_bottom_sheets_except_on_tablet() {
        assert!(Arrangement::Phone.uses_bottom_sheets());
        assert!(Arrangement::Landscape.uses_bottom_sheets());
        assert!(!Arrangement::Tablet.uses_bottom_sheets());
    }
}

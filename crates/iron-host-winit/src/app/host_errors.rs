//! Errors of the host's window and docking calls.

use winit::window::WindowId;

/// Why [`WinitApp::spawn_native_panel_transfer`](super::WinitApp::spawn_native_panel_transfer)
/// or [`WinitApp::dock_secondary_into_workspace`](super::WinitApp::dock_secondary_into_workspace)
/// did not move a panel.
#[derive(Debug)]
#[non_exhaustive]
pub enum PanelDockingError {
    /// The panel's own window could not be created. The panel went back to
    /// its workspace, or waits in
    /// [`recoverable_native_panels`](super::WinitApp::recoverable_native_panels).
    WindowNotCreated(Box<dyn std::error::Error>),
    /// No secondary window has this id.
    SecondaryWindowMissing {
        /// The id asked for.
        window: WindowId,
    },
    /// The secondary window was not torn off a workspace, so it has nowhere
    /// to dock.
    NoDockingOrigin {
        /// The secondary window.
        window: WindowId,
    },
    /// No workspace accepted the panel at the target; the window is kept.
    DestinationRejected {
        /// The secondary window, still open.
        window: WindowId,
    },
}

impl std::fmt::Display for PanelDockingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WindowNotCreated(error) => error.fmt(f),
            Self::SecondaryWindowMissing { .. } => f.write_str("Secondary window missing"),
            Self::NoDockingOrigin { .. } => f.write_str("Window without a docking origin"),
            Self::DestinationRejected { .. } => {
                f.write_str("Destination rejected the panel; window kept")
            }
        }
    }
}

impl std::error::Error for PanelDockingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::WindowNotCreated(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

/// Why [`WinitApp::with_window_icon`](super::WinitApp::with_window_icon)
/// refused the pixels.
#[derive(Debug)]
#[non_exhaustive]
pub enum WindowIconError {
    /// A zero dimension, or a buffer that is not `width * height * 4` bytes.
    PixelCount {
        /// Icon width in pixels.
        width: u32,
        /// Icon height in pixels.
        height: u32,
        /// The bytes given.
        len: usize,
    },
    /// The windowing system refused the RGBA data.
    InvalidRgba(winit::window::BadIcon),
}

impl std::fmt::Display for WindowIconError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PixelCount { width, height, len } => write!(
                f,
                "the icon needs width * height * 4 RGBA bytes ({width}x{height}, {len} bytes given)"
            ),
            Self::InvalidRgba(_) => f.write_str("invalid RGBA icon"),
        }
    }
}

impl std::error::Error for WindowIconError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidRgba(error) => Some(error),
            Self::PixelCount { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_docking_errors_name_the_window_and_keep_the_text() {
        let window = WindowId::from(7u64);
        let err = PanelDockingError::SecondaryWindowMissing { window };
        assert!(matches!(
            err,
            PanelDockingError::SecondaryWindowMissing { window: w } if w == window
        ));
        assert_eq!(err.to_string(), "Secondary window missing");
        assert_eq!(
            PanelDockingError::NoDockingOrigin { window }.to_string(),
            "Window without a docking origin"
        );
        assert_eq!(
            PanelDockingError::DestinationRejected { window }.to_string(),
            "Destination rejected the panel; window kept"
        );
        let spawn = PanelDockingError::WindowNotCreated("no window".into());
        assert_eq!(spawn.to_string(), "no window");
        assert!(std::error::Error::source(&spawn).is_some());
    }

    #[test]
    fn window_icon_errors_carry_the_size() {
        let err = super::super::WinitApp::new("icon", 64, 64)
            .with_window_icon(vec![0; 3], 1, 1)
            .err();
        assert!(matches!(
            err,
            Some(WindowIconError::PixelCount {
                width: 1,
                height: 1,
                len: 3
            })
        ));
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("the icon needs width * height * 4 RGBA bytes (1x1, 3 bytes given)")
        );
    }

    /// Wrong pixel counts (one byte too many, a zero side, a size whose
    /// byte count overflows) are refused with the size and the length; the
    /// right count goes through winit's own check and is kept.
    #[test]
    fn window_icon_pixel_counts_are_checked_before_winit() {
        let app = || super::super::WinitApp::new("icon", 64, 64);
        for (len, width, height) in [
            (2 * 2 * 4 + 1, 2, 2),
            (2 * 2 * 4 - 4, 2, 2),
            (0, 0, 4),
            (16, 4, 0),
            (0, u32::MAX, u32::MAX),
        ] {
            let err = app().with_window_icon(vec![0; len], width, height).err();
            assert!(
                matches!(
                    err,
                    Some(WindowIconError::PixelCount { width: w, height: h, len: l })
                        if (w, h, l) == (width, height, len)
                ),
                "{width}x{height}, {len} bytes: {err:?}"
            );
            assert!(err.as_ref().and_then(std::error::Error::source).is_none());
        }
        let app = app().with_window_icon(vec![255; 2 * 2 * 4], 2, 2);
        assert!(app.as_ref().is_ok_and(|a| a.has_window_icon()));
    }
}

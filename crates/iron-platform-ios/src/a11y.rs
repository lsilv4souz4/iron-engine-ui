//! The AccessKit tree of a window delivered to UIAccessibility (VoiceOver and UI
//! tests), through the adapter that subclasses the window's view.
//!
//! The window host creates one per window, before the window is first
//! shown, and calls [`ViewAccessibility::update_if_active`] on every new tree.
use accesskit::{ActionHandler, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_ios::SubclassingAdapter;
use raw_window_handle::{RawWindowHandle, WindowHandle};

/// The accessibility adapter of one view.
pub struct ViewAccessibility(SubclassingAdapter);

impl std::fmt::Debug for ViewAccessibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewAccessibility").finish_non_exhaustive()
    }
}

impl ViewAccessibility {
    /// Attaches the adapter to the view behind `window`. `None` when the
    /// handle is not a UIKit view.
    pub fn new(
        window: WindowHandle<'_>,
        activation: impl 'static + ActivationHandler,
        actions: impl 'static + ActionHandler,
        deactivation: impl 'static + DeactivationHandler,
    ) -> Option<Self> {
        let RawWindowHandle::UiKit(handle) = window.as_raw() else {
            return None;
        };
        // SAFETY: a borrowed `WindowHandle` holds a valid view for as long as
        // it lives, which covers this call; the adapter retains the view, so
        // it stays valid for the adapter's own lifetime.
        let adapter = unsafe {
            SubclassingAdapter::new(handle.ui_view.as_ptr(), activation, actions, deactivation)
        };
        Some(Self(adapter))
    }

    /// Applies `updater`'s tree only when an assistive technology is
    /// listening.
    pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.0.update_if_active(updater) {
            events.raise();
        }
    }
}

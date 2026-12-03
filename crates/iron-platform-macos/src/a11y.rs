//! The AccessKit tree of a window delivered to NSAccessibility (VoiceOver and UI
//! tests), through the adapter that subclasses the window's view.
//!
//! The window host creates one per window, before the window is first
//! shown, and calls [`ViewAccessibility::update_if_active`] on every new tree.
use accesskit::{ActionHandler, ActivationHandler, TreeUpdate};
use accesskit_macos::SubclassingAdapter;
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
    /// handle is not an AppKit view.
    pub fn new(
        window: WindowHandle<'_>,
        activation: impl 'static + ActivationHandler,
        actions: impl 'static + ActionHandler,
    ) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = window.as_raw() else {
            return None;
        };
        // SAFETY: a borrowed `WindowHandle` holds a valid view for as long as
        // it lives, which covers this call; the adapter retains the view, so
        // it stays valid for the adapter's own lifetime.
        let adapter =
            unsafe { SubclassingAdapter::new(handle.ns_view.as_ptr(), activation, actions) };
        Some(Self(adapter))
    }

    /// Applies `updater`'s tree only when an assistive technology is
    /// listening.
    pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.0.update_if_active(updater) {
            events.raise();
        }
    }

    /// The view gained or lost keyboard focus.
    pub fn set_focused(&mut self, focused: bool) {
        if let Some(events) = self.0.update_view_focus_state(focused) {
            events.raise();
        }
    }
}

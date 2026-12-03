//! The system accessibility adapter of one window: UI Automation on Windows,
//! NSAccessibility on macOS, AT-SPI on Linux and the BSDs, UIAccessibility on
//! iOS. Elsewhere it is empty: Android publishes its tree through
//! `iron_platform_android::a11y` and the browser mirrors it into the DOM.
//!
//! It takes a raw window handle, not a window type, so the window host uses
//! it with whatever windowing library it is built on.
use accesskit::{ActionHandler, ActivationHandler, DeactivationHandler, Rect, TreeUpdate};
use raw_window_handle::WindowHandle;

/// The accessibility adapter of one window.
pub struct WindowAccessibility(platform::Adapter);

impl std::fmt::Debug for WindowAccessibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowAccessibility")
            .finish_non_exhaustive()
    }
}

impl WindowAccessibility {
    /// Attaches the adapter to `window`, which must not have been shown yet:
    /// an assistive technology that reads the window before the adapter
    /// exists keeps the tree of an empty window. `None` when the handle is
    /// not of the kind this system's adapter takes.
    ///
    /// The handlers may be called on any thread.
    pub fn new(
        window: WindowHandle<'_>,
        activation: impl 'static + ActivationHandler + Send,
        actions: impl 'static + ActionHandler + Send,
        deactivation: impl 'static + DeactivationHandler + Send,
    ) -> Option<Self> {
        platform::Adapter::new(window, activation, actions, deactivation).map(Self)
    }

    /// Applies `updater`'s tree only when an assistive technology is
    /// listening. If the activation handler answered with no tree, the first
    /// update must carry the whole tree.
    pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
        self.0.update_if_active(updater);
    }

    /// The window gained or lost keyboard focus.
    pub fn set_focused(&mut self, focused: bool) {
        self.0.set_focused(focused);
    }

    /// The window moved or changed size: its outer and inner rectangles on
    /// the screen, in physical pixels. Only AT-SPI needs them (it reports
    /// positions on the screen).
    pub fn set_window_bounds(&mut self, outer: Rect, inner: Rect) {
        self.0.set_window_bounds(outer, inner);
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use accesskit_windows::{SubclassingAdapter, HWND};
    use raw_window_handle::RawWindowHandle;

    pub(super) struct Adapter(SubclassingAdapter);

    impl Adapter {
        pub fn new(
            window: WindowHandle<'_>,
            activation: impl 'static + ActivationHandler,
            actions: impl 'static + ActionHandler + Send,
            _deactivation: impl 'static + DeactivationHandler,
        ) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window.as_raw() else {
                return None;
            };
            let hwnd = HWND(handle.hwnd.get() as *mut _);
            Some(Self(SubclassingAdapter::new(hwnd, activation, actions)))
        }

        pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
            if let Some(events) = self.0.update_if_active(updater) {
                events.raise();
            }
        }

        pub fn set_focused(&mut self, _focused: bool) {}

        pub fn set_window_bounds(&mut self, _outer: Rect, _inner: Rect) {}
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use iron_platform_macos::a11y::ViewAccessibility;

    pub(super) struct Adapter(ViewAccessibility);

    impl Adapter {
        pub fn new(
            window: WindowHandle<'_>,
            activation: impl 'static + ActivationHandler,
            actions: impl 'static + ActionHandler,
            _deactivation: impl 'static + DeactivationHandler,
        ) -> Option<Self> {
            ViewAccessibility::new(window, activation, actions).map(Self)
        }

        pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
            self.0.update_if_active(updater);
        }

        pub fn set_focused(&mut self, focused: bool) {
            self.0.set_focused(focused);
        }

        pub fn set_window_bounds(&mut self, _outer: Rect, _inner: Rect) {}
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use super::*;
    use iron_platform_ios::a11y::ViewAccessibility;

    pub(super) struct Adapter(ViewAccessibility);

    impl Adapter {
        pub fn new(
            window: WindowHandle<'_>,
            activation: impl 'static + ActivationHandler,
            actions: impl 'static + ActionHandler,
            deactivation: impl 'static + DeactivationHandler,
        ) -> Option<Self> {
            ViewAccessibility::new(window, activation, actions, deactivation).map(Self)
        }

        pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
            self.0.update_if_active(updater);
        }

        pub fn set_focused(&mut self, _focused: bool) {}

        pub fn set_window_bounds(&mut self, _outer: Rect, _inner: Rect) {}
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod platform {
    use super::*;

    pub(super) struct Adapter(accesskit_unix::Adapter);

    impl Adapter {
        pub fn new(
            _window: WindowHandle<'_>,
            activation: impl 'static + ActivationHandler + Send,
            actions: impl 'static + ActionHandler + Send,
            deactivation: impl 'static + DeactivationHandler + Send,
        ) -> Option<Self> {
            Some(Self(accesskit_unix::Adapter::new(
                activation,
                actions,
                deactivation,
            )))
        }

        pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
            self.0.update_if_active(updater);
        }

        pub fn set_focused(&mut self, focused: bool) {
            self.0.update_window_focus_state(focused);
        }

        pub fn set_window_bounds(&mut self, outer: Rect, inner: Rect) {
            self.0.set_root_window_bounds(outer, inner);
        }
    }
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
mod platform {
    use super::*;

    pub(super) struct Adapter;

    impl Adapter {
        pub fn new(
            _window: WindowHandle<'_>,
            _activation: impl 'static + ActivationHandler,
            _actions: impl 'static + ActionHandler,
            _deactivation: impl 'static + DeactivationHandler,
        ) -> Option<Self> {
            Some(Self)
        }

        pub fn update_if_active(&mut self, _updater: impl FnOnce() -> TreeUpdate) {}

        pub fn set_focused(&mut self, _focused: bool) {}

        pub fn set_window_bounds(&mut self, _outer: Rect, _inner: Rect) {}
    }
}

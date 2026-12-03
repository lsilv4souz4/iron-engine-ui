//! The system accessibility adapter of one window, fed from winit events.
//! The adapter itself (one per system) is `iron_platform_detect::a11y`; this
//! is only the winit side: the window handle and the events it needs.
use accesskit::{ActionHandler, ActivationHandler, DeactivationHandler, Rect, TreeUpdate};
use iron_platform_detect::a11y::WindowAccessibility;
use raw_window_handle::HasWindowHandle;
use winit::{event::WindowEvent, window::Window};

pub(crate) struct SystemAdapter {
    /// `None` when the system refused the window (no handle, or a handle of
    /// another kind): the app runs, without a tree for assistive technology.
    inner: Option<WindowAccessibility>,
}

impl SystemAdapter {
    /// Attaches the adapter to `window`, which must not have been shown yet:
    /// an assistive technology that reads the window before the adapter
    /// exists keeps the tree of an empty window.
    pub fn new(
        window: &Window,
        activation: impl 'static + ActivationHandler + Send,
        actions: impl 'static + ActionHandler + Send,
        deactivation: impl 'static + DeactivationHandler + Send,
    ) -> Self {
        debug_assert!(
            window.is_visible() != Some(true),
            "the accessibility adapter must be created before the window is first shown"
        );
        let inner = window
            .window_handle()
            .ok()
            .and_then(|handle| WindowAccessibility::new(handle, activation, actions, deactivation));
        if inner.is_none() {
            crate::log::log_warn!(
                "[iron-engine-ui] accessibility: the window has no handle the system adapter accepts"
            );
        }
        Self { inner }
    }

    /// Window events the system adapter needs: focus, and the window's
    /// rectangles on the screen when it moves or changes size. Called before
    /// the host handles the event.
    pub fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        let Some(inner) = &mut self.inner else {
            return;
        };
        // The value the event carries wins over the one the window reports.
        let mut moved_to: Option<(f64, f64)> = None;
        let mut resized_to: Option<(f64, f64)> = None;
        match event {
            WindowEvent::Focused(focused) => {
                inner.set_focused(*focused);
                return;
            }
            WindowEvent::Moved(position) => moved_to = Some(position.cast::<f64>().into()),
            WindowEvent::Resized(size) => resized_to = Some(size.cast::<f64>().into()),
            _ => return,
        }
        let outer_position = moved_to.unwrap_or_else(|| {
            window
                .outer_position()
                .unwrap_or_default()
                .cast::<f64>()
                .into()
        });
        let outer_size: (f64, f64) = window.outer_size().cast::<f64>().into();
        let inner_position: (f64, f64) = window
            .inner_position()
            .unwrap_or_default()
            .cast::<f64>()
            .into();
        let inner_size = resized_to.unwrap_or_else(|| window.inner_size().cast::<f64>().into());
        inner.set_window_bounds(
            Rect::from_origin_size(outer_position, outer_size),
            Rect::from_origin_size(inner_position, inner_size),
        );
    }

    /// Applies `updater`'s tree only when an assistive technology is
    /// listening. If the activation handler answered with no tree, the first
    /// update must carry the whole tree.
    pub fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
        if let Some(inner) = &mut self.inner {
            inner.update_if_active(updater);
        }
    }
}

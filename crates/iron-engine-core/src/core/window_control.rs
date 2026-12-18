//! # Window requests and window chrome state
//!
//! Widgets that draw the window's own title bar (`Md3TitleBar`) need to ask
//! the window to move, minimize, maximize or close, and need to read whether
//! it is maximized or active. Neither depends on a windowing library:
//!
//! * [`request_window`] posts a [`WindowRequest`] to a per-thread queue (the UI
//!   thread's), in the same spirit as
//!   [`announce`](crate::core::accessibility::announce). The native host drains
//!   it every frame with [`take_window_requests`] and calls the window system.
//!   With no host (headless tests) the requests stay queued and the test reads
//!   them with [`take_window_requests`].
//! * [`window_chrome`] returns the [`WindowChrome`] signals of the main window.
//!   The host keeps them up to date; widgets read them while painting and
//!   subscribe to repaint when they change. Without a host they keep their
//!   defaults (restored, active, system title bar, no inset).
//! * [`set_maximize_button_rect`] lets the title bar publish where its
//!   maximize button is, so the Windows host can offer the snap layouts menu
//!   over it.
//!
//! Everything here is per thread and costs nothing while nobody posts.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use crate::core::graph::Signal;
use crate::core::widget::WidgetId;
use crate::layout::engine::LayoutRect;

/// What a widget asks of the window that holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum WindowRequest {
    /// Start moving the window with the pointer (the primary button is down).
    StartDrag,
    /// Minimize (iconify) the window.
    Minimize,
    /// Maximize the window, or restore it when it is maximized.
    ToggleMaximize,
    /// Close the window, through the same path as the system close button
    /// (the app's close handler may still veto it).
    Close,
    /// Show the system window menu (Restore, Move, Size, Minimize, Maximize,
    /// Close) at a point of the window, in logical pixels.
    ShowSystemMenu {
        /// Horizontal position in the window, in logical pixels.
        x: f32,
        /// Vertical position in the window, in logical pixels.
        y: f32,
    },
    /// Do what the system does on a double click of a title bar.
    /// The host reads the user's preference where the system has one (macOS
    /// "Double-click a window's title bar to": zoom, minimize or nothing) and
    /// toggles maximize elsewhere.
    TitleBarDoubleClick,
}

/// Requests kept between two frames; the oldest are dropped.
pub const WINDOW_REQUEST_CAPACITY: usize = 8;

iron_thread_store::thread_store! {
    static REQUESTS: RefCell<VecDeque<WindowRequest>> = const { RefCell::new(VecDeque::new()) };
    static CHROME: Cell<Option<WindowChrome>> = const { Cell::new(None) };
    static MAXIMIZE_BUTTON: Cell<MaximizeButton> = const {
        Cell::new(MaximizeButton { owner: None, rect: None, changed: false })
    };
}

/// Posts `request` for the window of this thread's UI. The host applies it on
/// its next frame; with no host it stays queued for tests to read.
pub fn request_window(request: WindowRequest) {
    REQUESTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        while queue.len() >= WINDOW_REQUEST_CAPACITY {
            queue.pop_front();
        }
        queue.push_back(request);
    });
}

/// Requests pending on this thread.
pub fn pending_window_requests() -> usize {
    REQUESTS.with(|queue| queue.borrow().len())
}

/// Takes out the pending requests, oldest first. With none it does not allocate.
pub fn take_window_requests() -> Vec<WindowRequest> {
    REQUESTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        if queue.is_empty() {
            Vec::new()
        } else {
            queue.drain(..).collect()
        }
    })
}

/// State of the main window that an app-drawn title bar reads. Each field is
/// a [`Signal`]: read it while painting and subscribe to repaint on change.
/// The native host writes them; nothing else should.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowChrome {
    /// The window is maximized (the maximize button shows "Restore").
    pub maximized: Signal<bool>,
    /// The window is the active (focused) one. An inactive title bar dims its text.
    pub active: Signal<bool>,
    /// The app draws the title bar: the system one is hidden
    /// (`WinitApp::with_custom_title_bar(true)`), so the title bar shows its
    /// own window buttons where the platform expects them.
    pub custom_title_bar: Signal<bool>,
    /// Width, in dp, kept free at the leading edge of the title bar for the
    /// system's own window controls (the macOS traffic lights); 0 elsewhere.
    pub leading_inset: Signal<f32>,
    /// The pointer is over the maximize button, as seen by the system (on
    /// Windows the button is a non-client area while snap layouts are on, so
    /// the widget does not get the pointer there).
    pub maximize_hovered: Signal<bool>,
}

impl WindowChrome {
    fn create() -> Self {
        Self {
            maximized: Signal::new_unscoped(false),
            active: Signal::new_unscoped(true),
            custom_title_bar: Signal::new_unscoped(false),
            leading_inset: Signal::new_unscoped(0.0),
            maximize_hovered: Signal::new_unscoped(false),
        }
    }

    fn alive(&self) -> bool {
        self.maximized.is_alive()
            && self.active.is_alive()
            && self.custom_title_bar.is_alive()
            && self.leading_inset.is_alive()
            && self.maximize_hovered.is_alive()
    }
}

/// The [`WindowChrome`] of this thread's main window, created on first use
/// (restored, active, system title bar, no inset). Cheap: the signals are
/// copied handles.
pub fn window_chrome() -> WindowChrome {
    CHROME.with(|cell| match cell.get() {
        Some(chrome) if chrome.alive() => chrome,
        _ => {
            let chrome = WindowChrome::create();
            cell.set(Some(chrome));
            chrome
        }
    })
}

#[derive(Debug, Clone, Copy)]
struct MaximizeButton {
    owner: Option<WidgetId>,
    rect: Option<LayoutRect>,
    changed: bool,
}

/// Publishes where the maximize button of the app-drawn title bar is, in
/// logical window coordinates (`None`: there is none). `owner` is the button's
/// widget; a later `None` from another owner is ignored, so a title bar that
/// goes away does not clear the one that replaced it.
pub fn set_maximize_button_rect(owner: WidgetId, rect: Option<LayoutRect>) {
    MAXIMIZE_BUTTON.with(|cell| {
        let mut state = cell.get();
        if rect.is_none() && state.owner.is_some() && state.owner != Some(owner) {
            return;
        }
        if state.rect != rect || (rect.is_some() && state.owner != Some(owner)) {
            state.changed = true;
        }
        state.owner = rect.map(|_| owner);
        state.rect = rect;
        cell.set(state);
    });
}

/// The maximize button rectangle, when it changed since the last call.
/// `Some(None)` means the button went away. The host calls it after layout.
pub fn take_maximize_button_rect_change() -> Option<Option<LayoutRect>> {
    MAXIMIZE_BUTTON.with(|cell| {
        let mut state = cell.get();
        if !state.changed {
            return None;
        }
        state.changed = false;
        cell.set(state);
        Some(state.rect)
    })
}

/// The maximize button rectangle published now, if any.
pub fn maximize_button_rect() -> Option<LayoutRect> {
    MAXIMIZE_BUTTON.with(|cell| cell.get().rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_queue_in_order_and_drain_once() {
        assert!(take_window_requests().is_empty());
        request_window(WindowRequest::StartDrag);
        request_window(WindowRequest::ShowSystemMenu { x: 3.0, y: 4.0 });
        assert_eq!(pending_window_requests(), 2);
        assert_eq!(
            take_window_requests(),
            vec![
                WindowRequest::StartDrag,
                WindowRequest::ShowSystemMenu { x: 3.0, y: 4.0 }
            ]
        );
        assert_eq!(pending_window_requests(), 0);
    }

    #[test]
    fn the_queue_keeps_only_the_newest() {
        for _ in 0..WINDOW_REQUEST_CAPACITY {
            request_window(WindowRequest::Minimize);
        }
        request_window(WindowRequest::Close);
        let taken = take_window_requests();
        assert_eq!(taken.len(), WINDOW_REQUEST_CAPACITY);
        assert_eq!(taken.last(), Some(&WindowRequest::Close));
    }

    #[test]
    fn chrome_defaults_and_is_shared_on_the_thread() {
        let chrome = window_chrome();
        assert!(!chrome.maximized.get_untracked());
        assert!(chrome.active.get_untracked());
        assert!(!chrome.custom_title_bar.get_untracked());
        assert_eq!(chrome.leading_inset.get_untracked(), 0.0);
        chrome.maximized.set(true);
        assert!(window_chrome().maximized.get_untracked());
        assert_eq!(window_chrome(), chrome);
    }

    #[test]
    fn maximize_rect_reports_changes_once_and_ignores_stale_owners() {
        let a = WidgetId::next();
        let b = WidgetId::next();
        let rect = LayoutRect::new(10.0, 0.0, 46.0, 40.0);
        set_maximize_button_rect(a, Some(rect));
        assert_eq!(take_maximize_button_rect_change(), Some(Some(rect)));
        assert_eq!(take_maximize_button_rect_change(), None);
        set_maximize_button_rect(a, Some(rect));
        assert_eq!(take_maximize_button_rect_change(), None, "same rect");
        set_maximize_button_rect(b, None);
        assert_eq!(maximize_button_rect(), Some(rect), "not b's button");
        set_maximize_button_rect(a, None);
        assert_eq!(take_maximize_button_rect_change(), Some(None));
    }
}

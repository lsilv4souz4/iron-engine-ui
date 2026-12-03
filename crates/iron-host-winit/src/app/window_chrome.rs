//! The app-drawn title bar.
//!
//! * `with_custom_title_bar(true)` creates the main window without the system
//!   title bar: no decorations on Windows and Linux; on macOS a transparent
//!   title bar over a full-size content view, with the title hidden and the
//!   traffic lights kept.
//! * Widgets post [`WindowRequest`]s (`iron_engine_core::core::window_control`); the
//!   host drains them after input and once per loop iteration and calls winit.
//! * The [`window_chrome`] signals follow the window: maximized (on resize),
//!   active (on focus), custom title bar and the macOS leading inset.
//! * Without decorations winit leaves no resize frame on Windows (its
//!   `WM_NCCALCSIZE` makes the whole window client area and it never answers
//!   `WM_NCHITTEST` with an edge) nor on Linux, so the host keeps 6 dp edge
//!   zones: the cursor shows the resize arrow there and a press starts
//!   `drag_resize_window`.
//! * On Windows the undecorated window keeps the system drop shadow
//!   and the Windows 11 rounded corners (a 1px DWM frame extended into the
//!   client area; see `with_custom_title_bar` in the winit copy).
//! * [`WindowRequest::TitleBarDoubleClick`] follows the system
//!   preference (`NativeWindowQueries::title_bar_double_click_action`: the
//!   macOS "Double-click a window's title bar to" setting) and maximizes or
//!   restores where there is none.
//! * On Windows the maximize button rectangle published by the title bar goes
//!   to the platform (`NativeWindowQueries::set_title_bar_regions`), which
//!   answers `HTMAXBUTTON` there so Windows 11 shows the snap layouts menu.

use super::*;
use iron_engine_core::core::cursor::CursorIcon;
use iron_engine_core::core::window_control::{
    take_maximize_button_rect_change, take_window_requests, window_chrome, WindowRequest,
};
use std::sync::atomic::{AtomicBool, Ordering};
use winit::window::ResizeDirection;

/// Width of the resize zones along the edges of an undecorated window, in dp.
pub(crate) const RESIZE_BORDER_DP: f32 = 6.0;
/// Width kept for the macOS traffic lights, in dp (winit gives no measure).
pub(crate) const MACOS_LEADING_INSET_DP: f32 = 72.0;

/// What the host asks of a window. Implemented for winit's window, and by a
/// recorder in tests.
pub(crate) trait WindowControl {
    /// Starts moving the window with the pointer.
    fn drag_window(&self) -> bool;
    /// Minimizes or restores the window.
    fn set_minimized(&self, minimized: bool);
    /// Maximizes or restores the window.
    fn set_maximized(&self, maximized: bool);
    /// Whether the window is maximized now.
    fn is_maximized(&self) -> bool;
    /// Shows the system window menu at a point of the window, in logical pixels.
    fn show_window_menu(&self, x: f32, y: f32);
    /// The system action for a title bar double click, read now
    /// (maximize where the system has no such preference).
    fn title_bar_double_click_action(&self) -> crate::platform::TitleBarDoubleClickAction {
        crate::platform::shared()
            .window
            .title_bar_double_click_action()
            .unwrap_or_default()
    }
}

impl WindowControl for Window {
    fn drag_window(&self) -> bool {
        Window::drag_window(self).is_ok()
    }
    fn set_minimized(&self, minimized: bool) {
        Window::set_minimized(self, minimized);
    }
    fn set_maximized(&self, maximized: bool) {
        Window::set_maximized(self, maximized);
    }
    fn is_maximized(&self) -> bool {
        Window::is_maximized(self)
    }
    fn show_window_menu(&self, x: f32, y: f32) {
        Window::show_window_menu(
            self,
            winit::dpi::Position::Logical(winit::dpi::LogicalPosition::new(
                f64::from(x),
                f64::from(y),
            )),
        );
    }
}

/// What applying one request did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestEffect {
    /// The window was asked; nothing else to do.
    Applied,
    /// The system now moves the window: the press belongs to it.
    DragStarted,
    /// The maximized state was flipped to this value.
    Maximized(bool),
    /// The app must close the window through its close path.
    Close,
    /// Nothing happened (the system refused, or an unknown request).
    Ignored,
}

/// Maps one request to the window call.
pub(crate) fn apply_window_request(
    window: &dyn WindowControl,
    request: WindowRequest,
) -> RequestEffect {
    match request {
        WindowRequest::StartDrag => {
            if window.drag_window() {
                RequestEffect::DragStarted
            } else {
                RequestEffect::Ignored
            }
        }
        WindowRequest::Minimize => {
            window.set_minimized(true);
            RequestEffect::Applied
        }
        WindowRequest::ToggleMaximize => toggle_maximize(window),
        WindowRequest::TitleBarDoubleClick => {
            use crate::platform::TitleBarDoubleClickAction as Action;
            match window.title_bar_double_click_action() {
                Action::Minimize => {
                    window.set_minimized(true);
                    RequestEffect::Applied
                }
                Action::None => RequestEffect::Ignored,
                _ => toggle_maximize(window),
            }
        }
        WindowRequest::Close => RequestEffect::Close,
        WindowRequest::ShowSystemMenu { x, y } => {
            window.show_window_menu(x, y);
            RequestEffect::Applied
        }
        _ => RequestEffect::Ignored,
    }
}

fn toggle_maximize(window: &dyn WindowControl) -> RequestEffect {
    let maximized = !window.is_maximized();
    window.set_maximized(maximized);
    RequestEffect::Maximized(maximized)
}

/// Resize direction of the edge zone under `point` (logical), for a window of
/// `size` (logical); `None` away from the edges.
pub(crate) fn resize_direction(
    point: LogicalPoint,
    size: (f32, f32),
    border: f32,
) -> Option<ResizeDirection> {
    let (width, height) = size;
    if !(width > 2.0 * border && height > 2.0 * border) {
        return None;
    }
    let west = point.x < border;
    let east = point.x >= width - border;
    let north = point.y < border;
    let south = point.y >= height - border;
    match (north, south, west, east) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::North),
        (_, true, ..) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

fn resize_cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::East => CursorIcon::EResize,
        ResizeDirection::West => CursorIcon::WResize,
        ResizeDirection::North => CursorIcon::NResize,
        ResizeDirection::South => CursorIcon::SResize,
        ResizeDirection::NorthEast => CursorIcon::NeResize,
        ResizeDirection::NorthWest => CursorIcon::NwResize,
        ResizeDirection::SouthEast => CursorIcon::SeResize,
        ResizeDirection::SouthWest => CursorIcon::SwResize,
    }
}

/// Host state of the custom title bar.
#[derive(Debug, Default)]
pub(crate) struct TitleBarHost {
    /// Resize edge under the pointer (its cursor is shown).
    edge: Option<ResizeDirection>,
    /// Snap layouts hover reported by the platform: (hovered, changed).
    hover: Arc<(AtomicBool, AtomicBool)>,
}

impl TitleBarHost {
    /// The resize cursor of the edge zone under the pointer, if any.
    pub(crate) fn edge_cursor(&self) -> Option<CursorIcon> {
        self.edge.map(resize_cursor)
    }
}

impl WinitApp {
    /// The app draws the main window's title bar (`Md3TitleBar`) in
    /// place of the system one. The window is created without decorations on
    /// Windows and Linux, and on macOS with a transparent title bar over a
    /// full-size content view (title hidden, traffic lights kept). Applies to
    /// the window created after the call. No effect on web and mobile.
    pub fn with_custom_title_bar(mut self, custom: bool) -> Self {
        self.custom_title_bar = custom;
        self
    }

    /// Whether the main window's title bar is drawn by the app.
    pub fn has_custom_title_bar(&self) -> bool {
        self.custom_title_bar
    }

    /// Main window attributes for the custom title bar, if any.
    pub(super) fn title_bar_attributes(
        &self,
        attributes: winit::window::WindowAttributes,
    ) -> winit::window::WindowAttributes {
        if !self.custom_title_bar {
            return attributes;
        }
        // The per-OS choice (macOS keeps its traffic lights over a full-size
        // content view; elsewhere no decorations) lives in the winit copy.
        attributes.with_custom_title_bar()
    }

    /// Whether the host keeps resize zones along the window edges.
    fn keeps_resize_edges(&self) -> bool {
        self.custom_title_bar
            && matches!(
                crate::platform::shared().family,
                crate::platform::OsFamily::Windows | crate::platform::OsFamily::Linux
            )
    }

    /// Publishes the window chrome state once the main window exists.
    pub(super) fn init_window_chrome(&mut self) {
        let chrome = window_chrome();
        let family = crate::platform::shared().family;
        let desktop = matches!(
            family,
            crate::platform::OsFamily::Windows
                | crate::platform::OsFamily::MacOs
                | crate::platform::OsFamily::Linux
        );
        let custom = self.custom_title_bar && desktop;
        chrome.custom_title_bar.set_if_changed(custom);
        let inset = if custom && family == crate::platform::OsFamily::MacOs {
            MACOS_LEADING_INSET_DP
        } else {
            0.0
        };
        chrome.leading_inset.set_if_changed(inset);
        self.sync_window_chrome();
    }

    /// Reads the maximized state from the main window. True when it changed.
    pub(super) fn sync_window_chrome(&mut self) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let changed = window_chrome()
            .maximized
            .set_if_changed(window.is_maximized());
        if changed {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
        changed
    }

    /// The main window gained or lost focus.
    pub(super) fn window_chrome_focused(&mut self, focused: bool) {
        if window_chrome().active.set_if_changed(focused) {
            if let Some(window) = &self.window {
                request_redraw(window.as_ref(), &self.diagnostics);
            }
        }
    }

    /// Applies the window requests posted by widgets. Costs one thread-local
    /// read when there are none.
    pub(super) fn drain_window_requests(&mut self, event_loop: &ActiveEventLoop) {
        let requests = take_window_requests();
        if requests.is_empty() {
            return;
        }
        let Some(window) = self.window.clone() else {
            return;
        };
        for request in requests {
            match apply_window_request(window.as_ref(), request) {
                RequestEffect::DragStarted => {
                    // The system's move loop takes the press: release it here
                    // so no widget stays pressed.
                    self.edge_cursor(None);
                    if let Some(root) = &mut self.root_widget {
                        self.interaction_manager
                            .cancel_interaction(root, &self.box_map);
                    }
                }
                RequestEffect::Maximized(maximized) => {
                    window_chrome().maximized.set_if_changed(maximized);
                    request_redraw(window.as_ref(), &self.diagnostics);
                }
                RequestEffect::Close => {
                    if self.close_vetoed() || !self.approve_native_shutdown() {
                        request_redraw(window.as_ref(), &self.diagnostics);
                        continue;
                    }
                    self.telemetry_finish("window_closed");
                    event_loop.exit();
                    return;
                }
                RequestEffect::Applied | RequestEffect::Ignored => {}
            }
        }
    }

    /// Pointer moved over the main window: shows the resize cursor on an edge
    /// zone. True when the pointer is on an edge (the widgets do not get it).
    pub(super) fn title_bar_pointer_moved(&mut self, logical: LogicalPoint) -> bool {
        if !self.keeps_resize_edges() {
            return false;
        }
        let edge = self.resize_edge_at(logical);
        self.edge_cursor(edge);
        edge.is_some()
    }

    /// Primary press on an edge zone: starts the system resize. True when the
    /// press was taken.
    pub(super) fn title_bar_pointer_pressed(&mut self, logical: LogicalPoint, button: u8) -> bool {
        if button != 0 || !self.keeps_resize_edges() {
            return false;
        }
        let Some(direction) = self.resize_edge_at(logical) else {
            return false;
        };
        let Some(window) = &self.window else {
            return false;
        };
        window.drag_resize_window(direction).is_ok()
    }

    fn resize_edge_at(&self, logical: LogicalPoint) -> Option<ResizeDirection> {
        let window = self.window.as_ref()?;
        if window.is_maximized() || window.fullscreen().is_some() {
            return None;
        }
        let size = window.inner_size();
        let scale = if self.scale_factor > 0.0 {
            self.scale_factor
        } else {
            1.0
        };
        resize_direction(
            logical,
            (size.width as f32 / scale, size.height as f32 / scale),
            RESIZE_BORDER_DP,
        )
    }

    fn edge_cursor(&mut self, edge: Option<ResizeDirection>) {
        if self.title_bar.edge == edge {
            return;
        }
        self.title_bar.edge = edge;
        // Off the edge, the widgets' cursor comes back.
        self.sync_main_cursor();
    }

    /// After layout: hands the maximize button rectangle to the platform (snap
    /// layouts on Windows 11). Costs one thread-local read when it did not move.
    /// Takes the fields it needs, so the frame path can call it while it
    /// holds the root widget.
    pub(super) fn sync_title_bar_regions(
        custom_title_bar: bool,
        window: Option<&Window>,
        scale_factor: f32,
        title_bar: &TitleBarHost,
        wake: &MainHandle,
    ) {
        let Some(rect) = take_maximize_button_rect_change() else {
            return;
        };
        if !custom_title_bar {
            return;
        }
        let Some(handle) = window.and_then(crate::native_queries::window_handle) else {
            return;
        };
        let scale = if scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let regions = crate::platform::TitleBarRegions {
            maximize_button: rect.map(|r| {
                [
                    (r.x * scale).round() as i32,
                    (r.y * scale).round() as i32,
                    (r.width * scale).round() as i32,
                    (r.height * scale).round() as i32,
                ]
            }),
        };
        let hover = title_bar.hover.clone();
        let wake = wake.clone();
        let on_hover: crate::platform::TitleBarHoverFn = Arc::new(move |hovered| {
            hover.0.store(hovered, Ordering::Release);
            hover.1.store(true, Ordering::Release);
            wake.wake();
        });
        // Unsupported off Windows: the title bar keeps its own button there.
        let _ = crate::platform::shared()
            .window
            .set_title_bar_regions(handle, regions, on_hover);
    }

    /// A wake from the platform: applies the snap layouts hover to the chrome.
    pub(super) fn service_title_bar_hover(&mut self) {
        let hover = &self.title_bar.hover;
        if !hover.1.swap(false, Ordering::AcqRel) {
            return;
        }
        let hovered = hover.0.load(Ordering::Acquire);
        if window_chrome().maximize_hovered.set_if_changed(hovered) {
            if let Some(window) = &self.window {
                request_redraw(window.as_ref(), &self.diagnostics);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<String>>,
        maximized: Cell<bool>,
        drag_ok: Cell<bool>,
        double_click: Cell<crate::platform::TitleBarDoubleClickAction>,
    }

    impl WindowControl for Recorder {
        fn drag_window(&self) -> bool {
            self.calls.borrow_mut().push("drag_window".into());
            self.drag_ok.get()
        }
        fn set_minimized(&self, minimized: bool) {
            self.calls
                .borrow_mut()
                .push(format!("set_minimized({minimized})"));
        }
        fn set_maximized(&self, maximized: bool) {
            self.maximized.set(maximized);
            self.calls
                .borrow_mut()
                .push(format!("set_maximized({maximized})"));
        }
        fn is_maximized(&self) -> bool {
            self.maximized.get()
        }
        fn show_window_menu(&self, x: f32, y: f32) {
            self.calls
                .borrow_mut()
                .push(format!("show_window_menu({x}, {y})"));
        }
        fn title_bar_double_click_action(&self) -> crate::platform::TitleBarDoubleClickAction {
            self.double_click.get()
        }
    }

    #[test]
    fn title_bar_double_click_follows_the_system_preference() {
        use crate::platform::TitleBarDoubleClickAction as Action;
        let window = Recorder::default();
        window.double_click.set(Action::Minimize);
        assert_eq!(
            apply_window_request(&window, WindowRequest::TitleBarDoubleClick),
            RequestEffect::Applied
        );
        window.double_click.set(Action::None);
        assert_eq!(
            apply_window_request(&window, WindowRequest::TitleBarDoubleClick),
            RequestEffect::Ignored
        );
        window.double_click.set(Action::Maximize);
        assert_eq!(
            apply_window_request(&window, WindowRequest::TitleBarDoubleClick),
            RequestEffect::Maximized(true)
        );
        assert_eq!(
            *window.calls.borrow(),
            vec!["set_minimized(true)", "set_maximized(true)"]
        );
    }

    #[test]
    fn each_request_maps_to_its_window_call() {
        let window = Recorder::default();
        window.drag_ok.set(true);
        assert_eq!(
            apply_window_request(&window, WindowRequest::StartDrag),
            RequestEffect::DragStarted
        );
        assert_eq!(
            apply_window_request(&window, WindowRequest::Minimize),
            RequestEffect::Applied
        );
        assert_eq!(
            apply_window_request(&window, WindowRequest::ToggleMaximize),
            RequestEffect::Maximized(true)
        );
        assert_eq!(
            apply_window_request(&window, WindowRequest::ToggleMaximize),
            RequestEffect::Maximized(false)
        );
        assert_eq!(
            apply_window_request(&window, WindowRequest::ShowSystemMenu { x: 12.0, y: 8.0 }),
            RequestEffect::Applied
        );
        assert_eq!(
            apply_window_request(&window, WindowRequest::Close),
            RequestEffect::Close
        );
        assert_eq!(
            *window.calls.borrow(),
            vec![
                "drag_window",
                "set_minimized(true)",
                "set_maximized(true)",
                "set_maximized(false)",
                "show_window_menu(12, 8)",
            ]
        );
    }

    #[test]
    fn a_refused_drag_is_ignored() {
        let window = Recorder::default();
        assert_eq!(
            apply_window_request(&window, WindowRequest::StartDrag),
            RequestEffect::Ignored
        );
    }

    #[test]
    fn edges_and_corners_resize_the_matching_way() {
        let size = (800.0, 600.0);
        let at = |x, y| resize_direction(LogicalPoint::new(x, y), size, RESIZE_BORDER_DP);
        assert_eq!(at(2.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(at(797.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(at(400.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(at(400.0, 599.0), Some(ResizeDirection::South));
        assert_eq!(at(1.0, 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(799.0, 1.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(1.0, 599.0), Some(ResizeDirection::SouthWest));
        assert_eq!(at(799.0, 599.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(400.0, 300.0), None);
        assert_eq!(at(10.0, 10.0), None);
        assert_eq!(
            resize_direction(LogicalPoint::new(1.0, 1.0), (10.0, 10.0), 6.0),
            None,
            "a window too small has no edges"
        );
    }

    #[test]
    fn custom_title_bar_flag_and_queue_without_a_window() {
        let app = WinitApp::new("Barra", 800, 600).with_custom_title_bar(true);
        assert!(app.has_custom_title_bar());
        assert!(!WinitApp::new("Sistema", 800, 600).has_custom_title_bar());
        let attributes = app.title_bar_attributes(Window::default_attributes());
        let mac = iron_platform_detect::detect_family() == iron_platform::OsFamily::MacOs;
        assert_eq!(attributes.decorations, mac);
        let windows = iron_platform_detect::detect_family() == iron_platform::OsFamily::Windows;
        assert_eq!(
            attributes.undecorated_shadow(),
            windows,
            "Windows keeps the system shadow without the system title bar"
        );
        assert!(!Window::default_attributes().undecorated_shadow());
    }

    #[test]
    fn requests_wait_in_the_queue_without_a_window() {
        iron_engine_core::core::window_control::request_window(WindowRequest::Minimize);
        assert_eq!(
            iron_engine_core::core::window_control::pending_window_requests(),
            1
        );
        assert_eq!(take_window_requests(), vec![WindowRequest::Minimize]);
    }
}

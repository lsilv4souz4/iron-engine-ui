//! Read-only native window queries used at the native docking boundary,
//! answered by `platform::shared().window` (`NativeWindowQueries`). Platforms
//! without the capability (stubs) answer `None`/`false`, so the native panel
//! drag stays off there instead of guessing window order. No handles are
//! owned/freed and no window/widget is accessed from another thread.
use crate::platform;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Native handle of `window`: HWND on Windows, the X11 window id on X11, the
/// content NSView on macOS, the UIView on iOS (safe areas and
/// traits are read from it); `None` elsewhere (Wayland has no global window id).
pub(crate) fn window_handle(window: &Window) -> Option<isize> {
    handle(window)
}

fn handle(window: &Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        RawWindowHandle::Xlib(h) => isize::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => isize::try_from(h.window.get()).ok(),
        // The content NSView: the macOS WebView embeds its page in it.
        RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr() as isize),
        RawWindowHandle::UiKit(h) => Some(h.ui_view.as_ptr() as isize),
        _ => None,
    }
}

/// `true` when the platform can drive native cross-window panel drags.
pub(super) fn drag_supported() -> bool {
    platform::shared()
        .window
        .capabilities()
        .supports_native_panel_drag()
}

pub(super) fn pointer_screen() -> Option<[f64; 2]> {
    platform::shared()
        .window
        .pointer_screen()
        .map(|p| [p[0] as f64, p[1] as f64])
}

pub(super) fn top_window_at(window: &Window, screen: [f64; 2]) -> bool {
    if !screen
        .iter()
        .all(|v| v.is_finite() && *v >= i32::MIN as f64 && *v <= i32::MAX as f64)
    {
        return false;
    }
    let top = platform::shared()
        .window
        .top_window_at([screen[0] as i32, screen[1] as i32]);
    handle(window).is_some_and(|id| Some(id) == top)
}

/// The window holds the mouse capture. Platforms without capture queries
/// never start a native drag, so for them this is vacuously `true`.
pub(super) fn capture_ok(window: &Window) -> bool {
    !drag_supported()
        || handle(window).is_some_and(|id| Some(id) == platform::shared().window.captured_window())
}

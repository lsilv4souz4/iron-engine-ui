//! Windows 11 snap layouts over an app-drawn maximize button.
//!
//! A window without the system title bar draws its own window buttons, so
//! Windows does not know where "maximize" is and never shows the snap layouts
//! menu. This module subclasses the window and answers `WM_NCHITTEST` with
//! `HTMAXBUTTON` over the rectangle the app reports. Windows then treats that
//! area as its maximize button: hovering shows the snap layouts flyout, and the
//! area sends non-client mouse messages instead of client ones. The subclass
//! turns the click into `SC_MAXIMIZE`/`SC_RESTORE` and reports hover changes
//! to the host, since the app's widget no longer sees the pointer there.
//!
//! The subclass stays installed until the window is destroyed; an empty
//! region turns it into a plain pass-through.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

use iron_platform::{PlatformError, PlatformResult, TitleBarHoverFn, TitleBarRegions};
use windows_sys::Win32::Foundation::{HWND, POINT};

/// Per-window state read by the subclass procedure.
struct CaptionData {
    rect: [AtomicI32; 4],
    has_button: AtomicBool,
    hovered: AtomicBool,
    on_hover: Mutex<Option<TitleBarHoverFn>>,
}

/// Windows whose subclass is installed: `(hwnd, data pointer)`.
static INSTALLED: Mutex<Vec<(isize, usize)>> = Mutex::new(Vec::new());

fn installed() -> std::sync::MutexGuard<'static, Vec<(isize, usize)>> {
    INSTALLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a client point falls on the reported maximize button.
fn over_button(data: &CaptionData, x: i32, y: i32) -> bool {
    if !data.has_button.load(Ordering::Acquire) {
        return false;
    }
    let [rx, ry, rw, rh] = [
        data.rect[0].load(Ordering::Relaxed),
        data.rect[1].load(Ordering::Relaxed),
        data.rect[2].load(Ordering::Relaxed),
        data.rect[3].load(Ordering::Relaxed),
    ];
    x >= rx && y >= ry && x < rx.saturating_add(rw) && y < ry.saturating_add(rh)
}

fn set_hovered(data: &CaptionData, hovered: bool) {
    if data.hovered.swap(hovered, Ordering::AcqRel) == hovered {
        return;
    }
    let callback = data
        .on_hover
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(callback) = callback {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(hovered)));
    }
}

/// Signed screen coordinates packed in a mouse message's `LPARAM`.
fn lparam_point(lparam: isize) -> POINT {
    POINT {
        x: i32::from((lparam & 0xFFFF) as u16 as i16),
        y: i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16),
    }
}

/// Subclass procedure of a window with a custom title bar. Windows calls it
/// on the window's own thread.
///
/// # Safety
///
/// Called only by the system as the subclass installed by
/// `set_title_bar_regions`, with `data` the `CaptureData` box registered with
/// it; that box is freed here on `WM_NCDESTROY`, after the subclass is removed.
unsafe extern "system" fn caption_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    data: usize,
) -> isize {
    use windows_sys::Win32::{
        Graphics::Gdi::ScreenToClient,
        UI::{
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT},
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::{
                IsZoomed, PostMessageW, HTMAXBUTTON, SC_MAXIMIZE, SC_RESTORE, WM_MOUSEMOVE,
                WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
                WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SYSCOMMAND,
            },
        },
    };
    // SAFETY: `data` is the Box registered with this subclass; it is freed only
    // below, on WM_NCDESTROY, after the subclass was removed.
    let state = unsafe { &*(data as *const CaptionData) };
    let max_button = HTMAXBUTTON as usize;
    match msg {
        WM_NCHITTEST => {
            let mut point = lparam_point(lparam);
            // SAFETY: `hwnd` is the live window this procedure serves; `point`
            // is a writable POINT for the synchronous call.
            if unsafe { ScreenToClient(hwnd, &mut point) } != 0
                && over_button(state, point.x, point.y)
            {
                return HTMAXBUTTON as isize;
            }
        }
        WM_NCMOUSEMOVE if wparam == max_button => {
            if !state.hovered.load(Ordering::Acquire) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: initialized TRACKMOUSEEVENT for this window, read synchronously.
                unsafe { TrackMouseEvent(&mut track) };
            }
            set_hovered(state, true);
        }
        WM_NCMOUSEMOVE | WM_NCMOUSELEAVE | WM_MOUSEMOVE => set_hovered(state, false),
        // Windows would draw and track a classic button: the click is ours.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam == max_button => return 0,
        WM_NCLBUTTONUP if wparam == max_button => {
            // SAFETY: read-only query of the live window.
            let command = if unsafe { IsZoomed(hwnd) } != 0 {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            };
            // SAFETY: posts a standard system command to the window itself.
            unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, command as usize, 0) };
            return 0;
        }
        WM_NCDESTROY => {
            installed().retain(|(window, _)| *window != hwnd as isize);
            // SAFETY: removing the subclass from inside its own procedure is the
            // documented way to detach on destruction.
            unsafe { RemoveWindowSubclass(hwnd, Some(caption_subclass), id) };
            // SAFETY: forward first, then free: nothing reads `state` after this.
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // SAFETY: the subclass is gone and the registry entry removed, so
            // nothing else references the Box.
            drop(unsafe { Box::from_raw(data as *mut CaptionData) });
            return result;
        }
        _ => {}
    }
    // SAFETY: forward the message unchanged through the subclass chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Refuses a null or invalid window, and a window of another thread. The
/// subclass state is only touched by the window's own thread, so every call
/// that reads or writes it checks this first, not only the first install
/// (same rule as `present.rs`).
pub(crate) fn check_window_thread(hwnd: isize) -> PlatformResult<()> {
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::GetWindowThreadProcessId,
    };
    if hwnd == 0 {
        return Err(PlatformError::InvalidInput("null window".into()));
    }
    // SAFETY: GetWindowThreadProcessId only reads the handle (0 for an
    // invalid HWND); a null process-id pointer is allowed.
    let owner = unsafe { GetWindowThreadProcessId(hwnd as HWND, std::ptr::null_mut()) };
    // SAFETY: no preconditions.
    let current = unsafe { GetCurrentThreadId() };
    if owner == 0 {
        return Err(PlatformError::InvalidInput(
            "the window is not valid".into(),
        ));
    }
    if owner != current {
        return Err(PlatformError::InvalidInput(
            "the window belongs to another thread".into(),
        ));
    }
    Ok(())
}

/// Installs (once per window) or updates the snap layouts regions of `hwnd`.
/// Must be called on the window's thread; any other thread gets an error.
pub fn set_title_bar_regions(
    hwnd: isize,
    regions: TitleBarRegions,
    on_hover: TitleBarHoverFn,
) -> PlatformResult<()> {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    check_window_thread(hwnd)?;
    let mut registry = installed();
    let existing = registry
        .iter()
        .find(|(window, _)| *window == hwnd)
        .map(|(_, data)| *data);
    let data = match existing {
        Some(data) => data,
        None => {
            if regions.maximize_button.is_none() {
                return Ok(());
            }
            let handle = hwnd as HWND;
            let data = Box::into_raw(Box::new(CaptionData {
                rect: [
                    AtomicI32::new(0),
                    AtomicI32::new(0),
                    AtomicI32::new(0),
                    AtomicI32::new(0),
                ],
                has_button: AtomicBool::new(false),
                hovered: AtomicBool::new(false),
                on_hover: Mutex::new(None),
            })) as usize;
            // SAFETY: stable Box allocation and a unique callback/id pair; it is
            // freed by the procedure on WM_NCDESTROY.
            if unsafe { SetWindowSubclass(handle, Some(caption_subclass), data, data) } == 0 {
                // SAFETY: registration failed; the OS holds no reference to it.
                drop(unsafe { Box::from_raw(data as *mut CaptionData) });
                return Err(PlatformError::Failed("SetWindowSubclass failed".into()));
            }
            registry.push((hwnd, data));
            data
        }
    };
    drop(registry);
    // SAFETY: registered data lives until WM_NCDESTROY of this window, which
    // runs on this same thread, and this call runs on that thread too (checked
    // above on every call), so the Box cannot be freed while it is used here.
    let state = unsafe { &*(data as *const CaptionData) };
    *state
        .on_hover
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(on_hover);
    match regions.maximize_button {
        Some([x, y, w, h]) => {
            state.rect[0].store(x, Ordering::Relaxed);
            state.rect[1].store(y, Ordering::Relaxed);
            state.rect[2].store(w.max(0), Ordering::Relaxed);
            state.rect[3].store(h.max(0), Ordering::Relaxed);
            state.has_button.store(true, Ordering::Release);
        }
        None => {
            state.has_button.store(false, Ordering::Release);
            set_hovered(state, false);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn lparam_points_are_signed() {
        let packed = ((-5_i16 as u16 as isize) << 16) | (-20_i16 as u16 as isize);
        let point = lparam_point(packed);
        assert_eq!((point.x, point.y), (-20, -5));
    }

    #[test]
    fn hit_test_answers_maximize_only_over_the_reported_button() -> Result<(), &'static str> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, HTMAXBUTTON, WM_NCHITTEST,
            WS_OVERLAPPEDWINDOW,
        };
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class, hidden top-level test window owned
        // by this thread; destroyed by the guard below.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                400,
                300,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("test window unavailable");
        }
        struct Window(HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                // SAFETY: the test's own window, destroyed once here.
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        let _window = Window(hwnd);
        set_title_bar_regions(
            hwnd as isize,
            TitleBarRegions {
                maximize_button: Some([10, 0, 46, 30]),
            },
            Arc::new(|_| {}),
        )
        .map_err(|_| "install")?;
        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: the live test window and a writable POINT.
        unsafe {
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
        }
        let pack = |x: i32, y: i32| ((y as u16 as isize) << 16) | (x as u16 as isize);
        // SAFETY: synchronous messages to the test's own window.
        let inside =
            unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, pack(origin.x + 20, origin.y + 10)) };
        // SAFETY: as above.
        let outside =
            unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, pack(origin.x + 200, origin.y + 100)) };
        assert_eq!(inside, HTMAXBUTTON as isize);
        assert_ne!(outside, HTMAXBUTTON as isize);
        set_title_bar_regions(hwnd as isize, TitleBarRegions::default(), Arc::new(|_| {}))
            .map_err(|_| "clear")?;
        // SAFETY: as above.
        let cleared =
            unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, pack(origin.x + 20, origin.y + 10)) };
        assert_ne!(cleared, HTMAXBUTTON as isize);
        Ok(())
    }
}

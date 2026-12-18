//! Copy of a window's client area as RGBA (used by the MCP window
//! capture). `PrintWindow` with `PW_RENDERFULLCONTENT` also captures
//! DirectX/DirectComposition content. A window protected with
//! `set_capture_protection` comes out black, as for any other capture tool.
//!
//! When the desktop is not being composed (a minimised remote-desktop view,
//! a session switched away) the full-content copy comes from a redirection
//! surface that was never drawn and reads all black while reporting success.
//! A frame that comes back entirely black is therefore taken a second time by
//! asking the window to paint itself into our bitmap; a window that really is
//! black still comes back black, and a normal capture pays nothing extra.

use windows_sys::Win32::Foundation::{GetLastError, SetLastError, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows_sys::Win32::Storage::Xps::{PrintWindow, PW_CLIENTONLY};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT};

/// Header of a 32-bit top-down DIB of `width` × `height` (shared
/// with `present`).
pub(crate) fn top_down_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative height: top-down rows.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default()],
    }
}

/// Why [`capture_window_rgba`] could not copy a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowCaptureError {
    /// The window handle is null.
    NullWindow,
    /// The client area is empty or larger than 16384 pixels on a side.
    WindowSize {
        /// Client width in pixels.
        width: i32,
        /// Client height in pixels.
        height: i32,
    },
    /// A Win32 call failed.
    Os {
        /// The call that failed.
        call: &'static str,
        /// `GetLastError` right after the call. The last error is cleared
        /// before each call, so 0 means the call failed without giving a
        /// reason (GDI, `PrintWindow` and `SetWindowSubclass` do not
        /// promise one), never a stale code from an earlier call.
        code: u32,
    },
}

impl std::fmt::Display for WindowCaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullWindow => f.write_str("null window handle"),
            Self::WindowSize { width, height } => {
                write!(f, "empty or oversized window ({width}x{height})")
            }
            Self::Os { call, code } => write!(f, "{call} failed (Win32 error {code})"),
        }
    }
}

impl std::error::Error for WindowCaptureError {}

fn os_error(call: &'static str) -> WindowCaptureError {
    // SAFETY: reads the calling thread's last-error value; no arguments.
    let code = unsafe { GetLastError() };
    WindowCaptureError::Os { call, code }
}

/// Clears the thread's last error before a call that may not set it, so a
/// failure reads 0 instead of an older call's code.
fn clear_last_error() {
    // SAFETY: writes the calling thread's last-error value; no pointers.
    unsafe { SetLastError(0) };
}

/// Width, height and RGBA pixels (row-major, top-down) of the client area.
pub fn capture_window_rgba(window: isize) -> Result<(u32, u32, Vec<u8>), WindowCaptureError> {
    if window == 0 {
        return Err(WindowCaptureError::NullWindow);
    }
    let hwnd = window as HWND;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rect` is a writable local for the synchronous call.
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return Err(os_error("GetClientRect"));
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 || width > 16_384 || height > 16_384 {
        return Err(WindowCaptureError::WindowSize { width, height });
    }
    // SAFETY: screen DC of the window, released below on every path.
    let screen = unsafe { GetDC(hwnd) };
    if screen.is_null() {
        return Err(os_error("GetDC"));
    }
    clear_last_error();
    // SAFETY: memory DC compatible with the window DC, deleted below.
    let memory = unsafe { CreateCompatibleDC(screen) };
    if memory.is_null() {
        let error = os_error("CreateCompatibleDC");
        // SAFETY: releasing the screen DC acquired above.
        unsafe { ReleaseDC(hwnd, screen) };
        return Err(error);
    }
    clear_last_error();
    let info = top_down_info(width, height);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a 32-bit top-down DIB; `bits` receives the
    // pixel pointer owned by the bitmap, valid until DeleteObject.
    let bitmap = unsafe {
        CreateDIBSection(
            memory,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        )
    };
    let result = if bitmap.is_null() || bits.is_null() {
        Err(os_error("CreateDIBSection"))
    } else {
        // SAFETY: selecting our bitmap into our DC; the previous object is restored.
        let previous = unsafe { SelectObject(memory, bitmap as HGDIOBJ) };
        let len = width as usize * height as usize * 4;
        clear_last_error();
        // SAFETY: draws the window into our DC.
        let mut printed =
            unsafe { PrintWindow(hwnd, memory, PW_CLIENTONLY | PW_RENDERFULLCONTENT) } != 0;
        // SAFETY: the DIB holds exactly width*height 32-bit pixels and stays
        // alive (selected, not deleted) while it is read here.
        let all_black = printed
            && unsafe { std::slice::from_raw_parts(bits as *const u8, len) }
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[0..3] == [0, 0, 0]);
        if all_black {
            clear_last_error();
            // SAFETY: the window paints itself into our DC (see module docs).
            printed = unsafe { PrintWindow(hwnd, memory, PW_CLIENTONLY) } != 0;
        }
        let out = if printed {
            // SAFETY: as above; the second print wrote into the same DIB.
            let bgra = unsafe { std::slice::from_raw_parts(bits as *const u8, len) };
            let mut rgba = Vec::with_capacity(len);
            for px in bgra.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            Ok((width as u32, height as u32, rgba))
        } else {
            Err(os_error("PrintWindow"))
        };
        // SAFETY: restoring the DC's original object.
        unsafe { SelectObject(memory, previous) };
        out
    };
    // SAFETY: releasing exactly what was created/acquired above.
    unsafe {
        if !bitmap.is_null() {
            DeleteObject(bitmap as HGDIOBJ);
        }
        if !memory.is_null() {
            DeleteDC(memory);
        }
        ReleaseDC(hwnd, screen);
    }
    result
}

/// A non-null handle that names no window: a fixed uniqueness half no
/// handle of this session carries, checked with `IsWindow` before use.
#[cfg(test)]
pub(crate) fn never_created_window() -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    (0x7000_isize..0x7100)
        .map(|index| (0x5A5A_isize << 16) | index)
        // SAFETY: IsWindow only validates the handle value.
        .find(|&handle| unsafe { IsWindow(handle as HWND) } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::{end_present_window, present_window_rgba};
    use windows_sys::Win32::Foundation::ERROR_INVALID_WINDOW_HANDLE;

    /// A handle that never named a window really fails in Win32: the error
    /// names the call and keeps the `GetLastError` value the OS set.
    #[test]
    fn capturing_a_never_created_window_keeps_the_win32_error() -> Result<(), &'static str> {
        let window = never_created_window().ok_or("no free window handle in the probed range")?;
        let err = capture_window_rgba(window).err();
        assert_eq!(
            err,
            Some(WindowCaptureError::Os {
                call: "GetClientRect",
                code: ERROR_INVALID_WINDOW_HANDLE,
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("GetClientRect failed (Win32 error 1400)")
        );
        Ok(())
    }

    /// A window destroyed before the capture fails the same way.
    #[test]
    fn capturing_a_destroyed_window_keeps_the_win32_error() -> Result<(), Box<dyn std::error::Error>>
    {
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class, hidden test window owned by this
        // thread; destroyed right below, before the call under test.
        let window = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                CLASS.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return Err("test window".into());
        }
        // SAFETY: the test window is ours and is destroyed exactly once.
        if unsafe { DestroyWindow(window) } == 0 {
            return Err("DestroyWindow".into());
        }
        assert_eq!(
            capture_window_rgba(window as isize),
            Err(WindowCaptureError::Os {
                call: "GetClientRect",
                code: ERROR_INVALID_WINDOW_HANDLE,
            })
        );
        Ok(())
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOWNOACTIVATE, WS_OVERLAPPEDWINDOW,
    };

    #[test]
    fn capture_errors_carry_their_data_and_text() {
        assert_eq!(capture_window_rgba(0), Err(WindowCaptureError::NullWindow));
        assert_eq!(
            WindowCaptureError::NullWindow.to_string(),
            "null window handle"
        );
        assert_eq!(
            WindowCaptureError::WindowSize {
                width: 0,
                height: 5
            }
            .to_string(),
            "empty or oversized window (0x5)"
        );
        let err = WindowCaptureError::Os {
            call: "PrintWindow",
            code: 5,
        };
        assert!(matches!(err, WindowCaptureError::Os { code: 5, .. }));
        assert_eq!(err.to_string(), "PrintWindow failed (Win32 error 5)");
    }

    /// A frame of one colour shown on a visible window comes back from the
    /// capture in that colour, at every pixel of the client area.
    #[test]
    fn a_shown_frame_is_captured_in_its_own_colour() -> Result<(), Box<dyn std::error::Error>> {
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class, visible top-level test window owned
        // by this thread; destroyed below.
        let window = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                CLASS.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                240,
                200,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return Err("test window".into());
        }
        // SAFETY: the test window is ours; showing it without activation.
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        let handle = window as isize;
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `client` is a writable local for the synchronous call.
        unsafe { GetClientRect(window, &mut client) };
        let width = (client.right - client.left).max(1) as u32;
        let height = (client.bottom - client.top).max(1) as u32;
        let colour = [200u8, 30, 40];
        let frame: Vec<u8> = (0..width * height)
            .flat_map(|_| [colour[0], colour[1], colour[2], 255])
            .collect();
        let shown = present_window_rgba(handle, width, height, &frame);
        // The compositor shows a presented frame a moment later; next
        // to the battery's other tests the first capture still had the
        // window's old content (every pixel wrong). Captured again until
        // the frame is there, for up to 2 s.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let captured = loop {
            if shown.is_err() {
                // `shown?` below reports why.
                break Ok((0, 0, Vec::new()));
            }
            let captured = capture_window_rgba(handle);
            let arrived = captured.as_ref().is_ok_and(|(_, _, pixels)| {
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| px[0..3] == colour)
            });
            if arrived || std::time::Instant::now() >= deadline {
                break captured;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        };
        let ended = end_present_window(handle);
        // SAFETY: the test window is ours and is destroyed exactly once.
        unsafe { DestroyWindow(window) };
        shown?;
        ended?;
        let (w, h, pixels) = captured?;
        let wrong = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0..3] != colour)
            .count();
        assert_eq!(
            (w, h),
            (width, height),
            "the capture has the size of the client area"
        );
        assert_eq!(
            wrong,
            0,
            "{wrong} of {} captured pixels are not the frame colour",
            w * h
        );
        Ok(())
    }
}

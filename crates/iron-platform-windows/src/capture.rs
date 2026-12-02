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

use windows_sys::Win32::Foundation::{HWND, RECT};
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

/// Width, height and RGBA pixels (row-major, top-down) of the client area.
pub fn capture_window_rgba(window: isize) -> Result<(u32, u32, Vec<u8>), String> {
    if window == 0 {
        return Err("null window handle".to_owned());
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
        return Err("GetClientRect".to_owned());
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 || width > 16_384 || height > 16_384 {
        return Err("empty or oversized window".to_owned());
    }
    // SAFETY: screen DC of the window, released below on every path.
    let screen = unsafe { GetDC(hwnd) };
    if screen.is_null() {
        return Err("GetDC".to_owned());
    }
    // SAFETY: memory DC compatible with the window DC, deleted below.
    let memory = unsafe { CreateCompatibleDC(screen) };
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
    let result = if bitmap.is_null() || bits.is_null() || memory.is_null() {
        Err("CreateDIBSection".to_owned())
    } else {
        // SAFETY: selecting our bitmap into our DC; the previous object is restored.
        let previous = unsafe { SelectObject(memory, bitmap as HGDIOBJ) };
        let len = width as usize * height as usize * 4;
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
            Err("PrintWindow".to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::{end_present_window, present_window_rgba};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOWNOACTIVATE, WS_OVERLAPPEDWINDOW,
    };

    /// A frame of one colour shown on a visible window comes back from the
    /// capture in that colour, at every pixel of the client area.
    #[test]
    fn a_shown_frame_is_captured_in_its_own_colour() -> Result<(), String> {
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
            return Err("test window".to_owned());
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
                break Err("nothing shown".to_owned());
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

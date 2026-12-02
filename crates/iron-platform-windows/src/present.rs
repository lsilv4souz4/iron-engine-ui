//! Pixels drawn on the CPU over a window, without the GPU (the error
//! screen the host shows when the GPU cannot be recovered).
//!
//! GDI drawn straight on the window's DC does not show: once a DXGI
//! flip-model swap chain has presented to a window, the compositor keeps
//! showing its last frame over the window's own GDI surface. A child window
//! is composed above it, so the pixels go to a child that covers the client
//! area. The child is a `STATIC` control, which is transparent to hit testing
//! (no `SS_NOTIFY`): the mouse still reaches the parent and its event loop. A
//! subclass paints the last frame on every `WM_PAINT`, so the pixels survive
//! occlusion and resizing without the host. [`end_present_window`] destroys
//! the child when the window goes back to the GPU.

use std::sync::Mutex;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::DIB_RGB_COLORS;

/// The last frame of a child, as GDI reads it.
struct Frame {
    width: i32,
    height: i32,
    bgra: Vec<u8>,
}

/// Children showing pixels: `(parent, child, frame pointer)`.
static OVERLAYS: Mutex<Vec<(isize, isize, usize)>> = Mutex::new(Vec::new());

fn overlays() -> std::sync::MutexGuard<'static, Vec<(isize, isize, usize)>> {
    OVERLAYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// RGBA rows to the BGRA a 32-bit GDI DIB reads (the fourth byte is unused).
pub(crate) fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut bgra = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        bgra.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    bgra
}

/// Subclass procedure of a child that shows pixels. Windows calls it on the
/// child's own thread.
///
/// # Safety
///
/// Called only by the system as the subclass installed by `create_overlay`,
/// with `data` the `Mutex<Frame>` box registered with it; that box is freed
/// here on `WM_NCDESTROY`, after the subclass is removed.
unsafe extern "system" fn overlay_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    data: usize,
) -> isize {
    use windows_sys::Win32::{
        Graphics::Gdi::{BeginPaint, EndPaint, SetDIBitsToDevice, PAINTSTRUCT},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::{WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT},
        },
    };
    // SAFETY: `data` is the Box registered with this subclass; it is freed only
    // below, on WM_NCDESTROY, after the subclass was removed.
    let frame = unsafe { &*(data as *const Mutex<Frame>) };
    match msg {
        // The frame covers the whole child: no background to erase.
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            // SAFETY: zeroed PAINTSTRUCT is a valid out-parameter.
            let mut paint: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            // SAFETY: `hwnd` is the live child this procedure serves; the
            // paint DC is released by EndPaint below.
            let dc = unsafe { BeginPaint(hwnd, &mut paint) };
            if !dc.is_null() {
                let frame = frame
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let info = crate::capture::top_down_info(frame.width, frame.height);
                // SAFETY: `info` describes a top-down 32-bit DIB of the
                // frame's size and `bgra` holds exactly that many pixels.
                unsafe {
                    SetDIBitsToDevice(
                        dc,
                        0,
                        0,
                        frame.width as u32,
                        frame.height as u32,
                        0,
                        0,
                        0,
                        frame.height as u32,
                        frame.bgra.as_ptr().cast(),
                        &info,
                        DIB_RGB_COLORS,
                    )
                };
            }
            // SAFETY: pairs the BeginPaint above.
            unsafe { EndPaint(hwnd, &paint) };
            return 0;
        }
        WM_NCDESTROY => {
            overlays().retain(|(_, child, _)| *child != hwnd as isize);
            // SAFETY: removing the subclass from inside its own procedure is the
            // documented way to detach on destruction.
            unsafe { RemoveWindowSubclass(hwnd, Some(overlay_subclass), id) };
            // SAFETY: forward first, then free: nothing reads `frame` after this.
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // SAFETY: the subclass is gone and the registry entry removed, so
            // nothing else references the Box.
            drop(unsafe { Box::from_raw(data as *mut Mutex<Frame>) });
            return result;
        }
        _ => {}
    }
    // SAFETY: forward the message unchanged through the subclass chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Creates the child that shows pixels over `parent`, with its subclass.
fn create_overlay(parent: HWND) -> Result<(isize, usize), String> {
    use windows_sys::Win32::UI::{
        Shell::SetWindowSubclass,
        WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_CHILD},
    };
    const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0]; // "STATIC"
                                                         // SAFETY: predefined STATIC class, NUL-terminated name alive for the
                                                         // call; a hidden child of `parent`, owned by this thread (checked by the
                                                         // caller) and destroyed by `end_present_window` or with its parent.
    let child = unsafe {
        CreateWindowExW(
            0,
            CLASS.as_ptr(),
            std::ptr::null(),
            WS_CHILD,
            0,
            0,
            0,
            0,
            parent,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if child.is_null() {
        return Err("CreateWindowExW".to_owned());
    }
    let data = Box::into_raw(Box::new(Mutex::new(Frame {
        width: 0,
        height: 0,
        bgra: Vec::new(),
    }))) as usize;
    // SAFETY: stable Box allocation and a unique callback/id pair; it is
    // freed by the procedure on WM_NCDESTROY.
    if unsafe { SetWindowSubclass(child, Some(overlay_subclass), data, data) } == 0 {
        // SAFETY: registration failed: the OS holds no reference to the Box,
        // and the child is ours to destroy.
        unsafe {
            drop(Box::from_raw(data as *mut Mutex<Frame>));
            DestroyWindow(child);
        }
        return Err("SetWindowSubclass".to_owned());
    }
    Ok((child as isize, data))
}

/// Draws `rgba` (`width` × `height`, RGBA rows top to bottom) over the client
/// area of `window`, from the window's own thread. The pixels stay until the
/// next call or [`end_present_window`].
pub fn present_window_rgba(
    window: isize,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), String> {
    use windows_sys::Win32::{
        Graphics::Gdi::{InvalidateRect, UpdateWindow},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            GetWindowThreadProcessId, SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        },
    };
    if window == 0 {
        return Err("null window handle".to_owned());
    }
    let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
        return Err("oversized frame".to_owned());
    };
    if w <= 0 || h <= 0 || w > 16_384 || h > 16_384 {
        return Err("empty or oversized frame".to_owned());
    }
    if rgba.len() != width as usize * height as usize * 4 {
        return Err("pixels do not match the size".to_owned());
    }
    let parent = window as HWND;
    // SAFETY: GetWindowThreadProcessId only reads the handle (0 for an
    // invalid HWND); a null process-id pointer is allowed.
    let owner = unsafe { GetWindowThreadProcessId(parent, std::ptr::null_mut()) };
    // SAFETY: no preconditions.
    if owner == 0 || owner != unsafe { GetCurrentThreadId() } {
        return Err("the window belongs to another thread".to_owned());
    }
    let mut registry = overlays();
    let (child, data) = match registry.iter().find(|(p, _, _)| *p == window) {
        Some(&(_, child, data)) => (child, data),
        None => {
            let (child, data) = create_overlay(parent)?;
            registry.push((window, child, data));
            (child, data)
        }
    };
    drop(registry);
    {
        // SAFETY: the frame lives until WM_NCDESTROY of the child, which runs
        // on this thread (checked above), not during this call.
        let frame = unsafe { &*(data as *const Mutex<Frame>) };
        let mut frame = frame
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        frame.width = w;
        frame.height = h;
        frame.bgra = rgba_to_bgra(rgba);
    }
    let child = child as HWND;
    // SAFETY: `child` is a live window of this thread; plain size, z-order
    // and paint requests.
    unsafe {
        SetWindowPos(child, HWND_TOP, 0, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        InvalidateRect(child, std::ptr::null(), 0);
        UpdateWindow(child);
    }
    Ok(())
}

/// Takes away the pixels [`present_window_rgba`] left over `window` (its
/// child is destroyed). Nothing to do is not an error.
pub fn end_present_window(window: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
    let child = overlays()
        .iter()
        .find(|(p, _, _)| *p == window)
        .map(|&(_, child, _)| child);
    if let Some(child) = child {
        // SAFETY: a child created by this module; its WM_NCDESTROY removes
        // the registry entry and frees the frame.
        if unsafe { DestroyWindow(child as HWND) } == 0 {
            return Err("DestroyWindow".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_becomes_bgra_for_gdi() {
        assert_eq!(
            rgba_to_bgra(&[1, 2, 3, 4, 10, 20, 30, 40]),
            [3, 2, 1, 255, 30, 20, 10, 255]
        );
    }

    #[test]
    fn present_refuses_what_it_cannot_draw() {
        assert!(present_window_rgba(0, 1, 1, &[0; 4]).is_err());
        assert!(present_window_rgba(1, 0, 1, &[]).is_err());
        assert!(present_window_rgba(1, 2, 2, &[0; 4]).is_err());
        assert!(end_present_window(12345).is_ok(), "nothing to end");
    }

    /// The pixels go to a child that covers the client area and leaves the
    /// mouse to the parent; ending destroys it.
    #[test]
    fn a_child_shows_the_frame_and_goes_away() -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowLongW, IsWindow, SendMessageW, GWL_STYLE,
            HTTRANSPARENT, WM_NCHITTEST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class, hidden top-level test window owned
        // by this thread; destroyed below.
        let parent = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                CLASS.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                200,
                200,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if parent.is_null() {
            return Err("test window".to_owned());
        }
        let rgba = vec![255u8; 8 * 4 * 4];
        let result = present_window_rgba(parent as isize, 8, 4, &rgba)
            .and_then(|()| present_window_rgba(parent as isize, 8, 4, &rgba));
        let child = overlays()
            .iter()
            .filter(|(p, _, _)| *p == parent as isize)
            .map(|&(_, c, _)| c)
            .collect::<Vec<_>>();
        // SAFETY: plain queries on windows of this thread.
        let visible = child.first().is_some_and(
            |c| unsafe { GetWindowLongW(*c as HWND, GWL_STYLE) } as u32 & WS_VISIBLE != 0,
        );
        // SAFETY: a synchronous hit-test message to a window of this thread.
        let hit = child
            .first()
            .map(|c| unsafe { SendMessageW(*c as HWND, WM_NCHITTEST, 0, 0) });
        let ended = end_present_window(parent as isize);
        // SAFETY: plain query.
        let gone = child
            .first()
            .is_some_and(|c| unsafe { IsWindow(*c as HWND) } == 0);
        // SAFETY: the test window is ours.
        unsafe { DestroyWindow(parent) };
        result?;
        ended?;
        assert_eq!(child.len(), 1, "one child per window, reused");
        assert!(visible, "shown (its hidden test parent aside)");
        assert!(gone);
        assert_eq!(
            hit,
            Some(HTTRANSPARENT as isize),
            "the mouse goes through to the parent"
        );
        Ok(())
    }

    /// A window destroyed before the call is no longer a window of this
    /// thread: presenting on it must say so instead of reporting a shown frame.
    #[test]
    fn presenting_on_a_destroyed_window_is_an_error() -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW,
        };
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class, test window owned by this thread;
        // destroyed below, before the call under test.
        let window = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                CLASS.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                200,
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
        // SAFETY: the test window is ours and is destroyed exactly once.
        if unsafe { DestroyWindow(window) } == 0 {
            return Err("DestroyWindow".to_owned());
        }
        let rgba = [0u8; 8 * 4 * 4];
        let result = present_window_rgba(window as isize, 8, 4, &rgba);
        assert!(
            result.is_err(),
            "presenting on a destroyed window must fail, got {result:?}"
        );
        Ok(())
    }
}

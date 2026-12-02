#![cfg(windows)]
// Test-only FFI of the Windows platform crate; every block has a SAFETY comment.
#![allow(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! E59.1: the snap layouts regions of a window are changed only from the thread
//! that owns the window. Another thread gets an error, and the window keeps its
//! regions.

use iron_platform::{PlatformError, TitleBarRegions};
use std::sync::Arc;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW},
};

/// The predefined STATIC class name, as UTF-16 with its NUL.
const STATIC_CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];

/// A top-level test window. It is created, used and destroyed by the test's own
/// thread.
struct TestWindow(isize);

impl TestWindow {
    fn create() -> Self {
        // SAFETY: predefined STATIC class; the NUL-terminated class name lives for
        // the call; the window is created by this thread and not shown.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                STATIC_CLASS.as_ptr(),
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
        assert!(!hwnd.is_null(), "the test window could not be created");
        Self(hwnd as isize)
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once,
        // here, on the same thread.
        unsafe {
            DestroyWindow(self.0 as HWND);
        }
    }
}

fn maximize_button() -> TitleBarRegions {
    TitleBarRegions {
        maximize_button: Some([10, 0, 46, 30]),
    }
}

/// E59.1: after the owner thread installed the regions, a change from another
/// thread is refused with `InvalidInput`.
#[test]
fn a_region_change_from_another_thread_is_refused() {
    let window = TestWindow::create();
    let handle = window.0;
    iron_platform_windows::services()
        .window
        .set_title_bar_regions(handle, maximize_button(), Arc::new(|_| {}))
        .expect("the owner thread installs the regions");

    let from_other_thread = std::thread::spawn(move || {
        iron_platform_windows::services()
            .window
            .set_title_bar_regions(handle, TitleBarRegions::default(), Arc::new(|_| {}))
    })
    .join()
    .expect("the other thread finishes");

    assert!(
        matches!(from_other_thread, Err(PlatformError::InvalidInput(_))),
        "{from_other_thread:?}"
    );
}

/// E59.1 (reinforcement): windows created, given regions and destroyed in a
/// loop keep every change on their own thread, and each one is accepted.
#[test]
fn windows_created_and_destroyed_in_a_loop_accept_their_regions() {
    for round in 0..50_i32 {
        let window = TestWindow::create();
        let services = iron_platform_windows::services();
        let regions = TitleBarRegions {
            maximize_button: Some([round, 0, 46, 30]),
        };
        services
            .window
            .set_title_bar_regions(window.0, regions, Arc::new(|_| {}))
            .expect("first install");
        services
            .window
            .set_title_bar_regions(window.0, maximize_button(), Arc::new(|_| {}))
            .expect("update on the owner thread");
    }
}

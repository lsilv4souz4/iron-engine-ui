//! Live-test support: posting local notices and running the main loop.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
use objc2_foundation::{NSDate, NSRunLoop};

pub(crate) fn post_accessibility_change() {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: constant AppKit name and no associated object.
    unsafe {
        center.postNotificationName_object(
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            None,
        );
    }
}

pub(crate) fn pump(millis: u64) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let until = NSDate::dateWithTimeIntervalSinceNow(millis as f64 / 1000.0);
    NSRunLoop::currentRunLoop().runUntilDate(&until);
}

/// Off-screen test window; stays alive until the end of the process.
pub(crate) fn make_window() -> Option<iron_platform::NativeWindowHandle> {
    use objc2::MainThreadOnly;
    use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let mtm = MainThreadMarker::new()?;
    // SAFETY: window created on the main thread; `releasedWhenClosed` stays
    // off because the test retains and leaks it on purpose.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(-2000.0, -2000.0), NSSize::new(64.0, 64.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    let handle = window
        .contentView()
        .map(|v| objc2::rc::Retained::as_ptr(&v) as iron_platform::NativeWindowHandle);
    std::mem::forget(window);
    handle
}

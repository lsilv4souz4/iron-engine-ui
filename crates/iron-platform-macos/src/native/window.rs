//! Window queries: global pointer, window under a point, "capture" and
//! pointer metrics. All on the main thread; outside it, `None`.

use crate::screen::{to_physical, to_points, Screen};
use iron_platform::{NativeWindowHandle, PointerMetrics, WindowMaterial};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSAutoresizingMaskOptions, NSEvent, NSScreen, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowOrderingMode,
};
use objc2_foundation::NSPoint;
use std::time::Duration;

fn screens(mtm: MainThreadMarker) -> Vec<Screen> {
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.frame();
            Screen {
                x: f.origin.x,
                y: f.origin.y,
                width: f.size.width,
                height: f.size.height,
                scale: s.backingScaleFactor(),
            }
        })
        .collect()
}

/// Handle of an app window: the content NSView, the same value that the
/// host receives from `RawWindowHandle::AppKit`.
fn handle_of(window: &NSWindow) -> Option<NativeWindowHandle> {
    window
        .contentView()
        .map(|view| objc2::rc::Retained::as_ptr(&view) as NativeWindowHandle)
}

pub(crate) fn pointer_screen() -> Option<[i32; 2]> {
    let mtm = MainThreadMarker::new()?;
    let p = NSEvent::mouseLocation();
    to_physical(&screens(mtm), p.x, p.y)
}

/// Topmost window at the point, counting those of other apps. The app's own
/// come back through the content NSView handle; those of other apps, through the
/// negated window number (never coincides with an NSView pointer).
pub(crate) fn top_window_at(point: [i32; 2]) -> Option<NativeWindowHandle> {
    let mtm = MainThreadMarker::new()?;
    let (x, y) = to_points(&screens(mtm), point)?;
    let number =
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSPoint::new(x, y), 0, mtm);
    if number <= 0 {
        return None;
    }
    let ours = NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .find(|w| w.windowNumber() == number)
        .and_then(|w| handle_of(&w));
    Some(ours.unwrap_or(-(number as NativeWindowHandle)))
}

/// macOS has no explicit mouse capture: during a drag the events
/// keep going to the window where it started, which is the key window. With any
/// button pressed, it is the "capturer".
pub(crate) fn captured_window() -> Option<NativeWindowHandle> {
    let mtm = MainThreadMarker::new()?;
    if NSEvent::pressedMouseButtons() == 0 {
        return None;
    }
    NSApplication::sharedApplication(mtm)
        .keyWindow()
        .and_then(|w| handle_of(&w))
}

/// User's double-click interval. AppKit does not expose a drag
/// threshold or double-click tolerance; 4 dp is the Windows default.
pub(crate) fn pointer_metrics() -> PointerMetrics {
    let seconds = NSEvent::doubleClickInterval();
    let double_click = if seconds.is_finite() && seconds > 0.0 {
        Duration::from_secs_f64(seconds)
    } else {
        Duration::from_millis(500)
    };
    PointerMetrics {
        double_click,
        drag_threshold_dp: 4.0,
        double_click_slop_dp: 4.0,
    }
}

/// Window that owns the content NSView that the host passed as a handle.
fn window_of(handle: NativeWindowHandle) -> Option<objc2::rc::Retained<NSWindow>> {
    if handle <= 0 {
        return None;
    }
    // SAFETY: positive handles are the content NSView of a live window
    // of the app (`RawWindowHandle::AppKit::ns_view`); retaining it keeps it alive
    // during the query. Only called on the main thread.
    let view = unsafe { objc2::rc::Retained::retain(handle as *mut objc2_app_kit::NSView) }?;
    view.window()
}

/// Puts an `NSVisualEffectView` behind the content view, or takes it away.
pub(crate) fn set_window_material(
    handle: NativeWindowHandle,
    material: WindowMaterial,
    dark: bool,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    let window = window_of(handle).ok_or("handle without a window")?;
    let content = window.contentView().ok_or("window without content")?;
    // SAFETY: read on the main thread and kept alive by the returned value.
    let frame = unsafe { content.superview() }.ok_or("content without a frame")?;
    let held = frame
        .subviews()
        .iter()
        .find_map(|view| view.downcast::<NSVisualEffectView>().ok());
    let kind = match material {
        WindowMaterial::Solid => {
            if let Some(view) = held {
                view.removeFromSuperview();
            }
            return Ok(());
        }
        WindowMaterial::Wallpaper => NSVisualEffectMaterial::UnderWindowBackground,
        WindowMaterial::WallpaperStrong => NSVisualEffectMaterial::Sidebar,
        WindowMaterial::Blurred => NSVisualEffectMaterial::HUDWindow,
        _ => return Err("unknown window material".into()),
    };
    let view = held.unwrap_or_else(|| {
        let view = NSVisualEffectView::new(mtm);
        view.setFrame(content.frame());
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        view.setState(NSVisualEffectState::FollowsWindowActiveState);
        frame.addSubview_positioned_relativeTo(
            &view,
            NSWindowOrderingMode::Below,
            Some(&content),
        );
        view
    });
    view.setMaterial(kind);
    // SAFETY: AppKit's own constant strings.
    let name = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    Ok(())
}

/// Removes (`true`) or returns the window from screen captures and recordings.
pub(crate) fn set_capture_protection(
    handle: NativeWindowHandle,
    protected: bool,
) -> Result<(), String> {
    MainThreadMarker::new().ok_or("not on the main thread")?;
    let window = window_of(handle).ok_or("handle without a window")?;
    window.setSharingType(if protected {
        objc2_app_kit::NSWindowSharingType::None
    } else {
        objc2_app_kit::NSWindowSharingType::ReadOnly
    });
    Ok(())
}

/// Bounces the Dock icon once, without stealing focus.
pub(crate) fn request_attention(handle: NativeWindowHandle) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    window_of(handle).ok_or("handle without a window")?;
    NSApplication::sharedApplication(mtm)
        .requestUserAttention(objc2_app_kit::NSRequestUserAttentionType::InformationalRequest);
    Ok(())
}

/// Current sharing type (live test).
pub(crate) fn sharing_is_none(handle: NativeWindowHandle) -> Option<bool> {
    MainThreadMarker::new()?;
    let window = window_of(handle)?;
    Some(window.sharingType() == objc2_app_kit::NSWindowSharingType::None)
}

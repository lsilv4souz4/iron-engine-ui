//! Window queries on iOS. Only the safe areas have an answer: global
//! pointer, window under a point and mouse capture do not exist in a
//! full-screen app, and touch metrics stay with the host.
//!
//! The strips come from `UIView.safeAreaInsets` of the winit view (status
//! bar, Dynamic Island or cutout, home indicator, edges in
//! landscape), in points, converted to pixels by `contentScaleFactor`.
//! The on-screen keyboard is not included: it is not a safe area.

use crate::IosPlatform;
use iron_platform::{
    ActivityState, AppActivity, NativeWindowHandle, NativeWindowQueries, PlatformError,
    PlatformResult, PointerMetrics, SafeAreaInsets, WindowCapabilities,
};

/// Strips in UIKit points (top, right, bottom, left) in pixels;
/// negative or non-finite values become zero, an invalid scale counts as 1.
pub(crate) fn insets_from_points(points: [f64; 4], scale: f64) -> SafeAreaInsets {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px = |value: f64| {
        if value.is_finite() && value > 0.0 {
            (value * scale) as f32
        } else {
            0.0
        }
    };
    SafeAreaInsets {
        top: px(points[0]),
        right: px(points[1]),
        bottom: px(points[2]),
        left: px(points[3]),
    }
}

impl NativeWindowQueries for IosPlatform {
    fn window_platform(&self) -> &'static str {
        "ios"
    }

    fn capabilities(&self) -> WindowCapabilities {
        WindowCapabilities {
            safe_area: cfg!(target_os = "ios"),
            ..WindowCapabilities::default()
        }
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        None
    }

    fn top_window_at(&self, _point: [i32; 2]) -> Option<NativeWindowHandle> {
        None
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        None
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        Err(PlatformError::unsupported(
            "pointer metrics",
            iron_platform::OsFamily::Ios.name(),
        ))
    }

    /// `window` is winit's `UIView`; `0` uses the registered main window.
    fn safe_area(&self, window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
        read_safe_area(window)
    }

    /// `UIView.window` of winit's view; `0` uses the
    /// registered main window.
    fn view_in_window(&self, window: NativeWindowHandle) -> PlatformResult<bool> {
        read_view_in_window(window)
    }

    fn post_screen_changed(&self) -> PlatformResult<()> {
        post_screen_changed_now()
    }

    /// `UITextInputTraits` of winit's view, then `reloadInputViews`; `0`
    /// uses the registered main window.
    fn set_text_input_hints(
        &self,
        window: NativeWindowHandle,
        hints: Option<&iron_platform::TextInputHints>,
    ) -> PlatformResult<()> {
        // With no field left the keyboard is about to hide: the values are
        // stored for the next focus without redrawing the one on screen.
        write_text_input_hints(
            window,
            crate::text_input::keyboard_traits(hints),
            hints.is_some(),
        )
    }

    /// `UIApplication.applicationState` and the
    /// `activationState` of the view's window scene.
    fn app_activity(&self, window: NativeWindowHandle) -> PlatformResult<AppActivity> {
        read_app_activity(window)
    }
}

/// `UIApplicationState`: 0 active, 1 inactive, 2 background.
pub(crate) fn application_state(raw: isize) -> ActivityState {
    match raw {
        0 => ActivityState::ForegroundActive,
        1 => ActivityState::ForegroundInactive,
        _ => ActivityState::Background,
    }
}

/// `UISceneActivationState`: -1 unattached, 0 foreground active,
/// 1 foreground inactive, 2 background.
pub(crate) fn scene_state(raw: isize) -> ActivityState {
    match raw {
        0 => ActivityState::ForegroundActive,
        1 => ActivityState::ForegroundInactive,
        2 => ActivityState::Background,
        _ => ActivityState::Unattached,
    }
}

#[cfg(not(target_os = "ios"))]
fn read_app_activity(_window: NativeWindowHandle) -> PlatformResult<AppActivity> {
    Err(crate::off_ios("app_activity"))
}

#[cfg(target_os = "ios")]
fn read_app_activity(window: NativeWindowHandle) -> PlatformResult<AppActivity> {
    let view = if window != 0 {
        Some(window)
    } else {
        iron_platform::main_window()
    };
    let (application, scene) = crate::native::uikit::app_activity(view)?;
    Ok(AppActivity {
        application: application_state(application),
        scene: scene.map(scene_state),
    })
}

#[cfg(not(target_os = "ios"))]
fn read_view_in_window(_window: NativeWindowHandle) -> PlatformResult<bool> {
    Err(crate::off_ios("view_in_window"))
}

#[cfg(target_os = "ios")]
fn read_view_in_window(window: NativeWindowHandle) -> PlatformResult<bool> {
    let view = if window != 0 {
        window
    } else {
        iron_platform::main_window().ok_or_else(|| {
            PlatformError::Failed("view_in_window: no window registered".to_owned())
        })?
    };
    crate::native::uikit::view_in_window(view)
}

#[cfg(not(target_os = "ios"))]
fn post_screen_changed_now() -> PlatformResult<()> {
    Err(crate::off_ios("post_screen_changed"))
}

#[cfg(target_os = "ios")]
fn post_screen_changed_now() -> PlatformResult<()> {
    crate::native::uikit::post_screen_changed()
}

#[cfg(not(target_os = "ios"))]
fn write_text_input_hints(
    _window: NativeWindowHandle,
    _traits: crate::text_input::KeyboardTraits,
    _reload: bool,
) -> PlatformResult<()> {
    Err(crate::off_ios("text_input_hints"))
}

#[cfg(target_os = "ios")]
fn write_text_input_hints(
    window: NativeWindowHandle,
    traits: crate::text_input::KeyboardTraits,
    reload: bool,
) -> PlatformResult<()> {
    let view = if window != 0 {
        window
    } else {
        iron_platform::main_window().ok_or_else(|| {
            PlatformError::Failed("text_input_hints: no window registered".to_owned())
        })?
    };
    crate::native::uikit::set_keyboard_traits(view, traits, reload)
}

#[cfg(not(target_os = "ios"))]
fn read_safe_area(_window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
    Err(crate::off_ios("safe_area"))
}

#[cfg(target_os = "ios")]
fn read_safe_area(window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
    let view = if window != 0 {
        window
    } else {
        iron_platform::main_window()
            .ok_or_else(|| PlatformError::Failed("safe_area: no window registered".to_owned()))?
    };
    let (points, scale) = crate::native::uikit::safe_area(view)?;
    Ok(insets_from_points(points, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_uikit_states_map_to_activity_and_only_both_active_count_as_active() {
        assert_eq!(application_state(0), ActivityState::ForegroundActive);
        assert_eq!(application_state(1), ActivityState::ForegroundInactive);
        assert_eq!(application_state(2), ActivityState::Background);
        assert_eq!(scene_state(-1), ActivityState::Unattached);
        assert_eq!(scene_state(1), ActivityState::ForegroundInactive);
        let active = AppActivity {
            application: application_state(0),
            scene: Some(scene_state(0)),
        };
        assert!(active.is_foreground_active());
        // XCTest's runningForeground covers this one too: not active.
        let banner = AppActivity {
            application: application_state(1),
            scene: Some(scene_state(1)),
        };
        assert!(!banner.is_foreground_active());
        let scene_behind = AppActivity {
            application: application_state(0),
            scene: Some(scene_state(1)),
        };
        assert!(!scene_behind.is_foreground_active());
    }

    #[test]
    fn points_become_pixels_and_bad_values_become_zero() {
        let insets = insets_from_points([59.0, 0.0, 34.0, -1.0], 3.0);
        assert_eq!(insets.top, 177.0);
        assert_eq!(insets.right, 0.0);
        assert_eq!(insets.bottom, 102.0);
        assert_eq!(insets.left, 0.0);
        let same = insets_from_points([20.0, f64::NAN, 0.0, 0.0], 0.0);
        assert_eq!(same.top, 20.0);
        assert_eq!(same.right, 0.0);
    }
}

use super::{
    apply_system_preferences, read_safe_area, text_scale_percent, ui_preferences_from_system,
    ThemeManager,
};
use iron_platform::SystemPreferences;

fn windows(scale: f32, accent: [u8; 3]) -> SystemPreferences {
    SystemPreferences {
        text_scale: Some(scale),
        accent: Some(accent),
        reduced_motion: Some(true),
        ..Default::default()
    }
}

#[test]
fn text_size_multiplies_the_app_scale_and_survives_density_changes() {
    let mut theme = ThemeManager::default();
    assert!(theme.set_text_scale(1.25).is_ok());
    assert!(apply_system_preferences(
        &mut theme,
        Some(&windows(1.5, [0, 120, 215])),
        true,
        false
    ));
    assert!((theme.ui_metrics().text_scale() - 1.875).abs() < 1e-5);
    assert!(theme.reduced_motion());
    // The app scale is kept apart from the system factor.
    assert!((theme.config().text_scale - 1.25).abs() < 1e-5);
    // Reading the effective metrics and writing them back with another
    // density (what the gallery density menu does) must not compound.
    let dense = theme
        .ui_metrics()
        .with_density(iron_engine_core::core::metrics::UiDensity::Compact);
    theme.set_ui_metrics(dense);
    assert!((theme.ui_metrics().text_scale() - 1.875).abs() < 1e-5);
    // Applying the same preferences again changes nothing.
    assert!(!apply_system_preferences(
        &mut theme,
        Some(&windows(1.5, [0, 120, 215])),
        true,
        false
    ));
}

#[test]
fn accent_becomes_the_seed_only_when_following_system_colors() {
    let mut theme = ThemeManager::default();
    let before = theme.seed_color();
    apply_system_preferences(&mut theme, Some(&windows(1.0, [0, 120, 215])), true, false);
    assert_eq!(theme.seed_color(), before);
    assert!(apply_system_preferences(
        &mut theme,
        Some(&windows(1.0, [0, 120, 215])),
        false,
        true
    ));
    assert_eq!(
        theme.seed_color(),
        md3_design::color::Argb::from_rgb(0, 120, 215)
    );
    // Unsupported platforms (no preferences) leave the theme untouched.
    let snapshot = theme.clone();
    assert!(!apply_system_preferences(&mut theme, None, true, true));
    assert_eq!(theme, snapshot);
}

/// While a sheet opens the loop turns far
/// faster than the frames. The keyboard is watched for a time, not for a
/// number of turns (60 turns ran out in milliseconds, before the keyboard
/// rose), long enough for a cold keyboard app (1.55 s), and read at most
/// once per frame.
#[test]
fn the_keyboard_is_watched_for_a_time_not_for_loop_turns() {
    use super::{keyboard_step, KeyboardStep, KEYBOARD_READ_EVERY, KEYBOARD_WATCH};
    #[cfg(target_arch = "wasm32")]
    use iron_engine_core::time::Instant;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let start = Instant::now();
    assert_eq!(keyboard_step(None, None, start), KeyboardStep::Idle);
    let mut read = None;
    let mut reads = 0;
    // 1000 turns in the first 100 ms (an animation spinning the loop).
    for turn in 0..1000u64 {
        let now = start + Duration::from_micros(turn * 100);
        let step = keyboard_step(Some(start), read, now);
        assert_ne!(
            step,
            KeyboardStep::Idle,
            "the watch ended after {turn} turns"
        );
        if step == KeyboardStep::Read {
            reads += 1;
            read = Some(now);
        }
    }
    assert!(
        (6..=8).contains(&reads),
        "one read per frame in 100 ms: {reads}"
    );
    // A cold keyboard app shows 1.55 s after the tap: still watched.
    let cold = start + Duration::from_millis(1550);
    assert_eq!(
        keyboard_step(Some(start), Some(cold - KEYBOARD_READ_EVERY), cold),
        KeyboardStep::Read
    );
    // Still watching near the end of the window, done after it.
    let late = start + KEYBOARD_WATCH - Duration::from_millis(1);
    assert_eq!(
        keyboard_step(Some(start), Some(late - KEYBOARD_READ_EVERY), late),
        KeyboardStep::Read
    );
    let after = start + KEYBOARD_WATCH + Duration::from_millis(1);
    assert_eq!(keyboard_step(Some(start), read, after), KeyboardStep::Idle);
}

/// Back hides the keyboard with the field
/// still focused and Android says nothing. With the keyboard up and no
/// watch running, the host checks it every 250 ms; with it down, never.
#[test]
fn a_keyboard_that_is_up_is_checked_now_and_then() {
    use super::{keyboard_check_at, KEYBOARD_CHECK_EVERY};
    #[cfg(target_arch = "wasm32")]
    use iron_engine_core::time::Instant;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let now = Instant::now();
    assert_eq!(
        keyboard_check_at(false, false, Some(now), now),
        None,
        "down"
    );
    // While a watch runs the loop wakes for the next read, once per
    // frame length, without drawing a frame (it used to ask for a redraw at
    // every read: about 180 whole frames in the 3 s after each key).
    assert_eq!(
        keyboard_check_at(true, true, Some(now), now),
        Some(now + super::KEYBOARD_READ_EVERY),
        "watching"
    );
    assert_eq!(
        keyboard_check_at(true, false, None, now),
        Some(now),
        "watching, never read"
    );
    assert_eq!(
        keyboard_check_at(false, true, None, now),
        Some(now),
        "never read"
    );
    let read = now - Duration::from_millis(100);
    assert_eq!(
        keyboard_check_at(false, true, Some(read), now),
        Some(read + KEYBOARD_CHECK_EVERY),
        "250 ms after the last read"
    );
}

/// On Android the host did not subscribe to
/// the system notices, so `notify_insets_changed` from the app's bridge
/// woke nobody and the sheet stayed above a keyboard Back had hidden.
#[test]
fn android_windows_get_the_system_notices() {
    use raw_window_handle::{AndroidNdkWindowHandle, RawWindowHandle};
    let window = std::ptr::NonNull::<std::ffi::c_void>::dangling();
    let raw = RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(window));
    assert_eq!(crate::app::handler::preferences_key(raw), Some(0));
}

/// The system areas come from the platform in physical pixels and
/// reach the layout in dp; a platform without them leaves the root alone.
#[test]
fn safe_area_is_read_in_dp_only_where_the_platform_has_it() {
    let (services, mock) = iron_platform::mock::MockPlatform::services();
    // Reported but not readable yet (Android before the window is on screen):
    // an error, so the host retries.
    assert!(read_safe_area(&services, 0, 2.0).is_err(), "not set yet");
    mock.set_safe_area(Some(iron_platform::SafeAreaInsets {
        top: 48.0,
        right: 0.0,
        bottom: 96.0,
        left: 16.0,
    }));
    assert_eq!(
        read_safe_area(&services, 0, 2.0).ok().flatten(),
        Some([24.0, 0.0, 48.0, 8.0])
    );
    let stubs = iron_platform::stubs::stub_services(iron_platform::OsFamily::Windows);
    assert_eq!(read_safe_area(&stubs, 0, 1.0).ok().flatten(), None);
    assert!(
        read_safe_area(&stubs, 0, 1.0).is_ok(),
        "no areas: nothing to retry"
    );
}

/// Windows "Animation effects" off arrives as `reduced_motion:
/// Some(true)`. Following the system (default) reduces, as before; an
/// application that forces `MotionPolicy::Full` keeps animating, and the
/// request stays readable so it can tell the user.
#[test]
fn an_application_can_keep_animating_when_windows_turns_effects_off() {
    use md3_design::motion::ReducedMotion;
    use md3_design::MotionPolicy;
    let mut theme = ThemeManager::default();
    assert!(apply_system_preferences(
        &mut theme,
        Some(&windows(1.0, [0, 120, 215])),
        true,
        false
    ));
    assert!(theme.reduced_motion());
    assert_eq!(theme.reduced_motion_policy(), ReducedMotion::ShortFade);
    theme.set_motion_policy(MotionPolicy::Full);
    assert!(!theme.reduced_motion());
    assert!(theme.system_requests_reduced_motion());
    // Re-reading the same system values changes nothing and flips nothing back.
    assert!(!apply_system_preferences(
        &mut theme,
        Some(&windows(1.0, [0, 120, 215])),
        true,
        false
    ));
    assert!(!theme.reduced_motion());
}

#[test]
fn one_translation_inverts_motion_and_rounds_text_scale() {
    let ui = ui_preferences_from_system(&SystemPreferences {
        reduced_motion: Some(true),
        high_contrast: Some(true),
        transparency: Some(false),
        text_scale: Some(1.15),
        ..Default::default()
    });
    assert_eq!(ui.animations, Some(false));
    assert_eq!(ui.high_contrast, Some(true));
    assert_eq!(ui.transparency, Some(false));
    assert_eq!(ui.text_scale_percent, Some(115));
    let ui = ui_preferences_from_system(&SystemPreferences {
        reduced_motion: Some(false),
        ..Default::default()
    });
    assert_eq!(ui.animations, Some(true));
    assert_eq!(ui.text_scale_percent, None);
    assert_eq!(text_scale_percent(0.1), Some(50));
    assert_eq!(text_scale_percent(9.0), Some(300));
    assert_eq!(text_scale_percent(0.0), None);
    assert_eq!(text_scale_percent(f32::NAN), None);
}

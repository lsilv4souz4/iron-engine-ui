//! Haptics and touch sounds through the decor view of the activity:
//! `View.performHapticFeedback` and `View.playSoundEffect`.
//!
//! Both obey the user's system settings (touch feedback and touch sounds)
//! and need no permission, unlike the `Vibrator` service. The haptic
//! constants grew with the API levels, so each kind falls back to the nearest
//! older constant ([`haptic_constant`]).

use crate::AndroidPlatform;
use iron_platform::{Feedback, FeedbackKind, OsFamily, PlatformError, PlatformResult};

/// `HapticFeedbackConstants`, with the API level that introduced each one.
mod constant {
    pub(super) const LONG_PRESS: i32 = 0;
    pub(super) const VIRTUAL_KEY: i32 = 1;
    pub(super) const CLOCK_TICK: i32 = 4;
    /// API 23.
    pub(super) const CONTEXT_CLICK: i32 = 6;
    /// API 27.
    pub(super) const VIRTUAL_KEY_RELEASE: i32 = 8;
    /// API 27.
    pub(super) const TEXT_HANDLE_MOVE: i32 = 9;
    /// API 30.
    pub(super) const GESTURE_START: i32 = 12;
    /// API 30.
    pub(super) const GESTURE_END: i32 = 13;
    /// API 30.
    pub(super) const CONFIRM: i32 = 16;
    /// API 30.
    pub(super) const REJECT: i32 = 17;
    /// API 34.
    pub(super) const TOGGLE_ON: i32 = 21;
    /// API 34.
    pub(super) const DRAG_START: i32 = 25;
    /// API 34.
    pub(super) const SEGMENT_TICK: i32 = 26;
}

/// The `HapticFeedbackConstants` value of `kind` on a device of API level
/// `sdk`: the newest constant the device knows, else an older one that
/// feels alike.
pub(crate) fn haptic_constant(kind: FeedbackKind, sdk: i32) -> i32 {
    use constant as c;
    match kind {
        FeedbackKind::Tap => c::VIRTUAL_KEY,
        FeedbackKind::LongPress => c::LONG_PRESS,
        FeedbackKind::Selection if sdk >= 34 => c::SEGMENT_TICK,
        FeedbackKind::Selection => c::CLOCK_TICK,
        FeedbackKind::Toggle if sdk >= 34 => c::TOGGLE_ON,
        FeedbackKind::Toggle if sdk >= 23 => c::CONTEXT_CLICK,
        FeedbackKind::Toggle => c::VIRTUAL_KEY,
        FeedbackKind::Success if sdk >= 30 => c::CONFIRM,
        FeedbackKind::Success if sdk >= 23 => c::CONTEXT_CLICK,
        FeedbackKind::Success => c::VIRTUAL_KEY,
        FeedbackKind::Warning if sdk >= 23 => c::CONTEXT_CLICK,
        FeedbackKind::Warning => c::LONG_PRESS,
        FeedbackKind::Error if sdk >= 30 => c::REJECT,
        FeedbackKind::Error => c::LONG_PRESS,
        FeedbackKind::DragStart if sdk >= 34 => c::DRAG_START,
        FeedbackKind::DragStart if sdk >= 30 => c::GESTURE_START,
        FeedbackKind::DragStart => c::LONG_PRESS,
        FeedbackKind::Drop if sdk >= 30 => c::GESTURE_END,
        FeedbackKind::Drop if sdk >= 27 => c::VIRTUAL_KEY_RELEASE,
        FeedbackKind::Drop => c::CLOCK_TICK,
        FeedbackKind::Limit if sdk >= 27 => c::TEXT_HANDLE_MOVE,
        FeedbackKind::Limit => c::CLOCK_TICK,
    }
}

/// The `SoundEffectConstants` value of `kind`: the system has one touch
/// sound (`CLICK`), played for a tap; the other kinds have none.
pub(crate) fn sound_constant(kind: FeedbackKind) -> Option<i32> {
    /// `AudioManager.FX_KEY_CLICK`.
    const CLICK: i32 = 0;
    matches!(kind, FeedbackKind::Tap).then_some(CLICK)
}

impl Feedback for AndroidPlatform {
    fn feedback_platform(&self) -> &'static str {
        OsFamily::Android.name()
    }

    fn supports_haptics(&self) -> bool {
        cfg!(target_os = "android")
    }

    fn supports_sounds(&self) -> bool {
        cfg!(target_os = "android")
    }

    fn haptic(&self, kind: FeedbackKind) -> PlatformResult<()> {
        haptic_native(kind)
    }

    fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
        match sound_constant(kind) {
            Some(effect) => sound_native(effect),
            None => Err(PlatformError::unsupported(
                "interface sound for this kind",
                OsFamily::Android.name(),
            )),
        }
    }
}

#[cfg(not(target_os = "android"))]
fn haptic_native(_kind: FeedbackKind) -> PlatformResult<()> {
    Err(crate::off_android("haptics"))
}

#[cfg(not(target_os = "android"))]
fn sound_native(_effect: i32) -> PlatformResult<()> {
    Err(crate::off_android("interface sounds"))
}

/// The decor view of the activity's window.
#[cfg(target_os = "android")]
fn decor_view<'local>(
    env: &mut jni::JNIEnv<'local>,
    activity: &jni::objects::JObject,
) -> jni::errors::Result<jni::objects::JObject<'local>> {
    let window = env
        .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
        .l()?;
    env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
        .l()
}

#[cfg(target_os = "android")]
fn haptic_native(kind: FeedbackKind) -> PlatformResult<()> {
    use jni::objects::JValue;
    crate::native::with_window_activity("haptics", |env, activity| {
        let sdk = crate::native::sdk_int(env)?;
        let view = decor_view(env, activity)?;
        // The boolean result only says whether the system played it (the
        // user may have turned touch feedback off): not an error.
        env.call_method(
            &view,
            "performHapticFeedback",
            "(I)Z",
            &[JValue::Int(haptic_constant(kind, sdk))],
        )?;
        Ok(())
    })
}

#[cfg(target_os = "android")]
fn sound_native(effect: i32) -> PlatformResult<()> {
    use jni::objects::JValue;
    // Through the audio service and not the view: a view only plays from
    // the thread that owns its hierarchy, and the event loop of a native
    // activity is another one. The service takes the call from any thread
    // and follows the system's touch-sound setting the same way.
    crate::native::with_window_activity("interface sounds", |env, activity| {
        let name = env.new_string("audio")?;
        let audio = env
            .call_method(
                activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&name)],
            )?
            .l()?;
        if audio.is_null() {
            return Ok(());
        }
        env.call_method(&audio, "playSoundEffect", "(I)V", &[JValue::Int(effect)])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The constants each API level knows (the newest one a level may use).
    fn newest_known(sdk: i32) -> i32 {
        match sdk {
            34.. => 27,
            30.. => 17,
            27.. => 9,
            23.. => 6,
            _ => 5,
        }
    }

    #[test]
    fn every_kind_maps_to_a_constant_the_device_knows() {
        for sdk in [21, 23, 26, 27, 29, 30, 33, 34, 36] {
            for kind in FeedbackKind::ALL {
                let value = haptic_constant(kind, sdk);
                assert!(
                    (0..=newest_known(sdk)).contains(&value),
                    "{kind:?} on API {sdk} gave {value}"
                );
            }
        }
    }

    #[test]
    fn newer_devices_get_the_specific_constants() {
        assert_eq!(haptic_constant(FeedbackKind::Success, 34), 16);
        assert_eq!(haptic_constant(FeedbackKind::Error, 34), 17);
        assert_eq!(haptic_constant(FeedbackKind::Toggle, 34), 21);
        assert_eq!(haptic_constant(FeedbackKind::DragStart, 34), 25);
        assert_eq!(haptic_constant(FeedbackKind::Selection, 34), 26);
        assert_eq!(haptic_constant(FeedbackKind::Selection, 33), 4);
        assert_eq!(haptic_constant(FeedbackKind::LongPress, 21), 0);
        assert_eq!(haptic_constant(FeedbackKind::Tap, 36), 1);
    }

    #[test]
    fn only_a_tap_has_a_system_sound() {
        for kind in FeedbackKind::ALL {
            assert_eq!(
                sound_constant(kind).is_some(),
                kind == FeedbackKind::Tap,
                "{kind:?}"
            );
        }
        assert!(AndroidPlatform
            .sound(FeedbackKind::Error)
            .is_err_and(|e| e.is_unsupported()));
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn off_android_both_channels_answer_unsupported() {
        assert!(!AndroidPlatform.is_supported());
        assert!(AndroidPlatform
            .haptic(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
        assert!(AndroidPlatform
            .sound(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
    }
}

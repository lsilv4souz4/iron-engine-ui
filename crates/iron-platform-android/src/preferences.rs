//! Android preferences: light/dark (`Configuration.uiMode`), text
//! scale (`Configuration.fontScale`), reduced motion (animation scale
//! zero in `Settings.Global`), high contrast (`Settings.Secure`) and, from
//! Android 12 onwards, the Material You accent color
//! (`system_accent1_500`). Transparency stays `None`: Android has no such option.
//!
//! The change notification does not come from the system: [`notify_system_changed`] wakes the
//! subscriptions, called by whoever receives the activity's events.

use crate::AndroidPlatform;
use iron_platform::{
    ColorScheme, NativeWindowHandle, PlatformResult, PreferencesSubscription, SystemPreferences,
    SystemPreferencesProvider, WakeFn, WakeRegistry,
};

/// `Configuration.UI_MODE_NIGHT_MASK`, `UI_MODE_NIGHT_NO` e `UI_MODE_NIGHT_YES`.
const UI_MODE_NIGHT_MASK: i32 = 0x30;
const UI_MODE_NIGHT_NO: i32 = 0x10;
const UI_MODE_NIGHT_YES: i32 = 0x20;

/// `Configuration.UI_MODE_TYPE_MASK` and `UI_MODE_TYPE_TELEVISION`.
const UI_MODE_TYPE_MASK: i32 = 0x0f;
const UI_MODE_TYPE_TELEVISION: i32 = 0x04;

/// Whether `uiMode` says the device is a television.
pub(crate) fn television_from_ui_mode(ui_mode: i32) -> bool {
    ui_mode & UI_MODE_TYPE_MASK == UI_MODE_TYPE_TELEVISION
}

/// Color scheme from `uiMode`; "undefined" is `None`, never light.
pub(crate) fn scheme_from_ui_mode(ui_mode: i32) -> Option<ColorScheme> {
    match ui_mode & UI_MODE_NIGHT_MASK {
        UI_MODE_NIGHT_YES => Some(ColorScheme::Dark),
        UI_MODE_NIGHT_NO => Some(ColorScheme::Light),
        _ => None,
    }
}

/// Text scale accepted only when it is a positive number.
pub(crate) fn text_scale(font_scale: f32) -> Option<f32> {
    (font_scale.is_finite() && font_scale > 0.0).then_some(font_scale)
}

/// "Remove animations" sets the animators' duration scale to zero.
pub(crate) fn reduced_motion(animator_scale: f32) -> bool {
    animator_scale == 0.0
}

/// Android `ARGB` color in 8-bit sRGB, without the alpha.
pub(crate) fn rgb_from_argb(argb: i32) -> [u8; 3] {
    let [_, r, g, b] = argb.to_be_bytes();
    [r, g, b]
}

static REGISTRY: WakeRegistry = WakeRegistry::new();

/// Notifies the preferences subscriptions that something in the system may have changed
/// (theme, text scale, language, system bars). Call it on gaining focus,
/// on a change of size, scale or configuration. It only wakes; whoever was
/// woken rereads preferences and [`safe_area`](iron_platform::NativeWindowQueries::safe_area).
pub fn notify_system_changed() {
    REGISTRY.notify();
}

impl SystemPreferencesProvider for AndroidPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        read_native()
    }

    fn subscribe(
        &self,
        _window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        Ok(REGISTRY.subscribe(wake))
    }

    fn is_television(&self) -> Option<bool> {
        read_ui_mode().ok().map(television_from_ui_mode)
    }
}

#[cfg(not(target_os = "android"))]
fn read_ui_mode() -> PlatformResult<i32> {
    Err(crate::off_android("ui mode"))
}

/// `Configuration.uiMode` of the activity's resources.
#[cfg(target_os = "android")]
fn read_ui_mode() -> PlatformResult<i32> {
    crate::native::with_activity("ui mode", |env, activity| {
        let resources = env
            .call_method(
                activity,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?
            .l()?;
        let config = env
            .call_method(
                &resources,
                "getConfiguration",
                "()Landroid/content/res/Configuration;",
                &[],
            )?
            .l()?;
        env.get_field(&config, "uiMode", "I")?.i()
    })
}

#[cfg(not(target_os = "android"))]
fn read_native() -> PlatformResult<SystemPreferences> {
    Err(crate::off_android("preferences"))
}

#[cfg(target_os = "android")]
fn read_native() -> PlatformResult<SystemPreferences> {
    use jni::objects::JValue;

    crate::native::with_activity("preferences", |env, activity| {
        let resources = env
            .call_method(
                activity,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?
            .l()?;
        let config = env
            .call_method(
                &resources,
                "getConfiguration",
                "()Landroid/content/res/Configuration;",
                &[],
            )?
            .l()?;
        let ui_mode = env.get_field(&config, "uiMode", "I")?.i()?;
        let font_scale = env.get_field(&config, "fontScale", "F")?.f()?;

        let resolver = env
            .call_method(
                activity,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let key = env.new_string("animator_duration_scale")?;
        let animator_scale = env
            .call_static_method(
                "android/provider/Settings$Global",
                "getFloat",
                "(Landroid/content/ContentResolver;Ljava/lang/String;F)F",
                &[
                    JValue::Object(&resolver),
                    JValue::Object(&key),
                    JValue::Float(1.0),
                ],
            )?
            .f()?;
        let key = env.new_string("high_text_contrast_enabled")?;
        let high_contrast = env
            .call_static_method(
                "android/provider/Settings$Secure",
                "getInt",
                "(Landroid/content/ContentResolver;Ljava/lang/String;I)I",
                &[
                    JValue::Object(&resolver),
                    JValue::Object(&key),
                    JValue::Int(0),
                ],
            )?
            .i()?;

        // Material You: the wallpaper palette exists from Android 12 (API 31) onward.
        let accent = if crate::native::sdk_int(env)? >= 31 {
            let name = env.new_string("system_accent1_500")?;
            let kind = env.new_string("color")?;
            let package = env.new_string("android")?;
            let id = env
                .call_method(
                    &resources,
                    "getIdentifier",
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                    &[
                        JValue::Object(&name),
                        JValue::Object(&kind),
                        JValue::Object(&package),
                    ],
                )?
                .i()?;
            if id == 0 {
                None
            } else {
                let theme = jni::objects::JObject::null();
                let argb = env
                    .call_method(
                        &resources,
                        "getColor",
                        "(ILandroid/content/res/Resources$Theme;)I",
                        &[JValue::Int(id), JValue::Object(&theme)],
                    )?
                    .i()?;
                Some(rgb_from_argb(argb))
            }
        } else {
            None
        };

        Ok(SystemPreferences {
            color_scheme: scheme_from_ui_mode(ui_mode),
            accent,
            reduced_motion: Some(reduced_motion(animator_scale)),
            high_contrast: Some(high_contrast != 0),
            transparency: None,
            text_scale: text_scale(font_scale),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn ui_mode_maps_night_bits_and_keeps_undefined_unknown() {
        // UI_MODE_TYPE_NORMAL (0x01) together with the night bits.
        assert_eq!(scheme_from_ui_mode(0x21), Some(ColorScheme::Dark));
        assert_eq!(scheme_from_ui_mode(0x11), Some(ColorScheme::Light));
        assert_eq!(scheme_from_ui_mode(0x01), None);
    }

    #[test]
    fn ui_mode_type_television_is_a_tv() {
        // UI_MODE_TYPE_TELEVISION with night bits, NORMAL, WATCH (0x06).
        assert!(television_from_ui_mode(0x24));
        assert!(television_from_ui_mode(0x14));
        assert!(!television_from_ui_mode(0x21));
        assert!(!television_from_ui_mode(0x06));
        assert_eq!(AndroidPlatform.is_television(), None, "off Android");
    }

    #[test]
    fn scales_and_colors_are_validated() {
        assert_eq!(text_scale(1.3), Some(1.3));
        assert_eq!(text_scale(0.0), None);
        assert_eq!(text_scale(f32::NAN), None);
        assert!(reduced_motion(0.0));
        assert!(!reduced_motion(0.5));
        assert_eq!(rgb_from_argb(0xFF33_6699_u32 as i32), [0x33, 0x66, 0x99]);
    }

    #[test]
    fn notify_wakes_live_subscriptions_only() {
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        let subscription = AndroidPlatform.subscribe(
            0,
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        assert!(
            subscription.is_ok(),
            "subscribing does not depend on the system"
        );
        notify_system_changed();
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        drop(subscription);
        notify_system_changed();
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }
}

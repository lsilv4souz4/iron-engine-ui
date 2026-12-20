//! Android implementation of the `iron-platform` contracts.
//!
//! **Depends on:** `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the thread that reads the motion sensor).
//!
//! Everything goes through JNI on the activity that `android-activity` publishes in
//! `ndk-context` (the `NativeActivity` of the winit host), without Kotlin or
//! Java code in the app: preferences (`Configuration.uiMode`, `fontScale`,
//! `Settings`), system areas (`WindowInsets`), clipboard
//! (`ClipboardManager`), opening URLs (`Intent.ACTION_VIEW`),
//! storage in the private folder (`getFilesDir`) and haptics and touch
//! sounds (`View.performHapticFeedback`, `View.playSoundEffect`). The gravity sensor
//! comes from the NDK (`ASensorManager`). CPU time comes from
//! `/proc/self/stat`.
//!
//! Android does not notify native code when the theme, the text scale or the
//! bars change while the activity is open. Whoever receives those events (the host, on
//! gaining focus, changing size or scale, or the app, through its own
//! activity) calls [`notify_system_changed`]; the subscriptions of
//! [`SystemPreferencesProvider::subscribe`](iron_platform::SystemPreferencesProvider::subscribe)
//! wake up and the host rereads preferences and areas.
//!
//! Outside Android the crate compiles and each contract answers `Unsupported`
//! (CPU time, `None`). `iron-platform-detect` is what chooses this crate.
//!
//! Dictation ([`speech`]) is the one contract that needs Java code:
//! the app's small Kotlin `SpeechBridge` implements the `RecognitionListener`
//! and forwards to `register_speech_bridge` and `jni_speech_event`
//! (see the README).
//!
//! Still `Unsupported`: dialogs (the document picker needs the
//! result of an activity, which only reaches Java), GPU memory
//! budget, menu bar and the desktop window queries.

// Outside Android the conversions only serve the tests.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// The AccessKit tree the host builds, exposed to TalkBack and UI
/// tests through `accesskit_android`.
/// Outside Android it compiles empty (`a11y::AVAILABLE`).
pub mod a11y;
mod clipboard;
mod feedback;
mod motion;
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod native;
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod overlay;
mod overlay_plan;
mod preferences;
mod process;
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod sensor;
pub mod speech;
mod storage;
mod url;
mod window;

use iron_platform::{stubs::UnsupportedPlatform, OsFamily, PlatformServices};
use std::sync::Arc;

#[cfg(target_os = "android")]
pub use native::set_android_app;
pub use preferences::notify_system_changed;
pub use speech::{deliver_speech_event, has_speech_bridge, AndroidSpeechRecognizer};
#[cfg(target_os = "android")]
pub use speech::{jni_speech_event, register_speech_bridge};

/// Contracts already implemented for Android (preferences, system areas,
/// clipboard, URL, storage, process CPU time and feedback).
#[derive(Debug, Clone, Copy, Default)]
pub struct AndroidPlatform;

/// Bundle of services for the Android host. Whatever has no real implementation yet
/// uses `UnsupportedPlatform`, which answers `Unsupported`.
pub fn services() -> PlatformServices {
    let android = Arc::new(AndroidPlatform);
    let rest = Arc::new(UnsupportedPlatform::new(OsFamily::Android.name()));
    PlatformServices {
        family: OsFamily::Android,
        preferences: android.clone(),
        memory: rest.clone(),
        clipboard: android.clone(),
        dialogs: rest.clone(),
        url: android.clone(),
        storage: android.clone(),
        window: android.clone(),
        process: android.clone(),
        menu: rest,
        feedback: android.clone(),
        motion: android,
    }
}

/// "Outside Android" error, with the name of the feature.
#[cfg(not(target_os = "android"))]
pub(crate) fn off_android(feature: &'static str) -> iron_platform::PlatformError {
    iron_platform::PlatformError::unsupported(feature, OsFamily::Android.name())
}

/// Compiles and runs the crate README's Rust blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_report_android_and_keep_unimplemented_contracts_honest() {
        let services = services();
        assert_eq!(services.family, OsFamily::Android);
        assert!(!services.memory.supports_gpu_budget());
        assert!(!services.menu.is_supported());
        assert!(services
            .dialogs
            .open_file(&iron_platform::FileDialogRequest::default())
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .window
            .pointer_metrics()
            .is_err_and(|e| e.is_unsupported()));
        let capabilities = services.window.capabilities();
        assert_eq!(capabilities.safe_area, cfg!(target_os = "android"));
        assert!(!capabilities.supports_native_panel_drag());
        assert_eq!(
            services.feedback.supports_haptics(),
            cfg!(target_os = "android")
        );
        assert_eq!(services.feedback.feedback_platform(), "android");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn off_android_every_native_contract_answers_unsupported() {
        let services = services();
        assert!(services
            .preferences
            .read()
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .window
            .safe_area(0)
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .clipboard
            .get_text()
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .url
            .open_url("https://example.com")
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .storage
            .open("app")
            .is_err_and(|e| e.is_unsupported()));
    }
}

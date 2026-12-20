//! iOS (and iPadOS) implementation of the `iron-platform` contracts.
//!
//! **Depends on:** `iron-platform` (the contracts it implements), `iron-engine-runtime` (the thread that reads the motion sensor) and `iron-platform-unix` (process CPU time, on iOS).
//!
//! Everything goes through UIKit in the Objective-C runtime, without Swift code in the app:
//! preferences (`UITraitCollection` and the accessibility options), safe
//! areas (`UIView.safeAreaInsets` of the winit view), clipboard
//! (`UIPasteboard`), opening URLs (`UIApplication`), haptics (the UIKit
//! feedback generators) and storage in the data folder of the app container. CPU time comes from `getrusage` (`iron-platform-unix`).
//!
//! As on Android, the theme and the areas change without notifying native code:
//! the host calls [`notify_system_changed`] after window events (focus,
//! size, scale), the subscriptions of
//! [`SystemPreferencesProvider::subscribe`](iron_platform::SystemPreferencesProvider::subscribe)
//! wake up and the host rereads preferences and areas.
//!
//! Outside iOS the crate compiles and each contract answers `Unsupported` (CPU
//! time, `None`). `iron-platform-detect` is what chooses this crate.
//!
//! Still `Unsupported`: dialogs (the system pickers are left to the app's
//! bridge), GPU memory budget, menu bar and the desktop
//! window queries.

// Outside iOS the conversions only serve the tests.
#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

#[cfg(all(target_os = "ios", feature = "accessibility"))]
#[allow(unsafe_code)]
pub mod a11y;
mod clipboard;
mod feedback;
mod motion;
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
mod native;
mod preferences;
mod process;
mod text_input;
mod url;
mod window;

use iron_platform::{stubs::UnsupportedPlatform, DataDirStorage, OsFamily, PlatformServices};
use std::sync::Arc;

pub use preferences::notify_system_changed;

/// Contracts already implemented for iOS (preferences, safe areas,
/// clipboard, URL, haptics and process CPU time).
#[derive(Debug, Clone, Copy, Default)]
pub struct IosPlatform;

/// Bundle of services for the iOS host. Whatever has no real implementation yet
/// uses `UnsupportedPlatform`, which answers `Unsupported`.
pub fn services() -> PlatformServices {
    let ios = Arc::new(IosPlatform);
    let rest = Arc::new(UnsupportedPlatform::new(OsFamily::Ios.name()));
    PlatformServices {
        family: OsFamily::Ios,
        preferences: ios.clone(),
        memory: rest.clone(),
        clipboard: ios.clone(),
        dialogs: rest.clone(),
        url: ios.clone(),
        storage: Arc::new(DataDirStorage::new(OsFamily::Ios)),
        window: ios.clone(),
        process: ios.clone(),
        menu: rest,
        feedback: ios.clone(),
        motion: ios,
    }
}

/// "Outside iOS" error, with the name of the feature.
#[cfg(not(target_os = "ios"))]
pub(crate) fn off_ios(feature: &'static str) -> iron_platform::PlatformError {
    iron_platform::PlatformError::unsupported(feature, OsFamily::Ios.name())
}

/// Compiles and runs the crate README's Rust blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_report_ios_and_keep_unimplemented_contracts_honest() {
        let services = services();
        assert_eq!(services.family, OsFamily::Ios);
        assert!(!services.memory.supports_gpu_budget());
        assert!(!services.menu.is_supported());
        assert!(!services.clipboard.supports_html());
        assert!(services
            .dialogs
            .open_file(&iron_platform::FileDialogRequest::default())
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .window
            .pointer_metrics()
            .is_err_and(|e| e.is_unsupported()));
        let capabilities = services.window.capabilities();
        assert_eq!(capabilities.safe_area, cfg!(target_os = "ios"));
        assert!(!capabilities.supports_native_panel_drag());
        assert_eq!(
            services.feedback.supports_haptics(),
            cfg!(target_os = "ios")
        );
        assert!(!services.feedback.supports_sounds());
        assert_eq!(services.feedback.feedback_platform(), "ios");
    }

    #[cfg(not(target_os = "ios"))]
    #[test]
    fn off_ios_every_native_contract_answers_unsupported() {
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
        assert!(services.process.cpu_time().is_none());
    }
}

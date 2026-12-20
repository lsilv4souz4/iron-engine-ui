//! macOS implementation of the `iron-platform` contracts.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-platform` (the contracts it implements) and `iron-platform-unix` (process CPU time, on macOS).
//!
//! * Preferences: reading through `NSUserDefaults`, `NSColor` and `NSWorkspace`,
//!   and change notification through system notifications (theme, accent color,
//!   accessibility options), without polling.
//! * Dialogs: `NSOpenPanel`, `NSSavePanel` and `NSAlert` on the main thread,
//!   with labels in the user's language; "show in Finder" through `NSWorkspace`.
//! * Clipboard through `NSPasteboard`, with plain text and HTML; opening a URL through
//!   `NSWorkspace`.
//!
//! The `unsafe` (AppKit and Foundation via `objc2`) lives only in `src/native/`,
//! which only compiles on macOS. Outside it the crate compiles and each contract
//! answers `Unsupported`. What chooses this crate is `iron-platform-detect`.
//!
//! * Window queries: global pointer, window under a point, capture
//!   during a drag, and pointer metrics (enables native dragging).
//! * Metrics: process CPU time (`getrusage`, from `iron-platform-unix`) and the process's GPU memory
//!   through Metal (`currentAllocatedSize` and
//!   `recommendedMaxWorkingSetSize`).
//! * System menu bar: the app's menus become `NSMenu` between the
//!   application menu and the default Window menu.
//! * Feedback: the user's alert sound (`NSBeep`) for warnings and errors; no
//!   haptics.

mod clipboard;
mod dialogs;
mod feedback;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod labels;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod menu;
mod metrics;
mod preferences;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod screen;
mod url;
mod window;

#[cfg(all(target_os = "macos", feature = "accessibility"))]
#[allow(unsafe_code)]
pub mod a11y;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod native;

use iron_platform::{storage::DataDirStorage, OsFamily, PlatformServices};
use std::sync::Arc;

/// All the `iron-platform` contracts on macOS.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacPlatform;

/// Service bundle for the macOS host. Outside macOS each contract
/// answers `Unsupported`.
pub fn services() -> PlatformServices {
    let mac = Arc::new(MacPlatform);
    PlatformServices {
        family: OsFamily::MacOs,
        preferences: mac.clone(),
        memory: mac.clone(),
        clipboard: mac.clone(),
        dialogs: mac.clone(),
        url: mac.clone(),
        storage: Arc::new(DataDirStorage::new(OsFamily::MacOs)),
        window: mac.clone(),
        process: mac.clone(),
        menu: mac.clone(),
        feedback: mac,
        motion: Arc::new(iron_platform::UnsupportedMotion::new(
            OsFamily::MacOs.name(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_report_macos_and_keep_unimplemented_contracts_honest() {
        let services = services();
        assert_eq!(services.family, OsFamily::MacOs);
        assert_eq!(
            services.memory.supports_gpu_budget(),
            cfg!(target_os = "macos")
        );
        assert_eq!(
            services.process.cpu_time().is_some(),
            cfg!(target_os = "macos")
        );
    }
}

/// Live-test hooks (`tests/live.rs`), outside the API.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub mod live_test {
    use iron_platform::{PreferencesSubscription, WakeFn};

    /// Subscribes to preference changes with `wake`.
    pub fn subscribe(wake: WakeFn) -> Box<dyn PreferencesSubscription> {
        Box::new(crate::native::prefs::subscribe(wake))
    }

    /// Posts, in this process only, the change notice for the accessibility
    /// options (NSWorkspace's notification center is local).
    pub fn post_accessibility_change() {
        crate::native::live::post_accessibility_change();
    }

    /// Runs `value + 1` on the main thread and returns the result.
    pub fn on_main_plus_one(value: u32) -> Option<u32> {
        crate::native::main_thread::run_on_main(move |_| value + 1)
    }

    /// Creates a test window and returns the handle (the content NSView),
    /// as the host receives it from winit.
    pub fn make_window() -> Option<iron_platform::NativeWindowHandle> {
        crate::native::live::make_window()
    }

    /// `true` when the window is excluded from screen captures.
    pub fn sharing_is_none(handle: iron_platform::NativeWindowHandle) -> Option<bool> {
        crate::native::window::sharing_is_none(handle)
    }

    /// Titles at the top of the menu bar.
    pub fn menu_titles() -> Vec<String> {
        crate::native::menu::top_titles()
    }

    /// `(enabled, checked)` of the item at the title path.
    pub fn menu_item_state(path: &[&str]) -> Option<(bool, bool)> {
        crate::native::menu::probe(path).map(|p| (p.enabled, p.on))
    }

    /// Triggers the item like a menu click; `false` without the item.
    pub fn perform_menu_item(path: &[&str]) -> bool {
        crate::native::menu::perform(path)
    }

    /// Runs the main thread's loop for `millis`.
    pub fn pump(millis: u64) {
        crate::native::live::pump(millis);
    }
}

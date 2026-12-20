//! Linux implementation of the `iron-platform` contracts.
//!
//! **Depends on:** `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the conductor creates its threads).
//!
//! There is no FFI or `unsafe`. The XDG portal is spoken to directly over the
//! session bus with `zbus` (blocking API, no tokio): preferences
//! (`org.freedesktop.portal.Settings`, reading and the `SettingChanged` signal) and
//! the file picker (`org.freedesktop.portal.FileChooser`). The rest uses
//! command-line tools common on distributions — `gsettings`,
//! `gdbus` (`org.freedesktop.FileManager1`), `wl-copy`/`wl-paste`,
//! `xclip`/`xsel`, `xdg-open`, `zenity`, `kdialog` and `getconf` — always
//! with separate arguments, no shell. CPU time comes from
//! `/proc/self/stat`.
//!
//! Only the D-Bus part sits under `cfg(target_os = "linux")`; outside Linux the
//! portal counts as absent and each call falls back to the alternative, answers
//! `Unsupported` or fails, never with invented data. What chooses this
//! crate is `iron-platform-detect`.
//!
//! Still `Unsupported` on Linux: GPU memory budget and window
//! queries. HTML on the clipboard is not written (plain text only).

mod clipboard;
mod dbus;
mod dialogs;
mod portal;
mod preferences;
mod process;
mod system;
mod url;

use iron_platform::{
    storage::DataDirStorage, stubs::UnsupportedPlatform, OsFamily, PlatformServices,
};
use std::sync::Arc;

/// Contracts already implemented for Linux (preferences, clipboard, URL,
/// dialogs and process CPU time).
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxPlatform;

/// Service bundle for the Linux host. What does not yet have a real
/// implementation uses `UnsupportedPlatform`, which answers `Unsupported`.
pub fn services() -> PlatformServices {
    let linux = Arc::new(LinuxPlatform);
    let rest = Arc::new(UnsupportedPlatform::new(OsFamily::Linux.name()));
    PlatformServices {
        family: OsFamily::Linux,
        preferences: linux.clone(),
        memory: rest.clone(),
        clipboard: linux.clone(),
        dialogs: linux.clone(),
        url: linux.clone(),
        storage: Arc::new(DataDirStorage::new(OsFamily::Linux)),
        window: rest.clone(),
        process: linux,
        menu: rest.clone(),
        feedback: rest.clone(),
        motion: rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_report_linux_and_keep_unimplemented_contracts_honest() {
        let services = services();
        assert_eq!(services.family, OsFamily::Linux);
        assert!(!services.memory.supports_gpu_budget());
        assert!(services
            .window
            .pointer_metrics()
            .is_err_and(|e| e.is_unsupported()));
        // Wayland and X11 do not keep plain text and HTML together through the tools.
        assert!(!services.clipboard.supports_html());
    }

    #[test]
    fn cpu_time_comes_from_proc_on_linux_and_is_unknown_elsewhere() {
        let services = services();
        let first = services.process.cpu_time();
        if cfg!(target_os = "linux") {
            // Burns a little CPU so the counter can advance.
            let mut x = 0u64;
            for i in 0..2_000_000u64 {
                x = x.wrapping_mul(31).wrapping_add(i);
            }
            std::hint::black_box(x);
            let second = services.process.cpu_time();
            assert!(first.is_some() && second >= first);
        } else {
            assert_eq!(first, None);
        }
    }
}

/// Compiles and runs as doctests the Rust blocks of the crate's README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

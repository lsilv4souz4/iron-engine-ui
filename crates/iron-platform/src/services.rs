//! The bundle of platform services injected into the host.

use crate::{
    Clipboard, Feedback, MotionSensor, NativeDialogs, NativeMenuBar, NativeWindowQueries,
    OsMemoryBudget, ProcessMetrics, StorageProvider, SystemPreferencesProvider, UrlOpener,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

/// System family. It is a *datum* chosen by `detect()`; whoever needs to
/// know (action shortcut with Command on macOS) queries it here instead of using `cfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OsFamily {
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Linux.
    Linux,
    /// Browser.
    Web,
    /// Android.
    Android,
    /// iOS and iPadOS.
    Ios,
    /// Another system.
    Other,
}

impl OsFamily {
    /// Short lowercase name, for messages and logs.
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::MacOs => "macos",
            Self::Linux => "linux",
            Self::Web => "web",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Other => "other",
        }
    }

    /// The primary shortcut modifier is Command (Super) instead of Ctrl
    /// (on iPad, with a physical keyboard).
    pub fn uses_command_as_action_modifier(self) -> bool {
        matches!(self, Self::MacOs | Self::Ios)
    }

    /// Root of the user data, read from the environment passed in `var`
    /// (injectable for tests). Does not create directories.
    ///
    /// Empty variables count as absent, and a relative `XDG_DATA_HOME` is
    /// ignored, as the XDG Base Directory specification requires.
    pub fn user_data_root(self, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        let var = |name: &str| var(name).filter(|value| !value.is_empty());
        match self {
            Self::Windows => var("LOCALAPPDATA").map(PathBuf::from),
            // On iOS `HOME` is the app container, with the same folder.
            Self::MacOs | Self::Ios => {
                var("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
            }
            Self::Linux | Self::Other => var("XDG_DATA_HOME")
                .filter(|value| value.to_string_lossy().starts_with('/'))
                .map(PathBuf::from)
                .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/share"))),
            // The app's private folder comes from the activity (`getFilesDir`), not from the
            // environment: `iron-platform-android` handles the storage.
            Self::Web | Self::Android => None,
        }
    }
}

/// Everything the engine asks of the system, by contract. Cloning is cheap (`Arc`).
#[derive(Clone)]
pub struct PlatformServices {
    /// System family.
    pub family: OsFamily,
    /// Visual preferences of the system.
    pub preferences: Arc<dyn SystemPreferencesProvider>,
    /// OS video memory budget.
    pub memory: Arc<dyn OsMemoryBudget>,
    /// Clipboard.
    pub clipboard: Arc<dyn Clipboard>,
    /// Native dialogs.
    pub dialogs: Arc<dyn NativeDialogs>,
    /// URL opening.
    pub url: Arc<dyn UrlOpener>,
    /// Persistent storage.
    pub storage: Arc<dyn StorageProvider>,
    /// Native window queries.
    pub window: Arc<dyn NativeWindowQueries>,
    /// Process metrics.
    pub process: Arc<dyn ProcessMetrics>,
    /// System menu bar (only macOS has one).
    pub menu: Arc<dyn NativeMenuBar>,
    /// Haptics and interface sounds.
    pub feedback: Arc<dyn Feedback>,
    /// Motion sensors.
    pub motion: Arc<dyn MotionSensor>,
}

impl std::fmt::Debug for PlatformServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformServices")
            .field("family", &self.family)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_roots_follow_each_family_convention() {
        let env = |name: &str| match name {
            "LOCALAPPDATA" => Some(OsString::from("C:/L")),
            "HOME" => Some(OsString::from("/h")),
            _ => None,
        };
        assert_eq!(
            OsFamily::Windows.user_data_root(&env),
            Some(PathBuf::from("C:/L"))
        );
        assert_eq!(
            OsFamily::MacOs.user_data_root(&env),
            Some(PathBuf::from("/h/Library/Application Support"))
        );
        assert_eq!(
            OsFamily::Linux.user_data_root(&env),
            Some(PathBuf::from("/h/.local/share"))
        );
        assert_eq!(OsFamily::Web.user_data_root(&env), None);
        assert_eq!(OsFamily::Android.user_data_root(&env), None);
        assert_eq!(OsFamily::Android.name(), "android");
        assert_eq!(
            OsFamily::Ios.user_data_root(&env),
            Some(PathBuf::from("/h/Library/Application Support"))
        );
        assert_eq!(OsFamily::Ios.name(), "ios");
        let xdg = |name: &str| (name == "XDG_DATA_HOME").then(|| OsString::from("/x"));
        assert_eq!(
            OsFamily::Linux.user_data_root(&xdg),
            Some(PathBuf::from("/x"))
        );
        // XDG: empty or relative is ignored; an empty variable does not become a "" root.
        let odd = |name: &str| match name {
            "XDG_DATA_HOME" => Some(OsString::from("rel/dir")),
            "HOME" => Some(OsString::from("/h")),
            "LOCALAPPDATA" => Some(OsString::new()),
            _ => None,
        };
        assert_eq!(
            OsFamily::Linux.user_data_root(&odd),
            Some(PathBuf::from("/h/.local/share"))
        );
        assert_eq!(OsFamily::Windows.user_data_root(&odd), None);
        let empty = |_: &str| Some(OsString::new());
        assert_eq!(OsFamily::Linux.user_data_root(&empty), None);
        assert_eq!(OsFamily::MacOs.user_data_root(&empty), None);
        assert!(OsFamily::MacOs.uses_command_as_action_modifier());
        assert!(OsFamily::Ios.uses_command_as_action_modifier());
        assert!(!OsFamily::Windows.uses_command_as_action_modifier());
    }
}

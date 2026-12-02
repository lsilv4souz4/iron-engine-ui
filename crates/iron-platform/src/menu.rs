//! Native system menu bar.
//!
//! The app describes the menus with [`NativeMenu`] (`Md3MenuBar` generates this
//! description) and the platform shows them in the system bar. Activating an item
//! calls the [`MenuActionFn`] with the item's id; the host decides what to do with
//! it (items with a shortcut repeat the shortcut through the normal keyboard path, so
//! that a focused text field receives ⌘C before the menu).
//!
//! Only macOS has a system menu bar; on other platforms
//! [`NativeMenuBar::is_supported`] is `false` and `Md3MenuBar` is still
//! drawn in the window.

use std::sync::Arc;

use crate::PlatformResult;

/// Shortcut of an item, in the engine's `KeyChord` terms: `primary` is the
/// action modifier (Cmd on macOS, Ctrl on other platforms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeShortcut {
    /// Key: a lowercase character (`"c"`, `"1"`, `","`) or a name:
    /// `F1`..`F24`, `Enter`, `Escape`, `Tab`, `Space`, `Backspace`, `Delete`,
    /// `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`.
    pub key: String,
    /// Action modifier (Cmd on macOS).
    pub primary: bool,
    /// Shift.
    pub shift: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
}

/// Selection state of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NativeCheck {
    /// Plain item.
    #[default]
    None,
    /// Checkbox, checked or not.
    Check(bool),
    /// Radio, checked or not.
    Radio(bool),
}

/// A menu item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeMenuItem {
    /// Item that triggers an action.
    Action {
        /// Id returned to the [`MenuActionFn`].
        id: String,
        /// Label, without a mnemonic marker.
        label: String,
        /// Shortcut shown and accepted by the menu.
        shortcut: Option<NativeShortcut>,
        /// `false` disables the item.
        enabled: bool,
        /// Checkbox or radio.
        check: NativeCheck,
    },
    /// Submenu.
    Submenu {
        /// Label, without a mnemonic marker.
        label: String,
        /// `false` disables the whole submenu.
        enabled: bool,
        /// Items of the submenu.
        items: Vec<NativeMenuItem>,
    },
    /// Separator.
    Separator,
}

/// A top-level menu of the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMenu {
    /// Label, without a mnemonic marker.
    pub label: String,
    /// `false` disables the whole menu.
    pub enabled: bool,
    /// Items.
    pub items: Vec<NativeMenuItem>,
}

/// Receives the id of the activated item. May be called on the system's main
/// thread; it must only schedule work for the UI thread.
pub type MenuActionFn = Arc<dyn Fn(&str) + Send + Sync>;

/// System menu bar.
pub trait NativeMenuBar: Send + Sync {
    /// `true` when the platform has a system menu bar.
    fn is_supported(&self) -> bool;

    /// Replaces the app's menus with the given data. The application menu (About,
    /// Hide, Quit) and the Window menu remain the platform's.
    /// Calling it again replaces the previous installation.
    fn install(&self, menus: &[NativeMenu], on_action: MenuActionFn) -> PlatformResult<()>;

    /// Removes the menus installed by [`Self::install`].
    fn clear(&self) -> PlatformResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockPlatform;
    use crate::stubs::stub_services;
    use crate::{OsFamily, PlatformError};
    use std::sync::Mutex;

    fn menus() -> Vec<NativeMenu> {
        vec![NativeMenu {
            label: "File".into(),
            enabled: true,
            items: vec![
                NativeMenuItem::Action {
                    id: "open".into(),
                    label: "Open".into(),
                    shortcut: Some(NativeShortcut {
                        key: "o".into(),
                        primary: true,
                        shift: false,
                        alt: false,
                    }),
                    enabled: true,
                    check: NativeCheck::None,
                },
                NativeMenuItem::Separator,
            ],
        }]
    }

    #[test]
    fn stubs_have_no_system_menu_bar() {
        for family in [OsFamily::Windows, OsFamily::Linux, OsFamily::Web] {
            let services = stub_services(family);
            assert!(!services.menu.is_supported());
            assert!(services
                .menu
                .install(&menus(), Arc::new(|_| {}))
                .is_err_and(|e| e.is_unsupported()));
        }
    }

    #[test]
    fn mock_records_the_install_and_replays_activations() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert!(!services.menu.is_supported());
        mock.set_menu_supported(true);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        services.menu.install(
            &menus(),
            Arc::new(move |id| {
                if let Ok(mut seen) = sink.lock() {
                    seen.push(id.to_owned());
                }
            }),
        )?;
        assert_eq!(mock.installed_menus(), Some(menus()));
        assert!(mock.activate_menu_item("open"));
        assert_eq!(
            *seen
                .lock()
                .map_err(|_| PlatformError::Failed("lock".into()))?,
            ["open"]
        );
        services.menu.clear()?;
        assert_eq!(mock.installed_menus(), None);
        assert!(!mock.activate_menu_item("open"));
        Ok(())
    }
}

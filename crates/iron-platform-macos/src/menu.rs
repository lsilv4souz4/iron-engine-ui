//! System menu bar: the app's menus become `NSMenu` between the
//! application menu (from winit) and the default Window menu.

use crate::MacPlatform;
use iron_platform::{MenuActionFn, NativeMenu, NativeMenuBar, NativeShortcut, PlatformResult};

/// `NSEventModifierFlags::Shift`.
pub(crate) const MASK_SHIFT: usize = 1 << 17;
/// `NSEventModifierFlags::Option`.
pub(crate) const MASK_OPTION: usize = 1 << 19;
/// `NSEventModifierFlags::Command`.
pub(crate) const MASK_COMMAND: usize = 1 << 20;

/// `keyEquivalent` and modifier mask of a shortcut. Named keys
/// become AppKit's function characters; an unknown name has no
/// equivalent (the item appears without a shortcut).
pub(crate) fn key_equivalent(shortcut: &NativeShortcut) -> Option<(String, usize)> {
    let key = shortcut.key.as_str();
    let named = match key {
        "Enter" => Some('\r'),
        "Escape" => Some('\u{1b}'),
        "Tab" => Some('\t'),
        "Space" => Some(' '),
        // NSBackspaceCharacter and NSDeleteFunctionKey (delete forward).
        "Backspace" => Some('\u{8}'),
        "Delete" => char::from_u32(0xF728),
        "Up" => char::from_u32(0xF700),
        "Down" => char::from_u32(0xF701),
        "Left" => char::from_u32(0xF702),
        "Right" => char::from_u32(0xF703),
        "Home" => char::from_u32(0xF729),
        "End" => char::from_u32(0xF72B),
        "PageUp" => char::from_u32(0xF72C),
        "PageDown" => char::from_u32(0xF72D),
        _ => key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (1..=24).contains(n))
            // NSF1FunctionKey = 0xF704, in sequence up to F24.
            .and_then(|n| char::from_u32(0xF703 + n)),
    };
    let text = match named {
        Some(c) => c.to_string(),
        None => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c.to_lowercase().collect(),
                _ => return None,
            }
        }
    };
    let mut mask = 0;
    if shortcut.primary {
        mask |= MASK_COMMAND;
    }
    if shortcut.shift {
        mask |= MASK_SHIFT;
    }
    if shortcut.alt {
        mask |= MASK_OPTION;
    }
    Some((text, mask))
}

impl NativeMenuBar for MacPlatform {
    fn is_supported(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn install(&self, menus: &[NativeMenu], on_action: MenuActionFn) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::native::menu::install(menus, on_action)
                .map_err(|why| iron_platform::PlatformError::Failed(why.to_owned()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (menus, on_action);
            Err(iron_platform::PlatformError::unsupported("menu", "macos"))
        }
    }

    fn clear(&self) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::native::menu::clear()
                .map_err(|why| iron_platform::PlatformError::Failed(why.to_owned()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(iron_platform::PlatformError::unsupported("menu", "macos"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(key: &str, primary: bool, shift: bool, alt: bool) -> NativeShortcut {
        NativeShortcut {
            key: key.into(),
            primary,
            shift,
            alt,
        }
    }

    #[test]
    fn characters_stay_lowercase_and_modifiers_map_to_the_mask() {
        assert_eq!(
            key_equivalent(&chord("s", true, false, false)),
            Some(("s".into(), MASK_COMMAND))
        );
        assert_eq!(
            key_equivalent(&chord("Z", true, true, false)),
            Some(("z".into(), MASK_COMMAND | MASK_SHIFT))
        );
        assert_eq!(
            key_equivalent(&chord(",", true, false, true)),
            Some((",".into(), MASK_COMMAND | MASK_OPTION))
        );
        assert_eq!(
            key_equivalent(&chord("1", false, false, false)),
            Some(("1".into(), 0))
        );
    }

    #[test]
    fn named_keys_use_the_appkit_function_characters() {
        let key = |name: &str| key_equivalent(&chord(name, true, false, false)).map(|(k, _)| k);
        assert_eq!(key("F1"), Some("\u{F704}".into()));
        assert_eq!(key("F12"), Some("\u{F70F}".into()));
        assert_eq!(key("F24"), Some("\u{F71B}".into()));
        assert_eq!(key("Enter"), Some("\r".into()));
        assert_eq!(key("Escape"), Some("\u{1b}".into()));
        assert_eq!(key("Tab"), Some("\t".into()));
        assert_eq!(key("Space"), Some(" ".into()));
        assert_eq!(key("Backspace"), Some("\u{8}".into()));
        assert_eq!(key("Delete"), Some("\u{F728}".into()));
        assert_eq!(key("Up"), Some("\u{F700}".into()));
        assert_eq!(key("Down"), Some("\u{F701}".into()));
        assert_eq!(key("Left"), Some("\u{F702}".into()));
        assert_eq!(key("Right"), Some("\u{F703}".into()));
        assert_eq!(key("Home"), Some("\u{F729}".into()));
        assert_eq!(key("End"), Some("\u{F72B}".into()));
        assert_eq!(key("PageUp"), Some("\u{F72C}".into()));
        assert_eq!(key("PageDown"), Some("\u{F72D}".into()));
    }

    #[test]
    fn unknown_names_have_no_equivalent() {
        for name in ["F0", "F25", "Insert", "", "ab"] {
            assert_eq!(key_equivalent(&chord(name, true, false, false)), None);
        }
    }

    #[test]
    fn the_platform_reports_the_menu_bar_only_on_macos() {
        assert_eq!(MacPlatform.is_supported(), cfg!(target_os = "macos"));
    }

    #[test]
    fn off_the_main_thread_install_and_clear_fail() {
        // libtest runs off the main thread.
        let menus = [NativeMenu {
            label: "File".into(),
            enabled: true,
            items: Vec::new(),
        }];
        assert!(MacPlatform
            .install(&menus, std::sync::Arc::new(|_| {}))
            .is_err());
        assert!(MacPlatform.clear().is_err());
    }
}

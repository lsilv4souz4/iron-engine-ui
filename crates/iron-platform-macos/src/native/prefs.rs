//! Visual preferences read from system APIs and change notices through
//! notifications (no polling: zero work at rest).

use block2::RcBlock;
use iron_platform::{ColorScheme, PreferencesSubscription, SystemPreferences, WakeFn};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSColor, NSColorSpace, NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    ns_string, NSDistributedNotificationCenter, NSNotification, NSNotificationCenter,
    NSOperationQueue, NSString, NSUserDefaults,
};
use std::ptr::NonNull;

/// Color component `0.0..=1.0` as 8 bits; `None` outside the range.
pub(crate) fn channel(value: f64) -> Option<u8> {
    (value.is_finite() && (-0.0001..=1.0001).contains(&value))
        .then(|| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Current read. Safe off the main thread: `NSUserDefaults`,
/// `NSWorkspace` and `NSColor` are thread-safe for these queries.
pub(crate) fn read() -> SystemPreferences {
    let defaults = NSUserDefaults::standardUserDefaults();
    let style = defaults.stringForKey(ns_string!("AppleInterfaceStyle"));
    let dark = style.is_some_and(|s| s.to_string().eq_ignore_ascii_case("dark"));
    let accent = NSColor::controlAccentColor()
        .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
        .and_then(|c| {
            Some([
                channel(c.redComponent())?,
                channel(c.greenComponent())?,
                channel(c.blueComponent())?,
            ])
        });
    let workspace = NSWorkspace::sharedWorkspace();
    SystemPreferences {
        color_scheme: Some(if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }),
        accent,
        reduced_motion: Some(workspace.accessibilityDisplayShouldReduceMotion()),
        high_contrast: Some(workspace.accessibilityDisplayShouldIncreaseContrast()),
        transparency: Some(!workspace.accessibilityDisplayShouldReduceTransparency()),
        // macOS has no global text size; the Accessibility one is
        // per application. Unknown, never an invented 1.0.
        text_scale: None,
    }
}

/// "Double-click a window's title bar to" (Desktop & Dock), read now
/// from the global domain: `AppleActionOnDoubleClick`, or the older
/// `AppleMiniaturizeOnDoubleClick` when it is missing. Thread-safe read.
pub(crate) fn title_bar_double_click_action() -> iron_platform::TitleBarDoubleClickAction {
    let defaults = NSUserDefaults::standardUserDefaults();
    let action = defaults
        .stringForKey(ns_string!("AppleActionOnDoubleClick"))
        .map(|value| value.to_string());
    let key = ns_string!("AppleMiniaturizeOnDoubleClick");
    let miniaturize = defaults
        .objectForKey(key)
        .is_some()
        .then(|| defaults.boolForKey(key));
    iron_platform::TitleBarDoubleClickAction::from_macos_defaults(action.as_deref(), miniaturize)
}

/// System notifications that change some preference.
const DISTRIBUTED: [&str; 2] = [
    "AppleInterfaceThemeChangedNotification",
    "AppleColorPreferencesChangedNotification",
];

/// Live subscription; dropping it removes the observers.
pub(crate) struct Subscription {
    distributed: Retained<NSDistributedNotificationCenter>,
    workspace: Retained<NSNotificationCenter>,
    tokens: Vec<(bool, Retained<ProtocolObject<dyn NSObjectProtocol>>)>,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("observers", &self.tokens.len())
            .finish()
    }
}

impl PreferencesSubscription for Subscription {}

/// Notifies through `wake` when the theme, the accent color or the
/// accessibility options change. The blocks run on the main queue and only wake the
/// host; the read comes afterwards.
pub(crate) fn subscribe(wake: WakeFn) -> Subscription {
    let distributed = NSDistributedNotificationCenter::defaultCenter();
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let queue = NSOperationQueue::mainQueue();
    let block = RcBlock::new(move |_note: NonNull<NSNotification>| wake());
    let mut tokens = Vec::new();
    for name in DISTRIBUTED {
        let name = NSString::from_str(name);
        // SAFETY: name and queue alive during the call; the block only calls an
        // `Fn + Send + Sync` and is copied by the notification center.
        let token = unsafe {
            distributed.addObserverForName_object_queue_usingBlock(
                Some(&name),
                None,
                Some(&queue),
                &block,
            )
        };
        tokens.push((true, token));
    }
    // SAFETY: as above; the name is an AppKit constant.
    let token = unsafe {
        workspace.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
            None,
            Some(&queue),
            &block,
        )
    };
    tokens.push((false, token));
    Subscription {
        distributed,
        workspace,
        tokens,
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        for (distributed, token) in self.tokens.drain(..) {
            let center: &NSNotificationCenter = if distributed {
                &self.distributed
            } else {
                &self.workspace
            };
            // SAFETY: the token was returned by `addObserverForName` of this
            // same center and has not been removed yet.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn color_channels_round_and_reject_garbage() {
        assert_eq!(channel(0.0), Some(0));
        assert_eq!(channel(1.0), Some(255));
        assert_eq!(channel(0.5), Some(128));
        assert_eq!(channel(f64::NAN), None);
        assert_eq!(channel(1.5), None);
    }

    #[test]
    fn reading_matches_the_system_defaults() {
        let read = read();
        let dark = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "Dark")
            .unwrap_or(false);
        let expected = if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        assert_eq!(read.color_scheme, Some(expected));
        assert!(read.accent.is_some(), "accent: {:?}", read.accent);
        assert!(read.reduced_motion.is_some() && read.high_contrast.is_some());
        assert_eq!(read.text_scale, None);
    }

    #[test]
    fn subscribing_and_dropping_leaves_no_observer_behind() {
        let subscription = subscribe(Arc::new(|| {}));
        assert_eq!(subscription.tokens.len(), DISTRIBUTED.len() + 1);
        drop(subscription);
    }
}

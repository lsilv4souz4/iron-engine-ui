//! iOS preferences: light/dark (`UITraitCollection.userInterfaceStyle`),
//! high contrast (`accessibilityContrast`), text scale (body size in the
//! `preferredContentSizeCategory` over the default 17 pt),
//! reduced motion and reduced transparency (`UIAccessibility*` functions).
//! `accent` stays `None`: iOS has no user-chosen accent color.
//!
//! The change notification does not come from the system: [`notify_system_changed`] wakes the
//! subscriptions, called by the host after window events.

use crate::IosPlatform;
use iron_platform::{
    ColorScheme, NativeWindowHandle, PlatformResult, PreferencesSubscription, SystemPreferences,
    SystemPreferencesProvider, WakeFn, WakeRegistry,
};

/// `UIUserInterfaceStyle`: 1 light, 2 dark; 0 (undefined) is `None`.
pub(crate) fn scheme_from_style(style: isize) -> Option<ColorScheme> {
    match style {
        1 => Some(ColorScheme::Light),
        2 => Some(ColorScheme::Dark),
        _ => None,
    }
}

/// `UIAccessibilityContrast`: 0 normal, 1 high; -1 (undefined) is `None`.
pub(crate) fn high_contrast_from(contrast: isize) -> Option<bool> {
    match contrast {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Text scale from the Dynamic Type size category: the size of the
/// Body style in each category divided by the 17 pt of the default category
/// (`L`). The name comes as `UICTContentSizeCategory<X>`; only the suffix counts.
/// Unknown category (or "unspecified") is `None`.
pub(crate) fn text_scale_from_category(category: &str) -> Option<f32> {
    let suffix = category.rsplit("ContentSizeCategory").next()?;
    let body_points = match suffix {
        "XS" => 14.0,
        "S" => 15.0,
        "M" => 16.0,
        "L" => 17.0,
        "XL" => 19.0,
        "XXL" => 21.0,
        "XXXL" => 23.0,
        "AccessibilityM" => 28.0,
        "AccessibilityL" => 33.0,
        "AccessibilityXL" => 40.0,
        "AccessibilityXXL" => 47.0,
        "AccessibilityXXXL" => 53.0,
        _ => return None,
    };
    Some(body_points / 17.0)
}

static REGISTRY: WakeRegistry = WakeRegistry::new();

/// Notifies the preferences subscriptions that something in the system may have changed
/// (theme, Dynamic Type, accessibility options, rotation). Call it on gaining
/// focus, on a change of size or scale. It only wakes; whoever was woken rereads
/// preferences and [`safe_area`](iron_platform::NativeWindowQueries::safe_area).
pub fn notify_system_changed() {
    REGISTRY.notify();
}

impl SystemPreferencesProvider for IosPlatform {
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
}

#[cfg(not(target_os = "ios"))]
fn read_native() -> PlatformResult<SystemPreferences> {
    Err(crate::off_ios("preferences"))
}

#[cfg(target_os = "ios")]
fn read_native() -> PlatformResult<SystemPreferences> {
    let traits = crate::native::uikit::traits(iron_platform::main_window())?;
    Ok(SystemPreferences {
        color_scheme: scheme_from_style(traits.style),
        accent: None,
        reduced_motion: Some(traits.reduce_motion),
        high_contrast: high_contrast_from(traits.contrast),
        transparency: Some(!traits.reduce_transparency),
        text_scale: traits
            .category
            .as_deref()
            .and_then(text_scale_from_category),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn style_and_contrast_keep_unspecified_unknown() {
        assert_eq!(scheme_from_style(1), Some(ColorScheme::Light));
        assert_eq!(scheme_from_style(2), Some(ColorScheme::Dark));
        assert_eq!(scheme_from_style(0), None);
        assert_eq!(high_contrast_from(0), Some(false));
        assert_eq!(high_contrast_from(1), Some(true));
        assert_eq!(high_contrast_from(-1), None);
    }

    #[test]
    fn dynamic_type_categories_scale_from_the_default_body() {
        assert_eq!(
            text_scale_from_category("UICTContentSizeCategoryL"),
            Some(1.0)
        );
        assert_eq!(
            text_scale_from_category("UICTContentSizeCategoryXS"),
            Some(14.0 / 17.0)
        );
        assert_eq!(
            text_scale_from_category("UICTContentSizeCategoryAccessibilityXXXL"),
            Some(53.0 / 17.0)
        );
        assert_eq!(
            text_scale_from_category("_UICTContentSizeCategoryUnspecified"),
            None
        );
        assert_eq!(text_scale_from_category(""), None);
    }

    #[test]
    fn notify_wakes_live_subscriptions_only() {
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        let subscription = IosPlatform.subscribe(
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

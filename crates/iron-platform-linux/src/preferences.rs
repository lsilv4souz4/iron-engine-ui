//! Visual preferences read from the portal (`org.freedesktop.portal.Settings`,
//! with `ReadAll` via `zbus`) and, for what the portal does not provide, from
//! GNOME's `gsettings`. Values that the system does not expose become `None`
//! (unknown), never "false".
//!
//! Changes arrive through the same portal's `SettingChanged` signal, on a thread
//! per subscription parked on the socket (no polling).

use crate::dbus;
use crate::portal::{lookup, Setting, Settings};
use crate::system::{on_path, run};
use crate::LinuxPlatform;
use iron_platform::{
    ColorScheme, NativeWindowHandle, PlatformError, PlatformResult, PreferencesSubscription,
    SystemPreferences, SystemPreferencesProvider, WakeFn,
};

const APPEARANCE: &str = "org.freedesktop.appearance";
const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
const GNOME_A11Y: &str = "org.gnome.desktop.a11y.interface";

/// Namespaces read from the portal in a single `ReadAll` call.
const NAMESPACES: [&str; 3] = [APPEARANCE, GNOME_INTERFACE, GNOME_A11Y];

/// Keys whose change wakes the host. `gtk-theme` is not read, but switching
/// to a high-contrast theme usually comes through it.
const WATCHED: &[(&str, &str)] = &[
    (APPEARANCE, "color-scheme"),
    (APPEARANCE, "accent-color"),
    (APPEARANCE, "contrast"),
    (APPEARANCE, "reduced-motion"),
    (GNOME_INTERFACE, "color-scheme"),
    (GNOME_INTERFACE, "text-scaling-factor"),
    (GNOME_INTERFACE, "enable-animations"),
    (GNOME_INTERFACE, "gtk-theme"),
    (GNOME_A11Y, "high-contrast"),
];

/// `true` when the change of `namespace`/`key` matters to the preferences.
pub(crate) fn is_watched(namespace: &str, key: &str) -> bool {
    WATCHED.iter().any(|(ns, k)| *ns == namespace && *k == key)
}

/// Portal `color-scheme`: 1 dark, 2 light, 0 no preference (light).
pub(crate) fn scheme_from_portal(value: u32) -> Option<ColorScheme> {
    match value {
        1 => Some(ColorScheme::Dark),
        0 | 2 => Some(ColorScheme::Light),
        _ => None,
    }
}

/// Portal `accent-color`: three components in [0, 1]; outside that the
/// portal is saying "no color set".
pub(crate) fn accent_from_portal(value: &Setting) -> Option<[u8; 3]> {
    match value {
        Setting::Doubles(c) => match c.as_slice() {
            [r, g, b] if [r, g, b].iter().all(|c| (0.0..=1.0).contains(*c)) => {
                let byte = |c: f64| (c * 255.0).round() as u8;
                Some([byte(*r), byte(*g), byte(*b)])
            }
            _ => None,
        },
        _ => None,
    }
}

/// Text of a `gsettings` key without quotes (`'prefer-dark'` -> `prefer-dark`).
pub(crate) fn unquote(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('\'')
        .and_then(|t| t.strip_suffix('\''))
        .unwrap_or(text)
}

/// GNOME's `color-scheme`.
pub(crate) fn scheme_from_gsettings(text: &str) -> Option<ColorScheme> {
    match unquote(text) {
        "prefer-dark" => Some(ColorScheme::Dark),
        "prefer-light" | "default" => Some(ColorScheme::Light),
        _ => None,
    }
}

/// `gsettings` boolean.
pub(crate) fn parse_bool(text: &str) -> Option<bool> {
    match unquote(text) {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Text scale within a plausible range.
fn text_scale_in_range(value: f32) -> Option<f32> {
    (0.5..=4.0).contains(&value).then_some(value)
}

/// `gsettings` `text-scaling-factor`.
pub(crate) fn parse_text_scale(text: &str) -> Option<f32> {
    text_scale_in_range(unquote(text).parse().ok()?)
}

/// Preferences from a portal read; whatever is missing stays `None`.
pub(crate) fn from_portal(settings: &Settings) -> SystemPreferences {
    let uint = |ns: &str, key: &str| match lookup(settings, ns, key) {
        Some(Setting::Uint(value)) => Some(*value),
        _ => None,
    };
    let boolean = |ns: &str, key: &str| match lookup(settings, ns, key) {
        Some(Setting::Bool(value)) => Some(*value),
        _ => None,
    };
    let color_scheme = uint(APPEARANCE, "color-scheme")
        .and_then(scheme_from_portal)
        .or_else(|| match lookup(settings, GNOME_INTERFACE, "color-scheme") {
            Some(Setting::Text(text)) => scheme_from_gsettings(text),
            _ => None,
        });
    let text_scale = match lookup(settings, GNOME_INTERFACE, "text-scaling-factor") {
        Some(Setting::Double(value)) => text_scale_in_range(*value as f32),
        _ => None,
    };
    SystemPreferences {
        color_scheme,
        accent: lookup(settings, APPEARANCE, "accent-color").and_then(accent_from_portal),
        reduced_motion: uint(APPEARANCE, "reduced-motion")
            .map(|value| value == 1)
            .or_else(|| boolean(GNOME_INTERFACE, "enable-animations").map(|on| !on)),
        high_contrast: uint(APPEARANCE, "contrast")
            .map(|value| value == 1)
            .or_else(|| boolean(GNOME_A11Y, "high-contrast")),
        transparency: None,
        text_scale,
    }
}

fn gsettings(schema: &str, key: &str) -> Option<String> {
    run("gsettings", &["get", schema, key])
        .ok()
        .filter(|done| done.success)
        .map(|done| done.stdout)
}

/// Fills in with `gsettings` what the portal did not report.
fn fill_from_gsettings(prefs: &mut SystemPreferences) {
    if prefs.color_scheme.is_none() {
        prefs.color_scheme = gsettings(GNOME_INTERFACE, "color-scheme")
            .and_then(|text| scheme_from_gsettings(&text));
    }
    if prefs.high_contrast.is_none() {
        prefs.high_contrast = gsettings(GNOME_A11Y, "high-contrast").and_then(|t| parse_bool(&t));
    }
    if prefs.reduced_motion.is_none() {
        prefs.reduced_motion = gsettings(GNOME_INTERFACE, "enable-animations")
            .and_then(|text| parse_bool(&text))
            .map(|enabled| !enabled);
    }
    if prefs.text_scale.is_none() {
        prefs.text_scale = gsettings(GNOME_INTERFACE, "text-scaling-factor")
            .and_then(|text| parse_text_scale(&text));
    }
}

/// Subscription to `SettingChanged`; dropping it ends the portal thread.
#[derive(Debug)]
struct PortalSubscription {
    _watch: dbus::Watch,
}

impl PreferencesSubscription for PortalSubscription {}

impl SystemPreferencesProvider for LinuxPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        let portal = dbus::read_settings(&NAMESPACES);
        let has_gsettings = on_path("gsettings");
        if portal.is_none() && !has_gsettings {
            return Err(PlatformError::Failed(
                "no settings portal and no gsettings; could not read the preferences".into(),
            ));
        }
        let mut prefs = portal.as_ref().map(from_portal).unwrap_or_default();
        if has_gsettings {
            fill_from_gsettings(&mut prefs);
        }
        Ok(prefs)
    }

    fn subscribe(
        &self,
        _window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        let watch = dbus::watch_settings(is_watched, wake)?;
        Ok(Box::new(PortalSubscription { _watch: watch }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ns: &str, key: &str, value: Setting) -> (String, String, Setting) {
        (ns.to_owned(), key.to_owned(), value)
    }

    #[test]
    fn portal_scheme_values_map_to_light_and_dark() {
        assert_eq!(scheme_from_portal(1), Some(ColorScheme::Dark));
        assert_eq!(scheme_from_portal(0), Some(ColorScheme::Light));
        assert_eq!(scheme_from_portal(7), None);
    }

    #[test]
    fn accent_needs_three_components_in_range() {
        assert_eq!(
            accent_from_portal(&Setting::Doubles(vec![0.0, 0.5, 1.0])),
            Some([0, 128, 255])
        );
        assert_eq!(
            accent_from_portal(&Setting::Doubles(vec![-1.0, -1.0, -1.0])),
            None
        );
        assert_eq!(accent_from_portal(&Setting::Doubles(vec![1.0, 1.0])), None);
        assert_eq!(accent_from_portal(&Setting::Uint(1)), None);
    }

    #[test]
    fn portal_settings_become_preferences() {
        let settings = vec![
            entry(APPEARANCE, "color-scheme", Setting::Uint(1)),
            entry(
                APPEARANCE,
                "accent-color",
                Setting::Doubles(vec![1.0, 0.0, 0.0]),
            ),
            entry(APPEARANCE, "contrast", Setting::Uint(0)),
            entry(GNOME_INTERFACE, "enable-animations", Setting::Bool(false)),
            entry(
                GNOME_INTERFACE,
                "text-scaling-factor",
                Setting::Double(1.25),
            ),
        ];
        let prefs = from_portal(&settings);
        assert_eq!(prefs.color_scheme, Some(ColorScheme::Dark));
        assert_eq!(prefs.accent, Some([255, 0, 0]));
        assert_eq!(prefs.high_contrast, Some(false));
        assert_eq!(prefs.reduced_motion, Some(true));
        assert_eq!(prefs.text_scale, Some(1.25));
        assert_eq!(prefs.transparency, None);
    }

    #[test]
    fn gnome_namespace_backs_up_the_appearance_namespace() {
        let settings = vec![
            entry(
                GNOME_INTERFACE,
                "color-scheme",
                Setting::Text("prefer-dark".into()),
            ),
            entry(GNOME_A11Y, "high-contrast", Setting::Bool(true)),
            entry(APPEARANCE, "reduced-motion", Setting::Uint(0)),
            entry(GNOME_INTERFACE, "enable-animations", Setting::Bool(false)),
            entry(
                GNOME_INTERFACE,
                "text-scaling-factor",
                Setting::Double(40.0),
            ),
        ];
        let prefs = from_portal(&settings);
        assert_eq!(prefs.color_scheme, Some(ColorScheme::Dark));
        assert_eq!(prefs.high_contrast, Some(true));
        // The portal's `reduced-motion` wins over `enable-animations`.
        assert_eq!(prefs.reduced_motion, Some(false));
        assert_eq!(prefs.text_scale, None);
        assert_eq!(from_portal(&Vec::new()), SystemPreferences::default());
    }

    #[test]
    fn only_preference_keys_wake_the_host() {
        assert!(is_watched(APPEARANCE, "color-scheme"));
        assert!(is_watched(GNOME_INTERFACE, "text-scaling-factor"));
        assert!(is_watched(GNOME_INTERFACE, "gtk-theme"));
        assert!(!is_watched(GNOME_INTERFACE, "clock-format"));
        assert!(!is_watched("org.kde.kdeglobals.General", "color-scheme"));
    }

    #[test]
    fn gsettings_values_parse() {
        assert_eq!(
            scheme_from_gsettings("'prefer-dark'\n"),
            Some(ColorScheme::Dark)
        );
        assert_eq!(scheme_from_gsettings("'default'"), Some(ColorScheme::Light));
        assert_eq!(parse_bool("false\n"), Some(false));
        assert_eq!(parse_bool("talvez"), None);
        assert_eq!(parse_text_scale("1.25\n"), Some(1.25));
        assert_eq!(parse_text_scale("40.0"), None);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn subscribing_outside_linux_is_honestly_unsupported() {
        let result = LinuxPlatform.subscribe(1, std::sync::Arc::new(|| {}));
        assert!(result.is_err_and(|e| e.is_unsupported()));
    }
}

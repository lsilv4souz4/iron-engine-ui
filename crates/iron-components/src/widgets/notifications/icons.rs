//! Toast icon and colors by severity.

use super::*;

/// Vector icon of the toast of this severity.
pub(super) fn toast_icon(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => Md3IconPaths::INFO,
        Severity::Success => Md3IconPaths::CHECK,
        Severity::Warning => Md3IconPaths::WARNING,
        Severity::Error => Md3IconPaths::ERROR,
    }
}

/// (container, content, action) of the toast of this severity.
pub fn toast_colors(severity: Severity, s: &DynamicScheme) -> (Argb, Argb, Argb) {
    match severity {
        Severity::Info | Severity::Success => {
            (s.inverse_surface, s.inverse_on_surface, s.inverse_primary)
        }
        Severity::Warning => (
            s.tertiary_container,
            s.on_tertiary_container,
            s.on_tertiary_container,
        ),
        Severity::Error => (
            s.error_container,
            s.on_error_container,
            s.on_error_container,
        ),
    }
}

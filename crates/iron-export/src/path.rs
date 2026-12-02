//! Paths inside a package.
//!
//! Every format here keeps its files in a ZIP, and the stores read the
//! names back in their own ways (OPC part names for MSIX, plain ZIP names
//! for Android, file system paths on Apple devices). One conservative rule
//! fits them all: `/`-separated segments of ASCII letters, digits, `-`,
//! `_`, `.` and `~`; no empty, `.` or `..` segment, and no segment ending in
//! a dot (Windows drops it). Anything else is refused instead of escaped,
//! so a name never means two different files.

use crate::ExportError;

/// Longest path accepted (bytes).
const MAX_PATH: usize = 260;

/// Checks a package path such as `Assets/Logo.png`.
pub(crate) fn check(field: &'static str, path: &str) -> Result<(), ExportError> {
    if path.is_empty() {
        return Err(ExportError::invalid(field, "empty path"));
    }
    if path.len() > MAX_PATH {
        return Err(ExportError::invalid(
            field,
            format!("{path:?} is longer than {MAX_PATH} bytes"),
        ));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ExportError::invalid(
                field,
                format!("{path:?} has an empty, \".\" or \"..\" segment"),
            ));
        }
        if segment.ends_with('.') {
            return Err(ExportError::invalid(
                field,
                format!("{path:?}: a segment ends with a dot"),
            ));
        }
        if let Some(c) = segment
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~')))
        {
            return Err(ExportError::invalid(
                field,
                format!(
                    "{path:?} has {c:?}; use ASCII letters, digits, '-', '_', '.', '~' and '/'"
                ),
            ));
        }
    }
    Ok(())
}

/// The extension of the last segment, lowercase (`None` without a dot).
pub(crate) fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{check, extension};

    #[test]
    fn safe_paths_pass_and_the_rest_is_refused() {
        for ok in [
            "a",
            "Assets/Logo.png",
            "lib/arm64-v8a/libx.so",
            "a~b/c_d-e.f",
        ] {
            assert!(check("path", ok).is_ok(), "{ok}");
        }
        for bad in [
            "", "/a", "a/", "a//b", "./a", "a/../b", "a b", "a\\b", "dir./x", "é", "a%20b",
        ] {
            assert!(check("path", bad).is_err(), "{bad:?}");
        }
        assert!(check("path", &"a".repeat(261)).is_err());
    }

    #[test]
    fn extension_is_lowercase_and_needs_a_stem() {
        assert_eq!(extension("Assets/Logo.PNG").as_deref(), Some("png"));
        assert_eq!(extension("a.b/c"), None);
        assert_eq!(extension(".hidden"), None);
        assert_eq!(extension("x.tar.gz").as_deref(), Some("gz"));
    }
}

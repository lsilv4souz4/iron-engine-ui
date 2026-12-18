//! The one error type of the exporters.

use std::fmt;

/// Why a package could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportError {
    /// A value breaks the rules of the format: which field and why.
    Invalid {
        /// The builder field (`"identity name"`, `"version code"`, ...).
        field: &'static str,
        /// What is wrong, with the offending value.
        reason: String,
    },
    /// A required value was not given.
    Missing(&'static str),
    /// An image could not be read or written.
    Image(String),
    /// The format is described but not built yet.
    Unsupported {
        /// The format (`"IPA"`, `"macOS .app"`, ...).
        format: &'static str,
        /// What is missing before it can be built.
        missing: &'static str,
    },
}

impl ExportError {
    pub(crate) fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            reason: reason.into(),
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { field, reason } => write!(f, "invalid {field}: {reason}"),
            Self::Missing(field) => write!(f, "missing {field}"),
            Self::Image(reason) => write!(f, "image: {reason}"),
            Self::Unsupported { format, missing } => {
                write!(f, "{format} is not built yet: {missing}")
            }
        }
    }
}

impl std::error::Error for ExportError {}

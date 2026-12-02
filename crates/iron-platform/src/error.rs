//! Common error of all platform contracts.

/// Failure of a platform operation. `Unsupported` is the honest answer
/// of stubs: it never fakes success nor returns invented data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// The platform does not implement this feature (yet).
    Unsupported {
        /// Name of the feature, for example `"clipboard"`.
        feature: &'static str,
        /// Name of the platform, for example `"linux"`.
        platform: &'static str,
    },
    /// Input rejected before reaching the system (URL, storage key...).
    InvalidInput(String),
    /// The system answered with an error.
    Failed(String),
}

impl PlatformError {
    /// Shortcut for the stubs' error.
    pub fn unsupported(feature: &'static str, platform: &'static str) -> Self {
        Self::Unsupported { feature, platform }
    }

    /// `true` when the feature simply does not exist on this platform.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported { .. })
    }

    /// Stable, machine-readable code of the variant: `"unsupported"`,
    /// `"invalid_input"` or `"failed"`.
    ///
    /// The `Display` text and the detail strings are technical English for
    /// logs and bug reports and may change between versions. An app that
    /// shows a platform failure to its users translates by this code (one
    /// entry per code in its own string table) and keeps the English detail
    /// for logs. Codes never change meaning; a new variant gets a new code.
    ///
    /// ```
    /// use iron_platform::PlatformError;
    /// let error = PlatformError::unsupported("clipboard", "linux");
    /// assert_eq!(error.code(), "unsupported");
    /// assert_eq!(PlatformError::Failed("x".into()).code(), "failed");
    /// ```
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported { .. } => "unsupported",
            Self::InvalidInput(_) => "invalid_input",
            Self::Failed(_) => "failed",
        }
    }
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported { feature, platform } => {
                write!(f, "{feature} is not supported on {platform}")
            }
            Self::InvalidInput(why) => write!(f, "invalid input: {why}"),
            Self::Failed(why) => write!(f, "platform failure: {why}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Default result of the contracts.
pub type PlatformResult<T> = Result<T, PlatformError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_its_own_stable_code() {
        let codes = [
            PlatformError::unsupported("clipboard", "linux").code(),
            PlatformError::InvalidInput("empty path".into()).code(),
            PlatformError::Failed("CoInitializeEx failed".into()).code(),
        ];
        assert_eq!(codes, ["unsupported", "invalid_input", "failed"]);
    }

    #[test]
    fn the_code_ignores_the_detail_text() {
        assert_eq!(
            PlatformError::Failed("a".into()).code(),
            PlatformError::Failed("b".into()).code()
        );
    }
}

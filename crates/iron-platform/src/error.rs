//! Common error of all platform contracts.

use std::error::Error;
use std::sync::Arc;

/// Failure of a platform operation. `Unsupported` is the honest answer
/// of stubs: it never fakes success nor returns invented data.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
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
    /// The system answered with an error the platform crate only has as
    /// text.
    Failed(String),
    /// The system answered with an error the platform crate names (for
    /// example `iron_platform_windows::WindowPresentError::Os { call, code }`).
    /// The named error is kept whole: [`downcast_ref`](Self::downcast_ref)
    /// and [`source`](std::error::Error::source) reach it.
    System(SystemError),
}

/// A named error of a platform crate, carried whole by
/// [`PlatformError::System`].
///
/// Clones share the error. Two values are equal only when they share it
/// (a clone of the same failure); compare the named error itself through
/// [`downcast_ref`](Self::downcast_ref).
/// ```
/// use iron_platform::{PlatformError, SystemError};
///
/// #[derive(Debug, PartialEq)]
/// struct DialogGone(u32);
/// impl std::fmt::Display for DialogGone {
///     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
///         write!(f, "dialog gone ({})", self.0)
///     }
/// }
/// impl std::error::Error for DialogGone {}
///
/// let error = PlatformError::system(DialogGone(1400));
/// assert_eq!(error.downcast_ref::<DialogGone>(), Some(&DialogGone(1400)));
/// assert_eq!(error.code(), "system");
/// assert_eq!(error.to_string(), "platform failure: dialog gone (1400)");
/// ```
#[derive(Clone)]
pub struct SystemError(Arc<dyn Error + Send + Sync + 'static>);

impl SystemError {
    /// Wraps a named error of a platform crate.
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Arc::new(error))
    }

    /// The named error.
    pub fn get(&self) -> &(dyn Error + Send + Sync + 'static) {
        &*self.0
    }

    /// The named error as `T`, when it is one.
    pub fn downcast_ref<T: Error + 'static>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
}

impl std::fmt::Debug for SystemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}

impl std::fmt::Display for SystemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&*self.0, f)
    }
}

impl PartialEq for SystemError {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SystemError {}

impl Error for SystemError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.get())
    }
}

impl PlatformError {
    /// Shortcut for the stubs' error.
    pub fn unsupported(feature: &'static str, platform: &'static str) -> Self {
        Self::Unsupported { feature, platform }
    }

    /// A named error of a platform crate ([`PlatformError::System`]).
    pub fn system(error: impl Error + Send + Sync + 'static) -> Self {
        Self::System(SystemError::new(error))
    }

    /// The named error of a [`PlatformError::System`] as `T`, when it is
    /// one; `None` for the other variants.
    pub fn downcast_ref<T: Error + 'static>(&self) -> Option<&T> {
        match self {
            Self::System(error) => error.downcast_ref::<T>(),
            _ => None,
        }
    }

    /// `true` when the feature simply does not exist on this platform.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported { .. })
    }

    /// Stable, machine-readable code of the variant: `"unsupported"`,
    /// `"invalid_input"`, `"failed"` or `"system"`.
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
            Self::System(_) => "system",
        }
    }
}

/// A failure the platform crate only has as text (`Failed`).
impl From<String> for PlatformError {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// A failure the platform crate only has as text (`Failed`).
impl From<&str> for PlatformError {
    fn from(why: &str) -> Self {
        Self::Failed(why.to_owned())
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
            Self::System(error) => write!(f, "platform failure: {error}"),
        }
    }
}

impl Error for PlatformError {
    /// The named error of [`PlatformError::System`] (not its wrapper).
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::System(error) => Some(error.get()),
            _ => None,
        }
    }
}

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
            PlatformError::system(std::io::Error::other("denied")).code(),
        ];
        assert_eq!(codes, ["unsupported", "invalid_input", "failed", "system"]);
    }

    #[test]
    fn a_system_error_keeps_the_named_cause_reachable() {
        let error = PlatformError::system(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied",
        ));
        let named = error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind);
        assert_eq!(named, Some(std::io::ErrorKind::PermissionDenied));
        let source = error
            .source()
            .and_then(|s| s.downcast_ref::<std::io::Error>());
        assert!(source.is_some(), "source() is the named error, not a text");
        assert_eq!(error.to_string(), "platform failure: denied");
        assert_eq!(error.clone(), error, "a clone shares the cause");
        assert_ne!(
            error,
            PlatformError::system(std::io::Error::other("denied"))
        );
        assert_eq!(
            PlatformError::Failed("x".into())
                .downcast_ref::<std::io::Error>()
                .map(|_| ()),
            None
        );
    }

    #[test]
    fn the_code_ignores_the_detail_text() {
        assert_eq!(
            PlatformError::Failed("a".into()).code(),
            PlatformError::Failed("b".into()).code()
        );
    }
}

//! Open a validated URL in the default application, through `NSWorkspace`.

use crate::MacPlatform;
use iron_platform::{PlatformError, PlatformResult, UrlOpener};

impl UrlOpener for MacPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        // `open_url` already allowed only http, https and mailto.
        #[cfg(target_os = "macos")]
        {
            crate::native::workspace::open_url(url)
                .then_some(())
                .ok_or_else(|| PlatformError::Failed(format!("the system did not open {url}")))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = url;
            Err(PlatformError::unsupported("open URL", "macos"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_urls_never_reach_the_system() {
        assert!(matches!(
            MacPlatform.open_url("file:///etc/passwd"),
            Err(PlatformError::InvalidInput(_))
        ));
        assert!(matches!(
            MacPlatform.open_url("https://user:pw@example.com"),
            Err(PlatformError::InvalidInput(_))
        ));
    }
}

//! Open a validated URL in the default application, with `xdg-open`.

use crate::system::run;
use crate::LinuxPlatform;
use iron_platform::{PlatformError, PlatformResult, UrlOpener};

impl UrlOpener for LinuxPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        // `open_url` already allowed only http, https and mailto; the scheme
        // at the start keeps the value from being read as an option.
        if run("xdg-open", &[url])?.success {
            Ok(())
        } else {
            Err(PlatformError::Failed(
                "xdg-open exited with an error".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_urls_never_reach_the_system() {
        assert!(matches!(
            LinuxPlatform.open_url("file:///etc/passwd"),
            Err(PlatformError::InvalidInput(_))
        ));
        assert!(matches!(
            LinuxPlatform.open_url("javascript:alert(1)"),
            Err(PlatformError::InvalidInput(_))
        ));
    }
}

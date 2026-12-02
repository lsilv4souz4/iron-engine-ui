//! Open URLs in the default application, only `http`, `https` and `mailto`.

use crate::{PlatformError, PlatformResult};

/// Opens `url` in the default browser or email client. Callers use
/// [`open_url`](Self::open_url), which runs [`validate_url`] and only then
/// calls [`open_validated`](Self::open_validated): an implementation cannot
/// forget the check, because it never writes `open_url`.
pub trait UrlOpener: Send + Sync {
    /// Validates `url` ([`validate_url`]) and opens it in the system's default
    /// application. Do not override: a forbidden URL must never reach
    /// [`open_validated`](Self::open_validated).
    fn open_url(&self, url: &str) -> PlatformResult<()> {
        validate_url(url)?;
        self.open_validated(url)
    }

    /// Opens a `url` that already passed [`validate_url`] (scheme `http`,
    /// `https` or `mailto`, no credentials, no control characters). Only
    /// [`open_url`](Self::open_url) calls it.
    ///
    /// `Ok(())` means the request was handed to the system. On the systems
    /// that answer later (the browser, iOS) it does not mean something opened.
    fn open_validated(&self, url: &str) -> PlatformResult<()>;
}

/// Checks whether `url` may be opened: scheme `http`, `https`, `mailto` or `tel`
/// (case-insensitive), no spaces or control characters, non-empty host and
/// no embedded credentials for http(s), a telephone number for tel.
pub fn validate_url(url: &str) -> PlatformResult<()> {
    let reject = |why: &str| Err(PlatformError::InvalidInput(why.into()));
    if url.is_empty() || url.len() > 8192 {
        return reject("empty or too long URL");
    }
    if url.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '}' | '|')
    }) {
        return reject("URL contains spaces or invalid control characters");
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return reject("URL without a scheme");
    };
    let mut chars = scheme.chars();
    let well_formed = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !well_formed {
        return reject("malformed URL scheme");
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let Some(after) = rest.strip_prefix("//") else {
                return reject("http(s) URL without an authority");
            };
            let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
            if authority.contains('@') {
                return reject("URL with embedded credentials is not allowed");
            }
            // "[::1]:8080" keeps the IPv6 literal; otherwise the host ends at the port.
            let host = if let Some(literal) = authority.strip_prefix('[') {
                literal.split(']').next().unwrap_or_default()
            } else {
                authority.split(':').next().unwrap_or_default()
            };
            if host.is_empty() {
                return reject("URL without a host");
            }
            Ok(())
        }
        "mailto" if !rest.is_empty() => Ok(()),
        "mailto" => reject("mailto without a recipient"),
        // A telephone number (RFC 3966 shape): digits with visual separators
        // and parameters such as `;ext=`. No `//`, no spaces: a number only.
        "tel"
            if rest.chars().any(|c| c.is_ascii_digit())
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.()*#;=".contains(c)) =>
        {
            Ok(())
        }
        "tel" => reject("tel without a telephone number"),
        _ => reject("scheme not allowed: use http, https, mailto or tel"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_http_https_and_mailto() {
        for allowed in [
            "https://example.com",
            "http://example.com/a?b=c#d",
            "HTTP://EXAMPLE.COM",
            "https://[::1]:8080/",
            "mailto:someone@example.com",
        ] {
            assert!(validate_url(allowed).is_ok(), "{allowed}");
        }
        for rejected in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            " http://example.com",
            "https://user:pw@example.com",
            "https://",
            "mailto:",
            "ms-settings:privacy",
            "C:\\Windows\\notepad.exe",
            "",
            "1http://example.com",
        ] {
            assert!(validate_url(rejected).is_err(), "{rejected:?}");
        }
    }

    #[test]
    fn accepts_tel_numbers_and_rejects_the_rest_of_tel() {
        for allowed in [
            "tel:+5511999999999",
            "TEL:+1-201-555-0123",
            "tel:+1(201)555.0123;ext=45",
        ] {
            assert!(validate_url(allowed).is_ok(), "{allowed}");
        }
        for rejected in [
            "tel:",
            "tel:abc",
            "tel://+5511999999999",
            "tel:+55 11 9999",
            "tel:++",
            "tel:+5511999999999\n",
        ] {
            assert!(validate_url(rejected).is_err(), "{rejected:?}");
        }
    }

    /// Implementer that only writes `open_validated`, counting its calls.
    #[derive(Default)]
    struct OnlyValidated(std::sync::atomic::AtomicUsize);
    impl UrlOpener for OnlyValidated {
        fn open_validated(&self, _url: &str) -> PlatformResult<()> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn open_url_validates_before_an_implementer_runs() {
        let opener = OnlyValidated::default();
        for forbidden in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "",
            "https://u:p@h",
        ] {
            assert!(
                matches!(
                    opener.open_url(forbidden),
                    Err(PlatformError::InvalidInput(_))
                ),
                "{forbidden:?}"
            );
        }
        assert_eq!(opener.0.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(opener.open_url("https://example.com").is_ok());
        assert_eq!(opener.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}

//! Cryptographically secure random bytes from the operating system.
//!
//! A secret (the MCP session token) must not come from a generator the
//! standard library only promises to be unpredictable for hash maps. Each
//! family has its own source: Windows `BCryptGenRandom`, the browser's
//! `crypto.getRandomValues`, and on every Unix-like system (Linux, macOS,
//! iOS, Android) the kernel's `/dev/urandom`, read here. The one place that
//! picks among them is `iron_platform_detect::secure_random`.

use crate::{PlatformError, PlatformResult};

/// Fills `out` from `/dev/urandom`, the kernel's generator on every Unix-like
/// system. Fails (never fills with something weaker) where there is no such
/// device: Windows and the browser have their own sources.
pub fn fill_from_dev_urandom(out: &mut [u8]) -> PlatformResult<()> {
    use std::io::Read;
    let failed = |e: std::io::Error| PlatformError::Failed(format!("/dev/urandom: {e}"));
    std::fs::File::open("/dev/urandom")
        .map_err(failed)?
        .read_exact(out)
        .map_err(failed)
}

/// Lowercase hex of `bytes` (a token is text).
pub fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, b| {
            let _ = write!(text, "{b:02x}");
            text
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unix_source_fills_with_different_bytes_each_time() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        if std::path::Path::new("/dev/urandom").exists() {
            assert!(fill_from_dev_urandom(&mut a).is_ok());
            assert!(fill_from_dev_urandom(&mut b).is_ok());
            assert_ne!(a, b);
            assert_ne!(a, [0u8; 32]);
        } else {
            // Windows and the browser: an honest error, never weak bytes.
            assert!(fill_from_dev_urandom(&mut a).is_err());
            assert_eq!(a, [0u8; 32]);
        }
    }

    #[test]
    fn hex_is_two_lowercase_digits_a_byte() {
        assert_eq!(to_hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
        assert_eq!(to_hex(&[]), "");
    }
}

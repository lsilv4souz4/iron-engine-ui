//! Asset integrity: every file listed in `provenance.json` must match its
//! recorded size and SHA-256. Catches local edits, partial downloads and
//! line-ending conversion on checkout (see `.gitattributes`).
//!
//! `sha2` is a dev-dependency only; it never reaches the product binary.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Minimal reader for the fixed shape of provenance.json: the value that
/// follows `"key":` inside one asset object, as a string or a number.
fn field<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    let start = object.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = object[start..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next()
    } else {
        rest.split([',', '}', '\n']).next().map(str::trim)
    }
}

fn assets_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/material-symbols")
}

#[test]
fn every_asset_matches_recorded_size_and_sha256() -> Result<(), String> {
    let dir = assets_dir();
    let manifest = std::fs::read_to_string(dir.join("provenance.json"))
        .map_err(|e| format!("provenance.json: {e}"))?;
    let assets = manifest
        .split_once("\"assets\"")
        .ok_or("provenance.json has no assets list")?
        .1;
    let mut checked = 0;
    for object in assets.split('{').skip(1) {
        let file = field(object, "file").ok_or("asset without file")?;
        let bytes: usize = field(object, "bytes")
            .and_then(|b| b.parse().ok())
            .ok_or_else(|| format!("{file}: invalid bytes"))?;
        let expected = field(object, "sha256").ok_or_else(|| format!("{file}: no sha256"))?;
        // The full fonts live in the style's own package.
        let path = match file.strip_suffix(".ttf") {
            Some(style) => Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../md3-icons-{}/assets", style.to_lowercase()))
                .join(file),
            None => dir.join(file),
        };
        let data = std::fs::read(&path).map_err(|e| format!("{file}: {e}"))?;
        assert_eq!(
            data.len(),
            bytes,
            "{file}: size differs from provenance.json"
        );
        assert_eq!(
            sha256_hex(&data),
            expected,
            "{file}: SHA-256 differs from provenance.json"
        );
        checked += 1;
    }
    assert!(
        checked >= 6,
        "expected at least 6 assets, checked {checked}"
    );
    Ok(())
}

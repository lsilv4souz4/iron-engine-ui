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

fn assets_dir(family: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(family)
}

fn check(family: &str) -> Result<(), String> {
    let dir = assets_dir(family);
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
        let data = std::fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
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
        checked == 2,
        "{family}: expected 2 assets, checked {checked}"
    );
    Ok(())
}

#[test]
fn geist_assets_match_recorded_size_and_sha256() -> Result<(), String> {
    check("geist")
}

#[test]
fn roboto_assets_match_recorded_size_and_sha256() -> Result<(), String> {
    check("roboto")
}

/// Outcome of comparing one embedded family with `provenance.json`.
#[derive(Debug, PartialEq, Eq)]
enum EmbeddedCheck {
    Verified,
    /// The family's feature is off: nothing is embedded, so nothing was compared.
    NotVerified,
}

fn recorded_font_size(family: &str, file: &str) -> Result<usize, String> {
    let manifest = std::fs::read_to_string(assets_dir(family).join("provenance.json"))
        .map_err(|e| format!("provenance.json: {e}"))?;
    let at = manifest
        .find(&format!("\"file\": \"{file}\""))
        .ok_or_else(|| format!("{file}: missing from provenance.json"))?;
    field(&manifest[at..], "bytes")
        .and_then(|b| b.parse().ok())
        .ok_or_else(|| format!("{file}: invalid bytes"))
}

fn check_embedded(
    embedded: Option<&'static [u8]>,
    family: &str,
    file: &str,
) -> Result<EmbeddedCheck, String> {
    let Some(bytes) = embedded else {
        eprintln!("NOT VERIFIED: feature `{family}` is off, no embedded bytes to compare");
        return Ok(EmbeddedCheck::NotVerified);
    };
    let recorded = recorded_font_size(family, file)?;
    assert_eq!(
        bytes.len(),
        recorded,
        "{file}: embedded size != provenance.json"
    );
    Ok(EmbeddedCheck::Verified)
}

#[test]
fn enabled_features_embed_the_recorded_bytes() -> Result<(), String> {
    let geist = check_embedded(md3_fonts::geist(), "geist", "Geist-Variable.ttf")?;
    let roboto = check_embedded(md3_fonts::roboto(), "roboto", "Roboto-Variable.ttf")?;
    assert_eq!(
        geist,
        if cfg!(feature = "geist") {
            EmbeddedCheck::Verified
        } else {
            EmbeddedCheck::NotVerified
        },
        "geist: result must say whether the check ran"
    );
    assert_eq!(
        roboto,
        if cfg!(feature = "roboto") {
            EmbeddedCheck::Verified
        } else {
            EmbeddedCheck::NotVerified
        },
        "roboto: result must say whether the check ran"
    );
    Ok(())
}

/// Version string (name ID 5) from the TTF `name` table, UTF-16BE or ASCII.
fn ttf_version_string(data: &[u8]) -> Option<String> {
    let be16 = |at: usize| -> Option<usize> {
        let [hi, lo] = *data.get(at..at + 2)? else {
            return None;
        };
        Some(usize::from(hi) << 8 | usize::from(lo))
    };
    let tables = be16(4)?;
    let name_offset = (0..tables).find_map(|i| {
        let rec = 12 + i * 16;
        if data.get(rec..rec + 4)? != b"name" {
            return None;
        }
        Some(be16(rec + 8)? << 16 | be16(rec + 10)?)
    })?;
    let count = be16(name_offset + 2)?;
    let storage = name_offset + be16(name_offset + 4)?;
    (0..count).find_map(|i| {
        let rec = name_offset + 6 + i * 12;
        if be16(rec + 6)? != 5 {
            return None;
        }
        let (platform, len, off) = (be16(rec)?, be16(rec + 8)?, be16(rec + 10)?);
        let raw = data.get(storage + off..storage + off + len)?;
        Some(if platform == 3 || platform == 0 {
            raw.as_chunks::<2>()
                .0
                .iter()
                .filter_map(|&[hi, lo]| char::from_u32(u32::from(hi) << 8 | u32::from(lo)))
                .collect()
        } else {
            raw.iter().map(|&b| char::from(b)).collect()
        })
    })
}

#[test]
fn roboto_ttf_name_table_version_is_recorded() -> Result<(), String> {
    let data = std::fs::read(assets_dir("roboto").join("Roboto-Variable.ttf"))
        .map_err(|e| e.to_string())?;
    let version = ttf_version_string(&data).ok_or("no version in the name table")?;
    eprintln!("Roboto name-table version: {version}");
    assert!(
        version.contains("3.015"),
        "lib.rs and README say Roboto 3.015; the TTF says: {version}"
    );
    Ok(())
}

/// Every `url` must point at the recorded `revision`, never at a moving
/// branch: re-downloading must give back the same bytes.
fn check_urls_are_pinned(family: &str) -> Result<(), String> {
    let manifest = std::fs::read_to_string(assets_dir(family).join("provenance.json"))
        .map_err(|e| format!("provenance.json: {e}"))?;
    let revision = field(&manifest, "revision").ok_or("provenance.json has no revision")?;
    if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "{family}: revision is not a full commit: {revision}"
        ));
    }
    let assets = manifest
        .split_once("\"assets\"")
        .ok_or("provenance.json has no assets list")?
        .1;
    let mut urls = 0;
    for object in assets.split('{').skip(1) {
        let url = field(object, "url").ok_or("asset without url")?;
        if url.contains("/main/") || url.contains("/master/") {
            return Err(format!("{family}: url follows a moving branch: {url}"));
        }
        if !url.contains(&format!("/{revision}/")) {
            return Err(format!(
                "{family}: url does not contain the revision {revision}: {url}"
            ));
        }
        urls += 1;
    }
    if urls == 2 {
        Ok(())
    } else {
        Err(format!("{family}: expected 2 urls, read {urls}"))
    }
}

#[test]
fn geist_urls_are_pinned_to_the_recorded_revision() -> Result<(), String> {
    check_urls_are_pinned("geist")
}

#[test]
fn roboto_urls_are_pinned_to_the_recorded_revision() -> Result<(), String> {
    check_urls_are_pinned("roboto")
}

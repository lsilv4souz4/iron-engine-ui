//! Release guard for the winit copy (`third_party/winit`, published as
//! `iron-engine-winit`). The workspace builds it by path, so the tests never
//! see the copy that crates.io holds: a change to its source that ships in
//! the other crates without a new `iron-engine-winit` breaks every build from
//! crates.io while every local check passes.
//!
//! [`PUBLISHED`] is the version last published and a hash of its source. If
//! the source changes while the version is still that one, this fails: bump
//! the version (and the `version =` of the crates that depend on it), publish
//! it, then record the new pair here.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

/// The last published `iron-engine-winit`: version and source hash.
const PUBLISHED: (&str, u64) = ("0.30.15", 0x3c4e_6f27_c2d2_4550);

/// 64-bit FNV-1a.
fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Hash of `src/` and `build.rs`, with line endings normalized so a Windows
/// checkout and a Unix one agree.
fn source_hash(root: &Path) -> u64 {
    let mut files = Vec::new();
    collect(&root.join("src"), &mut files);
    files.push(root.join("build.rs"));
    let mut named: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|path| {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            (rel, path)
        })
        .collect();
    named.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for (rel, path) in named {
        let bytes = std::fs::read(&path).unwrap_or_default();
        let text: Vec<u8> = bytes
            .windows(2)
            .filter(|pair| pair != b"\r\n")
            .filter_map(|pair| pair.first().copied())
            .chain(bytes.last().copied())
            .collect();
        fnv(&mut hash, rel.as_bytes());
        fnv(&mut hash, &[0]);
        fnv(&mut hash, &text);
        fnv(&mut hash, &[0]);
    }
    hash
}

fn manifest_version(root: &Path) -> String {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    manifest
        .lines()
        .find_map(|line| {
            let rest = line.trim().strip_prefix("version = \"")?;
            Some(rest.trim_end_matches('"').to_owned())
        })
        .unwrap_or_default()
}

#[test]
fn winit_copy_source_matches_its_published_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/winit");
    let version = manifest_version(&root);
    let hash = source_hash(&root);
    let (published, published_hash) = PUBLISHED;
    if version != published {
        // Bumped and not yet recorded: the release step records the pair.
        return;
    }
    assert_eq!(
        hash, published_hash,
        "third_party/winit changed since iron-engine-winit {published} was published \
         (source hash {hash:#018x}): bump its version and the `version =` of the crates \
         that depend on it, publish it, then set PUBLISHED to the new pair"
    );
}

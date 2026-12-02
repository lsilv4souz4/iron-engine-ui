#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `write_private_file` gives the file to its owner alone. On Windows
//! the DACL is protected and has one entry, the current user (the data
//! folder's inherited list also lets the administrators and the system in);
//! a file that already existed with a wider list is replaced.
#![cfg(target_os = "windows")]

use iron_platform_detect::write_private_file;
use iron_platform_windows::{file_access_sddl, private_file_sddl};

#[test]
fn a_private_file_on_windows_is_open_to_its_owner_only() -> std::io::Result<()> {
    let folder = std::env::temp_dir().join(format!("iron-r65-private-{}", std::process::id()));
    let path = folder.join("deep").join("mcp-token");
    let expected = private_file_sddl().expect("the user's SID");
    write_private_file(&path, b"first")?;
    assert_eq!(file_access_sddl(&path)?, expected);
    assert_eq!(std::fs::read(&path)?, b"first");
    // A file with the inherited (wider) list is replaced, not reused.
    std::fs::remove_file(&path)?;
    std::fs::write(&path, b"wide open")?;
    assert_ne!(file_access_sddl(&path)?, expected);
    write_private_file(&path, b"second")?;
    assert_eq!(file_access_sddl(&path)?, expected);
    assert_eq!(std::fs::read(&path)?, b"second");
    // No temporary file is left next to it.
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())?
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("mcp-token")]);
    std::fs::remove_dir_all(&folder)
}

/// A private file is read; one with the inherited (wider) list,
/// which another account of the machine could have written, is refused; a
/// missing one is `None`.
#[test]
fn only_a_private_file_is_read_back() -> std::io::Result<()> {
    use iron_platform_detect::read_private_file;
    let folder = std::env::temp_dir().join(format!("iron-e16-private-{}", std::process::id()));
    let path = folder.join("pipeline-cache").join("key");
    assert_eq!(read_private_file(&path)?, None);
    write_private_file(&path, b"cache")?;
    assert_eq!(read_private_file(&path)?.as_deref(), Some(&b"cache"[..]));
    std::fs::remove_file(&path)?;
    std::fs::write(&path, b"planted")?;
    let refused = read_private_file(&path);
    assert_eq!(
        refused.err().map(|e| e.kind()),
        Some(std::io::ErrorKind::PermissionDenied)
    );
    std::fs::remove_dir_all(&folder)
}

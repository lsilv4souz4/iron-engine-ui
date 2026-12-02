//! A file only its owner can read: the session token of an MCP server that a
//! local AI model reads. Plain `std`, no FFI.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Writes `bytes` to `path` (its folders are created), replacing what was
/// there, in a file that only its owner can read or write: it is created
/// with mode 0600, so no other user sees it even for an instant, and a file
/// that existed with a wider mode is narrowed.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_readable_only_by_its_owner_even_when_it_existed() -> std::io::Result<()> {
        let folder = std::env::temp_dir().join(format!("iron-private-file-{}", std::process::id()));
        let path = folder.join("deep").join("token");
        write_private_file(&path, b"first")?;
        let mode = |p: &Path| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o777);
        assert_eq!(mode(&path)?, 0o600);
        // A file somebody made wide open is narrowed, and replaced.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
        write_private_file(&path, b"second")?;
        assert_eq!(mode(&path)?, 0o600);
        assert_eq!(std::fs::read(&path)?, b"second");
        std::fs::remove_dir_all(&folder)
    }
}

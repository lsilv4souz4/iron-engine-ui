//! File references that survive a change of storage.
//!
//! An absolute path breaks when the system moves the file: the
//! app container on iOS changes after a reinstall, an Android content URI
//! loses its permission, the user moves a folder on desktop. The app stores a
//! [`FileRef`] (known path + opaque platform token) and, when opening the
//! project, asks the installed [`FileRefResolver`] to resolve it.
//!
//! The rule is common and lives here; the "how" belongs to the platform. The default
//! ([`PathResolver`]) only checks the path; iOS installs a resolver that
//! creates and resolves *bookmarks*, without the core knowing iOS paths.
//! When nothing resolves, the file is [`FileRefStatus::Missing`]: the project
//! still opens and the app offers to locate it again ([`find_by_name`],
//! [`FileRef::rebased`]).

use crate::{PlatformError, PlatformResult};
use std::path::{Path, PathBuf};

/// Persistent reference to a file chosen by the user.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileRef {
    /// Last known path. Serves as a fallback and to show to the user.
    pub path: PathBuf,
    /// Opaque platform token (iOS/macOS bookmark, Android URI).
    /// Empty when the platform only uses the path.
    pub token: Vec<u8>,
}

/// Prefix of the [`FileRef::to_bytes`] format (version 1).
const MAGIC: &[u8; 4] = b"IFR1";

impl FileRef {
    /// Reference with a path only, without a platform token.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            token: Vec::new(),
        }
    }

    /// File name, to show to the user and for [`find_by_name`].
    pub fn file_name(&self) -> Option<&std::ffi::OsStr> {
        self.path.file_name()
    }

    /// Serializes for storing in the project: `IFR1`, size and UTF-8 bytes of the
    /// path, size and bytes of the token (sizes as little-endian u32).
    /// A path that is not UTF-8 is rejected instead of being stored lossily.
    pub fn to_bytes(&self) -> PlatformResult<Vec<u8>> {
        let path = self.path.to_str().ok_or_else(|| {
            PlatformError::InvalidInput(format!("path is not UTF-8: {:?}", self.path))
        })?;
        let mut out = Vec::with_capacity(12 + path.len() + self.token.len());
        out.extend_from_slice(MAGIC);
        for part in [path.as_bytes(), self.token.as_slice()] {
            let len = u32::try_from(part.len())
                .map_err(|_| PlatformError::InvalidInput("reference too large".into()))?;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(part);
        }
        Ok(out)
    }

    /// Reads the [`to_bytes`](Self::to_bytes) format.
    pub fn from_bytes(bytes: &[u8]) -> PlatformResult<Self> {
        let bad = || PlatformError::InvalidInput("invalid file reference".into());
        let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or_else(bad)?;
        let (path, rest) = take_part(rest).ok_or_else(bad)?;
        let (token, rest) = take_part(rest).ok_or_else(bad)?;
        if !rest.is_empty() {
            return Err(bad());
        }
        let path = std::str::from_utf8(path).map_err(|_| bad())?;
        Ok(Self {
            path: PathBuf::from(path),
            token: token.to_vec(),
        })
    }

    /// The same reference with the path changed from `old_root` to
    /// `new_root`, without a token (it pointed to the old location). `None` when
    /// the path is not inside `old_root`. Used after the user
    /// locates a file: the others in the same folder usually moved along with it.
    pub fn rebased(&self, old_root: &Path, new_root: &Path) -> Option<Self> {
        let relative = self.path.strip_prefix(old_root).ok()?;
        Some(Self::from_path(new_root.join(relative)))
    }
}

fn take_part(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;
    let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
    (rest.len() >= len).then(|| rest.split_at(len))
}

/// Result of resolving a [`FileRef`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileRefStatus {
    /// The file is accessible at `path`. `refreshed` is the new reference
    /// that the app must store in place of the old one (expired token or changed path);
    /// `None` when the old one is still good.
    Found {
        /// Current path of the file.
        path: PathBuf,
        /// Updated reference to store, if it changed.
        refreshed: Option<FileRef>,
    },
    /// The file was not found. Not an error: the project opens anyway
    /// and the app offers to locate the file again.
    Missing,
}

/// Creates and resolves file references. The platform installs its own; the
/// default is [`PathResolver`]. Blocking by contract (call it from a worker).
pub trait FileRefResolver: Send + Sync {
    /// Creates the reference for a file the user has just chosen.
    /// The default stores only the path.
    fn create(&self, path: &Path) -> PlatformResult<FileRef> {
        Ok(FileRef::from_path(path))
    }

    /// Resolves a stored reference. `Err` only for a system failure;
    /// a vanished file is `Ok(FileRefStatus::Missing)`.
    fn resolve(&self, file: &FileRef) -> PlatformResult<FileRefStatus>;
}

/// Default resolver: the file is where the path says, or it is missing.
/// Ignores the platform token.
#[derive(Debug, Clone, Copy, Default)]
pub struct PathResolver;

impl FileRefResolver for PathResolver {
    fn resolve(&self, file: &FileRef) -> PlatformResult<FileRefStatus> {
        Ok(if file.path.is_file() {
            FileRefStatus::Found {
                path: file.path.clone(),
                refreshed: None,
            }
        } else {
            FileRefStatus::Missing
        })
    }
}

static RESOLVER: std::sync::RwLock<Option<std::sync::Arc<dyn FileRefResolver>>> =
    std::sync::RwLock::new(None);

/// Installs the platform resolver for the whole process (the iOS host
/// installs the bookmarks one at startup) and returns the previous one. `None`
/// goes back to [`PathResolver`].
pub fn set_file_ref_resolver(
    resolver: Option<std::sync::Arc<dyn FileRefResolver>>,
) -> Option<std::sync::Arc<dyn FileRefResolver>> {
    let mut slot = RESOLVER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::replace(&mut *slot, resolver)
}

/// The installed resolver or, if none, the [`PathResolver`].
pub fn file_ref_resolver() -> std::sync::Arc<dyn FileRefResolver> {
    RESOLVER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(PathResolver))
}

/// Looks for files with the same name as `missing` inside `folder`, up to
/// `max_depth` levels below it (0 = only the folder itself), in a stable order.
/// For "locate missing file": the user points to the folder and the app suggests.
/// Folders that cannot be opened are skipped.
pub fn find_by_name(
    missing: &FileRef,
    folder: &Path,
    max_depth: usize,
) -> PlatformResult<Vec<PathBuf>> {
    let name = missing
        .file_name()
        .ok_or_else(|| PlatformError::InvalidInput("reference without a file name".into()))?;
    let mut found = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries.into_iter().rev() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < max_depth {
                pending.push((entry.path(), depth + 1));
            } else if kind.is_file() && entry.file_name() == name {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iron-file-refs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    struct Fixed;
    impl FileRefResolver for Fixed {
        fn resolve(&self, _: &FileRef) -> PlatformResult<FileRefStatus> {
            Ok(FileRefStatus::Found {
                path: PathBuf::from("/new/clip.mov"),
                refreshed: Some(FileRef::from_path("/new/clip.mov")),
            })
        }
    }

    #[test]
    fn installed_resolver_replaces_the_default() -> PlatformResult<()> {
        let old = FileRef::from_path("/old/clip.mov");
        let previous = set_file_ref_resolver(Some(std::sync::Arc::new(Fixed)));
        let status = file_ref_resolver().resolve(&old)?;
        set_file_ref_resolver(previous);
        assert!(matches!(
            status,
            FileRefStatus::Found {
                refreshed: Some(_),
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn bytes_round_trip_and_reject_garbage() -> PlatformResult<()> {
        let file = FileRef {
            path: PathBuf::from("/var/mobile/Containers/Data/clip.mov"),
            token: vec![0, 1, 2, 255],
        };
        assert_eq!(FileRef::from_bytes(&file.to_bytes()?)?, file);
        let plain = FileRef::from_path("C:/videos/a.mp4");
        assert_eq!(FileRef::from_bytes(&plain.to_bytes()?)?, plain);
        let bytes = file.to_bytes()?;
        assert!(FileRef::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        assert!(FileRef::from_bytes(b"XXXX").is_err());
        let mut extra = bytes;
        extra.push(0);
        assert!(FileRef::from_bytes(&extra).is_err());
        Ok(())
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn path_resolver_reports_missing_instead_of_failing() -> PlatformResult<()> {
        let dir = temp_dir("resolve");
        std::fs::create_dir_all(&dir).map_err(|e| PlatformError::Failed(e.to_string()))?;
        let present = dir.join("a.mp4");
        std::fs::write(&present, b"x").map_err(|e| PlatformError::Failed(e.to_string()))?;
        let resolver = PathResolver;
        let file = resolver.create(&present)?;
        assert!(file.token.is_empty());
        assert_eq!(
            resolver.resolve(&file)?,
            FileRefStatus::Found {
                path: present,
                refreshed: None
            }
        );
        assert_eq!(
            resolver.resolve(&FileRef::from_path(dir.join("gone.mp4")))?,
            FileRefStatus::Missing
        );
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn relocate_by_name_and_rebase_siblings() -> PlatformResult<()> {
        let dir = temp_dir("relocate");
        let io = |e: std::io::Error| PlatformError::Failed(e.to_string());
        std::fs::create_dir_all(dir.join("new/sub/deep")).map_err(io)?;
        std::fs::write(dir.join("new/clip.mov"), b"1").map_err(io)?;
        std::fs::write(dir.join("new/sub/clip.mov"), b"2").map_err(io)?;
        std::fs::write(dir.join("new/sub/deep/clip.mov"), b"3").map_err(io)?;
        std::fs::write(dir.join("new/sub/other.mov"), b"4").map_err(io)?;
        let missing = FileRef::from_path("/old/media/clip.mov");
        assert_eq!(
            find_by_name(&missing, &dir.join("new"), 1)?,
            vec![dir.join("new/clip.mov"), dir.join("new/sub/clip.mov")]
        );
        assert_eq!(find_by_name(&missing, &dir.join("new"), 0)?.len(), 1);
        assert!(find_by_name(&missing, &dir.join("nope"), 3)?.is_empty());

        let sibling = FileRef {
            path: PathBuf::from("/old/media/sub/other.mov"),
            token: vec![9],
        };
        let rebased = sibling.rebased(Path::new("/old/media"), &dir.join("new"));
        assert_eq!(
            rebased,
            Some(FileRef::from_path(dir.join("new/sub/other.mov")))
        );
        assert_eq!(sibling.rebased(Path::new("/elsewhere"), &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

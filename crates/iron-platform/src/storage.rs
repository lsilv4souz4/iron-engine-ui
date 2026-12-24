//! Key-value byte storage. Blocking by contract: the
//! caller uses an `iron-conductor` worker (`spawn_blocking`); the UI never
//! does I/O in layout. `FileStorage` is the implementation over an
//! explicit directory and compiles on any target (on wasm, operations fail at
//! run time with an error, never at compile time).

use crate::{OsFamily, PlatformError, PlatformResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Storage of an application. Keys are simple names: no separators,
/// control or reserved characters, no trailing dot/space and no Windows
/// device names (`CON`, `NUL`, `COM1`...), portable across systems.
pub trait KeyValueStorage: Send + Sync {
    /// `Ok(None)` when the key does not exist.
    fn read(&self, key: &str) -> PlatformResult<Option<Vec<u8>>>;
    /// Replaces the value atomically: either the new value or the old one.
    fn write(&self, key: &str, value: &[u8]) -> PlatformResult<()>;
    /// Removing a nonexistent key is a success.
    fn remove(&self, key: &str) -> PlatformResult<()>;
    /// Reads the value, hands it to `edit` and applies what it
    /// decides, as one step: no other `update` of the same key runs in
    /// between, so two writers do not erase each other's change.
    ///
    /// [`FileStorage`] holds a lock between processes for the whole step;
    /// readers never wait and always see a complete value. Blocking, like
    /// the rest of the trait. `edit` must not call `update` for the same
    /// key (it would wait for itself).
    ///
    /// The default body is a plain read followed by a write, for storages
    /// with a single writer.
    fn update(
        &self,
        key: &str,
        edit: &mut dyn FnMut(Option<&[u8]>) -> StorageEdit,
    ) -> PlatformResult<()> {
        apply_edit(self, key, edit)
    }
}

/// What the `edit` of [`KeyValueStorage::update`] decides for the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageEdit {
    /// Leave the stored value as it is.
    Keep,
    /// Replace the value (atomically).
    Write(Vec<u8>),
    /// Remove the key.
    Remove,
}

/// Read, edit and apply, without any locking of its own.
fn apply_edit<S: KeyValueStorage + ?Sized>(
    storage: &S,
    key: &str,
    edit: &mut dyn FnMut(Option<&[u8]>) -> StorageEdit,
) -> PlatformResult<()> {
    let current = storage.read(key)?;
    match edit(current.as_deref()) {
        StorageEdit::Keep => Ok(()),
        StorageEdit::Write(value) => storage.write(key, &value),
        StorageEdit::Remove => storage.remove(key),
    }
}

/// Opens the storage of an application in the user's data directory.
pub trait StorageProvider: Send + Sync {
    /// Opens (or prepares) the storage of an application.
    fn open(&self, application: &str) -> PlatformResult<Arc<dyn KeyValueStorage>>;
}

/// A portable path component (key or application name).
pub fn is_portable_component(s: &str) -> bool {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = s.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let device = RESERVED.contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            // Windows also reserves COM¹..COM³ and LPT¹..LPT³ (superscript digits).
            && stem
                .chars()
                .skip(3)
                .all(|c| matches!(c, '1'..='9' | '¹' | '²' | '³')));
    !s.is_empty()
        && s.len() <= 255
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        && s != "."
        && s != ".."
        && !s.ends_with(['.', ' '])
        && !device
}

/// Prefix of the temporary write files; reserved: no key may
/// start with it, so a temporary file never collides with a key's file.
const TEMP_PREFIX: &str = ".tmp-";

/// Prefix of the lock files of [`KeyValueStorage::update`]
/// (`.lock-<key>`); reserved like the temporary prefix. A lock file is
/// created on the first update of a key and stays: removing it would let
/// two processes lock two different files.
const LOCK_PREFIX: &str = ".lock-";

/// Validates a storage key: a single portable component, without the
/// reserved prefixes of temporary and lock files.
pub fn check_key(key: &str) -> PlatformResult<()> {
    if is_portable_component(key) && !key.starts_with(TEMP_PREFIX) && !key.starts_with(LOCK_PREFIX)
    {
        Ok(())
    } else {
        Err(PlatformError::InvalidInput(format!(
            "invalid storage key: {key:?}"
        )))
    }
}

/// Storage in files inside `root`, with atomic writes
/// (temporary file + rename). No directory is created until the
/// first write.
#[derive(Debug, Clone)]
pub struct FileStorage {
    root: PathBuf,
}

impl FileStorage {
    /// Storage rooted at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root folder of the storage.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of the file of a valid key.
    pub fn path_for(&self, key: &str) -> PlatformResult<PathBuf> {
        check_key(key)?;
        Ok(self.root.join(key))
    }
}

fn io_error(error: std::io::Error) -> PlatformError {
    PlatformError::Failed(error.to_string())
}

impl KeyValueStorage for FileStorage {
    fn read(&self, key: &str) -> PlatformResult<Option<Vec<u8>>> {
        match std::fs::read(self.path_for(key)?) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(error)),
        }
    }

    fn write(&self, key: &str, value: &[u8]) -> PlatformResult<()> {
        let path = self.path_for(key)?;
        std::fs::create_dir_all(&self.root).map_err(io_error)?;
        // A unique name per write, outside the key namespace.
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temp = self
            .root
            .join(format!("{TEMP_PREFIX}{}-{unique}", std::process::id()));
        // Only this temporary file is removed on error, never another file.
        let written = (|| {
            use std::io::Write;
            // `create_new`: never reuses (or truncates) someone else's file.
            {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temp)?;
                file.write_all(value)?;
                file.sync_all()?;
            } // closed before the rename (required on Windows)
            std::fs::rename(&temp, &path)
        })();
        written.map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            io_error(error)
        })
    }

    fn remove(&self, key: &str) -> PlatformResult<()> {
        match std::fs::remove_file(self.path_for(key)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    fn update(
        &self,
        key: &str,
        edit: &mut dyn FnMut(Option<&[u8]>) -> StorageEdit,
    ) -> PlatformResult<()> {
        check_key(key)?;
        std::fs::create_dir_all(&self.root).map_err(io_error)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(self.root.join(format!("{LOCK_PREFIX}{key}")))
            .map_err(io_error)?;
        // Exclusive between processes and between handles of this one. The
        // system releases it when the handle closes, also on a panic in
        // `edit` and when the process dies: no stale lock is left behind.
        lock.lock().map_err(io_error)?;
        let result = apply_edit(self, key, edit);
        let _ = lock.unlock();
        result
    }
}

/// Storage in the user's data directory for the given OS family
/// (`<root>/<application>/<key>`), with the root read from the environment. Does not depend
/// on `cfg`: `detect()` chooses the family.
#[derive(Debug, Clone, Copy)]
pub struct DataDirStorage {
    family: OsFamily,
}

impl DataDirStorage {
    /// Storage in the user's data directory of the given system family.
    pub fn new(family: OsFamily) -> Self {
        Self { family }
    }

    /// Application root, without creating anything.
    pub fn app_root(&self, application: &str) -> PlatformResult<PathBuf> {
        if !is_portable_component(application) {
            return Err(PlatformError::InvalidInput(
                "invalid application name".into(),
            ));
        }
        self.family
            .user_data_root(&|name| std::env::var_os(name))
            .map(|root| root.join(application))
            .ok_or_else(|| PlatformError::unsupported("user data directory", self.family.name()))
    }
}

impl StorageProvider for DataDirStorage {
    fn open(&self, application: &str) -> PlatformResult<Arc<dyn KeyValueStorage>> {
        Ok(Arc::new(FileStorage::new(self.app_root(application)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_storage_validates_the_application_name() {
        let storage = DataDirStorage::new(OsFamily::Web);
        assert!(matches!(
            storage.app_root("../x"),
            Err(PlatformError::InvalidInput(_))
        ));
        assert!(storage
            .app_root("app")
            .is_err_and(|error| error.is_unsupported()));
    }

    #[test]
    fn components_reject_separators_devices_and_trailing_dots() {
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a:b",
            "a*",
            "CON",
            "nul.txt",
            "COM1",
            "lpt9",
            "x.",
            "x ",
            "a\nb",
            "COM¹",
            "lpt³.txt",
        ] {
            assert!(!is_portable_component(bad), "{bad:?}");
        }
        for good in ["layout.json", "Meu App", "COM0", "COM10", "console"] {
            assert!(is_portable_component(good), "{good:?}");
        }
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn file_storage_round_trips_atomically_in_a_private_directory() -> PlatformResult<()> {
        let dir =
            std::env::temp_dir().join(format!("iron-platform-storage-{}", std::process::id()));
        let storage = FileStorage::new(&dir);
        assert_eq!(storage.read("a.json")?, None);
        storage.write("a.json", b"one")?;
        storage.write("a.json", b"two")?;
        assert_eq!(storage.read("a.json")?, Some(b"two".to_vec()));
        assert_eq!(temporary_files(&dir)?, Vec::<String>::new());
        storage.remove("a.json")?;
        storage.remove("a.json")?;
        assert_eq!(storage.read("a.json")?, None);
        assert!(storage.write("../fora", b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Names of the files in `dir` that use the real temporary-file pattern.
    fn temporary_files(dir: &Path) -> PlatformResult<Vec<String>> {
        Ok(std::fs::read_dir(dir)
            .map_err(io_error)?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(TEMP_PREFIX))
            .collect())
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn interrupted_write_leaves_no_temporary_file() -> PlatformResult<()> {
        let dir = std::env::temp_dir().join(format!(
            "iron-platform-storage-interrupted-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = FileStorage::new(&dir);
        storage.write("a.json", b"before")?;
        // A folder at the destination makes the last step (rename of the
        // complete temporary file) fail: the write must fail and clean up.
        std::fs::create_dir_all(dir.join("b.json")).map_err(io_error)?;
        assert!(storage.write("b.json", b"new").is_err());
        assert_eq!(temporary_files(&dir)?, Vec::<String>::new());
        assert_eq!(storage.read("a.json")?, Some(b"before".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn temp_files_never_collide_with_other_keys() -> PlatformResult<()> {
        let dir =
            std::env::temp_dir().join(format!("iron-platform-storage-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = FileStorage::new(&dir);
        storage.write("x", b"value-x")?;
        storage.write("x.tmp", b"value-x-tmp")?;
        storage.write("x", b"new-x")?;
        assert_eq!(storage.read("x")?, Some(b"new-x".to_vec()));
        assert_eq!(storage.read("x.tmp")?, Some(b"value-x-tmp".to_vec()));
        // No temporary file is left after successful writes.
        let leftovers = std::fs::read_dir(&dir)
            .map_err(io_error)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(TEMP_PREFIX))
            .count();
        assert_eq!(leftovers, 0);
        // The prefix of the temporary files is reserved.
        assert!(storage.write(".tmp-1-1", b"x").is_err());
        assert!(storage.read(".tmp-1-1").is_err());
        // A write that fails (the target is a directory) does not touch the data of "d.tmp".
        storage.write("d.tmp", b"preservado")?;
        std::fs::create_dir_all(dir.join("d")).map_err(io_error)?;
        assert!(storage.write("d", b"new").is_err());
        assert_eq!(storage.read("d.tmp")?, Some(b"preservado".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    fn count(bytes: Option<&[u8]>) -> u64 {
        bytes
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|t| t.parse().ok())
            .unwrap_or(0)
    }

    fn add_one(storage: &dyn KeyValueStorage, times: u32) -> PlatformResult<()> {
        for _ in 0..times {
            storage.update("contador", &mut |old| {
                StorageEdit::Write((count(old) + 1).to_string().into_bytes())
            })?;
        }
        Ok(())
    }

    fn private_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iron-platform-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// `update` is one step. Eight threads adding to the same key lose
    /// nothing; with a read followed by a write, increments were lost.
    #[test]
    #[cfg_attr(miri, ignore = "locks a file, which Miri cannot")]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn concurrent_updates_in_one_process_lose_nothing() -> PlatformResult<()> {
        let dir = private_dir("storage-update-threads");
        let storage = Arc::new(FileStorage::new(&dir));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let storage = storage.clone();
                std::thread::spawn(move || add_one(storage.as_ref(), 25))
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .map_err(|_| PlatformError::Failed("worker panicked".into()))??;
        }
        assert_eq!(count(storage.read("contador")?.as_deref()), 200);
        assert_eq!(temporary_files(&dir)?, Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    const CHILD_DIR: &str = "IRON_STORAGE_UPDATE_CHILD_DIR";

    /// The other process of the test below: this same test binary, run
    /// again with the folder in the environment. Without it, nothing runs.
    #[test]
    #[ignore = "child process of updates_from_two_processes_lose_nothing"]
    fn update_child_process() -> PlatformResult<()> {
        match std::env::var_os(CHILD_DIR) {
            Some(dir) => add_one(&FileStorage::new(PathBuf::from(dir)), 40),
            None => Ok(()),
        }
    }

    /// The lock holds between processes (an app and its settings
    /// program writing the same key).
    #[test]
    #[cfg_attr(miri, ignore = "locks a file, which Miri cannot")]
    #[cfg_attr(target_arch = "wasm32", ignore = "launches processes; wasm32 has none")]
    fn updates_from_two_processes_lose_nothing() -> PlatformResult<()> {
        let dir = private_dir("storage-update-processes");
        let exe = std::env::current_exe().map_err(io_error)?;
        let children: Vec<_> = (0..2)
            .map(|_| {
                std::process::Command::new(&exe)
                    .args([
                        "--exact",
                        "storage::tests::update_child_process",
                        "--ignored",
                    ])
                    .env(CHILD_DIR, &dir)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
            })
            .collect();
        let storage = FileStorage::new(&dir);
        add_one(&storage, 40)?;
        for child in children {
            let status = child.map_err(io_error)?.wait().map_err(io_error)?;
            assert!(status.success(), "child process failed");
        }
        assert_eq!(count(storage.read("contador")?.as_deref()), 120);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// The three outcomes of an edit, a panic inside it (the lock is
    /// released and the old value stays) and the reserved lock prefix.
    #[test]
    #[cfg_attr(miri, ignore = "locks a file, which Miri cannot")]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    #[allow(clippy::panic)]
    fn update_keeps_writes_removes_and_survives_a_panic() -> PlatformResult<()> {
        let dir = private_dir("storage-update-outcomes");
        let storage = FileStorage::new(&dir);
        // A missing key reads as `None`; `Keep` creates nothing.
        storage.update("a", &mut |old| {
            assert_eq!(old, None);
            StorageEdit::Keep
        })?;
        assert_eq!(storage.read("a")?, None);
        storage.update("a", &mut |_| StorageEdit::Write(b"one".to_vec()))?;
        storage.update("a", &mut |old| {
            assert_eq!(old, Some(&b"one"[..]));
            StorageEdit::Keep
        })?;
        assert_eq!(storage.read("a")?, Some(b"one".to_vec()));

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            storage.update("a", &mut |_| panic!("edit failed"))
        }));
        assert!(panicked.is_err());
        assert_eq!(storage.read("a")?, Some(b"one".to_vec()));
        // The lock was released: the next update does not wait forever.
        storage.update("a", &mut |_| StorageEdit::Remove)?;
        assert_eq!(storage.read("a")?, None);

        // The lock files are not keys.
        assert!(storage.read(".lock-a").is_err());
        assert!(storage.write(".lock-a", b"x").is_err());
        assert!(storage
            .update("../fora", &mut |_| StorageEdit::Keep)
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// The in-memory storage follows the same contract.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "spawns threads; wasm32 has none")]
    fn memory_storage_updates_as_one_step() -> PlatformResult<()> {
        let storage = Arc::new(crate::mock::MemoryStorage::default());
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let storage = storage.clone();
                std::thread::spawn(move || add_one(storage.as_ref(), 200))
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .map_err(|_| PlatformError::Failed("worker panicked".into()))??;
        }
        assert_eq!(count(storage.read("contador")?.as_deref()), 1600);
        Ok(())
    }
}

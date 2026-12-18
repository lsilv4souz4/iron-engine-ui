//! # Versioned and Resilient Workspace Persistence
//!
//! Allows serializing and deserializing docking trees, active tabs, split ratios
//! and floating windows, with atomic-write guarantees and recovery from failures.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::docking::model::WorkspaceModel;

/// Current version of the workspace persistence schema.
pub const CURRENT_VERSION: u32 = 1;

/// Largest snapshot accepted from disk. Layout snapshots are a few KiB; the
/// limit keeps a damaged or hostile file from exhausting memory.
pub const MAX_SNAPSHOT_BYTES: u64 = 16 * 1024 * 1024;

/// Upgrades a parsed snapshot from `from` to [`CURRENT_VERSION`], one schema
/// step at a time. Each future schema bump adds one arm here and a frozen
/// fixture test; older files are never discarded as corrupted.
fn migrate(value: serde_json::Value, from: u32) -> Result<serde_json::Value, PersistenceError> {
    match from {
        CURRENT_VERSION => Ok(value),
        other => Err(PersistenceError::UnsupportedVersion(other)),
    }
}

/// Error during workspace save or recovery operations.
#[derive(Debug)]
#[non_exhaustive]
pub enum PersistenceError {
    /// Read or write failure.
    Io(std::io::Error),
    /// Failure to serialize or deserialize JSON.
    Json(serde_json::Error),
    /// Snapshot version not supported.
    UnsupportedVersion(u32),
    /// Inconsistent snapshot content.
    CorruptedData(String),
}

impl std::fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Persistence I/O error: {e}"),
            Self::Json(e) => write!(f, "JSON serialization error: {e}"),
            Self::UnsupportedVersion(v) => write!(f, "Unsupported workspace version: {v}"),
            Self::CorruptedData(msg) => write!(f, "Corrupted workspace data: {msg}"),
        }
    }
}

impl std::error::Error for PersistenceError {}

/// What went wrong, without the operating system's wording. The
/// `Display` of [`PersistenceError`] is technical English for logs (and
/// carries the raw system message); an app shows the user a text chosen by
/// this kind instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PersistenceErrorKind {
    /// The file or its folder does not exist (nothing saved yet, or the
    /// folder could not be created).
    NotFound,
    /// The system refused access to the file or folder.
    PermissionDenied,
    /// Any other read or write failure.
    Io,
    /// The file was written by a newer version of the app.
    UnsupportedVersion,
    /// The file is not a valid snapshot.
    Corrupted,
}

impl PersistenceError {
    /// Classifies the error for a user-facing message.
    pub fn kind(&self) -> PersistenceErrorKind {
        match self {
            Self::Io(e) => match e.kind() {
                std::io::ErrorKind::NotFound => PersistenceErrorKind::NotFound,
                std::io::ErrorKind::PermissionDenied => PersistenceErrorKind::PermissionDenied,
                _ => PersistenceErrorKind::Io,
            },
            Self::Json(_) | Self::CorruptedData(_) => PersistenceErrorKind::Corrupted,
            // Only a version above this build means "written by a newer
            // app". An older version that no migration covers cannot be read
            // by any app version, so telling the user to update would lie.
            Self::UnsupportedVersion(v) if *v > CURRENT_VERSION => {
                PersistenceErrorKind::UnsupportedVersion
            }
            Self::UnsupportedVersion(_) => PersistenceErrorKind::Corrupted,
        }
    }
}

impl From<std::io::Error> for PersistenceError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for PersistenceError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

/// Versioned snapshot of the workspace state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    /// Version of the snapshot format.
    pub version: u32,
    /// Saved workspace model.
    pub model: WorkspaceModel,
    #[serde(default)]
    /// State of each panel, by identifier.
    pub panel_states: HashMap<String, String>,
}

impl WorkspaceSnapshot {
    /// Creates a new snapshot from a live model with the current version.
    pub fn new(model: WorkspaceModel) -> Self {
        Self {
            version: CURRENT_VERSION,
            model,
            panel_states: HashMap::new(),
        }
    }

    /// Associates a serialized state with a specific panel.
    pub fn with_panel_state(
        mut self,
        panel_id: impl Into<String>,
        state: impl Into<String>,
    ) -> Self {
        self.panel_states.insert(panel_id.into(), state.into());
        self
    }

    /// Saves the snapshot to disk with an atomic-write guarantee and an exclusive temporary file.
    ///
    /// First validates the conceptual model. Then writes to a unique temporary file
    /// in the same directory (`.<file>.tmp.<pid>.<nanos>`), and does flush + sync_all to disk.
    /// On Windows, if the destination already exists, it uses a safe temporary backup step (`.bak`)
    /// so that any failure preserves the original file intact.
    pub fn save_atomic<P: AsRef<Path>>(&self, path: P) -> Result<(), PersistenceError> {
        // Strict preliminary validation before touching the disk
        self.model
            .validate()
            .map_err(|e| PersistenceError::CorruptedData(e.to_string()))?;

        let final_path = path.as_ref();
        let parent_dir = match final_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let target_name = final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace.json");
        // The first save of an app lands in a folder that does not
        // exist yet (the per-user data folder); create it instead of failing
        // with the system's "path not found".
        std::fs::create_dir_all(parent_dir)?;

        struct TmpGuard {
            path: std::path::PathBuf,
            active: bool,
        }

        impl Drop for TmpGuard {
            fn drop(&mut self) {
                if self.active {
                    let _ = std::fs::remove_file(&self.path);
                }
            }
        }

        let mut attempts = 0u32;
        let (tmp_path, mut file) = loop {
            let unique_tmp_name = format!(
                ".{}.tmp.{}.{}.{}",
                target_name,
                std::process::id(),
                crate::time::unix_time().as_nanos(),
                attempts
            );
            let p = parent_dir.join(unique_tmp_name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&p)
            {
                Ok(f) => break (p, f),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    attempts = attempts.saturating_add(1);
                    if attempts > 100 {
                        return Err(PersistenceError::Io(e));
                    }
                }
                Err(e) => return Err(PersistenceError::Io(e)),
            }
        };

        let mut guard = TmpGuard {
            path: tmp_path,
            active: true,
        };

        let json = serde_json::to_string_pretty(self)?;

        // Synchronous write with fsync
        file.write_all(json.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        // The handle must be closed before the rename on Windows. On wasm32
        // `File` has no destructor, so clippy sees a no-op drop there.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::drop_non_drop))]
        drop(file);

        // `std::fs::rename` replaces an existing file on every system
        // (POSIX `rename`; `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` on
        // Windows), so the old file is never missing, not even for an instant.
        // The Windows-only detour through a backup copy left such a gap.
        std::fs::rename(&guard.path, final_path)?;
        guard.active = false;

        Ok(())
    }

    /// Validates the model and serializes the snapshot as pretty JSON, with no
    /// file access, for storage backends that are not the local file system.
    pub fn to_json_validated(&self) -> Result<String, PersistenceError> {
        self.model
            .validate()
            .map_err(|e| PersistenceError::CorruptedData(e.to_string()))?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Parses JSON read from any backend with the same size limit, migration
    /// and structural validation as [`Self::load`].
    pub fn from_json_validated(json: &str) -> Result<Self, PersistenceError> {
        if json.len() as u64 > MAX_SNAPSHOT_BYTES {
            return Err(PersistenceError::CorruptedData(format!(
                "snapshot larger than {MAX_SNAPSHOT_BYTES} bytes"
            )));
        }
        let mut snapshot = Self::from_json(json)?;
        snapshot.model.sync_next_id();
        snapshot
            .model
            .validate()
            .map_err(|err| PersistenceError::CorruptedData(err.to_string()))?;
        Ok(snapshot)
    }

    /// Parses snapshot JSON, migrating older schema versions. A version newer
    /// than this build is reported as `UnsupportedVersion`, never as corruption.
    pub fn from_json(json: &str) -> Result<Self, PersistenceError> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| PersistenceError::CorruptedData("missing version".into()))?;
        if version > CURRENT_VERSION {
            return Err(PersistenceError::UnsupportedVersion(version));
        }
        let mut snapshot: WorkspaceSnapshot = serde_json::from_value(migrate(value, version)?)?;
        snapshot.version = CURRENT_VERSION;
        Ok(snapshot)
    }

    fn try_read_and_validate(p: &Path) -> Result<Self, PersistenceError> {
        let file = File::open(p)?;
        if file.metadata()?.len() > MAX_SNAPSHOT_BYTES {
            return Err(PersistenceError::CorruptedData(format!(
                "snapshot larger than {MAX_SNAPSHOT_BYTES} bytes"
            )));
        }
        let mut json = String::new();
        file.take(MAX_SNAPSHOT_BYTES + 1)
            .read_to_string(&mut json)?;
        if json.len() as u64 > MAX_SNAPSHOT_BYTES {
            return Err(PersistenceError::CorruptedData(format!(
                "snapshot larger than {MAX_SNAPSHOT_BYTES} bytes"
            )));
        }
        let mut snapshot = Self::from_json(&json)?;

        // Validate the structural invariants of the loaded model
        snapshot.model.sync_next_id();
        snapshot
            .model
            .validate()
            .map_err(|err| PersistenceError::CorruptedData(err.to_string()))?;

        Ok(snapshot)
    }

    /// Loads and rigorously validates the snapshot from the JSON file.
    /// Validates model invariants (unique IDs, no NaN, finite ratios).
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, PersistenceError> {
        let p = path.as_ref();
        if p.exists() {
            return Self::try_read_and_validate(p);
        }

        // If the main file does not exist, try to auto-recover a backup that belongs to this target
        let parent = match p.parent() {
            Some(par) if !par.as_os_str().is_empty() => par,
            _ => Path::new("."),
        };
        if let Some(target_name) = p.file_name().and_then(|n| n.to_str()) {
            if let Ok(entries) = std::fs::read_dir(parent) {
                let prefix_dot_bak = format!(".{}.bak.", target_name);
                let exact_dot_bak = format!(".{}.bak", target_name);
                let exact_bak = format!("{}.bak", target_name);

                let mut candidates = Vec::new();
                for entry in entries.flatten() {
                    let ep = entry.path();
                    if ep.is_file() {
                        if let Some(name) = ep.file_name().and_then(|n| n.to_str()) {
                            if name.starts_with(&prefix_dot_bak)
                                || name == exact_dot_bak
                                || name == exact_bak
                            {
                                let mtime = ep.metadata().and_then(|m| m.modified()).ok();
                                candidates.push((ep, mtime));
                            }
                        }
                    }
                }

                // Sort by modification time, newest first (most recent generation first), with a deterministic tie-break.
                // Metadata is read only once, while collecting.
                candidates.sort_by(|(path_a, m_a), (path_b, m_b)| match (m_a, m_b) {
                    (Some(ta), Some(tb)) => tb.cmp(ta).then_with(|| path_b.cmp(path_a)),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => path_b.cmp(path_a),
                });

                for (candidate, _) in candidates {
                    if let Ok(snap) = Self::try_read_and_validate(&candidate) {
                        // Promotion is best effort: the recovered snapshot is
                        // returned either way, and the next save rewrites it.
                        let _ = std::fs::rename(&candidate, p);
                        return Ok(snap);
                    }
                }
            }
        }

        // If nothing was recovered, try to open the original path to get the standard I/O error
        Self::try_read_and_validate(p)
    }

    /// Loads the workspace from the file, or applies a resilient fallback, preserving
    /// problematic files with the `.corrupted` extension for diagnosis.
    /// Loads the complete snapshot (including panel_states) or runs a fallback preserving the corrupted file.
    pub fn load_snapshot_or_recover<P: AsRef<Path>, F: FnOnce() -> WorkspaceSnapshot>(
        path: P,
        fallback: F,
    ) -> (WorkspaceSnapshot, Option<PersistenceError>) {
        let p = path.as_ref();
        match Self::load(p) {
            Ok(snap) => (snap, None),
            Err(e) => {
                if p.exists() {
                    let label = match &e {
                        PersistenceError::UnsupportedVersion(version) => format!("v{version}"),
                        _ => "corrupted".to_owned(),
                    };
                    let backup_name = format!(
                        "{}.{label}.{}",
                        p.display(),
                        crate::time::unix_time().as_secs()
                    );
                    let _ = std::fs::copy(p, backup_name);
                }
                (fallback(), Some(e))
            }
        }
    }

    /// Loads the workspace from the file, or applies a resilient fallback, preserving
    /// problematic files with the `.corrupted` extension for diagnosis.
    pub fn load_or_recover<P: AsRef<Path>, F: FnOnce() -> WorkspaceModel>(
        path: P,
        fallback: F,
    ) -> (WorkspaceModel, Option<PersistenceError>) {
        let (snap, err) =
            Self::load_snapshot_or_recover(path, || WorkspaceSnapshot::new(fallback()));
        (snap.model, err)
    }

    /// Loads the workspace from the file or returns the fallback layout if it does not exist or is corrupted.
    pub fn load_or_fallback<P: AsRef<Path>, F: FnOnce() -> WorkspaceModel>(
        path: P,
        fallback: F,
    ) -> WorkspaceModel {
        Self::load_or_recover(path, fallback).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docking::commands::DockCommand;
    use crate::docking::model::{DockZone, PanelId};

    #[test]
    fn test_snapshot_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let mut ws = WorkspaceModel::new();
        let p1 = PanelId::new("panel1");
        let p2 = PanelId::new("panel2");

        let _ = ws.apply(DockCommand::DockPanel {
            source_panel: p1.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        });

        let _ = ws.apply(DockCommand::DockPanel {
            source_panel: p2.clone(),
            target_group: None,
            zone: DockZone::Right,
        });

        let snapshot =
            WorkspaceSnapshot::new(ws.clone()).with_panel_state("panel1", "{\"scroll_y\": 120.0}");

        let json = serde_json::to_string(&snapshot)?;
        let restored: WorkspaceSnapshot = serde_json::from_str(&json)?;

        assert_eq!(restored.version, CURRENT_VERSION);
        assert_eq!(restored.model.all_panels(), ws.all_panels());
        assert_eq!(
            restored.panel_states.get("panel1").map(|s| s.as_str()),
            Some("{\"scroll_y\": 120.0}")
        );
        Ok(())
    }

    #[test]
    fn test_save_atomic_and_load_fallback() -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = std::env::temp_dir();
        let unique_name = format!(
            "test_iron_dock_workspace_{}_{}.json",
            std::process::id(),
            crate::time::unix_time().as_nanos()
        );
        let file_path = temp_dir.join(unique_name);

        let mut ws = WorkspaceModel::new();
        let p_term = PanelId::new("term");
        let _ = ws.apply(DockCommand::DockPanel {
            source_panel: p_term.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        });

        let snap = WorkspaceSnapshot::new(ws.clone());
        snap.save_atomic(&file_path)?;

        let loaded = WorkspaceSnapshot::load(&file_path)?;
        assert_eq!(loaded.model.all_panels(), vec![p_term.clone()]);

        // Test the fallback with a missing file
        let non_existent = temp_dir.join(format!("non_existent_{}.json", std::process::id()));
        let fallback_model = WorkspaceSnapshot::load_or_fallback(&non_existent, || {
            let mut def = WorkspaceModel::new();
            let _ = def.apply(DockCommand::DockPanel {
                source_panel: PanelId::new("fallback_panel"),
                target_group: None,
                zone: DockZone::CenterTab,
            });
            def
        });

        assert_eq!(
            fallback_model.all_panels(),
            vec![PanelId::new("fallback_panel")]
        );

        // Remove the test file
        let _ = std::fs::remove_file(file_path);
        Ok(())
    }

    #[test]
    fn test_atomic_overwrite_and_corrupted_recovery() -> Result<(), Box<dyn std::error::Error>> {
        // Own directory, removed at the end: recovery renames the corrupted
        // file to `<name>.corrupted.<secs>`, which removing the file alone
        // left behind in the system temp folder on every run.
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "test_iron_dock_overwrite_{}_{}",
            std::process::id(),
            crate::time::unix_time().as_nanos()
        )));
        std::fs::create_dir_all(&scratch.0)?;
        let file_path = scratch.0.join("workspace.json");

        let mut ws1 = WorkspaceModel::new();
        let _ = ws1.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("editor"),
            target_group: None,
            zone: DockZone::CenterTab,
        });

        // 1. First save
        WorkspaceSnapshot::new(ws1.clone()).save_atomic(&file_path)?;
        let loaded1 = WorkspaceSnapshot::load(&file_path)?;
        assert_eq!(loaded1.model.all_panels(), vec![PanelId::new("editor")]);

        // 2. Atomic overwrite of an existing file
        let mut ws2 = WorkspaceModel::new();
        let _ = ws2.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("terminal"),
            target_group: None,
            zone: DockZone::CenterTab,
        });
        WorkspaceSnapshot::new(ws2.clone()).save_atomic(&file_path)?;
        let loaded2 = WorkspaceSnapshot::load(&file_path)?;
        assert_eq!(loaded2.model.all_panels(), vec![PanelId::new("terminal")]);

        // 3. Deliberate corruption and resilient recovery
        std::fs::write(&file_path, b"{\"version\": 1, \"model\": {INVALID_JSON}")?;
        let (recovered_model, err) = WorkspaceSnapshot::load_or_recover(&file_path, || {
            let mut def = WorkspaceModel::new();
            let _ = def.apply(DockCommand::DockPanel {
                source_panel: PanelId::new("safe_fallback"),
                target_group: None,
                zone: DockZone::CenterTab,
            });
            def
        });

        assert!(err.is_some());
        assert_eq!(
            recovered_model.all_panels(),
            vec![PanelId::new("safe_fallback")]
        );
        let corrupted = std::fs::read_dir(&scratch.0)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupted"))
            .count();
        assert_eq!(corrupted, 1, "the corrupted file is kept for diagnosis");
        Ok(())
    }

    #[test]
    fn test_load_snapshot_or_recover_preserves_panel_states(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = std::env::temp_dir();
        let file_path = temp_dir.join(format!("test_snap_recover_{}.json", std::process::id()));

        let mut ws = WorkspaceModel::new();
        let _ = ws.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("p1"),
            target_group: None,
            zone: DockZone::CenterTab,
        });
        let snap = WorkspaceSnapshot::new(ws).with_panel_state("p1", "{\"cursor\": 42}");
        snap.save_atomic(&file_path)?;

        let (loaded_snap, err) = WorkspaceSnapshot::load_snapshot_or_recover(&file_path, || {
            WorkspaceSnapshot::new(WorkspaceModel::new())
        });
        assert!(err.is_none());
        assert_eq!(
            loaded_snap.panel_states.get("p1").map(|s| s.as_str()),
            Some("{\"cursor\": 42}")
        );

        let _ = std::fs::remove_file(&file_path);
        Ok(())
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iron-docking-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn one_panel_model() -> WorkspaceModel {
        let mut ws = WorkspaceModel::new();
        let _ = ws.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("editor"),
            target_group: None,
            zone: DockZone::CenterTab,
        });
        ws
    }

    /// The first save goes to a folder that does not exist yet.
    #[test]
    fn save_atomic_creates_the_missing_folders() -> Result<(), Box<dyn std::error::Error>> {
        let base = temp_dir("first-save");
        let path = base
            .join("IronGallery")
            .join("layouts")
            .join("workspace.json");
        assert!(!base.join("IronGallery").exists());
        WorkspaceSnapshot::new(one_panel_model()).save_atomic(&path)?;
        assert!(path.is_file());
        let loaded = WorkspaceSnapshot::load(&path)?;
        assert!(loaded.model.contains_panel(&PanelId::new("editor")));
        // No temporary file is left next to the snapshot.
        let names: Vec<String> = std::fs::read_dir(base.join("IronGallery").join("layouts"))?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["workspace.json".to_owned()]);
        let _ = std::fs::remove_dir_all(&base);
        Ok(())
    }

    /// Errors are classified without the system's wording.
    #[test]
    fn errors_have_a_kind_for_user_messages() -> Result<(), Box<dyn std::error::Error>> {
        let base = temp_dir("kinds");
        // Nothing saved yet, in a folder that does not exist.
        let missing = base.join("never-created").join("workspace.json");
        let error = WorkspaceSnapshot::load(&missing)
            .err()
            .ok_or("load must fail")?;
        assert_eq!(error.kind(), PersistenceErrorKind::NotFound);
        // A damaged file.
        let damaged = base.join("damaged.json");
        std::fs::write(&damaged, b"{ not json")?;
        let error = WorkspaceSnapshot::load(&damaged)
            .err()
            .ok_or("load must fail")?;
        assert_eq!(error.kind(), PersistenceErrorKind::Corrupted);
        // A file from a newer build.
        let mut value = serde_json::to_value(WorkspaceSnapshot::new(one_panel_model()))?;
        value["version"] = serde_json::json!(CURRENT_VERSION + 1);
        let newer = base.join("newer.json");
        std::fs::write(&newer, serde_json::to_string(&value)?)?;
        let error = WorkspaceSnapshot::load(&newer)
            .err()
            .ok_or("load must fail")?;
        assert_eq!(error.kind(), PersistenceErrorKind::UnsupportedVersion);
        let _ = std::fs::remove_dir_all(&base);
        Ok(())
    }

    /// DOC-03: a file written by a newer build is reported as such and kept
    /// under a version tag, never relabelled as corrupted.
    #[test]
    fn newer_snapshot_is_preserved_as_version_not_corrupted(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("newer");
        let path = dir.join("workspace.json");
        let mut value = serde_json::to_value(WorkspaceSnapshot::new(one_panel_model()))?;
        value["version"] = serde_json::json!(CURRENT_VERSION + 1);
        std::fs::write(&path, serde_json::to_string(&value)?)?;
        let (_, error) = WorkspaceSnapshot::load_snapshot_or_recover(&path, || {
            WorkspaceSnapshot::new(WorkspaceModel::new())
        });
        assert!(matches!(
            error,
            Some(PersistenceError::UnsupportedVersion(v)) if v == CURRENT_VERSION + 1
        ));
        let names: Vec<String> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let tag = format!(".v{}.", CURRENT_VERSION + 1);
        assert!(names.iter().any(|n| n.contains(&tag)), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("corrupted")), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// DOC-03: optional fields may be absent from older files.
    #[test]
    fn snapshot_without_panel_states_loads() -> Result<(), Box<dyn std::error::Error>> {
        let mut value = serde_json::to_value(WorkspaceSnapshot::new(one_panel_model()))?;
        if let Some(object) = value.as_object_mut() {
            object.remove("panel_states");
        }
        let snapshot = WorkspaceSnapshot::from_json(&serde_json::to_string(&value)?)?;
        assert!(snapshot.panel_states.is_empty());
        assert!(snapshot.model.contains_panel(&PanelId::new("editor")));
        Ok(())
    }

    /// CRI-11: oversized files are rejected before being read into memory.
    #[test]
    fn oversized_snapshot_is_rejected_without_reading_it() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = temp_dir("oversized");
        let path = dir.join("workspace.json");
        // Closed at the end of the statement: `drop` of a `File` is a no-op
        // on wasm32 (clippy::drop_non_drop there).
        std::fs::File::create(&path)?.set_len(MAX_SNAPSHOT_BYTES + 1)?;
        assert!(matches!(
            WorkspaceSnapshot::load(&path),
            Err(PersistenceError::CorruptedData(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

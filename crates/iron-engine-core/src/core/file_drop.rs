//! App-F2: window-wide OS file drop, shared by the hosts, `WinitApp::with_on_file_drop`
//! and the `FileDropTarget` widget.
//!
//! Native hosts deliver one `DomEventKind::FileDrop(path)` per file (winit
//! sends one `DroppedFile` per file). A [`FileDropBatcher`] collects the files
//! of one gesture and hands them over together at the next idle point (the
//! host's `about_to_wait`, the widget's next `tick`), as a [`FileDropBatch`].
//!
//! The browser has no paths: the web host reads each dropped `File` and
//! [stashes](stash_web_file) its bytes under a synthetic `web-drop://<n>/<name>`
//! path before delivering the same `FileDrop` event, so the batch carries
//! [`DroppedFile::bytes`] there instead of a real path.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Prefix of the synthetic paths the web host gives dropped browser files.
pub const WEB_DROP_PREFIX: &str = "web-drop://";

/// One dropped file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedFile {
    /// Real path (desktop) or synthetic `web-drop://<n>/<name>` (browser).
    pub path: PathBuf,
    /// File name with extension.
    pub name: String,
    /// Contents, when the host read them (browser only; `None` on desktop,
    /// where the application opens `path` itself).
    pub bytes: Option<Arc<[u8]>>,
}
impl DroppedFile {
    /// Builds the entry for a delivered path, taking stashed browser bytes.
    pub fn from_delivered(path: &str) -> Self {
        let bytes = take_web_file(path);
        let name = path
            .strip_prefix(WEB_DROP_PREFIX)
            .and_then(|rest| rest.split_once('/').map(|(_, name)| name.to_owned()))
            .or_else(|| {
                Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| path.to_owned());
        Self {
            path: PathBuf::from(path),
            name,
            bytes,
        }
    }
    /// Lower-case extension without the dot (`"mp4"`), if any.
    pub fn extension(&self) -> Option<String> {
        Path::new(&self.name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
    }
}

/// The files of one drop gesture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileDropBatch {
    /// Accepted files, in delivery order.
    pub files: Vec<DroppedFile>,
    /// Files the extension filter turned down.
    pub rejected: Vec<DroppedFile>,
    /// Drop position in window logical pixels (last known pointer position).
    pub position: (f32, f32),
}
impl FileDropBatch {
    /// Paths of the accepted files.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }
}

/// Accepted extensions (case-insensitive, without dot). Empty accepts all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionFilter(Vec<String>);
impl ExtensionFilter {
    /// Accepts every file.
    pub fn any() -> Self {
        Self(Vec::new())
    }
    /// Accepts only these extensions (`["mp4", ".MOV"]`).
    pub fn of<S: AsRef<str>>(extensions: impl IntoIterator<Item = S>) -> Self {
        Self(
            extensions
                .into_iter()
                .map(|e| e.as_ref().trim_start_matches('.').to_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
        )
    }
    /// Whether `file` passes.
    pub fn accepts(&self, file: &DroppedFile) -> bool {
        self.0.is_empty() || file.extension().is_some_and(|ext| self.0.contains(&ext))
    }
}

/// Collects per-file drop events into one batch per gesture.
#[derive(Debug, Default)]
pub struct FileDropBatcher {
    filter: ExtensionFilter,
    pending: Option<FileDropBatch>,
}
impl FileDropBatcher {
    /// Batcher with an extension filter.
    pub fn new(filter: ExtensionFilter) -> Self {
        Self {
            filter,
            pending: None,
        }
    }
    /// Replaces the filter.
    pub fn set_filter(&mut self, filter: ExtensionFilter) {
        self.filter = filter;
    }
    /// Records one delivered file at `position`.
    pub fn push(&mut self, path: &str, position: (f32, f32)) {
        let file = DroppedFile::from_delivered(path);
        let batch = self.pending.get_or_insert_with(FileDropBatch::default);
        batch.position = position;
        if self.filter.accepts(&file) {
            batch.files.push(file);
        } else {
            batch.rejected.push(file);
        }
    }
    /// Whether files are waiting for [`take`](Self::take).
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
    /// The batch collected since the last call, if any.
    pub fn take(&mut self) -> Option<FileDropBatch> {
        self.pending.take()
    }
}

thread_local! {
    static WEB_FILES: RefCell<HashMap<String, Arc<[u8]>>> = RefCell::new(HashMap::new());
}

/// Web hosts: keeps the bytes of a dropped browser file under its synthetic
/// path until the batch that delivers it takes them.
pub fn stash_web_file(path: &str, bytes: Arc<[u8]>) {
    WEB_FILES.with(|files| {
        files.borrow_mut().insert(path.to_owned(), bytes);
    });
}

/// Takes the stashed bytes of a synthetic path (once).
pub fn take_web_file(path: &str) -> Option<Arc<[u8]>> {
    if !path.starts_with(WEB_DROP_PREFIX) {
        return None;
    }
    WEB_FILES.with(|files| files.borrow_mut().remove(path))
}

/// Drops the stashed bytes of a synthetic path nobody took. A host calls it
/// once the file event was delivered, so a drop no handler and no widget
/// reads does not keep its bytes for the life of the page.
pub fn release_web_file(path: &str) {
    drop(take_web_file(path));
}

/// Synthetic path of the `index`-th browser file named `name`.
pub fn web_drop_path(index: u64, name: &str) -> String {
    format!("{WEB_DROP_PREFIX}{index}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_and_filters() {
        let mut b = FileDropBatcher::new(ExtensionFilter::of([".MP4", "mov"]));
        assert!(!b.has_pending());
        b.push("C:/v/a.mp4", (1.0, 2.0));
        b.push("C:/v/b.txt", (1.0, 2.0));
        b.push("C:/v/c.MOV", (3.0, 4.0));
        let batch = b.take();
        assert!(batch.is_some());
        let batch = batch.unwrap_or_default();
        assert_eq!(batch.files.len(), 2);
        assert_eq!(batch.rejected.len(), 1);
        assert_eq!(batch.position, (3.0, 4.0));
        assert_eq!(batch.files.first().map(|f| f.name.as_str()), Some("a.mp4"));
        assert!(b.take().is_none());
    }

    #[test]
    fn release_drops_unclaimed_bytes() {
        let path = web_drop_path(8, "x.bin");
        stash_web_file(&path, Arc::from(&b"abc"[..]));
        release_web_file(&path);
        assert!(take_web_file(&path).is_none());
        release_web_file(&path); // nothing left: harmless
    }

    #[test]
    fn web_files_carry_bytes_once() {
        let path = web_drop_path(7, "clip.mp4");
        stash_web_file(&path, Arc::from(&b"abc"[..]));
        let file = DroppedFile::from_delivered(&path);
        assert_eq!(file.name, "clip.mp4");
        assert_eq!(file.bytes.as_deref(), Some(&b"abc"[..]));
        assert!(take_web_file(&path).is_none());
    }
}

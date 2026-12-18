//! Files dragged in from the operating system, shared by the hosts,
//! `WinitApp::with_on_file_drop` and the drop targets (`Md3DropTarget`,
//! `FileDropTarget`, `Md3FileDropZone`).
//!
//! A file drag is a session of [`crate::core::drag_drop`] with no source
//! widget: when files come over a window the host opens it with
//! [`start_host_drag`](crate::core::drag_drop::start_host_drag) and a
//! [`FileDropBatch`] payload ([`FileDropBatch::drag_start`]), routes it with
//! the pointer the operating system reports, and closes it on the drop or
//! when the files leave. Targets take it like any payload: `DragOver`,
//! `DragEnter`, `DragLeave`, `Drop`.
//!
//! **While the files hover**, the batch holds the files the platform names
//! at that point (Windows, macOS and X11 do, the browser does not): an
//! empty `files` means "files, not yet named". **At the drop** the host
//! replaces the payload with the delivered files
//! ([`set_host_drag_data`](crate::core::drag_drop::set_host_drag_data)),
//! all of one gesture together (winit sends one `DroppedFile` per file; a
//! [`FileDropBatcher`] collects them), so a target hears one `Drop`.
//!
//! The browser has no paths: the web host reads each dropped `File` and
//! [stashes](stash_web_file) its bytes under a synthetic `web-drop://<n>/<name>`
//! path before delivering it, so the batch carries [`DroppedFile::bytes`]
//! there instead of a real path.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::coords::LogicalPoint;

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
        Self {
            bytes: take_web_file(path),
            ..Self::named(path)
        }
    }
    /// The entry of a file the platform names while it hovers: its path and
    /// name, no contents (stashed browser bytes stay for the drop).
    pub fn named(path: &str) -> Self {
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
            bytes: None,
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
    /// Where the files are (dropped, or hovering), in the window's logical
    /// pixels: the point the platform reported last.
    pub position: LogicalPoint,
}

/// Names a label lists before it counts the rest.
const LABEL_NAMES: usize = 3;
impl FileDropBatch {
    /// Paths of the accepted files.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    /// The label of the drag session: the first names, comma separated,
    /// and how many more there are (`"a.mp4, b.txt, c.png +1998"`); empty
    /// while the platform has not named them. Its cost does not grow with
    /// the number of files.
    ///
    /// ```
    /// use iron_engine_core::core::file_drop::{DroppedFile, FileDropBatch};
    ///
    /// let mut batch = FileDropBatch::default();
    /// batch.files = ["a.mp4", "b.txt"].map(DroppedFile::named).to_vec();
    /// assert_eq!(batch.label(), "a.mp4, b.txt");
    /// batch.files.extend((0..5).map(|i| DroppedFile::named(&format!("{i}.png"))));
    /// assert_eq!(batch.label(), "a.mp4, b.txt, 0.png +4");
    /// ```
    pub fn label(&self) -> String {
        let mut label = String::new();
        for file in self.files.iter().chain(&self.rejected).take(LABEL_NAMES) {
            if !label.is_empty() {
                label.push_str(", ");
            }
            label.push_str(&file.name);
        }
        let more = (self.files.len() + self.rejected.len()).saturating_sub(LABEL_NAMES);
        if more > 0 {
            label.push_str(&format!(" +{more}"));
        }
        label
    }

    /// The same files sorted again by `filter`: the ones it turns down go
    /// to `rejected`. A target with its own extensions calls it on the
    /// batch it receives.
    pub fn filtered(&self, filter: &ExtensionFilter) -> Self {
        let (files, rejected) = self
            .files
            .iter()
            .chain(&self.rejected)
            .cloned()
            .partition(|file| filter.accepts(file));
        Self {
            files,
            rejected,
            position: self.position,
        }
    }

    /// Whether `filter` lets at least one of the files through, or the
    /// files are not named yet (a hover in the browser): what a target
    /// that filters by extension answers while the files hover.
    pub fn may_pass(&self, filter: &ExtensionFilter) -> bool {
        (self.files.is_empty() && self.rejected.is_empty())
            || self
                .files
                .iter()
                .chain(&self.rejected)
                .any(|f| filter.accepts(f))
    }

    /// The drag session of this batch, for
    /// [`start_host_drag`](crate::core::drag_drop::start_host_drag): a copy
    /// labelled with the file names, with no preview (the operating system
    /// draws its own image).
    pub fn drag_start(self) -> crate::core::drag_drop::DragStart {
        crate::core::drag_drop::DragStart::new(self.drag_data())
            .with_effects(crate::core::drag_drop::DragEffect::Copy)
            .with_preview(crate::core::drag_drop::DragPreview::Hidden)
    }

    /// The batch as a drag payload, labelled with the file names.
    pub fn drag_data(self) -> crate::core::drag_drop::DragData {
        let label = self.label();
        crate::core::drag_drop::DragData::new(self).with_label(label)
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
    pub fn push(&mut self, path: &str, position: LogicalPoint) {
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

iron_thread_store::thread_store! {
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
        b.push("C:/v/a.mp4", LogicalPoint::new(1.0, 2.0));
        b.push("C:/v/b.txt", LogicalPoint::new(1.0, 2.0));
        b.push("C:/v/c.MOV", LogicalPoint::new(3.0, 4.0));
        let batch = b.take();
        assert!(batch.is_some());
        let batch = batch.unwrap_or_default();
        assert_eq!(batch.files.len(), 2);
        assert_eq!(batch.rejected.len(), 1);
        assert_eq!(batch.position, LogicalPoint::new(3.0, 4.0));
        assert_eq!(batch.files.first().map(|f| f.name.as_str()), Some("a.mp4"));
        assert!(b.take().is_none());
    }

    #[test]
    fn a_batch_names_its_files_refilters_and_starts_a_copy_without_preview() {
        let mut b = FileDropBatcher::default();
        b.push("C:/v/a.mp4", LogicalPoint::new(1.0, 2.0));
        b.push("C:/v/b.txt", LogicalPoint::new(1.0, 2.0));
        let batch = b.take().unwrap_or_default();
        assert_eq!(batch.label(), "a.mp4, b.txt");
        let only_video = ExtensionFilter::of(["mp4"]);
        let sorted = batch.filtered(&only_video);
        assert_eq!(sorted.files.len(), 1);
        assert_eq!(sorted.rejected.len(), 1);
        assert!(batch.may_pass(&only_video));
        assert!(!batch.may_pass(&ExtensionFilter::of(["png"])));
        // Not named yet (a browser hover): any filter may pass.
        assert!(FileDropBatch::default().may_pass(&ExtensionFilter::of(["png"])));
        let start = batch.drag_start();
        assert_eq!(start.data.label(), "a.mp4, b.txt");
        assert!(start.data.is::<FileDropBatch>());
        assert_eq!(
            start.effects,
            crate::core::drag_drop::DragEffect::Copy.into()
        );
        assert!(matches!(
            start.preview,
            crate::core::drag_drop::DragPreview::Hidden
        ));
    }

    #[test]
    fn the_label_of_many_files_is_capped() {
        let batch = FileDropBatch {
            files: (0..2_000)
                .map(|i| DroppedFile::named(&format!("C:/v/{i}.mp4")))
                .collect(),
            rejected: vec![DroppedFile::named("C:/v/x.txt")],
            ..FileDropBatch::default()
        };
        assert_eq!(batch.label(), "0.mp4, 1.mp4, 2.mp4 +1998");
        assert_eq!(batch.drag_data().label(), "0.mp4, 1.mp4, 2.mp4 +1998");
    }

    #[test]
    fn a_named_file_leaves_its_bytes_for_the_drop() {
        let path = web_drop_path(7_001, "clip.mp4");
        stash_web_file(&path, Arc::from(&b"xyz"[..]));
        let hovered = DroppedFile::named(&path);
        assert_eq!(hovered.name, "clip.mp4");
        assert!(hovered.bytes.is_none());
        let dropped = DroppedFile::from_delivered(&path);
        assert_eq!(dropped.bytes.as_deref(), Some(&b"xyz"[..]));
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

//! Contract for native dialogs (open, save, message).

use crate::{NativeWindowHandle, PlatformResult};
use std::path::{Path, PathBuf};

/// What a selection dialog picks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PickTarget {
    #[default]
    /// Existing files.
    Files,
    /// Existing folders.
    Folders,
}

/// Request to select files or folders (one or several).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PickRequest {
    /// Title, initial folder, filters (files only) and owner.
    pub dialog: FileDialogRequest,
    /// Files or folders.
    pub target: PickTarget,
    /// Allows choosing several items.
    pub multiple: bool,
}

/// Completion of [`NativeDialogs::pick_async`]; empty = cancelled.
pub type PickCallback = Box<dyn FnOnce(PlatformResult<Vec<PathBuf>>) + Send + 'static>;

/// Description, as plain `Send` data, of a file dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDialogRequest {
    /// Title of the dialog window.
    pub title: String,
    /// Initial folder; a file path opens the folder that contains it.
    pub directory: Option<PathBuf>,
    /// Suggested name (save dialog).
    pub file_name: Option<String>,
    /// `(label, patterns)` pairs with patterns separated by `;`, e.g. `("JSON", "*.json")`.
    /// Every platform reads them by the rule of [`normalize_file_filters`]:
    /// one choice per pair, and `*` / `*.*` is an extra "All files" choice.
    pub filters: Vec<(String, String)>,
    /// Owner window; the dialog is modal to it.
    pub owner: Option<NativeWindowHandle>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// Severity of a native message.
pub enum MessageLevel {
    #[default]
    /// Information.
    Info,
    /// Warning.
    Warning,
    /// Error.
    Error,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// Set of buttons of a native message.
pub enum MessageButtons {
    #[default]
    /// Only "OK".
    Ok,
    /// "OK" and "Cancel".
    OkCancel,
    /// "Yes" and "No".
    YesNo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Button chosen by the user.
pub enum MessageResponse {
    /// "OK".
    Ok,
    /// "Cancel" (or dialog closed).
    Cancel,
    /// "Yes".
    Yes,
    /// "No".
    No,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
/// Description, as plain data, of a native message.
pub struct MessageRequest {
    /// Title of the message window.
    pub title: String,
    /// Text of the message.
    pub text: String,
    /// Severity of the message.
    pub level: MessageLevel,
    /// Buttons offered.
    pub buttons: MessageButtons,
    /// Owner window; the message is modal to it.
    pub owner: Option<NativeWindowHandle>,
}

/// Modal dialogs. They block the calling thread until the user answers:
/// use a worker (`spawn_blocking`) to keep the window painting.
/// `Ok(None)` for open/save means cancelled.
pub trait NativeDialogs: Send + Sync {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait. A platform that answers with those defaults
    /// overrides only this method.
    fn dialogs_platform(&self) -> &'static str {
        "this platform"
    }
    /// Opens the open-file dialog; `None` when the user cancels.
    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>>;
    /// Opens the save-file dialog; `None` when the user cancels.
    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>>;
    /// Shows a message and returns the chosen button.
    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse>;
    /// Delivers `contents` as a download (`file_name`, `mime` type),
    /// without a save dialog. The default is `Unsupported`; the browser implements it.
    fn download_text(&self, file_name: &str, mime: &str, contents: &str) -> PlatformResult<()> {
        let _ = (file_name, mime, contents);
        Err(crate::PlatformError::unsupported(
            "file download",
            self.dialogs_platform(),
        ))
    }
    /// Delivers `bytes` as a download (`file_name`, `mime` type),
    /// without a save dialog. The default is `Unsupported`; the browser implements it.
    fn download_bytes(&self, file_name: &str, mime: &str, bytes: &[u8]) -> PlatformResult<()> {
        let _ = (file_name, mime, bytes);
        Err(crate::PlatformError::unsupported(
            "file download",
            self.dialogs_platform(),
        ))
    }
    /// Picks one or several files or folders and blocks until the
    /// user answers; empty means cancelled. The default only handles
    /// "one file" (via [`open_file`](Self::open_file)); folders and
    /// multiple selection are `Unsupported` until the platform implements them.
    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        if request.target == PickTarget::Files && !request.multiple {
            return self
                .open_file(&request.dialog)
                .map(|path| path.into_iter().collect());
        }
        Err(crate::PlatformError::unsupported(
            "folder picker or multiple file selection",
            self.dialogs_platform(),
        ))
    }
    /// Callback-returning form of [`pick`](Self::pick). The
    /// default calls `pick` on the calling thread (the service runs it on its
    /// own thread); the browser overrides it with an `<input type=file>` and delivers
    /// the answer when the `change` event arrives.
    fn pick_async(&self, request: PickRequest, on_done: PickCallback) {
        on_done(self.pick(&request));
    }
    /// `true` when [`pick_async`](Self::pick_async) does not block
    /// (the service then does not create a thread). Default `false`.
    fn pick_is_nonblocking(&self) -> bool {
        false
    }
    /// Opens the file manager at the folder of `path` with the item
    /// selected ("Show in Explorer"). Default `Unsupported`.
    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        Err(crate::PlatformError::unsupported(
            "reveal in file manager",
            self.dialogs_platform(),
        ))
    }
}

/// One entry of the file-type list of a file dialog, after
/// [`normalize_file_filters`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTypeFilter {
    /// Label shown in the list, trimmed.
    pub label: String,
    /// Glob patterns, each `*.ext` or `*` (all files). Never empty.
    pub patterns: Vec<String>,
}

impl FileTypeFilter {
    /// `true` for the "All files" entry (a `*` or `*.*` pattern).
    pub fn is_all_files(&self) -> bool {
        self.patterns.iter().any(|p| p == "*")
    }

    /// Extensions without the dot (`png`), in order; empty for "All files".
    pub fn extensions(&self) -> impl Iterator<Item = &str> {
        self.patterns.iter().filter_map(|p| plain_extension(p))
    }
}

/// The extension of a `*.ext` pattern; `None` for every other pattern
/// (`*`, or a name or glob such as `report*.txt`).
fn plain_extension(pattern: &str) -> Option<&str> {
    pattern
        .strip_prefix("*.")
        .filter(|ext| !ext.contains(['*', '?']))
}

/// The one rule every platform applies to [`FileDialogRequest::filters`],
/// the convention of the Windows common item dialog, GTK, Qt and the
/// Freedesktop file chooser portal:
///
/// - each `(label, patterns)` pair is one choice in the dialog's file-type
///   list, in the given order; patterns are separated by `;`;
/// - `png`, `.png` and `*.png` are the same pattern, written `*.png`;
/// - `*`, `*.*` and `.*` mean "all files", written `*`: that choice lists every
///   file and does **not** remove the other choices;
/// - a pattern with a wildcard other than `*.ext` (`report*.txt`) is kept as
///   written, since it is a glob and not an extension;
/// - a pattern repeated in one choice (ignoring letter case) is kept once;
///   blank patterns and choices left with no pattern or with a blank label
///   are dropped.
///
/// Platforms with no file-type list (the browser's `<input accept>`, a macOS
/// panel without an accessory view) use [`allowed_extensions`].
pub fn normalize_file_filters(filters: &[(String, String)]) -> Vec<FileTypeFilter> {
    let mut out = Vec::new();
    for (label, patterns) in filters {
        let mut list: Vec<String> = Vec::new();
        for raw in patterns.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let pattern = match raw {
                "*" | "*.*" | ".*" => "*".to_owned(),
                _ => {
                    let ext = raw
                        .strip_prefix("*.")
                        .or_else(|| raw.strip_prefix('.'))
                        .unwrap_or(raw);
                    if ext.is_empty() {
                        continue;
                    }
                    if ext.contains(['*', '?']) {
                        // A wildcard name such as `report*.txt` is a glob
                        // as written; it is not an extension.
                        raw.to_owned()
                    } else {
                        format!("*.{ext}")
                    }
                }
            };
            if !list.iter().any(|p| p.eq_ignore_ascii_case(&pattern)) {
                list.push(pattern);
            }
        }
        let label = label.trim();
        if !label.is_empty() && !list.is_empty() {
            out.push(FileTypeFilter {
                label: label.to_owned(),
                patterns: list,
            });
        }
    }
    out
}

/// For platforms with no file-type list, the extensions (without the
/// dot) a file may have, from every choice, in order and without repeats
/// (ignoring letter case). `None` means no restriction: there are no filters,
/// or one choice is "All files".
pub fn allowed_extensions(filters: &[(String, String)]) -> Option<Vec<String>> {
    let normalized = normalize_file_filters(filters);
    if normalized.is_empty() || normalized.iter().any(FileTypeFilter::is_all_files) {
        return None;
    }
    // A name or glob cannot be written as an extension list, so no
    // restriction is expressed rather than a wrong one.
    if normalized
        .iter()
        .flat_map(|f| f.patterns.iter())
        .any(|p| plain_extension(p).is_none())
    {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for ext in normalized.iter().flat_map(FileTypeFilter::extensions) {
        if !out.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
            out.push(ext.to_owned());
        }
    }
    Some(out)
}

#[cfg(test)]
mod file_filter_tests {
    use super::{allowed_extensions, normalize_file_filters, FileTypeFilter};

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(l, p)| ((*l).to_owned(), (*p).to_owned()))
            .collect()
    }

    fn entry(label: &str, patterns: &[&str]) -> FileTypeFilter {
        FileTypeFilter {
            label: label.to_owned(),
            patterns: patterns.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    #[test]
    fn all_files_is_one_more_choice_not_a_reset() {
        let found = normalize_file_filters(&pairs(&[("PNG", "*.png"), ("All files", "*.*")]));
        assert_eq!(
            found,
            vec![entry("PNG", &["*.png"]), entry("All files", &["*"])]
        );
        assert!(found.get(1).is_some_and(FileTypeFilter::is_all_files));
    }

    #[test]
    fn spellings_of_one_extension_are_the_same_pattern() {
        let found = normalize_file_filters(&pairs(&[(" Images ", "png; .png ;*.PNG;jpg;;*.;.")]));
        assert_eq!(found, vec![entry("Images", &["*.png", "*.jpg"])]);
        assert_eq!(normalize_file_filters(&pairs(&[("Empty", " ; ")])), vec![]);
    }

    #[test]
    fn a_pattern_with_wildcards_is_kept_as_written() {
        let found = normalize_file_filters(&pairs(&[("Text", "report*.txt;.*")]));
        assert_eq!(found, vec![entry("Text", &["report*.txt", "*"])]);
        assert_eq!(
            allowed_extensions(&pairs(&[("Text", "report*.txt")])),
            None,
            "a wildcard name cannot be written as an extension list"
        );
    }

    #[test]
    fn a_choice_with_an_empty_label_is_dropped() {
        assert_eq!(
            normalize_file_filters(&pairs(&[("  ", "*.png"), ("PNG", "*.png")])),
            vec![entry("PNG", &["*.png"])]
        );
    }

    #[test]
    fn without_a_list_all_files_lifts_the_restriction() {
        assert_eq!(allowed_extensions(&[]), None);
        assert_eq!(
            allowed_extensions(&pairs(&[("PNG", "*.png"), ("All", "*")])),
            None
        );
        assert_eq!(
            allowed_extensions(&pairs(&[("Images", "*.png;*.jpg"), ("PNG", "*.PNG")])),
            Some(vec!["png".to_owned(), "jpg".to_owned()])
        );
    }
}

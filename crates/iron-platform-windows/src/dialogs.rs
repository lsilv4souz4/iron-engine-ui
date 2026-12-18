//! Common Item Dialog (`IFileOpenDialog` / `IFileSaveDialog`) wrapper.
//!
//! [`show_file_dialog`] blocks the calling thread until the user answers, so
//! a UI should call it from a worker thread (the safe layer in
//! `iron-engine-ui` does this). COM is initialized as a single-threaded
//! apartment for the duration of the call, as the Shell dialogs require.
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::core::{Interface, HRESULT, HSTRING, PCWSTR};
use windows::Win32::{
    Foundation::{ERROR_CANCELLED, HWND, RPC_E_CHANGED_MODE},
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    },
    UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog,
        IFileSaveDialog, ILCreateFromPathW, ILFree, IShellItem, SHCreateItemFromParsingName,
        SHOpenFolderAndSelectItems, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
        FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    },
};

/// Which Common Item Dialog to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDialogKind {
    /// Open dialog: pick an existing file.
    Open,
    /// Save dialog: choose a file name to write.
    Save,
}

/// Plain-data description of a dialog; `Send`, so it can cross to a worker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeFileDialog {
    /// Window title of the dialog.
    pub title: String,
    /// Folder shown first. A path to a file opens its parent folder.
    pub folder: Option<PathBuf>,
    /// Initial file name in the name box (mostly for save dialogs).
    pub file_name: Option<String>,
    /// `(label, patterns)` pairs, patterns separated by `;`, e.g. `("JSON", "*.json")`.
    pub filters: Vec<(String, String)>,
    /// Owner window (`HWND` as an integer). The dialog is modal to it.
    pub owner: Option<isize>,
}

/// Balances a successful `CoInitializeEx` on drop.
struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn enter() -> windows::core::Result<Self> {
        // SAFETY: no reserved pointer; the result decides whether a matching
        // CoUninitialize is owed by this thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_ok() {
            Ok(Self { initialized: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // Another apartment model is already active on this thread; use it
            // without taking ownership of the initialization.
            Ok(Self { initialized: false })
        } else {
            Err(windows::core::Error::from_hresult(hr))
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: pairs the successful CoInitializeEx on this same thread;
            // every COM object of the call was released before the guard drops.
            unsafe { CoUninitialize() };
        }
    }
}

/// Removes the verbatim prefix (`\\?\C:\…`, `\\?\UNC\server\…`) that
/// `fs::canonicalize` adds: the Shell parsing functions reject it.
fn shell_path(path: &Path) -> PathBuf {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    let plain = if let Some(rest) = wide.strip_prefix(unc.as_slice()) {
        let mut out: Vec<u16> = r"\\".encode_utf16().collect();
        out.extend_from_slice(rest);
        out
    } else if let Some(rest) = wide.strip_prefix(verbatim.as_slice()) {
        rest.to_vec()
    } else {
        return path.to_path_buf();
    };
    PathBuf::from(std::ffi::OsString::from_wide(&plain))
}

/// Folder the dialog opens in: a directory is used as is; anything else (an
/// existing file or a file name still to be created) opens its parent.
fn initial_folder(path: &Path) -> Option<&Path> {
    if path.is_dir() {
        Some(path)
    } else {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
    }
}

fn shell_item(path: &Path) -> Option<IShellItem> {
    let folder = shell_path(initial_folder(path)?);
    let wide = HSTRING::from(folder.as_os_str());
    // SAFETY: `wide` is a NUL-terminated string alive for the call; no bind context.
    unsafe { SHCreateItemFromParsingName::<_, Option<&IBindCtx>, IShellItem>(&wide, None) }.ok()
}

/// `(label, spec)` pairs for `SetFileTypes`, by the shared rule of
/// [`iron_platform::normalize_file_filters`]: `png` becomes `*.png`, and
/// `*` / `*.*` is one more "All files" choice, written `*.*`.
fn filter_specs(filters: &[(String, String)]) -> Vec<(String, String)> {
    iron_platform::normalize_file_filters(filters)
        .into_iter()
        .map(|filter| {
            let patterns: Vec<&str> = filter
                .patterns
                .iter()
                .map(|p| if p == "*" { "*.*" } else { p.as_str() })
                .collect();
            (filter.label, patterns.join(";"))
        })
        .collect()
}

fn configure(
    dialog: &IFileDialog,
    request: &NativeFileDialog,
    kind: FileDialogKind,
) -> windows::core::Result<()> {
    // Keep the UTF-16 buffers alive while the dialog copies them.
    let names: Vec<(HSTRING, HSTRING)> = filter_specs(&request.filters)
        .iter()
        .map(|(label, spec)| (HSTRING::from(label.as_str()), HSTRING::from(spec.as_str())))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .map(|(label, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(label.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    // SAFETY: `dialog` is a live interface; every string argument is a
    // NUL-terminated buffer (`names`, locals) that outlives the call, and the
    // dialog copies what it keeps.
    unsafe {
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        options |= match kind {
            FileDialogKind::Open => FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST,
            FileDialogKind::Save => FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST,
        };
        dialog.SetOptions(options)?;
        if !request.title.is_empty() {
            dialog.SetTitle(&HSTRING::from(request.title.as_str()))?;
        }
        if !specs.is_empty() {
            dialog.SetFileTypes(&specs)?;
        }
        if let Some(name) = request.file_name.as_deref().filter(|name| !name.is_empty()) {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        if let Some(item) = request.folder.as_deref().and_then(shell_item) {
            dialog.SetFolder(&item)?;
        }
    }
    Ok(())
}

fn run(request: &NativeFileDialog, kind: FileDialogKind) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: COM is initialized on this thread by the caller; the CLSIDs
    // match the requested interfaces.
    let dialog: IFileDialog = unsafe {
        match kind {
            FileDialogKind::Open => {
                CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?
                    .cast()?
            }
            FileDialogKind::Save => {
                CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?
                    .cast()?
            }
        }
    };
    configure(&dialog, request, kind)?;
    let owner = request
        .owner
        .map(|hwnd| HWND(hwnd as *mut core::ffi::c_void));
    // SAFETY: the owner is either None or a window handle supplied by the
    // caller; Show only uses it as the modal parent and validates it.
    if let Err(error) = unsafe { dialog.Show(owner) } {
        if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(None);
        }
        return Err(error);
    }
    // SAFETY: Show succeeded, so a result item exists; the PWSTR returned by
    // GetDisplayName is owned by us and released with CoTaskMemFree after
    // being copied into an owned String.
    unsafe {
        let item = dialog.GetResult()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        // OsString keeps paths with unpaired surrogates intact.
        let path = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.as_ptr() as *const core::ffi::c_void));
        Ok(Some(PathBuf::from(path)))
    }
}

/// Copies a shell item's file-system path and frees the COM string.
fn item_path(item: &IShellItem) -> windows::core::Result<PathBuf> {
    // SAFETY: `item` is a live shell item; the PWSTR returned by
    // GetDisplayName is owned by us, copied into an OsString and then freed
    // exactly once with CoTaskMemFree.
    unsafe {
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.as_ptr() as *const core::ffi::c_void));
        Ok(PathBuf::from(path))
    }
}

/// Open dialog for one or many files or folders
/// (`FOS_ALLOWMULTISELECT`, `FOS_PICKFOLDERS`). Empty means canceled.
fn run_pick(
    request: &NativeFileDialog,
    folders: bool,
    multiple: bool,
) -> windows::core::Result<Vec<PathBuf>> {
    // SAFETY: COM is initialized on this thread by the caller; the CLSID
    // matches the requested interface.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? };
    let base: IFileDialog = dialog.cast()?;
    let mut plain = request.clone();
    if folders {
        // Folder pickers ignore file-type filters; passing them fails.
        plain.filters.clear();
    }
    configure(&base, &plain, FileDialogKind::Open)?;
    // SAFETY: `base` is live; only option flags are changed.
    unsafe {
        let mut options = base.GetOptions()?;
        if folders {
            // FILEMUSTEXIST does not apply to folders.
            options = (options | FOS_PICKFOLDERS) & !FOS_FILEMUSTEXIST;
        }
        if multiple {
            options |= FOS_ALLOWMULTISELECT;
        }
        base.SetOptions(options)?;
    }
    let owner = request
        .owner
        .map(|hwnd| HWND(hwnd as *mut core::ffi::c_void));
    // SAFETY: the owner is None or a window handle from the host; Show uses
    // it only as the modal parent and validates it.
    if let Err(error) = unsafe { base.Show(owner) } {
        if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(Vec::new());
        }
        return Err(error);
    }
    // SAFETY: Show succeeded, so GetResults returns a live item array.
    let items = unsafe { dialog.GetResults()? };
    // SAFETY: `items` is the live array returned above.
    let count = unsafe { items.GetCount()? };
    let mut paths = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: `index < count` (see above).
        let item = unsafe { items.GetItemAt(index)? };
        paths.push(item_path(&item)?);
    }
    Ok(paths)
}

/// Why a file dialog could not be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileDialogError {
    /// COM could not be initialized on the calling thread.
    ComInit(windows::core::Error),
    /// The dialog failed: creation, configuration or reading the answer.
    Dialog(windows::core::Error),
}

impl std::fmt::Display for FileDialogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ComInit(error) => write!(f, "CoInitializeEx failed: {}", error.code()),
            Self::Dialog(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for FileDialogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ComInit(error) | Self::Dialog(error) => Some(error),
        }
    }
}

/// Why [`reveal_in_explorer`] could not show a path.
#[derive(Debug)]
#[non_exhaustive]
pub enum ShellRevealError {
    /// The path is empty.
    EmptyPath,
    /// The path could not be made absolute.
    Absolute {
        /// The path as given.
        path: PathBuf,
        /// What the system answered.
        source: std::io::Error,
    },
    /// Nothing exists at the path.
    NotFound {
        /// The absolute path.
        path: PathBuf,
    },
    /// COM could not be initialized on the calling thread.
    ComInit(windows::core::Error),
    /// The Shell could not make an item id of the path (`ILCreateFromPathW`).
    ItemId {
        /// The absolute path.
        path: PathBuf,
    },
    /// `SHOpenFolderAndSelectItems` failed.
    Shell(windows::core::Error),
}

impl std::fmt::Display for ShellRevealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPath => f.write_str("empty path"),
            Self::Absolute { source, .. } => source.fmt(f),
            Self::NotFound { path } => write!(f, "{} does not exist", path.display()),
            Self::ComInit(error) => write!(f, "CoInitializeEx failed: {}", error.code()),
            Self::ItemId { path } => write!(f, "ILCreateFromPathW failed for {}", path.display()),
            Self::Shell(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ShellRevealError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Absolute { source, .. } => Some(source),
            Self::ComInit(error) | Self::Shell(error) => Some(error),
            _ => None,
        }
    }
}

/// Shows an open dialog for files or folders, one or many, and
/// blocks until it closes. An empty vector means the user canceled.
pub fn show_pick_dialog(
    request: &NativeFileDialog,
    folders: bool,
    multiple: bool,
) -> Result<Vec<PathBuf>, FileDialogError> {
    let _apartment = ComApartment::enter().map_err(FileDialogError::ComInit)?;
    run_pick(request, folders, multiple).map_err(FileDialogError::Dialog)
}

/// Opens Explorer on the folder of `path` with the item selected
/// (`SHOpenFolderAndSelectItems`). A folder path opens its parent with the
/// folder selected.
pub fn reveal_in_explorer(path: &Path) -> Result<(), ShellRevealError> {
    if path.as_os_str().is_empty() {
        return Err(ShellRevealError::EmptyPath);
    }
    let absolute = std::path::absolute(path).map_err(|source| ShellRevealError::Absolute {
        path: path.to_path_buf(),
        source,
    })?;
    if !absolute.exists() {
        return Err(ShellRevealError::NotFound { path: absolute });
    }
    let _apartment = ComApartment::enter().map_err(ShellRevealError::ComInit)?;
    let wide = HSTRING::from(shell_path(&absolute).as_os_str());
    // SAFETY: `wide` is a NUL-terminated path alive for the call. The
    // returned ITEMIDLIST is owned by us and freed with ILFree below, after
    // SHOpenFolderAndSelectItems (which only reads it) returns.
    unsafe {
        let pidl = ILCreateFromPathW(&wide);
        if pidl.is_null() {
            return Err(ShellRevealError::ItemId { path: absolute });
        }
        // cidl = 0: `pidl` itself is the item to select in its parent folder.
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        result.map_err(ShellRevealError::Shell)
    }
}

/// Shows an open or save dialog and blocks until it closes.
/// `Ok(None)` means the user canceled.
pub fn show_file_dialog(
    kind: FileDialogKind,
    request: &NativeFileDialog,
) -> Result<Option<PathBuf>, FileDialogError> {
    let _apartment = ComApartment::enter().map_err(FileDialogError::ComInit)?;
    run(request, kind).map_err(FileDialogError::Dialog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_specs_follow_the_shared_rule() {
        let filters = vec![
            ("Images".to_owned(), "png; .jpg ;*.PNG".to_owned()),
            ("All files".to_owned(), "*".to_owned()),
        ];
        assert_eq!(
            filter_specs(&filters),
            vec![
                ("Images".to_owned(), "*.png;*.jpg".to_owned()),
                ("All files".to_owned(), "*.*".to_owned()),
            ]
        );
    }

    #[test]
    fn verbatim_prefixes_are_removed_for_the_shell() {
        assert_eq!(shell_path(Path::new(r"\\?\C:\a\b")), Path::new(r"C:\a\b"));
        assert_eq!(
            shell_path(Path::new(r"\\?\UNC\srv\share\x")),
            Path::new(r"\\srv\share\x")
        );
        assert_eq!(shell_path(Path::new(r"C:\a")), Path::new(r"C:\a"));
        assert_eq!(shell_path(Path::new(r"\\srv\s")), Path::new(r"\\srv\s"));
    }

    #[test]
    fn a_file_name_still_to_be_created_opens_its_parent_folder() {
        let dir = std::env::temp_dir();
        assert_eq!(initial_folder(&dir), Some(dir.as_path()));
        let missing = dir.join("iron-not-there-yet-7f3a.txt");
        assert_eq!(initial_folder(&missing), Some(dir.as_path()));
        assert_eq!(initial_folder(Path::new("name-only.txt")), None);
    }

    #[test]
    fn reveal_errors_name_the_path_and_keep_the_text() {
        let err = reveal_in_explorer(Path::new("")).err();
        assert!(matches!(err, Some(ShellRevealError::EmptyPath)));
        assert_eq!(err.map(|e| e.to_string()).as_deref(), Some("empty path"));
        let missing = std::env::temp_dir().join("iron-reveal-missing-5c1e");
        let err = reveal_in_explorer(&missing).err();
        assert!(matches!(&err, Some(ShellRevealError::NotFound { path }) if *path == missing));
        assert_eq!(
            err.map(|e| e.to_string()),
            Some(format!("{} does not exist", missing.display()))
        );
        let shell = ShellRevealError::Shell(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ));
        assert!(std::error::Error::source(&shell).is_some());
    }

    /// Every input here fails before COM or the Shell is reached, so no
    /// Explorer window opens.
    #[test]
    fn reveal_fails_before_opening_anything() -> std::io::Result<()> {
        // A relative path is made absolute against the working directory,
        // then found missing.
        let relative = Path::new("iron-reveal-relative-missing-91d2");
        let expected = std::env::current_dir()?.join(relative);
        assert!(!expected.exists());
        let err = reveal_in_explorer(relative).err();
        assert!(
            matches!(&err, Some(ShellRevealError::NotFound { path })
                if *path == expected && path.is_absolute()),
            "{err:?}"
        );
        assert_eq!(
            err.map(|e| e.to_string()),
            Some(format!("{} does not exist", expected.display()))
        );
        // An absolute path under a folder that does not exist either.
        let missing = std::env::temp_dir()
            .join("iron-reveal-missing-dir-91d2")
            .join("file.txt");
        let err = reveal_in_explorer(&missing).err();
        assert!(
            matches!(&err, Some(ShellRevealError::NotFound { path }) if *path == missing),
            "{err:?}"
        );
        // A NUL inside the path: the system cannot make it absolute, and the
        // error keeps the path as given and the OS answer as its source.
        let nul = Path::new("iron\0reveal");
        let err = reveal_in_explorer(nul).err();
        let Some(ShellRevealError::Absolute { path, source }) = &err else {
            return Err(std::io::Error::other(format!(
                "expected Absolute, got {err:?}"
            )));
        };
        assert_eq!(path, nul);
        assert_eq!(source.kind(), std::io::ErrorKind::InvalidInput);
        let err = err.as_ref().map(|e| e as &dyn std::error::Error);
        assert_eq!(
            err.map(ToString::to_string),
            Some(source.to_string()),
            "Display is the OS answer"
        );
        assert!(err.and_then(std::error::Error::source).is_some());
        Ok(())
    }

    #[test]
    fn dialog_errors_keep_the_hresult() {
        let hr = windows::Win32::Foundation::E_FAIL;
        let err = FileDialogError::ComInit(windows::core::Error::from_hresult(hr));
        assert!(matches!(&err, FileDialogError::ComInit(e) if e.code() == hr));
        assert_eq!(err.to_string(), format!("CoInitializeEx failed: {hr}"));
        let err = FileDialogError::Dialog(windows::core::Error::from_hresult(hr));
        assert_eq!(
            err.to_string(),
            windows::core::Error::from_hresult(hr).to_string()
        );
    }

    #[test]
    fn canonical_folders_still_become_shell_items() -> std::io::Result<()> {
        let _apartment = ComApartment::enter().map_err(std::io::Error::other)?;
        let canonical = std::fs::canonicalize(std::env::temp_dir())?;
        assert!(canonical.to_string_lossy().starts_with(r"\\?\"));
        assert!(shell_item(&canonical).is_some());
        Ok(())
    }
}

//! # Native Integration Services
//!
//! Clipboard, file dialogs and URL opening on top of the [`iron_platform`]
//! contracts. This module has **no** `cfg(target_os)` and no `unsafe`: the
//! implementation is chosen by `platform::detect()` (`iron-platform-detect`),
//! and the Windows FFI lives in `iron-platform-windows`.
//!
//! | Service | Windows | macOS | Linux | Web |
//! |---|---|---|---|---|
//! | Clipboard | Win32 `CF_UNICODETEXT`, no process spawned | `Unsupported` | `Unsupported` | `navigator.clipboard.writeText` (asynchronous write) plus a cache of the last copy or of the `paste` event; `Unsupported` outside `wasm32` |
//! | Dialogs | `IFileOpenDialog`/`IFileSaveDialog`, synchronous or on an STA thread; file and folder selection (`IFileOpenDialog` with `FOS_ALLOWMULTISELECT`/`FOS_PICKFOLDERS`) and "Show in Explorer" (`SHOpenFolderAndSelectItems`) | `Unsupported` | `Unsupported` | `Unsupported` for open/save (the browser hands out handles, not paths); selection through `<input type=file>` (`multiple`, `webkitdirectory`), names only; reveal `Unsupported` |
//! | URLs | `ShellExecuteW`, only http, https and mailto | `Unsupported` | `Unsupported` | `window.open(url, "_blank", "noopener,noreferrer")` after `validate_url`; `Unsupported` outside `wasm32` |
//!
//! macOS and Linux have no process-based utilities
//! (`pbcopy`, `xclip`, `xdg-open`): the contract stays honest with `Unsupported`
//! until a real native implementation exists.
//! On the Web, the clipboard and URLs are real on `wasm32` (crate
//! `iron-platform-web`); dialogs stay `Unsupported` until the contract
//! accepts a "picked file" type that carries no path.
//!
//! For tests, or to swap the platform, inject an [`iron_platform::PlatformServices`]
//! (for example the one from `iron_platform::mock::MockPlatform::services()`) with
//! [`PlatformServices::from_platform`], [`ClipboardService::with_backend`],
//! [`FileDialogService::with_dialogs`] and [`OpenUrlService::with_opener`].
//! [`FileDialogService::with_dialogs`] and [`OpenUrlService::with_opener`].
//!
//! Widgets reach the clipboard through the service installed on the UI thread
//! ([`install_widget_clipboard`]); without an installation, each thread uses an
//! isolated in-memory buffer, which keeps tests free of side effects on the OS.

use crate::widget_kit::platform::{self, Clipboard, NativeDialogs, PlatformError, UrlOpener};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
/// Errors of the platform services.
#[non_exhaustive]
pub enum ServiceError {
    /// Failure accessing the clipboard. The platform error is kept whole:
    /// a named system error stays reachable through `source()`.
    Clipboard(PlatformError),
    /// Failure in the file dialog (the platform error, kept whole).
    FileDialog(PlatformError),
    /// Failure opening a URL (the platform error, kept whole).
    OpenUrl(PlatformError),
    /// Operation not supported on the platform.
    Unsupported(String),
    /// Input/output error.
    Io(std::io::Error),
}

impl ServiceError {
    /// Message in the requested language (`service_*` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        self.message_with(UiStrings::of(locale))
    }

    /// Message from the given table, for a widget that reads the locale of its
    /// layout context (`UiStrings` of the context).
    pub fn message_with(&self, strings: &UiStrings) -> String {
        match self {
            Self::Clipboard(e) => fill(strings.service_clipboard_template, &[&detail(e)]),
            Self::FileDialog(e) => fill(strings.service_file_dialog_template, &[&detail(e)]),
            Self::OpenUrl(e) => fill(strings.service_open_url_template, &[&detail(e)]),
            Self::Unsupported(msg) => fill(strings.service_unsupported_template, &[msg.as_str()]),
            Self::Io(err) => fill(strings.service_io_template, &[err.to_string().as_str()]),
        }
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for ServiceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Clipboard(e) | Self::FileDialog(e) | Self::OpenUrl(e) => Some(e),
            Self::Unsupported(_) => None,
        }
    }
}

impl From<std::io::Error> for ServiceError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// `Unsupported` keeps its category; every other error gets the service's
/// category, with the platform error kept whole.
fn service_error(
    error: PlatformError,
    category: fn(PlatformError) -> ServiceError,
) -> ServiceError {
    match error {
        PlatformError::Unsupported { .. } => ServiceError::Unsupported(error.to_string()),
        other => category(other),
    }
}

/// The detail shown inside a service message: the platform's own text
/// (without the category prefix `PlatformError`'s `Display` adds).
fn detail(error: &PlatformError) -> String {
    match error {
        PlatformError::InvalidInput(why) | PlatformError::Failed(why) => why.clone(),
        PlatformError::System(cause) => cause.to_string(),
        _ => error.to_string(),
    }
}

fn isolated_unsupported(what: &str) -> ServiceError {
    ServiceError::Unsupported(format!(
        "the isolated clipboard only stores text ({what} not supported)"
    ))
}

#[derive(Clone)]
enum ClipboardBackend {
    Platform(Arc<dyn Clipboard>),
    Memory(Arc<Mutex<String>>),
}

/// Clipboard service.
///
/// Clones share the same state: copying in one clone and pasting in another
/// also works in isolated mode.
#[derive(Clone)]
pub struct ClipboardService {
    backend: ClipboardBackend,
}

impl std::fmt::Debug for ClipboardService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardService")
            .field("isolated", &self.is_isolated())
            .finish()
    }
}

impl Default for ClipboardService {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardService {
    /// Clipboard of the detected platform (`platform::shared()`).
    pub fn new() -> Self {
        Self::with_backend(platform::shared().clipboard.clone())
    }

    /// Clipboard over an injected implementation of the contract.
    pub fn with_backend(clipboard: Arc<dyn Clipboard>) -> Self {
        Self {
            backend: ClipboardBackend::Platform(clipboard),
        }
    }

    /// Creates an isolated instance for tests, with no side effects on the OS clipboard.
    pub fn new_isolated() -> Self {
        Self {
            backend: ClipboardBackend::Memory(Arc::new(Mutex::new(String::new()))),
        }
    }

    /// `true` when the service only uses the in-memory buffer and never touches the OS.
    pub fn is_isolated(&self) -> bool {
        matches!(self.backend, ClipboardBackend::Memory(_))
    }

    /// Gets the current clipboard text exactly as it is
    /// (line breaks and the trailing newline preserved).
    pub fn get_text(&self) -> Result<String, ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(buffer) => buffer
                .lock()
                .map(|lock| lock.clone())
                .map_err(|e| ServiceError::Clipboard(e.to_string().into())),
            ClipboardBackend::Platform(clipboard) => clipboard
                .get_text()
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }

    /// Plain text plus HTML where the platform supports it (otherwise
    /// plain text only; isolated mode stores only the text).
    pub fn set_text_and_html(&self, text: &str, html: &str) -> Result<(), ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(_) => self.set_text(text),
            ClipboardBackend::Platform(clipboard) => clipboard
                .set_text_and_html(text, html)
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }

    /// Decision 4: HTML fragment on the clipboard (`None` when there is no HTML).
    /// [`ServiceError::Unsupported`] where the platform cannot read HTML and in
    /// isolated mode.
    pub fn get_html(&self) -> Result<Option<String>, ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(_) => Err(isolated_unsupported("HTML")),
            ClipboardBackend::Platform(clipboard) => clipboard
                .get_html()
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }

    /// Decision 4: `true` when [`get_files`](Self::get_files) and
    /// [`set_files`](Self::set_files) work (currently: Windows).
    pub fn supports_files(&self) -> bool {
        match &self.backend {
            ClipboardBackend::Memory(_) => false,
            ClipboardBackend::Platform(clipboard) => clipboard.supports_files(),
        }
    }

    /// Decision 4: paths of copied files (for example media copied
    /// in Explorer with Ctrl+C). Empty list when there are no files;
    /// [`ServiceError::Unsupported`] where the platform does not support it and in
    /// isolated mode.
    pub fn get_files(&self) -> Result<Vec<PathBuf>, ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(_) => Err(isolated_unsupported("files")),
            ClipboardBackend::Platform(clipboard) => clipboard
                .get_files()
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }

    /// Decision 4: writes a list of files, which the system file manager
    /// pastes as a copy.
    pub fn set_files(&self, paths: &[PathBuf]) -> Result<(), ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(_) => Err(isolated_unsupported("files")),
            ClipboardBackend::Platform(clipboard) => clipboard
                .set_files(paths)
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }

    /// Sets the clipboard text. On failure the error is
    /// propagated and nothing partial is written.
    pub fn set_text(&self, text: &str) -> Result<(), ServiceError> {
        match &self.backend {
            ClipboardBackend::Memory(buffer) => {
                let mut lock = buffer
                    .lock()
                    .map_err(|e| ServiceError::Clipboard(e.to_string().into()))?;
                *lock = text.to_string();
                Ok(())
            }
            ClipboardBackend::Platform(clipboard) => clipboard
                .set_text(text)
                .map_err(|e| service_error(e, ServiceError::Clipboard)),
        }
    }
}

iron_thread_store::thread_store! {
    static WIDGET_CLIPBOARD: RefCell<Option<ClipboardService>> = const { RefCell::new(None) };
    static THREAD_FALLBACK_CLIPBOARD: ClipboardService = ClipboardService::new_isolated();
}

/// Installs the clipboard used by the widgets of the current thread (Ctrl+C/X/V in
/// `Md3TextField` and `Md3CodeEditor`) and returns the previous one.
///
/// The host (`WinitApp::run`) installs `ClipboardService::new()` on the UI thread
/// when the application did not install another one. Tests can install
/// `ClipboardService::new_isolated()` to inspect the contents.
pub fn install_widget_clipboard(service: ClipboardService) -> Option<ClipboardService> {
    WIDGET_CLIPBOARD.with(|slot| slot.borrow_mut().replace(service))
}

/// Removes the clipboard installed on the current thread, returning it.
pub fn take_widget_clipboard() -> Option<ClipboardService> {
    WIDGET_CLIPBOARD.with(|slot| slot.borrow_mut().take())
}

/// `true` when a clipboard was explicitly installed on this thread.
pub fn has_widget_clipboard() -> bool {
    WIDGET_CLIPBOARD.with(|slot| slot.borrow().is_some())
}

/// Clipboard the widgets of this thread use: the installed one or, lacking
/// one, an isolated buffer owned by the thread (never the OS one).
pub fn widget_clipboard() -> ClipboardService {
    WIDGET_CLIPBOARD
        .with(|slot| slot.borrow().clone())
        .unwrap_or_else(|| THREAD_FALLBACK_CLIPBOARD.with(Clone::clone))
}

/// Simulated response for deterministic tests of file dialog contracts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockDialogResponse {
    /// File or folder chosen by the user.
    Selected(PathBuf),
    /// Dialog canceled by the user.
    Canceled,
    /// Failure to show the dialog.
    Error(String),
}

/// File type filter, for example `FileFilter::new("JSON", ["*.json"])`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    /// Displayed name of the filter.
    pub name: String,
    /// File patterns accepted by the filter.
    pub patterns: Vec<String>,
}

impl FileFilter {
    /// Creates a filter with a name and patterns.
    pub fn new<I, S>(name: impl Into<String>, patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            name: name.into(),
            patterns: patterns.into_iter().map(Into::into).collect(),
        }
    }
}

/// Options of a file dialog. Plain `Send` data: they cross over to
/// the thread of the asynchronous dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDialogOptions {
    /// Dialog title.
    pub title: String,
    /// Initial folder; a file path opens the folder that contains it.
    pub directory: Option<PathBuf>,
    /// Suggested name in the name box (save dialog).
    pub file_name: Option<String>,
    /// File type filters.
    pub filters: Vec<FileFilter>,
    /// Owner window (HWND on Windows). The dialog is modal to it.
    owner: Option<isize>,
}

impl FileDialogOptions {
    /// Creates the dialog options with the given title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Sets the initial directory.
    pub fn with_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = Some(directory.into());
        self
    }

    /// Sets the suggested file name.
    pub fn with_file_name(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }

    /// Adds a file type filter.
    pub fn with_filter(mut self, filter: FileFilter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Makes the dialog modal to the given window (for example the app's `winit::window::Window`).
    /// No effect if the handle is not Win32.
    pub fn with_owner(mut self, window: &impl raw_window_handle::HasWindowHandle) -> Self {
        self.owner = window
            .window_handle()
            .ok()
            .and_then(|handle| match handle.as_raw() {
                raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                _ => None,
            });
        self
    }

    /// Owner by raw handle (for example `ctx.main_window_handle()`
    /// inside a job). Without any owner the dialog is parented to the main
    /// window the host recorded (`iron_platform::main_window`).
    pub fn with_owner_handle(mut self, window: Option<isize>) -> Self {
        self.owner = window;
        self
    }

    /// Owner the dialog will use: the explicit one or the main window.
    pub fn effective_owner(&self) -> Option<isize> {
        self.owner.or_else(platform::main_window)
    }

    /// HWND of the owner window, when set.
    pub fn owner(&self) -> Option<isize> {
        self.owner
    }

    fn to_request(&self) -> platform::FileDialogRequest {
        platform::FileDialogRequest {
            title: self.title.clone(),
            directory: self.directory.clone(),
            file_name: self.file_name.clone(),
            filters: self
                .filters
                .iter()
                .map(|filter| (filter.name.clone(), filter.patterns.join(";")))
                .collect(),
            // Without an explicit owner, the main window of the host.
            owner: self.owner.or_else(platform::main_window),
        }
    }
}

/// Completion of an asynchronous dialog: `Ok(None)` means canceled.
pub type FileDialogResult = Result<Option<PathBuf>, ServiceError>;

/// Completion of a multiple selection; empty means canceled.
pub type PickResult = Result<Vec<PathBuf>, ServiceError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Open,
    Save,
}

/// Single slot of the process's native asynchronous dialog; released when dropped.
#[cfg(not(target_arch = "wasm32"))]
struct DialogSlot;

#[cfg(not(target_arch = "wasm32"))]
static DIALOG_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_arch = "wasm32"))]
impl DialogSlot {
    /// `None` when an asynchronous dialog is already open.
    fn claim() -> Option<Self> {
        use std::sync::atomic::Ordering;
        DIALOG_OPEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            .then_some(Self)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for DialogSlot {
    fn drop(&mut self) {
        DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Native file dialog service.
///
/// Prefer the asynchronous forms (`open_file_async`/`save_file_async`): the
/// window keeps painting and animating while the dialog is open. The
/// synchronous forms block the calling thread until the user answers.
#[derive(Clone)]
pub struct FileDialogService {
    mock_response: Arc<Mutex<Option<MockDialogResponse>>>,
    dialogs: Arc<dyn NativeDialogs>,
}

impl std::fmt::Debug for FileDialogService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileDialogService")
            .field("mock_response", &self.mock_response)
            .finish_non_exhaustive()
    }
}

impl Default for FileDialogService {
    fn default() -> Self {
        Self::new()
    }
}

impl FileDialogService {
    /// Dialogs of the detected platform.
    pub fn new() -> Self {
        Self::with_dialogs(platform::shared().dialogs.clone())
    }

    /// Dialogs over an injected implementation of the contract.
    pub fn with_dialogs(dialogs: Arc<dyn NativeDialogs>) -> Self {
        Self {
            mock_response: Arc::new(Mutex::new(None)),
            dialogs,
        }
    }

    /// Creates a dialog service with a mocked response for tests that never block on a GUI.
    pub fn new_mocked(response: MockDialogResponse) -> Self {
        let service = Self::new();
        service.set_mock(Some(response));
        service
    }

    /// Dynamically configures a simulated response for tests.
    pub fn set_mock(&self, response: Option<MockDialogResponse>) {
        if let Ok(mut lock) = self.mock_response.lock() {
            *lock = response;
        }
    }

    fn mocked(&self) -> Option<FileDialogResult> {
        let lock = self.mock_response.lock().ok()?;
        lock.as_ref().map(|mock| match mock {
            MockDialogResponse::Selected(p) => Ok(Some(p.clone())),
            MockDialogResponse::Canceled => Ok(None),
            MockDialogResponse::Error(msg) => Err(ServiceError::FileDialog(msg.as_str().into())),
        })
    }

    /// Opens a file picker dialog for reading (synchronous).
    pub fn open_file(
        &self,
        title: &str,
        default_path: Option<&std::path::Path>,
    ) -> FileDialogResult {
        let mut options = FileDialogOptions::new(title);
        options.directory = default_path.map(std::path::Path::to_path_buf);
        self.open_file_with(&options)
    }

    /// Opens a file picker dialog for saving (synchronous).
    pub fn save_file(&self, title: &str, default_name: &str) -> FileDialogResult {
        self.save_file_with(&FileDialogOptions::new(title).with_file_name(default_name))
    }

    /// Open dialog with full options (synchronous).
    pub fn open_file_with(&self, options: &FileDialogOptions) -> FileDialogResult {
        self.mocked()
            .unwrap_or_else(|| show_native(&*self.dialogs, DialogKind::Open, options))
    }

    /// Save dialog with full options (synchronous).
    pub fn save_file_with(&self, options: &FileDialogOptions) -> FileDialogResult {
        self.mocked()
            .unwrap_or_else(|| show_native(&*self.dialogs, DialogKind::Save, options))
    }

    /// Opens the dialog on a dedicated thread and delivers the result to
    /// `on_done`, without blocking the UI thread. `on_done` runs on the dialog
    /// thread; to get back to the UI, write to a `RemoteSignal` (or post a job
    /// through the host's `MainHandle`):
    ///
    /// ```no_run
    /// # use iron_controls::widget_kit::services::{FileDialogOptions, FileDialogService};
    /// # use iron_engine_core::core::{conductor::HeadlessHost, graph::Signal};
    /// # let host = HeadlessHost::new();
    /// let chosen = Signal::new(String::new());
    /// let remote = chosen.remote(&host.handle());
    /// FileDialogService::new().open_file_async(FileDialogOptions::new("Open"), move |result| {
    ///     let _ = remote.set(format!("{:?}", result.ok().flatten()));
    /// })?;
    /// # Ok::<(), iron_controls::widget_kit::services::ServiceError>(())
    /// ```
    ///
    /// With a mocked response, `on_done` runs before returning, on the calling
    /// thread itself. `Err` means the dialog never started; in that case
    /// `on_done` is not called. Only one native asynchronous dialog is open at a
    /// time in the process: a second call while it is open returns
    /// `Err(ServiceError::FileDialog(..))` ("busy") without creating a thread.
    pub fn open_file_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(FileDialogResult) + Send + 'static,
    {
        self.spawn_dialog(DialogKind::Open, options, on_done)
    }

    /// Asynchronous version of [`Self::save_file_with`]; same rules as [`Self::open_file_async`].
    pub fn save_file_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(FileDialogResult) + Send + 'static,
    {
        self.spawn_dialog(DialogKind::Save, options, on_done)
    }

    /// One file (synchronous); same as [`Self::open_file_with`].
    pub fn pick_file(&self, options: &FileDialogOptions) -> FileDialogResult {
        self.open_file_with(options)
    }

    /// Several files (synchronous); empty = canceled.
    pub fn pick_files(&self, options: &FileDialogOptions) -> PickResult {
        self.pick_now(options, platform::PickTarget::Files, true)
    }

    /// One folder (synchronous); `None` = canceled.
    pub fn pick_folder(&self, options: &FileDialogOptions) -> FileDialogResult {
        self.pick_now(options, platform::PickTarget::Folders, false)
            .map(|paths| paths.into_iter().next())
    }

    /// Several folders (synchronous); empty = canceled.
    pub fn pick_folders(&self, options: &FileDialogOptions) -> PickResult {
        self.pick_now(options, platform::PickTarget::Folders, true)
    }

    /// [`Self::open_file_async`] under the request's name.
    pub fn pick_file_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(FileDialogResult) + Send + 'static,
    {
        self.open_file_async(options, on_done)
    }

    /// Several files without blocking the UI; same rules as
    /// [`Self::open_file_async`] (own thread on desktop, `<input
    /// type=file multiple>` in the browser). Empty = canceled.
    pub fn pick_files_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(PickResult) + Send + 'static,
    {
        self.spawn_pick(options, platform::PickTarget::Files, true, on_done)
    }

    /// One folder without blocking the UI; `None` = canceled.
    pub fn pick_folder_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(FileDialogResult) + Send + 'static,
    {
        self.spawn_pick(
            options,
            platform::PickTarget::Folders,
            false,
            move |result| {
                on_done(result.map(|paths| paths.into_iter().next()));
            },
        )
    }

    /// Several folders without blocking the UI; empty = canceled.
    pub fn pick_folders_async<F>(
        &self,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(PickResult) + Send + 'static,
    {
        self.spawn_pick(options, platform::PickTarget::Folders, true, on_done)
    }

    /// [`Self::pick_files_async`] as a [`Reply`](iron_engine_runtime::conductor::Reply)
    /// (blocking on a worker thread with `recv_timeout`, or `.await`).
    /// If the dialog never starts, the reply already carries the error.
    pub fn pick_files_reply(
        &self,
        options: FileDialogOptions,
    ) -> iron_engine_runtime::conductor::Reply<PickResult> {
        let (tx, rx) = iron_engine_runtime::conductor::Reply::channel();
        let slot = Arc::new(Mutex::new(Some(tx)));
        let done = slot.clone();
        let started = self.pick_files_async(options, move |result| {
            if let Some(tx) = done.lock().ok().and_then(|mut s| s.take()) {
                tx.send(result);
            }
        });
        if let Err(error) = started {
            if let Some(tx) = slot.lock().ok().and_then(|mut s| s.take()) {
                tx.send(Err(error));
            }
        }
        rx
    }

    /// [`Self::pick_folder_async`] as a [`Reply`](iron_engine_runtime::conductor::Reply).
    pub fn pick_folder_reply(
        &self,
        options: FileDialogOptions,
    ) -> iron_engine_runtime::conductor::Reply<FileDialogResult> {
        let (tx, rx) = iron_engine_runtime::conductor::Reply::channel();
        let slot = Arc::new(Mutex::new(Some(tx)));
        let done = slot.clone();
        let started = self.pick_folder_async(options, move |result| {
            if let Some(tx) = done.lock().ok().and_then(|mut s| s.take()) {
                tx.send(result);
            }
        });
        if let Err(error) = started {
            if let Some(tx) = slot.lock().ok().and_then(|mut s| s.take()) {
                tx.send(Err(error));
            }
        }
        rx
    }

    /// "Show in Explorer": opens the file manager at the folder
    /// of `path` with the item selected. Windows: `SHOpenFolderAndSelectItems`
    /// (does not block: Explorer opens in another process). Browser and other
    /// platforms: `ServiceError::Unsupported`. With an active mock, does nothing
    /// and returns `Ok`.
    pub fn reveal_in_file_manager(&self, path: &std::path::Path) -> Result<(), ServiceError> {
        if path.as_os_str().is_empty() {
            return Err(ServiceError::FileDialog("empty path".into()));
        }
        if self.mocked().is_some() {
            return Ok(());
        }
        self.dialogs
            .reveal_in_file_manager(path)
            .map_err(|e| service_error(e, ServiceError::FileDialog))
    }

    fn pick_request(
        options: &FileDialogOptions,
        target: platform::PickTarget,
        multiple: bool,
    ) -> platform::PickRequest {
        platform::PickRequest {
            dialog: options.to_request(),
            target,
            multiple,
        }
    }

    fn mocked_many(&self) -> Option<PickResult> {
        self.mocked()
            .map(|result| result.map(|path| path.into_iter().collect()))
    }

    fn pick_now(
        &self,
        options: &FileDialogOptions,
        target: platform::PickTarget,
        multiple: bool,
    ) -> PickResult {
        self.mocked_many().unwrap_or_else(|| {
            self.dialogs
                .pick(&Self::pick_request(options, target, multiple))
                .map_err(|e| service_error(e, ServiceError::FileDialog))
        })
    }

    fn spawn_pick<F>(
        &self,
        options: FileDialogOptions,
        target: platform::PickTarget,
        multiple: bool,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(PickResult) + Send + 'static,
    {
        if let Some(result) = self.mocked_many() {
            on_done(result);
            return Ok(());
        }
        let request = Self::pick_request(&options, target, multiple);
        let finish: platform::PickCallback = Box::new(move |result| {
            on_done(result.map_err(|e| service_error(e, ServiceError::FileDialog)));
        });
        let dialogs = self.dialogs.clone();
        // Non-blocking backends (the browser's `<input type=file>`) answer
        // from their own event; no thread needed (wasm has none).
        if dialogs.pick_is_nonblocking() {
            dialogs.pick_async(request, finish);
            return Ok(());
        }
        #[cfg(target_arch = "wasm32")]
        {
            dialogs.pick_async(request, finish);
            Ok(())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let slot = DialogSlot::claim().ok_or_else(|| {
                ServiceError::FileDialog("another file dialog is already open".into())
            })?;
            // The dialog blocks until the user answers; it gets a
            // counted thread of its own from the conductor.
            iron_engine_runtime::conductor::spawn_dedicated("iron-file-dialog", move || {
                let _slot = slot;
                dialogs.pick_async(request, finish);
            })
            .map(|_| ())
            .map_err(ServiceError::Io)
        }
    }

    /// Delivers `bytes` as a browser download, without a dialog.
    /// Outside the web returns `Unsupported`; use [`save_file_async`](Self::save_file_async) then.
    pub fn download_bytes(
        &self,
        file_name: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), ServiceError> {
        self.dialogs
            .download_bytes(file_name, mime, bytes)
            .map_err(|e| service_error(e, ServiceError::FileDialog))
    }

    /// Delivers `contents` as a browser download, without a dialog.
    /// Outside the web returns `Unsupported`; use [`save_file_async`](Self::save_file_async) then.
    pub fn download_text(
        &self,
        file_name: &str,
        mime: &str,
        contents: &str,
    ) -> Result<(), ServiceError> {
        self.dialogs
            .download_text(file_name, mime, contents)
            .map_err(|e| service_error(e, ServiceError::FileDialog))
    }

    fn spawn_dialog<F>(
        &self,
        kind: DialogKind,
        options: FileDialogOptions,
        on_done: F,
    ) -> Result<(), ServiceError>
    where
        F: FnOnce(FileDialogResult) + Send + 'static,
    {
        if let Some(result) = self.mocked() {
            on_done(result);
            return Ok(());
        }
        let dialogs = self.dialogs.clone();
        // The browser has no threads (and its dialogs answer "unsupported"
        // at once), so the answer is delivered inline there.
        #[cfg(target_arch = "wasm32")]
        {
            on_done(show_native(&*dialogs, kind, &options));
            Ok(())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // One native dialog at a time: a second request while one is open
            // is refused instead of piling up a thread per call.
            let slot = DialogSlot::claim().ok_or_else(|| {
                ServiceError::FileDialog("another file dialog is already open".into())
            })?;
            iron_engine_runtime::conductor::spawn_dedicated("iron-file-dialog", move || {
                // Released when the thread ends, even if `on_done` panics.
                let _slot = slot;
                on_done(show_native(&*dialogs, kind, &options));
            })
            .map(|_| ())
            .map_err(ServiceError::Io)
        }
    }

    /// Native open dialog, synchronous, bypassing the mock.
    pub fn open_file_native(
        title: &str,
        default_path: Option<&std::path::Path>,
    ) -> FileDialogResult {
        let mut options = FileDialogOptions::new(title);
        options.directory = default_path.map(std::path::Path::to_path_buf);
        show_native(&*platform::shared().dialogs, DialogKind::Open, &options)
    }

    /// Native save dialog, synchronous, bypassing the mock.
    pub fn save_file_native(title: &str, default_name: &str) -> FileDialogResult {
        show_native(
            &*platform::shared().dialogs,
            DialogKind::Save,
            &FileDialogOptions::new(title).with_file_name(default_name),
        )
    }
}

fn show_native(
    dialogs: &dyn NativeDialogs,
    kind: DialogKind,
    options: &FileDialogOptions,
) -> FileDialogResult {
    let request = options.to_request();
    match kind {
        DialogKind::Open => dialogs.open_file(&request),
        DialogKind::Save => dialogs.save_file(&request),
    }
    .map_err(|e| service_error(e, ServiceError::FileDialog))
}

/// Service to open URLs in the operating system's default application.
///
/// Only accepts `http`, `https` and `mailto`; `file:`, `javascript:` and
/// any other scheme are refused. Local paths never go through here.
#[derive(Clone)]
pub struct OpenUrlService {
    /// `Some` in isolated mode: records the URLs instead of opening them.
    recorded: Option<Arc<Mutex<Vec<String>>>>,
    opener: Arc<dyn UrlOpener>,
}

impl std::fmt::Debug for OpenUrlService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenUrlService")
            .field("isolated", &self.is_isolated())
            .finish_non_exhaustive()
    }
}

impl Default for OpenUrlService {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenUrlService {
    /// Actually opens URLs in the default browser or mail client.
    pub fn new() -> Self {
        Self::with_opener(platform::shared().url.clone())
    }

    /// Opens URLs through an injected implementation of the contract.
    pub fn with_opener(opener: Arc<dyn UrlOpener>) -> Self {
        Self {
            recorded: None,
            opener,
        }
    }

    /// Test instance: validates and records the URLs, never spawns processes.
    pub fn new_isolated() -> Self {
        Self {
            recorded: Some(Arc::new(Mutex::new(Vec::new()))),
            ..Self::new()
        }
    }

    /// Tells whether the instance is isolated (only records URLs, opens no processes).
    pub fn is_isolated(&self) -> bool {
        self.recorded.is_some()
    }

    /// URLs accepted by an isolated instance, in order.
    pub fn opened(&self) -> Vec<String> {
        self.recorded
            .as_ref()
            .and_then(|list| list.lock().ok().map(|list| list.clone()))
            .unwrap_or_default()
    }

    /// Checks whether `url` may be opened: scheme `http`, `https`, `mailto` or `tel`
    /// (case-insensitive), no spaces or control characters,
    /// non-empty host and no embedded credentials for http(s).
    pub fn validate_url(url: &str) -> Result<(), ServiceError> {
        platform::validate_url(url).map_err(|e| service_error(e, ServiceError::OpenUrl))
    }

    /// Validates and opens the URL. In isolated mode it only records.
    pub fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        Self::validate_url(url)?;
        if let Some(recorded) = &self.recorded {
            recorded
                .lock()
                .map_err(|e| ServiceError::OpenUrl(e.to_string().into()))?
                .push(url.to_string());
            return Ok(());
        }
        self.opener
            .open_url(url)
            .map_err(|e| service_error(e, ServiceError::OpenUrl))
    }
}

/// Central collection of the application's platform services.
#[derive(Debug, Clone)]
pub struct PlatformServices {
    /// Clipboard service.
    pub clipboard: ClipboardService,
    /// File dialog service.
    pub file_dialog: FileDialogService,
    /// URL opening service.
    pub open_url: OpenUrlService,
    platform: platform::PlatformServices,
}

impl Default for PlatformServices {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformServices {
    /// Services of the detected platform (`platform::shared()`).
    pub fn new() -> Self {
        Self::from_platform(platform::shared().clone())
    }

    /// Services over an injected platform bundle (for example the mock's).
    pub fn from_platform(platform: platform::PlatformServices) -> Self {
        Self {
            clipboard: ClipboardService::with_backend(platform.clipboard.clone()),
            file_dialog: FileDialogService::with_dialogs(platform.dialogs.clone()),
            open_url: OpenUrlService::with_opener(platform.url.clone()),
            platform,
        }
    }

    /// The bundle of contracts underneath (preferences, storage, window...).
    pub fn platform(&self) -> &platform::PlatformServices {
        &self.platform
    }

    /// Suite without side effects on the OS: in-memory clipboard, mocked dialogs and
    /// URLs that are only recorded. No method spawns processes or opens windows.
    pub fn new_isolated() -> Self {
        let (mock_platform, _mock) = platform::mock::MockPlatform::services();
        Self {
            clipboard: ClipboardService::new_isolated(),
            file_dialog: FileDialogService::with_dialogs(mock_platform.dialogs.clone())
                .with_mock(MockDialogResponse::Selected(PathBuf::from("snapshot.json"))),
            open_url: OpenUrlService {
                recorded: Some(Arc::new(Mutex::new(Vec::new()))),
                opener: mock_platform.url.clone(),
            },
            platform: mock_platform,
        }
    }

    /// Shortcut for `self.open_url.open_url(url)`.
    pub fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        self.open_url.open_url(url)
    }

    /// Installs this suite's clipboard for the widgets of the current thread.
    pub fn install_for_widgets(&self) -> Option<ClipboardService> {
        install_widget_clipboard(self.clipboard.clone())
    }
}

impl FileDialogService {
    fn with_mock(self, response: MockDialogResponse) -> Self {
        self.set_mock(Some(response));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A named system error that reaches a service stays whole: the
    /// message is the same text as before, and `source()` leads to the
    /// platform error, whose `downcast_ref` gives the named error back.
    #[test]
    fn a_named_system_error_survives_the_service() {
        #[derive(Debug, PartialEq)]
        struct Busy;
        impl std::fmt::Display for Busy {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the clipboard is busy")
            }
        }
        impl std::error::Error for Busy {}

        let error = service_error(PlatformError::system(Busy), ServiceError::Clipboard);
        assert_eq!(
            error.to_string(),
            ServiceError::Clipboard("the clipboard is busy".into()).to_string(),
            "the text does not change"
        );
        let platform = std::error::Error::source(&error)
            .and_then(|s| s.downcast_ref::<PlatformError>())
            .map(PlatformError::downcast_ref::<Busy>);
        assert_eq!(platform, Some(Some(&Busy)));
        let unsupported = service_error(
            PlatformError::Unsupported {
                feature: "clipboard",
                platform: "test",
            },
            ServiceError::Clipboard,
        );
        assert!(matches!(unsupported, ServiceError::Unsupported(_)));
    }

    #[test]
    fn test_isolated_clipboard_service() {
        let cb = ClipboardService::new_isolated();
        assert!(cb.get_text().is_ok());
        assert!(cb.set_text("Hello Isolated Safe Clipboard! 🚀\n").is_ok());
        assert_eq!(
            cb.get_text().unwrap_or_default(),
            "Hello Isolated Safe Clipboard! 🚀\n"
        );
    }

    /// Decision 4: files and HTML reach the platform contract; where there is
    /// no support (isolated mode, platform without an implementation) the error is
    /// `Unsupported`, never a panic or a fake list.
    #[test]
    fn clipboard_files_and_html_reach_the_platform_or_are_unsupported() {
        struct Files(Mutex<Vec<PathBuf>>);
        impl Clipboard for Files {
            fn get_text(&self) -> crate::widget_kit::platform::PlatformResult<String> {
                Ok(String::new())
            }
            fn set_text(&self, _: &str) -> crate::widget_kit::platform::PlatformResult<()> {
                Ok(())
            }
            fn supports_files(&self) -> bool {
                true
            }
            fn get_files(&self) -> crate::widget_kit::platform::PlatformResult<Vec<PathBuf>> {
                Ok(self.0.lock().map(|l| l.clone()).unwrap_or_default())
            }
            fn set_files(
                &self,
                paths: &[PathBuf],
            ) -> crate::widget_kit::platform::PlatformResult<()> {
                if let Ok(mut lock) = self.0.lock() {
                    *lock = paths.to_vec();
                }
                Ok(())
            }
        }
        let isolated = ClipboardService::new_isolated();
        assert!(!isolated.supports_files());
        assert!(matches!(
            isolated.get_files(),
            Err(ServiceError::Unsupported(_))
        ));
        assert!(matches!(
            isolated.get_html(),
            Err(ServiceError::Unsupported(_))
        ));

        let service = ClipboardService::with_backend(Arc::new(Files(Mutex::new(Vec::new()))));
        assert!(service.supports_files());
        let media = vec![PathBuf::from("clip.mp4"), PathBuf::from("sound.wav")];
        assert!(service.set_files(&media).is_ok());
        assert_eq!(service.get_files().unwrap_or_default(), media);
        // HTML is not implemented by this backend: it falls back to the contract default.
        assert!(matches!(
            service.get_html(),
            Err(ServiceError::Unsupported(_))
        ));
    }

    #[test]
    fn test_mocked_file_dialog_contracts() {
        let dialog = FileDialogService::new_mocked(MockDialogResponse::Selected(PathBuf::from(
            "config.json",
        )));
        let res_open = dialog.open_file("Open", None);
        assert_eq!(res_open.ok().flatten(), Some(PathBuf::from("config.json")));

        dialog.set_mock(Some(MockDialogResponse::Canceled));
        let res_canceled = dialog.save_file("Save", "default.txt");
        assert_eq!(res_canceled.ok().flatten(), None);

        dialog.set_mock(Some(MockDialogResponse::Error("Permission denied".into())));
        let res_err = dialog.open_file("Open", None);
        assert!(res_err.is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_second_async_dialog_is_refused_while_one_is_open() {
        use crate::widget_kit::platform::{
            FileDialogRequest, MessageRequest, MessageResponse, NativeDialogs, PlatformResult,
        };
        struct Blocking(Mutex<std::sync::mpsc::Receiver<()>>);
        impl NativeDialogs for Blocking {
            fn open_file(&self, _: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
                let _ = self.0.lock().map(|rx| rx.recv());
                Ok(None)
            }
            fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
                self.open_file(request)
            }
            fn message(&self, _: &MessageRequest) -> PlatformResult<MessageResponse> {
                Err(crate::widget_kit::platform::PlatformError::unsupported(
                    "message", "test",
                ))
            }
        }
        let (release, gate) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let service = FileDialogService::with_dialogs(Arc::new(Blocking(Mutex::new(gate))));
        let first = service.open_file_async(FileDialogOptions::new("Um"), move |result| {
            let _ = done_tx.send(result.is_ok());
        });
        assert!(first.is_ok());
        let second = service.open_file_async(FileDialogOptions::new("Dois"), |_| {});
        assert!(
            matches!(second, Err(ServiceError::FileDialog(_))),
            "got {second:?}"
        );
        let _ = release.send(());
        assert_eq!(
            done_rx.recv_timeout(std::time::Duration::from_secs(5)),
            Ok(true)
        );
        // The slot is released once the first dialog ends (poll: the worker
        // thread drops it just after `on_done`).
        let started = std::time::Instant::now();
        loop {
            let (again_tx, again_rx) = std::sync::mpsc::channel();
            let _ = release.send(());
            let third = service.open_file_async(FileDialogOptions::new("Tres"), move |_| {
                let _ = again_tx.send(());
            });
            if third.is_ok() {
                assert!(again_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .is_ok());
                break;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(5),
                "slot never freed"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn async_dialog_delivers_through_the_main_conductor() {
        let mut host = iron_engine_core::core::conductor::HeadlessHost::new();
        let chosen = iron_engine_core::core::graph::Signal::new(None::<PathBuf>);
        let remote = chosen.remote(&host.handle());
        let dialog = FileDialogService::new_mocked(MockDialogResponse::Selected("a.txt".into()));
        let options = FileDialogOptions::new("Open")
            .with_filter(FileFilter::new("Text", ["*.txt", "*.md"]))
            .with_directory(".");
        assert!(dialog
            .open_file_async(options, move |result| {
                let _ = remote.set(result.ok().flatten());
            })
            .is_ok());
        let _report = host.drain();
        assert_eq!(chosen.get(), Some(PathBuf::from("a.txt")));
    }

    #[test]
    fn open_url_allows_only_http_https_and_mailto() {
        for allowed in [
            "https://example.com",
            "http://example.com/a?b=c#d",
            "HTTP://EXAMPLE.COM",
            "HtTpS://example.com:8443/x",
            "https://[::1]:8080/",
            "mailto:alguem@example.com",
            "MAILTO:alguem@example.com?subject=Oi",
        ] {
            assert!(OpenUrlService::validate_url(allowed).is_ok(), "{allowed}");
        }
        for rejected in [
            "file:///C:/Windows/System32/calc.exe",
            "FILE:///etc/passwd",
            "file://host/share/x.lnk",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            " http://example.com",
            "\thttps://example.com",
            "https://example.com/\" && rm -rf",
            "https://example.com/foo\nbar",
            "https://user:pw@example.com",
            "https://",
            "https:example.com",
            "http:\\\\example.com",
            "mailto:",
            "ms-settings:privacy",
            "vbscript:msgbox",
            "data:text/html,<b>x</b>",
            "C:\\Windows\\notepad.exe",
            "",
            "1http://example.com",
        ] {
            assert!(
                OpenUrlService::validate_url(rejected).is_err(),
                "{rejected:?}"
            );
        }
    }

    #[test]
    fn isolated_open_url_records_without_launching() {
        let services = PlatformServices::new_isolated();
        assert!(services.open_url.is_isolated());
        assert!(services.open_url("https://example.com").is_ok());
        assert!(services
            .open_url("file:///C:/Windows/System32/calc.exe")
            .is_err());
        assert_eq!(services.open_url.opened(), vec!["https://example.com"]);
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread state; every wasm test shares one thread"
    )]
    fn widget_clipboard_defaults_to_an_isolated_thread_buffer() {
        assert!(!has_widget_clipboard());
        let fallback = widget_clipboard();
        assert!(fallback.is_isolated());
        assert!(fallback.set_text("x").is_ok());
        assert_eq!(widget_clipboard().get_text().ok().as_deref(), Some("x"));

        let installed = ClipboardService::new_isolated();
        assert!(install_widget_clipboard(installed.clone()).is_none());
        assert!(has_widget_clipboard());
        assert_eq!(widget_clipboard().get_text().ok().as_deref(), Some(""));
        assert!(take_widget_clipboard().is_some());
        assert!(!has_widget_clipboard());
    }
}

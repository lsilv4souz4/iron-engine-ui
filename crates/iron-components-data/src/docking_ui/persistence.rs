//! Workspace-scoped asynchronous persistence. Widgets never perform disk I/O in layout.
use super::DockWorkspaceView;
use iron_engine_core::core::{graph::Signal, widget::WidgetId};
use iron_engine_core::docking::{WorkspaceModel, WorkspaceSnapshot};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_runtime::conductor::{Reply, TaskScope};
#[cfg(feature = "persistence-fs")]
use std::path::{Path, PathBuf};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Why a workspace storage could not be set up or a persistence service
/// could not be attached to a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DockPersistenceError {
    /// The application or file name is not a portable path component
    /// (`FileWorkspaceStorage::for_app`).
    InvalidName {
        /// The application name given.
        application: String,
        /// The file name given.
        filename: String,
    },
    /// The system has no user data directory to give.
    DataDirUnavailable(iron_platform::PlatformError),
    /// The platform storage refused to open the store or the key
    /// ([`KeyValueWorkspaceStorage::for_app`]).
    Storage(iron_platform::PlatformError),
    /// The workspace already has a persistence service.
    AlreadyAttached,
    /// The controller is bound to another workspace.
    ControllerInUse,
    /// The worker of the workspace the controller served is still
    /// shutting down.
    WorkerShuttingDown,
}

impl DockPersistenceError {
    /// Message in the requested language (`dock_persistence_*` keys of
    /// `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::InvalidName { .. } => strings.dock_persistence_invalid_name.to_string(),
            Self::DataDirUnavailable(_) => {
                strings.dock_persistence_data_dir_unavailable.to_string()
            }
            Self::Storage(e) => fill(
                strings.dock_persistence_storage_template,
                &[e.to_string().as_str()],
            ),
            Self::AlreadyAttached => strings.dock_persistence_already_attached.to_string(),
            Self::ControllerInUse => strings.dock_persistence_controller_in_use.to_string(),
            Self::WorkerShuttingDown => strings.dock_persistence_worker_shutting_down.to_string(),
        }
    }
}

impl std::fmt::Display for DockPersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for DockPersistenceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::DataDirUnavailable(e) | Self::Storage(e) => Some(e),
            _ => None,
        }
    }
}

/// Storage runs on a worker and owns only serializable snapshots, never widgets.
pub trait WorkspaceStorage: Send + Sync + 'static {
    /// Persists the workspace snapshot.
    fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), String>;
    /// Loads the last persisted snapshot.
    fn load(&self) -> Result<WorkspaceSnapshot, String>;
    /// [`save`](Self::save) with a classified failure, which the
    /// controller turns into a message in the user's language. The default
    /// wraps the `save` message as [`PersistenceProblem::Other`] (shown as
    /// written); storages that know the cause override it.
    fn save_checked(&self, snapshot: &WorkspaceSnapshot) -> Result<(), PersistenceProblem> {
        self.save(snapshot).map_err(PersistenceProblem::Other)
    }
    /// [`load`](Self::load) with a classified failure; see
    /// [`save_checked`](Self::save_checked).
    fn load_checked(&self) -> Result<WorkspaceSnapshot, PersistenceProblem> {
        self.load().map_err(PersistenceProblem::Other)
    }
}

/// Why a layout save or restore failed, in terms a user can act on.
/// [`DockPersistenceController::status_signal`] shows
/// [`to_string_in`](Self::to_string_in) (the `persistence_problem_*` keys of
/// `UiStrings`), never the operating system's raw message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceProblem {
    /// Restore asked before any layout was saved.
    NoSavedLayout,
    /// The folder of the layout file could not be created (the folder).
    FolderUnavailable(String),
    /// The system refused to write or read the layout (the file).
    PermissionDenied(String),
    /// Any other disk failure (the file).
    Disk(String),
    /// The saved layout comes from a newer version of the app.
    NewerVersion,
    /// The saved layout cannot be read.
    Corrupted,
    /// A message from a custom storage or from the workspace, shown as is.
    Other(String),
}

impl PersistenceProblem {
    /// The problem in the requested language.
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::NoSavedLayout => strings.persistence_problem_no_saved.to_string(),
            Self::FolderUnavailable(folder) => {
                fill(strings.persistence_problem_folder_template, &[folder])
            }
            Self::PermissionDenied(file) => {
                fill(strings.persistence_problem_permission_template, &[file])
            }
            Self::Disk(file) => fill(strings.persistence_problem_disk_template, &[file]),
            Self::NewerVersion => strings.persistence_problem_version.to_string(),
            Self::Corrupted => strings.persistence_problem_corrupted.to_string(),
            Self::Other(message) => message.clone(),
        }
    }

    /// Classifies a file error of `action` on `path`.
    #[cfg(feature = "persistence-fs")]
    fn from_file_error(
        error: &iron_engine_core::docking::PersistenceError,
        action: PersistenceAction,
        path: &Path,
    ) -> Self {
        use iron_engine_core::docking::PersistenceErrorKind as Kind;
        let file = path.display().to_string();
        match (error.kind(), action) {
            (Kind::NotFound, PersistenceAction::Load) => Self::NoSavedLayout,
            (Kind::NotFound, PersistenceAction::Save) => Self::FolderUnavailable(
                path.parent()
                    .map_or_else(|| file.clone(), |p| p.display().to_string()),
            ),
            (Kind::PermissionDenied, _) => Self::PermissionDenied(file),
            (Kind::Io, _) => Self::Disk(file),
            (Kind::UnsupportedVersion, _) => Self::NewerVersion,
            (Kind::Corrupted, _) => Self::Corrupted,
        }
    }
}
#[cfg(feature = "persistence-fs")]
#[derive(Debug, Clone)]
/// Workspace storage in a file on disk.
pub struct FileWorkspaceStorage {
    path: PathBuf,
}
#[cfg(feature = "persistence-fs")]
impl FileWorkspaceStorage {
    /// Creates the storage pointing to the `path` file.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
    /// Path of the storage file.
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Resolve an application-specific user-data path; no directory is created here.
    ///
    /// Desktop and iOS only: Android and the web have no data directory in
    /// the environment and return [`DockPersistenceError::DataDirUnavailable`].
    /// [`KeyValueWorkspaceStorage::for_app`] works on every platform.
    pub fn for_app(application: &str, filename: &str) -> Result<Self, DockPersistenceError> {
        // Portable-component rules and the per-system data root (LOCALAPPDATA,
        // Application Support, XDG) live behind `iron-platform`; the
        // family is chosen by `platform::detect()`, not by `cfg` here.
        if !iron_platform::storage::is_portable_component(application)
            || !iron_platform::storage::is_portable_component(filename)
        {
            return Err(DockPersistenceError::InvalidName {
                application: application.to_owned(),
                filename: filename.to_owned(),
            });
        }
        iron_platform::DataDirStorage::new(crate::docking_ui::platform::detect_family())
            .app_root(application)
            .map(|root| Self::new(root.join(filename)))
            .map_err(DockPersistenceError::DataDirUnavailable)
    }
}
/// Workspace storage over the platform key-value contract: the same
/// snapshot JSON, validated on both sides, kept in any `KeyValueStorage`
/// (files today, `localStorage`/OPFS on the web, memory in tests). It does
/// not keep `FileWorkspaceStorage`'s `.bak` recovery, which is file-specific.
#[derive(Clone)]
pub struct KeyValueWorkspaceStorage {
    store: Arc<dyn iron_platform::KeyValueStorage>,
    key: String,
}
impl std::fmt::Debug for KeyValueWorkspaceStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyValueWorkspaceStorage")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}
impl KeyValueWorkspaceStorage {
    /// Creates the storage over a key-value store, using the `key` key.
    pub fn new(store: Arc<dyn iron_platform::KeyValueStorage>, key: impl Into<String>) -> Self {
        Self {
            store,
            key: key.into(),
        }
    }
    /// Opens `application`'s store in the detected platform and uses `key`
    /// (for example `workspace.json`) inside it.
    pub fn for_app(
        platform: &crate::docking_ui::platform::PlatformServices,
        application: &str,
        key: &str,
    ) -> Result<Self, DockPersistenceError> {
        let store = platform
            .storage
            .open(application)
            .map_err(DockPersistenceError::Storage)?;
        // Reject bad keys now, not at the first save.
        iron_platform::storage::check_key(key).map_err(DockPersistenceError::Storage)?;
        Ok(Self::new(store, key))
    }
}
impl WorkspaceStorage for KeyValueWorkspaceStorage {
    fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
        let json = snapshot.to_json_validated().map_err(|e| e.to_string())?;
        self.store
            .write(&self.key, json.as_bytes())
            .map_err(|e| e.to_string())
    }
    fn load(&self) -> Result<WorkspaceSnapshot, String> {
        let bytes = self
            .store
            .read(&self.key)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "No saved layout".to_string())?;
        let json = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        WorkspaceSnapshot::from_json_validated(&json).map_err(|e| e.to_string())
    }
    fn load_checked(&self) -> Result<WorkspaceSnapshot, PersistenceProblem> {
        use iron_engine_core::docking::PersistenceErrorKind as Kind;
        let bytes = self
            .store
            .read(&self.key)
            .map_err(|e| PersistenceProblem::Other(e.to_string()))?
            .ok_or(PersistenceProblem::NoSavedLayout)?;
        let json = String::from_utf8(bytes).map_err(|_| PersistenceProblem::Corrupted)?;
        WorkspaceSnapshot::from_json_validated(&json).map_err(|e| match e.kind() {
            Kind::UnsupportedVersion => PersistenceProblem::NewerVersion,
            _ => PersistenceProblem::Corrupted,
        })
    }
}
#[cfg(feature = "persistence-fs")]
impl WorkspaceStorage for FileWorkspaceStorage {
    fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        snapshot.save_atomic(&self.path).map_err(|e| e.to_string())
    }
    fn load(&self) -> Result<WorkspaceSnapshot, String> {
        WorkspaceSnapshot::load(&self.path).map_err(|e| e.to_string())
    }
    fn save_checked(&self, snapshot: &WorkspaceSnapshot) -> Result<(), PersistenceProblem> {
        // `save_atomic` creates the folder.
        snapshot.save_atomic(&self.path).map_err(|e| {
            PersistenceProblem::from_file_error(&e, PersistenceAction::Save, &self.path)
        })
    }
    fn load_checked(&self) -> Result<WorkspaceSnapshot, PersistenceProblem> {
        WorkspaceSnapshot::load(&self.path).map_err(|e| {
            PersistenceProblem::from_file_error(&e, PersistenceAction::Load, &self.path)
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Persistence action, queued or running.
pub enum PersistenceAction {
    /// Save the workspace.
    Save,
    /// Restore the workspace.
    Load,
}
#[derive(Debug, Clone, PartialEq, Eq)]
/// Current state of the persistence service.
pub enum PersistenceStatus {
    /// No operation in progress.
    Idle,
    /// Operation queued.
    Queued(PersistenceAction),
    /// Operation running.
    Working(PersistenceAction),
    /// Last operation completed with a save.
    Saved,
    /// Last operation completed with a restore.
    Restored,
    /// Operation cancelled.
    Cancelled,
    /// Operation failed, with the error message.
    Error(String),
}
impl PersistenceStatus {
    /// State text in the requested language (`persistence_*` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::Idle => strings.persistence_idle.to_string(),
            Self::Queued(_) => strings.persistence_queued.to_string(),
            Self::Working(PersistenceAction::Save) => strings.persistence_saving.to_string(),
            Self::Working(PersistenceAction::Load) => strings.persistence_loading.to_string(),
            Self::Saved => strings.persistence_saved.to_string(),
            Self::Restored => strings.persistence_restored.to_string(),
            Self::Cancelled => strings.persistence_cancelled.to_string(),
            Self::Error(e) => fill(strings.persistence_error_template, &[e.as_str()]),
        }
    }
}

impl std::fmt::Display for PersistenceStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}
#[derive(Debug)]
struct State {
    owner: Option<WidgetId>,
    request: Option<PersistenceAction>,
    status: PersistenceStatus,
    /// Language of [`DockPersistenceController::status_signal`].
    locale: Locale,
    /// The failed operation and why, until the next one succeeds.
    problem: Option<(PersistenceAction, PersistenceProblem)>,
    /// "factory layout" asked; served by the workspace on its tick.
    factory_request: bool,
    /// The last `Restored` came from the factory layout.
    factory_applied: bool,
    /// Marks of the bound workspace; a queued request marks its
    /// tick, so a workspace at rest is visited and serves it.
    marks: Option<iron_engine_core::core::dirty::DirtyFlags>,
}
/// UI-thread command handle scoped to exactly one live workspace. Requests while
/// busy are rejected (false), so queues and worker count cannot grow unbounded.
#[derive(Clone)]
pub struct DockPersistenceController {
    state: Rc<RefCell<State>>,
    text: Signal<String>,
    storage: Arc<dyn WorkspaceStorage>,
    in_flight: Arc<std::sync::atomic::AtomicBool>,
}
impl std::fmt::Debug for DockPersistenceController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockPersistenceController")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}
impl DockPersistenceController {
    /// Creates the persistence service over the given storage.
    pub fn new(storage: impl WorkspaceStorage) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                owner: None,
                request: None,
                status: PersistenceStatus::Idle,
                locale: Locale::default(),
                problem: None,
                factory_request: false,
                factory_applied: false,
                marks: None,
            })),
            text: Signal::new(PersistenceStatus::Idle.to_string_in(Locale::default())),
            storage: Arc::new(storage),
            in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
    /// Returns the current persistence state.
    pub fn status(&self) -> PersistenceStatus {
        self.state.borrow().status.clone()
    }
    /// Reactive signal with the status description, in the language of the
    /// bound workspace's layout (pt-BR before the first layout, or the one
    /// given to [`set_locale`](Self::set_locale)).
    pub fn status_signal(&self) -> Signal<String> {
        self.text
    }
    /// Language of [`status_signal`](Self::status_signal). The bound
    /// [`DockWorkspaceView`] calls it on every layout with the context locale;
    /// call it yourself to show the status before a workspace is bound. The
    /// text is rewritten only when the language changes.
    pub fn set_locale(&self, locale: Locale) {
        {
            let mut state = self.state.borrow_mut();
            if state.locale == locale {
                return;
            }
            state.locale = locale;
            // The error text is the problem in the new language.
            if let Some((_, problem)) = &state.problem {
                state.status = PersistenceStatus::Error(Self::problem_text(problem, locale));
            }
        }
        self.publish();
    }
    /// The problem in `locale`: the payload of [`PersistenceStatus::Error`].
    /// What to do next is `UiStrings::persistence_problem_hint`, for the app
    /// to show beside its "try again" and "factory layout" controls.
    fn problem_text(problem: &PersistenceProblem, locale: Locale) -> String {
        problem.to_string_in(locale)
    }
    /// Writes the status text for the current state and language.
    fn publish(&self) {
        let text = {
            let state = self.state.borrow();
            let strings = UiStrings::of(state.locale);
            match &state.status {
                PersistenceStatus::Restored if state.factory_applied => {
                    strings.persistence_factory_restored.to_string()
                }
                status => status.to_string_in(state.locale),
            }
        };
        self.text.set(text);
    }
    fn set_status(&self, status: PersistenceStatus) {
        {
            let mut state = self.state.borrow_mut();
            if matches!(
                status,
                PersistenceStatus::Saved | PersistenceStatus::Restored
            ) {
                state.problem = None;
            }
            if !matches!(status, PersistenceStatus::Restored) {
                state.factory_applied = false;
            }
            state.status = status;
        }
        self.publish();
    }
    /// Records why `action` failed; the status becomes
    /// [`PersistenceStatus::Error`] with the problem in the user's language.
    fn fail(&self, action: PersistenceAction, problem: PersistenceProblem) {
        let text = {
            let mut state = self.state.borrow_mut();
            let text = Self::problem_text(&problem, state.locale);
            state.problem = Some((action, problem));
            text
        };
        self.set_status(PersistenceStatus::Error(text));
    }
    /// Why the last operation failed; `None` after a success.
    pub fn problem(&self) -> Option<PersistenceProblem> {
        self.state.borrow().problem.as_ref().map(|(_, p)| p.clone())
    }
    /// Asks again for the operation that failed ("Try again").
    /// `false` when nothing failed, no workspace is bound or one is running.
    pub fn retry(&self) -> bool {
        let action = self.state.borrow().problem.as_ref().map(|(a, _)| *a);
        action.is_some_and(|action| self.request(action))
    }
    /// Goes back to the layout the workspace had when this
    /// controller was attached ("Factory layout"). No disk access: it works
    /// when saving and restoring do not. Applied on the workspace's next
    /// tick; `false` when no workspace is bound or an operation is running.
    pub fn restore_factory(&self) -> bool {
        if self.state.borrow().owner.is_none() || self.is_busy() {
            return false;
        }
        self.state.borrow_mut().factory_request = true;
        self.mark_owner();
        // The status change wakes the host, like a queued save or restore.
        self.set_status(PersistenceStatus::Queued(PersistenceAction::Load));
        true
    }
    /// Indicates whether an operation is queued or running.
    pub fn is_busy(&self) -> bool {
        self.in_flight.load(std::sync::atomic::Ordering::Acquire)
            || matches!(
                self.status(),
                PersistenceStatus::Queued(_) | PersistenceStatus::Working(_)
            )
    }
    fn request(&self, action: PersistenceAction) -> bool {
        if self.state.borrow().owner.is_none() || self.is_busy() {
            return false;
        }
        self.state.borrow_mut().request = Some(action);
        self.mark_owner();
        self.set_status(PersistenceStatus::Queued(action));
        true
    }
    /// Marks of the bound workspace (`None` when unbound).
    pub(crate) fn bind_marks(&self, marks: Option<iron_engine_core::core::dirty::DirtyFlags>) {
        self.state.borrow_mut().marks = marks;
    }
    /// The bound workspace must serve a request on its next tick.
    fn mark_owner(&self) {
        let marks = self.state.borrow().marks.clone();
        if let Some(marks) = marks {
            marks.mark(iron_engine_core::core::dirty::Dirty::TICK);
        }
    }
    /// Call from UI events or the host task queue so the host is invalidated.
    pub fn save(&self) -> bool {
        self.request(PersistenceAction::Save)
    }
    /// Requests restoring the persisted workspace.
    pub fn load(&self) -> bool {
        self.request(PersistenceAction::Load)
    }
}
type Wakeup = Arc<dyn Fn() + Send + Sync>;
type Completion = Result<Option<WorkspaceSnapshot>, PersistenceProblem>;
/// Workspace side of persistence: each operation runs on an
/// `iron_engine_runtime::conductor::spawn_blocking` worker and answers through a `Reply`.
/// The binding lives in the workspace widget and owns a `TaskScope`, so
/// unmounting the workspace cancels its pending work: a save that has not
/// started writing is skipped and any late answer is discarded.
pub(crate) struct DockPersistenceBinding {
    controller: DockPersistenceController,
    pending: Option<Reply<Completion>>,
    baseline: Option<WorkspaceModel>,
    wakeup: Option<Wakeup>,
    scope: TaskScope,
    /// The layout of the workspace when the controller was attached.
    factory: WorkspaceModel,
    /// The operation whose answer is pending.
    running: PersistenceAction,
}
impl std::fmt::Debug for DockPersistenceBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockPersistenceBinding")
            .field("controller", &self.controller)
            .finish_non_exhaustive()
    }
}
impl DockPersistenceBinding {
    /// The status text follows the workspace's layout locale.
    pub(crate) fn sync_locale(&self, locale: Locale) {
        self.controller.set_locale(locale);
    }
    pub(crate) fn new(
        controller: DockPersistenceController,
        id: WidgetId,
        factory: WorkspaceModel,
    ) -> Result<Self, DockPersistenceError> {
        if controller.state.borrow().owner.is_some() {
            return Err(DockPersistenceError::ControllerInUse);
        }
        if controller
            .in_flight
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(DockPersistenceError::WorkerShuttingDown);
        }
        controller.state.borrow_mut().owner = Some(id);
        Ok(Self {
            controller,
            pending: None,
            baseline: None,
            wakeup: None,
            scope: TaskScope::new(),
            factory,
            running: PersistenceAction::Save,
        })
    }
    pub(crate) fn set_wakeup(&mut self, wakeup: Wakeup) {
        self.wakeup = Some(wakeup);
    }
    /// No worker answer is awaited (`tick` takes it).
    pub(crate) fn idle(&self) -> bool {
        self.pending.is_none()
    }
    pub(crate) fn tick(&mut self, workspace: &mut DockWorkspaceView) -> bool {
        let mut changed = false;
        if let Some(reply) = &self.pending {
            let result = reply.try_take().map(|answer| {
                // A dropped reply means the worker panicked.
                answer.unwrap_or_else(|_| {
                    Err(PersistenceProblem::Other(
                        "Persistence worker failed".into(),
                    ))
                })
            });
            if let Some(result) = result {
                self.pending = None;
                changed = true;
                let outcome: Result<PersistenceStatus, PersistenceProblem> = match result {
                    Err(problem) => Err(problem),
                    Ok(None) => Ok(PersistenceStatus::Saved),
                    Ok(Some(snapshot)) => workspace
                        .try_sync_state_to_model()
                        .map_err(|e| PersistenceProblem::Other(format!("Invalid layout: {e:?}")))
                        .and_then(|()| {
                            if self.baseline.as_ref() != Some(&workspace.model) {
                                return Err(PersistenceProblem::Other(
                                    "Workspace changed while loading; restore discarded".into(),
                                ));
                            }
                            workspace
                                .restore_snapshot(snapshot)
                                .map_err(|e| PersistenceProblem::Other(e.to_string()))?;
                            Ok(PersistenceStatus::Restored)
                        }),
                };
                self.baseline = None;
                match outcome {
                    Ok(status) => self.controller.set_status(status),
                    Err(problem) => self.controller.fail(self.running, problem),
                }
            }
        }
        // "factory layout": back to the layout of attach time, with
        // no disk access (it must work when the disk does not).
        let factory = std::mem::take(&mut self.controller.state.borrow_mut().factory_request);
        if factory && self.pending.is_none() {
            let result = workspace
                .try_sync_state_to_model()
                .map_err(|e| format!("Invalid layout: {e:?}"))
                .and_then(|()| {
                    workspace
                        .restore_layout(self.factory.clone())
                        .map_err(|e| e.to_string())
                });
            match result {
                Ok(()) => {
                    {
                        let mut state = self.controller.state.borrow_mut();
                        state.factory_applied = true;
                        state.problem = None;
                    }
                    self.controller.set_status(PersistenceStatus::Restored);
                }
                Err(error) => self
                    .controller
                    .fail(PersistenceAction::Load, PersistenceProblem::Other(error)),
            }
            return true;
        }
        let request = self.controller.state.borrow_mut().request.take();
        if let Some(action) = request {
            changed = true;
            self.running = action;
            if let Err(error) = workspace.try_sync_state_to_model() {
                self.controller.fail(
                    action,
                    PersistenceProblem::Other(format!("Invalid layout: {error:?}")),
                );
                return true;
            }
            let snapshot = if action == PersistenceAction::Save {
                Some(workspace.live_snapshot())
            } else {
                self.baseline = Some(workspace.model.clone());
                None
            };
            let storage = self.controller.storage.clone();
            let in_flight = self.controller.in_flight.clone();
            let wakeup = self.wakeup.clone();
            let token = self.scope.token();
            self.controller
                .set_status(PersistenceStatus::Working(action));
            in_flight.store(true, std::sync::atomic::Ordering::Release);
            let job = move || -> Completion {
                // Unmounted before the worker started: write nothing.
                if token.is_cancelled() {
                    return Err(PersistenceProblem::Other("Operation cancelled".into()));
                }
                match snapshot {
                    Some(snapshot) => storage.save_checked(&snapshot).map(|()| None),
                    None => storage.load_checked().and_then(|snapshot| {
                        // Snapshots read from JSON are already migrated; only a custom
                        // storage can hand over another version, and only a newer
                        // one means "update the app".
                        if snapshot.version > iron_engine_core::docking::CURRENT_VERSION {
                            return Err(PersistenceProblem::NewerVersion);
                        }
                        snapshot
                            .model
                            .validate()
                            .map_err(|_| PersistenceProblem::Corrupted)?;
                        Ok(Some(snapshot))
                    }),
                }
            };
            // Runs after the answer is in the reply, also if `job` panicked.
            let then = move || {
                in_flight.store(false, std::sync::atomic::Ordering::Release);
                if let Some(wakeup) = wakeup {
                    wakeup();
                }
            };
            match iron_engine_runtime::conductor::spawn_blocking("iron-workspace-io", job, then) {
                Ok(reply) => self.pending = Some(reply),
                Err(error) => {
                    self.controller
                        .in_flight
                        .store(false, std::sync::atomic::Ordering::Release);
                    self.baseline = None;
                    self.controller
                        .fail(action, PersistenceProblem::Other(error.to_string()));
                }
            }
        }
        // Headless/manual consumers can drive tick themselves. Native hosts wake
        // from the result channel and need no render loop while disk I/O is pending.
        changed || (self.pending.is_some() && self.wakeup.is_none())
    }
}
impl Drop for DockPersistenceBinding {
    fn drop(&mut self) {
        let busy = self.controller.is_busy();
        {
            let mut state = self.controller.state.borrow_mut();
            state.owner = None;
            state.request = None;
            state.factory_request = false;
            state.marks = None;
        }
        if busy {
            self.controller.set_status(PersistenceStatus::Cancelled);
        }
        // Cancel the scope (a save not yet started writes nothing).
        // Never join disk workers on the UI thread; the dropped reply
        // discards a late answer.
        self.scope.cancel();
    }
}

#[cfg(test)]
mod dock_persistence_error_tests {
    use super::DockPersistenceError;
    use std::error::Error as _;

    #[test]
    fn dock_persistence_error_keeps_its_wording_and_cause() {
        let storage = KeyValueWorkspaceStorage::for_app(
            &crate::docking_ui::platform::mock::MockPlatform::services().0,
            "App",
            "../x.json",
        )
        .err();
        assert!(
            matches!(storage, Some(DockPersistenceError::Storage(_))),
            "{storage:?}"
        );
        assert!(storage.as_ref().and_then(|e| e.source()).is_some());
        assert_eq!(
            DockPersistenceError::AlreadyAttached.to_string(),
            "Workspace already has a persistence service bound"
        );
        assert_eq!(
            DockPersistenceError::ControllerInUse.to_string(),
            "Controller already bound to another workspace"
        );
        assert_eq!(
            DockPersistenceError::WorkerShuttingDown.to_string(),
            "Previous workspace worker is still shutting down"
        );
        let unavailable = DockPersistenceError::DataDirUnavailable(
            iron_platform::PlatformError::Failed("no home".into()),
        );
        assert_eq!(unavailable.to_string(), "User data directory unavailable");
        assert!(unavailable.source().is_some());
    }

    #[cfg(feature = "persistence-fs")]
    #[test]
    fn an_invalid_name_says_which_names_were_given() {
        let err = super::FileWorkspaceStorage::for_app("../App", "workspace.json").err();
        assert_eq!(
            err,
            Some(DockPersistenceError::InvalidName {
                application: "../App".into(),
                filename: "workspace.json".into(),
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid application/file name")
        );
    }

    use super::KeyValueWorkspaceStorage;
}

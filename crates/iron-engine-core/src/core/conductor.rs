//! The UI thread's conductor, wired into the host.
//!
//! Only the UI thread touches widgets and signals. Any other thread holds a
//! [`MainHandle`] (`Clone + Send + Sync`) and *asks* the UI thread to run a
//! job; the host drains those jobs from its event loop with a
//! [`DrainBudget`] (64 jobs or 2 ms) and requests one redraw per drain that
//! changed something.
//!
//! A job receives `&mut dyn MainContext`: what work from outside legitimately
//! needs (redraw, window list, exit, theme), never the whole host. The native
//! host `WinitApp` (in `iron-engine-ui`) and the [`HeadlessHost`] used in
//! tests both implement it.
//!
//! [`RemoteSignal`] lets a worker write a UI signal: the value travels in a
//! job and is applied on the UI thread, so the worker never sees the widget,
//! the signal or the host.
//!
//! ```
//! use iron_engine_core::core::conductor::HeadlessHost;
//! use iron_engine_core::core::Signal;
//!
//! let mut host = HeadlessHost::new();
//! let progress = Signal::new(0.0_f32);
//! let remote = progress.remote(&host.handle());
//! let worker = std::thread::spawn(move || {
//!     for step in 1..=4 {
//!         let _ = remote.set(step as f32 / 4.0);
//!     }
//! });
//! let _ = worker.join();
//! host.drain();
//! assert_eq!(progress.get(), 1.0);
//! ```
use crate::core::host_window::HostWindowId;
use crate::core::{graph, metrics::UiMetrics, theme::ThemeManager};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Threads of their own, created and counted by the conductor (no
/// code outside it calls `std::thread::spawn`).
#[cfg(not(target_arch = "wasm32"))]
pub use iron_engine_runtime::conductor::run_on_stack;
pub use iron_engine_runtime::conductor::Coalesced;
pub use iron_engine_runtime::conductor::{
    block_on, compute_threads, executor_stats, set_local_spawner, spawn_blocking,
    spawn_blocking_thread, spawn_local, spawn_with, spawn_with_main, spawn_with_token, sync, timer,
    CancellationToken, Clock, Deadline, DrainBudget, DrainReport, ExecutorStats, ExecutorsStats,
    LocalSpawner, LocalTask, MailboxError, NoLocalSpawner, Priority, Reply, ReplyError,
    SequenceKey, SpawnError, TaskHandle, TaskKind, TaskPriority, TaskScope, TestRuntime, Traits,
    VirtualClock,
};
pub use iron_engine_runtime::conductor::{
    compute, work_stealing_stats, GroupError, GroupJoin, GroupResult, GroupTimeout, JoinNext,
    TaskGroup, WorkStealingStats,
};
/// The cooperative executor of the web (slices between the page's
/// tasks, `yield_now` for long `async` jobs, the long-job fault).
pub use iron_engine_runtime::conductor::{
    cooperative_stats, has_yield_scheduler, set_yield_scheduler, yield_now, CooperativeStats,
    YieldNow, YieldScheduler, LONG_JOB_FAULT, SLICE_BUDGET,
};
pub use iron_engine_runtime::conductor::{
    dedicated_names, dedicated_stats, spawn_dedicated, spawn_dedicated_with_stack, DedicatedStats,
};

/// What a job posted to the UI thread may use. Implemented by the native host
/// and by [`HeadlessHost`]; jobs written against it run unchanged in tests.
pub trait MainContext: Any {
    /// Redraw every window once, when the current drain ends. Several calls
    /// in one drain still cost a single redraw per window.
    fn request_redraw(&mut self);
    /// Redraw one window once, when the current drain ends.
    fn request_window_redraw(&mut self, window: HostWindowId);
    /// Lays every window out again on its next frame, then redraws it, even
    /// when the retained widget tree is clean. For state a widget reads in
    /// its `layout` that changed outside the tree, with no mark (a model
    /// another thread updated, polled by the root): post a job through the
    /// [`MainHandle`] and call this. A change that goes through a `Signal`,
    /// a `Bind` or `mark_dirty` needs no call: the mark already relays out.
    /// The default implementation only redraws.
    fn request_layout(&mut self) {
        self.request_redraw();
    }
    /// Open native windows, the main window first.
    fn window_ids(&self) -> Vec<HostWindowId>;
    /// Ends the event loop at the next idle point.
    fn request_exit(&mut self);
    /// Whether an exit has been requested.
    fn exit_requested(&self) -> bool;
    /// Current theme, scheme and metrics (read-only).
    fn theme(&self) -> &ThemeManager;
    /// Text scale and density for every window; redraws them if it changed.
    fn set_ui_metrics(&mut self, metrics: UiMetrics) -> bool;
    /// Text family, weight and optical sizing of the theme; redraws
    /// every window (text is measured again) if it changed.
    fn set_font_settings(&mut self, settings: md3_design::FontSettings) -> bool;
    /// Dark (`true`) or light color scheme for every window; redraws them if
    /// it changed. `false` when the scheme already was the requested one.
    fn set_dark_mode(&mut self, dark: bool) -> bool;
    /// Contrast level the application asks for (the system can still raise
    /// it); redraws every window if it changed.
    fn set_contrast(&mut self, contrast: md3_design::color::ContrastLevel) -> bool;
    /// Seed color and scheme variant of the theme (used by
    /// `ThemePreset`); redraws every window if they changed. The default
    /// implementation ignores the request and returns `false`.
    fn set_seed_variant(
        &mut self,
        _seed: md3_design::color::Argb,
        _variant: md3_design::color::Variant,
    ) -> bool {
        false
    }
    /// Application request to reduce motion (the system can also ask);
    /// redraws every window if it changed.
    fn set_reduced_motion(&mut self, reduced: bool) -> bool;
    /// Whether the system's request for less motion counts
    /// (`FollowSystem`), or the application forces motion `Reduced` or `Full`.
    /// Redraws every window if it changed. The default implementation ignores
    /// the request and returns `false`.
    fn set_motion_policy(&mut self, _policy: md3_design::MotionPolicy) -> bool {
        false
    }
    /// What an animation does while motion is reduced: a short fade
    /// or a jump to the end. Redraws every window if it changed. The default
    /// implementation ignores the request and returns `false`.
    fn set_reduced_motion_policy(&mut self, _policy: md3_design::motion::ReducedMotion) -> bool {
        false
    }
    /// Duration and easing tokens, duration scale and tuned springs of the
    /// app theme (`ThemeManager::set_motion_spec`). Redraws every window if
    /// it changed. The default implementation ignores the request and
    /// returns `false`.
    fn set_motion_spec(&mut self, _spec: md3_design::motion::MotionSpec) -> bool {
        false
    }
    /// Pins a color role of the app theme to an exact color with `Some`, or
    /// gives it back to the generated scheme with `None`
    /// (`ThemeManager::set_color`). `true` when the pin changed; every
    /// window is redrawn if a color in use changed with it (under high
    /// contrast the pins are kept but not applied). The default
    /// implementation ignores the request and returns `false`.
    fn set_color(
        &mut self,
        _role: md3_design::ColorRole,
        _color: Option<md3_design::color::Argb>,
    ) -> bool {
        false
    }
    /// Sets an application token of the app theme with `Some`, or removes it
    /// with `None` (`ThemeManager::set_token`). Redraws every window if it
    /// changed. The default implementation ignores the request and returns
    /// `false`.
    fn set_token(&mut self, _name: &'static str, _value: Option<md3_design::TokenValue>) -> bool {
        false
    }
    /// The state layer switch and the press ripple of the app theme
    /// (`ThemeManager::set_interaction_effects`). Redraws every window if it
    /// changed. The default implementation ignores the request and returns
    /// `false`.
    fn set_interaction_effects(&mut self, _effects: md3_design::InteractionEffects) -> bool {
        false
    }
    /// How much glass the app shows, 0 (opaque) to 1 (the preset):
    /// `ThemeManager::set_glass_intensity`. Redraws every window if it
    /// changed. The default implementation ignores the request and returns
    /// `false`.
    fn set_glass_intensity(&mut self, _intensity: f32) -> bool {
        false
    }
    /// Depth of the band at the edges of every scrolling area, in dp, 0 for
    /// none: `ThemeManager::set_scroll_edges`. Redraws every window if it
    /// changed. The default implementation ignores the request and returns
    /// `false`.
    fn set_scroll_edges(&mut self, _depth: f32) -> bool {
        false
    }
    /// Applies every facet of a visual profile (shape, surface, measures,
    /// anatomy, motion, material, typography), keeping colors, text scale
    /// and accessibility requests: `ThemeManager::set_profile`. Lays out and
    /// redraws every window if it changed. The default implementation
    /// ignores the request and returns `false`.
    fn set_profile(&mut self, _profile: &md3_design::VisualProfile) -> bool {
        false
    }
    /// The light on glass surfaces follows how the device is held, from its
    /// motion sensors. `true` when it changed; `false` too on a device
    /// without them. The default implementation ignores the request and
    /// returns `false`.
    fn set_light_from_motion(&mut self, _enabled: bool) -> bool {
        false
    }
    /// The app's content goes to the edges of the main window, blurred and
    /// faded under the system bars, or stays clear of them. Widgets that
    /// must not go there use `env(safe-area-inset-*)`. Lays out and redraws
    /// once if it changed. The default implementation ignores the request
    /// and returns `false`.
    fn set_content_under_system_bars(&mut self, _under: bool) -> bool {
        false
    }
    /// Text and layout direction of the interface (right-to-left mirrors
    /// rows, arrows and anchored positions). Every window is laid out and
    /// redrawn once if it changed; nothing runs while it stays the same.
    /// `false` when the direction already was the requested one. The default
    /// implementation ignores the request and returns `false`.
    fn set_text_direction(&mut self, _direction: md3_design::TextDirection) -> bool {
        false
    }
    /// Patches the surface rule (fill, border, material, elevation) of a group
    /// of slots in the app theme. Every window is laid out and redrawn once if
    /// it changed. `false` when nothing changed. The default implementation
    /// ignores the request.
    fn set_surface_group(
        &mut self,
        _group: md3_design::SurfaceGroup,
        _patch: md3_design::SurfacePatch,
    ) -> bool {
        false
    }
    /// Patches one slot in the app theme, as [`Self::set_surface_group`].
    fn set_slot_style(
        &mut self,
        _slot: md3_design::StyleSlot,
        _patch: md3_design::SlotPatch,
    ) -> bool {
        false
    }
    /// Locale override of the interface (BCP 47 tag such as `"en-US"`; the
    /// built-in widget texts follow it). Every window is laid out and redrawn
    /// once if it changed. The default implementation ignores the request
    /// and returns `false`.
    fn set_locale_tag(&mut self, _tag: &'static str) -> bool {
        false
    }
    /// Handle for follow-up jobs.
    fn main_handle(&self) -> MainHandle;
    /// Title of the main window (title bar, taskbar, Alt+Tab).
    fn set_window_title(&mut self, title: &str);
    /// Current title of the main window.
    fn window_title(&self) -> &str;
    /// Main window in borderless full screen (`true`) or windowed.
    fn set_fullscreen(&mut self, fullscreen: bool);
    /// Whether the main window is in full screen.
    fn is_fullscreen(&self) -> bool;
    /// Hot reload: outer position and inner size (`x, y, width, height`, in
    /// physical pixels) of the main window. `None` by default.
    fn window_geometry(&self) -> Option<[i32; 4]> {
        None
    }
    /// Hot reload: position of the focused widget of the main window in its
    /// focus order. `None` by default.
    fn focus_path(&self) -> Option<usize> {
        None
    }
    /// Excludes the main window from screen capture and recording
    /// (`true`) or includes it again. `true` when the platform applied it;
    /// the default implementation (and platforms without support) answer `false`.
    fn set_capture_protection(&mut self, _protected: bool) -> bool {
        false
    }
    /// Asks for the user's attention without stealing focus (Windows:
    /// flashes the main window's taskbar button until it is activated).
    /// `true` when the platform did it; the default implementation (and
    /// platforms without support) answer `false`.
    fn request_attention(&mut self) -> bool {
        false
    }
    /// Borrowed native handle of the main window (HWND on Windows), to
    /// parent native dialogs (`FileDialogOptions::with_owner_handle`). `None`
    /// by default and on platforms without one.
    fn main_window_handle(&self) -> Option<isize> {
        None
    }
    /// System Back (Android Back, Escape-like platform gesture). The
    /// open modal takes it and closes; `false` when nothing took it, so the
    /// application follows its own stack. `false` by default.
    fn system_back(&mut self) -> bool {
        false
    }
    /// Predictive Back in progress (`0.0..=1.0`): the open modal
    /// previews its exit. `false` when nothing took it, and by default.
    fn system_back_progress(&mut self, _progress: f32) -> bool {
        false
    }
    /// The predictive Back gesture was cancelled: the open modal goes
    /// back to its full size. `false` when nothing took it, and by default.
    fn system_back_cancel(&mut self) -> bool {
        false
    }
    /// Opens a new window showing the request's root, on the host's
    /// next turn of the event loop. A host that has no other windows (the web
    /// page, a phone) gives the request back, root included: the default.
    fn open_window(&mut self, request: WindowRequest) -> Result<(), WindowRequest> {
        Err(request)
    }
}

/// A window the app asks the host to open, with its root widget.
/// The host creates it on its next turn of the event loop and tells
/// [`with_on_open`](Self::with_on_open) which window it is.
pub struct WindowRequest {
    title: String,
    width: u32,
    height: u32,
    root: Box<dyn crate::core::widget::Widget>,
    on_open: Option<Box<dyn FnOnce(Option<HostWindowId>)>>,
}

impl std::fmt::Debug for WindowRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowRequest")
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl WindowRequest {
    /// A window titled `title`, `width` × `height` logical pixels, showing `root`.
    pub fn new(
        title: impl Into<String>,
        width: u32,
        height: u32,
        root: Box<dyn crate::core::widget::Widget>,
    ) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            root,
            on_open: None,
        }
    }
    /// Called once on the UI thread: `Some(id)` when the window opened,
    /// `None` when the system refused to create it.
    pub fn with_on_open(mut self, on_open: impl FnOnce(Option<HostWindowId>) + 'static) -> Self {
        self.on_open = Some(Box::new(on_open));
        self
    }
    /// The window title.
    pub fn title(&self) -> &str {
        &self.title
    }
    /// The requested size in logical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    /// The root widget, for a request that was refused.
    pub fn into_root(self) -> Box<dyn crate::core::widget::Widget> {
        self.root
    }
    /// Splits the request for the host: title, size, root and the callback.
    #[allow(clippy::type_complexity)]
    pub fn into_parts(
        self,
    ) -> (
        String,
        (u32, u32),
        Box<dyn crate::core::widget::Widget>,
        Option<Box<dyn FnOnce(Option<HostWindowId>)>>,
    ) {
        (
            self.title,
            (self.width, self.height),
            self.root,
            self.on_open,
        )
    }
}

/// Answer of the application's close handler when the user asks to close the
/// main window. `Cancel` keeps it open; the application may close it
/// later with [`MainContext::request_exit`], which is never vetoed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// Closes the window.
    Close,
    /// Keeps the window open.
    Cancel,
}

/// `Clone + Send + Sync` address of the UI thread.
pub type MainHandle = iron_engine_runtime::conductor::MainHandle<dyn MainContext>;
/// Owner of the UI-thread mailbox; lives in the host.
pub type MainConductor = iron_engine_runtime::conductor::MainConductor<dyn MainContext>;
/// A unit of work for the UI thread.
pub type MainJob = Box<dyn FnOnce(&mut (dyn MainContext + 'static)) + Send>;

/// Jobs the UI mailbox holds before `post` answers [`MailboxError::Full`].
pub const MAIN_MAILBOX_CAPACITY: usize = 4096;

iron_thread_store::thread_store! {
    static CURRENT: RefCell<Option<MainHandle>> = const { RefCell::new(None) };
}

/// Handle of the host most recently created on this thread, for code that is
/// built without access to the host (a catalog page, a widget factory).
/// `None` outside a host, for example in widget unit tests.
pub fn current_main_handle() -> Option<MainHandle> {
    CURRENT.with(|current| current.borrow().clone())
}
#[doc(hidden)]
pub fn install_current_main_handle(handle: MainHandle) {
    // E2: crates below the core reach the same mailbox without the context.
    iron_engine_runtime::conductor::install_current_ui_poster(handle.ui_poster());
    CURRENT.with(|current| *current.borrow_mut() = Some(handle));
}

/// Host without windows or GPU for tests: owns a [`MainConductor`], counts
/// redraws and exit requests, and drains like the native host does.
pub struct HeadlessHost {
    conductor: Rc<MainConductor>,
    handle: MainHandle,
    theme: ThemeManager,
    windows: Vec<HostWindowId>,
    budget: DrainBudget,
    redraw_all: bool,
    window_redraws: Vec<HostWindowId>,
    redraws: usize,
    window_redraw_count: usize,
    exit: bool,
    title: String,
    fullscreen: bool,
    /// Accepts [`MainContext::open_window`] (on by default).
    new_windows: bool,
    /// Roots of the windows opened through [`MainContext::open_window`].
    opened: Vec<Box<dyn crate::core::widget::Widget>>,
}

impl std::fmt::Debug for HeadlessHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadlessHost")
            .field("pending", &self.handle.pending())
            .field("redraws", &self.redraws)
            .field("exit", &self.exit)
            .finish()
    }
}

impl Default for HeadlessHost {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadlessHost {
    /// One window; becomes this thread's [`current_main_handle`].
    pub fn new() -> Self {
        let conductor = Rc::new(MainConductor::new(MAIN_MAILBOX_CAPACITY));
        let handle = conductor.handle();
        install_current_main_handle(handle.clone());
        Self {
            conductor,
            handle,
            theme: ThemeManager::default(),
            windows: vec![HostWindowId::from(1)],
            budget: DrainBudget::default(),
            redraw_all: false,
            window_redraws: Vec::new(),
            redraws: 0,
            window_redraw_count: 0,
            exit: false,
            title: String::new(),
            fullscreen: false,
            new_windows: true,
            opened: Vec::new(),
        }
    }
    /// Refuses [`MainContext::open_window`], as a web page or a phone does.
    pub fn without_new_windows(mut self) -> Self {
        self.new_windows = false;
        self
    }
    /// Roots of the windows opened so far, in order.
    pub fn opened_windows(&self) -> &[Box<dyn crate::core::widget::Widget>] {
        &self.opened
    }
    /// `count` fake windows with ids 1..=count.
    pub fn with_windows(mut self, count: u64) -> Self {
        self.windows = (1..=count).map(HostWindowId::from).collect();
        self
    }
    /// Sets the budget for draining queued work.
    pub fn with_budget(mut self, budget: DrainBudget) -> Self {
        self.budget = budget;
        self
    }
    /// Returns a handle other threads use to run work on the UI thread.
    pub fn handle(&self) -> MainHandle {
        self.handle.clone()
    }
    /// Mutable access to the theme manager.
    pub fn theme_mut(&mut self) -> &mut ThemeManager {
        &mut self.theme
    }
    /// Runs pending jobs (and the jobs they post) within the budget, then
    /// issues at most one redraw for the whole drain.
    pub fn drain(&mut self) -> DrainReport {
        let conductor = self.conductor.clone();
        let budget = self.budget;
        let report = conductor.drain_until_idle(self, budget);
        if self.redraw_all {
            self.redraws += 1;
        } else if !self.window_redraws.is_empty() {
            self.redraws += 1;
            self.window_redraw_count += self.window_redraws.len();
        }
        self.redraw_all = false;
        self.window_redraws.clear();
        report
    }
    /// Drains that ended with a redraw request.
    pub fn redraw_count(&self) -> usize {
        self.redraws
    }
    /// Single-window redraws issued, one per distinct window per drain.
    pub fn window_redraw_count(&self) -> usize {
        self.window_redraw_count
    }
    /// Time until the earliest timer of [`MainHandle::run_after`] /
    /// [`MainHandle::interval`]; `None` means the native host would sleep in
    /// `ControlFlow::Wait`.
    pub fn time_until_next_timer(&self) -> Option<std::time::Duration> {
        self.conductor.time_until_next_timer()
    }
}

impl MainContext for HeadlessHost {
    fn open_window(&mut self, request: WindowRequest) -> Result<(), WindowRequest> {
        if !self.new_windows {
            return Err(request);
        }
        let next = self
            .windows
            .iter()
            .map(|w| u64::from(*w))
            .max()
            .unwrap_or(0)
            + 1;
        let id = HostWindowId::from(next);
        self.windows.push(id);
        let (_, _, root, on_open) = request.into_parts();
        self.opened.push(root);
        if let Some(on_open) = on_open {
            on_open(Some(id));
        }
        Ok(())
    }
    fn request_redraw(&mut self) {
        self.redraw_all = true;
    }
    fn request_window_redraw(&mut self, window: HostWindowId) {
        if !self.window_redraws.contains(&window) {
            self.window_redraws.push(window);
        }
    }
    fn window_ids(&self) -> Vec<HostWindowId> {
        self.windows.clone()
    }
    fn request_exit(&mut self) {
        self.exit = true;
    }
    fn exit_requested(&self) -> bool {
        self.exit
    }
    fn theme(&self) -> &ThemeManager {
        &self.theme
    }
    fn set_ui_metrics(&mut self, metrics: UiMetrics) -> bool {
        if self.theme.ui_metrics() == metrics {
            return false;
        }
        self.theme.set_ui_metrics(metrics);
        self.redraw_all = true;
        true
    }
    fn set_font_settings(&mut self, settings: md3_design::FontSettings) -> bool {
        if !self.theme.set_font_settings(settings) {
            return false;
        }
        self.redraw_all = true;
        true
    }
    fn set_dark_mode(&mut self, dark: bool) -> bool {
        if self.theme.config().dark == dark {
            return false;
        }
        self.theme.set_dark_mode(dark);
        self.redraw_all = true;
        true
    }
    fn set_contrast(&mut self, contrast: md3_design::color::ContrastLevel) -> bool {
        if self.theme.config().contrast == contrast {
            return false;
        }
        self.theme.set_contrast(contrast);
        self.redraw_all = true;
        true
    }
    fn set_seed_variant(
        &mut self,
        seed: md3_design::color::Argb,
        variant: md3_design::color::Variant,
    ) -> bool {
        if self.theme.config().seed == seed && self.theme.config().variant == variant {
            return false;
        }
        let config = self
            .theme
            .config()
            .clone()
            .with_seed(seed)
            .with_variant(variant);
        let _ = self.theme.set_config(config);
        self.redraw_all = true;
        true
    }
    fn set_text_direction(&mut self, direction: md3_design::TextDirection) -> bool {
        if self.theme.text_direction() == direction {
            return false;
        }
        self.theme.set_text_direction(direction);
        self.redraw_all = true;
        true
    }
    fn set_surface_group(
        &mut self,
        group: md3_design::SurfaceGroup,
        patch: md3_design::SurfacePatch,
    ) -> bool {
        let before = self.theme.revision();
        self.theme.set_surface_group(group, patch);
        let changed = self.theme.revision() != before;
        self.redraw_all |= changed;
        changed
    }
    fn set_slot_style(
        &mut self,
        slot: md3_design::StyleSlot,
        patch: md3_design::SlotPatch,
    ) -> bool {
        let before = self.theme.revision();
        self.theme.set_slot_style(slot, patch);
        let changed = self.theme.revision() != before;
        self.redraw_all |= changed;
        changed
    }
    fn set_locale_tag(&mut self, tag: &'static str) -> bool {
        if self.theme.locale_tag() == tag {
            return false;
        }
        self.theme.set_locale_tag(tag);
        self.redraw_all = true;
        true
    }
    fn set_reduced_motion(&mut self, reduced: bool) -> bool {
        if self.theme.config().reduced_motion == reduced {
            return false;
        }
        self.theme.set_reduced_motion(reduced);
        self.redraw_all = true;
        true
    }
    fn set_motion_policy(&mut self, policy: md3_design::MotionPolicy) -> bool {
        if self.theme.motion_policy() == policy {
            return false;
        }
        self.theme.set_motion_policy(policy);
        self.redraw_all = true;
        true
    }
    fn set_reduced_motion_policy(&mut self, policy: md3_design::motion::ReducedMotion) -> bool {
        if self.theme.reduced_motion_policy() == policy {
            return false;
        }
        self.theme.set_reduced_motion_policy(policy);
        self.redraw_all = true;
        true
    }
    fn set_motion_spec(&mut self, spec: md3_design::motion::MotionSpec) -> bool {
        let before = self.theme.revision();
        self.theme.set_motion_spec(spec);
        if self.theme.revision() == before {
            return false;
        }
        self.redraw_all = true;
        true
    }
    fn set_color(
        &mut self,
        role: md3_design::ColorRole,
        color: Option<md3_design::color::Argb>,
    ) -> bool {
        let (pins, revision) = (self.theme.colors(), self.theme.revision());
        self.theme.set_color(role, color);
        if self.theme.colors() == pins {
            return false;
        }
        // A pin that is not applied (high contrast) changes no pixel.
        self.redraw_all |= self.theme.revision() != revision;
        true
    }
    fn set_token(&mut self, name: &'static str, value: Option<md3_design::TokenValue>) -> bool {
        let before = self.theme.revision();
        self.theme.set_token(name, value);
        if self.theme.revision() == before {
            return false;
        }
        self.redraw_all = true;
        true
    }
    fn set_interaction_effects(&mut self, effects: md3_design::InteractionEffects) -> bool {
        let before = self.theme.revision();
        self.theme.set_interaction_effects(effects);
        if self.theme.revision() == before {
            return false;
        }
        self.redraw_all = true;
        true
    }
    fn set_profile(&mut self, profile: &md3_design::VisualProfile) -> bool {
        let before = self.theme.revision();
        self.theme.set_profile(profile);
        let changed = self.theme.revision() != before;
        self.redraw_all |= changed;
        changed
    }
    fn set_scroll_edges(&mut self, depth: f32) -> bool {
        let before = self.theme.revision();
        self.theme.set_scroll_edges(depth);
        let changed = self.theme.revision() != before;
        self.redraw_all |= changed;
        changed
    }
    fn set_glass_intensity(&mut self, intensity: f32) -> bool {
        let before = self.theme.revision();
        self.theme.set_glass_intensity(intensity);
        let changed = self.theme.revision() != before;
        self.redraw_all |= changed;
        changed
    }
    fn main_handle(&self) -> MainHandle {
        self.handle.clone()
    }
    fn set_window_title(&mut self, title: &str) {
        title.clone_into(&mut self.title);
    }
    fn window_title(&self) -> &str {
        &self.title
    }
    fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }
    fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }
}

// ---------------------------------------------------------------------------
// RemoteSignal

/// The UI signal a [`RemoteSignal`] writes: only the raw arena key travels to
/// workers; it is turned back into a [`graph::Signal`] on the UI thread. A key
/// never keeps the signal alive; a disposed one makes the remote closed.
struct Target<T> {
    raw: (u32, u32),
    _marker: std::marker::PhantomData<fn() -> T>,
}
impl<T> Clone for Target<T> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw,
            _marker: std::marker::PhantomData,
        }
    }
}

/// Locks a mutex, recovering the data if a panicking thread poisoned it.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

type Update<T> = Box<dyn FnOnce(&mut T) + Send>;
enum Op<T> {
    Set(T),
    Update(Update<T>),
}

struct Pending<T> {
    ops: Vec<Op<T>>,
    capacity: usize,
    stats: RemoteStats,
}

struct Shared<T> {
    pending: Mutex<Pending<T>>,
    /// The target signal is gone (its widget unmounted).
    closed: AtomicBool,
}

/// Writes a [`RemoteSignal`] keeps for the next drain before refusing
/// [`update`](RemoteSignal::update)s ([`RemoteSignal::with_capacity`]).
pub const REMOTE_PENDING_CAPACITY: usize = 16_384;

/// What happened to the writes of a [`RemoteSignal`] and its clones
/// ([`RemoteSignal::stats`]). Every accepted write ends as applied,
/// superseded or dropped, or is still [`pending`](Self::pending).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteStats {
    /// Writes taken.
    pub accepted: u64,
    /// Writes refused: the queue of pending writes was full
    /// ([`MailboxError::Full`]). Writes to a closed remote are not counted.
    pub refused: u64,
    /// Writes replaced by a later [`set`](RemoteSignal::set) before the UI
    /// thread applied them.
    pub superseded: u64,
    /// Writes the UI thread applied.
    pub applied: u64,
    /// Writes thrown away unapplied: the signal was gone or the scope's
    /// token was cancelled.
    pub dropped: u64,
    /// Writes waiting for the next drain.
    pub pending: usize,
}

/// `Send + Clone` writer for a UI signal, usable from any thread.
///
/// Writes are queued and applied on the UI thread in order, in one job per
/// drain: a fast worker that calls [`set`](Self::set) a thousand times between
/// two frames costs one job and the UI sees the latest value (earlier `set`s
/// are superseded, `update`s after them still apply).
///
/// **Delivery.** A write that was accepted reaches the UI thread in its next
/// drain whatever the load of the UI queue: the remote hands its pending
/// writes through a [`Coalesced`]
/// job, which is never refused for lack of room. The last write of a worker
/// arrives without another write to push it.
///
/// **Limits.** `set` keeps one value. `update`s pile up while the UI thread
/// does not drain; past [`REMOTE_PENDING_CAPACITY`] (or the capacity given
/// to [`with_capacity`](Self::with_capacity)) an `update` fails with
/// [`MailboxError::Full`] and the worker should slow down. Writes fail with
/// [`MailboxError::Closed`] once the signal is gone or the token given to
/// [`remote_scoped`](graph::Signal::remote_scoped) is cancelled, so the
/// worker can stop. [`stats`](Self::stats) tells what became of each write.
pub struct RemoteSignal<T: Send + 'static> {
    flush: iron_engine_runtime::conductor::Coalesced<dyn MainContext>,
    shared: Arc<Shared<T>>,
    token: Option<CancellationToken>,
}

impl<T: Send + 'static> Clone for RemoteSignal<T> {
    fn clone(&self) -> Self {
        Self {
            flush: self.flush.clone(),
            shared: self.shared.clone(),
            token: self.token.clone(),
        }
    }
}

impl<T: Send + 'static> std::fmt::Debug for RemoteSignal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteSignal")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl<T: Send + 'static> RemoteSignal<T> {
    fn new(
        handle: &MainHandle,
        target: Target<T>,
        token: Option<CancellationToken>,
        origin: crate::core::operation::Origin,
    ) -> Self {
        let shared = Arc::new(Shared {
            pending: Mutex::new(Pending {
                ops: Vec::new(),
                capacity: REMOTE_PENDING_CAPACITY,
                stats: RemoteStats::default(),
            }),
            closed: AtomicBool::new(false),
        });
        let flush = {
            let shared = shared.clone();
            let token = token.clone();
            handle.coalesced(move |_| {
                let ops = std::mem::take(&mut lock(&shared.pending).ops);
                if ops.is_empty() {
                    return;
                }
                let count = ops.len() as u64;
                let cancelled = token.as_ref().is_some_and(CancellationToken::is_cancelled);
                let op = crate::core::operation::Op::begin("remote_write", origin);
                let applied = !cancelled && op.applying(|| apply(&target, ops));
                op.end(if applied { "applied" } else { "dropped" });
                if !applied && !cancelled {
                    shared.closed.store(true, Ordering::Release);
                }
                let mut pending = lock(&shared.pending);
                if applied {
                    pending.stats.applied += count;
                } else {
                    pending.stats.dropped += count;
                }
            })
        };
        Self {
            flush,
            shared,
            token,
        }
    }
    /// The same remote keeping at most `capacity` pending writes (at least
    /// one); see the type's limits. Applies to every clone.
    #[must_use]
    pub fn with_capacity(self, capacity: usize) -> Self {
        lock(&self.shared.pending).capacity = capacity.max(1);
        self
    }
    /// What became of the writes made through this remote and its clones.
    pub fn stats(&self) -> RemoteStats {
        let pending = lock(&self.shared.pending);
        RemoteStats {
            pending: pending.ops.len(),
            ..pending.stats
        }
    }
    /// True once writes can no longer reach the UI: the signal was dropped or
    /// the scope's token was cancelled.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
            || self
                .token
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    }
    /// Replaces the value on the UI thread. Supersedes writes not yet applied.
    pub fn set(&self, value: T) -> Result<(), MailboxError> {
        self.push(Op::Set(value), true)
    }
    /// Changes the value in place on the UI thread, after earlier writes.
    pub fn update(&self, f: impl FnOnce(&mut T) + Send + 'static) -> Result<(), MailboxError> {
        self.push(Op::Update(Box::new(f)), false)
    }
    fn push(&self, op: Op<T>, supersede: bool) -> Result<(), MailboxError> {
        if self.is_closed() {
            return Err(MailboxError::Closed);
        }
        let replaced = {
            let mut pending = lock(&self.shared.pending);
            let replaced = if supersede {
                pending.stats.superseded += pending.ops.len() as u64;
                std::mem::take(&mut pending.ops)
            } else if pending.ops.len() >= pending.capacity {
                pending.stats.refused += 1;
                return Err(MailboxError::Full);
            } else {
                Vec::new()
            };
            pending.ops.push(op);
            pending.stats.accepted += 1;
            replaced
        };
        // Outside the lock: a superseded update closure may own anything.
        drop(replaced);
        if self.flush.request() {
            Ok(())
        } else {
            // The UI conductor is gone: nothing will apply the write.
            self.shared.closed.store(true, Ordering::Release);
            let dropped = {
                let mut pending = lock(&self.shared.pending);
                pending.stats.dropped += pending.ops.len() as u64;
                std::mem::take(&mut pending.ops)
            };
            drop(dropped);
            Err(MailboxError::Closed)
        }
    }
}

fn run_ops<T>(value: &mut T, ops: Vec<Op<T>>) {
    for op in ops {
        match op {
            Op::Set(new) => *value = new,
            Op::Update(f) => f(value),
        }
    }
}

/// Runs on the UI thread. False when the target no longer exists.
fn apply<T: 'static>(target: &Target<T>, ops: Vec<Op<T>>) -> bool {
    let signal = graph::Signal::<T>::from_raw(target.raw);
    if !signal.is_alive() {
        return false;
    }
    // One write, one notification.
    signal.update(|value| run_ops(value, ops));
    true
}

impl<T: Send + 'static> graph::Signal<T> {
    /// A writer that worker threads can hold. Call on the UI thread. The
    /// handle carries only the signal's key; it is dereferenced on the UI
    /// thread that owns the arena, and never keeps the signal alive.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn remote(&self, handle: &MainHandle) -> RemoteSignal<T> {
        RemoteSignal::new(
            handle,
            self.target(),
            None,
            crate::core::operation::origin(),
        )
    }
    /// Like [`remote`](Self::remote); writes stop (and queued ones are
    /// skipped) when `token` is cancelled, for example by the [`TaskScope`]
    /// of the widget that started the work.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn remote_scoped(&self, handle: &MainHandle, token: CancellationToken) -> RemoteSignal<T> {
        RemoteSignal::new(
            handle,
            self.target(),
            Some(token),
            crate::core::operation::origin(),
        )
    }
    fn target(&self) -> Target<T> {
        Target {
            raw: self.raw(),
            _marker: std::marker::PhantomData,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn job_posting_a_job_costs_one_drain_and_one_redraw() {
        // Counts jobs, not time: a loaded machine can spend the default 2 ms
        // budget on the first job alone.
        let mut host =
            HeadlessHost::new().with_budget(iron_engine_runtime::conductor::DrainBudget {
                max_jobs: 64,
                max_time: std::time::Duration::from_secs(5),
            });
        let handle = host.handle();
        let _ = handle.post(|ctx| {
            ctx.request_redraw();
            let _ = ctx.main_handle().post(|ctx| ctx.request_redraw());
        });
        let report = host.drain();
        assert_eq!((report.ran, report.remaining), (2, 0));
        assert_eq!(host.redraw_count(), 1);
        assert_eq!(host.drain().ran, 0);
        assert_eq!(host.redraw_count(), 1, "an empty drain does not redraw");
    }

    /// A job asks for a layout: the headless host, which keeps no tree,
    /// redraws once (the native host also marks its engines dirty).
    #[test]
    fn request_layout_redraws_once() {
        let mut host = HeadlessHost::new();
        let handle = host.handle();
        let _ = handle.post(|ctx| {
            ctx.request_layout();
            ctx.request_layout();
        });
        let report = host.drain();
        assert_eq!(report.ran, 1);
        assert_eq!(host.redraw_count(), 1);
    }

    /// Gallery redesign: a job switches the scheme, the contrast and the
    /// motion request; each change redraws once, a repeated value does not.
    #[test]
    fn jobs_change_color_scheme_contrast_and_motion_once() {
        let mut host = HeadlessHost::new();
        let handle = host.handle();
        let _ = handle.post(|ctx| {
            assert!(ctx.set_dark_mode(true));
            assert!(!ctx.set_dark_mode(true));
            assert!(ctx.set_contrast(md3_design::color::ContrastLevel::High));
            assert!(!ctx.set_contrast(md3_design::color::ContrastLevel::High));
            assert!(ctx.set_reduced_motion(true));
            assert!(!ctx.set_reduced_motion(true));
        });
        let _ = host.drain();
        assert_eq!(host.redraw_count(), 1);
        let theme = host.theme();
        assert!(theme.is_dark());
        assert_eq!(theme.contrast(), md3_design::color::ContrastLevel::High);
        assert!(theme.reduced_motion());
        let _ = handle.post(|ctx| {
            assert!(!ctx.set_dark_mode(true));
        });
        let _ = host.drain();
        assert_eq!(
            host.redraw_count(),
            1,
            "an unchanged scheme does not redraw"
        );
    }

    /// Direction and locale override: one redraw per change, none when the
    /// value is already the requested one.
    #[test]
    fn jobs_change_text_direction_and_locale_once() {
        let mut host = HeadlessHost::new();
        let handle = host.handle();
        let _ = handle.post(|ctx| {
            assert!(ctx.set_text_direction(md3_design::TextDirection::Rtl));
            assert!(!ctx.set_text_direction(md3_design::TextDirection::Rtl));
            assert!(ctx.set_locale_tag("pt-BR"));
            assert!(!ctx.set_locale_tag("pt-BR"));
        });
        let _ = host.drain();
        assert_eq!(host.redraw_count(), 1);
        assert_eq!(
            host.theme().text_direction(),
            md3_design::TextDirection::Rtl
        );
        assert_eq!(host.theme().locale_tag(), "pt-BR");
        let _ = handle.post(|ctx| {
            assert!(!ctx.set_text_direction(md3_design::TextDirection::Rtl));
            assert!(!ctx.set_locale_tag("pt-BR"));
        });
        let _ = host.drain();
        assert_eq!(host.redraw_count(), 1, "unchanged values do not redraw");
    }

    #[test]
    fn urgent_jobs_reach_the_headless_host_before_normal_ones() {
        let mut host =
            HeadlessHost::new().with_budget(iron_engine_runtime::conductor::DrainBudget {
                max_jobs: 64,
                max_time: Duration::from_secs(5),
            });
        let handle = host.handle();
        let order = Arc::new(Mutex::new(Vec::new()));
        let log = order.clone();
        let _ = handle.post(move |_| {
            if let Ok(mut log) = log.lock() {
                log.push("progress");
            }
        });
        let log = order.clone();
        let _ = handle.post_with(Priority::Urgent, move |ctx| {
            if let Ok(mut log) = log.lock() {
                log.push("input");
            }
            ctx.request_redraw();
        });
        let report = host.drain();
        assert_eq!((report.ran, report.remaining), (2, 0));
        assert_eq!(
            order.lock().map(|l| l.clone()).unwrap_or_default(),
            vec!["input", "progress"]
        );
        assert_eq!(host.redraw_count(), 1);
    }

    #[test]
    fn jobs_see_only_the_context() {
        let mut host = HeadlessHost::new().with_windows(2);
        let handle = host.handle();
        let reply = handle.ask(|ctx| {
            let windows = ctx.window_ids();
            ctx.request_window_redraw(windows[1]);
            ctx.request_window_redraw(windows[1]);
            ctx.request_exit();
            windows.len()
        });
        let _report = host.drain();
        assert_eq!(
            reply.map(|r| r.recv_timeout(Duration::from_secs(1))),
            Ok(Ok(2))
        );
        assert!(host.exit_requested());
        assert_eq!((host.redraw_count(), host.window_redraw_count()), (1, 1));
    }

    #[test]
    fn a_timer_wakes_the_headless_host_once_then_it_idles_without_deadline() {
        let rt = TestRuntime::new();
        let mut host = HeadlessHost::new();
        assert_eq!(host.time_until_next_timer(), None, "idle: Wait");
        let timer = host
            .handle()
            .run_after(Duration::from_millis(300), |ctx| ctx.request_redraw());
        assert_eq!(
            host.time_until_next_timer(),
            Some(Duration::from_millis(300)),
            "the host would WaitUntil(now + 300 ms)"
        );
        rt.advance(Duration::from_millis(300));
        assert_eq!(host.drain().ran, 1);
        assert_eq!(host.redraw_count(), 1);
        assert_eq!(host.time_until_next_timer(), None, "back to Wait");
        for _ in 0..10 {
            rt.advance(Duration::from_secs(1));
            assert_eq!(host.drain().ran, 0);
        }
        assert_eq!(host.redraw_count(), 1, "idle: no further frames");
        drop(timer);
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn a_worker_watch_feeds_a_ui_signal_through_a_listener() {
        let mut host = HeadlessHost::new();
        let scope = graph::Scope::new();
        // A graph signal is a `Send` id; the listener runs on the UI thread.
        let progress = scope.run(|| graph::Signal::new(0u32));
        let watch = sync::Watch::new();
        let _listener = host.handle().listen(watch.subscribe(), move |ctx, p| {
            progress.set(p);
            ctx.request_redraw();
        });
        let worker = std::thread::spawn(move || {
            for p in 1..=50 {
                watch.send(p);
            }
        });
        let _ = worker.join();
        let _report = host.drain();
        assert_eq!(progress.get(), 50);
        assert_eq!(host.redraw_count(), 1, "fifty updates, one redraw");
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn remote_signal_coalesces_writes_and_keeps_order() -> Result<(), MailboxError> {
        let mut host = HeadlessHost::new();
        let signal = graph::Signal::new(0_u32);
        let notified = Rc::new(std::cell::Cell::new(0));
        let count = notified.clone();
        let _sub = signal.subscribe_disposable(move || count.set(count.get() + 1));
        let remote = signal.remote(&host.handle());
        let worker = remote.clone();
        let _ = std::thread::spawn(move || {
            for i in 1..=100 {
                let _ = worker.set(i);
            }
            let _ = worker.update(|v| *v += 1);
        })
        .join();
        assert_eq!(host.handle().pending(), 0, "no place taken in the queue");
        let report = host.drain();
        assert_eq!(report.ran, 1, "one job for 101 writes");
        assert_eq!(signal.get(), 101);
        assert_eq!(notified.get(), 1, "one notification per drain");
        remote.update(|v| *v *= 2)?;
        remote.set(7)?;
        let _report = host.drain();
        assert_eq!(signal.get(), 7, "a later set supersedes earlier writes");
        Ok(())
    }

    /// T03: the last write of a worker arrives with the UI queue full and
    /// without another write to push it.
    #[test]
    fn a_remote_write_arrives_with_the_ui_queue_full() {
        let mut host = HeadlessHost::new();
        let handle = host.handle();
        let signal = graph::Signal::new(0_u32);
        let remote = signal.remote(&handle);
        while handle.post(|_| {}).is_ok() {}
        assert_eq!(handle.post(|_| {}), Err(MailboxError::Full));
        assert_eq!(
            remote.set(9),
            Ok(()),
            "the write needs no place in the queue"
        );
        let _report = host.drain();
        assert_eq!(signal.get(), 9);
        let stats = remote.stats();
        assert_eq!((stats.accepted, stats.applied, stats.pending), (1, 1, 0));
    }

    /// T04: ten thousand writes with the UI thread stalled keep a bounded
    /// queue, and every write is accounted for.
    #[test]
    fn remote_writes_are_bounded_and_accounted_for() {
        let mut host = HeadlessHost::new();
        let signal = graph::Signal::new(0_u64);
        let remote = signal.remote(&host.handle()).with_capacity(100);
        let mut refused = 0_u64;
        for _ in 0..10_000 {
            let written = remote.update(|v| *v += 1);
            assert_ne!(written, Err(MailboxError::Closed));
            refused += u64::from(written.is_err());
        }
        assert_eq!(refused, 9_900, "past the capacity the worker is told");
        assert_eq!(remote.stats().pending, 100);
        // A set replaces everything and is never refused.
        assert_eq!(remote.set(5), Ok(()));
        assert_eq!(remote.update(|v| *v += 1), Ok(()));
        let _report = host.drain();
        assert_eq!(signal.get(), 6);
        let stats = remote.stats();
        assert_eq!(
            (
                stats.accepted,
                stats.refused,
                stats.superseded,
                stats.applied
            ),
            (102, 9_900, 100, 2)
        );
        assert_eq!(
            stats.accepted,
            stats.applied + stats.superseded + stats.dropped + stats.pending as u64
        );
        // Ten thousand sets from a worker: one value kept, one job.
        for value in 0..10_000 {
            let _ = remote.set(value);
        }
        assert_eq!(remote.stats().pending, 1);
        let _report = host.drain();
        assert_eq!(signal.get(), 9_999);
    }

    #[test]
    fn remote_signal_closes_when_the_signal_is_gone() {
        let mut host = HeadlessHost::new();
        let signal = graph::Signal::new(String::new());
        let remote = signal.remote(&host.handle());
        signal.dispose();
        assert_eq!(remote.set("late".into()), Ok(()));
        let _report = host.drain();
        assert!(remote.is_closed());
        assert_eq!(remote.set("later".into()), Err(MailboxError::Closed));
    }

    #[test]
    fn unmounting_cancels_pending_work() {
        // A widget owns the scope; dropping the widget drops the scope.
        struct Widgetish {
            _scope: TaskScope,
        }
        let mut host = HeadlessHost::new();
        let scope = TaskScope::new();
        let token = scope.token();
        let widget = Widgetish { _scope: scope };
        let signal = graph::Signal::new(0_u8);
        let remote = signal.remote_scoped(&host.handle(), token.clone());
        assert_eq!(remote.set(1), Ok(()));
        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        let _ = host.handle().post_scoped(Some(token), move |ctx| {
            flag.store(true, Ordering::SeqCst);
            ctx.request_redraw();
        });
        drop(widget);
        let report = host.drain();
        // The remote's own job runs and throws the write away; the posted
        // job is skipped.
        assert_eq!((report.ran, report.skipped_cancelled), (1, 1));
        assert_eq!(remote.stats().dropped, 1);
        assert_eq!(signal.get(), 0);
        assert!(!ran.load(Ordering::SeqCst));
        assert_eq!(host.redraw_count(), 0);
        assert_eq!(remote.set(2), Err(MailboxError::Closed));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn graph_signals_are_written_on_the_ui_thread() -> Result<(), MailboxError> {
        let mut host = HeadlessHost::new();
        let scope = graph::Scope::new();
        let (signal, doubled) = scope.run(|| {
            let signal = graph::Signal::new(1_i32);
            let doubled = graph::Computed::new(move || signal.get() * 2);
            (signal, doubled)
        });
        let remote = signal.remote(&host.handle());
        let _ = std::thread::spawn(move || remote.set(21)).join();
        let _report = host.drain();
        assert_eq!(doubled.get(), 42);
        let remote = signal.remote(&host.handle());
        drop(scope);
        remote.set(5)?;
        let _report = host.drain();
        assert!(remote.is_closed());
        Ok(())
    }

    #[test]
    fn a_remote_never_keeps_its_signal_alive() {
        let mut host = HeadlessHost::new();
        let before = graph::live_node_count();
        let owner = graph::Owner::new();
        let signal = graph::Signal::new_in(&owner, 0_u8);
        let remote = signal.remote(&host.handle());
        drop(owner);
        assert_eq!(graph::live_node_count(), before, "only a key travels");
        assert_eq!(remote.set(1), Ok(()));
        let _report = host.drain();
        assert!(remote.is_closed());
    }
}

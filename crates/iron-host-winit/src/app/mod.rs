//! # Native Winit + WGPU Graphical Window Executor
//!
//! Creates the system window via winit 0.30 and initializes the wgpu graphics pipeline,
//! integrating the reactive MD3 widget tree, the Swash typography engine and the layout engine.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::collections::HashMap;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::log::{log_info, log_warn};
use iron_engine_core::core::conductor::{
    CancellationToken, DrainBudget, MainConductor, MainContext, MainHandle, Priority, Reply,
    TaskScope,
};
use iron_engine_core::core::coords::{LogicalPoint, PhysicalPoint};
use iron_engine_core::core::diagnostics::{InputClass, UiDiagnostics};
use iron_engine_core::core::host_window::HostWindowId;
use iron_engine_core::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    render_widget_tree, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_gpu_wgpu::instance::GpuPrimitiveInstance;

mod acquire_gate;
mod automation;
mod conductor;
mod cursor;
mod failure_screen;
mod feedback;
mod file_drop;
mod frame_capture;
mod gpu;
mod handler;
mod headless;
mod host_errors;
pub use host_errors::{PanelDockingError, WindowIconError};
mod idle;
mod input;
#[cfg(feature = "inspector")]
mod inspector;
mod lifecycle_sync;
mod pipeline_cache;
pub use pipeline_cache::GpuCacheStorage;
mod saved_state;
pub use saved_state::{KeyValueStateStore, SAVED_STATE_KEY};
mod open_url;
pub use open_url::IncomingUrlStats;
pub use page_host::SystemBackKey;
mod pointer_hint;
mod popup_windows;
#[cfg(feature = "inspector")]
pub use inspector::{InspectorOverlay, InspectorPanel};
pub use pointer_hint::set_pointer_hint;
pub use scene::FlatDamageTally;
mod frame_turns;
#[cfg(not(target_arch = "wasm32"))]
mod motion_csv;
mod native_drag;
mod native_menu;
mod observe;
pub use observe::note_action_handled;
mod page_host;
mod pre_acquire;
// Without wgpu its side of the dispatch stays, over types with no value.
mod light_motion;
#[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
mod renderer;
mod scene;
mod secondary;
mod semantics_reuse;
mod settle_check;
mod shared_drag;
mod shared_gpu;
mod system_preferences;
mod telemetry;
mod touch_pan;
mod unhandled_key;
mod visibility;
mod window_chrome;
mod window_frame;
mod window_input;
mod window_material;

pub use gpu::GraphicsApi;
use gpu::*;
pub use headless::{is_headless, HEADLESS_VARIABLE};
use input::*;
use renderer::{
    DeviceOptions, DeviceRequest, DeviceSeed, FrameScene, OpenedDevice, Readback, RenderDevice,
    SurfaceRequest, WindowFrame, WindowSurface,
};
use scene::*;

pub use automation::{InputRecorder, UserInput, UserTouch};
pub use conductor::{host_job, post_cursor_move, MainCloseOutcome, TimerArm};
pub use failure_screen::GpuFailureObserver;
pub use file_drop::FileDragStep;
pub use frame_capture::{
    FrameCaptureError, FrameImage, PresentedFrameReadError, PresentedFrameReader,
};
pub use secondary::SpawnWindowError;
pub use shared_gpu::UiMemoryReport;
pub use system_preferences::{text_scale_percent, ui_preferences_from_system};

#[cfg(test)]
#[path = "tests/file_drop.rs"]
mod file_drop_tests;

#[cfg(test)]
#[path = "tests/native_drag.rs"]
mod native_drag_tests;

#[cfg(test)]
#[path = "tests/shared_drag.rs"]
mod shared_drag_tests;

#[cfg(test)]
#[path = "tests/gpu_admission.rs"]
mod gpu_admission_tests;

#[cfg(test)]
#[path = "tests/recovery_host.rs"]
mod recovery_host_tests;

#[cfg(test)]
#[path = "tests/failure_screen_host.rs"]
mod failure_screen_host_tests;

#[cfg(test)]
#[path = "tests/r815.rs"]
mod r815_tests;

#[cfg(all(test, feature = "inspector"))]
#[path = "tests/inspector.rs"]
mod inspector_tests;
#[cfg(test)]
#[path = "tests/observe.rs"]
mod observe_tests;

#[cfg(test)]
#[path = "tests/window_frame.rs"]
mod window_frame_tests;

#[cfg(test)]
#[path = "tests/automation.rs"]
mod automation_tests;
#[cfg(test)]
#[path = "tests/pointer_hint_host.rs"]
mod pointer_hint_host_tests;
#[cfg(test)]
#[path = "tests/sheet_audit.rs"]
mod sheet_audit_tests;
#[cfg(test)]
#[path = "tests/touch_host.rs"]
mod touch_host_tests;
#[cfg(test)]
#[path = "tests/touch_sheet_focus.rs"]
mod touch_sheet_focus_tests;

#[cfg(test)]
#[path = "tests/lifecycle_sync.rs"]
mod lifecycle_sync_tests;
#[cfg(test)]
#[path = "tests/paced_frame.rs"]
mod paced_frame_tests;
#[cfg(test)]
#[path = "tests/request_layout.rs"]
mod request_layout_tests;
#[cfg(test)]
#[path = "tests/system_redraw.rs"]
mod system_redraw_tests;
#[cfg(test)]
#[path = "tests/timers_host.rs"]
mod timers_host_tests;

/// winit id to the windowing-library-neutral id used by `iron-engine-core`.
fn host_id(id: WindowId) -> HostWindowId {
    HostWindowId(u64::from(id))
}
/// Inverse of [`host_id`].
fn native_id(id: HostWindowId) -> WindowId {
    WindowId::from(id.0)
}

/// Interaction manager configured with the OS pointer settings when the
/// platform exposes them (double-click time, drag and double-click slop).
/// Spatial navigation starts on where the platform reports a
/// television, off elsewhere (`WinitApp::with_spatial_navigation`).
fn system_interaction_manager() -> InteractionManager {
    let platform = crate::platform::shared();
    let television = platform.preferences.is_television().unwrap_or(false);
    let mut manager = match platform.window.pointer_metrics() {
        Ok(m) => InteractionManager::new().with_pointer_metrics(
            m.double_click,
            m.drag_threshold_dp,
            m.double_click_slop_dp,
        ),
        Err(_) => InteractionManager::new(),
    };
    manager.set_focus_ring_motion(true);
    manager.with_spatial_navigation(television)
}

/// GPU initialization in flight on an `iron_engine_runtime::conductor::spawn_blocking`
/// worker. The answer arrives through `reply`; the worker wakes the host's
/// `MainHandle` when it is ready. Dropping this cancels the scope, so a
/// suspended or discarded generation stops between adapter and device.
#[derive(Debug)]
struct GpuInitialization {
    generation: u64,
    reply: Reply<Result<OpenedDevice, String>>,
    _scope: TaskScope,
}

/// Content retained after an unmanaged window is unexpectedly destroyed.
/// Taking this value transfers ownership for remounting or explicit disposal.
#[derive(Debug)]
pub struct NativeWindowRecovery {
    /// Title of the window when its content was retained.
    pub title: String,
    /// Docking panel the content belonged to, if any.
    pub panel_id: Option<iron_engine_core::docking::PanelId>,
    /// Widget tree retained for remounting.
    pub widget: Box<dyn Widget>,
}

/// Secondary native window attached to the WGPU graphics system (Multi-Window & Undocking).
pub struct SecondaryNativeWindow {
    ime_area: Option<Option<super::web_bridge::ImeState>>,
    docking_handle: Option<WidgetId>,
    #[cfg(native_adapter)]
    native_accessibility: Option<crate::native_accessibility::NativeAccessibility>,
    /// Lifecycle state of this window.
    pub lifecycle: super::lifecycle::NativeWindowLifecycle,
    /// Docking origin of a panel window, if it was spawned from a panel.
    pub origin: Option<iron_components::docking::NativePanelOrigin>,
    /// Optional diagnostics collector for this window.
    pub diagnostics: Option<UiDiagnostics>,
    /// Window id assigned by winit.
    pub id: WindowId,
    /// Native window handle.
    pub window: Arc<Window>,
    /// What the window keeps at the GPU.
    surface: WindowSurface,
    backdrop: window_material::WindowBackdrop,
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// Display scale factor (DPI).
    pub scale_factor: f32,
    /// Root widget of the window's UI tree.
    pub root_widget: Box<dyn Widget>,
    /// Window title.
    pub title: String,
    /// Pointer, focus and keyboard interaction state.
    pub interaction_manager: InteractionManager,
    /// Layout engine for this window's tree.
    pub layout_engine: LayoutEngine,
    /// Last cursor position in logical pixels.
    pub last_cursor_logical: LogicalPoint,
    /// Hit-test boxes from the last layout.
    pub hit_boxes: Vec<WidgetHitBox>,
    /// Layout rectangles by widget id.
    pub box_map: LayoutBoxes,
    /// Docking panel shown in this window, if any.
    pub panel_id: Option<iron_engine_core::docking::PanelId>,
    /// Reusable buffer of GPU primitive instances.
    pub instances_buf: Vec<GpuPrimitiveInstance>,
    /// Reusable buffer of text draw commands.
    pub text_commands_buf: Vec<iron_engine_core::core::widget::TextDrawCommand>,
    /// Reusable buffer of overlay GPU primitive instances.
    pub overlay_instances_buf: Vec<GpuPrimitiveInstance>,
    /// Reusable buffer of overlay text draw commands.
    pub overlay_text_buf: Vec<iron_engine_core::core::widget::TextDrawCommand>,
    gpu_memory: iron_gpu_wgpu::GpuMemoryTracker,
    gpu_governor: iron_gpu_wgpu::GpuFrameGovernor,
    touch_router: super::TouchGestureRouter,
    scene_commands: Vec<iron_gpu_wgpu::PaintCommand>,
    scene_overlays: Vec<iron_gpu_wgpu::PaintCommand>,
    /// This window's frames copied through the GPU on request, as
    /// the main window's are (`request_secondary_capture`).
    capture: frame_capture::FrameCapture,
    /// Size of the last frame drawn on the surface, in pixels (a
    /// minimized window is 0 by 0; its offscreen frame keeps this size).
    drawn_size: [u32; 2],
    /// Lengths the last composition left (see `window_frame`).
    scene_split: window_frame::SceneSplit,
    /// Whether Control is held.
    pub ctrl_pressed: bool,
    /// Whether Shift is held.
    pub shift_pressed: bool,
    /// Whether Alt is held.
    pub alt_pressed: bool,
    /// Whether the Super (Windows) key is held.
    pub super_pressed: bool,
    /// Stable notifier targeting this window only.
    wake: Option<WakeNotifier>,
    wake_bound: bool,
    tree_signature: u64,
    refresh: Option<Option<u32>>,
    pending_dt: f32,
    ordered_all_scenes: bool,
    /// Precision of the ordered executor's intermediates.
    intermediate_precision: iron_gpu_wgpu::IntermediatePrecision,
    /// When the window was first seen hidden with its swapchain still held.
    hidden_since: Option<crate::HostInstant>,
    /// Something may have started an animation in this tree; the next
    /// host step ticks it. Cleared when `tick` reports no animation left.
    tick_pending: bool,
    /// Active ticks in a row of this tree (see `WinitApp::main_streak`).
    active_streak: u32,
    /// Retained paint of this window and the stats already reported.
    paint_cache: iron_engine_core::core::paint_cache::PaintCache,
    paint_reported: iron_engine_core::core::paint_cache::PaintStats,
    /// The cursor last set on this window (`None`: not known).
    applied_cursor: Option<winit::window::CursorIcon>,
    /// Whether the semantic tree published last is still the tree.
    #[cfg(native_adapter)]
    semantics: semantics_reuse::SemanticsReuse,
    /// Backoff of this window's image acquisition (the main
    /// window's rule).
    acquire_gate: acquire_gate::AcquireGate,
}

/// High-level alias for WinitApp in the public application API.
pub type App = WinitApp;

#[derive(Debug)]
struct ActiveNativeDrag {
    source: WindowId,
    gesture: iron_components::docking::NativeDockGesture,
    screen: [f64; 2],
    /// The payload of the drag session the host drives for the window,
    /// published once the gesture became a drag (`published`).
    drag: iron_components::docking::DockPanelDrag,
    published: bool,
}

#[derive(Debug)]
/// Failure to spawn a native window, returning the widget and the error.
pub struct NativeSpawnFailure {
    /// The widget that was not mounted, if it can be returned.
    pub widget: Option<Box<dyn Widget>>,
    /// Why the spawn failed.
    pub error: Box<dyn std::error::Error>,
}

/// The app's "rebuild your screen" hook for stress tests.
type StressRebuild = Box<dyn FnMut(&mut WinitApp)>;
/// Observer of the app lifecycle (see `WinitApp::with_lifecycle_observer`).
pub type LifecycleObserver = Box<dyn FnMut(iron_engine_runtime::guardian::AppPhase)>;

/// A one-shot change to the main window's attributes.
pub type WindowAttributesHook =
    Box<dyn FnOnce(winit::window::WindowAttributes) -> winit::window::WindowAttributes>;

/// Winit application host: owns the windows, GPU state and the UI loop.
pub struct WinitApp {
    /// A last word on the main window's attributes before it is
    /// created (the web host hands winit the page's own `<canvas>` here).
    window_attributes_hook: Option<WindowAttributesHook>,
    native_drag: Option<ActiveNativeDrag>,
    /// Files of the operating system over a window: the drag session the
    /// host drives for them.
    file_drag: Option<file_drop::FileDrag>,
    #[cfg(native_adapter)]
    native_accessibility: Option<crate::native_accessibility::NativeAccessibility>,
    lifecycle: super::lifecycle::NativeWindowLifecycle,
    recoverable_native_panels: Vec<iron_components::docking::NativePanelTransfer>,
    recoverable_native_windows: Vec<NativeWindowRecovery>,
    diagnostics: Option<UiDiagnostics>,
    /// Run telemetry (etapa 11); `None` costs one test per event.
    telemetry: Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
    observe: observe::ObserveState,
    observe_hud: Option<observe::HudSlot>,
    /// `IRON_MOTION_CSV`: trace of the animation motion.
    #[cfg(not(target_arch = "wasm32"))]
    motion_csv: Option<motion_csv::MotionCsv>,
    /// Hovered and focused widgets last reported to the telemetry.
    telemetry_hover: Option<WidgetId>,
    telemetry_focus: Option<WidgetId>,
    window: Option<Arc<Window>>,
    gpu_recovery: super::GpuRecovery,
    /// Generation being initialized on a worker; dropping it cancels the
    /// worker between steps.
    gpu_initializing: Option<GpuInitialization>,
    os_memory_policy: Option<iron_gpu_wgpu::OsMemoryBudgetPolicy>,
    /// Set by `with_os_memory_policy` / `with_gpu_frame_policy`: the application
    /// chose the value, so the adapter-derived `GpuProfile` must not override it.
    os_memory_policy_explicit: bool,
    gpu_frame_policy_explicit: bool,
    /// `with_gpu_memory_hints`; `MemoryUsage` by default.
    #[cfg(feature = "wgpu")]
    gpu_memory_hints: wgpu::MemoryHints,
    /// `with_gpu_binding_limit`.
    gpu_binding_limit: u32,
    /// `with_graphics_api`; `None` lets the host choose.
    graphics_api: Option<GraphicsApi>,
    /// What the app declared it uses that not every backend offers.
    graphics_needs: GraphicsNeeds,
    /// The warning about a missing wgpu device was given.
    #[cfg(feature = "wgpu")]
    warned_no_wgpu: std::cell::Cell<bool>,
    /// `with_gpu_released_when_hidden`.
    release_hidden_gpu: bool,
    /// The GPU was given back with every window hidden; cleared when the
    /// next device is ready.
    gpu_resting: bool,
    gpu_profile: Option<iron_platform::GpuProfile>,
    follow_system_accessibility: bool,
    follow_system_color_scheme: bool,
    preferences_dirty: Arc<std::sync::atomic::AtomicBool>,
    low_memory: idle::LowMemory,
    /// Idle hook (`with_on_idle`, `with_on_wake`).
    idle_hook: idle::IdleHook,
    /// PCI ids of the adapter in use, for `memory_report`.
    gpu_adapter: Option<crate::platform::GpuAdapterId>,
    /// How many pipelines the cache of this device held when it was last
    /// saved (`None`: not saved yet); it is saved again when more exist.
    pipeline_cache_saved: Option<u64>,
    /// Checksum of the cache last handed to storage, so a save that would
    /// write the same bytes (the window hid, nothing new) is skipped.
    pipeline_cache_written: Option<u64>,
    /// The renderers created on first use that were last noted for the next
    /// run (`None`: not looked at yet).
    renderers_noted: Option<u32>,
    /// Where the app's saved state is kept.
    saved_state: saved_state::SavedStateSetup,
    /// Incoming URLs (schemes, single instance, handler).
    url_intake: open_url::UrlIntake,
    /// A window event may have moved the system areas; reread them
    /// once the loop iteration is over (the new scale is applied by then).
    safe_area_stale: bool,
    /// Failed reads of the system areas retried so far.
    safe_area_retries: u8,
    /// Theme darkness the system bars were last colored for.
    system_bars_over: Option<bool>,
    /// Since when the keyboard height is watched (it slides in and out
    /// after the text input opens or closes, without resizing the window),
    /// when it was last read, and whether the text input was open at the
    /// last look.
    keyboard_watch: Option<crate::HostInstant>,
    keyboard_read: Option<crate::HostInstant>,
    keyboard_ime_open: bool,
    /// The platform reported a keyboard height at least once.
    keyboard_reported: bool,
    preferences_listener: Option<Box<dyn crate::platform::PreferencesSubscription>>,
    /// Last installed generation of menus and activations coming from the system.
    native_menu_generation: u64,
    native_menu_actions: native_menu::NativeMenuActions,
    title: String,
    /// Start maximized, minimum inner size (logical) and fullscreen state of the main window.
    start_maximized: bool,
    min_size: Option<(u32, u32)>,
    fullscreen: bool,
    /// The app draws the main window's title bar (`with_custom_title_bar`).
    custom_title_bar: bool,
    /// The cursor last set on the main window (`None`: not known).
    applied_cursor: Option<winit::window::CursorIcon>,
    /// Position of the last system `CursorMoved` (physical), to drop
    /// the repeat Windows sends when the cursor shape changes.
    last_os_cursor: Option<PhysicalPoint>,
    /// An automated press (MCP `click`, `pointer`) holds the
    /// pointer until its release (see [`WinitApp::hold_pointer_for_automation`]).
    automation_hold: bool,
    /// State of the custom title bar kept by the host (resize edge
    /// under the pointer, snap layouts hover).
    title_bar: window_chrome::TitleBarHost,
    /// EDR surface requested by the app (see `with_extended_dynamic_range`).
    extended_dynamic_range: bool,
    /// Material asked for the app's windows (see `with_window_material`), and
    /// what the main one got.
    window_material: crate::platform::WindowMaterial,
    /// The light of glass that follows the device (see `with_light_from_motion`).
    light_motion: light_motion::LightMotion,
    backdrop: window_material::WindowBackdrop,
    /// The `AndroidApp` handed to `android_main`; the event loop cannot be
    /// built on Android without it.
    #[cfg(target_os = "android")]
    android_app: Option<winit::platform::android::activity::AndroidApp>,
    /// Hot reload: main window position and size restored from the dev
    /// snapshot (`x, y, width, height`, physical pixels), used once.
    dev_geometry: Option<[i32; 4]>,
    /// Asked when the user closes the main window; `Cancel` keeps it open.
    close_handler: Option<CloseHandler>,
    /// Called with each window-wide file drop batch.
    file_drop_handler: Option<FileDropHandler>,
    /// Called with key presses the tree let through.
    unhandled_key_handler: Option<UnhandledKeyHandler>,
    /// Called when the GPU is (re)created.
    #[cfg(feature = "wgpu")]
    gpu_ready_handler: Option<GpuReadyHandler>,
    renderer_ready_handler: Option<RendererReadyHandler>,
    /// Called before the UI encodes each main-window frame.
    #[cfg(feature = "wgpu")]
    gpu_frame_handler: Option<GpuFrameHandler>,
    /// Files of the drop gesture in progress (any window).
    file_drop_batcher: iron_engine_core::core::file_drop::FileDropBatcher,
    /// Extensions the `on_file_drop` handler takes (the rest is `rejected`).
    file_drop_filter: iron_engine_core::core::file_drop::ExtensionFilter,
    /// Icon of every native window (taskbar, Alt+Tab, title bar).
    window_icon: Option<winit::window::Icon>,
    width: u32,
    height: u32,
    scale_factor: f32,
    /// What the main window keeps at the GPU.
    surface: WindowSurface,
    /// Backoff of the main window's image acquisition.
    acquire_gate: acquire_gate::AcquireGate,
    /// The device every window draws with, once it is open.
    gpu: Option<RenderDevice>,
    /// Secondary native windows, by window id.
    pub secondary_windows: HashMap<WindowId, SecondaryNativeWindow>,
    /// Popup windows by their core id (each is also a secondary window).
    popup_windows: HashMap<iron_engine_core::core::popup_window::PopupWindowId, WindowId>,
    /// Windows asked for through `MainContext::open_window`.
    window_open_requests: Vec<iron_engine_core::core::conductor::WindowRequest>,
    /// The popup window that has keyboard focus, if any.
    popup_focused: Option<WindowId>,
    /// The main window lost focus; decide at the next frame whether
    /// a popup window took it (else every popup is dismissed).
    popup_dismiss_pending: bool,
    theme_manager: ThemeManager,
    /// Turns a change of the theme colors into a passage.
    theme_fade: md3_design::ThemeFade,
    layout_engine: LayoutEngine,
    interaction_manager: InteractionManager,
    root_widget: Option<Box<dyn Widget>>,
    root_node: Option<NodeId>,
    last_cursor_logical: LogicalPoint,
    #[cfg(feature = "inspector")]
    inspector: inspector::InspectorState,
    instances: Vec<GpuPrimitiveInstance>,
    text_commands: Vec<TextDrawCommand>,
    overlay_instances: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    gpu_memory: iron_gpu_wgpu::GpuMemoryTracker,
    gpu_governor: iron_gpu_wgpu::GpuFrameGovernor,
    touch_router: super::TouchGestureRouter,
    /// The contact that may turn into a scroll pan (main window only).
    touch_pan: Option<touch_pan::TouchPan>,
    /// Receives the user's own input while a session is recorded.
    input_recorder: Option<automation::InputRecorder>,
    /// Animation time a test advanced by hand while the clock is
    /// frozen, not played yet.
    virtual_animation: std::time::Duration,
    /// Copies of presented frames for test drivers.
    frame_capture: frame_capture::FrameCapture,
    /// The app's "rebuild your screen" for stress tests, and whether it
    /// runs every frame now.
    stress_rebuild: Option<StressRebuild>,
    stress_rebuild_on: bool,
    /// The settled-frame check (see `settle_check`): whether it is
    /// on, and the frame waiting for its redraw from scratch with the marks
    /// counter at that moment.
    settle_check_on: bool,
    settle_check: Option<(settle_check::FrameSnapshot, u64)>,
    /// The frame before this one left the window at rest.
    settle_was_rest: bool,
    /// Frames the paint cache had skipped at the last check.
    settle_skipped: u64,
    /// Whether the semantic tree published last is still the tree.
    semantics: semantics_reuse::SemanticsReuse,
    /// Device pixels per dp forced by a test (`None`: the system's).
    scale_override: Option<f32>,
    /// Accessibility preferences forced by a test, kept over the
    /// system's when they are read again.
    test_preferences: Option<iron_engine_core::core::theme::SystemUiPreferences>,
    /// Callbacks of the page host: IME focus and semantic tree.
    page_bridge: super::web_bridge::PageBridge,
    /// Told when the app comes to the foreground, goes to the
    /// background or is suspended (see `with_lifecycle_observer`).
    lifecycle_observer: Option<LifecycleObserver>,
    /// Last phase the observer heard (it is told changes only).
    lifecycle_phase: Option<iron_engine_runtime::guardian::AppPhase>,
    scene_commands: Vec<iron_gpu_wgpu::PaintCommand>,
    scene_overlays: Vec<iron_gpu_wgpu::PaintCommand>,
    /// Lengths of `scene_commands` and `scene_overlays` as the paint
    /// traversal left them, before the frame was composed (see
    /// `window_frame::restore_traversal_scene`).
    scene_split: window_frame::SceneSplit,
    hit_boxes: Vec<WidgetHitBox>,
    box_map: LayoutBoxes,
    last_frame_instant: crate::HostInstant,
    /// When the last scene of the main window was built.
    last_scene_instant: crate::HostInstant,
    /// A frame on the display's clock was asked for
    /// (`request_paced_frame`) and no scene answered it yet.
    paced_frame: bool,
    ctrl_pressed: bool,
    shift_pressed: bool,
    alt_pressed: bool,
    super_pressed: bool,
    enable_f2_theme_toggle: bool,
    /// A system Back that nothing in the app takes goes to the
    /// platform (Android) instead of on to the widgets as a key press.
    platform_back: bool,
    /// The last Back press went to the platform, so its release
    /// goes there too (Android acts on the release).
    back_press_to_platform: bool,
    was_animating: bool,
    /// Last accessibility tree published to the platform.
    pub accessibility_tree: Option<iron_engine_core::core::accessibility::AccessibilityTree>,
    /// Last `announce()` message, published as a hidden Status node.
    pub announcer: iron_engine_core::core::accessibility::Announcer,
    /// The last feedback requests handled and what became of each.
    feedback_log: iron_engine_core::core::feedback::FeedbackLog,
    /// UI-thread mailbox. Shared so a drain can lend `self` to jobs.
    conductor: std::rc::Rc<MainConductor>,
    main_handle: MainHandle,
    /// Arms the page's single timeout for the next UI timer (web host);
    /// without it, the timer deadline joins `ControlFlow::WaitUntil`.
    timer_arm: Option<TimerArm>,
    /// Told once when the GPU cannot be recovered (the web host shows a page notice).
    gpu_failure_observer: Option<failure_screen::GpuFailureObserver>,
    /// Earliest UI timer deadline (conductor clock) from the last drain's
    /// `DrainReport::next_deadline`; valid while
    /// `MainConductor::timers_changed_since_drain` is false.
    drained_timer_deadline: Option<std::time::Duration>,
    /// Collected while draining; one redraw per window when the drain ends.
    drain_redraw_all: bool,
    drain_rebind: bool,
    drain_targets: Vec<Option<WindowId>>,
    /// Wakes whose job could not be posted (mailbox full): redraw owed to these
    /// trees, applied at the end of the next drain.
    wake_owed: Arc<std::sync::Mutex<Vec<Option<WindowId>>>>,
    /// Maximum number of tasks run per loop cycle.
    pub max_tasks_per_cycle: usize,
    /// Main jobs that declared themselves test instrumentation
    /// ([`WinitApp::note_instrumentation_job`]).
    pub(crate) instrumentation_jobs: u64,
    /// Main jobs that declared they changed nothing
    /// ([`WinitApp::note_inert_job`]).
    pub(crate) inert_jobs: u64,
    /// Whether a redraw is requested for the next frame.
    pub redraw_invalidated: bool,
    /// The last host step asked for the settle frame of an ended animation.
    settle_requested: bool,
    /// Active ticks in a row of the main tree: two or more are an animation.
    main_streak: u32,
    /// The window whose frame is being built: what a tick changes in it shows
    /// in that frame, so it is not asked for another.
    painting: Option<WindowId>,
    /// A loop of the system runs (a window being moved, an open menu), as of
    /// the last turn of the event loop.
    modal_loop: bool,
    /// Consecutive host steps in which something animated.
    active_streak: u32,
    /// Size, scale and theme of the main window's last presented frame; a
    /// system-only redraw with the same key is skipped (etapa 12).
    main_presented: Option<scene::PresentedKey>,
    /// The error screen drawn without the GPU when it cannot be
    /// recovered.
    failure_screen: failure_screen::FailureScreen,
    exit_requested: bool,
    ime_area: Option<Option<super::web_bridge::ImeState>>,
    /// Main window id, known once created; GPU admission client.
    main_window_id: Option<WindowId>,
    /// Stable wake notifier for the main tree, bound at mount.
    main_wake: Option<WakeNotifier>,
    main_wake_bound: bool,
    /// Widget-id signature of the last main layout; a change rebinds wakes.
    main_tree_signature: u64,
    /// Cached monitor refresh in millihertz; None = query again.
    main_refresh: Option<Option<u32>>,
    /// Animation time not yet ticked while the window awaited a GPU frame.
    main_pending_dt: f32,
    /// Every animating window is waiting on the GPU governor.
    animation_deferred: bool,
    /// What asked for more frames in the last step, once somebody asked
    /// ([`WinitApp::animating_by`]).
    animation_holders: Option<Vec<&'static str>>,
    /// Emit every scene through the retained ordered executor.
    ordered_all_scenes: bool,
    /// Precision of the ordered executor's intermediates.
    intermediate_precision: iron_gpu_wgpu::IntermediatePrecision,
    /// When the window was first seen hidden with its swapchain still held.
    hidden_since: Option<crate::HostInstant>,
    /// How the main window's frames were drawn, counted.
    flat_damage_tally: scene::FlatDamageTally,
    /// Reactive tiled-damage switch and frame counters.
    render_diagnostics: Option<crate::render_diagnostics::RenderDiagnostics>,
    /// Reduced-motion value and behavior last pushed to the trees.
    motion_applied: Option<(bool, md3_design::motion::ReducedMotion)>,
    /// The main tree may need a `tick` (see `SecondaryNativeWindow::tick_pending`).
    main_tick_pending: bool,
    /// Retained paint of the main window and the stats already reported.
    paint_cache: iron_engine_core::core::paint_cache::PaintCache,
    paint_reported: iron_engine_core::core::paint_cache::PaintStats,
    /// Redraw requests issued by task draining: (all windows, target).
    #[cfg(test)]
    redraw_log: Vec<(bool, Option<WindowId>)>,
}
type WakeNotifier = Arc<dyn Fn() + Send + Sync>;

impl std::fmt::Debug for WinitApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WinitApp")
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("has_root_widget", &self.root_widget.is_some())
            .field("secondary_windows_count", &self.secondary_windows.len())
            .finish()
    }
}

impl WinitApp {
    /// Attaches a diagnostics collector.
    pub fn with_diagnostics(mut self, diagnostics: UiDiagnostics) -> Self {
        if !self.gpu_memory.snapshot().tracking_enabled {
            self.gpu_memory = iron_gpu_wgpu::GpuMemoryTracker::new();
        }
        self.diagnostics = Some(diagnostics.clone());
        for window in self.secondary_windows.values_mut() {
            window.diagnostics = Some(diagnostics.clone());
        }
        self
    }

    /// The diagnostics collector attached by [`with_diagnostics`](Self::with_diagnostics).
    pub fn ui_diagnostics(&self) -> Option<&UiDiagnostics> {
        self.diagnostics.as_ref()
    }

    /// Creates an app with the given window title and size.
    pub fn new(title: &'static str, width: u32, height: u32) -> Self {
        let _ = iron_engine_runtime::observe::set_clock(observe::clock_ms);
        iron_engine_core::text::install_font_file_reader(|path| {
            iron_platform_detect::map_system_font(path)
                .map(iron_engine_core::text::FontBytes::mapped)
        });
        let conductor = std::rc::Rc::new(MainConductor::new(
            iron_engine_core::core::conductor::MAIN_MAILBOX_CAPACITY,
        ));
        let main_handle = conductor.handle();
        iron_engine_core::core::conductor::install_current_main_handle(main_handle.clone());
        // Secondary native windows only where `open_window` takes them.
        iron_engine_core::core::host_window::set_native_windows_supported(!matches!(
            iron_platform_detect::detect_family(),
            crate::platform::OsFamily::Web
                | crate::platform::OsFamily::Android
                | crate::platform::OsFamily::Ios
        ));
        // Popups may leave the window on Windows (first platform).
        iron_engine_core::core::popup_window::set_os_popup_windows_available(
            crate::platform::shared().family == crate::platform::OsFamily::Windows,
        );
        Self {
            window_attributes_hook: None,
            native_drag: None,
            file_drag: None,
            #[cfg(native_adapter)]
            native_accessibility: None,
            telemetry: None,
            observe: observe::ObserveState::default(),
            observe_hud: None,
            #[cfg(not(target_arch = "wasm32"))]
            motion_csv: motion_csv::MotionCsv::from_env(),
            telemetry_hover: None,
            telemetry_focus: None,
            diagnostics: None,
            window: None,
            title: title.to_owned(),
            window_icon: None,
            start_maximized: false,
            min_size: None,
            fullscreen: false,
            custom_title_bar: false,
            applied_cursor: None,
            last_os_cursor: None,
            automation_hold: false,
            title_bar: Default::default(),
            extended_dynamic_range: false,
            window_material: Default::default(),
            light_motion: Default::default(),
            backdrop: Default::default(),
            #[cfg(target_os = "android")]
            android_app: None,
            dev_geometry: None,
            close_handler: None,
            file_drop_handler: None,
            unhandled_key_handler: None,
            #[cfg(feature = "wgpu")]
            gpu_ready_handler: None,
            renderer_ready_handler: None,
            #[cfg(feature = "wgpu")]
            gpu_frame_handler: None,
            file_drop_batcher: Default::default(),
            file_drop_filter: iron_engine_core::core::file_drop::ExtensionFilter::any(),
            width,
            height,
            scale_factor: 1.0,
            surface: WindowSurface::new(flat_damage_from_env()),
            gpu: None,
            secondary_windows: HashMap::new(),
            popup_windows: HashMap::new(),
            window_open_requests: Vec::new(),
            popup_focused: None,
            popup_dismiss_pending: false,
            recoverable_native_panels: Vec::new(),
            recoverable_native_windows: Vec::new(),
            lifecycle: super::lifecycle::NativeWindowLifecycle::new(width, height),
            theme_manager: ThemeManager::default(),
            theme_fade: md3_design::ThemeFade::new(),
            layout_engine: LayoutEngine::new(),
            interaction_manager: system_interaction_manager(),
            root_widget: None,
            root_node: None,
            last_cursor_logical: LogicalPoint::new(0.0, 0.0),
            #[cfg(feature = "inspector")]
            inspector: Default::default(),
            instances: Vec::with_capacity(512),
            text_commands: Vec::with_capacity(256),
            overlay_instances: Vec::with_capacity(128),
            overlay_text: Vec::with_capacity(128),
            gpu_memory: iron_gpu_wgpu::GpuMemoryTracker::new(),
            gpu_governor: iron_gpu_wgpu::GpuFrameGovernor::default(),
            touch_router: Default::default(),
            touch_pan: None,
            input_recorder: None,
            virtual_animation: std::time::Duration::ZERO,
            frame_capture: Default::default(),
            stress_rebuild: None,
            stress_rebuild_on: false,
            settle_check_on: false,
            settle_check: None,
            settle_was_rest: false,
            settle_skipped: 0,
            semantics: Default::default(),
            scale_override: None,
            test_preferences: None,
            page_bridge: Default::default(),
            lifecycle_observer: None,
            lifecycle_phase: None,
            gpu_recovery: super::GpuRecovery::default(),
            follow_system_accessibility: true,
            follow_system_color_scheme: false,
            preferences_dirty: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            low_memory: idle::LowMemory::default(),
            safe_area_stale: true,
            safe_area_retries: 0,
            system_bars_over: None,
            keyboard_watch: None,
            keyboard_read: None,
            keyboard_reported: false,
            keyboard_ime_open: false,
            idle_hook: Default::default(),
            gpu_adapter: None,
            pipeline_cache_saved: None,
            pipeline_cache_written: None,
            renderers_noted: None,
            saved_state: Default::default(),
            url_intake: Default::default(),
            preferences_listener: None,
            native_menu_generation: 0,
            native_menu_actions: Default::default(),
            gpu_initializing: None,
            os_memory_policy: crate::platform::shared()
                .memory
                .supports_gpu_budget()
                .then(iron_gpu_wgpu::OsMemoryBudgetPolicy::default),
            os_memory_policy_explicit: false,
            gpu_frame_policy_explicit: false,
            #[cfg(feature = "wgpu")]
            gpu_memory_hints: wgpu::MemoryHints::MemoryUsage,
            gpu_binding_limit: renderer::DEFAULT_BINDING_LIMIT,
            graphics_api: None,
            graphics_needs: GraphicsNeeds::default(),
            #[cfg(feature = "wgpu")]
            warned_no_wgpu: std::cell::Cell::new(false),
            release_hidden_gpu: false,
            gpu_resting: false,
            gpu_profile: None,
            scene_commands: Vec::new(),
            scene_overlays: Vec::new(),
            scene_split: Default::default(),
            hit_boxes: Vec::with_capacity(256),
            box_map: LayoutBoxes::with_capacity_and_hasher(256, Default::default()),
            last_frame_instant: crate::HostInstant::now(),
            last_scene_instant: crate::HostInstant::now(),
            paced_frame: false,
            ctrl_pressed: false,
            shift_pressed: false,
            alt_pressed: false,
            super_pressed: false,
            enable_f2_theme_toggle: false,
            platform_back: cfg!(target_os = "android"),
            back_press_to_platform: false,
            was_animating: false,
            accessibility_tree: None,
            announcer: Default::default(),
            feedback_log: iron_engine_core::core::feedback::FeedbackLog::new(),
            conductor,
            main_handle,
            timer_arm: None,
            gpu_failure_observer: None,
            drained_timer_deadline: None,
            drain_redraw_all: false,
            drain_rebind: false,
            drain_targets: Vec::new(),
            wake_owed: Arc::new(std::sync::Mutex::new(Vec::new())),
            max_tasks_per_cycle: 64,
            instrumentation_jobs: 0,
            inert_jobs: 0,
            redraw_invalidated: false,
            settle_requested: false,
            main_streak: 0,
            painting: None,
            modal_loop: false,
            active_streak: 0,
            main_presented: None,
            failure_screen: Default::default(),
            acquire_gate: Default::default(),
            exit_requested: false,
            ime_area: None,
            main_window_id: None,
            main_wake: None,
            main_wake_bound: false,
            main_tree_signature: 0,
            main_refresh: None,
            main_pending_dt: 0.0,
            animation_deferred: false,
            animation_holders: None,
            ordered_all_scenes: false,
            intermediate_precision: Default::default(),
            hidden_since: None,
            flat_damage_tally: scene::FlatDamageTally::default(),
            render_diagnostics: None,
            motion_applied: None,
            main_tick_pending: true,
            paint_cache: iron_engine_core::core::paint_cache::PaintCache::new(),
            paint_reported: Default::default(),
            #[cfg(test)]
            redraw_log: Vec::new(),
        }
    }

    /// Icon of the native windows (taskbar, Alt+Tab and title bar), from
    /// already decoded pixels: `rgba` holds `width * height` pixels of 4
    /// bytes each (red, green, blue, alpha), row by row. The library decodes no
    /// image format, so an application ships the raw pixels (for example with
    /// `include_bytes!`). Applies to windows created after the call; ignored
    /// in the browser, where the page's favicon is used.
    pub fn with_window_icon(
        mut self,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<Self, WindowIconError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return Err(WindowIconError::PixelCount {
                width,
                height,
                len: rgba.len(),
            });
        }
        let icon = winit::window::Icon::from_rgba(rgba, width, height)
            .map_err(WindowIconError::InvalidRgba)?;
        self.window_icon = Some(icon);
        Ok(self)
    }

    /// Whether a window icon was configured.
    pub fn has_window_icon(&self) -> bool {
        self.window_icon.is_some()
    }

    /// Enables or disables the F2 shortcut that toggles the theme.
    pub fn with_f2_theme_toggle(mut self, enabled: bool) -> Self {
        self.enable_f2_theme_toggle = enabled;
        self
    }

    /// Adjusts the main window's attributes right before winit
    /// creates it (after the host's own choices). The browser host uses it
    /// to draw on the page's own `<canvas>` (`WindowAttributesExtWebSys::
    /// with_canvas`) instead of appending one to the body.
    pub fn with_window_attributes(mut self, hook: WindowAttributesHook) -> Self {
        self.window_attributes_hook = Some(hook);
        self
    }

    /// Sets the root widget.
    pub fn with_root(mut self, root: impl Widget + 'static) -> Self {
        self.root_widget = Some(Box::new(root));
        self.main_wake_bound = false;
        self
    }

    /// Replaces the root widget.
    pub fn set_root(&mut self, root: impl Widget + 'static) {
        self.root_widget = Some(Box::new(root));
        self.main_wake_bound = false;
    }

    /// Returns the root widget, if set.
    pub fn root_widget(&self) -> Option<&dyn Widget> {
        self.root_widget.as_deref()
    }

    /// The caller may replace or restructure the tree: the wake notifier is
    /// bound again at the next host step.
    pub fn root_widget_mut(&mut self) -> Option<&mut Box<dyn Widget>> {
        self.main_wake_bound = false;
        self.root_widget.as_mut()
    }

    /// Returns the theme manager.
    pub fn theme_manager(&self) -> &ThemeManager {
        &self.theme_manager
    }

    /// Returns the theme manager for changes.
    pub fn theme_manager_mut(&mut self) -> &mut ThemeManager {
        &mut self.theme_manager
    }

    /// Device pixels per dp of the main window.
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Asks the system to give the main window's client area `width` x
    /// `height` dp. `false` without a window; platforms with a fixed window
    /// (phones, the browser) ignore the request.
    pub fn request_window_size(&mut self, width: f32, height: f32) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let _ = window.request_inner_size(winit::dpi::LogicalSize::new(width, height));
        request_redraw(window.as_ref(), &self.diagnostics);
        true
    }

    /// Set logical text scale/density for every viewport. Existing widget state is retained.
    /// Schedules one redraw per window; jobs reach it through `MainContext::set_ui_metrics`.
    pub fn set_ui_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) -> bool {
        if self.theme_manager.ui_metrics() == metrics {
            return false;
        }
        self.theme_manager.set_ui_metrics(metrics);
        self.redraw_invalidated = true;
        self.telemetry_theme();
        for window in self
            .window
            .iter()
            .chain(self.secondary_windows.values().map(|s| &s.window))
        {
            request_redraw(window, &self.diagnostics);
        }
        true
    }
    /// Sets the UI metrics.
    pub fn with_ui_metrics(mut self, metrics: iron_engine_core::core::metrics::UiMetrics) -> Self {
        self.theme_manager.set_ui_metrics(metrics);
        self
    }

    /// Hot reload: window geometry and theme from the dev snapshot.
    #[cfg_attr(
        not(all(debug_assertions, not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn apply_dev_host_entries(
        &mut self,
        window: Option<[i32; 4]>,
        theme: Option<(bool, Option<u32>)>,
    ) {
        self.dev_geometry = window;
        if let Some((dark, seed)) = theme {
            if let Some(seed) = seed {
                self.theme_manager
                    .set_seed_color(md3_design::color::Argb(seed));
            }
            self.theme_manager.set_dark_mode(dark);
        }
    }

    /// Prefers a floating-point surface with extended linear sRGB (EDR), when
    /// the GPU and the system offer it; otherwise the usual SDR surface stays.
    /// The UI keeps its look; what is brighter than white, such as a glow over
    /// a light surface, shows as extra brightness. Off by default: each pixel
    /// takes twice the memory.
    ///
    /// On Windows, Direct3D 11 follows the display the window is on, at the
    /// brightness the system gives to other apps. An app with `Rgba16Float`
    /// textures of its own (an HDR preview) also needs
    /// [`with_graphics_api`](Self::with_graphics_api)`(GraphicsApi::Wgpu)`;
    /// there, `gpu_context().surface_format` tells what applied.
    pub fn with_extended_dynamic_range(mut self, enabled: bool) -> Self {
        self.extended_dynamic_range = enabled;
        self
    }

    /// Sets the theme manager.
    pub fn with_theme(mut self, theme: ThemeManager) -> Self {
        self.theme_manager = theme;
        self
    }

    /// The `AndroidApp` received by `android_main` (native activity). Required
    /// before [`run`](Self::run) on Android; the window is the screen, so
    /// `with_maximized`, `with_min_size` and the window icon have no effect there.
    #[cfg(target_os = "android")]
    pub fn with_android_app(mut self, app: winit::platform::android::activity::AndroidApp) -> Self {
        // The platform reads the window areas from the current activity.
        iron_platform_android::set_android_app(app.clone());
        self.android_app = Some(app);
        self
    }

    /// Runs the app until the event loop exits. Same as [`try_run`](Self::try_run)
    /// with the error boxed (kept for compatibility).
    pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
        self.try_run().map_err(Into::into)
    }

    /// The event loop, every layout and every paint run on the thread that
    /// calls `run`. Windows gives the main thread 1 MB of stack unless the
    /// executable asks for more (Linux and macOS give 8 MB), and a debug
    /// build of a deep screen overflows it (the gallery did). Debug builds warn
    /// once when the UI thread has less than 8 MB, naming the build-script
    /// line that reserves it. Platforms that do not
    /// report the reserve stay silent.
    fn warn_small_ui_stack() {
        if !cfg!(debug_assertions) {
            return;
        }
        let Some(bytes) = crate::platform::shared().process.thread_stack_bytes() else {
            return;
        };
        if let Some(warning) = small_ui_stack_warning(bytes) {
            log_warn!("{warning}");
        }
    }

    /// Runs the app until the event loop exits, with a typed error.
    pub fn try_run(mut self) -> Result<(), crate::HostError> {
        // Text widgets reach the clipboard through the service
        // installed on the UI thread; keep one the application installed.
        if !iron_components::services::has_widget_clipboard() {
            iron_components::services::install_widget_clipboard(
                iron_components::services::ClipboardService::new(),
            );
        }
        Self::warn_small_ui_stack();
        // A later run with a URL hands it to the running instance
        // and exits before opening anything.
        if self.hand_off_to_running_instance() {
            return Ok(());
        }
        #[cfg(target_os = "android")]
        let event_loop = {
            use winit::platform::android::EventLoopBuilderExtAndroid;
            let android_app = self
                .android_app
                .take()
                .ok_or(crate::HostError::MissingAndroidApp)?;
            EventLoop::builder().with_android_app(android_app).build()?
        };
        #[cfg(not(target_os = "android"))]
        let event_loop = EventLoop::new()?;
        let proxy = event_loop.create_proxy();
        // Every wake-up source (jobs, widget signals, GPU completion,
        // governor, device loss, preferences) goes through the MainHandle,
        // which coalesces them: one user event per batch. The handler drains
        // the conductor with its budget.
        let wake = self.main_handle.clone();
        self.gpu_governor =
            iron_gpu_wgpu::GpuFrameGovernor::with_wakeup(self.gpu_governor.policy(), move || {
                wake.wake()
            })
            .map_err(crate::HostError::Gpu)?;
        iron_engine_core::core::conductor::install_current_main_handle(self.main_handle.clone());
        // The app's saved state, once, before the first frame (the
        // dev snapshot below is newer and wins in debug).
        self.open_saved_state();
        // Hot reload phase 1: restore the iron-dev snapshot (debug only).
        crate::dev::install(&mut self);
        self.conductor.set_wake_notifier(Arc::new(move || {
            let _ = proxy.send_event(());
        }));
        event_loop.set_control_flow(ControlFlow::Wait);
        self.start_gpu_initialization();
        // The browser owns the event loop: `run_app` would unwind with an
        // exception to escape it, so the app is handed over to `spawn_app`
        // and this call returns at once.
        #[cfg(target_arch = "wasm32")]
        {
            use winit::platform::web::EventLoopExtWebSys;
            event_loop.spawn_app(self);
            Ok(())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            event_loop.run_app(&mut self)?;
            // Dropping the app cancels the work it owned (screens, loads,
            // GPU start); what does not stop in time is named before the
            // process ends it.
            drop(self);
            report_unfinished_work();
            Ok(())
        }
    }
}

/// How long closing the app waits for cancelled jobs to return.
#[cfg(not(target_arch = "wasm32"))]
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Waits [`EXIT_WAIT`] for the jobs cancelled by the close and names the
/// ones that did not return: the end of the process cuts them wherever they
/// are (a file half written, a request half sent).
#[cfg(not(target_arch = "wasm32"))]
fn report_unfinished_work() {
    for job in iron_engine_runtime::conductor::wait_for_cancelled_jobs(EXIT_WAIT) {
        log_warn!(
            "[iron-engine-ui] closing: a {} job went on {:.0} ms after its cancel and is cut here: {} (check the token between steps)",
            job.kind.as_str(),
            job.cancelled_for.unwrap_or_default().as_secs_f64() * 1000.0,
            job.origin
        );
    }
}

/// The warning of [`WinitApp::warn_small_ui_stack`] for a UI thread with
/// `bytes` of stack; `None` from 8 MB up.
fn small_ui_stack_warning(bytes: u64) -> Option<String> {
    const WANTED: u64 = 8 * 1024 * 1024;
    (bytes < WANTED).then(|| {
        format!(
            "the UI thread has {} KB of stack: debug builds of deep screens overflow it. \
             Reserve 8 MB in the app's build.rs: \
             println!(\"cargo:rustc-link-arg-bins=/STACK:8388608\")",
            bytes / 1024
        )
    })
}

#[cfg(test)]
mod ui_stack_tests {
    use super::small_ui_stack_warning;

    #[test]
    fn a_small_stack_is_named_in_kb_and_eight_mb_is_silent() {
        let warning = small_ui_stack_warning(1024 * 1024);
        assert!(warning
            .as_deref()
            .is_some_and(|w| w.contains("1024 KB") && w.contains("/STACK:8388608")));
        assert!(small_ui_stack_warning(8 * 1024 * 1024).is_none());
        assert!(small_ui_stack_warning(16 * 1024 * 1024).is_none());
    }
}

/// Close handler of the main window; see [`WinitApp::with_on_close_requested`].
type CloseHandler =
    Box<dyn FnMut(&mut WinitApp) -> iron_engine_core::core::conductor::CloseDecision>;
/// Handler of [`WinitApp::with_on_file_drop`].
type FileDropHandler =
    Box<dyn FnMut(&mut WinitApp, iron_engine_core::core::file_drop::FileDropBatch)>;

#[cfg(test)]
#[path = "tests/window_control.rs"]
mod window_control_tests;

#[cfg(test)]
#[path = "tests/feedback_host.rs"]
mod feedback_host_tests;

#[cfg(test)]
#[path = "tests/text_input_host.rs"]
mod text_input_host_tests;

#[cfg(test)]
#[path = "tests/title_bar_host.rs"]
mod title_bar_host_tests;

#[cfg(test)]
#[path = "tests/modifiers_host.rs"]
mod modifiers_host_tests;

/// Handler of [`WinitApp::with_on_unhandled_key`].
type UnhandledKeyHandler =
    Box<dyn FnMut(&mut WinitApp, iron_engine_core::core::interaction::UnhandledKey) -> bool>;

/// Handler of [`WinitApp::with_on_renderer_ready`].
type RendererReadyHandler = Box<dyn FnMut(&mut WinitApp, GraphicsApi)>;
#[cfg(feature = "wgpu")]
/// Handler of [`WinitApp::with_on_gpu_ready`].
type GpuReadyHandler = Box<dyn FnMut(&mut WinitApp, &iron_gpu_wgpu::GpuContext)>;
#[cfg(feature = "wgpu")]
/// Handler of [`WinitApp::with_on_gpu_frame`].
type GpuFrameHandler = Box<dyn FnMut(&iron_gpu_wgpu::GpuContext)>;

#[cfg(test)]
#[path = "tests/unhandled_key.rs"]
mod unhandled_key_tests;

#[cfg(test)]
#[path = "tests/window_input.rs"]
mod window_input_tests;

#[cfg(test)]
#[path = "tests/navigation_buttons.rs"]
mod navigation_buttons_tests;

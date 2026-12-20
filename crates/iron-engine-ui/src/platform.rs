//! Platform contracts as seen by the engine: the traits of
//! `iron-platform`, the mock and the stubs, plus `detect()`/`shared()` from
//! `iron-platform-detect`, which pick the system implementation.

// Explicit list: the same names `iron_platform::*` exposed.
pub use iron_platform::{
    accept_incoming_url, allowed_extensions, browser_history, clipboard, clock_ticks_to_duration,
    cpu_ticks_from_proc_stat, dialogs, error, file_ref_resolver, file_refs, find_by_name, gpu,
    helper_mode, incoming_url, main_window, memory, menu, mock, normalize_file_filters,
    preferences, resident_bytes_from_proc_status, scripted_dialogs, services,
    set_file_ref_resolver, set_main_window, set_speech_recognizer, speech, storage, stubs, uri,
    url, validate_history_address, validate_leave_address, validate_url, window, ActivityState,
    AppActivity, BrowserHistory, Clipboard, ColorScheme, DataDirStorage, FileDialogRequest,
    FileRef, FileRefResolver, FileRefStatus, FileStorage, FileTypeFilter, GpuAdapterDescriptor,
    GpuAdapterId, GpuBackendKind, GpuBudget, GpuClass, GpuDeviceType, GpuMemoryMonitor, GpuProfile,
    GpuVendor, HistoryPop, HistorySubscription, InstanceChannel, InstanceId, InstanceRole,
    KeyValueStorage, MemoryBrowserHistory, MemoryBudgetError, MenuActionFn, MessageButtons,
    MessageLevel, MessageRequest, MessageResponse, NativeCheck, NativeDialogs, NativeMenu,
    NativeMenuBar, NativeMenuItem, NativeShortcut, NativeWindowHandle, NativeWindowQueries,
    OsFamily, OsMemoryBudget, OsMemoryBudgetPolicy, OsVideoMemorySample, PathResolver,
    PickCallback, PickRequest, PickTarget, PlatformError, PlatformResult, PlatformServices,
    PointerMetrics, PopListener, PreferencesSubscription, ProcessMetrics, SafeAreaInsets,
    ScreenOrientation, SpeechError, SpeechEvent, SpeechInbox, SpeechOptions, SpeechRecognizer,
    SpeechSink, StorageEdit, StorageProvider, SystemError, SystemPreferences,
    SystemPreferencesProvider, TitleBarDoubleClickAction, TitleBarHoverFn, TitleBarRegions,
    UnsupportedBrowserHistory, UrlOpener, UrlRejection, UrlSchemes, WakeFn, WakeRegistry,
    WindowCapabilities, WindowMaterial,
};
/// Tells the host that the system bars, the theme or the text scale may
/// have changed (Android and iOS tell native code nothing): it rereads the
/// system areas, the keyboard height and the preferences. Any thread. For an
/// insets listener use [`notify_insets_changed`].
pub use iron_platform_detect::notify_system_changed;
/// The session history of the page (the History API on the web;
/// unsupported elsewhere).
pub use iron_platform_detect::platform_browser_history;
pub use iron_platform_detect::{detect, detect_family, shared};
/// The automation mode of the native dialogs (answers queued by the MCP
/// server or a test are taken by the real dialogs). A startup mode: an app
/// that starts with automation on calls it first, before anything uses the
/// platform services ([`shared`]); later it answers
/// [`DialogAutomation::NeedsRestart`] and changes nothing.
pub use iron_platform_detect::{enable_dialog_automation, DialogAutomation};
/// Called from the app's own insets listener (Android:
/// `OnApplyWindowInsetsListener`, through JNI) when the bars or the soft
/// keyboard move. The host rereads them at once, and stops checking a
/// keyboard that is up every 250 ms (Back hides it without telling native
/// code). Any thread.
pub use iron_platform_detect::{has_insets_bridge, notify_insets_changed};
/// The dictation recognizer of the UI thread (the app's own, set with
/// [`set_speech_recognizer`], or the platform one) and the platform's.
pub use iron_platform_detect::{platform_speech_recognizer, with_speech_recognizer};

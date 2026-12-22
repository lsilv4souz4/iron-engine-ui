//! # iron-platform
//!
//! **Depends on:** no other workspace crate.
//!
//! Platform contracts of Iron Engine UI. This crate describes *what*
//! the engine needs from the system (preferences, memory budget,
//! clipboard, dialogs, opening URLs, storage, native window queries,
//! system menu bar, haptics and interface sounds, file references, speech
//! recognition, incoming URLs,
//! the single-instance channel and the browser's session history)
//! without saying *how* each system answers:
//!
//! * `iron-platform-windows` implements the traits with Win32/DXGI;
//! * `iron-platform-web` implements preferences, `localStorage`,
//!   clipboard and URL opening for the browser; the rest remains `Unsupported`;
//! * `iron-platform-macos`, `iron-platform-linux`, `iron-platform-android` and
//!   `iron-platform-ios` implement the contracts they have; the rest answers
//!   [`PlatformError::Unsupported`];
//! * [`stubs`] answers [`PlatformError::Unsupported`] on the systems without a
//!   crate of their own (except storage, which uses the user's data directory);
//! * [`mock`] offers an in-memory, deterministic platform for tests;
//! * `iron-platform-detect` chooses the implementation (`detect()`), the only point
//!   in the workspace with `cfg(target_os)` outside the per-platform crates.
//!
//! The crate depends on nothing (not `wgpu`, `winit`, `accesskit`) and does not
//! contain `cfg(target_os)`; a test (`tests/portable_boundary.rs`) guarantees this.
//! Most methods return `Result` and block until the system answers, such as
//! dialogs, storage and reading the preferences (on Linux that goes through
//! D-Bus and `gsettings`). Call them from `iron-engine-runtime` conductor workers
//! (`spawn_blocking`) when they may take long. Methods that return `bool` or
//! `Option` are not covered by this rule.

#![warn(missing_docs)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod browser_history;
pub mod clipboard;
pub mod dialogs;
pub mod error;
pub mod feedback;
pub mod file_refs;
pub mod gpu;
pub mod helper_mode;
pub mod incoming_url;
pub mod memory;
pub mod menu;
pub mod mock;
pub mod motion;
pub mod preferences;
pub mod process;
pub mod random;
pub mod scripted_dialogs;
pub mod services;
pub mod speech;
pub mod storage;
pub mod stubs;
pub mod text_input;
pub mod uri;
pub mod url;
pub mod window;

pub use browser_history::{
    validate_history_address, validate_leave_address, BrowserHistory, HistoryPop,
    HistorySubscription, MemoryBrowserHistory, PopListener, UnsupportedBrowserHistory,
};
pub use clipboard::Clipboard;
pub use dialogs::{
    allowed_extensions, normalize_file_filters, FileDialogRequest, FileTypeFilter, MessageButtons,
    MessageLevel, MessageRequest, MessageResponse, NativeDialogs, PickCallback, PickRequest,
    PickTarget,
};
pub use error::{PlatformError, PlatformResult, SystemError};
pub use feedback::{Feedback, FeedbackKind, UnsupportedFeedback};
pub use file_refs::{
    file_ref_resolver, find_by_name, set_file_ref_resolver, FileRef, FileRefResolver,
    FileRefStatus, PathResolver,
};
pub use gpu::{
    GpuAdapterDescriptor, GpuBackendKind, GpuBudget, GpuClass, GpuDeviceType, GpuProfile, GpuVendor,
};
pub use incoming_url::{
    accept_incoming_url, InstanceChannel, InstanceId, InstanceRole, UrlRejection, UrlSchemes,
};
pub use memory::{
    GpuAdapterId, GpuMemoryMonitor, MemoryBudgetError, OsMemoryBudget, OsMemoryBudgetPolicy,
    OsVideoMemorySample,
};
pub use menu::{
    MenuActionFn, NativeCheck, NativeMenu, NativeMenuBar, NativeMenuItem, NativeShortcut,
};
pub use motion::{Gravity, MotionReadings, MotionSensor, UnsupportedMotion};
pub use preferences::{
    ColorScheme, PreferencesSubscription, SystemPreferences, SystemPreferencesProvider, WakeFn,
    WakeRegistry,
};
pub use process::{core_from_proc_stat, CoreKind, CoreMap, GpuProcessUsage, ProcessSample};
pub use services::{OsFamily, PlatformServices};
pub use speech::{
    set_speech_recognizer, SpeechError, SpeechEvent, SpeechInbox, SpeechOptions, SpeechRecognizer,
    SpeechSink,
};
pub use storage::{DataDirStorage, FileStorage, KeyValueStorage, StorageEdit, StorageProvider};
pub use text_input::{
    TextAutofill, TextCapitalization, TextEnterKey, TextInputHints, TextKeyboard,
};
pub use url::{validate_url, UrlOpener};
pub use window::{
    clock_ticks_to_duration, cpu_ticks_from_proc_stat, main_window,
    resident_bytes_from_proc_status, set_main_window, ActivityState, AppActivity,
    NativeWindowHandle, NativeWindowQueries, PointerMetrics, ProcessMetrics, RefreshTiming,
    SafeAreaInsets, ScreenOrientation, ThreadStackReader, TitleBarDoubleClickAction,
    TitleBarHoverFn, TitleBarRegions, WindowCapabilities, WindowMaterial,
};

/// Compiles and runs the crate README's Rust blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

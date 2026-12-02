//! AppKit/Foundation via `objc2`: the only module of the crate with `unsafe`.
//!
//! Safety conventions of each `unsafe` block below:
//! * UI objects (panels, alerts, windows, screens) are only touched on the
//!   main thread, proven by `MainThreadMarker`; from another thread, the
//!   work goes to the main one through [`main_thread::run_on_main`].
//! * Objects received from AppKit calls and returns live for the duration of the
//!   call; the `objc2` wrappers handle the reference counts.
//! * Window handles come from the host (`RawWindowHandle::AppKit::ns_view`, the
//!   content NSView of a live window) and are retained before use.

pub(crate) mod live;
pub(crate) mod main_thread;
pub(crate) mod menu;
pub(crate) mod metrics;
pub(crate) mod panels;
pub(crate) mod pasteboard;
pub(crate) mod prefs;
pub(crate) mod window;
pub(crate) mod workspace;

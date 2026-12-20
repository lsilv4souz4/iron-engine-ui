//! UIKit, Core Motion and Foundation via `objc2`: the only module of the crate with `unsafe`.
//!
//! Safety conventions of each `unsafe` block below:
//! * Views and the application are only touched on the main thread, proven by
//!   `MainThreadMarker`; from another thread, the call returns an error instead of
//!   touching UIKit.
//! * The window handle comes from the host (`RawWindowHandle::UiKit::ui_view`, the
//!   `UIView` of a live winit window) and is only used during the call.
//! * UIKit return values live for the duration of the call; the `objc2` wrappers
//!   take care of the reference counts.

pub(crate) mod motion;
pub(crate) mod uikit;

//! Accessibility bridge to Android.
//!
//! Accessibility on Android. To the system, the whole app is a
//! `NativeActivity` with a single View: TalkBack reads nothing and the
//! UI tests (UI Automator, Espresso) find no button. The host already builds
//! the AccessKit tree for the desktop (`AccessibilityTree::to_accesskit`);
//! here it reaches Android through `accesskit_android`, injected into the activity's
//! View as an `AccessibilityDelegate` (the Java class comes in an embedded
//! `.dex`, with no Java or Kotlin code in the app).
//!
//! Usage mirrors the desktop's system adapter (`iron-host-winit`): create it with the
//! activation and action handlers and call
//! `AndroidAccessibility::update_if_active` on every new tree.
//!
//! **Known limitation:** the `NativeActivity` takes the input queue, so the
//! hover events of "explore by touch" go to the native code, not to
//! the View. Gesture navigation (swiping to the next item), focus reading
//! and UI tests work through the tree; explore by
//! touch is left for when the host forwards the hover
//! (`accesskit_android::Adapter::on_hover_event`).
//!
//! Outside Android the crate compiles empty (`AVAILABLE` = `false`).

/// `true` only on Android, where `AndroidAccessibility` exists.
pub const AVAILABLE: bool = cfg!(target_os = "android");

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod android;

#[cfg(target_os = "android")]
pub use accesskit;
#[cfg(target_os = "android")]
pub use android::{AccessibilityAdapterError, AndroidAccessibility};

//! # Notification queue
//!
//! One controller, two surfaces: [`NotificationController`]
//! holds the queue, the visible-item limit, the position, key-based
//! deduplication and the timers; [`Md3ToastHost`] draws the toast stack and
//! [`Md3Snackbar`](super::Md3Snackbar) keeps drawing the M3 snackbar through
//! [`SnackbarController`](super::SnackbarController), which became a
//! facade over this controller (one visible, at the bottom center).
//!
//! ## Rules
//!
//! - **Deduplication:** `show` with a key already present (visible or queued)
//!   does not stack a copy: it updates the text, adds 1 to the counter (`×n`) and
//!   restarts the deadline.
//! - **Errors never close on their own** (NN/g): `Severity::Error` ignores any
//!   duration; it only leaves by dismissal, action or `clear`.
//! - **Default deadlines:** success 4 s, info 5 s, warning 6 s.
//! - **Conductor timers** (`MainHandle::run_after`), never a sum
//!   of `dt`: with the stack idle the host sleeps until the deadline (zero frames). Without
//!   a host (standalone widget test) the widget checks the clock on `tick`, and only
//!   in that case.
//! - **Pause:** a pointer over a toast or focus inside the stack pauses all
//!   visible deadlines (the remainder is kept and re-armed on leaving).
//! - **Thread-safe:** the controller is `Clone + Send + Sync`. A worker calls
//!   `show` directly; the deadline is armed on the UI conductor through the stored
//!   `MainHandle` and the host is woken by the widget's notifier.
//!
//! ## Surface (documented decision)
//!
//! Info and success use `inverse_surface` / `inverse_on_surface` with the
//! action in `inverse_primary`, the same look as the M3 snackbar (neutral message,
//! which does not compete with the content). Warning and error use tonal containers, which
//! carry the severity in the color: error in `error_container` /
//! `on_error_container`, warning in `tertiary_container` /
//! `on_tertiary_container` (M3 has no warning role). An icon per
//! severity reinforces the reading without relying on color alone.
//!
//! ## Accessibility
//!
//! Info and success are announced by `announce(.., Polite)` and exposed
//! as `Status`; warning and error by `announce(.., Assertive)` and `Alert`. The node does not
//! carry `live` (the reading already goes through the announcer; avoids double reading). The host
//! never steals focus: F6 (without modifiers, when the focused widget does not use the
//! key) moves focus to the newest toast; inside the stack F6 moves to the next one,
//! Escape closes, Enter/Space run the action (or close).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use iron_engine_core::core::accessibility::{announce, AccessibilityRole, AccessibleNode};
use iron_engine_core::core::conductor::{current_main_handle, Clock, MainHandle, TaskHandle};
use iron_engine_core::core::interaction::{request_focus, WidgetHitBox};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_icons::Md3IconPaths;

use super::expressive_support::{
    is_activation_key, key_code, shape, state_layer, styled_text_width, with_opacity,
    ExpressiveSpring, InteractionFlags, KEY_ESCAPE,
};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::StyleOverride;
use md3_design::app_style::{InteractionState, StyleSlot};

/// Severity of a notification: the same as the inline alert, a single
/// type for toast, alert and confirmation.
pub use super::inline_alert::Severity;

mod controller;
mod controller_impl;
mod host;
mod host_impl;
mod icons;
mod listeners;
mod notification;
mod options;
mod result;
mod state;
mod types;
mod view;
mod widget;

pub use controller::*;
pub use host::*;
pub use icons::*;
pub(crate) use listeners::*;
pub use notification::*;
pub use options::*;
pub use result::*;
use state::*;
pub use types::*;
use view::*;

//! # Core module of iron-engine-core
//!
//! Animations, spring physics, frame scheduling, reactivity and the lifecycle of Widgets.

pub mod accessibility;
pub mod anchored;
pub mod animation;
pub mod close;
pub mod conductor;
pub mod coords;
pub mod cursor;
pub mod defer_stats;
pub mod diagnostics;
pub mod dirty;
pub mod drag_drop;
pub mod error;
pub mod feedback;
pub mod file_drop;
pub mod graph;
pub mod grid_container;
pub mod host_bridge;
pub mod host_window;
pub mod hot_state;
pub mod id_hash;
pub mod idle;
pub mod interaction;
pub mod keyboard;
pub mod metrics;
pub mod modal_order;
pub mod motion_trace;
pub mod paint_cache;
pub mod popup_window;
pub mod prop;
pub mod reactive;
pub mod render_diagnostics;
pub use iron_engine_runtime::reentrancy;
pub mod operation;
pub mod resource;
pub mod saved_state;
pub mod scroll_controller;
pub mod selector;
pub mod semantic_dispatch;
#[doc(hidden)]
pub mod subtree;
pub mod telemetry;
pub mod test_tag;
pub mod text_input;
pub mod theme;
pub mod user_input;
pub mod visibility;
pub mod widget;
pub mod window_control;

pub use accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
pub use anchored::{AnchorAlign, AnchorSide, Anchored, PhysicalSide, Placement};
pub use animation::{AnimationScheduler, SpringTrack};
pub use coords::{LocalPoint, LogicalPoint, LogicalSize, PhysicalPoint, PhysicalSize};
pub use cursor::{CursorIcon, WidgetCursor};
pub use dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};
pub use error::{UiError, UiResult};
pub use graph::{
    batch, is_secret_named, restore_named, snapshot_named, untrack, Computed,
    DisposableSubscription, Effect, Owner, Signal, StateCodec, StateSnapshot,
};
pub use grid_container::GridContainer;
pub use host_window::HostWindowId;
pub use interaction::{InteractionManager, PointerCapture, PointerState, WidgetHitBox};
pub use keyboard::{KeyChord, KeyCode, RovingFocus, TypeAhead};
pub use metrics::{TypeRole, TypeStyle, UiDensity, UiMetrics, UiMetricsError};
pub use prop::{Bind, Prop, Watch};
pub use scroll_controller::{ScrollAxis, ScrollController, ScrollState, WheelClaim};
pub use selector::{Selector, SelectorError};
pub use theme::ThemeManager;
pub use widget::{
    dispatch_event_to_tree, render_widget_tree, EventResponse, FlexContainer, TextDrawCommand,
    Widget, WidgetId,
};

//! # Core module of iron_engine_ui
//!
//! Facade over `iron_engine_core::core`: the same public paths as before
//! (`iron_engine_ui::core::widget`, `::reactive`, `::interaction`…). Only what
//! depends on the system stays in this crate: the native accessibility bridge
//! (accesskit + winit) and the process CPU time.
#![cfg_attr(
    feature = "native-host",
    doc = r#"
Text scale and density (`UiMetrics`) applied to a native window:

```no_run
use iron_engine_ui::{prelude::*, window::WinitApp};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = UiMetrics::new(2.0, UiDensity::Comfortable)?;
    WinitApp::new("Enlarged text", 800, 600)
        .with_ui_metrics(metrics)
        .with_root(Md3ScrollView::new(Md3Text::new("Text at 200%")))
        .run()
}
```
"#
)]

pub mod diagnostics;
/// Native accessibility bridge (accesskit + winit), in `iron_host_winit`.
#[cfg(feature = "native-accessibility")]
pub use iron_host_winit::native_accessibility;

// Explicit list: the same names `iron_engine_core::core::*` exposed, minus
// the two modules of this crate (`diagnostics`, `native_accessibility`).
pub use iron_engine_core::core::{
    accessibility, anchored, animation, batch, close, conductor, coords, cursor, dirty,
    dispatch_event_to_tree, drag_drop, error, feedback, file_drop, graph, grid_container,
    host_window, hot_state, idle, interaction, keyboard, metrics, modal_order, motion_trace,
    paint_cache, popup_window, prop, reactive, reentrancy, render_widget_tree, resource,
    restore_named, saved_state, scroll_controller, selector, semantic_dispatch, snapshot_named,
    telemetry, test_tag, text_input, theme, untrack, visibility, widget, window_control,
    AccessibilityRole, AccessibilityTree, AccessibleNode, AnchorAlign, AnchorSide, Anchored,
    AnimationScheduler, Bind, Computed, CursorIcon, Dirty, DirtyFlags, DisposableSubscription,
    Effect, EventResponse, FlexContainer, GridContainer, HostWindowId, InteractionManager,
    KeyChord, KeyCode, LocalPoint, LogicalPoint, LogicalSize, Owner, PhysicalPoint, PhysicalSide,
    PhysicalSize, Placement, PointerCapture, PointerState, Prop, Retained, RetainedContainer,
    RovingFocus, ScrollAxis, ScrollController, ScrollState, Selector, SelectorError, Signal,
    SpringTrack, StateCodec, StateSnapshot, TextDrawCommand, ThemeManager, TypeAhead, TypeRole,
    TypeStyle, UiDensity, UiError, UiMetrics, UiResult, Watch, Widget, WidgetCursor, WidgetHitBox,
    WidgetId,
};

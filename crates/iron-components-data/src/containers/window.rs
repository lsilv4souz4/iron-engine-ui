//! Structure of `Md3InternalWindow`, debugging and equality.

use super::*;

/// Draggable, resizable floating MDI sub-window with Material Design 3.
pub struct Md3InternalWindow {
    pub(super) metrics: UiMetrics,
    /// Laid out in a touch window (size class Compact).
    pub(super) touch: bool,
    pub(super) strings: &'static UiStrings,
    pub(super) content_layout: iron_engine_core::core::subtree::SubtreeLayout,
    pub(super) bounds: std::cell::Cell<LayoutRect>,
    /// Widget identifier.
    pub id: WidgetId,
    /// Id of the floating node in the docking model, if docked.
    pub floating_id: Option<iron_engine_core::docking::NodeIndex>,
    /// Stable application ID for direct content persisted across process restarts.
    pub content_panel_id: Option<iron_engine_core::docking::PanelId>,
    /// Window title.
    pub title: String,
    /// Horizontal position of the window.
    pub x: f32,
    /// Vertical position of the window.
    pub y: f32,
    /// Width of the window.
    pub width: f32,
    /// Height of the window.
    pub height: f32,
    /// Whether the window is minimized.
    pub is_minimized: bool,
    /// Whether the window is maximized.
    pub is_maximized: bool,
    /// Whether the window is being dragged.
    pub is_dragging: bool,
    /// Whether closing was requested.
    pub close_requested: bool,
    pub(super) drag_offset: Option<(f32, f32)>,
    /// Whether the window is being resized.
    pub is_resizing: bool,
    pub(super) resize_corner: Option<ResizeCorner>,
    pub(super) resize_start_bounds: Option<(f32, f32, f32, f32)>,
    pub(super) resize_start_pointer: Option<(f32, f32)>,
    /// Minimum width of the window.
    pub min_width: f32,
    /// Minimum height of the window.
    pub min_height: f32,
    /// Rectangle (x, y, width, height) to restore after maximizing or minimizing.
    pub restore_bounds: Option<(f32, f32, f32, f32)>,
    /// Content of the window.
    pub child: Option<Box<dyn Widget>>,
    /// Close callback.
    pub on_close: Option<std::rc::Rc<dyn Fn()>>,
    /// Minimize callback.
    pub on_minimize: Option<std::rc::Rc<dyn Fn()>>,
    /// Maximize callback.
    pub on_maximize: Option<std::rc::Rc<dyn Fn()>>,
    /// Stable ids of the title bar buttons, exposed as
    /// virtual accessible nodes (close, maximize, minimize).
    pub(super) control_ids: [WidgetId; 3],
    pub(super) pressed_control: Option<WindowControl>,
    pub(super) hovered_control: Option<WindowControl>,
    /// Per-instance changes over the theme's `Window` slot.
    pub(super) style: iron_controls::widget_kit::style::StyleOverride,
    /// Style of the frame's interaction state (dragged), and the change
    /// between states.
    pub(super) fade: iron_controls::widget_kit::state_fade::StateFade,
    /// State style of the title bar buttons (the `ToolbarItem` slot).
    pub(super) controls_fade: iron_controls::widget_kit::state_fade::ItemFade<WindowControl>,
    /// Retained layout and tick scheduling state.
    pub(super) retained: RetainedContainer,
}

impl std::fmt::Debug for Md3InternalWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3InternalWindow")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("x", &self.x)
            .field("y", &self.y)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("is_minimized", &self.is_minimized)
            .field("is_maximized", &self.is_maximized)
            .field("is_dragging", &self.is_dragging)
            .finish()
    }
}

impl PartialEq for Md3InternalWindow {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.x == other.x
            && self.y == other.y
            && self.width == other.width
            && self.height == other.height
            && self.is_minimized == other.is_minimized
            && self.is_maximized == other.is_maximized
            && self.is_dragging == other.is_dragging
    }
}

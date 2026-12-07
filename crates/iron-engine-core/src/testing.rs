//! Paint helpers for tests (feature `testing`).
//!
//! The tests of the crates that draw widgets (`iron-controls`,
//! `iron-components`, `iron-webview`, `md3-charts`) share these instead of
//! each keeping a copy of the same fixture:
//!
//! * [`paint`] and [`paint_all`]: what one widget draws into a rectangle;
//! * [`paint_overlay`]: the overlay pass of one widget (dialogs, popups);
//! * [`frame`] and [`render`]: what a whole tree draws in one frame (layout,
//!   both passes), with the hit boxes for [`render`];
//! * [`container_of`]: the primitive that paints a rectangle.
// Test support: an empty paint fails the test instead of returning a default.
#![allow(clippy::indexing_slicing)]

use std::collections::HashMap;

use crate::core::interaction::WidgetHitBox;
use crate::core::theme::ThemeManager;
use crate::core::widget::WidgetId;
use crate::core::widget::{render_widget_tree, RenderOutput, Widget};
use crate::css::values::CssContext;
use crate::layout::engine::{LayoutEngine, LayoutRect};
use crate::scene::instance::GpuPrimitiveInstance;

/// Width and height of the frame [`frame`] lays out.
pub const FRAME_SIZE: (f32, f32) = (800.0, 600.0);

/// Every primitive `widget` paints into `rect`, in paint order.
pub fn paint_all(
    widget: &dyn Widget,
    rect: LayoutRect,
    theme: &ThemeManager,
) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::new();
    widget.render(rect, rect, theme, &mut out);
    out
}

/// The first primitive `widget` paints into `rect` (its surface). Fails the
/// test when the widget paints nothing: a style test must see pixels drawn.
pub fn paint(widget: &dyn Widget, rect: LayoutRect, theme: &ThemeManager) -> GpuPrimitiveInstance {
    let out = paint_all(widget, rect, theme);
    assert!(!out.is_empty(), "the widget painted no primitive");
    out[0]
}

/// The primitives `widget` paints in the overlay pass (`render_overlay`) for
/// a view of `view`: popups, dialogs and their scrims.
pub fn paint_overlay(
    widget: &dyn Widget,
    view: LayoutRect,
    theme: &ThemeManager,
) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::new();
    widget.render_overlay(view, view, theme, &mut out);
    out
}

/// One settled frame of a tree.
#[derive(Debug)]
pub struct Rendered {
    /// Every primitive: the main pass, then the overlay pass.
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// The hit boxes of the frame.
    pub hits: Vec<WidgetHitBox>,
    /// The layout box of every widget.
    pub boxes: HashMap<WidgetId, LayoutRect>,
}

/// Lays out and paints `root` in an 800 x 600 window after it settles
/// (120 ticks at 60 Hz).
pub fn render(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Rendered {
    let (width, height) = FRAME_SIZE;
    let mut engine = LayoutEngine::new();
    let (mut main, mut text, mut overlay, mut overlay_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), HashMap::new());
    for _ in 0..120 {
        root.tick(0.016);
    }
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(width, height),
        theme,
        width,
        height,
        &mut RenderOutput::new(
            &mut main,
            &mut text,
            &mut overlay,
            &mut overlay_text,
            &mut hits,
            &mut boxes,
        ),
    );
    main.extend(overlay);
    Rendered {
        primitives: main,
        hits,
        boxes,
    }
}

/// Every primitive of one frame of `root`: see [`render`].
pub fn frame(mut root: Box<dyn Widget>, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    render(&mut root, theme).primitives
}

/// The first primitive that covers exactly `rect` (the container of a
/// component laid out there).
pub fn container_of(
    prims: &[GpuPrimitiveInstance],
    rect: LayoutRect,
) -> Option<GpuPrimitiveInstance> {
    let bounds = [rect.x, rect.y, rect.width, rect.height];
    prims.iter().copied().find(|p| p.bounds == bounds)
}

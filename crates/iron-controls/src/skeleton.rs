//! # Loading skeleton
//!
//! `surface_container_highest` blocks with MD3 shape corners that imitate the
//! content not yet loaded: lines of text, rectangle, circle or list item
//! (avatar + two lines).
//!
//! Shimmer: there is no gradient primitive in the instance atlas, so
//! the shimmer is a translucent `surface_bright` strip (40 % of the block width)
//! that crosses each block in 1.5 s and is clipped by the block itself. It is not a smooth
//! gradient; the strip has straight edges.
//!
//! When the shimmer stops:
//! * reduced motion (`set_reduced_motion(true)` or `engine.reduced_motion`):
//!   the skeleton stays static and `tick` returns `false`;
//! * `with_animation(false)`: static from construction;
//! * off screen: the single visibility signal
//!   ([`PaintVisibility`]) says that
//!   the last paint fell outside the clip **or** that a paint pass
//!   happened without reaching the skeleton (a parent that skips children outside the
//!   viewport); `tick` then returns `false`. On returning to the screen, painting calls
//!   the host waker and the shimmer restarts;
//! * `set_visible(false)`: the host explicitly states that the widget is not
//!   visible even when it still receives paint.

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::locale::{Locale, UiStrings};

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widget_kit::expressive_support::{centered, shape};
use md3_design::app_style::StyleSlot;

/// Height of one text line of the skeleton (dp) in the built-in look. The
/// component itself uses the theme's `skeleton` group.
pub const SKELETON_LINE_DP: f32 = 16.0;
/// Spacing between text lines (dp) in the built-in look.
pub const SKELETON_LINE_GAP_DP: f32 = 8.0;
/// Duration of one shimmer pass (s).
pub const SKELETON_SHIMMER_SECONDS: f32 = 1.5;

const SHIMMER_BAND: f32 = 0.4;

/// Shape of the skeleton.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkeletonShape {
    /// Lines of text; the last one is 60 % of the width when there is more than one.
    /// Simulated lines of text; `lines` is the number of lines.
    Text {
        /// Number of text lines.
        lines: usize,
    },
    /// Rectangle of `width` × `height` dp.
    Rect {
        /// Width in dp.
        width: f32,
        /// Height in dp.
        height: f32,
    },
    /// Circle of `diameter` dp.
    Circle {
        /// Diameter in dp.
        diameter: f32,
    },
    /// Circular avatar and two lines of text (56 dp height).
    ListItem,
}

/// Loading skeleton. `Group` role with `busy` and the label "Loading".
#[derive(Debug, Clone)]
pub struct Md3Skeleton {
    /// Widget id of the skeleton.
    pub id: WidgetId,
    shape: SkeletonShape,
    animation: bool,
    reduced: bool,
    visible: bool,
    visibility: PaintVisibility,
    /// Shared loading signal: the shimmer only moves while it is `true`.
    running: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    clock: f32,
    /// Marks and retained layout annotation (sheet).
    retained: Retained,
    /// Explicit changes over the theme's skeleton slots (corner, fill,
    /// border, material, elevation).
    style: crate::widget_kit::style::StyleOverride,
    strings: &'static UiStrings,
    /// Metrics of the last layout; the sizes of the lines and the list item
    /// come from the theme.
    metrics: UiMetrics,
}

impl Md3Skeleton {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(shape: SkeletonShape) -> Self {
        Self {
            id: WidgetId::next(),
            shape,
            animation: true,
            reduced: false,
            visible: true,
            visibility: PaintVisibility::optimistic(),
            running: None,
            clock: 0.0,
            retained: Retained::new(),
            style: crate::widget_kit::style::StyleOverride::NONE,
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
        }
    }

    with_id_builder!();

    crate::style_override_builders!();

    /// `lines` lines of text (at least one).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn text(lines: usize) -> Self {
        Self::new(SkeletonShape::Text {
            lines: lines.max(1),
        })
    }

    /// Rectangle of `width` × `height` dp.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn rect(width: f32, height: f32) -> Self {
        Self::new(SkeletonShape::Rect { width, height })
    }

    /// Circle of `diameter` dp.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn circle(diameter: f32) -> Self {
        Self::new(SkeletonShape::Circle { diameter })
    }

    /// List item: avatar and two lines.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn list_item() -> Self {
        Self::new(SkeletonShape::ListItem)
    }

    /// Turns the shimmer on or off (default: on).
    pub fn with_animation(mut self, enabled: bool) -> Self {
        self.animation = enabled;
        self
    }

    /// Shared loading signal (like that of `Md3LoadingIndicator`):
    /// the shimmer only moves while it is `true`; `false` leaves the skeleton
    /// static and idle.
    pub fn with_running_flag(mut self, running: std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        self.running = Some(running);
        self
    }

    /// Reports whether the skeleton is visible on screen. `false` pauses the shimmer.
    /// See the module documentation about who should call this.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.retained.mark(Dirty::PAINT);
    }

    /// Current shape of the skeleton.
    pub fn shape(&self) -> SkeletonShape {
        self.shape
    }

    /// `true` while the shimmer is running: on, without reduced motion,
    /// visible and with the last paint inside the clip.
    pub fn is_animating(&self) -> bool {
        self.animation
            && !self.reduced
            && self.visible
            && self.running.as_ref().is_none_or(|flag| flag.get())
            && self.visibility.is_visible()
    }

    fn content_height(&self) -> f32 {
        let sk = self.metrics.components().skeleton;
        match self.shape {
            SkeletonShape::Text { lines } => {
                lines as f32 * sk.line + (lines - 1) as f32 * sk.line_gap
            }
            SkeletonShape::Rect { height, .. } => height,
            SkeletonShape::Circle { diameter } => diameter,
            SkeletonShape::ListItem => sk.list_item,
        }
    }

    /// Blocks (rectangle, style slot) inside the widget rectangle.
    fn blocks(&self, rect: LayoutRect) -> Vec<(LayoutRect, StyleSlot)> {
        let sk = self.metrics.components().skeleton;
        match self.shape {
            SkeletonShape::Text { lines } => (0..lines)
                .map(|i| {
                    let fraction = if lines > 1 && i + 1 == lines {
                        0.6
                    } else {
                        1.0
                    };
                    let y = rect.y + i as f32 * (sk.line + sk.line_gap);
                    (
                        LayoutRect::new(rect.x, y, rect.width * fraction, sk.line),
                        StyleSlot::SkeletonText,
                    )
                })
                .collect(),
            SkeletonShape::Rect { .. } => vec![(rect, StyleSlot::Skeleton)],
            SkeletonShape::Circle { diameter } => {
                vec![(centered(rect, diameter, diameter), StyleSlot::Avatar)]
            }
            SkeletonShape::ListItem => {
                let top = (sk.list_item - (2.0 * sk.line + sk.line_gap)) * 0.5;
                let text_x = rect.x + sk.list_leading + sk.list_avatar + sk.list_text_gap;
                let text_w = (rect.width - (text_x - rect.x) - sk.list_leading).max(0.0);
                let avatar = LayoutRect::new(
                    rect.x + sk.list_leading,
                    rect.y + (sk.list_item - sk.list_avatar) * 0.5,
                    sk.list_avatar,
                    sk.list_avatar,
                );
                vec![
                    (avatar, StyleSlot::Avatar),
                    (
                        LayoutRect::new(text_x, rect.y + top, text_w, sk.line),
                        StyleSlot::SkeletonText,
                    ),
                    (
                        LayoutRect::new(
                            text_x,
                            rect.y + top + sk.line + sk.line_gap,
                            text_w * 0.6,
                            sk.line,
                        ),
                        StyleSlot::SkeletonText,
                    ),
                ]
            }
        }
    }

    fn size(&self) -> (CssValue, CssValue) {
        match self.shape {
            SkeletonShape::Rect { width, height } => (CssValue::Dp(width), CssValue::Dp(height)),
            SkeletonShape::Circle { diameter } => (CssValue::Dp(diameter), CssValue::Dp(diameter)),
            _ => (
                CssValue::Percent(100.0),
                CssValue::Dp(self.content_height()),
            ),
        }
    }
}

impl Widget for Md3Skeleton {
    fn ignores_position(&self) -> bool {
        true
    }
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// With the shimmer on, `tick` animates continuously (visibility changes outside the
    /// scheduler), so it is only idle without the shimmer.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && (!self.animation || self.reduced)
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.visibility.set_wakeup(wake);
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        if self.metrics != ctx.ui_metrics {
            self.metrics = ctx.ui_metrics;
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        let (width, height) = self.size();
        let mut style = FlexDivStyle::col().with_width(width).with_height(height);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.visibility.note(rect, clip);
        let scheme = theme.scheme();
        // style-variant: shimmer band color (content)
        let band = scheme.surface_bright.with_alpha(0x66);
        let animating = self.is_animating();
        let phase = self.clock / SKELETON_SHIMMER_SECONDS;
        for (block, slot) in self.blocks(rect) {
            // Corners, border, material and elevation of the block's slot;
            // the fill is the skeleton's own.
            let mut look =
                crate::widget_kit::style::resolve(theme, slot, &self.style, block.height);
            let radius = look.radii.to_array();
            look.fill = crate::widget_kit::style::resolve(
                theme,
                StyleSlot::Skeleton,
                &self.style,
                block.height,
            )
            .fill;
            out.push(crate::widget_kit::style::paint_surface(
                theme, &look, block, clip, 1.0,
            ));
            if animating {
                let band_width = block.width * SHIMMER_BAND;
                let x = block.x - band_width + phase * (block.width + band_width);
                let highlight = LayoutRect::new(x, block.y, band_width, block.height);
                out.push(shape(
                    highlight,
                    clip.intersect(block),
                    radius,
                    band,
                    Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced {
            self.clock = 0.0;
        }
        self.retained.mark(Dirty::PAINT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !self.is_animating() {
            return false;
        }
        self.clock = (self.clock + dt) % SKELETON_SHIMMER_SECONDS;
        self.retained.mark(Dirty::PAINT);
        true
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.strings.loading)
                .with_busy(true),
        )
    }
}

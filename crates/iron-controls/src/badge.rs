//! # Material 3 badges
//!
//! `Md3BadgedBox` attaches a badge to any widget (icon button, navigation
//! destination, icon). Small badge: 6 dp dot. Large badge: 16 dp
//! height, minimum width 16 dp, 4 dp horizontal padding, text in
//! Label Small (11 sp) and maximum "999+". Colors `error`/`on_error`.
//! Position as in Compose's `BadgedBox`, relative to the icon box
//! (24 dp centered on the host by default): dot at
//! `x = end - 6`, `y = top`; large at `x = end - 12`, `y = top - 2`.
//!
//! The wrapper is transparent: it uses the child's id, so focus, touch and the
//! accessibility tree stay on the child. The badge becomes part of the
//! child node's description (the reader announces "Inbox, 3 new").

use crate::widget_kit::expressive_support::baseline_offset;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widget_kit::expressive_support::{shape, styled_text_width};

/// Small badge diameter (dp) of the built-in look; the badge itself uses the
/// theme's `badge` group.
pub const BADGE_SMALL_DP: f32 = 6.0;
/// Large badge height and minimum width (dp) of the built-in look.
pub const BADGE_LARGE_DP: f32 = 16.0;
/// Horizontal padding of the large badge (dp) of the built-in look.
pub const BADGE_PADDING_DP: f32 = 4.0;
/// Default largest count shown before "+".
pub const BADGE_DEFAULT_MAX: u32 = 999;

#[derive(Debug, Clone, PartialEq, Eq)]
/// Badge content: dot, number or short text.
pub enum BadgeContent {
    /// Small dot without text.
    Dot,
    /// Number; above the maximum it shows "999+". Zero hides the badge.
    Count(u32),
    /// Short text (a few characters).
    Text(String),
}

/// Wraps `child` and paints a badge at its top-end corner.
#[derive(Debug)]
pub struct Md3BadgedBox {
    child: Box<dyn Widget>,
    badge: Option<BadgeContent>,
    max_count: u32,
    anchor_size: Option<f32>,
    description: Option<String>,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    /// The badge's own marks; the layout is the child's (retained by it).
    retained: Retained,
}

impl Md3BadgedBox {
    /// Wraps `child` with the given badge.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static, badge: BadgeContent) -> Self {
        Self::from_box(Box::new(child), badge)
    }

    /// Wraps the widget in a box with the given badge.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(child: Box<dyn Widget>, badge: BadgeContent) -> Self {
        Self {
            child,
            badge: Some(badge),
            max_count: BADGE_DEFAULT_MAX,
            anchor_size: Some(24.0),
            description: None,
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            retained: Retained::new(),
        }
    }

    /// Largest count shown in full (minimum 1); above it the badge shows "max+".
    pub fn with_max_count(mut self, max: u32) -> Self {
        self.max_count = max.max(1);
        self
    }

    /// Size of the centered icon box the badge is placed against; `None`
    /// uses the whole child allocation.
    pub fn with_anchor_size(mut self, size_dp: Option<f32>) -> Self {
        self.anchor_size = size_dp.filter(|s| s.is_finite() && *s > 0.0);
        self
    }

    /// Text announced with the child (default: the badge text, or "New" for the dot).
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Programmatic change; `None` hides the badge.
    pub fn set_badge(&mut self, badge: Option<BadgeContent>) {
        self.badge = badge;
        self.retained.mark(Dirty::PAINT);
    }

    /// Current badge, if any.
    pub fn badge(&self) -> Option<&BadgeContent> {
        self.badge.as_ref()
    }

    /// Child widget.
    pub fn child(&self) -> &dyn Widget {
        self.child.as_ref()
    }

    /// Child widget, mutable.
    pub fn child_mut(&mut self) -> &mut dyn Widget {
        self.child.as_mut()
    }

    /// Visible badge text: `None` for the dot or when hidden.
    pub fn badge_text(&self) -> Option<String> {
        match self.badge.as_ref()? {
            BadgeContent::Dot | BadgeContent::Count(0) => None,
            BadgeContent::Count(n) if *n > self.max_count => Some(format!("{}+", self.max_count)),
            BadgeContent::Count(n) => Some(n.to_string()),
            BadgeContent::Text(t) => Some(t.clone()),
        }
    }

    fn visible(&self) -> bool {
        !matches!(self.badge, None | Some(BadgeContent::Count(0)))
    }

    fn anchor(&self, rect: LayoutRect) -> LayoutRect {
        match self.anchor_size {
            Some(s) => crate::widget_kit::expressive_support::centered(rect, s, s),
            None => rect,
        }
    }

    /// Badge rectangle for the child allocation `rect`.
    pub fn badge_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if !self.visible() {
            return None;
        }
        let a = self.anchor(rect);
        let right = a.x + a.width;
        let sizes = self.metrics.components().badge;
        Some(match self.badge_text() {
            None => LayoutRect::new(right - sizes.small, a.y, sizes.small, sizes.small),
            Some(text) => {
                let style = self.metrics.type_style(TypeRole::LabelSmall);
                let h = sizes.large.max(style.line_height);
                let w = (styled_text_width(&text, &style) + sizes.padding * 2.0).max(h);
                LayoutRect::new(right - 12.0, a.y - h + 14.0, w, h)
            }
        })
    }

    fn description_text(&self) -> Option<String> {
        if !self.visible() {
            return None;
        }
        self.description
            .clone()
            .or_else(|| self.badge_text())
            .or_else(|| Some(self.strings.badge_new.to_string()))
    }
}

impl Widget for Md3BadgedBox {
    iron_engine_core::delegate_widget! {
        child;
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            Some(self.retained.flags())
        }

        /// The badge creates no nodes: the layout is the child's, so it inherits its contract.
        fn retained_layout(&self) -> bool {
            self.child.retained_layout()
        }

        fn layout_clean(&self) -> bool {
            !self.retained.flags().is_dirty(Dirty::LAYOUT) && self.child.layout_clean()
        }

        fn tick_idle(&self) -> bool {
            !self.retained.flags().needs_tick()
                && self.child.dirty_flags().is_some()
                && self.child.tick_idle()
        }

        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_core::layout::NodeId {
            self.metrics = ctx.ui_metrics;
            self.strings = ctx.strings();
            let node = self.child.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            self.child.handle_event(event, rect)
        }

        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.child.render_overlay(rect, clip, theme, out);
            if let Some(b) = self.badge_rect(rect) {
                let s = theme.scheme();
                out.push(shape(
                    b,
                    clip,
                    [b.height * 0.5; 4],
                    s.error,
                    Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }

        fn render_overlay_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            self.child.render_overlay_text(rect, clip, theme, out);
            if let (Some(b), Some(text)) = (self.badge_rect(rect), self.badge_text()) {
                let style = self.metrics.type_style(TypeRole::LabelSmall);
                let w = styled_text_width(&text, &style);
                out.push(TextDrawCommand::styled(
                    text,
                    b.x + (b.width - w) * 0.5,
                    b.y + b.height * 0.5 + baseline_offset(style.size),
                    &style,
                    theme.scheme().on_error.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
            }
        }

        fn set_reduced_motion(&mut self, reduced: bool) {
            self.child.set_reduced_motion(reduced);
        }

        fn tick(&mut self, dt: f32) -> bool {
            self.child.tick(dt)
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let mut node = self.child.accessible_node(rect)?;
            if let Some(text) = self.description_text() {
                node.description = Some(match node.description.take() {
                    Some(existing) if !existing.is_empty() => format!("{existing}; {text}"),
                    _ => text,
                });
            }
            Some(node)
        }

        fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
            self.child.virtual_accessibility_nodes(rect)
        }
    }
}

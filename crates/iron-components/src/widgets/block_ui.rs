//! # UI blocking
//!
//! `Md3BlockUi` wraps content and, when `blocked` is true:
//! * paints a curtain (`scrim`) over the content, with a centered card
//!   carrying the loading indicator and the message;
//! * swallows pointer events over the child's area: a hit box
//!   of the block itself covers the child's rectangle on the child's layer + 1. It
//!   beats the content, but not pop-ups or modals (their own layers, above);
//! * removes the descendants from the focus order without declaring a scope: the Tab order
//!   already discards widgets covered by another box (`visible_order`), so the
//!   scope of a modal that wraps the block still applies to the rest;
//! * marks the accessibility node as `busy` (role `Group`).
//!
//! While blocked, the content does not receive `tick`, and the indicator only animates
//! when it is painted (inside the clip), like `Md3LoadingIndicator`.
//!
//! Limitation: the semantic tree still lists the children (there is no
//! `aria-hidden` in the model); a descendant with its own layer above the
//! child's (a pop-up the content opened) is not covered.

use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{label_command, shape};
use super::loading_indicator::Md3LoadingIndicator;

const MESSAGE_SIZE: u32 = 14;
/// Curtain: 40 % of `scrim` over the blocked content.
const SCRIM_ALPHA: u8 = 0x66;

/// Content with optional blocking, indicator and message.
#[derive(Debug)]
pub struct Md3BlockUi {
    /// The widest the card gets; `None` follows the theme.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    metrics: UiMetrics,
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Widget identifier.
    pub id: WidgetId,
    children: Vec<Box<dyn Widget>>,
    blocked: Prop<bool>,
    /// Tracks the dynamic blocking state: marks the node when it changes.
    blocked_bind: Option<Bind<bool>>,
    message: Option<String>,
    indicator: bool,
    spinner: Md3LoadingIndicator,
    retained: RetainedContainer,
    reduced_motion: bool,
    strings: &'static UiStrings,
}

impl Md3BlockUi {
    /// Wraps `child`; unblocked by default, with an indicator.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static) -> Self {
        Self {
            max_width: None,
            metrics: UiMetrics::default(),
            motion_seen: Default::default(),
            id: WidgetId::next(),
            children: vec![Box::new(child)],
            blocked: Prop::from(false),
            blocked_bind: None,
            message: None,
            indicator: true,
            spinner: Md3LoadingIndicator::new(UiStrings::of(Locale::default()).loading),
            retained: RetainedContainer::new(),
            reduced_motion: false,
            strings: UiStrings::of(Locale::default()),
        }
    }

    with_id_builder!();

    with_max_width_builder!(
        /// The widest the card with the message gets, in dp. Without it the
        /// theme's `block_ui` group decides (280 by default); `None` lets it
        /// take the width of the blocked area.
        themed field max_width, default |this| this.sizes().card_max_width
    );

    fn sizes(&self) -> md3_design::BlockUiMetrics {
        self.metrics.components().block_ui
    }

    /// Blocking state: fixed value, signal or derived.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_blocked(mut self, blocked: impl Into<Prop<bool>>) -> Self {
        let blocked = blocked.into();
        let (_, bind) = blocked.clone().into_parts();
        self.blocked_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        self.blocked = blocked;
        self
    }

    /// Message shown under the indicator (and used as the accessibility label).
    pub fn with_message(mut self, text: impl Into<String>) -> Self {
        self.message = Some(text.into());
        self
    }

    /// Turns the loading indicator on or off (default: on).
    pub fn with_indicator(mut self, indicator: bool) -> Self {
        self.indicator = indicator;
        self
    }

    /// `true` while the blocking is active.
    pub fn is_blocked(&self) -> bool {
        self.blocked.get()
    }

    /// Rectangles of the indicator and the message inside `rect`, when they exist.
    fn overlay_layout(&self, rect: LayoutRect) -> Option<OverlayLayout> {
        let has_message = self.message.is_some();
        if !self.indicator && !has_message {
            return None;
        }
        let sizes = self.sizes();
        let card_width = self
            .effective_max_width()
            .limit((rect.width - 2.0 * sizes.card_padding).max(0.0));
        let spinner_h = if self.indicator {
            self.metrics.components().loading.container
        } else {
            0.0
        };
        let message_h = if has_message {
            sizes.message_height
        } else {
            0.0
        };
        let gap = if self.indicator && has_message {
            sizes.card_gap
        } else {
            0.0
        };
        let card_height = 2.0 * sizes.card_padding + spinner_h + gap + message_h;
        let card = LayoutRect::new(
            rect.x + (rect.width - card_width) * 0.5,
            rect.y + (rect.height - card_height) * 0.5,
            card_width,
            card_height,
        );
        let spinner = self.indicator.then(|| {
            LayoutRect::new(
                card.x + (card.width - self.metrics.components().loading.container) * 0.5,
                card.y + sizes.card_padding,
                self.metrics.components().loading.container,
                self.metrics.components().loading.container,
            )
        });
        let message = LayoutRect::new(
            card.x + sizes.card_padding,
            card.y + sizes.card_padding + spinner_h + gap,
            (card.width - 2.0 * sizes.card_padding).max(0.0),
            sizes.message_height,
        );
        Some(OverlayLayout {
            card,
            spinner,
            message,
        })
    }
}

struct OverlayLayout {
    card: LayoutRect,
    spinner: Option<LayoutRect>,
    message: LayoutRect,
}

impl Widget for Md3BlockUi {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self.spinner.label != self.strings.loading {
            self.spinner.label = self.strings.loading.to_owned();
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let style = FlexDivStyle::col();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let nodes: Vec<NodeId> = self
            .children
            .iter_mut()
            .map(|child| child.laid_out(engine, ctx))
            .collect();
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &nodes);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn collect_overlay_hit_boxes(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut LayoutBoxes,
    ) {
        if !self.is_blocked() {
            return;
        }
        for child in &self.children {
            let Some(rect) = box_map.get(&child.id()).copied() else {
                continue;
            };
            hit_boxes.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect,
                clip,
                z_layer: child.z_layer().saturating_add(1),
                is_focusable: false,
            });
        }
    }

    fn handle_event(&mut self, _event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        if self.is_blocked() {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.is_blocked() {
            return;
        }
        let scheme = theme.scheme();
        out.push(shape(
            rect,
            clip,
            [0.0; 4],
            scheme.scrim.with_alpha(SCRIM_ALPHA),
            Argb::TRANSPARENT,
            0.0,
        ));
        let Some(layout) = self.overlay_layout(rect) else {
            return;
        };
        out.push(shape(
            layout.card,
            clip,
            iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::Large,
                0.0,
            ),
            scheme.surface_container_high,
            Argb::TRANSPARENT,
            0.0,
        ));
        if let Some(spinner) = layout.spinner {
            self.spinner.render(spinner, clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.is_blocked() {
            return;
        }
        let Some(layout) = self.overlay_layout(rect) else {
            return;
        };
        if let (Some(spinner), true) = (layout.spinner, self.indicator) {
            self.spinner.render_text(spinner, clip, theme, out);
        }
        if let Some(text) = &self.message {
            out.push(label_command(
                text,
                layout.message.x,
                layout.message,
                MESSAGE_SIZE,
                theme.scheme().on_surface,
                clip,
            ));
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !self.is_blocked() {
            return iron_engine_core::core::dirty::tick_children(&mut self.children, dt);
        }
        self.indicator && self.spinner.tick(dt)
    }

    fn tick_idle(&self) -> bool {
        // Blocked, only the indicator animates (and the children do not get `tick`):
        // idle when there is no indicator.
        if self.is_blocked() {
            return !self.indicator;
        }
        self.retained.idle(&self.children)
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.spinner.set_wakeup_notifier(wake.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.retained.mark(Dirty::PAINT);
        }
        self.spinner.set_reduced_motion(reduced);
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if !self.is_blocked() {
            return None;
        }
        let label = self
            .message
            .clone()
            .unwrap_or_else(|| self.strings.loading.into());
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(label)
                .with_busy(true),
        )
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

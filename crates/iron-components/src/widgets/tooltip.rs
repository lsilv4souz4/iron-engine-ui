//! # Material 3 tooltips
//!
//! `Md3TooltipBox` attaches a hint (plain or rich) to an anchor widget. The
//! hint appears after `TOOLTIP_SHOW_DELAY` seconds of hover or keyboard focus
//! and disappears when the pointer leaves, on focus loss, when the
//! anchor is pressed or with Escape. Plain: `inverse_surface`, 4 dp corners, minimum
//! height 24 dp, 8 dp of horizontal padding, Body Small (12 sp) and
//! maximum width 200 dp. Rich: `surface_container`, 12 dp corners,
//! elevation 2, Title Small title and Body Medium text in
//! `on_surface_variant`, 16 dp of padding and maximum width 320 dp.
//! It sits 4 dp above the anchor (below when it does not fit).
//!
//! The wait until it appears is a conductor timer
//! (`MainHandle::run_after`) that wakes the widget at the deadline: during the delay the
//! host sleeps (no `tick`, no frame). Time comes from the conductor
//! clock. Without a host (standalone widget tests) `tick` checks the clock.
//!
//! The wrapper is transparent (it uses the anchor id). Accessibility links the
//! hint to the anchor as a description ("described-by" relation) and, while
//! visible, publishes a virtual node with the `Tooltip` role.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::Elevation;

use std::sync::Arc;
use std::time::Duration;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    key_code, shape, styled_text_width, with_opacity, ExpressiveSpring, KEY_ESCAPE,
};

/// Hover or focus time before the tooltip appears (seconds).
pub const TOOLTIP_SHOW_DELAY: f32 = 0.5;
/// Distance between anchor and tooltip (dp).
pub const TOOLTIP_SPACING_DP: f32 = 4.0;
/// Maximum width of the plain tooltip, in dp.
pub const PLAIN_TOOLTIP_MAX_WIDTH_DP: f32 = 200.0;
/// Maximum width of the rich tooltip, in dp.
pub const RICH_TOOLTIP_MAX_WIDTH_DP: f32 = 320.0;
/// The wrap width of a tooltip without a limit (`with_max_width(None)`):
/// wider than any window, so the text wraps only at its own breaks.
const UNLIMITED_WIDTH_DP: f32 = 100_000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
/// Content shown by the tooltip.
pub enum TooltipContent {
    /// Short label on an inverse surface.
    Plain(String),
    /// Optional subhead and supporting text on a surface container.
    Rich {
        /// Optional subhead.
        title: Option<String>,
        /// Supporting text.
        text: String,
    },
}

impl TooltipContent {
    /// Creates a plain tooltip with the given text.
    pub fn plain(text: impl Into<String>) -> Self {
        Self::Plain(text.into())
    }

    /// Creates a rich tooltip with an optional title and text.
    pub fn rich(title: Option<String>, text: impl Into<String>) -> Self {
        Self::Rich {
            title,
            text: text.into(),
        }
    }

    /// Text exposed as the anchor's accessible description.
    pub fn description(&self) -> String {
        match self {
            Self::Plain(text) | Self::Rich { title: None, text } => text.clone(),
            Self::Rich {
                title: Some(title),
                text,
            } => format!("{title}. {text}"),
        }
    }
}

struct TooltipLayout {
    width: f32,
    height: f32,
    title: Option<String>,
    lines: Vec<String>,
}

/// A show waiting for its delay.
#[derive(Debug)]
struct PendingShow {
    /// Clock reading when the delay started.
    since: Duration,
    /// Conductor timer that wakes the widget at the deadline; `None` when no
    /// host could arm one (then `tick` polls the clock).
    _timer: Option<TaskHandle>,
    armed: bool,
}

/// Wraps an anchor widget with a delayed tooltip.
pub struct Md3TooltipBox {
    /// A limit of the app, over the one of the kind of content.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    child: Box<dyn Widget>,
    content: TooltipContent,
    delay: f32,
    pending: Option<PendingShow>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    shown: bool,
    hovered: bool,
    focused: bool,
    suppressed: bool,
    fade: ExpressiveSpring,
    metrics: UiMetrics,
    /// Text direction.
    rtl: bool,
    tooltip_id: WidgetId,
    /// Last rectangle placed on screen (used by the accessibility node).
    placed: std::cell::Cell<LayoutRect>,
    /// The layout is the child's; the mark only records state changes
    /// (show, hide, schedule) that request a tick or a repaint.
    retained: Retained,
}

impl std::fmt::Debug for Md3TooltipBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TooltipBox")
            .field("child", &self.child)
            .field("content", &self.content)
            .field("delay", &self.delay)
            .field("pending", &self.pending)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Md3TooltipBox {
    /// Creates a tooltip anchored to the `anchor` widget with the given content.
    pub fn new(anchor: impl Widget + 'static, content: TooltipContent) -> Self {
        Self::from_box(Box::new(anchor), content)
    }

    /// Same as `new`, but takes the anchor widget already in a `Box`.
    pub fn from_box(anchor: Box<dyn Widget>, content: TooltipContent) -> Self {
        Self {
            max_width: None,
            child: anchor,
            content,
            delay: TOOLTIP_SHOW_DELAY,
            pending: None,
            wake: None,
            shown: false,
            hovered: false,
            focused: false,
            suppressed: false,
            fade: ExpressiveSpring::new(0.0, SpringPreset::FastEffects, 0.001),
            metrics: UiMetrics::default(),
            rtl: false,
            tooltip_id: WidgetId::next(),
            placed: std::cell::Cell::new(LayoutRect::default()),
            retained: Retained::new(),
        }
    }

    /// Delay in seconds before showing (0..=5).
    pub fn with_delay(mut self, seconds: f32) -> Self {
        if seconds.is_finite() {
            self.delay = seconds.clamp(0.0, 5.0);
        }
        self
    }

    /// Current tooltip content.
    pub fn content(&self) -> &TooltipContent {
        &self.content
    }

    /// Replaces the tooltip content.
    pub fn set_content(&mut self, content: TooltipContent) {
        self.content = content;
        self.retained.mark(Dirty::PAINT);
    }

    /// Anchor widget of the tooltip.
    pub fn child(&self) -> &dyn Widget {
        self.child.as_ref()
    }

    /// Tells whether the tooltip is visible.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Whether the show delay is running.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Stable id of the tooltip's semantic node.
    pub fn tooltip_id(&self) -> WidgetId {
        self.tooltip_id
    }

    /// Shows the tooltip now (programmatic).
    pub fn show(&mut self) {
        self.pending = None;
        self.shown = true;
        self.fade.set_target(1.0);
        self.retained.mark(Dirty::PAINT);
    }

    /// Hides the tooltip and cancels a pending show.
    pub fn dismiss(&mut self) {
        self.pending = None;
        self.shown = false;
        self.fade.set_target(0.0);
        self.retained.mark(Dirty::PAINT);
    }

    /// The show delay (clamped to 0..=5 s by `with_delay`).
    fn delay_duration(&self) -> Duration {
        Duration::try_from_secs_f32(self.delay).unwrap_or(Duration::ZERO)
    }

    fn schedule(&mut self) {
        // A pending delay needs tick (the timer only wakes the widget).
        self.retained.mark(Dirty::TICK);
        if !self.shown && self.pending.is_none() && !self.suppressed {
            if self.delay <= 0.0 {
                self.show();
            } else {
                // The host sleeps through the delay; the timer's wake makes
                // it tick this widget at the deadline. `since` is read first,
                // so the timer can never fire before `since + delay`.
                let since = Clock::current().now();
                let timer = match (current_main_handle(), self.wake.clone()) {
                    (Some(handle), Some(wake)) => handle
                        .run_after(self.delay_duration(), move |_| wake())
                        .ok(),
                    _ => None,
                };
                self.pending = Some(PendingShow {
                    since,
                    armed: timer.is_some(),
                    _timer: timer,
                });
            }
        }
    }

    fn is_rich(&self) -> bool {
        matches!(self.content, TooltipContent::Rich { .. })
    }

    fn measure(&self) -> TooltipLayout {
        let m = self.metrics;
        match &self.content {
            TooltipContent::Plain(text) => {
                let style = m.type_style(TypeRole::BodySmall);
                let max_width = self.effective_max_width().or(UNLIMITED_WIDTH_DP);
                let max_text = (max_width - 16.0).max(1.0);
                let lines = iron_engine_core::text::layout::wrap_lines_weighted(
                    text,
                    style.size,
                    style.weight,
                    max_text,
                );
                let widest = lines
                    .iter()
                    .map(|l| styled_text_width(l, &style))
                    .fold(0.0, f32::max);
                let line = style.line_height;
                TooltipLayout {
                    width: (widest + 16.0).min(max_width),
                    height: (lines.len() as f32 * line + 8.0).max(24.0),
                    title: None,
                    lines,
                }
            }
            TooltipContent::Rich { title, text } => {
                let body = m.type_style(TypeRole::BodyMedium);
                let title_style = m.type_style(TypeRole::TitleSmall);
                let max_width = self.effective_max_width().or(UNLIMITED_WIDTH_DP);
                let max_text = (max_width - 32.0).max(1.0);
                let lines = iron_engine_core::text::layout::wrap_lines_weighted(
                    text,
                    body.size,
                    body.weight,
                    max_text,
                );
                let title = title.as_ref().map(|t| {
                    iron_engine_core::text::layout::ellipsize_weighted(
                        t,
                        title_style.size,
                        title_style.weight,
                        max_text,
                    )
                });
                let widest_text = lines
                    .iter()
                    .map(|l| styled_text_width(l, &body))
                    .fold(0.0, f32::max);
                let widest_title = title
                    .iter()
                    .map(|t| styled_text_width(t, &title_style))
                    .fold(0.0, f32::max);
                let widest = widest_text.max(widest_title);
                let line = body.line_height;
                let title_h = if title.is_some() {
                    title_style.line_height + 4.0
                } else {
                    0.0
                };
                TooltipLayout {
                    width: (widest + 32.0).min(max_width),
                    height: 12.0 + title_h + lines.len() as f32 * line + 12.0,
                    title,
                    lines,
                }
            }
        }
    }

    /// Tooltip rectangle for an anchor at `rect`, kept inside `viewport`.
    pub fn tooltip_rect(&self, rect: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        let layout = self.measure();
        self.place(rect, viewport, layout.width, layout.height)
    }

    /// `Anchored::TOOLTIP` (above, centred, 4 dp, below when it does not
    /// fit, horizontal axis kept inside). The size is the measured one: a
    /// tooltip is never squeezed, so a viewport narrower than it is ignored.
    fn place(&self, rect: LayoutRect, viewport: LayoutRect, w: f32, h: f32) -> LayoutRect {
        let rule = Anchored::TOOLTIP.with_offset(TOOLTIP_SPACING_DP);
        let mut placed = rule.resolve(rect, (w, h), viewport, self.rtl).rect;
        // `measure` already limits the width; keep the measured size.
        placed.width = w;
        placed.height = h;
        placed
    }

    fn colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb) {
        let v = self.fade.value().clamp(0.0, 1.0);
        let (container, title, text) = if self.is_rich() {
            (
                s.surface_container,
                s.on_surface_variant,
                s.on_surface_variant,
            )
        } else {
            (
                s.inverse_surface,
                s.inverse_on_surface,
                s.inverse_on_surface,
            )
        };
        (
            with_opacity(container, v),
            with_opacity(title, v),
            with_opacity(text, v),
        )
    }

    fn painting(&self) -> bool {
        self.shown || self.fade.value() > 0.001
    }
}

impl Widget for Md3TooltipBox {
    // One delegation for every method the tooltip does not write (it
    // is its anchor's node), instead of the hand-written structural list.
    iron_engine_core::delegate_widget! {
        child;

        fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
            Some(self.retained.flags())
        }

        fn retained_layout(&self) -> bool {
            true
        }

        /// The layout is the child's: clean when the child is clean and nothing here
        /// asks for layout.
        fn layout_clean(&self) -> bool {
            self.retained.is_clean() && self.child.retained_layout() && self.child.layout_clean()
        }

        /// Idle only with no pending delay (the timer depends on the tick) and no show/hide animation,
        /// with the child also idle.
        fn tick_idle(&self) -> bool {
            !self.retained.flags().needs_tick()
                && self.pending.is_none()
                && self.child.dirty_flags().is_some()
                && self.child.tick_idle()
        }

        fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
            self.wake = Some(wake.clone());
            self.child.set_wakeup_notifier(wake);
        }

        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_core::layout::NodeId {
            self.metrics = ctx.ui_metrics;
            self.rtl = ctx.is_rtl();
            if let Some(reduced) = engine.reduced_motion {
                self.fade.set_reduced_motion(reduced);
            }
            let node = self.child.layout(engine, ctx);
            // The node is the child's (already retained): nothing here asks for a new layout.
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            // Hover and focus change the schedule; only an event that
            // changed this state, or that the anchor answered, marks. Before,
            // every event (each pointer move over the anchor) marked.
            let inside = rect.contains_point(event.client_x, event.client_y);
            let before = (self.shown, self.pending.is_some());
            let state = (self.hovered, self.focused, self.suppressed);
            match event.kind {
                DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                    if inside && !self.hovered {
                        self.hovered = true;
                        self.schedule();
                    } else if !inside && self.hovered {
                        self.hovered = false;
                        self.suppressed = false;
                        self.dismiss();
                    }
                }
                DomEventKind::PointerLeave | DomEventKind::PointerCancel => {
                    self.hovered = false;
                    self.suppressed = false;
                    self.dismiss();
                }
                DomEventKind::PointerDown { .. } if inside => {
                    self.suppressed = true;
                    self.dismiss();
                }
                DomEventKind::Focus => {
                    self.focused = true;
                    self.schedule();
                }
                DomEventKind::Blur => {
                    self.focused = false;
                    self.suppressed = false;
                    self.dismiss();
                }
                _ if key_code(event) == Some(KEY_ESCAPE) && (self.shown || self.pending.is_some()) => {
                    self.suppressed = true;
                    self.dismiss();
                    self.retained.mark(Dirty::TICK | Dirty::PAINT);
                    return EventResponse::Consumed;
                }
                _ => {}
            }
            let response = self.child.handle_event(event, rect);
            let changed = before != (self.shown, self.pending.is_some())
                || state != (self.hovered, self.focused, self.suppressed);
            if changed {
                self.retained.mark(Dirty::TICK | Dirty::PAINT);
            } else if response != EventResponse::Ignored {
                // The anchor is drawn through this widget's paint.
                self.retained.mark(Dirty::PAINT);
            }
            // Showing or hiding repaints. A delay that starts on a conductor
            // timer changes nothing visible yet (the timer wakes the widget); one
            // without a timer needs the host to tick it.
            let shown_changed = before.0 != self.shown;
            let unarmed_wait =
                before.1 != self.pending.is_some() && self.pending.as_ref().is_some_and(|p| !p.armed);
            if response == EventResponse::Ignored && (shown_changed || unarmed_wait) {
                EventResponse::Handled
            } else {
                response
            }
        }

        fn overlay_uses_window_viewport(&self) -> bool {
            true
        }

        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.child.render_overlay(rect, clip, theme, out);
            if !self.painting() {
                return;
            }
            let (container, _, _) = self.colors(theme.scheme());
            let t = self.tooltip_rect(rect, clip);
            self.placed.set(t);
            let radius = if self.is_rich() { 12.0 } else { 4.0 };
            let mut p = shape(t, clip, [radius; 4], container, Argb::TRANSPARENT, 0.0);
            if self.is_rich() {
                p = p.with_elevation(Elevation::Level2);
            }
            iron_controls::widget_kit::popup_surface::apply(theme, &mut p);
            out.push(p);
        }

        fn render_overlay_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            self.child.render_overlay_text(rect, clip, theme, out);
            if !self.painting() {
                return;
            }
            let (_, title_color, text_color) = self.colors(theme.scheme());
            // On the app's popup surface a plain tooltip is no longer on
            // the inverse colour; its text follows.
            let (title_color, text_color) = if self.is_rich() {
                (title_color, text_color)
            } else {
                use iron_controls::widget_kit::popup_surface::text_on_inverse;
                let faded =
                    |default: Argb| text_on_inverse(theme, default).with_alpha(default.a());
                (faded(title_color), faded(text_color))
            };
            let layout = self.measure();
            let t = self.place(rect, clip, layout.width, layout.height);
            let text_clip = clip.intersect(t).to_array();
            let m = self.metrics;
            if self.is_rich() {
                let body = m.type_style(TypeRole::BodyMedium);
                let title_style = m.type_style(TypeRole::TitleSmall);
                let line = body.line_height;
                let mut y = t.y + 12.0;
                if let Some(title) = layout.title {
                    let title_line = title_style.line_height;
                    out.push(TextDrawCommand::styled(
                        title,
                        t.x + 16.0,
                        y + title_line * 0.5 + baseline_offset(title_style.size),
                        &title_style,
                        title_color.to_linear_f32_rgba(),
                        text_clip,
                    ));
                    y += title_line + 4.0;
                }
                for l in layout.lines {
                    out.push(TextDrawCommand::styled(
                        l,
                        t.x + 16.0,
                        y + line * 0.5 + baseline_offset(body.size),
                        &body,
                        text_color.to_linear_f32_rgba(),
                        text_clip,
                    ));
                    y += line;
                }
            } else {
                let style = m.type_style(TypeRole::BodySmall);
                let line = style.line_height;
                let top = t.y + (t.height - layout.lines.len() as f32 * line) * 0.5;
                for (i, l) in layout.lines.into_iter().enumerate() {
                    out.push(TextDrawCommand::styled(
                        l,
                        t.x + 8.0,
                        top + (i as f32 + 0.5) * line + baseline_offset(style.size),
                        &style,
                        text_color.to_linear_f32_rgba(),
                        text_clip,
                    ));
                }
            }
        }

        fn set_reduced_motion(&mut self, reduced: bool) {
            self.fade.set_reduced_motion(reduced);
            self.child.set_reduced_motion(reduced);
            self.retained.mark(Dirty::TICK);
        }

        fn tick(&mut self, dt: f32) -> bool {
            let mut waiting = false;
            if let Some(pending) = &self.pending {
                let elapsed = Clock::current().now().saturating_sub(pending.since);
                if elapsed >= self.delay_duration() {
                    self.show();
                } else {
                    // Only without a timer does the delay need ticking.
                    waiting = !pending.armed;
                }
            }
            let fading = self.fade.tick(dt);
            let child = iron_engine_core::core::widget::tick_child(self.child.as_mut(), dt);
            waiting || fading || child
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let mut node = self.child.accessible_node(rect)?;
            let text = self.content.description();
            node.description = Some(match node.description.take() {
                Some(existing) if !existing.is_empty() && existing != text => {
                    format!("{existing}; {text}")
                }
                _ => text,
            });
            Some(node)
        }

        fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
            let mut nodes = self.child.virtual_accessibility_nodes(rect);
            if self.shown {
                // Uses the rectangle actually placed in the last paint;
                // before any paint, falls back to placement without a viewport limit.
                let bounds = if self.placed.get() == LayoutRect::default() {
                    let layout = self.measure();
                    self.place(rect, rect, layout.width, layout.height)
                } else {
                    self.placed.get()
                };
                nodes.push(
                    AccessibleNode::new(self.tooltip_id, AccessibilityRole::Tooltip, bounds)
                        .with_label(self.content.description()),
                );
            }
            nodes
        }
    }
}

impl Md3TooltipBox {
    with_max_width_builder!(
        /// The widest the tooltip gets, in dp. The default is 200 for a
        /// plain tooltip and 320 for a rich one; `None` lets the text run on
        /// one line.
        themed field max_width, default |this| if this.is_rich() {
            RICH_TOOLTIP_MAX_WIDTH_DP
        } else {
            PLAIN_TOOLTIP_MAX_WIDTH_DP
        }
    );
}

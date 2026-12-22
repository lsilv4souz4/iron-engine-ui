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
//!
//! ## Rich tooltip with actions
//!
//! [`TooltipContent::with_action`] adds up to two text buttons
//! ([`RICH_TOOLTIP_MAX_ACTIONS`], built from `Md3Button` with the text
//! variant) under the text of a rich tooltip. The tooltip is then a light
//! non-modal dialog: it is drawn by an `Md3Popover` on the same surface
//! (`Popover` slot), its role is `Dialog`, named by the title (the text
//! when there is no title), and the anchor publishes `has_popup = Dialog`.
//! A plain tooltip, and a rich one without actions, keep the `Tooltip`
//! role.
//!
//! - **Pointer.** Moving from the anchor onto the tooltip does not close it:
//!   the anchor, the tooltip and the gap between them count as one hover
//!   area. Moving out of that area closes it, unless it is persistent or the
//!   focus is inside it.
//! - **Keyboard.** Opening never moves the focus. While it is shown, Tab
//!   from the anchor moves into the actions (they follow the anchor in the
//!   Tab order, as the content of a disclosure does: WAI-ARIA keeps focusable
//!   content out of a `tooltip` role, so the surface becomes a non-modal
//!   dialog). Tab past the last action closes the tooltip and puts the focus
//!   back on the anchor; the next Tab continues the page order. Escape, on
//!   the anchor or inside the tooltip, closes it and returns the focus to
//!   the anchor.
//! - **Closing.** An action closes the tooltip before its callback runs.
//!   Escape, a press outside (light dismiss), and the focus leaving both the
//!   anchor and the tooltip close it too.
//!
//! ## Persistent tooltip
//!
//! [`Md3TooltipBox::with_persistent`] keeps a shown tooltip open when the
//! pointer leaves (MD3 persistent tooltips). It closes on an action, Escape,
//! a press outside it, or when the anchor loses the focus (to anywhere but
//! the tooltip).

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::popover::{Md3Popover, PopoverController, PopoverTrigger};
use iron_controls::popup_host::POPUP_Z;
use iron_controls::text::Md3Text;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_controls::widget_kit::style::{paint_surface, resolve, StyleOverride};
use md3_design::app_style::StyleSlot;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;

use std::sync::Arc;
use std::time::Duration;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::{watch_outside_press, WidgetHitBox};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::{ComponentMetrics, TooltipBoxMetrics};

use super::expressive_support::{
    key_code, styled_text_width, with_opacity, ExpressiveSpring, KEY_ESCAPE,
};

/// Hover or focus time before the tooltip appears (seconds).
pub const TOOLTIP_SHOW_DELAY: f32 = 0.5;
/// Maximum width of the rich tooltip in the built-in Material 3 theme, in dp.
/// The tooltip itself reads the width from the theme's `tooltip_box` group.
pub const RICH_TOOLTIP_MAX_WIDTH_DP: f32 = 320.0;
/// The wrap width of a tooltip without a limit (`with_max_width(None)`):
/// wider than any window, so the text wraps only at its own breaks.
const UNLIMITED_WIDTH_DP: f32 = 100_000.0;

/// The most actions a rich tooltip shows (MD3: one or two text buttons).
pub const RICH_TOOLTIP_MAX_ACTIONS: usize = 2;

/// A text button of a rich tooltip ([`TooltipContent::with_action`]).
#[derive(Clone)]
pub struct TooltipAction {
    label: String,
    on_click: Rc<dyn Fn()>,
}

impl TooltipAction {
    /// Creates an action with its label and the callback a click runs
    /// (after the tooltip closes).
    pub fn new(label: impl Into<String>, on_click: impl Fn() + 'static) -> Self {
        Self {
            label: label.into(),
            on_click: Rc::new(on_click),
        }
    }

    /// The button's label.
    pub fn label(&self) -> &str {
        &self.label
    }
}

impl std::fmt::Debug for TooltipAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TooltipAction")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// Two actions are equal with the same label and the same callback.
impl PartialEq for TooltipAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && Rc::ptr_eq(&self.on_click, &other.on_click)
    }
}

impl Eq for TooltipAction {}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Content shown by the tooltip.
pub enum TooltipContent {
    /// Short label on an inverse surface.
    Plain(String),
    /// Optional subhead, supporting text and up to two actions on a surface
    /// container.
    Rich {
        /// Optional subhead.
        title: Option<String>,
        /// Supporting text.
        text: String,
        /// Text buttons under the text (at most
        /// [`RICH_TOOLTIP_MAX_ACTIONS`]); with any, the tooltip is a
        /// non-modal dialog the keyboard can enter (see the module).
        actions: Vec<TooltipAction>,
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
            actions: Vec::new(),
        }
    }

    /// Adds a text button to a rich tooltip. A click closes the tooltip,
    /// then runs `on_click`. A plain tooltip has no actions (MD3), and a
    /// rich one keeps the first [`RICH_TOOLTIP_MAX_ACTIONS`]: the call is
    /// ignored past them.
    /// ```
    /// use iron_components::widgets::tooltip::TooltipContent;
    ///
    /// let content = TooltipContent::rich(Some("Sync".into()), "Files are synced hourly.")
    ///     .with_action("Learn more", || {})
    ///     .with_action("Sync now", || {});
    /// assert_eq!(content.actions().len(), 2);
    /// ```
    #[must_use]
    pub fn with_action(mut self, label: impl Into<String>, on_click: impl Fn() + 'static) -> Self {
        if let Self::Rich { actions, .. } = &mut self {
            if actions.len() < RICH_TOOLTIP_MAX_ACTIONS {
                actions.push(TooltipAction::new(label, on_click));
            }
        }
        self
    }

    /// The actions of a rich tooltip (empty for a plain one).
    pub fn actions(&self) -> &[TooltipAction] {
        match self {
            Self::Plain(_) => &[],
            Self::Rich { actions, .. } => actions,
        }
    }

    /// Text exposed as the anchor's accessible description.
    pub fn description(&self) -> String {
        match self {
            Self::Plain(text)
            | Self::Rich {
                title: None, text, ..
            } => text.clone(),
            Self::Rich {
                title: Some(title),
                text,
                ..
            } => format!("{title}. {text}"),
        }
    }

    /// The accessible name of the dialog a tooltip with actions becomes:
    /// the title, or the text without one.
    fn dialog_label(&self) -> String {
        match self {
            Self::Rich {
                title: Some(title), ..
            } if !title.is_empty() => title.clone(),
            Self::Plain(text) | Self::Rich { text, .. } => text.clone(),
        }
    }
}

/// The anchor inside the popover of a tooltip with actions.
#[derive(Debug)]
struct TooltipAnchor {
    inner: Box<dyn Widget>,
}

impl Widget for TooltipAnchor {
    iron_engine_core::delegate_widget! {
        inner;
    }
}

/// The popover that draws a tooltip with actions.
type TipPopover = Md3Popover<TooltipAnchor>;

/// Smallest rectangle holding `a` and `b`.
fn union(a: LayoutRect, b: LayoutRect) -> LayoutRect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    LayoutRect::new(
        x,
        y,
        (a.x + a.width).max(b.x + b.width) - x,
        (a.y + a.height).max(b.y + b.height) - y,
    )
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
    /// Theme sizes the popover with actions was last built for.
    built_with: TooltipBoxMetrics,
    /// Text direction.
    rtl: bool,
    tooltip_id: WidgetId,
    /// Last rectangle placed on screen (used by the accessibility node).
    placed: std::cell::Cell<LayoutRect>,
    /// The layout is the child's; the mark only records state changes
    /// (show, hide, schedule) that request a tick or a repaint.
    retained: Retained,
    /// Per-instance changes over the theme's slot of the tooltip surface
    /// (`Tooltip`, or `Popover` for a rich tooltip).
    style: StyleOverride,
    /// Stays open when the pointer leaves ([`Self::with_persistent`]).
    persistent: bool,
    /// Opens and closes the popover of a tooltip with actions.
    controller: PopoverController,
    /// The popover around the anchor must be built (or taken down) for the
    /// current content at the next layout.
    rebuild: bool,
    /// Ids of the action buttons, in order.
    action_ids: Vec<WidgetId>,
    /// Id of the popover surface (the dialog node).
    surface_id: Option<WidgetId>,
    /// The keyboard focus is on an action (or the surface).
    content_focused: bool,
    /// The last part of the tooltip that had the focus.
    last_content_focus: Option<WidgetId>,
    /// The focus left the anchor or the tooltip: `tick` decides whether
    /// it left both (the focus event of the new owner comes after the blur).
    focus_check: bool,
    /// The anchor's rectangle in the last paint (an event may carry
    /// another rectangle, such as the area of an outside-press watch).
    anchor_rect: Cell<LayoutRect>,
}

impl std::fmt::Debug for Md3TooltipBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TooltipBox")
            .field("child", &self.child)
            .field("content", &self.content)
            .field("delay", &self.delay)
            .field("pending", &self.pending)
            .field("shown", &self.shown)
            .field("persistent", &self.persistent)
            .finish_non_exhaustive()
    }
}

impl Md3TooltipBox {
    /// Creates a tooltip anchored to the `anchor` widget with the given content.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(anchor: impl Widget + 'static, content: TooltipContent) -> Self {
        Self::from_box(Box::new(anchor), content)
    }

    /// Same as `new`, but takes the anchor widget already in a `Box`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(anchor: Box<dyn Widget>, content: TooltipContent) -> Self {
        let rebuild = !content.actions().is_empty();
        Self {
            persistent: false,
            controller: PopoverController::new(),
            rebuild,
            action_ids: Vec::new(),
            surface_id: None,
            content_focused: false,
            last_content_focus: None,
            focus_check: false,
            anchor_rect: Cell::new(LayoutRect::default()),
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
            built_with: ComponentMetrics::MATERIAL3.tooltip_box,
            rtl: false,
            tooltip_id: WidgetId::next(),
            placed: std::cell::Cell::new(LayoutRect::default()),
            retained: Retained::new(),
            style: StyleOverride::NONE,
        }
    }

    /// Explicit changes over the theme's `Tooltip` slot (`Popover` for a rich
    /// tooltip) for this component
    /// (corner, fill, border, material, elevation).
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.style
    }
    /// Per-instance style: what it sets replaces the theme's value for
    /// this component only; the rest follows the theme. The surface has
    /// no interaction state: state patches in `style` change nothing.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.style = style;
        self
    }
    /// Changes the per-instance style and repaints, only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.style != style {
            self.style = style;
            // The popover of a tooltip with actions takes the new style.
            self.rebuild |= self.has_actions();
            self.retained.mark(
                iron_engine_core::core::dirty::Dirty::LAYOUT
                    | iron_engine_core::core::dirty::Dirty::PAINT,
            );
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

    /// Replaces the tooltip content. Actions that change rebuild the
    /// tooltip's buttons at the next layout.
    pub fn set_content(&mut self, content: TooltipContent) {
        if content.actions() != self.content.actions() || self.has_actions() {
            self.rebuild = true;
            self.retained.mark(Dirty::LAYOUT);
        }
        self.content = content;
        self.retained.mark(Dirty::PAINT);
    }

    /// Keeps a shown tooltip open when the pointer leaves: it closes on an
    /// action, Escape, a press outside it, or when the anchor loses the
    /// focus to anything but the tooltip. Default `false`.
    #[must_use]
    pub fn with_persistent(mut self, persistent: bool) -> Self {
        self.persistent = persistent;
        self
    }

    /// Changes whether a shown tooltip stays when the pointer leaves.
    pub fn set_persistent(&mut self, persistent: bool) {
        self.persistent = persistent;
    }

    /// Whether a shown tooltip stays when the pointer leaves
    /// ([`Self::with_persistent`]).
    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    /// Ids of the action buttons of a rich tooltip, in order (empty before
    /// the first layout and without actions).
    pub fn action_ids(&self) -> &[WidgetId] {
        &self.action_ids
    }

    /// Anchor widget of the tooltip.
    pub fn child(&self) -> &dyn Widget {
        match self.popover() {
            Some(popover) => popover.anchor().inner.as_ref(),
            None => self.child.as_ref(),
        }
    }

    /// The tooltip has actions: a popover draws it.
    fn has_actions(&self) -> bool {
        !self.content.actions().is_empty()
    }

    fn popover(&self) -> Option<&TipPopover> {
        self.child.downcast_ref::<TipPopover>()
    }

    /// Builds the popover around the anchor for the actions of the
    /// content, or takes it down without actions.
    fn rebuild_popover(&mut self) {
        self.rebuild = false;
        let placeholder: Box<dyn Widget> = Box::new(FlexContainer::new(FlexDivStyle::col()));
        let mut held = std::mem::replace(&mut self.child, placeholder);
        let anchor = if held.downcast_ref::<TipPopover>().is_some() {
            held.downcast_mut::<TipPopover>()
                .map(|popover| {
                    std::mem::replace(
                        &mut popover.anchor_mut().inner,
                        Box::new(FlexContainer::new(FlexDivStyle::col())),
                    )
                })
                .unwrap_or(held)
        } else {
            held
        };
        self.action_ids.clear();
        self.surface_id = None;
        self.content_focused = false;
        let TooltipContent::Rich {
            title,
            text,
            actions,
        } = &self.content
        else {
            self.child = anchor;
            return;
        };
        if actions.is_empty() {
            self.child = anchor;
            return;
        }
        let mut body = FlexContainer::new(FlexDivStyle::col().with_gap(4.0));
        if let Some(title) = title.as_ref().filter(|t| !t.is_empty()) {
            body.add_child(
                Md3Text::new(title.clone())
                    .with_role(TypeRole::TitleSmall)
                    .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
            );
        }
        body.add_child(
            Md3Text::new(text.clone())
                .with_role(TypeRole::BodyMedium)
                .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
        );
        let mut row = FlexContainer::new(FlexDivStyle::row().with_gap(8.0));
        for action in actions {
            let on_click = action.on_click.clone();
            let controller = self.controller.clone();
            let button = Md3Button::new(action.label.clone(), ButtonVariant::Text).with_on_click(
                move || {
                    controller.close();
                    on_click();
                },
            );
            self.action_ids.push(button.id);
            row.add_child(button);
        }
        body.add_child(row);
        let popover = Md3Popover::from_boxed(TooltipAnchor { inner: anchor }, Box::new(body))
            .with_trigger(PopoverTrigger::Manual)
            .with_own_controller(self.controller.clone())
            .with_focus_on_open(false)
            .with_placement(
                Anchored::TOOLTIP.with_offset(self.metrics.components().tooltip_box.spacing),
            )
            .with_max_width(self.effective_max_width())
            .with_style(self.style)
            .with_label(self.content.dialog_label());
        self.surface_id = Some(popover.surface_id());
        let mut popover: Box<dyn Widget> = Box::new(popover);
        if let Some(wake) = self.wake.clone() {
            popover.set_wakeup_notifier(wake);
        }
        self.child = popover;
    }

    /// `id` is a part of the tooltip with actions (a button or the surface).
    fn owns_content(&self, id: WidgetId) -> bool {
        self.surface_id == Some(id) || self.action_ids.contains(&id)
    }

    /// The anchor's rectangle: the one of the last paint while shown
    /// (an event may carry another rectangle).
    fn anchor_rect(&self, rect: LayoutRect) -> LayoutRect {
        let painted = self.anchor_rect.get();
        if self.shown && painted.width > 0.0 {
            painted
        } else {
            rect
        }
    }

    /// The anchor, the tooltip and the gap between them: moving inside it
    /// keeps the tooltip.
    fn hover_area(&self, anchor: LayoutRect) -> LayoutRect {
        if !self.shown {
            return anchor;
        }
        let tip = match self.popover() {
            Some(popover) => popover.placement().rect,
            None => self.placed.get(),
        };
        if tip.width <= 0.0 {
            anchor
        } else {
            union(anchor, tip)
        }
    }

    /// A shown tooltip that the pointer leaving does not close: persistent,
    /// or with the focus inside it.
    fn stays_open(&self) -> bool {
        self.shown && (self.persistent || self.content_focused)
    }

    /// The popover closed itself (Escape inside it, a press outside, an
    /// action): the tooltip follows and stays down until the pointer leaves
    /// or the anchor loses the focus.
    fn follow_popover(&mut self) {
        if self.has_actions() && self.shown && !self.controller.is_open() {
            self.shown = false;
            self.pending = None;
            self.suppressed = true;
            self.fade.set_target(0.0);
            self.retained.mark(Dirty::TICK | Dirty::PAINT);
        }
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
        if self.has_actions() {
            self.controller.open();
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// Hides the tooltip and cancels a pending show.
    pub fn dismiss(&mut self) {
        self.pending = None;
        self.shown = false;
        self.focus_check = false;
        self.fade.set_target(0.0);
        self.controller.close();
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
            TooltipContent::Rich { title, text, .. } => {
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
        let rule = Anchored::TOOLTIP.with_offset(self.metrics.components().tooltip_box.spacing);
        let mut placed = rule.resolve(rect, (w, h), viewport, self.rtl).rect;
        // `measure` already limits the width; keep the measured size.
        placed.width = w;
        placed.height = h;
        placed
    }

    fn colors(&self, s: &DynamicScheme) -> (Argb, Argb) {
        let v = self.fade.value().clamp(0.0, 1.0);
        let (title, text) = if self.is_rich() {
            (s.on_surface_variant, s.on_surface_variant)
        } else {
            (s.inverse_on_surface, s.inverse_on_surface)
        };
        (with_opacity(title, v), with_opacity(text, v))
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
            // The springs of the theme (and of a `ThemeScope`).
            self.fade.set_motion(&ctx.motion);
            self.metrics = ctx.ui_metrics;
            let theme = self.metrics.components().tooltip_box;
            if self.built_with != theme {
                // The popover of a tooltip with actions keeps the spacing and
                // the width it was built with.
                self.built_with = theme;
                self.rebuild |= self.has_actions();
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
            self.rtl = ctx.is_rtl();
            if let Some(reduced) = engine.reduced_motion {
                self.fade.set_reduced_motion(reduced);
            }
            if self.rebuild {
                self.rebuild_popover();
            }
            let node = self.child.laid_out(engine, ctx);
            // The node is the child's (already retained): nothing here asks for a new layout.
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            // Hover and focus change the schedule; only an event that
            // changed this state, or that the anchor answered, marks. Before,
            // every event (each pointer move over the anchor) marked.
            let anchor = self.anchor_rect(rect);
            let inside = anchor.contains_point(event.client_x, event.client_y);
            let in_area = self
                .hover_area(anchor)
                .contains_point(event.client_x, event.client_y);
            let before = (self.shown, self.pending.is_some());
            let state = (self.hovered, self.focused, self.suppressed);
            match event.kind {
                DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                    if inside && !self.hovered {
                        self.hovered = true;
                        self.schedule();
                    } else if !in_area && self.hovered {
                        self.hovered = false;
                        self.suppressed = false;
                        if !self.stays_open() {
                            self.dismiss();
                        }
                    }
                }
                // A leave carries no position: with actions, the pointer may
                // be on the tooltip. The light-dismiss box of the popover,
                // which is the anchor's, gets the next move when it is not,
                // and that move decides.
                DomEventKind::PointerLeave if self.shown && self.has_actions() => {}
                DomEventKind::PointerLeave | DomEventKind::PointerCancel => {
                    self.hovered = false;
                    self.suppressed = false;
                    if !self.stays_open() {
                        self.dismiss();
                    }
                }
                DomEventKind::PointerDown { .. } if inside => {
                    self.suppressed = true;
                    self.dismiss();
                }
                // A press outside a persistent tooltip and its anchor (its
                // outside-press watch) closes it; the press itself goes on
                // to what is under the pointer.
                DomEventKind::PointerDownOutside { .. } => {
                    if self.shown && self.persistent && !self.has_actions() {
                        self.hovered = false;
                        self.dismiss();
                        self.retained.mark(Dirty::TICK | Dirty::PAINT);
                        return EventResponse::Handled;
                    }
                    return EventResponse::Ignored;
                }
                DomEventKind::Focus => {
                    self.focused = true;
                    self.focus_check = false;
                    // Tab past the last action wraps to the anchor: the
                    // tooltip closes and the next Tab goes on with the page.
                    let from_last = self.last_content_focus.take().is_some_and(|id| {
                        !self.content_focused && self.action_ids.last() == Some(&id)
                    });
                    if from_last && self.shown {
                        self.suppressed = true;
                        self.dismiss();
                    } else {
                        self.schedule();
                    }
                }
                DomEventKind::Blur => {
                    self.focused = false;
                    self.suppressed = false;
                    if self.shown && self.has_actions() {
                        // The focus may be moving into the tooltip (its
                        // focus event comes next): `tick` decides.
                        self.focus_check = true;
                    } else {
                        self.dismiss();
                    }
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
            self.follow_popover();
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

        /// Events for the anchor go through this wrapper's `handle_event`;
        /// those for the actions go to the popover, and the tooltip follows
        /// where the focus and the pointer went.
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            if target == self.id() {
                return self.handle_event(event, rect);
            }
            if !self.owns_content(target) {
                return self.child.dispatch_event_to_target(target, event, rect);
            }
            match event.kind {
                DomEventKind::Focus => {
                    self.content_focused = true;
                    self.last_content_focus = Some(target);
                    self.focus_check = false;
                }
                DomEventKind::Blur => {
                    self.content_focused = false;
                    self.focus_check = true;
                    self.retained.mark(Dirty::TICK);
                }
                // Leaving an action carries no position: the next move
                // lands on the tooltip or on the light-dismiss box (the
                // anchor's), and `handle_event` decides there.
                _ => {}
            }
            let response = self.child.dispatch_event_to_target(target, event, rect);
            self.follow_popover();
            self.retained.mark(Dirty::PAINT);
            response
        }

        /// A persistent tooltip without actions is non-modal: it never
        /// covers the window. It watches for a press outside the anchor and
        /// itself (which closes it and still reaches what is under the
        /// pointer), and its own surface takes the pointer so a press or
        /// hover on it does not fall through to the page below.
        fn collect_overlay_hit_boxes(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            hits: &mut Vec<WidgetHitBox>,
            boxes: &mut LayoutBoxes,
        ) {
            self.anchor_rect.set(rect);
            self.child.collect_overlay_hit_boxes(rect, clip, hits, boxes);
            if self.shown && self.persistent && !self.has_actions() {
                let tip = self.tooltip_rect(rect, clip);
                watch_outside_press(self.id(), rect);
                watch_outside_press(self.id(), tip);
                hits.push(WidgetHitBox {
                    geometry: None,
                    id: self.tooltip_id,
                    rect: tip,
                    clip,
                    z_layer: POPUP_Z,
                    is_focusable: false,
                });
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
            self.anchor_rect.set(rect);
            // With actions, the popover draws the tooltip.
            if !self.painting() || self.has_actions() {
                return;
            }
            let t = self.tooltip_rect(rect, clip);
            self.placed.set(t);
            let slot = if self.is_rich() {
                StyleSlot::Popover
            } else {
                StyleSlot::Tooltip
            };
            let r = resolve(theme, slot, &self.style, t.height);
            let fade = self.fade.value().clamp(0.0, 1.0);
            out.push(paint_surface(theme, &r, t, clip, fade));
        }

        fn render_overlay_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            self.child.render_overlay_text(rect, clip, theme, out);
            if !self.painting() || self.has_actions() {
                return;
            }
            let (title_color, text_color) = self.colors(theme.scheme());
            // A plain tooltip reads its text color from the resolved fill of
            // its slot, so a themed fill keeps the text readable.
            let (title_color, text_color) = if self.is_rich() {
                (title_color, text_color)
            } else {
                let on = resolve(theme, StyleSlot::Tooltip, &self.style, 0.0).on_fill;
                let faded = |default: Argb| on.with_alpha(default.a());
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
            // The focus left the anchor or the tooltip; by now the new owner
            // has its focus event. Gone from both, the tooltip closes (a
            // non-persistent one the pointer still holds stays).
            if std::mem::take(&mut self.focus_check)
                && self.shown
                && !self.focused
                && !self.content_focused
                && (self.persistent || !self.hovered)
            {
                self.dismiss();
            }
            let fading = self.fade.tick(dt);
            let child = iron_engine_core::core::widget::tick_child(self.child.as_mut(), dt);
            self.follow_popover();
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
            // With actions the popover's surface is the node: a non-modal
            // `Dialog` named by the title.
            if self.shown && !self.has_actions() {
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
            this.metrics.components().tooltip_box.rich_max_width
        } else {
            this.metrics.components().tooltip_box.plain_max_width
        }
    );
}

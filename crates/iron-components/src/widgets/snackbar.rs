//! # Material 3 snackbar
//!
//! `SnackbarController` keeps the message queue; `Md3Snackbar` shows the
//! current one, with an optional action and close button.
//!
//! The duration is a **conductor timer** (`MainHandle::run_after`),
//! not a sum of frame `dt`s: while the message sits on screen the
//! host sleeps until the deadline (zero frames) and `tick` only returns `true` during the
//! enter and exit springs. At the deadline the timer ends the message
//! (`TimedOut`), the `changed` signal wakes the widget and the exit animates. Elapsed
//! time comes from the conductor clock (`Clock`, virtual under
//! `TestRuntime`). Without a host (no `current_main_handle`, as in standalone
//! widget tests) nobody wakes the widget: there, and only there, `tick` stays
//! active while the message has a deadline and checks the clock on every frame.
//!
//! `SnackbarController` is a compatible facade over
//! [`NotificationController`]
//! (one visible, at the bottom and centered); queue, deadlines and results come from it. The
//! clock is the conductor's (`Clock`, virtual under `TestRuntime`).

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use iron_engine_core::core::dirty::{Dirty, Retained};

use super::notifications::{
    LocalListenerGuard, Notification, NotificationController, NotificationDuration, NotificationId,
    NotificationResult, ToastPosition,
};

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;
use md3_icons::Md3IconPaths;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleLive, AccessibleNode};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::core::{
    graph::Signal,
    reactive::{DisposableSubscription, WidgetWakeBinding},
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect, TextMeasure};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    is_activation_key, key_code, shape, state_layer, styled_text_width, with_opacity,
    ExpressiveSpring, InteractionFlags, KEY_ESCAPE,
};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::StyleOverride;
use md3_design::app_style::{InteractionState, StyleSlot};

type ResultCallback = Rc<dyn Fn(&SnackbarMessage, SnackbarResult)>;

const CLOSE_ICON: u32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// Display time of a snackbar message.
pub enum SnackbarDuration {
    /// 4 seconds.
    #[default]
    Short,
    /// 10 seconds.
    Long,
    /// Stays until dismissed or its action is performed.
    Indefinite,
    /// Explicit duration in seconds (non-finite or non-positive means Indefinite).
    Seconds(f32),
}

impl SnackbarDuration {
    /// Duration in seconds, or `None` when the message stays until dismissed.
    pub fn seconds(self) -> Option<f32> {
        match self {
            Self::Short => Some(4.0),
            Self::Long => Some(10.0),
            Self::Indefinite => None,
            Self::Seconds(s) => (s.is_finite() && s > 0.0).then_some(s),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Reason why the message stopped being shown.
pub enum SnackbarResult {
    /// The user triggered the action of the message.
    ActionPerformed,
    /// The message was dismissed.
    Dismissed,
    /// The display time ended.
    TimedOut,
}

#[derive(Debug, Clone, PartialEq)]
/// Snackbar message, with text, optional action and duration.
pub struct SnackbarMessage {
    /// Text of the message.
    pub text: String,
    /// Label of the optional action.
    pub action_label: Option<String>,
    /// Indicates whether the message offers a dismiss action.
    pub with_dismiss_action: bool,
    duration: Option<SnackbarDuration>,
}

impl SnackbarMessage {
    /// Creates a message with the given text.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            action_label: None,
            with_dismiss_action: false,
            duration: None,
        }
    }

    /// Sets the action label of the message (builder).
    pub fn with_action(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    /// Adds the trailing close (X) button.
    pub fn with_dismiss_action(mut self) -> Self {
        self.with_dismiss_action = true;
        self
    }

    /// Sets the display duration (builder).
    pub fn with_duration(mut self, duration: SnackbarDuration) -> Self {
        self.duration = Some(duration);
        self
    }

    /// As in Compose: Short without an action, Indefinite with one, unless set.
    pub fn duration(&self) -> SnackbarDuration {
        self.duration.unwrap_or(if self.action_label.is_some() {
            SnackbarDuration::Indefinite
        } else {
            SnackbarDuration::Short
        })
    }

    fn is_interactive(&self) -> bool {
        self.action_label.is_some() || self.with_dismiss_action
    }
}

/// Local state (UI thread) of the facade: messages by notification id,
/// result callback and the generation the widget follows.
struct Facade {
    messages: RefCell<HashMap<NotificationId, SnackbarMessage>>,
    on_result: RefCell<Option<ResultCallback>>,
    generation: Cell<u64>,
    listener: RefCell<Option<LocalListenerGuard>>,
}

/// Shared UI-thread message queue. Worker code must reach it through the
/// host task queue; `show` wakes bound snackbars.
///
/// Facade over a [`NotificationController`] with one visible,
/// at the bottom and centered. The queue, the deadlines (`MainHandle::run_after`, with the
/// clock fallback in `tick` without a host) and the results come from the
/// controller; the M3 snackbar visual stays in [`Md3Snackbar`].
#[derive(Clone)]
pub struct SnackbarController {
    core: NotificationController,
    facade: Rc<Facade>,
    changed: Signal<()>,
}

impl std::fmt::Debug for SnackbarController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnackbarController")
            .field("current", &self.current())
            .field("queued", &self.queued())
            .finish_non_exhaustive()
    }
}

fn map_result(result: NotificationResult) -> SnackbarResult {
    match result {
        NotificationResult::ActionPerformed => SnackbarResult::ActionPerformed,
        NotificationResult::TimedOut => SnackbarResult::TimedOut,
        NotificationResult::Dismissed | NotificationResult::Cleared => SnackbarResult::Dismissed,
    }
}

impl Default for SnackbarController {
    fn default() -> Self {
        let core = NotificationController::new()
            .with_max_visible(1)
            .with_position(ToastPosition::BottomCenter);
        let facade = Rc::new(Facade {
            messages: RefCell::new(HashMap::new()),
            on_result: RefCell::new(None),
            generation: Cell::new(0),
            listener: RefCell::new(None),
        });
        let changed = Signal::new(());
        let weak: Weak<Facade> = Rc::downgrade(&facade);
        let signal = changed;
        let guard = core.add_local_listener(Rc::new(move |event| {
            let Some(facade) = weak.upgrade() else {
                return;
            };
            match event {
                Some((active, result)) => {
                    let message = facade.messages.borrow_mut().remove(&active.id);
                    facade.generation.set(facade.generation.get() + 1);
                    // A message ended (a timer, an action): the
                    // snackbars that follow `changed` are told (and marked),
                    // so one resting on screen may be idle.
                    signal.set(());
                    let callback = facade.on_result.borrow().clone();
                    if let (Some(message), Some(cb)) = (message, callback) {
                        cb(&message, map_result(result));
                    }
                }
                None => signal.set(()),
            }
        }));
        *facade.listener.borrow_mut() = Some(guard);
        Self {
            core,
            facade,
            changed,
        }
    }
}

impl SnackbarController {
    /// Creates a controller with no messages in the queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Notification controller behind this facade.
    pub fn notifications(&self) -> &NotificationController {
        &self.core
    }

    /// Called once per finished message (action, dismissal or timeout).
    pub fn set_on_result(&self, callback: impl Fn(&SnackbarMessage, SnackbarResult) + 'static) {
        *self.facade.on_result.borrow_mut() = Some(Rc::new(callback));
    }

    /// Shows `message` now, or queues it behind the visible one.
    pub fn show(&self, message: SnackbarMessage) {
        // A duration too large to represent never times out.
        let duration = message
            .duration()
            .seconds()
            .and_then(|s| Duration::try_from_secs_f32(s).ok())
            .map_or(
                NotificationDuration::Indefinite,
                NotificationDuration::After,
            );
        let mut notification = Notification::new(message.text.clone()).with_duration(duration);
        notification.dismissible = message.with_dismiss_action;
        if let Some(label) = &message.action_label {
            notification = notification.with_action_label(label.clone());
        }
        let id = self.core.allocate_id();
        let idle = self.core.front().is_none();
        self.facade.messages.borrow_mut().insert(id, message);
        if idle {
            self.facade.generation.set(self.facade.generation.get() + 1);
        }
        self.core.show_as(id, notification);
    }

    /// A message is shown now, without cloning it (see
    /// [`current`](Self::current)).
    pub fn has_current(&self) -> bool {
        self.core
            .front()
            .is_some_and(|id| self.facade.messages.borrow().contains_key(&id))
    }

    /// Message currently shown, if any.
    pub fn current(&self) -> Option<SnackbarMessage> {
        let id = self.core.front()?;
        self.facade.messages.borrow().get(&id).cloned()
    }

    /// Number of messages waiting in the queue.
    pub fn queued(&self) -> usize {
        self.core.queued()
    }

    /// Seconds the current message has been visible, read from the clock
    /// (the conductor's: virtual under a `TestRuntime`); 0 without one.
    pub fn elapsed(&self) -> f32 {
        self.core
            .front()
            .and_then(|id| self.core.elapsed(id))
            .unwrap_or(0.0)
    }

    /// Dismisses the visible message (result `Dismissed`).
    pub fn dismiss(&self) {
        if let Some(id) = self.core.front() {
            self.core.dismiss(id);
        }
    }

    /// Performs the visible message's action (result `ActionPerformed`).
    pub fn perform_action(&self) {
        if let Some(id) = self.core.front() {
            self.core.perform_action(id);
        }
    }

    /// Registers a callback called on every change, returning a droppable subscription.
    pub fn subscribe_disposable(&self, callback: impl Fn() + 'static) -> DisposableSubscription {
        self.changed.subscribe_disposable(callback)
    }

    fn generation(&self) -> u64 {
        self.facade.generation.get()
    }

    /// Fallback without a host: no timer could be armed, so the widget polls
    /// the clock. True while the current message still waits for its
    /// timeout this way; false when a timer owns the deadline (or none).
    fn poll_timeout(&self) -> bool {
        self.core.poll_timeouts()
    }

    /// The current message waits for its timeout by polling (no host).
    fn polling(&self) -> bool {
        self.core.is_polling()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Action,
    Close,
}

/// Wrapped lines of a message: (width bits, generation, lines).
type LinesMemo = (u32, u64, std::rc::Rc<[String]>);

/// View of a [`SnackbarController`]. Collapses to zero height when idle.
pub struct Md3Snackbar {
    /// A limit of the app, over the one of the theme.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the snackbar.
    pub id: WidgetId,
    controller: SnackbarController,
    shown: Option<SnackbarMessage>,
    seen_generation: u64,
    visibility: ExpressiveSpring,
    focused: bool,
    hovered: Option<Part>,
    pressed: Option<Part>,
    action_id: WidgetId,
    close_id: WidgetId,
    wake: WidgetWakeBinding,
    /// Retained layout. The message arrives through the controller (outside the
    /// widget), so `layout_clean` also checks the seen generation.
    retained: Retained,
    strings: &'static UiStrings,
    /// Painted and touched on the overlay layer, above sheets and modals.
    overlay: bool,
    /// A change of the controller marks the snackbar (its tick reads
    /// it), so it may rest while a message stays on screen.
    _marks: DisposableSubscription,
    /// The message wrapped for a text width, with the generation it
    /// was wrapped for (`(width bits, generation, lines)`).
    lines_memo: std::cell::RefCell<Option<LinesMemo>>,
    /// Per-instance changes over the theme's `Snackbar` slot.
    style: StyleOverride,
    /// State style of the action and of the close button (the
    /// `ToolbarItem` slot).
    parts_fade: ItemFade<Part>,
}

impl std::fmt::Debug for Md3Snackbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Snackbar")
            .field("id", &self.id)
            .field("shown", &self.shown)
            .field("visibility", &self.visibility.value())
            .finish_non_exhaustive()
    }
}

impl Md3Snackbar {
    /// Creates the snackbar widget bound to the given controller.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(controller: SnackbarController) -> Self {
        let shown = controller.current();
        let visible = if shown.is_some() { 1.0 } else { 0.0 };
        let retained = Retained::new();
        let marks = {
            let flags = retained.handle();
            controller.subscribe_disposable(move || flags.mark(Dirty::TICK))
        };
        Self {
            max_width: None,
            motion_seen: Default::default(),
            metrics: Default::default(),
            id: WidgetId::next(),
            seen_generation: controller.generation(),
            controller,
            shown,
            visibility: ExpressiveSpring::new(visible, SpringPreset::DefaultEffects, 0.001),
            focused: false,
            hovered: None,
            pressed: None,
            action_id: WidgetId::next(),
            close_id: WidgetId::next(),
            wake: Default::default(),
            retained,
            strings: UiStrings::of(Locale::default()),
            overlay: false,
            _marks: marks,
            lines_memo: Default::default(),
            style: StyleOverride::NONE,
            parts_fade: ItemFade::default(),
        }
    }

    /// Explicit changes over the theme's `Snackbar` slot for this component
    /// (corner, fill, border, material, elevation).
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.style
    }
    /// Per-instance style: what it sets replaces the theme's value for
    /// this component only; the rest follows the theme. The surface has
    /// no interaction state: the state patches in `style` go to the action
    /// and to the close icon (`hovered`, `pressed`).
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.style = style;
        self
    }
    /// Changes the per-instance style and repaints, only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.style != style {
            self.style = style;
            self.retained.mark(
                iron_engine_core::core::dirty::Dirty::LAYOUT
                    | iron_engine_core::core::dirty::Dirty::PAINT,
            );
        }
    }

    /// The interaction state of the action or of the close button.
    fn part_state(&self, part: Part) -> InteractionState {
        InteractionState::REST
            .hovered(self.hovered == Some(part))
            .pressed(self.pressed == Some(part))
    }

    /// The part under the pointer or pressed, with its state.
    fn hot_part(&self) -> Option<(Part, InteractionState)> {
        let part = self.pressed.or(self.hovered)?;
        Some((part, self.part_state(part)))
    }

    /// The state style of a part `height` dp tall.
    fn part_mix(&self, theme: &ThemeManager, part: Part, height: f32) -> StateMix {
        self.parts_fade.mix(
            theme,
            StyleSlot::ToolbarItem,
            &self.style,
            height,
            part,
            || self.part_state(part),
        )
    }

    /// The color of the text or icon of a part: `base` (already faded by
    /// the visibility), or the content color of its state style.
    fn part_content(&self, theme: &ThemeManager, part: Part, height: f32, base: Argb) -> Argb {
        let mix = self.part_mix(theme, part, height);
        if mix.is_empty() {
            return base;
        }
        let styled = mix.content(base.with_alpha(255));
        if styled == base.with_alpha(255) {
            base
        } else {
            with_opacity(styled, self.visibility())
        }
    }

    /// Paints the message (and takes its taps) on the overlay layer,
    /// above open sheets, their scrim and modal dialogs, as Material places
    /// snackbars. It keeps its place in the layout. Default `false`: on the
    /// normal layer, under any overlay.
    pub fn with_overlay(mut self, overlay: bool) -> Self {
        self.overlay = overlay;
        self
    }

    /// Controller bound to this widget.
    pub fn controller(&self) -> &SnackbarController {
        &self.controller
    }

    /// Message being painted (stays during the exit fade).
    pub fn shown_message(&self) -> Option<&SnackbarMessage> {
        self.shown.as_ref()
    }

    /// Current opacity of the enter and exit animation, from 0.0 to 1.0.
    pub fn visibility(&self) -> f32 {
        self.visibility.value().clamp(0.0, 1.0)
    }

    /// Stable semantic IDs of the action and close buttons.
    pub fn action_ids(&self) -> (WidgetId, WidgetId) {
        (self.action_id, self.close_id)
    }

    fn live(&self) -> bool {
        self.controller.has_current()
    }

    /// The shown message wrapped for `width`, kept per width and
    /// generation.
    fn lines(&self, message: &SnackbarMessage, width: f32) -> std::rc::Rc<[String]> {
        let key = (width.to_bits(), self.seen_generation);
        if let Ok(memo) = self.lines_memo.try_borrow() {
            if let Some((bits, generation, lines)) = memo.as_ref() {
                if (*bits, *generation) == key {
                    return lines.clone();
                }
            }
        }
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let lines: std::rc::Rc<[String]> = iron_engine_core::text::layout::wrap_lines_weighted(
            &message.text,
            body.size,
            body.weight,
            width,
        )
        .into();
        if let Ok(mut memo) = self.lines_memo.try_borrow_mut() {
            *memo = Some((key.0, key.1, lines.clone()));
        }
        lines
    }

    /// Layout key: the text and items of the message shown (what the
    /// measurement reads besides the style and the context).
    fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Some(message) = &self.shown {
            true.hash(&mut hasher);
            message.text.hash(&mut hasher);
            message.action_label.hash(&mut hasher);
            message.with_dismiss_action.hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Snackbar component metrics of the theme.
    fn sizes(&self) -> &md3_design::SnackbarMetrics {
        &self.metrics.components().snackbar
    }

    /// Container: full allocation capped at 600 dp, centered horizontally.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        let w = self.effective_max_width().limit(rect.width);
        let slide = (1.0 - self.visibility()) * 8.0;
        LayoutRect::new(
            rect.x + (rect.width - w) * 0.5,
            rect.y + slide,
            w,
            rect.height,
        )
    }

    fn close_rect(&self, container: LayoutRect) -> Option<LayoutRect> {
        self.shown
            .as_ref()
            .filter(|m| m.with_dismiss_action)
            .map(|_| {
                LayoutRect::new(
                    container.x + container.width - self.metrics.components().touch_target,
                    container.y + (container.height - self.metrics.components().touch_target) * 0.5,
                    self.metrics.components().touch_target,
                    self.metrics.components().touch_target,
                )
            })
    }

    fn action_rect(&self, container: LayoutRect) -> Option<LayoutRect> {
        let message = self.shown.as_ref()?;
        let label = message.action_label.as_ref()?;
        let action = self.metrics.type_style(TypeRole::LabelLarge);
        let width = styled_text_width(label, &action) + self.sizes().action_padding * 2.0;
        let right = self
            .close_rect(container)
            .map_or(container.x + container.width - 8.0, |c| c.x);
        let height = self.sizes().action_height.max(action.line_height + 8.0);
        Some(LayoutRect::new(
            right - width,
            container.y + (container.height - height) * 0.5,
            width,
            height,
        ))
    }

    fn trailing_width(&self) -> f32 {
        let Some(message) = &self.shown else {
            return 0.0;
        };
        let action_style = self.metrics.type_style(TypeRole::LabelLarge);
        let action = message.action_label.as_ref().map_or(0.0, |l| {
            styled_text_width(l, &action_style) + self.sizes().action_padding * 2.0 + 8.0
        });
        let close = if message.with_dismiss_action {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        let trailing = action + close;
        if trailing > 0.0 {
            trailing
        } else {
            self.sizes().padding_start
        }
    }

    fn part_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<Part> {
        let c = self.container_rect(rect);
        if self.action_rect(c).is_some_and(|r| r.contains_point(x, y)) {
            Some(Part::Action)
        } else if self.close_rect(c).is_some_and(|r| r.contains_point(x, y)) {
            Some(Part::Close)
        } else {
            None
        }
    }

    fn trigger(&mut self, part: Part) -> EventResponse {
        if !self.live() {
            return EventResponse::Ignored;
        }
        match part {
            Part::Action => self.controller.perform_action(),
            Part::Close => self.controller.dismiss(),
        }
        self.pressed = None;
        self.hovered = None;
        EventResponse::Consumed
    }

    fn paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.shown.is_none() || rect.height <= 0.0 {
            return;
        }
        let (content, action) = self.colors(theme);
        let c = self.container_rect(rect);
        let look = iron_controls::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Snackbar,
            &self.style,
            c.height,
        );
        out.push(iron_controls::widget_kit::style::paint_surface(
            theme,
            &look,
            c,
            clip,
            self.visibility(),
        ));
        for (part, bounds, color) in [
            (Part::Action, self.action_rect(c), action),
            (Part::Close, self.close_rect(c), content),
        ] {
            let Some(bounds) = bounds else { continue };
            let opacity = InteractionFlags {
                hovered: self.hovered == Some(part),
                pressed: self.pressed == Some(part),
                focused: false,
            }
            .opacity_with(false, &theme.state_layers());
            let mix = self.part_mix(theme, part, bounds.height);
            if !mix.is_empty() {
                let radii = theme
                    .tokens()
                    .shape
                    .radii(
                        md3_design::tokens::CornerRole::Full,
                        md3_design::shape::CornerSides::All,
                        bounds.height,
                    )
                    .to_array();
                out.extend(mix.part(
                    bounds,
                    clip.intersect(c),
                    radii,
                    Some((color, opacity)),
                    self.visibility(),
                ));
            } else if opacity > 0.0 {
                let radii = theme
                    .tokens()
                    .shape
                    .radii(
                        md3_design::tokens::CornerRole::Full,
                        md3_design::shape::CornerSides::All,
                        bounds.height,
                    )
                    .to_array();
                let mut p = shape(
                    bounds,
                    clip.intersect(c),
                    radii,
                    Argb::TRANSPARENT,
                    Argb::TRANSPARENT,
                    0.0,
                );
                p.state_color = state_layer(color, opacity);
                out.push(p);
            }
        }
    }

    fn paint_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(message) = &self.shown else { return };
        if rect.height <= 0.0 {
            return;
        }
        let (content, action) = self.colors(theme);
        let c = self.container_rect(rect);
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let action_style = self.metrics.type_style(TypeRole::LabelLarge);
        let line = body.line_height;
        let text_clip = clip.intersect(c);
        let width = (c.width - self.sizes().padding_start - self.trailing_width()).max(1.0);
        let lines = self.lines(message, width);
        let top = c.y + (c.height - lines.len() as f32 * line) * 0.5;
        for (i, text) in lines.iter().enumerate() {
            out.push(TextDrawCommand::styled(
                text,
                c.x + self.sizes().padding_start,
                top + (i as f32 + 0.5) * line + baseline_offset(body.size),
                &body,
                content.to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
        if let (Some(label), Some(r)) = (&message.action_label, self.action_rect(c)) {
            out.push(TextDrawCommand::styled(
                label.clone(),
                r.x + self.sizes().action_padding,
                r.y + r.height * 0.5 + baseline_offset(action_style.size),
                &action_style,
                self.part_content(theme, Part::Action, r.height, action)
                    .to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
        if let Some(r) = self.close_rect(c) {
            out.push(TextDrawCommand::icon(
                Md3IconPaths::CLOSE,
                r.x + (r.width - CLOSE_ICON as f32) * 0.5,
                r.y + (r.height - CLOSE_ICON as f32) * 0.5,
                CLOSE_ICON,
                self.part_content(theme, Part::Close, r.height, content)
                    .to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
    }

    fn colors(&self, theme: &ThemeManager) -> (Argb, Argb) {
        let v = self.visibility();
        let look = iron_controls::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Snackbar,
            &self.style,
            0.0,
        );
        (
            with_opacity(look.on_fill, v),
            with_opacity(action_color(theme, look.fill, look.on_fill), v),
        )
    }
}

/// Color of the action over the painted `fill`: the scheme's `inverse_primary`
/// (made for the inverse surface) while it reads at 4.5:1, else `primary`,
/// else the content color `on_fill`.
fn action_color(theme: &ThemeManager, fill: Argb, on_fill: Argb) -> Argb {
    let s = theme.scheme();
    let reads = |c: Argb| md3_design::color::contrast_ratio(c, fill).is_some_and(|r| r >= 4.5);
    [s.inverse_primary, s.primary]
        .into_iter()
        .find(|c| reads(*c))
        .unwrap_or(on_fill)
}

impl Widget for Md3Snackbar {
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // Keyboard focus lands on the action (or the close button); without
        // either, the ring keeps the container shape.
        let c = self.container_rect(rect);
        match self.action_rect(c).or_else(|| self.close_rect(c)) {
            Some(r) => iron_engine_core::core::widget::FocusRing::role(
                theme,
                r,
                md3_design::tokens::CornerRole::Full,
                md3_design::shape::CornerSides::All,
            ),
            None => iron_engine_core::core::widget::FocusRing::slot(
                theme,
                c,
                md3_design::app_style::StyleSlot::Snackbar,
            ),
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake.bind(&self.controller.changed, wake);
    }

    fn is_hit_testable(&self) -> bool {
        // On the overlay layer its box comes from `collect_overlay_hit_boxes`.
        self.shown.is_some() && !self.overlay
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    /// Clean when nothing changed and the controller has no new generation to
    /// read in `tick` (the message changes from outside the widget).
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.controller.generation() == self.seen_generation
    }

    /// Idle when nothing animates and the controller has no new generation.
    /// A message resting on screen is idle too: with a host the
    /// conductor timer owns its deadline, and the end of the message marks
    /// the snackbar (through `changed`). Only a deadline polled from `tick`
    /// (no host) keeps it out of idle. Before, it was never idle while a
    /// message showed: every tick pass visited and repainted it.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
            && !self.visibility.is_active()
            && self.controller.generation() == self.seen_generation
            && self.shown.is_some() == self.live()
            && !(self.live() && self.controller.polling())
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.visibility.set_motion(&ctx.motion);
        if self.metrics != ctx.ui_metrics {
            self.lines_memo.replace(None);
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self
            .parts_fade
            .sync(StyleSlot::ToolbarItem, &self.style, ctx)
        {
            self.retained.mark(Dirty::PAINT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let mut style = FlexDivStyle::row().with_width(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        let key = self.layout_key();
        let Some(message) = self.shown.as_ref() else {
            style.height = CssValue::Dp(0.0);
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
            let start = engine.slot_cursor();
            let node = engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node());
            return self.retained.record(engine, start, node, ctx, &style, key);
        };
        self.effective_max_width().apply(&mut style);
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let line = body.line_height;
        let height = self.metrics.components().touch_target.max(line + 28.0);
        style.min_height = CssValue::Dp(height);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_text_node(
                &style,
                ctx,
                TextMeasure {
                    wrap: iron_engine_core::layout::engine::TextMeasureWrap::PLAIN,
                    text: message.text.clone(),
                    size_dp: body.size,
                    weight: body.weight,
                    line_height: line,
                    horizontal_padding: self.sizes().padding_start + self.trailing_width(),
                    fixed_height: 28.0,
                },
            )
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.overlay {
            self.paint(rect, clip, theme, out);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.overlay {
            self.paint_text(rect, clip, theme, out);
        }
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.overlay {
            self.paint(rect, clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.overlay {
            self.paint_text(rect, clip, theme, out);
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        if !self.overlay || self.shown.is_none() || rect.height <= 0.0 {
            return;
        }
        hits.push(WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: self.container_rect(rect).intersect(clip),
            clip,
            z_layer: u32::MAX / 2,
            is_focusable: self.is_focusable(),
        });
    }

    fn overlay_above_modals(&self) -> bool {
        self.overlay && self.shown.is_some()
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and press change only the paint, and only
        // an event that changed something says so: an ignored one (a move
        // that stays over the same part) marks nothing.
        let response = {
            let part = self.part_at(rect, event.client_x, event.client_y);
            match event.kind {
                DomEventKind::Focus => {
                    self.focused = true;
                    EventResponse::Handled
                }
                DomEventKind::Blur => {
                    self.focused = false;
                    self.hovered = None;
                    self.pressed = None;
                    EventResponse::Handled
                }
                _ if !self.live() => EventResponse::Ignored,
                DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                    let previous = std::mem::replace(&mut self.hovered, part);
                    if previous != part {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::PointerLeave => {
                    if self.hovered.take().is_some() {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::PointerDown { .. } if part.is_some() => {
                    self.pressed = part;
                    EventResponse::Consumed
                }
                DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                    self.pressed = None;
                    EventResponse::Consumed
                }
                DomEventKind::PointerCancel => {
                    self.pressed = None;
                    EventResponse::Handled
                }
                DomEventKind::Click => match part {
                    Some(part) => self.trigger(part),
                    None => EventResponse::Ignored,
                },
                DomEventKind::AccessibilityItem { target, .. } => {
                    if target == self.action_id {
                        self.trigger(Part::Action)
                    } else if target == self.close_id {
                        self.trigger(Part::Close)
                    } else {
                        EventResponse::Ignored
                    }
                }
                _ if key_code(event) == Some(KEY_ESCAPE) => self.trigger(Part::Close),
                _ if is_activation_key(event) => {
                    let has_action = self
                        .shown
                        .as_ref()
                        .is_some_and(|m| m.action_label.is_some());
                    self.trigger(if has_action {
                        Part::Action
                    } else {
                        Part::Close
                    })
                }
                _ => EventResponse::Ignored,
            }
        };
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        // The message being painted, not a clone of the current one.
        self.live() && self.shown.as_ref().is_some_and(|m| m.is_interactive())
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.visibility.set_reduced_motion(reduced);
        self.parts_fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut changed = false;
        let generation = self.controller.generation();
        if generation != self.seen_generation {
            self.seen_generation = generation;
            if let Some(message) = self.controller.current() {
                // Read once through the host announcer, so the message
                // is heard even when the snackbar node is outside the
                // modal scope or the reader ignores late live regions.
                iron_engine_core::core::accessibility::announce(
                    message.text.clone(),
                    AccessibleLive::Polite,
                );
                self.shown = Some(message);
            }
            changed = true;
        }
        let live = self.live();
        self.visibility.set_target(if live { 1.0 } else { 0.0 });
        let fading = self.visibility.tick(dt);
        if !live && !fading && self.shown.take().is_some() {
            // Exit finished: collapse the allocation.
            changed = true;
        }
        if changed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        } else if fading {
            self.retained.mark(Dirty::PAINT);
        }
        // With a host the conductor timer owns the deadline and nothing is
        // ticked while the message rests on screen (zero frames).
        let polling = live && self.controller.poll_timeout();
        let hot = self
            .parts_fade
            .is_styled()
            .then(|| self.hot_part())
            .flatten();
        let styling = self.parts_fade.tick(|| hot, dt);
        if styling {
            self.retained.mark(Dirty::PAINT);
        }
        changed || fading || polling || styling
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let message = self.controller.current()?;
        // The reading is done by `announce()` (see `tick`), so the
        // node does not carry `live` (the web mirror does not read the message twice).
        // The role is `Status`, like that of the informational toasts of
        // `Md3ToastHost` (announced with `Polite`, like the snackbar).
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Status, rect)
                .with_label(message.text.clone())
                .with_description(message.action_label.clone())
                .with_focusable(message.is_interactive())
                .with_focused(self.focused),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        if !self.live() {
            return Vec::new();
        }
        let c = self.container_rect(rect);
        let mut nodes = Vec::new();
        if let (Some(label), Some(r)) = (
            self.shown.as_ref().and_then(|m| m.action_label.clone()),
            self.action_rect(c),
        ) {
            nodes.push(
                AccessibleNode::new(self.action_id, AccessibilityRole::Button, r)
                    .with_label(label)
                    .with_focusable(true),
            );
        }
        if let Some(r) = self.close_rect(c) {
            nodes.push(
                AccessibleNode::new(self.close_id, AccessibilityRole::Button, r)
                    .with_label(self.strings.close)
                    .with_focusable(true),
            );
        }
        nodes
    }
}

impl Md3Snackbar {
    with_max_width_builder!(
        /// The widest the snackbar gets, in dp. The default is the one
        /// of the theme's metrics; `None` lets it take the whole width.
        themed field max_width, default |this| this.sizes().max_width
    );
}

//! # Stepper and step indicator
//!
//! [`Md3Stepper`] shows a sequence of steps horizontally or vertically,
//! each with a title, optional subtitle and content. In linear mode you cannot
//! skip to a step whose predecessors were not completed; in free mode
//! any step is reachable. The numbered circle morphs into a check through an
//! Expressive spring when the step is completed and the connector to the next step
//! fills through another spring; reduced motion jumps straight to the end.
//!
//! Semantics: in free mode the row of steps is a `TabList` with one `Tab` per
//! step; in linear mode it is a `List` in which the current step has
//! `current = step`. Only the content of the active step enters the layout and the accessibility
//! tree. [`Md3Steps`] is the indicator-only variant (no
//! content, no interaction).

use std::rc::Rc;

use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::Elevation;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleCurrent, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::ellipsize_weighted;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, is_activation_key, key_code, shape,
    state_layer, styled_label_command, styled_text_width, ExpressiveSpring, InteractionFlags,
};
use super::rtl_support::{mirror_rect, mirrored};

/// Built-in diameter of a step's circle. The widget itself uses the theme's
/// `stepper.circle`, which has this value in the default theme.
pub const STEP_CIRCLE_DP: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Orientation of the stepper.
pub enum StepperOrientation {
    #[default]
    /// Steps laid out horizontally.
    Horizontal,
    /// Steps laid out vertically.
    Vertical,
}

/// Linear: a step is reachable only when every step before it is done.
/// Free: any step is reachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepperMode {
    #[default]
    /// Allows advancing only in order.
    Linear,
    /// Allows navigating freely among the steps.
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// State of a step.
pub enum StepState {
    /// Step not yet started.
    Pending,
    /// Current step.
    Active,
    /// Completed step.
    Done,
    /// Step with an error.
    Error,
}

impl StepState {
    /// Accessible description (pt-BR).
    pub fn description(self) -> &'static str {
        self.description_in(UiStrings::of(Locale::default()))
    }

    fn description_in(self, s: &UiStrings) -> &'static str {
        match self {
            Self::Pending => s.stepper_pending,
            Self::Active => s.stepper_current,
            Self::Done => s.done,
            Self::Error => s.stepper_error,
        }
    }
}

/// One step: title, optional subtitle and optional content.
pub struct Step {
    /// Title of the step.
    pub title: String,
    /// Optional subtitle of the step.
    pub subtitle: Option<String>,
    content: Option<Box<dyn Widget>>,
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Step")
            .field("title", &self.title)
            .field("subtitle", &self.subtitle)
            .field("has_content", &self.content.is_some())
            .finish()
    }
}

impl Step {
    /// Creates a step with the given title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            content: None,
        }
    }

    /// Sets the subtitle of the step (builder).
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the content of the step from a widget (builder).
    pub fn with_content(self, content: impl Widget + 'static) -> Self {
        self.with_content_box(Box::new(content))
    }

    /// Sets the content of the step from a widget already in a `Box` (builder).
    pub fn with_content_box(mut self, content: Box<dyn Widget>) -> Self {
        self.content = Some(content);
        self
    }
}

/// Stepper. See the module documentation.
pub struct Md3Stepper {
    id: WidgetId,
    metrics: UiMetrics,
    /// Text direction of the last layout (RTL mirrors the geometry).
    rtl: bool,
    /// Accessible name of the stepper.
    pub name: String,
    orientation: StepperOrientation,
    mode: StepperMode,
    titles: Vec<String>,
    subtitles: Vec<Option<String>>,
    item_ids: Vec<WidgetId>,
    /// Content of the active step (zero or one widget).
    children: Vec<Box<dyn Widget>>,
    parked: Vec<Option<Box<dyn Widget>>>,
    child_nodes: Vec<NodeId>,
    active: usize,
    done: Vec<bool>,
    error: Vec<bool>,
    focus_index: usize,
    check: Vec<ExpressiveSpring>,
    fill: Vec<ExpressiveSpring>,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    disabled: bool,
    interactive: bool,
    on_change: Option<Rc<dyn Fn(usize)>>,
    on_finish: Option<Rc<dyn Fn()>>,
    /// Per-instance state styles over the theme's `StepperStep` slot, for
    /// every step.
    style: StyleOverride,
    /// Style of each step's interaction state; the fade follows the step
    /// that is hovered, pressed or focused.
    items_fade: ItemFade<usize>,
    retained: RetainedContainer,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3Stepper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Stepper")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("orientation", &self.orientation)
            .field("mode", &self.mode)
            .field("titles", &self.titles)
            .field("active", &self.active)
            .field("done", &self.done)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

fn spring(initial: f32) -> ExpressiveSpring {
    ExpressiveSpring::new(initial, SpringPreset::DefaultSpatial, 0.001)
}

impl Md3Stepper {
    /// `name` is the accessible name of the step list.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, steps: Vec<Step>) -> Self {
        let n = steps.len();
        let mut titles = Vec::with_capacity(n);
        let mut subtitles = Vec::with_capacity(n);
        let mut parked = Vec::with_capacity(n);
        for step in steps {
            titles.push(step.title);
            subtitles.push(step.subtitle);
            parked.push(step.content);
        }
        let mut stepper = Self {
            id: WidgetId::next(),
            metrics: UiMetrics::default(),
            rtl: false,
            name: name.into(),
            orientation: StepperOrientation::Horizontal,
            mode: StepperMode::Linear,
            titles,
            subtitles,
            item_ids: (0..n).map(|_| WidgetId::next()).collect(),
            children: Vec::new(),
            parked,
            child_nodes: Vec::new(),
            active: 0,
            done: vec![false; n],
            error: vec![false; n],
            focus_index: 0,
            check: (0..n).map(|_| spring(0.0)).collect(),
            fill: (0..n.saturating_sub(1)).map(|_| spring(0.0)).collect(),
            focused: false,
            hovered: None,
            pressed: None,
            disabled: false,
            interactive: true,
            on_change: None,
            on_finish: None,
            style: StyleOverride::NONE,
            items_fade: ItemFade::default(),
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
        };
        stepper.show(0);
        stepper
    }

    with_id_builder!();
    iron_controls::style_override_builders!();

    /// Hover, press and focus of step `index`.
    fn step_flags(&self, index: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(index),
            pressed: self.pressed == Some(index),
            focused: self.focused && self.focus_index == index,
        }
    }

    /// The interaction state the style of step `index` follows: `selected`
    /// for the current step, `error` for a step with an error.
    fn step_interaction(&self, index: usize) -> InteractionState {
        self.step_flags(index).interaction(
            self.disabled,
            InteractionState::REST
                .selected(index == self.active)
                .error(self.error.get(index).copied().unwrap_or(false)),
        )
    }

    /// The step that is pressed, hovered or shows the focus, with its state.
    fn hot_step(&self) -> Option<(usize, InteractionState)> {
        if !self.accepts_input() {
            return None;
        }
        let focus = InteractionFlags {
            focused: self.focused,
            ..InteractionFlags::default()
        }
        .focus_shown();
        let index = self
            .pressed
            .or(self.hovered)
            .or(focus.then_some(self.focus_index))?;
        Some((index, self.step_interaction(index)))
    }

    /// What the theme and the instance set for the state of step `index`:
    /// the fill and border are the circle's, the content color is its number
    /// or mark, the state layer is the header's.
    fn step_mix(&self, theme: &ThemeManager, index: usize) -> StateMix {
        self.items_fade.mix(
            theme,
            StyleSlot::StepperStep,
            &self.style,
            self.metrics.components().stepper.circle,
            index,
            || self.step_interaction(index),
        )
    }

    /// The circle of step `index` and the color of what is drawn in it, with
    /// the state style `mix` over the step's own colors.
    fn circle_look(&self, theme: &ThemeManager, index: usize, mix: &StateMix) -> OwnLook {
        let (container, content) = self.circle_colors(theme.scheme(), &theme.state_layers(), index);
        OwnLook {
            fill: container,
            border: None,
            elevation: Elevation::Level0,
            radii: [self.metrics.components().stepper.circle * 0.5; 4],
            content,
        }
        .styled(
            theme,
            StyleSlot::StepperStep,
            &self.style,
            VariantMode::of(
                self.disabled,
                index == self.active || self.error.get(index).copied().unwrap_or(false),
            ),
            self.metrics.components().stepper.circle,
            mix,
        )
    }

    /// Sets the orientation of the stepper (builder).
    pub fn with_orientation(mut self, orientation: StepperOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets the navigation mode (builder).
    pub fn with_mode(mut self, mode: StepperMode) -> Self {
        self.mode = mode;
        self
    }

    /// Starts at `index`; in linear mode every step before it is done.
    pub fn with_active(mut self, index: usize) -> Self {
        if index < self.len() {
            if self.mode == StepperMode::Linear {
                for done in self.done.iter_mut().take(index) {
                    *done = true;
                }
            }
            self.show(index);
            self.retarget();
            self.snap_springs();
        }
        self
    }

    with_disabled_builder!(
        /// Sets whether the stepper is disabled (builder).
        field disabled
    );

    /// Called with the new active index after every change (API or user).
    pub fn with_on_change(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Called when [`Md3Stepper::next`] completes the last step.
    pub fn with_on_finish(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_finish = Some(Rc::new(callback));
        self
    }

    /// Current orientation of the stepper.
    pub fn orientation(&self) -> StepperOrientation {
        self.orientation
    }

    /// Current navigation mode.
    pub fn mode(&self) -> StepperMode {
        self.mode
    }

    /// Number of steps.
    pub fn len(&self) -> usize {
        self.titles.len()
    }

    /// Indicates whether there are no steps.
    pub fn is_empty(&self) -> bool {
        self.titles.is_empty()
    }

    /// Index of the active step.
    pub fn active(&self) -> usize {
        self.active
    }

    /// Step holding keyboard focus.
    pub fn focused_index(&self) -> usize {
        self.focus_index
    }

    /// Ids of the per-step semantic nodes (`Tab` or `ListItem`).
    pub fn item_ids(&self) -> &[WidgetId] {
        &self.item_ids
    }

    /// Indicates whether the stepper is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// State of the step at index `index`.
    pub fn state(&self, index: usize) -> StepState {
        if self.error.get(index).copied().unwrap_or(false) {
            StepState::Error
        } else if index == self.active {
            StepState::Active
        } else if self.done.get(index).copied().unwrap_or(false) {
            StepState::Done
        } else {
            StepState::Pending
        }
    }

    /// Whether the user (or [`Md3Stepper::go_to`]) may move to `index`.
    pub fn can_go_to(&self, index: usize) -> bool {
        index < self.len()
            && match self.mode {
                StepperMode::Free => true,
                StepperMode::Linear => self.done.iter().take(index).all(|d| *d),
            }
    }

    /// Moves to `index` if allowed. True when the active step changed.
    pub fn go_to(&mut self, index: usize) -> bool {
        if index == self.active || !self.can_go_to(index) {
            return false;
        }
        self.show(index);
        self.retarget();
        if let Some(cb) = &self.on_change {
            cb(index);
        }
        true
    }

    /// Completes the active step and moves to the next one; on the last step
    /// it calls `on_finish`. False when disabled or empty.
    #[allow(clippy::should_implement_trait)] // "next" is the stepper action, not iteration
    pub fn next(&mut self) -> bool {
        if self.disabled || self.is_empty() {
            return false;
        }
        let current = self.active;
        if let Some(done) = self.done.get_mut(current) {
            *done = true;
        }
        if let Some(error) = self.error.get_mut(current) {
            *error = false;
        }
        self.retarget();
        if current + 1 < self.len() {
            self.go_to(current + 1);
        } else if let Some(cb) = &self.on_finish {
            cb();
        }
        true
    }

    /// Moves to the previous step. False on the first step or when disabled.
    pub fn back(&mut self) -> bool {
        if self.disabled || self.active == 0 {
            return false;
        }
        self.go_to(self.active - 1)
    }

    /// Marks or unmarks the step at index `index` as completed.
    pub fn set_done(&mut self, index: usize, done: bool) {
        if let Some(d) = self.done.get_mut(index) {
            *d = done;
            self.retarget();
        }
    }

    /// Marks or unmarks the step at index `index` with an error.
    pub fn set_error(&mut self, index: usize, error: bool) {
        if let Some(e) = self.error.get_mut(index) {
            *e = error;
            self.retarget();
        }
    }

    /// Number-to-check morph of step `index`: 0 number, 1 check.
    pub fn check_progress(&self, index: usize) -> f32 {
        self.check.get(index).map_or(0.0, ExpressiveSpring::value)
    }

    /// Fill of the connector after step `index`: 0 empty, 1 full.
    pub fn connector_progress(&self, index: usize) -> f32 {
        self.fill.get(index).map_or(0.0, ExpressiveSpring::value)
    }

    fn indicator_only(mut self) -> Self {
        self.interactive = false;
        for content in &mut self.parked {
            *content = None;
        }
        self.children.clear();
        self
    }

    /// Swaps the shown content to step `index`.
    fn show(&mut self, index: usize) {
        if let Some(old) = self.children.pop() {
            if let Some(slot) = self.parked.get_mut(self.active) {
                *slot = Some(old);
            }
        }
        if let Some(content) = self.parked.get_mut(index).and_then(Option::take) {
            self.children.push(content);
        }
        self.active = index;
        self.focus_index = index;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    fn retarget(&mut self) {
        for i in 0..self.len() {
            let checked = self.state(i) == StepState::Done;
            if let Some(s) = self.check.get_mut(i) {
                s.set_target(if checked { 1.0 } else { 0.0 });
            }
        }
        for (i, s) in self.fill.iter_mut().enumerate() {
            let filled = self.done.get(i).copied().unwrap_or(false);
            s.set_target(if filled { 1.0 } else { 0.0 });
        }
        self.retained.mark(Dirty::PAINT);
    }

    fn snap_springs(&mut self) {
        for i in 0..self.len() {
            let checked = self.state(i) == StepState::Done;
            if let Some(s) = self.check.get_mut(i) {
                s.snap_to(if checked { 1.0 } else { 0.0 });
            }
        }
        for (i, s) in self.fill.iter_mut().enumerate() {
            s.snap_to(if self.done.get(i).copied().unwrap_or(false) {
                1.0
            } else {
                0.0
            });
        }
    }

    fn has_subtitles(&self) -> bool {
        self.subtitles.iter().any(Option::is_some)
    }

    /// Height of one step header.
    pub fn header_height(&self) -> f32 {
        let m = self.metrics;
        let title = m.type_style(TypeRole::LabelLarge).line_height;
        let sub = if self.has_subtitles() {
            m.type_style(TypeRole::BodySmall).line_height
        } else {
            0.0
        };
        let pad = m.padding(8.0);
        let touch = m.components().touch_target;
        match self.orientation {
            StepperOrientation::Horizontal => (pad * 2.0
                + self.metrics.components().stepper.circle
                + self.metrics.components().stepper.gap * 0.5
                + title
                + sub)
                .max(touch),
            StepperOrientation::Vertical => (pad * 2.0 + title + sub)
                .max(self.metrics.components().stepper.circle + pad * 2.0)
                .max(touch),
        }
    }

    fn lead(&self) -> f32 {
        self.metrics.padding(16.0)
    }

    /// Left inset of the content in the vertical stepper.
    fn content_indent(&self) -> f32 {
        self.lead() + self.metrics.components().stepper.circle + 12.0
    }

    /// Header rectangle of every step. In RTL the horizontal row starts at
    /// the right (paint, hit testing and accessibility read these).
    pub fn header_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        mirrored(self.ltr_header_rects(rect), rect, self.rtl)
    }

    fn ltr_header_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let n = self.len();
        if n == 0 {
            return Vec::new();
        }
        let h = self.header_height();
        match self.orientation {
            StepperOrientation::Horizontal => {
                let w = rect.width / n as f32;
                (0..n)
                    .map(|i| LayoutRect::new(rect.x + w * i as f32, rect.y, w, h))
                    .collect()
            }
            StepperOrientation::Vertical => {
                let content = (rect.height - h * n as f32).max(0.0);
                (0..n)
                    .map(|i| {
                        let extra = if i > self.active { content } else { 0.0 };
                        LayoutRect::new(rect.x, rect.y + h * i as f32 + extra, rect.width, h)
                    })
                    .collect()
            }
        }
    }

    /// Circle of a step inside its (already mirrored) header: in the
    /// vertical stepper it sits at the start edge, the right one in RTL.
    fn circle_in(&self, header: LayoutRect) -> LayoutRect {
        match self.orientation {
            StepperOrientation::Vertical => {
                mirror_rect(self.ltr_circle_in(header), header, self.rtl)
            }
            StepperOrientation::Horizontal => self.ltr_circle_in(header),
        }
    }

    fn ltr_circle_in(&self, header: LayoutRect) -> LayoutRect {
        match self.orientation {
            StepperOrientation::Horizontal => LayoutRect::new(
                header.x + (header.width - self.metrics.components().stepper.circle) * 0.5,
                header.y + self.metrics.padding(8.0),
                self.metrics.components().stepper.circle,
                self.metrics.components().stepper.circle,
            ),
            StepperOrientation::Vertical => LayoutRect::new(
                header.x + self.lead(),
                header.y + (header.height - self.metrics.components().stepper.circle) * 0.5,
                self.metrics.components().stepper.circle,
                self.metrics.components().stepper.circle,
            ),
        }
    }

    /// Circle of every step.
    pub fn circle_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        self.header_rects(rect)
            .into_iter()
            .map(|h| self.circle_in(h))
            .collect()
    }

    /// Full track of the connector after each step (`len() - 1` entries).
    pub fn connector_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        // Measured between the LTR circles, then mirrored with them.
        let circles: Vec<LayoutRect> = self
            .ltr_header_rects(rect)
            .into_iter()
            .map(|h| self.ltr_circle_in(h))
            .collect();
        let tracks = circles
            .windows(2)
            .filter_map(|pair| {
                let &[a, b] = pair else {
                    return None;
                };
                Some(match self.orientation {
                    StepperOrientation::Horizontal => {
                        let x0 = a.x + a.width + self.metrics.components().stepper.gap;
                        let x1 = b.x - self.metrics.components().stepper.gap;
                        LayoutRect::new(
                            x0,
                            a.y + (a.height - self.metrics.components().stepper.connector) * 0.5,
                            (x1 - x0).max(0.0),
                            self.metrics.components().stepper.connector,
                        )
                    }
                    StepperOrientation::Vertical => {
                        let y0 = a.y + a.height + self.metrics.components().stepper.gap * 0.5;
                        let y1 = b.y - self.metrics.components().stepper.gap * 0.5;
                        LayoutRect::new(
                            a.x + (a.width - self.metrics.components().stepper.connector) * 0.5,
                            y0,
                            self.metrics.components().stepper.connector,
                            (y1 - y0).max(0.0),
                        )
                    }
                })
            })
            .collect();
        mirrored(tracks, rect, self.rtl)
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.header_rects(rect)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn accepts_input(&self) -> bool {
        self.interactive && !self.disabled && !self.is_empty()
    }

    fn user_go(&mut self, index: usize) -> EventResponse {
        if self.can_go_to(index) {
            if index != self.active {
                iron_controls::widget_kit::feedback::selection();
            }
            self.go_to(index);
            self.focus_index = self.active;
            self.retained.mark(Dirty::PAINT);
        }
        EventResponse::Consumed
    }

    fn circle_colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        index: usize,
    ) -> (Argb, Argb) {
        if self.disabled {
            return (
                disabled_container_with(s.on_surface, levels),
                disabled_content_with(s.on_surface, levels),
            );
        }
        match self.state(index) {
            StepState::Pending => (s.surface_container_highest, s.on_surface_variant),
            StepState::Active | StepState::Done => (s.primary, s.on_primary),
            StepState::Error => (s.error, s.on_error),
        }
    }

    fn title_color(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        index: usize,
    ) -> Argb {
        if self.disabled {
            return disabled_content_with(s.on_surface, levels);
        }
        match self.state(index) {
            StepState::Pending => s.on_surface_variant,
            StepState::Active | StepState::Done => s.on_surface,
            StepState::Error => s.error,
        }
    }
}

impl Widget for Md3Stepper {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for spring in self.check.iter_mut().chain(&mut self.fill) {
            spring.set_motion(&ctx.motion);
        }
        self.strings = ctx.strings();
        if self.metrics != ctx.ui_metrics {
            self.metrics = ctx.ui_metrics;
            self.retained.mark(Dirty::LAYOUT);
        }
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        if self
            .items_fade
            .sync(StyleSlot::StepperStep, &self.style, ctx)
        {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            for s in self.check.iter_mut().chain(self.fill.iter_mut()) {
                s.set_reduced_motion(reduced);
            }
        }
        let n = self.len() as f32;
        let h = self.header_height();
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        match self.orientation {
            StepperOrientation::Horizontal => {
                style.padding_top = CssValue::Dp(h);
                style.min_height = CssValue::Dp(h);
            }
            StepperOrientation::Vertical => {
                let before = (self.active + 1) as f32;
                style.padding_top = CssValue::Dp(h * before.min(n));
                style.padding_bottom = CssValue::Dp(h * (n - before).max(0.0));
                // The content lines up with the titles, past the circles
                // (at the start edge, the right one in RTL).
                if self.rtl {
                    style.padding_right = CssValue::Dp(self.content_indent());
                } else {
                    style.padding_left = CssValue::Dp(self.content_indent());
                }
                style.min_height = CssValue::Dp(h * n);
            }
        }
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            self.child_nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let fill_color = if self.disabled {
            disabled_content_with(s.on_surface, &theme.state_layers())
        } else {
            s.primary
        };
        for (i, track) in self.connector_rects(rect).into_iter().enumerate() {
            out.push(shape(track, clip, [1.0; 4], s.outline_variant, none, 0.0));
            let p = self.connector_progress(i).clamp(0.0, 1.0);
            if p > 0.001 {
                let filled = match self.orientation {
                    // The fill grows from step `i`, on the right in RTL.
                    StepperOrientation::Horizontal if self.rtl => LayoutRect::new(
                        track.x + track.width - track.width * p,
                        track.y,
                        track.width * p,
                        track.height,
                    ),
                    StepperOrientation::Horizontal => {
                        LayoutRect::new(track.x, track.y, track.width * p, track.height)
                    }
                    StepperOrientation::Vertical => {
                        LayoutRect::new(track.x, track.y, track.width, track.height * p)
                    }
                };
                out.push(shape(filled, clip, [1.0; 4], fill_color, none, 0.0));
            }
        }
        for (i, header) in self.header_rects(rect).into_iter().enumerate() {
            let mix = self.step_mix(theme, i);
            let opacity = mix.layer_opacity(
                InteractionFlags {
                    hovered: self.hovered == Some(i),
                    pressed: self.pressed == Some(i),
                    focused: self.focused && self.focus_index == i,
                }
                .opacity_with(self.disabled || !self.interactive, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(header, clip, [12.0; 4], none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(s.on_surface), opacity);
                out.push(p);
            }
            let look = self.circle_look(theme, i, &mix);
            let (outline, width) = look.border.unwrap_or((none, 0.0));
            let mut p = shape(
                self.circle_in(header),
                clip,
                look.radii,
                look.fill,
                outline,
                width,
            );
            if look.elevation != Elevation::Level0 {
                p = p.with_elevation(look.elevation);
            }
            out.push(p);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let number = self.metrics.type_style(TypeRole::LabelMedium);
        let title = self.metrics.type_style(TypeRole::LabelLarge);
        let sub = self.metrics.type_style(TypeRole::BodySmall);
        for (i, header) in self.header_rects(rect).into_iter().enumerate() {
            let circle = self.circle_in(header);
            let content = self.circle_look(theme, i, &self.step_mix(theme, i)).content;
            let t = self.check_progress(i).clamp(0.0, 1.0);
            if self.state(i) == StepState::Error {
                let mark = "!";
                let w = styled_text_width(mark, &number);
                out.push(styled_label_command(
                    mark,
                    circle.x + (circle.width - w) * 0.5,
                    circle,
                    &number,
                    content,
                    clip,
                ));
            } else {
                // Morph: the number shrinks away while the check grows in.
                let mut glyph = number;
                glyph.size = (number.size as f32 * (1.0 - t)).round() as u32;
                if glyph.size >= 1 {
                    let label = (i + 1).to_string();
                    let w = styled_text_width(&label, &glyph);
                    out.push(styled_label_command(
                        &label,
                        circle.x + (circle.width - w) * 0.5,
                        circle,
                        &glyph,
                        content,
                        clip,
                    ));
                }
                let size = (self.metrics.components().stepper.check * t).round();
                if size >= 1.0 {
                    out.push(TextDrawCommand::icon(
                        md3_icons::Md3IconPaths::CHECK,
                        circle.x + (circle.width - size) * 0.5,
                        circle.y + (circle.height - size) * 0.5,
                        size as u32,
                        content.to_linear_f32_rgba(),
                        clip.intersect(circle).to_array(),
                    ));
                }
            }
            let color = self.title_color(s, &theme.state_layers(), i);
            let subtitle = self.subtitles.get(i).and_then(Option::as_deref);
            let label = self.titles.get(i).map(String::as_str).unwrap_or_default();
            match self.orientation {
                StepperOrientation::Horizontal => {
                    let avail = (header.width - self.metrics.components().stepper.gap).max(1.0);
                    let top =
                        circle.y + circle.height + self.metrics.components().stepper.gap * 0.5;
                    let text = ellipsize_weighted(label, title.size, title.weight, avail);
                    let w = styled_text_width(&text, &title);
                    let row = LayoutRect::new(header.x, top, header.width, title.line_height);
                    out.push(styled_label_command(
                        &text,
                        header.x + (header.width - w) * 0.5,
                        row,
                        &title,
                        color,
                        clip,
                    ));
                    if let Some(subtitle) = subtitle {
                        let text = ellipsize_weighted(subtitle, sub.size, sub.weight, avail);
                        let w = styled_text_width(&text, &sub);
                        let row = LayoutRect::new(
                            header.x,
                            top + title.line_height,
                            header.width,
                            sub.line_height,
                        );
                        out.push(styled_label_command(
                            &text,
                            header.x + (header.width - w) * 0.5,
                            row,
                            &sub,
                            s.on_surface_variant,
                            clip,
                        ));
                    }
                }
                StepperOrientation::Vertical => {
                    // The text runs from the circle toward the end edge
                    // (leftward in RTL, aligned to the circle's side).
                    let ltr_circle = mirror_rect(circle, header, self.rtl);
                    let x = ltr_circle.x + ltr_circle.width + 12.0;
                    let avail = (header.x + header.width - x - self.lead()).max(1.0);
                    let block = title.line_height + subtitle.map_or(0.0, |_| sub.line_height);
                    let top = header.y + (header.height - block) * 0.5;
                    let text = ellipsize_weighted(label, title.size, title.weight, avail);
                    let row = mirror_rect(
                        LayoutRect::new(x, top, avail, title.line_height),
                        header,
                        self.rtl,
                    );
                    let at = |text: &str, style: &iron_engine_core::core::metrics::TypeStyle| {
                        if self.rtl {
                            row.x + row.width - styled_text_width(text, style)
                        } else {
                            x
                        }
                    };
                    out.push(styled_label_command(
                        &text,
                        at(&text, &title),
                        row,
                        &title,
                        color,
                        clip,
                    ));
                    if let Some(subtitle) = subtitle {
                        let text = ellipsize_weighted(subtitle, sub.size, sub.weight, avail);
                        let row =
                            LayoutRect::new(row.x, top + title.line_height, avail, sub.line_height);
                        out.push(styled_label_command(
                            &text,
                            at(&text, &sub),
                            row,
                            &sub,
                            s.on_surface_variant,
                            clip,
                        ));
                    }
                }
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hit = self.index_at(rect, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                self.focus_index = self.active;
                self.retained.mark(Dirty::PAINT);
                return EventResponse::Handled;
            }
            _ if !self.accepts_input() => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                self.retained.mark(Dirty::PAINT);
                return EventResponse::Handled;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
                    self.retained.mark(Dirty::PAINT);
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    self.retained.mark(Dirty::PAINT);
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::Click => match hit {
                Some(i) => self.user_go(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, .. } => {
                match self.item_ids.iter().position(|id| *id == target) {
                    Some(i) => self.user_go(i),
                    None => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => self.user_go(self.focus_index),
            _ => {
                // Roving focus over the reachable steps; Enter/Space activates.
                let mut roving = match self.orientation {
                    StepperOrientation::Horizontal => RovingFocus::horizontal(self.len()),
                    StepperOrientation::Vertical => RovingFocus::vertical(self.len()),
                }
                .with_index(self.focus_index);
                let reachable: Vec<bool> = (0..self.len()).map(|i| self.can_go_to(i)).collect();
                // In RTL the next step is to the left.
                let rtl = self.rtl && self.orientation == StepperOrientation::Horizontal;
                let mirror = move |key| match (rtl, key) {
                    (true, KeyCode::ArrowLeft) => KeyCode::ArrowRight,
                    (true, KeyCode::ArrowRight) => KeyCode::ArrowLeft,
                    (_, key) => key,
                };
                match key_code(event)
                    .and_then(KeyCode::from_vk)
                    .map(mirror)
                    .and_then(|key| {
                        roving.handle_key(key, |i| !reachable.get(i).copied().unwrap_or(false))
                    }) {
                    Some(next) => {
                        self.focus_index = next;
                        self.retained.mark(Dirty::PAINT);
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
        }
    }

    fn is_focusable(&self) -> bool {
        self.accepts_input()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focused step's header is painted as a 12 dp state layer.
        match self.header_rects(rect).get(self.focus_index) {
            Some(&r) => iron_engine_core::core::widget::FocusRing::role(
                theme,
                r,
                md3_design::tokens::CornerRole::Medium,
                md3_design::shape::CornerSides::All,
            ),
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        for s in self.check.iter_mut().chain(self.fill.iter_mut()) {
            s.set_reduced_motion(reduced);
        }
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
        for content in self.parked.iter_mut().flatten() {
            content.set_reduced_motion(reduced);
        }
        self.items_fade.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
        for content in self.parked.iter_mut().flatten() {
            content.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for s in self.check.iter_mut().chain(self.fill.iter_mut()) {
            active |= s.tick(dt);
        }
        let hot = if self.items_fade.is_styled() {
            self.hot_step()
        } else {
            None
        };
        active |= self.items_fade.tick(|| hot, dt);
        if active {
            self.retained.mark(Dirty::PAINT);
        }
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in &mut self.children {
            visit(child.as_mut());
        }
        for content in self.parked.iter_mut().flatten() {
            visit(content.as_mut());
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let role = match self.mode {
            StepperMode::Free if self.interactive => AccessibilityRole::TabList,
            _ => AccessibilityRole::List,
        };
        let mut node = AccessibleNode::new(self.id, role, rect)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && self.is_focusable())
            .with_disabled(self.disabled);
        if self.interactive {
            node.active_descendant = self.item_ids.get(self.focus_index).copied();
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let n = self.len();
        let tabs = self.mode == StepperMode::Free && self.interactive;
        self.header_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let id = *self.item_ids.get(i)?;
                let state = self.state(i);
                let role = if tabs {
                    AccessibilityRole::Tab
                } else {
                    AccessibilityRole::ListItem
                };
                let reachable = self.can_go_to(i);
                let mut node = AccessibleNode::new(id, role, r)
                    .within(rect)
                    .with_position(i + 1, n)
                    .with_label(self.titles.get(i).cloned().unwrap_or_default())
                    .with_value(state.description_in(self.strings))
                    .with_description(self.subtitles.get(i).cloned().flatten())
                    .with_focusable(self.interactive && !self.disabled && reachable)
                    .with_disabled(self.disabled || (self.interactive && !reachable));
                if tabs {
                    node.selected = Some(i == self.active);
                } else if i == self.active {
                    node = node.with_current(AccessibleCurrent::Step);
                }
                Some(node)
            })
            .collect()
    }
}

/// Indicator-only steps (circles, connectors and titles; no content,
/// no interaction). Semantics: a `List` whose current item has
/// `current = step`. Dereferences to [`Md3Stepper`] for `next`, `back`,
/// `set_error` and the queries.
#[derive(Debug)]
pub struct Md3Steps {
    inner: Md3Stepper,
}

impl Md3Steps {
    /// Creates a stepper with an accessible name and step titles.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new<T: Into<String>>(name: impl Into<String>, titles: Vec<T>) -> Self {
        let steps = titles.into_iter().map(Step::new).collect();
        Self {
            inner: Md3Stepper::new(name, steps).indicator_only(),
        }
    }

    /// Sets the orientation of the stepper (builder).
    pub fn with_orientation(mut self, orientation: StepperOrientation) -> Self {
        self.inner = self.inner.with_orientation(orientation);
        self
    }

    /// Sets the active step by index (builder).
    pub fn with_active(mut self, index: usize) -> Self {
        self.inner = self.inner.with_active(index);
        self
    }
}

impl std::ops::Deref for Md3Steps {
    type Target = Md3Stepper;
    fn deref(&self) -> &Md3Stepper {
        &self.inner
    }
}

impl std::ops::DerefMut for Md3Steps {
    fn deref_mut(&mut self) -> &mut Md3Stepper {
        &mut self.inner
    }
}

impl Widget for Md3Steps {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        self.inner.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.inner.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.inner.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.inner.tick_idle()
    }
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.inner.laid_out(engine, ctx)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(rect, clip, theme, out);
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.inner.render_text(rect, clip, theme, out);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.inner.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::widget::tick_child(&mut self.inner, dt)
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.inner.accessibility_node(rect)
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.inner.virtual_accessibility_nodes(rect)
    }
}

//! # Password field with meter
//!
//! [`Md3PasswordField`]: [`Md3TextField`] with per-grapheme masking, a
//! show/hide button and a three-segment strength meter under the field. The
//! value never appears in the accessibility tree: the field exposes only bullets.

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::motion::SpringPreset;

use super::expressive_support::ExpressiveSpring;
use super::inputs::{Md3TextField, TextFieldVariant, TrailingAction};

/// Password strength, from empty to strong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength {
    /// No text.
    Empty,
    /// One segment.
    Weak,
    /// Two segments.
    Medium,
    /// Three segments.
    Strong,
}

impl Strength {
    /// Text of the meter value in the accessibility tree.
    pub fn meter_text(self) -> &'static str {
        self.meter_text_in(UiStrings::of(Locale::default()))
    }

    fn meter_text_in(self, s: &UiStrings) -> &'static str {
        match self {
            Strength::Empty => s.strength_empty,
            Strength::Weak => s.strength_weak,
            Strength::Medium => s.strength_medium,
            Strength::Strong => s.strength_strong,
        }
    }

    /// Filled segments (0 to 3).
    fn filled(self) -> usize {
        match self {
            Strength::Empty => 0,
            Strength::Weak => 1,
            Strength::Medium => 2,
            Strength::Strong => 3,
        }
    }

    /// Target fraction of each of the three segments.
    fn targets(self) -> [f32; 3] {
        let n = self.filled();
        [0, 1, 2].map(|i| if i < n { 1.0 } else { 0.0 })
    }
}

/// Default rule: empty is [`Strength::Empty`]; otherwise it counts the criteria
/// met (8 or more characters, uppercase, lowercase, digit, symbol):
/// 0 to 2 is weak, 3 or 4 medium, 5 strong.
pub fn default_strength(password: &str) -> Strength {
    if password.is_empty() {
        return Strength::Empty;
    }
    let criteria = [
        password.chars().count() >= 8,
        password.chars().any(char::is_uppercase),
        password.chars().any(char::is_lowercase),
        password.chars().any(char::is_numeric),
        password
            .chars()
            .any(|c| !c.is_alphanumeric() && !c.is_whitespace()),
    ];
    match criteria.iter().filter(|met| **met).count() {
        0..=2 => Strength::Weak,
        3 | 4 => Strength::Medium,
        _ => Strength::Strong,
    }
}

type StrengthRule = std::rc::Rc<dyn Fn(&str) -> Strength>;

/// MD3 password field.
///
/// - Per-grapheme masking; the show/hide button (24 dp icon in a
///   48 dp target) publishes the "toggled" state and can be activated by assistive
///   technology.
/// - Three-segment meter under the field: one segment is weak (error), two
///   medium (tertiary), three strong (primary). The segments animate their width
///   with an Expressive spring and settle without motion under reduced motion.
/// - The strength rule is replaceable ([`with_strength`](Self::with_strength));
///   the default is in [`default_strength`].
/// - The field's accessibility tree uses the password-field role; the
///   meter is a `Meter` node with the value "Strength: weak/medium/strong".
pub struct Md3PasswordField {
    field: Md3TextField,
    segments: [ExpressiveSpring; 3],
    level: Strength,
    rule: StrengthRule,
    meter_id: WidgetId,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    /// The layout of the field and the meter below it, remembered
    /// (its own marks only say whether it was ever laid out: everything that
    /// changes the field marks the field, whose marks this widget shares).
    retained: Retained,
    /// Brute-force protection (`with_attempt_policy`).
    #[cfg(feature = "security")]
    attempt: Option<(crate::security::AttemptBinding, Option<String>)>,
}

impl std::fmt::Debug for Md3PasswordField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3PasswordField")
            .field("label", &self.field.label())
            .field("strength", &self.level)
            .field("show_password", &self.field.shows_password())
            .finish_non_exhaustive()
    }
}

impl Md3PasswordField {
    /// Password field with the default rule and a show/hide button.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let field = Md3TextField::new(label)
            .with_password(true)
            .with_trailing_action(TrailingAction::ShowPassword);
        let mut out = Self {
            field,
            segments: [0; 3]
                .map(|_| ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, 0.001)),
            level: Strength::Empty,
            rule: std::rc::Rc::new(default_strength),
            meter_id: WidgetId::next(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            retained: Retained::new(),
            #[cfg(feature = "security")]
            attempt: None,
        };
        out.sync_meter();
        out
    }

    /// Custom strength rule (called with the text on every change).
    pub fn with_strength(mut self, rule: impl Fn(&str) -> Strength + 'static) -> Self {
        self.rule = std::rc::Rc::new(rule);
        self.sync_meter();
        self
    }

    /// Called on every text change made by the user.
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.field = self.field.with_on_change(callback);
        self
    }

    /// Called when confirmed with Enter.
    pub fn with_on_submit(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.field = self.field.with_on_submit(callback);
        self
    }

    // The supporting text and the error show under the field, above the meter.
    iron_controls::field_status_builders!(delegate | this | this.field);
    // The validators judge the password as typed.
    iron_controls::field_status_builders!(validators delegate | this | this.field);
    iron_controls::text_input_builders!(delegate | this | this.field);
    iron_controls::interaction_event_builders!(delegate | this | this.field);
    iron_controls::autofocus!(builders delegate |this| this.field);

    /// 24 dp icon at the start of the field.
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.field.set_leading_icon(Some(icon));
        self
    }

    /// Style of the field container.
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.field.set_variant(variant);
        self
    }

    /// Explicit changes over the theme's slot of the inner text field
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.field.style()
    }

    /// Per-instance style of the inner text field: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.field.set_style(style);
        self
    }

    /// Changes the per-instance style of the inner text field and repaints,
    /// only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        self.field.set_style(style);
    }

    /// Initial value (or bound to a signal).
    pub fn with_value(mut self, value: impl Into<Prop<String>>) -> Self {
        self.field = self.field.with_value(value);
        self.sync_meter();
        self
    }

    /// Disabled field (delegated to the inner field; blocks typing and the
    /// show/hide button). Accepts a fixed value or a reactive signal.
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        self.field = self.field.with_disabled(disabled);
        self
    }

    /// Inverse of [`with_disabled`](Self::with_disabled).
    pub fn with_enabled(mut self, enabled: impl Into<Prop<bool>>) -> Self {
        self.field = self.field.with_enabled(enabled);
        self
    }

    /// Disabled field.
    pub fn is_disabled(&self) -> bool {
        self.field.is_disabled()
    }

    /// Typed text. Read-only: the accessibility tree does not expose it.
    pub fn text(&self) -> &str {
        self.field.value()
    }

    /// Current strength, according to the rule.
    pub fn strength(&self) -> Strength {
        self.level
    }

    /// The text is visible (show button activated).
    pub fn is_showing_password(&self) -> bool {
        self.field.shows_password()
    }

    /// Activates the show/hide button, like a user click.
    pub fn toggle_visibility(&mut self) -> bool {
        self.field.activate_trailing()
    }

    /// The inner field.
    pub fn field(&self) -> &Md3TextField {
        &self.field
    }

    /// Id of the meter node in the accessibility tree.
    pub fn meter_id(&self) -> WidgetId {
        self.meter_id
    }

    /// Height of the meter (gap, strip, gap and one line of text), in dp.
    pub fn meter_height(&self) -> f32 {
        self.metrics.components().password_meter.bar_top_gap
            + self.metrics.components().password_meter.bar_height
            + self.metrics.components().password_meter.text_gap
            + self.metrics.text_height(16.0)
    }

    /// Recomputes the strength and sends the segments to the right fraction (the spring
    /// animates the difference). Called after every event, tick and layout.
    fn sync_meter(&mut self) {
        self.level = (self.rule)(self.field.value());
        for (segment, target) in self.segments.iter_mut().zip(self.level.targets()) {
            segment.set_target(target);
        }
        // A segment that starts moving takes the field out of idle.
        if self.segments.iter().any(ExpressiveSpring::is_active) {
            self.field.mark_dirty(Dirty::TICK);
        }
    }

    /// Protects the field with `guard` under `key`. Enter calls
    /// `verify` (instead of [`with_on_submit`](Self::with_on_submit)) only
    /// while the key is not waiting; failures show and announce the attempts
    /// left or the lockout time, and clear the field; during a lockout typing
    /// is refused (Tab still leaves the field).
    #[cfg(feature = "security")]
    pub fn with_attempt_policy(
        self,
        guard: crate::security::AttemptGuard,
        key: impl Into<String>,
        verify: impl Fn(&str) -> bool + 'static,
    ) -> Self {
        self.with_attempt_binding(crate::security::AttemptBinding::new(guard, key, verify))
    }

    /// Like [`with_attempt_policy`](Self::with_attempt_policy) with a
    /// binding shared with other controls (an unlock button, for example).
    #[cfg(feature = "security")]
    pub fn with_attempt_binding(mut self, binding: crate::security::AttemptBinding) -> Self {
        let submit = binding.clone();
        self.field = self.field.with_on_submit(move |text| {
            submit.submit(text);
        });
        let base = self.field.supporting_text().map(str::to_owned);
        self.attempt = Some((binding, base));
        self
    }

    /// The attempt binding, when the field is protected.
    #[cfg(feature = "security")]
    pub fn attempt_binding(&self) -> Option<&crate::security::AttemptBinding> {
        self.attempt.as_ref().map(|(b, _)| b)
    }

    /// During a lockout, typing is refused (Tab passes).
    #[cfg(feature = "security")]
    fn attempt_blocks(&mut self, event: &DomEvent) -> bool {
        use iron_engine_core::core::keyboard::vk;
        use iron_engine_core::js::events::DomEventKind;
        let Some((binding, _)) = &self.attempt else {
            return false;
        };
        let typing = match &event.kind {
            DomEventKind::KeyDown { key_code, .. } => *key_code != vk::Tab,
            DomEventKind::TextInput(_) | DomEventKind::ImePreedit(..) => true,
            _ => false,
        };
        typing && binding.blocked().is_some_and(|w| w.lockout)
    }

    /// Shows and announces the result of the last attempt.
    #[cfg(feature = "security")]
    fn sync_attempt(&mut self) {
        let Some((binding, base)) = &self.attempt else {
            return;
        };
        if !binding.take_changed() {
            return;
        }
        let state = binding.state();
        let message = crate::security::AttemptBinding::message(state, self.strings);
        self.field
            .set_supporting_text(message.clone().or_else(|| base.clone()));
        if let Some(message) = message {
            iron_engine_core::core::accessibility::announce(
                message,
                iron_engine_core::core::accessibility::AccessibleLive::Assertive,
            );
            self.field.zeroize_value();
        }
        self.field
            .mark_dirty(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.sync_meter();
    }

    /// An attempt made by another control (an unlock button) waits
    /// to be shown: the field is not clean nor idle meanwhile.
    fn attempt_pending(&self) -> bool {
        #[cfg(feature = "security")]
        if let Some((binding, _)) = &self.attempt {
            return binding.is_changed();
        }
        false
    }

    /// Splits the widget rectangle between the field (on top) and the meter.
    fn split(&self, rect: LayoutRect) -> (LayoutRect, LayoutRect) {
        let meter = self.meter_height().min(rect.height);
        let field_h = (rect.height - meter).max(0.0);
        (
            LayoutRect::new(rect.x, rect.y, rect.width, field_h),
            LayoutRect::new(rect.x, rect.y + field_h, rect.width, meter),
        )
    }

    /// Strip of the meter within the meter rectangle.
    fn bar_rect(&self, meter: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            meter.x + self.metrics.components().password_meter.inset,
            meter.y + self.metrics.components().password_meter.bar_top_gap,
            (meter.width - 2.0 * self.metrics.components().password_meter.inset).max(0.0),
            self.metrics.components().password_meter.bar_height,
        )
    }

    /// Rectangle of segment `i` (0 to 2) of the strip.
    fn segment_rect(&self, bar: LayoutRect, i: usize) -> LayoutRect {
        let width = ((bar.width - 2.0 * self.metrics.components().password_meter.segment_gap)
            / 3.0)
            .max(0.0);
        LayoutRect::new(
            bar.x + i as f32 * (width + self.metrics.components().password_meter.segment_gap),
            bar.y,
            width,
            bar.height,
        )
    }
}

impl Widget for Md3PasswordField {
    fn id(&self) -> WidgetId {
        self.field.id
    }

    iron_controls::autofocus!(widget delegate |this| this.field);

    fn is_focusable(&self) -> bool {
        self.field.is_focusable()
    }

    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let (field, _) = self.split(rect);
        if field.contains_point(point.x, point.y) {
            self.field.cursor_at(point, field)
        } else {
            None
        }
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        let (field, _) = self.split(rect);
        self.field.ime_caret_area(field)
    }

    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.field.text_input_traits()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for spring in &mut self.segments {
            spring.set_motion(&ctx.motion);
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        // An attempt made by another control (an unlock button).
        #[cfg(feature = "security")]
        self.sync_attempt();
        self.sync_meter();
        // The field and the meter laid out last time are reused while
        // the field is clean (the meter's height follows the metrics, which
        // are part of the context the record compares).
        let root = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        let key = iron_engine_core::layout::layout_key(&self.meter_height().to_bits());
        if self.field.layout_clean() {
            if let Some(node) = self.retained.recall(engine, ctx, &root, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let field_node = self.field.laid_out(engine, ctx);
        let meter_style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(self.meter_height()));
        let meter_node = engine
            .create_flex_node(&meter_style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let node = engine.new_container_node(root.to_layout_style(ctx), &[field_node, meter_node]);
        self.retained.record(engine, start, node, ctx, &root, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (field, meter) = self.split(rect);
        self.field.render(field, clip, theme, instances);
        let s = theme.scheme();
        let track = s.surface_container_highest.to_linear_f32_rgba();
        let fill = match self.level {
            Strength::Empty => track,
            Strength::Weak => s.error.to_linear_f32_rgba(),
            Strength::Medium => s.tertiary.to_linear_f32_rgba(),
            Strength::Strong => s.primary.to_linear_f32_rgba(),
        };
        let bar = self.bar_rect(meter);
        let radius = [self.metrics.components().password_meter.bar_height * 0.5; 4];
        for (i, segment) in self.segments.iter().enumerate() {
            let seg = self.segment_rect(bar, i);
            instances.push(GpuPrimitiveInstance {
                bounds: seg.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: radius,
                bg_color: track,
                ..Default::default()
            });
            let share = segment.value().clamp(0.0, 1.0);
            if share > 0.0 {
                instances.push(GpuPrimitiveInstance {
                    bounds: [seg.x, seg.y, seg.width * share, seg.height],
                    clip_bounds: clip.to_array(),
                    corner_radii: radius,
                    bg_color: fill,
                    ..Default::default()
                });
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let (field, meter) = self.split(rect);
        self.field.render_text(field, clip, theme, text_commands);
        if self.level == Strength::Empty {
            return;
        }
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let line = self.metrics.text_height(16.0);
        let top = meter.y
            + self.metrics.components().password_meter.bar_top_gap
            + self.metrics.components().password_meter.bar_height
            + self.metrics.components().password_meter.text_gap;
        text_commands.push(TextDrawCommand::styled(
            self.level.meter_text_in(UiStrings::of_theme(theme)),
            meter.x + self.metrics.components().password_meter.inset,
            top + line,
            &style,
            s.on_surface_variant.to_linear_f32_rgba(),
            clip.intersect(meter).to_array(),
        ));
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.field.set_wakeup_notifier(wake);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.field.set_reduced_motion(reduced);
        for segment in &mut self.segments {
            segment.set_reduced_motion(reduced);
        }
        self.field.mark_dirty(Dirty::TICK);
    }

    /// The inner field's marks; the field and `sync_meter` mark
    /// every way out of idle. Also the marks of the retained layout:
    /// every change of the field marks them (events, binds, the attempt
    /// result).
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.field.dirty_flags()
    }

    fn retained_layout(&self) -> bool {
        true
    }

    /// Laid out once and the field clean, with no attempt result waiting.
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.field.layout_clean() && !self.attempt_pending()
    }

    fn tick_idle(&self) -> bool {
        self.field.tick_idle()
            && self.segments.iter().all(|s| !s.is_active())
            && !self.attempt_pending()
    }

    fn tick(&mut self, dt: f32) -> bool {
        #[cfg(feature = "security")]
        self.sync_attempt();
        self.sync_meter();
        let mut moving = iron_engine_core::core::widget::tick_child(&mut self.field, dt);
        for segment in &mut self.segments {
            moving |= segment.tick(dt);
        }
        moving
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        #[cfg(feature = "security")]
        if self.attempt_blocks(event) {
            return EventResponse::Consumed;
        }
        let (field, _) = self.split(rect);
        let response = self.field.handle_event(event, field);
        #[cfg(feature = "security")]
        self.sync_attempt();
        self.sync_meter();
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let (field, _) = self.split(rect);
        self.field.accessibility_node(field)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let (field, meter) = self.split(rect);
        let mut nodes = self.field.virtual_accessibility_nodes(field);
        nodes.push(
            AccessibleNode::new(self.meter_id, AccessibilityRole::Meter, meter)
                .with_label(self.strings.password_strength_label.to_owned())
                .with_value(self.level.meter_text_in(self.strings))
                .with_range(AccessibleRange::new(self.level.filled() as f64, 0.0, 3.0)),
        );
        nodes
    }
}

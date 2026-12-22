//! # Material 3 Expressive toggle button
//!
//! Button with a label and a selected state. The shape goes from round to square
//! on selection (and shrinks on press) with `CornerRadius4::interpolate`
//! driven by an Expressive spring.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_controls::widget_kit::interaction_events::InteractionEvents;
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::{CornerRadius4, Elevation};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect, TextMeasure};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, is_activation_key, shape, state_layer,
    styled_text_width, ExpressiveSpring, InteractionFlags,
};
use super::icon_button::morph_corners;
use iron_controls::widget_kit::state_fade::{StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the toggle button.
pub enum ToggleButtonVariant {
    #[default]
    /// Preenchido.
    Filled,
    /// Tonal.
    Tonal,
    /// Contornado.
    Outlined,
    /// Elevado.
    Elevated,
}

/// Labeled toggle button. `on_change` receives the new state once per user toggle.
#[derive(Clone)]
pub struct Md3ToggleButton {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the button.
    pub id: WidgetId,
    // What the button draws is private and changed through setters
    // that mark it, so its paint can be retained (`retains_paint` is the
    // default again). Before, these were public fields written without a
    // mark, and the button was painted again on every frame.
    label: String,
    variant: ToggleButtonVariant,
    icon: Option<&'static str>,
    /// Icon after the label.
    trailing_icon: Option<&'static str>,
    selected: bool,
    /// The selection's source when it is a signal (two-way: a user toggle
    /// writes back to a writable signal).
    selected_bind: Option<Bind<bool>>,
    disabled: bool,
    /// Callback called with the new state after a user toggle
    /// ([`with_on_change`](Self::with_on_change)).
    on_change: iron_controls::widget_kit::callback::Callback<dyn Fn(bool)>,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
    flags: InteractionFlags,
    state_motion: InteractiveTransition,
    /// Central state-layer opacities, cached from the theme in `layout`.
    state_layers: md3_design::tokens::StateLayerOpacity,
    shape_motion: ExpressiveSpring,
    /// MD3 press ripple.
    ripple: iron_controls::widget_kit::ripple::Ripple,
    /// Shape changes on selection (M3 Expressive); off by default.
    expressive_selection: bool,
    /// Per-instance changes over the theme's `ToggleButton` slot.
    style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    fade: StateFade,
    /// Retained layout and scheduler.
    retained: Retained,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The loading state: a spinner in the leading icon's place, no toggle.
    loading: iron_controls::widget_kit::loading::Loading,
    reduced_motion: bool,
}

impl std::fmt::Debug for Md3ToggleButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ToggleButton")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("variant", &self.variant)
            .field("selected", &self.selected)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3ToggleButton {
    /// Creates a button with the given label and variant.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>, variant: ToggleButtonVariant) -> Self {
        Self {
            motion_seen: Default::default(),
            metrics: Default::default(),
            id: WidgetId::next(),
            label: label.into(),
            variant,
            icon: None,
            trailing_icon: None,
            selected: false,
            selected_bind: None,
            disabled: false,
            on_change: iron_controls::widget_kit::callback::Callback::none(),
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            flags: InteractionFlags::default(),
            interaction: InteractionEvents::NONE,
            loading: iron_controls::widget_kit::loading::Loading::new(),
            reduced_motion: false,
            state_motion: InteractiveTransition::default(),
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            shape_motion: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001),
            ripple: Default::default(),
            expressive_selection: false,
            style: StyleOverride::NONE,
            fade: StateFade::default(),
            retained: Retained::new(),
        }
    }

    with_id_builder!();
    iron_controls::style_override_builders!();
    iron_controls::autofocus!(builders field autofocus);

    /// The interaction state the style follows.
    fn interaction_state(&self) -> InteractionState {
        self.flags.interaction(
            self.disabled,
            InteractionState::REST.selected(self.selected),
        )
    }

    /// What the container paints: the variant's own look with the theme's
    /// `ToggleButton` slot, the instance style and the state style on top.
    fn look(&self, theme: &ThemeManager, bounds: LayoutRect) -> (OwnLook, StateMix) {
        let (fill, content, outline, elevation) = self.resolve_colors(theme.scheme());
        let slot = StyleSlot::ToggleButton;
        let mix = self.fade.mix(theme, slot, &self.style, bounds.height, || {
            self.interaction_state()
        });
        let own = OwnLook {
            fill,
            border: (outline.a() > 0).then_some((outline, 1.0)),
            elevation,
            radii: self
                .corner_radii_for(&theme.tokens().shape, bounds.height)
                .to_array(),
            content,
        };
        let mode = VariantMode::of(self.disabled, self.selected);
        (
            own.styled(theme, slot, &self.style, mode, bounds.height, &mix),
            mix,
        )
    }

    /// Turns on the official M3 expressive selection: on selection, the shape changes
    /// (round → square) and the outlined variant becomes an inverted fill. Off
    /// by default: the shape stays fixed and the selected state is indicated only by color.
    pub fn with_expressive_selection(mut self, on: bool) -> Self {
        self.expressive_selection = on;
        self.shape_motion.snap_to(self.morph_target());
        self
    }

    /// Sets whether the button is selected (builder): a plain bool or a
    /// graph `Signal<bool>`/`Computed`. A writable signal also receives the
    /// user's toggles (two-way, like `Md3Switch::new`).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<bool>>) -> Self {
        let (selected, bind) = selected.into().into_parts();
        self.selected = selected;
        self.selected_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TEXT));
        self.shape_motion.snap_to(self.morph_target());
        self
    }

    /// Applies a pending change of a bound selection.
    fn sync_selected(&mut self) -> bool {
        match self.selected_bind.as_ref().and_then(Bind::take) {
            Some(selected) if selected != self.selected => {
                self.selected = selected;
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                true
            }
            _ => false,
        }
    }

    /// Sets the button icon (builder).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// An icon after the label, with or without the one of
    /// [`with_icon`](Self::with_icon) before it.
    pub fn with_trailing_icon(mut self, icon: &'static str) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    /// The icon after the label, if any.
    pub fn trailing_icon(&self) -> Option<&'static str> {
        self.trailing_icon
    }

    /// A new icon after the label, or none (lays the button out again).
    pub fn set_trailing_icon(&mut self, icon: Option<&'static str>) {
        if self.trailing_icon != icon {
            self.trailing_icon = icon;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Both icons, with the room and the drawing every button-like
    /// widget shares.
    ///
    /// A loading button keeps the room of its leading icon for the spinner;
    /// without a leading icon it takes one icon slot before the label.
    fn icons(&self) -> iron_controls::widget_kit::label_icons::LabelIcons {
        let icons = iron_controls::widget_kit::label_icons::LabelIcons {
            leading: self.icon,
            trailing: self.trailing_icon,
        };
        if self.loading.is_loading() {
            icons.with_spinner_room()
        } else {
            icons
        }
    }

    iron_controls::loading_builders!(field loading, retained retained);

    /// The label's lines, the widest of them and where the content (the
    /// leading icon, or the label without one) starts.
    fn content_lines(&self, rect: LayoutRect) -> (Vec<String>, f32, f32) {
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let pad = self.padding();
        let icon_space = self.icon_space();
        let available = (rect.width - pad * 2.0 - icon_space).max(1.0);
        let lines = iron_engine_core::text::layout::wrap_lines_weighted(
            &self.label,
            label.size,
            label.weight,
            available,
        );
        let text_w = lines
            .iter()
            .map(|line| styled_text_width(line, &label))
            .fold(0.0, f32::max);
        let start_x = (rect.x + (rect.width - text_w - icon_space) * 0.5).max(rect.x + pad);
        (lines, text_w, start_x)
    }

    with_disabled_builder!(
        /// Sets whether the button is disabled (builder).
        field disabled
    );

    /// Called with the new state after the user toggles the button (a
    /// click, Enter or Space, the accessibility action), once the state and
    /// a bound signal are written. Not called by
    /// [`set_selected`](Self::set_selected) or a change of a bound signal.
    ///
    /// The callback is kept private and set only here:
    ///
    /// ```compile_fail
    /// use iron_components::widgets::{Md3ToggleButton, ToggleButtonVariant};
    /// let button = Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled);
    /// let _ = &button.on_change;
    /// ```
    pub fn with_on_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }

    /// Programmatic change; does not invoke `on_change` (a bound signal is
    /// written).
    pub fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(bind) = &self.selected_bind {
            bind.write(selected);
        }
    }

    /// Button label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// A new label (lays the button out again).
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Visual variant of the button.
    pub fn variant(&self) -> ToggleButtonVariant {
        self.variant
    }

    /// A new visual variant (repaints the button).
    pub fn set_variant(&mut self, variant: ToggleButtonVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.shape_motion.set_target(self.morph_target());
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Optional button icon.
    pub fn icon(&self) -> Option<&'static str> {
        self.icon
    }

    /// A new icon, or none (lays the button out again: the icon takes room).
    pub fn set_icon(&mut self, icon: Option<&'static str>) {
        if self.icon != icon {
            self.icon = icon;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Tells whether the button is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the button (repaints it; its state layer fades).
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Tells whether the button is selected.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// Tells whether the button is pressed.
    pub fn is_pressed(&self) -> bool {
        self.flags.pressed
    }

    /// Container height after density (40 dp standard).
    pub fn container_height(&self) -> f32 {
        self.metrics
            .row_height(self.metrics.components().control.button_height, 20.0, 10.0)
    }

    fn padding(&self) -> f32 {
        self.icons().padding()
    }

    fn icon_space(&self) -> f32 {
        self.icons().space()
    }

    /// Layout inputs that are public (label, icon): they enter the key of the
    /// retained layout, since changing them directly does not go through a mark.
    fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.label.hash(&mut hasher);
        self.icons().hash(&mut hasher);
        hasher.finish()
    }

    fn morph_target(&self) -> f32 {
        if !self.expressive_selection {
            0.0
        } else if self.flags.pressed && !self.disabled {
            2.0
        } else if self.selected && self.expressive_selection {
            1.0
        } else {
            0.0
        }
    }

    /// Container: the full allocation minus the vertical touch-target margin.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        let lines = (rect.height - self.metrics.components().touch_target).max(0.0);
        let height = (self.container_height() + lines).min(rect.height);
        LayoutRect::new(
            rect.x,
            rect.y + (rect.height - height) * 0.5,
            rect.width,
            height,
        )
    }

    /// Current (possibly animating) corner radii for a container of `height`.
    pub fn corner_radii_for(
        &self,
        shape: &md3_design::shape::ShapeTokens,
        height: f32,
    ) -> CornerRadius4 {
        use md3_design::tokens::CornerRole;
        morph_corners(
            shape.radius(CornerRole::Full, height),
            shape.radius(CornerRole::Medium, height),
            shape.radius(CornerRole::Small, height),
            self.shape_motion.value(),
        )
    }

    /// (container, content, outline, elevation) from the theme roles.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb, Elevation) {
        if self.disabled {
            let container = if self.variant == ToggleButtonVariant::Outlined && !self.selected {
                Argb::TRANSPARENT
            } else {
                disabled_container_with(s.on_surface, &self.state_layers)
            };
            let outline = if self.variant == ToggleButtonVariant::Outlined && !self.selected {
                disabled_container_with(s.on_surface, &self.state_layers)
            } else {
                Argb::TRANSPARENT
            };
            return (
                container,
                disabled_content_with(s.on_surface, &self.state_layers),
                outline,
                Elevation::Level0,
            );
        }
        let none = Argb::TRANSPARENT;
        match (self.variant, self.selected) {
            (ToggleButtonVariant::Filled, false) => (
                s.surface_container,
                s.on_surface_variant,
                none,
                Elevation::Level0,
            ),
            (ToggleButtonVariant::Filled, true) => {
                (s.primary, s.on_primary, none, Elevation::Level0)
            }
            (ToggleButtonVariant::Tonal, false) => (
                s.secondary_container,
                s.on_secondary_container,
                none,
                Elevation::Level0,
            ),
            (ToggleButtonVariant::Tonal, true) => {
                (s.secondary, s.on_secondary, none, Elevation::Level0)
            }
            (ToggleButtonVariant::Outlined, false) => (
                none,
                s.on_surface_variant,
                s.outline_variant,
                Elevation::Level0,
            ),
            (ToggleButtonVariant::Outlined, true) if self.expressive_selection => (
                s.inverse_surface,
                s.inverse_on_surface,
                none,
                Elevation::Level0,
            ),
            (ToggleButtonVariant::Outlined, true) => (
                s.secondary_container,
                s.on_secondary_container,
                s.outline,
                Elevation::Level0,
            ),
            (ToggleButtonVariant::Elevated, false) => (
                s.surface_container_low,
                s.primary,
                none,
                if self.flags.hovered {
                    Elevation::Level2
                } else {
                    Elevation::Level1
                },
            ),
            (ToggleButtonVariant::Elevated, true) => (
                s.primary,
                s.on_primary,
                none,
                if self.flags.hovered {
                    Elevation::Level2
                } else {
                    Elevation::Level1
                },
            ),
        }
    }

    fn activate(&mut self) {
        iron_controls::widget_kit::feedback::toggle();
        self.selected = !self.selected;
        if let Some(bind) = &self.selected_bind {
            bind.write(self.selected);
        }
        self.on_change.call(self.selected);
    }
}

impl Md3ToggleButton {
    iron_controls::interaction_event_builders!(field interaction);

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        let selected = self.sync_selected();
        let loading = self.loading.sync() || selected;
        // The spinner asks for frames only while the button loads.
        let spinning = self.loading.tick(dt, self.reduced_motion);
        if loading || spinning {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if self.tick_motion(dt) {
            return true;
        }
        loading || spinning
    }

    fn tick_motion(&mut self, dt: f32) -> bool {
        self.state_motion
            .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
        self.shape_motion.set_target(self.morph_target());
        let state = self.state_motion.tick(dt);
        let shape = self.shape_motion.tick(dt);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        let wave = self.ripple.tick(dt);
        if fading || wave.repaint {
            self.retained.mark(Dirty::PAINT);
        }
        state || shape || fading || wave.more
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and press change the spring targets and the paint.
        self.retained.mark(Dirty::PAINT);
        self.ripple.track(event, rect, self.disabled);
        if let Some(response) = self.flags.handle(event, rect, self.disabled) {
            return response;
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerUp { .. } if self.flags.pressed => {
                self.flags.pressed = false;
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => {
                self.activate();
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                self.activate();
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3ToggleButton {
    fn ignores_position(&self) -> bool {
        true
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

    /// Idle only when the springs are already at the target that `tick` would compute now.
    /// `selected`, `disabled` and `variant` are public: the check is direct
    /// (it does not depend only on marks), so a direct write also wakes the
    /// `tick`.
    fn tick_idle(&self) -> bool {
        self.interaction.is_idle()
            && !self.retained.flags().needs_tick()
            && !self.state_motion.is_active()
            && !self.shape_motion.is_active()
            && (self.state_motion.target()
                - self.flags.opacity_with(self.disabled, &self.state_layers))
            .abs()
                <= 1e-4
            && (self.shape_motion.target() - self.morph_target()).abs() <= f32::EPSILON
            && self.fade.is_idle(|| self.interaction_state())
            && self.ripple.is_idle()
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_selected();
        self.metrics = ctx.ui_metrics;
        self.loading.sync();
        self.loading.set_strings(ctx.strings());
        self.loading.set_motion(&ctx.motion);
        // The motion and the ripple of the theme (and of a `ThemeScope`).
        self.state_motion.set_motion(&ctx.motion);
        self.shape_motion.set_motion(&ctx.motion);
        if self.ripple.sync(ctx, &self.style) {
            self.retained.mark(Dirty::PAINT);
        }
        // The theme's central state-layer opacities.
        if self.state_layers != ctx.state_layers {
            self.state_layers = ctx.state_layers;
            self.state_motion
                .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
            self.state_motion.finish();
            self.retained.mark(Dirty::PAINT);
        }
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::ToggleButton, &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let pad = self.padding();
        let width = (styled_text_width(&self.label, &label) + pad * 2.0 + self.icon_space())
            .max(self.metrics.components().touch_target);
        let height = self
            .container_height()
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(width))
            .with_padding(0.0, pad, 0.0, pad);
        style.min_height = CssValue::Dp(height);
        style.min_width = CssValue::Dp(self.metrics.components().touch_target);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        let key = self.layout_key();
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
                    text: self.label.clone(),
                    size_dp: label.size,
                    weight: label.weight,
                    line_height: label.line_height,
                    horizontal_padding: self.icon_space(),
                    fixed_height: height - label.line_height,
                },
            )
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let bounds = self.container_rect(rect);
        // Round at rest, square once the selection morph has passed half.
        let role = if self.shape_motion.value() > 0.5 {
            md3_design::tokens::CornerRole::Medium
        } else {
            md3_design::tokens::CornerRole::Full
        };
        let ring = iron_engine_core::core::widget::FocusRing::role(
            theme,
            bounds,
            role,
            md3_design::shape::CornerSides::All,
        );
        // A selected toggle is painted in the focus color (filled, elevated)
        // or in a container tint: its ring goes outside.
        if self.selected {
            ring.outside(theme)
        } else {
            ring
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let bounds = self.container_rect(rect);
        let (look, mix) = self.look(theme, bounds);
        let (outline, width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
        let mut primitive = shape(bounds, clip, look.radii, look.fill, outline, width)
            .with_elevation(look.elevation);
        primitive.state_color = state_layer(
            mix.layer_color(look.content),
            mix.layer_opacity(self.state_motion.value()),
        );
        let wave = self
            .ripple
            .paint(theme, &mut primitive, rect, mix.layer_color(look.content));
        instances.push(primitive);
        instances.extend(wave);
        if self.loading.is_loading() {
            // The spinner takes the leading icon's place, in the content color.
            let (_, _, start_x) = self.content_lines(rect);
            self.loading.paint(
                iron_controls::widget_kit::label_icons::LabelIcons::leading_rect(start_x, rect),
                look.content,
                clip.intersect(rect),
                instances,
            );
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let content = self.look(theme, self.container_rect(rect)).0.content;
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let (lines, text_w, start_x) = self.content_lines(rect);
        let clip = clip.intersect(rect).to_array();
        let icons = self.icons();
        if self.loading.is_loading() {
            icons.paint_beside_spinner(
                start_x,
                text_w,
                rect,
                content.to_linear_f32_rgba(),
                clip,
                out,
            );
        } else {
            icons.paint(
                start_x,
                text_w,
                rect,
                content.to_linear_f32_rgba(),
                clip,
                out,
            );
        }
        let line_height = label.line_height;
        let top = rect.y + (rect.height - lines.len() as f32 * line_height) * 0.5;
        for (i, line) in lines.into_iter().enumerate() {
            out.push(TextDrawCommand::styled(
                line,
                start_x + icons.leading_space(),
                top + (i as f32 + 0.5) * line_height + baseline_offset(label.size),
                &label,
                content.to_linear_f32_rgba(),
                clip,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        // A loading button takes the activation and does nothing with it.
        if !self.disabled && self.loading.blocks(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.flags.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    iron_controls::autofocus!(widget field autofocus);

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.state_motion.set_reduced_motion(reduced);
        self.shape_motion.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.ripple.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // Button with a typed state: the screen reader announces it as a toggle button.
        Some(
            self.loading.annotate(
                AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
                    .with_label(self.label.clone())
                    .with_toggled(self.selected)
                    .with_focusable(!self.disabled)
                    .with_focused(self.flags.focused && !self.disabled)
                    .with_disabled(self.disabled),
            ),
        )
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        self.loading.set_wake(&wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
    }
}

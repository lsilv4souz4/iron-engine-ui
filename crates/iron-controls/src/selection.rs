//! # MD3 Selection and Input Controls
//!
//! Md3Switch, Md3Checkbox (tri-state with animated check) and Md3Chip.

use crate::widget_kit::expressive_support::baseline_offset;
use crate::widget_kit::interaction_events::InteractionEvents;
use crate::widget_kit::style::{
    moved, paint_surface, resolve, with_variant, StyleOverride, VariantMode,
};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::NodeId;
use md3_design::app_style::StyleSlot;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::{MorphPathEngine, SpringPreset, SpringSolver};

use crate::widget_kit::expressive_support::with_opacity;
use crate::widget_kit::state_layer::StateLayer;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Binary on/off MD3 switch with spring physics on the thumb.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Switch {
    /// Widget id of the checkbox.
    pub id: WidgetId,
    /// Indicates whether the option is checked.
    pub is_selected: bool,
    /// Indicates whether the option is disabled.
    pub disabled: bool,
    /// Spring solver used in the transition animation.
    pub spring_solver: SpringSolver,
    /// Accessible name. Without a label the reader announces only "switch".
    pub label: Option<String>,
    /// Accessible description (supporting text read after the name).
    accessible_description: Option<String>,
    reduced_motion: bool,
    state: StateLayer,
    /// Reactive sources (None = fixed). `selected_bind` is two-way: a
    /// user toggle is written back to a bound signal.
    selected_bind: Option<Bind<bool>>,
    disabled_bind: Option<Bind<bool>>,
    label_bind: Option<Bind<String>>,
    /// Retained layout and tick scheduling state.
    /// Explicit changes over the theme's slot of this component.
    style: StyleOverride,
    retained: Retained,
    /// Drawn as a settings row (see [`Md3Switch::as_row`]).
    row: bool,
    /// Metrics and direction of the last layout (the row's text).
    metrics: iron_engine_core::core::metrics::UiMetrics,
    rtl: bool,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The error and the required flag.
    status: crate::widget_kit::field_status::FieldStatus,
    /// Called with the new state after a user toggle.
    on_change: crate::widget_kit::callback::Callback<dyn Fn(bool)>,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    /// Icon in the thumb in both states, or only while not selected when
    /// `selected_thumb_icon` is set.
    thumb_icon: Option<&'static str>,
    /// Icon in the thumb while selected, over `thumb_icon`.
    selected_thumb_icon: Option<&'static str>,
    /// The lens the thumb turns into while it is pressed or on its way.
    lens: crate::widget_kit::held_lens::HeldLens,
}

impl Default for Md3Switch {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            is_selected: false,
            disabled: false,
            selected_bind: None,
            disabled_bind: None,
            label_bind: None,
            style: StyleOverride::NONE,
            retained: Retained::new(),
            label: None,
            accessible_description: None,
            reduced_motion: false,
            state: StateLayer::default(),
            interaction: InteractionEvents::NONE,
            spring_solver: SpringSolver::new(0.0, SpringPreset::FastSpatial),
            row: false,
            metrics: Default::default(),
            rtl: false,
            status: crate::widget_kit::field_status::FieldStatus::new(),
            on_change: crate::widget_kit::callback::Callback::none(),
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            thumb_icon: None,
            selected_thumb_icon: None,
            lens: Default::default(),
        }
    }
}

impl Md3Switch {
    /// `selected` may be a plain bool or a graph `Signal<bool>`/`Computed`
    /// (a writable signal also receives the user's toggles).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(selected: impl Into<Prop<bool>>) -> Self {
        let (selected, selected_bind) = selected.into().into_parts();
        let pos = if selected { 1.0 } else { 0.0 };
        let mut sw = Self {
            id: WidgetId::next(),
            is_selected: selected,
            ..Default::default()
        };
        sw.selected_bind = selected_bind.map(|b| b.marking(sw.retained.handle(), Dirty::PAINT));
        sw.spring_solver.position = pos;
        sw.spring_solver.target = pos;
        sw
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    /// Called with the new state after the user toggles the switch (a
    /// click, Enter or Space, the accessibility action), once the state and
    /// a bound signal are written. Not called by [`set_selected`](Self::set_selected),
    /// [`toggle`](Self::toggle) or a change of a bound signal.
    pub fn with_on_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }

    /// Icon drawn in the thumb in both states (an SVG path such as
    /// `Md3IconPaths::CLOSE`, or a Material Symbol name), like `with_icon`
    /// on the other controls. With a
    /// [`with_selected_thumb_icon`](Self::with_selected_thumb_icon) it is
    /// drawn only while the switch is not selected. With an icon in either
    /// state the thumb is 24 dp in both states (MD3); the icon is 16 dp.
    pub fn with_thumb_icon(mut self, icon: &'static str) -> Self {
        self.thumb_icon = Some(icon);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Icon drawn in the thumb while the switch is selected, in place of
    /// the [`with_thumb_icon`](Self::with_thumb_icon) (usually
    /// `Md3IconPaths::CHECK`), like `with_selected_icon` on the other
    /// controls. Alone, it draws an icon only while selected.
    pub fn with_selected_thumb_icon(mut self, icon: &'static str) -> Self {
        self.selected_thumb_icon = Some(icon);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// The icon drawn in the thumb in the state `selected`, if any.
    pub fn thumb_icon_for(&self, selected: bool) -> Option<&'static str> {
        if selected {
            self.selected_thumb_icon.or(self.thumb_icon)
        } else {
            self.thumb_icon
        }
    }

    /// Whether the thumb carries an icon in either state.
    fn has_thumb_icon(&self) -> bool {
        self.thumb_icon.is_some() || self.selected_thumb_icon.is_some()
    }

    /// The switch sizes of the theme this switch was laid out in.
    fn sizes(&self) -> md3_design::SwitchMetrics {
        self.metrics.components().switch
    }

    /// Side of the thumb at `position` (0 off, 1 on), from the theme: by
    /// default 16 dp off and 24 dp on, or 24 dp in both states when the
    /// thumb carries an icon. One function for layout, paint and the icon.
    pub fn thumb_size(&self, position: f32) -> f32 {
        let fixed = self.metrics.anatomy().switch_thumb == md3_design::SwitchThumb::Fixed;
        self.sizes()
            .thumb_size(position, self.has_thumb_icon(), fixed)
    }

    /// Colour of the thumb icon: on-primary-container when selected,
    /// surface-container-highest when not; on-surface (selected) or
    /// surface-container-highest (not selected) at the disabled content
    /// opacity when disabled.
    pub fn thumb_icon_color(&self, s: &DynamicScheme) -> Argb {
        let opacity = self.state.levels().disabled_content;
        match (self.disabled, self.is_selected) {
            (false, true) => s.on_primary_container,
            (false, false) => Self::unselected_track(s),
            (true, true) => with_opacity(s.on_surface, opacity),
            (true, false) => with_opacity(Self::unselected_track(s), opacity),
        }
    }

    /// Toggles between checked and unchecked (programmatic: the change
    /// callback is not called).
    pub fn toggle(&mut self) {
        if !self.disabled {
            self.retained.mark(Dirty::PAINT);
            self.is_selected = !self.is_selected;
            let target = if self.is_selected { 1.0 } else { 0.0 };
            self.spring_solver.set_target(target);
            if let Some(bind) = &self.selected_bind {
                bind.write(self.is_selected);
            }
        }
    }

    /// Programmatic changes do not synthesize a user action.
    pub fn set_selected(&mut self, selected: bool) {
        self.retained.mark(Dirty::PAINT);
        self.is_selected = selected;
        self.spring_solver
            .set_target(if selected { 1.0 } else { 0.0 });
        if let Some(bind) = &self.selected_bind {
            bind.write(selected);
        }
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = false;
        if let Some(selected) = self.selected_bind.as_ref().and_then(Bind::take) {
            if selected != self.is_selected {
                self.is_selected = selected;
                self.spring_solver
                    .set_target(if selected { 1.0 } else { 0.0 });
                changed = true;
            }
        }
        changed |= Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= self.status.sync();
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            if self.label.as_deref() != Some(label.as_str()) {
                self.label = Some(label);
                changed = true;
            }
        }
        changed
    }

    /// Switch track as a row Flexbox container, of the size the theme
    /// gives (52 by 32 dp by default).
    pub fn track_flex_style(&self) -> FlexDivStyle {
        let m = self.sizes();
        let p = m.track_padding;
        FlexDivStyle::row()
            .with_width(CssValue::Dp(m.track_width))
            .with_height(CssValue::Dp(m.track_height))
            .with_padding(p, p, p, p)
    }

    /// A settings row, as the MD3 list item with a trailing switch: the
    /// label is drawn at the start (the accessible description, if any,
    /// below it), the track at the end, the row is at least 56 dp tall
    /// (72 dp with a description) and fills the width. The whole row is the
    /// target and its node, so a finger anywhere on the text toggles it.
    pub fn as_row(mut self) -> Self {
        self.row = true;
        self
    }

    /// Whether the switch is drawn as a settings row.
    pub fn is_row(&self) -> bool {
        self.row
    }

    /// Layout style: the track, or the whole row in row mode.
    fn layout_style(&self) -> FlexDivStyle {
        if !self.row {
            return self.track_flex_style();
        }
        let two_lines = self.accessible_description.is_some();
        let standard = if two_lines { 72.0 } else { 56.0 };
        let line = self.metrics.type_style(TypeRole::BodyLarge).line_height;
        let text = if two_lines { line * 2.0 } else { line };
        let height = self
            .metrics
            .row_height(standard, text, 8.0)
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.flex_shrink = 0.0;
        style
    }

    /// The track inside the layout box (the box itself unless a row).
    pub fn track_rect(&self, rect: LayoutRect) -> LayoutRect {
        if !self.row {
            return rect;
        }
        let m = self.sizes();
        let x = if self.rtl {
            rect.x
        } else {
            rect.x + rect.width - m.track_width
        };
        LayoutRect::new(
            x,
            rect.y + (rect.height - m.track_height) * 0.5,
            m.track_width,
            m.track_height,
        )
    }

    /// Sets the label of the control (builder).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Accessible description, read after the name (for example the
    /// supporting text of a settings row). Not painted.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.accessible_description = (!description.is_empty()).then_some(description);
        self
    }

    with_disabled_prop_builder!(
        /// Sets whether the control is disabled (builder).
        bind_mark Dirty::PAINT
    );

    style_override_builders!();

    /// (track, thumb). Disabled follows MD3: track
    /// on_surface 12 % (selected) or surface_container_highest 12 %, thumb
    /// surface (selected) or on_surface 38 %.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb) {
        // An invalid switch takes the error role: the track when on, the
        // thumb (and the outline) when off.
        if self.status.is_invalid() && !self.disabled {
            let (track, _) = self.rest_colors(s);
            return if self.is_selected {
                (s.error, s.on_error)
            } else {
                (track, s.error)
            };
        }
        self.rest_colors(s)
    }

    fn rest_colors(&self, s: &DynamicScheme) -> (Argb, Argb) {
        match (self.disabled, self.is_selected) {
            (true, true) => (
                with_opacity(s.on_surface, self.state.levels().disabled_container),
                s.surface, // style-variant: switch, checkbox, radio and chip variant colors
            ),
            (true, false) => (
                with_opacity(
                    Self::unselected_track(s),
                    self.state.levels().disabled_container,
                ),
                with_opacity(s.on_surface, self.state.levels().disabled_content),
            ),
            (false, true) => (s.primary, s.on_primary),
            // style-variant: switch, checkbox, radio and chip variant colors
            (false, false) => (Self::unselected_track(s), s.outline),
        }
    }

    /// The unselected track's role, also the colour of the unselected
    /// thumb icon.
    fn unselected_track(s: &DynamicScheme) -> Argb {
        // style-variant: switch, checkbox, radio and chip variant colors
        s.surface_container_highest
    }

    /// Outline of the unselected track (on_surface 12 % when disabled).
    pub fn resolve_border(&self, s: &DynamicScheme) -> Argb {
        if self.is_selected {
            Argb::TRANSPARENT
        } else if self.disabled {
            with_opacity(s.on_surface, self.state.levels().disabled_container)
        } else if self.status.is_invalid() {
            s.error
        } else {
            s.outline // style-variant: switch, checkbox, radio and chip variant colors
        }
    }

    /// Indicates whether the pointer is over the control.
    pub fn is_hovered(&self) -> bool {
        self.state.hovered
    }
    /// Indicates whether the control is pressed.
    pub fn is_pressed(&self) -> bool {
        self.state.pressed
    }
    /// Indicates whether the control has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.state.focused
    }
}

impl Md3Switch {
    crate::interaction_event_builders!(field interaction);
    crate::field_status_builders!(field status, retained retained, no_supporting);

    /// The icon of the current state, centred in the thumb.
    fn render_thumb_icon(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let Some(icon) = self.thumb_icon_for(self.is_selected) else {
            return;
        };
        let track = self.track_rect(rect);
        let m = self.sizes();
        let thumb = self.thumb_size(self.spring_solver.position);
        let side = m.icon_side(thumb).round().max(1.0);
        let x = m.thumb_x(track.x, track.width, self.spring_solver.position, thumb)
            + (thumb - side) * 0.5;
        let y = track.y + (track.height - side) * 0.5;
        let color = self.thumb_icon_color(theme.scheme());
        let source = crate::widget_kit::icon_lookup::resolve_icon(
            "switch thumb",
            icon,
            "the thumb has no icon",
        );
        out.extend(source.command(
            x,
            y,
            side as u32,
            color.to_linear_f32_rgba(),
            clip.intersect(track).to_array(),
        ));
    }

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        // PAINT only when the layer or the thumb moved.
        let before = (self.state.opacity(), self.spring_solver.position);
        let reactive = self.sync_props();
        self.state.set_selected(self.is_selected);
        self.state.set_error(self.status.is_invalid());
        let layer = self.state.tick(dt, self.disabled);
        self.spring_solver
            .set_target(if self.is_selected { 1.0 } else { 0.0 });
        let thumb = if self.reduced_motion {
            let changed = self.spring_solver.position != self.spring_solver.target;
            self.spring_solver.position = self.spring_solver.target;
            self.spring_solver.velocity = 0.0;
            changed
        } else {
            let moving = self.spring_solver.step(dt);
            // The thumb is painted clamped to the track, so an
            // overshoot past the end is invisible; the end of the track is
            // a stop. Without this the spring ticked 7–10 identical frames.
            let target = self.spring_solver.target;
            let past_end = (target >= 1.0 && self.spring_solver.position >= target)
                || (target <= 0.0 && self.spring_solver.position <= target);
            if moving && past_end {
                self.spring_solver.position = target;
                self.spring_solver.velocity = 0.0;
            }
            moving
        };
        let on_its_way = (self.spring_solver.position - self.spring_solver.target).abs() > 0.05;
        let held = !self.disabled && (self.state.snapshot().pressed || on_its_way);
        let lens = self.lens.tick(dt, held);
        if reactive
            || layer
            || thumb
            || lens
            || before != (self.state.opacity(), self.spring_solver.position)
        {
            // A thumb icon is drawn with the text: it moves with the thumb.
            if self.has_thumb_icon() {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            } else {
                self.retained.mark(Dirty::PAINT);
            }
        }
        reactive || layer || thumb || lens
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let (response, activate) = self.state.control_event(self.disabled, event, rect);
        if activate {
            crate::widget_kit::feedback::toggle();
            self.toggle();
            self.on_change.call(self.is_selected);
        }
        response
    }
}

impl Widget for Md3Switch {
    fn ignores_position(&self) -> bool {
        true
    }
    crate::interactive_leaf!(retained, interaction);
    crate::autofocus!(widget field autofocus);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.lens.is_up()
    }

    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        if overlay || !self.lens.is_up() {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            return;
        }
        // The thumb is the last shape.
        self.lens.paint_handle(
            primitives.len().saturating_sub(1),
            0,
            clip,
            theme,
            (primitives, text),
            out,
        );
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        // The springs of the theme (and of a `ThemeScope`).
        crate::widget_kit::expressive_support::sync_spring(
            &mut self.spring_solver,
            SpringPreset::FastSpatial,
            &ctx.motion,
        );
        self.sync_props();
        // The theme's central state-layer opacities.
        if self.state.set_levels(ctx.state_layers, self.disabled) {
            self.retained.mark(Dirty::PAINT);
        }
        self.state.set_selected(self.is_selected);
        self.state.set_error(self.status.is_invalid());
        if self
            .state
            .sync_styles(StyleSlot::Switch, &self.style, ctx, self.disabled)
        {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
                if reduced {
                    self.tick(0.0);
                }
            }
        }
        // The row's text follows the metrics and the direction.
        // sizes of the track and the thumb come from the theme too.
        if self.metrics != ctx.ui_metrics || self.rtl != ctx.is_rtl() {
            self.metrics = ctx.ui_metrics;
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.lens
            .sync(ctx.ui_metrics.anatomy().held_handle, &ctx.motion);
        // The track size comes from the theme: only the context and style can change it.
        let style = self.layout_style();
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let rect = self.track_rect(rect);
        let s = theme.scheme();
        let (track_col, thumb_col) = self.resolve_colors(s);

        // 1. Track instance
        let look = StyleSlot::Switch;
        let slot = resolve(theme, look, &self.style, rect.height);
        let sizes = self.sizes();
        let border = (!self.is_selected && sizes.outline_width > 0.0)
            .then(|| (self.resolve_border(s), sizes.outline_width));
        let mode = VariantMode::of(self.disabled, self.is_selected || self.status.is_invalid());
        let (mut slot, _) = with_variant(theme, look, &slot, mode, track_col, border, None);
        // What the theme or the instance sets for the current state: the
        // fill and border are the track's, the content color is the thumb's.
        let mix = self
            .state
            .mix(theme, look, &self.style, rect.height, self.disabled);
        mix.apply(&mut slot);
        let thumb_col = mix.content(thumb_col);
        instances.push(paint_surface(theme, &slot, rect, clip, 1.0));

        // 2. Thumb instance, animated by the spring
        let position = self.spring_solver.position.clamp(0.0, 1.0);
        let thumb_size = self.thumb_size(position);
        let current_x = sizes.thumb_x(rect.x, rect.width, position, thumb_size);
        let current_y = rect.y + (rect.height - thumb_size) * 0.5;

        // Circular 40 dp state layer centered on the thumb.
        let layer_color = if self.is_selected {
            s.primary
        } else {
            s.on_surface
        };
        instances.extend(self.state.styled_circle(
            theme,
            &mix,
            current_x + thumb_size * 0.5,
            current_y + thumb_size * 0.5,
            layer_color,
            clip,
        ));

        instances.push(GpuPrimitiveInstance {
            bounds: [current_x, current_y, thumb_size, thumb_size],
            clip_bounds: clip.to_array(),
            corner_radii: [
                thumb_size * 0.5,
                thumb_size * 0.5,
                thumb_size * 0.5,
                thumb_size * 0.5,
            ],
            bg_color: thumb_col.to_linear_f32_rgba(),
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: [0.0, 0.0, 0.0, 0.0],
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            shadow_data: if self.disabled {
                [0.0; 4]
            } else {
                [1.0, 2.0, 0.0, 0.15]
            },
            shadow_key: [0.0; 4],
            // The thumb is a circle in every shape family.
            notch_data: [
                0.0,
                0.0,
                0.0,
                md3_design::CornerGeometry::Circular.shader_flag(),
            ],
        });
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.state.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.lens.set_reduced_motion(reduced);
        self.state.set_reduced_motion(reduced, self.disabled);
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The painted container is the pill track, not the layout box; a
        // row is focused as a whole.
        if self.row {
            iron_engine_core::core::widget::FocusRing::role(
                theme,
                rect,
                md3_design::tokens::CornerRole::Medium,
                md3_design::shape::CornerSides::All,
            )
        } else {
            let ring = crate::widget_kit::style::focus_ring(
                theme,
                rect,
                md3_design::app_style::StyleSlot::Switch,
                &self.style,
            );
            // An on switch paints its track in the focus color: outside.
            if self.is_selected {
                ring.outside(theme)
            } else {
                ring
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        self.render_thumb_icon(rect, clip, theme, out);
        if !self.row {
            return;
        }
        let Some(label) = self.label.as_deref() else {
            return;
        };
        let s = theme.scheme();
        let fade = |c: Argb| {
            if self.disabled {
                with_opacity(c, self.state.levels().disabled_content)
            } else {
                c
            }
        };
        let title = self.metrics.type_style(TypeRole::BodyLarge);
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let sizes = self.sizes();
        let text_width = (rect.width - sizes.track_width - sizes.row_gap).max(0.0);
        let area_x = if self.rtl {
            rect.x + sizes.track_width + sizes.row_gap
        } else {
            rect.x
        };
        let area = LayoutRect::new(area_x, rect.y, text_width, rect.height);
        let clip = clip.intersect(area).to_array();
        let mut lines = vec![(label, &title, s.on_surface)];
        if let Some(d) = self.accessible_description.as_deref() {
            lines.push((d, &body, s.on_surface_variant));
        }
        let height: f32 = lines.iter().map(|(_, st, _)| st.line_height).sum();
        let mut top = rect.y + (rect.height - height) * 0.5;
        for (text, style, color) in lines {
            let x = if self.rtl {
                let w = iron_engine_core::text::layout::TextLayout::shape_styled(text, style).width;
                area.x + (area.width - w).max(0.0)
            } else {
                area.x
            };
            out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                text,
                x,
                style.centered_baseline(top, style.line_height),
                style,
                fade(color).to_linear_f32_rgba(),
                clip,
            ));
            top += style.line_height;
        }
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        // Typed state in `toggled`, no string convention.
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::Switch,
            rect,
        )
        .with_toggled(self.is_selected)
        .with_focusable(!self.disabled)
        .with_focused(self.state.focused && !self.disabled)
        .with_disabled(self.disabled)
        .with_description(self.accessible_description.clone());
        node.label = self.label.clone();
        Some(self.status.annotate(node))
    }
}

/// Tri-state for Checkbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckState {
    #[default]
    /// Unchecked state.
    Unchecked,
    /// Checked state.
    Checked,
    /// Mixed state (partially checked).
    Indeterminate,
}

/// MD3 checkbox with an interpolable vector path via MorphPathEngine.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Checkbox {
    /// Widget id of the tri-state checkbox.
    pub id: WidgetId,
    /// Current state of the box: unchecked, checked or mixed.
    pub state: CheckState,
    /// Indicates whether the control is disabled.
    pub disabled: bool,
    /// Progress of the transition animation between states, from 0.0 to 1.0.
    pub progress: f32,
    /// Spring solver used in the transition animation.
    pub spring_solver: SpringSolver,
    /// Accessible name.
    pub label: Option<String>,
    reduced_motion: bool,
    layer: StateLayer,
    /// Reactive sources (None = fixed); `state_bind` is two-way.
    state_bind: Option<Bind<CheckState>>,
    disabled_bind: Option<Bind<bool>>,
    label_bind: Option<Bind<String>>,
    /// Retained layout and tick scheduling state.
    /// Explicit changes over the theme's slot of this component.
    style: StyleOverride,
    retained: Retained,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The error and the required flag.
    status: crate::widget_kit::field_status::FieldStatus,
    /// Called with the new state after a user toggle.
    on_change: crate::widget_kit::callback::Callback<dyn Fn(CheckState)>,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    /// The checkbox sizes of the theme of the last layout.
    sizes: md3_design::CheckboxMetrics,
}

impl Default for Md3Checkbox {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            state: CheckState::Unchecked,
            state_bind: None,
            disabled_bind: None,
            label_bind: None,
            style: StyleOverride::NONE,
            retained: Retained::new(),
            disabled: false,
            progress: 0.0,
            label: None,
            reduced_motion: false,
            layer: StateLayer::default(),
            interaction: InteractionEvents::NONE,
            spring_solver: SpringSolver::new(0.0, SpringPreset::FastEffects),
            status: crate::widget_kit::field_status::FieldStatus::new(),
            on_change: crate::widget_kit::callback::Callback::none(),
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            sizes: md3_design::CheckboxMetrics::MATERIAL3,
        }
    }
}

impl Md3Checkbox {
    /// Sets the state of the box.
    pub fn set_state(&mut self, state: CheckState) {
        self.retained.mark(Dirty::PAINT);
        self.state = state;
        self.spring_solver
            .set_target(if state == CheckState::Checked {
                1.0
            } else {
                0.0
            });
        if let Some(bind) = &self.state_bind {
            bind.write(state);
        }
    }
    /// A checkbox whose checked state follows a `bool` source (read-only
    /// mapping: user toggles are not written back; use `new` with a
    /// `Signal<CheckState>` for two-way binding).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_checked(mut self, checked: impl Into<Prop<bool>>) -> Self {
        fn state_of(checked: bool) -> CheckState {
            if checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            }
        }
        let state = match checked.into() {
            Prop::Fixed(checked) => Prop::Fixed(state_of(checked)),
            // Read-only mapping; bind `new(Signal<CheckState>)` for two-way.
            other => Prop::derived(move || state_of(other.get())),
        };
        let (state, bind) = state.into_parts();
        let at = if state == CheckState::Checked {
            1.0
        } else {
            0.0
        };
        self.state = state;
        self.state_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.progress = at;
        self.spring_solver.position = at;
        self.spring_solver.target = at;
        self
    }
    /// `state` may be a plain [`CheckState`] or a graph signal/computed of one.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(state: impl Into<Prop<CheckState>>) -> Self {
        let (state, state_bind) = state.into().into_parts();
        let retained = Retained::new();
        let state_bind = state_bind.map(|b| b.marking(retained.handle(), Dirty::PAINT));
        Self {
            id: WidgetId::next(),
            state,
            state_bind,
            disabled_bind: None,
            label_bind: None,
            retained,
            style: StyleOverride::NONE,
            disabled: false,
            label: None,
            reduced_motion: false,
            layer: StateLayer::default(),
            interaction: InteractionEvents::NONE,
            status: crate::widget_kit::field_status::FieldStatus::new(),
            on_change: crate::widget_kit::callback::Callback::none(),
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            sizes: md3_design::CheckboxMetrics::MATERIAL3,
            spring_solver: SpringSolver::new(
                if state == CheckState::Checked {
                    1.0
                } else {
                    0.0
                },
                SpringPreset::FastEffects,
            ),
            progress: if state == CheckState::Checked {
                1.0
            } else {
                0.0
            },
        }
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    /// Called with the new state after the user toggles the box (a click,
    /// Enter or Space, the accessibility action), once the state and a bound
    /// signal are written. Not called by [`set_state`](Self::set_state),
    /// [`toggle`](Self::toggle) or a change of a bound signal.
    pub fn with_on_change(mut self, callback: impl Fn(CheckState) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }

    /// Layout style of the control.
    /// The target the theme gives (the 40 dp of the MD3 state layer by
    /// default), with the box in the middle.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::center()
            .with_width(CssValue::Dp(self.sizes.target))
            .with_height(CssValue::Dp(self.sizes.target))
    }

    /// The box in the middle of the layout box (the box itself when a
    /// composite lays it out at the box size): 18 dp by default. Paint, the
    /// focus ring and the mark use this one rectangle.
    pub fn box_rect(&self, rect: LayoutRect) -> LayoutRect {
        let side = self.sizes.box_side(rect.width, rect.height);
        LayoutRect::new(
            rect.x + (rect.width - side) * 0.5,
            rect.y + (rect.height - side) * 0.5,
            side,
            side,
        )
    }

    /// Sets the label of the control (builder).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    with_disabled_prop_builder!(
        /// Sets whether the control is disabled (builder).
        bind_mark Dirty::PAINT
    );

    style_override_builders!();

    /// (fill, outline, mark). Disabled uses
    /// on_surface 38 % on the container/outline and surface on the mark, as in MD3.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb) {
        let active = self.state != CheckState::Unchecked || self.progress > 0.001;
        // An invalid checkbox takes the error role on the box.
        if self.status.is_invalid() && !self.disabled {
            let fill = if active { s.error } else { Argb::TRANSPARENT };
            return (fill, s.error, s.on_error);
        }
        match (self.disabled, active) {
            (true, true) => {
                let fill = with_opacity(s.on_surface, self.layer.levels().disabled_content);
                // style-variant: switch, checkbox, radio and chip variant colors
                (fill, fill, s.surface)
            }
            (true, false) => (
                Argb::TRANSPARENT,
                with_opacity(s.on_surface, self.layer.levels().disabled_content),
                s.surface, // style-variant: switch, checkbox, radio and chip variant colors
            ),
            (false, true) => (s.primary, s.primary, s.on_primary),
            // style-variant: switch, checkbox, radio and chip variant colors
            (false, false) => (Argb::TRANSPARENT, s.outline, s.on_primary),
        }
    }

    /// Indicates whether the pointer is over the control.
    pub fn is_hovered(&self) -> bool {
        self.layer.hovered
    }
    /// Indicates whether the control is pressed.
    pub fn is_pressed(&self) -> bool {
        self.layer.pressed
    }
    /// Indicates whether the control has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.layer.focused
    }

    /// SVG path of the icon matching the current state.
    pub fn get_check_path(&self) -> String {
        MorphPathEngine::checkbox_check_path(self.progress)
    }

    /// Toggles the state between checked and unchecked (programmatic: the
    /// change callback is not called).
    pub fn toggle(&mut self) {
        if !self.disabled {
            self.retained.mark(Dirty::PAINT);
            self.state = match self.state {
                CheckState::Unchecked => CheckState::Checked,
                CheckState::Checked | CheckState::Indeterminate => CheckState::Unchecked,
            };
            self.spring_solver
                .set_target(if self.state == CheckState::Checked {
                    1.0
                } else {
                    0.0
                });
            if let Some(bind) = &self.state_bind {
                bind.write(self.state);
            }
        }
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = false;
        if let Some(state) = self.state_bind.as_ref().and_then(Bind::take) {
            if state != self.state {
                self.state = state;
                self.spring_solver
                    .set_target(if state == CheckState::Checked {
                        1.0
                    } else {
                        0.0
                    });
                changed = true;
            }
        }
        changed |= Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= self.status.sync();
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            if self.label.as_deref() != Some(label.as_str()) {
                self.label = Some(label);
                changed = true;
            }
        }
        changed
    }
}

impl Md3Checkbox {
    crate::interaction_event_builders!(field interaction);
    crate::field_status_builders!(field status, retained retained, no_supporting);

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let (response, activate) = self.layer.control_event(self.disabled, event, rect);
        if activate {
            crate::widget_kit::feedback::toggle();
            self.toggle();
            self.on_change.call(self.state);
        }
        response
    }

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        // PAINT only when the layer or the thumb moved.
        let before = (self.layer.opacity(), self.spring_solver.position);
        let reactive = self.sync_props();
        self.layer.set_selected(self.state != CheckState::Unchecked);
        self.layer.set_error(self.status.is_invalid());
        let layer = self.layer.tick(dt, self.disabled);
        self.spring_solver
            .set_target(if self.state == CheckState::Checked {
                1.0
            } else {
                0.0
            });
        let active = if self.reduced_motion {
            let changed = self.spring_solver.position != self.spring_solver.target;
            self.spring_solver.position = self.spring_solver.target;
            self.spring_solver.velocity = 0.0;
            changed
        } else {
            self.spring_solver.step(dt)
        };
        self.progress = self.spring_solver.position.clamp(0.0, 1.0);
        if reactive
            || active
            || layer
            || before != (self.layer.opacity(), self.spring_solver.position)
        {
            self.retained.mark(Dirty::PAINT);
        }
        reactive || active || layer
    }
}

impl Widget for Md3Checkbox {
    fn ignores_position(&self) -> bool {
        true
    }
    crate::interactive_leaf!(retained, interaction);
    crate::autofocus!(widget field autofocus);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        // The springs of the theme (and of a `ThemeScope`).
        crate::widget_kit::expressive_support::sync_spring(
            &mut self.spring_solver,
            SpringPreset::FastEffects,
            &ctx.motion,
        );
        self.sync_props();
        // The theme's central state-layer opacities.
        if self.layer.set_levels(ctx.state_layers, self.disabled) {
            self.retained.mark(Dirty::PAINT);
        }
        self.layer.set_selected(self.state != CheckState::Unchecked);
        self.layer.set_error(self.status.is_invalid());
        if self
            .layer
            .sync_styles(StyleSlot::Checkbox, &self.style, ctx, self.disabled)
        {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
                if reduced {
                    self.tick(0.0);
                }
            }
        }
        // The sizes come from the theme: only the context and style can change them.
        let sizes = ctx.ui_metrics.components().checkbox;
        if self.sizes != sizes {
            self.sizes = sizes;
            self.retained.mark(Dirty::PAINT);
        }
        let style = self.flex_style();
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let rect = self.box_rect(rect);
        let s = theme.scheme();
        let is_active = self.state != CheckState::Unchecked || self.progress > 0.001;
        let (bg_color, border_color, mark_color) = self.resolve_colors(s);

        // What the theme or the instance sets for the current state: the
        // fill and border are the box's, the content color is the mark's.
        let mix = self.layer.mix(
            theme,
            StyleSlot::Checkbox,
            &self.style,
            rect.height,
            self.disabled,
        );
        let mark_color = mix.content(mark_color);

        // Circular 40 dp state layer centered on the box.
        let layer_color = if self.status.is_invalid() {
            s.error
        } else if is_active {
            s.primary
        } else {
            s.on_surface
        };
        instances.extend(self.layer.styled_circle(
            theme,
            &mix,
            rect.x + rect.width * 0.5,
            rect.y + rect.height * 0.5,
            layer_color,
            clip,
        ));

        let look = StyleSlot::Checkbox;
        let slot = resolve(theme, look, &self.style, rect.height);
        let border = (!is_active).then_some((border_color, self.sizes.outline_width));
        let mode = VariantMode::of(self.disabled, is_active || self.status.is_invalid());
        let (mut slot, _) = with_variant(theme, look, &slot, mode, bg_color, border, None);
        mix.apply(&mut slot);
        instances.push(paint_surface(theme, &slot, rect, clip, 1.0));
        // The mark is drawn for an 18 dp box and follows the box size.
        let unit = rect.width / 18.0;
        let dot = self.sizes.mark_width;
        let bar = (dot * 1.25).max(1.0);
        if self.state == CheckState::Indeterminate {
            instances.push(GpuPrimitiveInstance {
                bounds: [
                    rect.x + 4.0 * unit,
                    rect.y + (rect.height - bar) * 0.5,
                    rect.width - 8.0 * unit,
                    bar,
                ],
                clip_bounds: clip.to_array(),
                bg_color: mark_color.to_linear_f32_rgba(),
                ..Default::default()
            });
        } else {
            let path = self.get_check_path();
            let numbers: Vec<f32> = path
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            let (points, _) = numbers.as_chunks::<2>();
            for pair in points.windows(2) {
                let &[[x0, y0], [x1, y1]] = pair else {
                    continue;
                };
                for i in 0..16 {
                    let t = i as f32 / 15.0;
                    let x = (x0 + (x1 - x0) * t) * unit;
                    let y = (y0 + (y1 - y0) * t) * unit;
                    instances.push(GpuPrimitiveInstance {
                        bounds: [rect.x + x - dot * 0.5, rect.y + y - dot * 0.5, dot, dot],
                        clip_bounds: clip.intersect(rect).to_array(),
                        corner_radii: [dot * 0.5; 4], // geometry: check mark
                        bg_color: mark_color.to_linear_f32_rgba(),
                        ..Default::default()
                    });
                }
            }
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.layer.set_reduced_motion(reduced, self.disabled);
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.state_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.layer.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let ring = crate::widget_kit::style::focus_ring(
            theme,
            self.box_rect(rect),
            md3_design::app_style::StyleSlot::Checkbox,
            &self.style,
        );
        // A checked or indeterminate box is filled in the focus color: outside.
        if self.state != CheckState::Unchecked {
            ring.outside(theme)
        } else {
            ring
        }
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::AccessibleToggled;
        // Typed state; "mixed" becomes Toggled::Mixed.
        let toggled = match self.state {
            CheckState::Checked => AccessibleToggled::True,
            CheckState::Unchecked => AccessibleToggled::False,
            CheckState::Indeterminate => AccessibleToggled::Mixed,
        };
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::CheckBox,
            rect,
        )
        .with_toggled(toggled)
        .with_focusable(!self.disabled)
        .with_focused(self.layer.focused && !self.disabled)
        .with_disabled(self.disabled);
        node.label = self.label.clone();
        Some(self.status.annotate(node))
    }
}

/// MD3 chip type. Defines behavior and semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChipKind {
    /// Contextual action: triggers `on_click`, never toggles selection (Button role).
    Assist,
    /// Toggles selection (CheckBox role with typed state). Default of
    /// `Md3Chip::new`, which keeps the previous behavior.
    #[default]
    Filter,
    /// User input: `on_click` on the body; removal through the × icon, by
    /// Delete/Backspace or by the accessible "Remove" button action.
    Input,
    /// Dynamic suggestion: triggers `on_click`, never toggles (Button role).
    Suggestion,
}

/// Chip MD3 (Assist, Filter, Input, Suggestion).
#[derive(Clone)]
pub struct Md3Chip {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the chip.
    pub id: WidgetId,
    /// Text shown on the chip.
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// Indicates whether the chip is selected.
    is_selected: bool,
    /// The selection's source when it is a signal (two-way: a user toggle
    /// writes back to a writable signal).
    selected_bind: Option<Bind<bool>>,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    /// Optional icon shown before the label.
    leading_icon: Option<&'static str>,
    /// Material symbol shown before the label when the font is embedded (APP-S03).
    leading_symbol: Option<char>,
    /// Style of the chip symbol font.
    symbol_style: md3_icons::MaterialSymbolStyle,
    /// Chip variant (assist, filter, input or suggestion).
    kind: ChipKind,
    /// Indicates whether the chip is disabled.
    disabled: bool,
    /// Called on every activation (click, Enter, Space, accessible action).
    pub on_click: Option<std::rc::Rc<dyn Fn()>>,
    /// Filter: new selection state after a user toggle
    /// ([`with_on_change`](Self::with_on_change)).
    on_change: crate::widget_kit::callback::Callback<dyn Fn(bool)>,
    /// Input: removal request (the app removes the chip from the tree).
    pub on_remove: Option<std::rc::Rc<dyn Fn()>>,
    remove_id: WidgetId,
    layer: StateLayer,
    strings: &'static UiStrings,
    /// Accessible name read instead of the visible label (a reaction
    /// chip shows "👍 3" and is read "👍: 3 reactions").
    accessible_label: Option<String>,
    /// Retained layout marks and the last layout record.
    /// Explicit changes over the theme's slot of this component.
    style: StyleOverride,
    retained: Retained,
    /// Key of what the last layout read (label and the leading/trailing
    /// space): a public field written while the chip is owned directly (no
    /// `as_any_mut`, no setter) still makes the chip dirty.
    layout_key: Option<u64>,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
}

impl std::fmt::Debug for Md3Chip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Chip")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("kind", &self.kind)
            .field("is_selected", &self.is_selected)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Md3Chip {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.is_selected == other.is_selected
            && self.leading_icon == other.leading_icon
            && self.leading_symbol == other.leading_symbol
            && self.kind == other.kind
            && self.disabled == other.disabled
            && self.layer == other.layer
            && self.style == other.style
            && self.accessible_label == other.accessible_label
    }
}

/// Width reserved for the remove icon of the Input chip.
const CHIP_TRAILING: f32 = 24.0;

impl Md3Chip {
    /// Creates a chip with the given label, of the assist type by default.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            label: label.into(),
            label_bind: None,
            is_selected: false,
            selected_bind: None,
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            leading_icon: None,
            leading_symbol: None,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            kind: ChipKind::Filter,
            disabled: false,
            on_click: None,
            on_change: crate::widget_kit::callback::Callback::none(),
            on_remove: None,
            interaction: InteractionEvents::NONE,
            remove_id: WidgetId::next(),
            layer: StateLayer::default(),
            strings: UiStrings::of(Locale::default()),
            accessible_label: None,
            style: StyleOverride::NONE,
            retained: Retained::new(),
            layout_key: None,
            cursor: iron_engine_core::core::cursor::WidgetCursor::new(Some(
                iron_engine_core::core::cursor::CursorIcon::Pointer,
            )),
        }
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    with_cursor_builders!(field cursor, default "the hand: every chip kind is clickable");

    /// Summary of every chip field the layout reads (the metrics come from
    /// the context, which the memo compares on its own).
    fn current_layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.label.hash(&mut hasher);
        self.leading_space().to_bits().hash(&mut hasher);
        self.trailing_space().to_bits().hash(&mut hasher);
        hasher.finish()
    }

    /// Accessible name read instead of the visible label (for example when
    /// the label is a symbol and a count).
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Replaces the accessible name (`None` reads the visible label again).
    pub fn set_accessible_label(&mut self, label: Option<String>) {
        if self.accessible_label != label {
            self.accessible_label = label;
            // Not drawn: only the accessibility tree reads it.
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Creates an assist chip.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn assist(label: impl Into<String>) -> Self {
        Self::new(label).with_kind(ChipKind::Assist)
    }
    /// Creates a filter chip.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn filter(label: impl Into<String>) -> Self {
        Self::new(label).with_kind(ChipKind::Filter)
    }
    /// Creates an input chip.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn input(label: impl Into<String>) -> Self {
        Self::new(label).with_kind(ChipKind::Input)
    }
    /// Creates a suggestion chip.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn suggestion(label: impl Into<String>) -> Self {
        Self::new(label).with_kind(ChipKind::Suggestion)
    }

    /// Marks the chip as selected (builder).
    pub fn selected(mut self) -> Self {
        self.is_selected = true;
        self
    }

    /// Sets whether the chip is selected (builder): a plain bool or a
    /// graph `Signal<bool>`/`Computed`. A writable signal also receives the
    /// user's toggles (two-way, like [`Md3Switch::new`]).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<bool>>) -> Self {
        let (selected, bind) = selected.into().into_parts();
        self.is_selected = selected;
        self.selected_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
            )
        });
        self
    }
    /// Sets the chip variant (builder).
    pub fn with_kind(mut self, kind: ChipKind) -> Self {
        self.kind = kind;
        self
    }
    with_disabled_builder!(
        /// Sets whether the chip is disabled (builder).
        field disabled
    );
    /// Sets the icon shown before the label (builder).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self
    }
    /// Material symbol before the label, by name; `leading_icon` stays as a fallback (APP-S03).
    pub fn with_leading_symbol(mut self, name: &str) -> Self {
        self.leading_symbol = md3_icons::find_symbol(name).map(|s| s.codepoint);
        self
    }
    /// Style of the chip symbol font (default Outlined).
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self
    }
    /// Sets the callback fired when the chip is clicked (builder).
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_click = Some(std::rc::Rc::new(callback));
        self
    }
    /// Replaces the chip label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Replaces the chip label (builder): a fixed text or a signal the chip
    /// follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.set_label(label);
        self.label_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
            )
        });
        self
    }

    /// Replaces the selection state without calling callbacks (a bound
    /// signal is written).
    pub fn set_is_selected(&mut self, is_selected: bool) {
        self.apply_selected(is_selected);
        if let Some(bind) = &self.selected_bind {
            bind.write(is_selected);
        }
    }

    /// Takes a new selection state and marks what it changes.
    fn apply_selected(&mut self, is_selected: bool) {
        if self.is_selected != is_selected {
            let room = self.leading_space();
            self.is_selected = is_selected;
            self.mark_look(room);
        }
    }

    /// Applies a pending change of a bound selection.
    fn sync_selected(&mut self) -> bool {
        match self.selected_bind.as_ref().and_then(Bind::take) {
            Some(selected) if selected != self.is_selected => {
                self.apply_selected(selected);
                true
            }
            _ => false,
        }
    }

    /// Replaces the chip type.
    pub fn set_kind(&mut self, kind: ChipKind) {
        if self.kind != kind {
            self.kind = kind;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Turns the chip on or off.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Replaces the leading icon (`None` removes it).
    pub fn set_leading_icon(&mut self, icon: Option<&'static str>) {
        if self.leading_icon != icon {
            self.leading_icon = icon;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Replaces the leading Material symbol (`None` removes it).
    pub fn set_leading_symbol(&mut self, symbol: Option<char>) {
        if self.leading_symbol != symbol {
            self.leading_symbol = symbol;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Replaces the style of the symbol font.
    pub fn set_symbol_style(&mut self, style: md3_icons::MaterialSymbolStyle) {
        if self.symbol_style != style {
            self.symbol_style = style;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Text shown on the chip.
    pub fn label(&self) -> &str {
        &self.label
    }
    /// Whether the chip is selected.
    pub fn is_selected(&self) -> bool {
        self.is_selected
    }
    /// The chip variant.
    pub fn kind(&self) -> ChipKind {
        self.kind
    }
    /// Whether the chip is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
    /// The icon shown before the label.
    pub fn leading_icon(&self) -> Option<&'static str> {
        self.leading_icon
    }
    /// The Material symbol shown before the label.
    pub fn leading_symbol(&self) -> Option<char> {
        self.leading_symbol
    }
    /// The style of the symbol font.
    pub fn symbol_style(&self) -> md3_icons::MaterialSymbolStyle {
        self.symbol_style
    }

    /// Filter chip: called with the new selection state after the user
    /// toggles it (a click, Enter or Space, the accessibility action), once
    /// the state and a bound signal are written. Not called by
    /// [`set_is_selected`](Self::set_is_selected) or a change of a bound signal.
    pub fn with_on_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }
    /// Sets the callback fired when the chip is removed (builder).
    pub fn with_on_remove(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_remove = Some(std::rc::Rc::new(callback));
        self
    }
    /// Stable ID of the "Remove" accessible node of an Input chip.
    pub fn remove_button_id(&self) -> WidgetId {
        self.remove_id
    }
    /// Indicates whether the pointer is over the chip.
    pub fn is_hovered(&self) -> bool {
        self.layer.hovered
    }
    /// Indicates whether the chip is pressed.
    pub fn is_pressed(&self) -> bool {
        self.layer.pressed
    }
    /// Indicates whether the chip has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.layer.focused
    }

    /// Leading icon: the app's own or, on a selected Filter, the check mark.
    fn leading(&self) -> Option<&'static str> {
        self.leading_icon
            .or((self.kind == ChipKind::Filter && self.is_selected)
                .then_some(md3_icons::Md3IconPaths::CHECK))
    }
    /// Symbol before the label, when its font is embedded.
    fn leading_symbol_codepoint(&self) -> Option<char> {
        self.leading_symbol
            .filter(|_| self.symbol_style.is_available())
    }
    /// After a change of the selection, repaint, and lay out again
    /// only when the leading room changed (a filter chip without an icon of
    /// its own gains or loses the check). `room` is the leading space before.
    fn mark_look(&mut self, room: f32) {
        if self.leading_space() == room {
            self.retained.mark(Dirty::PAINT);
        } else {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }
    fn leading_space(&self) -> f32 {
        if self.leading().is_some() || self.leading_symbol_codepoint().is_some() {
            24.0
        } else {
            0.0
        }
    }
    fn trailing_space(&self) -> f32 {
        if self.kind == ChipKind::Input {
            CHIP_TRAILING
        } else {
            0.0
        }
    }
    /// Remove icon area (Input), also used by the accessible node.
    fn remove_rect(&self, rect: LayoutRect) -> LayoutRect {
        let width = (CHIP_TRAILING + 8.0).min(rect.width.max(0.0));
        LayoutRect::new(rect.x + rect.width - width, rect.y, width, rect.height)
    }

    style_override_builders!();

    /// (container, outline, content) according to type, selection and disabled.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb) {
        let selected = self.kind == ChipKind::Filter && self.is_selected;
        if self.disabled {
            let content = with_opacity(s.on_surface, self.layer.levels().disabled_content);
            return if selected {
                (
                    with_opacity(s.on_surface, self.layer.levels().disabled_container),
                    Argb::TRANSPARENT,
                    content,
                )
            } else {
                (
                    Argb::TRANSPARENT,
                    with_opacity(s.on_surface, self.layer.levels().disabled_container),
                    content,
                )
            };
        }
        if selected {
            (
                s.secondary_container,
                Argb::TRANSPARENT,
                s.on_secondary_container,
            )
        } else {
            let content = match self.kind {
                ChipKind::Assist => s.on_surface,
                _ => s.on_surface_variant,
            };
            // style-variant: switch, checkbox, radio and chip variant colors
            (Argb::TRANSPARENT, s.outline, content)
        }
    }

    fn activate(&mut self) {
        if self.kind == ChipKind::Filter {
            crate::widget_kit::feedback::toggle();
            self.is_selected = !self.is_selected;
            if let Some(bind) = &self.selected_bind {
                bind.write(self.is_selected);
            }
            self.on_change.call(self.is_selected);
        } else {
            crate::widget_kit::feedback::tap();
        }
        if let Some(callback) = &self.on_click {
            callback();
        }
    }

    fn remove(&self) {
        if let Some(callback) = &self.on_remove {
            callback();
        }
    }

    /// Layout style of the chip.
    pub fn flex_style(&self) -> FlexDivStyle {
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let width = iron_engine_core::text::layout::TextLayout::shape_styled(&self.label, &label)
            .width
            .ceil()
            + 32.0
            + self.leading_space()
            + self.trailing_space();
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(width.max(64.0)))
            .with_height(CssValue::Dp(self.metrics.row_height(
                self.metrics.components().control.chip_height,
                20.0,
                6.0,
            )))
            .with_padding(0.0, 16.0, 0.0, 16.0)
            .with_gap(8.0);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        style
    }
}

impl Md3Chip {
    fn create_layout_node(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let mut style = self.flex_style();
        style.height = CssValue::Auto;
        engine
            .create_text_node(
                &style,
                ctx,
                iron_engine_core::layout::engine::TextMeasure {
                    wrap: iron_engine_core::layout::engine::TextMeasureWrap::PLAIN,
                    text: self.label.clone(),
                    size_dp: label.size,
                    weight: label.weight,
                    line_height: label.line_height,
                    horizontal_padding: self.leading_space() + self.trailing_space(),
                    fixed_height: self.metrics.row_height(
                        self.metrics.components().control.chip_height,
                        20.0,
                        6.0,
                    ) - label.line_height,
                },
            )
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
}

impl Md3Chip {
    crate::interaction_event_builders!(field interaction);

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.kind == ChipKind::Input && !self.disabled {
            match event.kind {
                // Removal by keyboard (Backspace/Delete) or the accessible action.
                DomEventKind::KeyDown {
                    key_code: vk::Backspace | vk::Delete,
                    ..
                } => {
                    self.remove();
                    return EventResponse::Consumed;
                }
                DomEventKind::AccessibilityItem { target, activate }
                    if target == self.remove_id =>
                {
                    if activate {
                        self.remove();
                    }
                    return EventResponse::Consumed;
                }
                DomEventKind::Click
                    if self
                        .remove_rect(rect)
                        .contains_point(event.client_x, event.client_y) =>
                {
                    self.remove();
                    return EventResponse::Consumed;
                }
                _ => {}
            }
        }
        let before = self.layer.clone();
        let (response, activate) = self.layer.control_event(self.disabled, event, rect);
        if activate {
            let room = self.leading_space();
            self.activate();
            self.mark_look(room);
        } else if response != EventResponse::Ignored || self.layer != before {
            // Hover, press or focus: repaint and let the state layer tick.
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.set_label(label);
        }
        let selected = self.sync_selected();
        self.layer.set_selected(self.is_selected);
        self.layer.tick(dt, self.disabled) || selected
    }
}

impl Widget for Md3Chip {
    fn ignores_position(&self) -> bool {
        true
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let _ = (point, rect);
        self.cursor.resolve(self.disabled)
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    /// Retained layout. Setters, `as_any_mut` and events mark the
    /// chip; a public field written on an owned chip is caught by the layout
    /// key (label and leading/trailing space). Paint is not retained: the
    /// state layer and the public fields change what is drawn.
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.layout_key == Some(self.current_layout_key())
    }

    fn tick_idle(&self) -> bool {
        self.interaction.is_idle() && !self.retained.flags().needs_tick()
    }

    // Every field that changes the look is private and its setter
    // marks, so the paint is retained (it was repainted on every frame).

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_selected();
        if self.metrics != ctx.ui_metrics || !std::ptr::eq(self.strings, ctx.strings()) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        // The theme's central state-layer opacities.
        if self.layer.set_levels(ctx.state_layers, self.disabled) {
            self.retained.mark(Dirty::PAINT);
        }
        self.layer.set_selected(self.is_selected);
        if self
            .layer
            .sync_styles(StyleSlot::Chip, &self.style, ctx, self.disabled)
        {
            self.retained.mark(Dirty::PAINT);
        }
        // The key stands for the style (label and spaces), so the record
        // keeps a fixed placeholder style instead of shaping the label again.
        let key = self.current_layout_key();
        let placeholder = FlexDivStyle::default();
        if self.layout_key == Some(key) {
            if let Some(node) = self.retained.recall(engine, ctx, &placeholder, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let node = self.create_layout_node(engine, ctx);
        self.layout_key = Some(key);
        self.retained
            .record(engine, start, node, ctx, &placeholder, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let (bg_color, border_color, content) = self.resolve_colors(s);

        let look = StyleSlot::Chip;
        let slot = resolve(theme, look, &self.style, rect.height);
        let border = (border_color.a() > 0)
            .then(|| slot.border.map(|b| (border_color, b.1)))
            .flatten();
        let mode = VariantMode::of(
            self.disabled,
            self.kind == ChipKind::Filter && self.is_selected,
        );
        let (mut slot, shifted) = with_variant(theme, look, &slot, mode, bg_color, border, None);
        let content = if shifted.fill { slot.on_fill } else { content };
        let mix = self
            .layer
            .mix(theme, look, &self.style, rect.height, self.disabled);
        mix.apply(&mut slot);
        let content = mix.content(content);
        instances.push(paint_surface(theme, &slot, rect, clip, 1.0));
        // State layer in the content color.
        instances.extend(self.layer.styled_instance(
            theme,
            &mix,
            rect.to_array(),
            8.0,
            content,
            clip.intersect(rect),
        ));
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let (_, _, fg) = self.resolve_colors(theme.scheme());
        let slot = resolve(theme, StyleSlot::Chip, &self.style, rect.height);
        let from_slot = !self.disabled
            && !(self.kind == ChipKind::Filter && self.is_selected)
            && moved(theme, StyleSlot::Chip, &slot).fill;
        let fg = if from_slot { slot.on_fill } else { fg };
        let fg = self
            .layer
            .mix(
                theme,
                StyleSlot::Chip,
                &self.style,
                rect.height,
                self.disabled,
            )
            .content(fg);
        let icon_space = self.leading_space();
        let trailing = self.trailing_space();
        let width = (rect.width - 32.0 - icon_space - trailing).max(0.0);
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let lines = iron_engine_core::text::layout::wrap_lines_weighted(
            &self.label,
            label.size,
            label.weight,
            width.max(1.0),
        );
        let text_w = lines
            .iter()
            .map(|line| {
                iron_engine_core::text::layout::TextLayout::shape_styled(line, &label).width
            })
            .fold(0.0, f32::max);
        let start =
            (rect.x + (rect.width - text_w - icon_space - trailing) * 0.5).max(rect.x + 8.0);
        let leading_y = rect.y + (rect.height - 18.0) * 0.5;
        if let Some(cmd) = crate::widget_kit::expressive_support::symbol_command(
            self.leading_symbol_codepoint(),
            self.symbol_style,
            start,
            leading_y,
            18,
            fg.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ) {
            text_commands.push(cmd);
        } else if let Some(path) = self.leading() {
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::icon(
                path,
                start,
                leading_y,
                18,
                fg.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
        if self.kind == ChipKind::Input {
            let remove = self.remove_rect(rect);
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::icon(
                md3_icons::Md3IconPaths::CLOSE,
                remove.x + (remove.width - 18.0) * 0.5 - 4.0,
                rect.y + (rect.height - 18.0) * 0.5,
                18,
                fg.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
        let line_height = label.line_height;
        let top = rect.y + (rect.height - lines.len() as f32 * line_height) * 0.5;
        if width > 0.0 {
            for (i, line) in lines.into_iter().enumerate() {
                text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                    line,
                    start + icon_space,
                    top + (i as f32 + 0.5) * line_height + baseline_offset(label.size) - 0.55,
                    &label,
                    fg.to_linear_f32_rgba(),
                    clip.intersect(rect).to_array(),
                ));
            }
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        let before = self.layer.clone();
        self.layer.set_reduced_motion(reduced, self.disabled);
        if self.layer != before {
            self.retained.mark(Dirty::PAINT);
        }
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    crate::autofocus!(widget field autofocus);

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        crate::widget_kit::style::focus_ring(
            theme,
            rect,
            md3_design::app_style::StyleSlot::Chip,
            &self.style,
        )
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.layer.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        // Filter is a toggle; the other kinds are actions.
        let node = if self.kind == ChipKind::Filter {
            AccessibleNode::new(self.id, AccessibilityRole::CheckBox, rect)
                .with_toggled(self.is_selected)
        } else {
            AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
        };
        Some(
            node.with_label(
                self.accessible_label
                    .clone()
                    .unwrap_or_else(|| self.label.clone()),
            )
            .with_focusable(!self.disabled)
            .with_focused(self.layer.focused && !self.disabled)
            .with_disabled(self.disabled),
        )
    }

    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        if self.kind != ChipKind::Input {
            return Vec::new();
        }
        vec![AccessibleNode::new(
            self.remove_id,
            AccessibilityRole::Button,
            self.remove_rect(rect),
        )
        .with_label(fill(self.strings.remove_template, &[self.label.as_str()]))
        .with_disabled(self.disabled)]
    }
}

#[cfg(test)]
mod chip_retained_tests {
    use super::*;
    use iron_engine_core::core::widget::FlexContainer;

    /// Lays out `row` (a chip inside).
    fn lay_out(row: &mut FlexContainer, engine: &mut LayoutEngine) {
        let ctx = CssContext::new(400.0, 100.0);
        engine.begin_pass(Some(ctx.ui_metrics));
        let node = row.laid_out(engine, &ctx);
        let _ = engine.compute_layout(node, 400.0, 100.0);
    }

    fn chip(row: &mut FlexContainer) -> Option<&mut Md3Chip> {
        row.children
            .first_mut()
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Chip>())
    }

    #[test]
    fn chip_is_layout_clean_at_rest_and_dirty_when_its_layout_inputs_change() {
        let mut row = FlexContainer::row().with_child(Md3Chip::filter("👍 1"));
        let mut engine = LayoutEngine::default();
        assert!(!row.layout_clean(), "never laid out");
        lay_out(&mut row, &mut engine);
        assert!(row.layout_clean(), "clean at rest");
        lay_out(&mut row, &mut engine);
        assert!(row.layout_clean(), "still clean after a pass at rest");

        // A new label through the setter needs layout.
        if let Some(chip) = chip(&mut row) {
            chip.set_label("👍 2");
        }
        assert!(!row.layout_clean(), "a new label needs layout");
        lay_out(&mut row, &mut engine);
        assert!(row.layout_clean());

        // Selecting a filter chip adds the check icon (more room).
        if let Some(chip) = chip(&mut row) {
            chip.set_is_selected(true);
        }
        assert!(!row.layout_clean(), "the check icon needs room");
        lay_out(&mut row, &mut engine);
        assert!(row.layout_clean());

        // A public field written on an owned chip, with no mark, is caught by
        // the layout key.
        let mut owned = Md3Chip::filter("a");
        let ctx = CssContext::new(400.0, 100.0);
        engine.begin_pass(Some(ctx.ui_metrics));
        let _ = owned.layout(&mut engine, &ctx);
        assert!(owned.layout_clean());
        owned.label = "a longer label".into();
        assert!(!owned.layout_clean(), "the key sees the new label");
    }

    /// A click that does not change the chip's room asks for paint
    /// only. Every activation marked LAYOUT, so clicking an assist chip, or
    /// toggling a filter chip whose own icon keeps the check out, laid out
    /// again the column of every chip around it (~115 µs with 200).
    #[test]
    fn a_click_that_keeps_the_size_does_not_ask_for_layout() {
        // The chip itself, not through `as_any_mut` (which marks it all).
        let rect = LayoutRect::new(0.0, 0.0, 120.0, 32.0);
        let clicked = |mut chip: Md3Chip| {
            let mut engine = LayoutEngine::default();
            let ctx = CssContext::new(400.0, 100.0);
            engine.begin_pass(Some(ctx.ui_metrics));
            let _ = chip.layout(&mut engine, &ctx);
            assert!(chip.layout_clean());
            let (x, y) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
            chip.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
            chip.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
            chip.handle_event(&DomEvent::click(x, y), rect);
            chip
        };
        let assist = clicked(Md3Chip::new("Help").with_kind(ChipKind::Assist));
        assert!(assist.layout_clean(), "assist: the click keeps the layout");
        let iconed =
            clicked(Md3Chip::filter("Filter").with_leading_icon(md3_icons::Md3IconPaths::CHECK));
        assert!(iconed.is_selected());
        assert!(
            iconed.layout_clean(),
            "a filter chip with its own icon keeps its room"
        );
        // A filter chip without an icon gains the check: it needs room.
        let plain = clicked(Md3Chip::filter("Filter"));
        assert!(plain.is_selected());
        assert!(!plain.layout_clean(), "the check icon needs room");
    }
}

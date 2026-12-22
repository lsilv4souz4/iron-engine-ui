//! # Material 3 Expressive star rating
//!
//! Stars from 0 to `max` (default 5) with a precision of 1.0 or 0.5, drag
//! and click, APG slider keyboard (arrows, Home, End, PageUp/PageDown),
//! `Slider` role with range and textual value ("3 de 5 estrelas" in pt-BR), read-only mode
//! and disabled mode. Each star grows with an Expressive spring when it becomes filled.
//! Each star occupies a 48 dp touch target (theme).

use iron_controls::widget_kit::interaction_events::InteractionEvents;
use std::rc::Rc;

use iron_controls::widget_kit::state_fade::{StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::Elevation;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, key_code, shape, state_layer, ExpressiveSpring,
    InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT,
    KEY_UP, MIN_TOUCH_TARGET_DP,
};

/// Initial spring scale when the star becomes filled.
const POP_FROM_SCALE: f32 = 0.6;
/// Name of the default symbol (Material Symbols).
const DEFAULT_SYMBOL: &str = "star";
/// Fallback star path (viewBox 24) when the font is not embedded.
const STAR_FALLBACK_PATH: &str =
    "M12 17.27L18.18 21l-1.64-7.03L22 9.24l-7.19-.61L12 2 9.19 8.63 2 9.24l5.46 4.73L5.82 21z";

/// Value precision: whole stars or half stars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RatingPrecision {
    /// Whole values (1.0).
    #[default]
    Whole,
    /// Half stars (0.5).
    Half,
}

impl RatingPrecision {
    /// Keyboard and quantization step.
    pub fn step(self) -> f32 {
        match self {
            Self::Whole => 1.0,
            Self::Half => 0.5,
        }
    }
}

/// Star rating. `on_change` fires only for user input
/// (pointer, keyboard or assistive technology); `set_value` is silent.
pub struct Md3Rating {
    /// Widget identifier.
    pub id: WidgetId,
    // These were public fields that change the paint, written with
    // no mark while the rating retained its paint (a write did not show).
    // They are private now, changed through setters that mark.
    label: String,
    disabled: bool,
    readonly: bool,
    value: f32,
    max: u32,
    precision: RatingPrecision,
    /// Locale of the last layout (pt-BR until the first one); formats the accessible value.
    locale: Locale,
    /// Text table of the last layout (pt-BR until the first one).
    strings: &'static UiStrings,
    /// Codepoint of the Material Symbol; `None` when the symbol does not exist.
    symbol: Option<char>,
    dragging: bool,
    flags: InteractionFlags,
    on_change: Option<Rc<dyn Fn(f32)>>,
    value_bind: Option<Bind<f32>>,
    disabled_bind: Option<Bind<bool>>,
    readonly_bind: Option<Bind<bool>>,
    /// One scale spring per star.
    springs: Vec<ExpressiveSpring>,
    /// Touch target (theme), read from the `CssContext` at layout.
    min_touch: f32,
    /// Metrics of the theme (star glyph size), read from the `CssContext` at layout.
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Per-instance state styles over the theme's `Rating` slot.
    style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    fade: StateFade,
    retained: Retained,
    reduced_motion: bool,
    /// Text direction of the last layout; in RTL the first star
    /// is on the right, and Left increases.
    rtl: bool,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
}

impl std::fmt::Debug for Md3Rating {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Rating")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("value", &self.current())
            .field("max", &self.max)
            .field("precision", &self.precision)
            .field("disabled", &self.disabled)
            .field("readonly", &self.readonly)
            .finish_non_exhaustive()
    }
}

fn make_springs(count: u32) -> Vec<ExpressiveSpring> {
    (0..count)
        .map(|_| ExpressiveSpring::new(1.0, SpringPreset::FastSpatial, 0.001))
        .collect()
}

impl Md3Rating {
    /// Rating with `max` = 5 and whole precision. `label` is the accessible name;
    /// `value` is a number or a `Signal<f32>` (a writable signal receives the user's input).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>, value: impl Into<Prop<f32>>) -> Self {
        let (value, value_bind) = value.into().into_parts();
        let mut rating = Self {
            id: WidgetId::next(),
            label: label.into(),
            disabled: false,
            readonly: false,
            value: 0.0,
            max: 5,
            precision: RatingPrecision::Whole,
            locale: Locale::default(),
            strings: UiStrings::of(Locale::default()),
            symbol: md3_icons::find_symbol(DEFAULT_SYMBOL).map(|s| s.codepoint),
            dragging: false,
            flags: InteractionFlags::default(),
            interaction: InteractionEvents::NONE,
            on_change: None,
            value_bind: None,
            disabled_bind: None,
            readonly_bind: None,
            springs: make_springs(5),
            min_touch: MIN_TOUCH_TARGET_DP,
            metrics: Default::default(),
            style: StyleOverride::NONE,
            fade: StateFade::default(),
            retained: Retained::new(),
            reduced_motion: false,
            rtl: false,
        };
        rating.value = if value.is_finite() {
            value.clamp(0.0, rating.max as f32)
        } else {
            0.0
        };
        rating.value_bind = value_bind.map(|b| b.marking(rating.retained.handle(), Dirty::PAINT));
        rating
    }

    with_id_builder!();
    iron_controls::style_override_builders!();

    /// The interaction state the style follows: hover and press only while
    /// the rating takes input, `dragged` while the pointer drags over the
    /// stars.
    fn interaction_state(&self) -> InteractionState {
        if self.readonly && !self.disabled {
            return InteractionState::REST.focused(self.flags.focus_shown());
        }
        self.flags
            .interaction(self.disabled, InteractionState::REST.dragged(self.dragging))
    }

    /// What the theme and the instance set for the current interaction
    /// state, for a rating `height` dp tall.
    fn state_mix(&self, theme: &ThemeManager, height: f32) -> StateMix {
        self.fade
            .mix(theme, StyleSlot::Rating, &self.style, height, || {
                self.interaction_state()
            })
    }

    /// Number of stars (minimum 1).
    pub fn with_max(mut self, max: u32) -> Self {
        self.max = max.max(1);
        self.springs = make_springs(self.max);
        self.value = self.value.clamp(0.0, self.max as f32);
        self
    }

    /// Precision 1.0 or 0.5; the value is re-quantized.
    pub fn with_precision(mut self, precision: RatingPrecision) -> Self {
        self.precision = precision;
        self.value = self.value.clamp(0.0, self.max as f32);
        self
    }

    /// Read-only mode: shows the value, ignores pointer and keyboard.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_readonly(mut self, readonly: impl Into<Prop<bool>>) -> Self {
        let (readonly, bind) = readonly.into().into_parts();
        self.readonly = readonly;
        self.readonly_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    with_disabled_prop_builder!(
        /// Disables (or enables) the rating, with a fixed or reactive value.
        bind_mark Dirty::PAINT
    );

    /// Sets the callback invoked with the new value when the user changes it.
    pub fn with_on_change(mut self, callback: impl Fn(f32) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Replaces the symbol with a Material Symbol by name (for example `"favorite"`).
    /// An unknown name keeps the default star.
    pub fn with_icon(mut self, name: &str) -> Self {
        if let Some(symbol) = md3_icons::find_symbol(name) {
            self.symbol = Some(symbol.codepoint);
        }
        self
    }

    /// Current value, already quantized by the precision.
    pub fn value(&self) -> f32 {
        self.current()
    }

    /// Accessible name of the rating.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// A new accessible name (not painted).
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Whether the rating is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the rating (repaints it). A bound source keeps
    /// writing its own value.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether the rating is read-only.
    pub fn is_readonly(&self) -> bool {
        self.readonly
    }

    /// Read-only or interactive (repaints it). A bound source keeps writing
    /// its own value.
    pub fn set_readonly(&mut self, readonly: bool) {
        if self.readonly != readonly {
            self.readonly = readonly;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Maximum number of stars.
    pub fn max(&self) -> u32 {
        self.max
    }

    /// Value precision (whole or half star).
    pub fn precision(&self) -> RatingPrecision {
        self.precision
    }

    /// Whether the user is dragging over the stars.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Accessible value text: "3 de 5 estrelas" or "2,5 de 5 estrelas" (pt-BR).
    pub fn value_text(&self) -> String {
        let digits = match self.precision {
            RatingPrecision::Whole => 0,
            RatingPrecision::Half => 1,
        };
        let number = NumberFormat::for_locale(self.locale)
            .with_fraction_digits(0, digits)
            .format(f64::from(self.current()));
        let max = self.max.to_string();
        fill(self.strings.rating_value_template, &[&number, &max])
    }

    /// Programmatic change (clamped and quantized); does not invoke `on_change`.
    pub fn set_value(&mut self, value: f32) {
        let next = self.snap(value);
        self.store(next);
        if let Some(bind) = &self.value_bind {
            bind.write(next);
        }
    }

    fn interactive(&self) -> bool {
        !self.disabled && !self.readonly
    }

    /// Displayed value: the constructed one, quantized by the current precision. The raw
    /// value is kept so that `with_precision(Half)` after `new(…, 2.5)`
    /// preserves the half star.
    fn current(&self) -> f32 {
        self.snap(self.value)
    }

    /// Quantizes `value` to the precision, limited to `0..=max`.
    fn snap(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.value.clamp(0.0, self.max as f32);
        }
        let clamped = value.clamp(0.0, self.max as f32);
        let step = self.precision.step();
        ((clamped / step).round() * step).clamp(0.0, self.max as f32)
    }

    /// Stores the value, triggers the spring of the stars that just became
    /// filled and marks the paint. Does not call callbacks.
    fn store(&mut self, next: f32) {
        if (next - self.current()).abs() <= f32::EPSILON {
            return;
        }
        let previous = self.current();
        self.value = next;
        for (index, spring) in self.springs.iter_mut().enumerate() {
            let star = index as f32;
            if previous <= star && next > star {
                spring.snap_to(POP_FROM_SCALE);
                spring.set_target(1.0);
            }
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// User input: stores and notifies `on_change` once per new value.
    fn commit(&mut self, target: f32) -> EventResponse {
        let next = self.snap(target);
        if (next - self.current()).abs() > f32::EPSILON {
            iron_controls::widget_kit::feedback::selection();
            self.store(next);
            if let Some(bind) = &self.value_bind {
                bind.write(next);
            }
            if let Some(cb) = &self.on_change {
                cb(next);
            }
        }
        EventResponse::Consumed
    }

    /// Value under `x`: half star on the left half of the star (when the
    /// precision is 0.5), whole star on the right.
    fn value_at(&self, rect: LayoutRect, x: f32) -> f32 {
        let max = self.max as f32;
        let cell = rect.width / max;
        if cell.is_nan() || cell <= 0.0 {
            return self.current();
        }
        let offset = if self.rtl {
            rect.x + rect.width - x
        } else {
            x - rect.x
        };
        let position = (offset / cell).clamp(0.0, max);
        let index = position.floor().min(max - 1.0);
        let within = position - index;
        let raw = match self.precision {
            RatingPrecision::Whole => index + 1.0,
            RatingPrecision::Half if within <= 0.5 => index + 0.5,
            RatingPrecision::Half => index + 1.0,
        };
        self.snap(raw)
    }

    /// Area of one star inside `rect`.
    fn star_rect(&self, rect: LayoutRect, index: u32) -> LayoutRect {
        let cell = rect.width / self.max as f32;
        let x = if self.rtl {
            rect.x + rect.width - cell * (index as f32 + 1.0)
        } else {
            rect.x + cell * index as f32
        };
        LayoutRect::new(x, rect.y, cell, rect.height)
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= Bind::sync(self.readonly_bind.as_ref(), &mut self.readonly);
        if let Some(value) = self.value_bind.as_ref().and_then(Bind::take) {
            let next = self.snap(value);
            if (next - self.current()).abs() > f32::EPSILON {
                self.store(next);
                changed = true;
            }
        }
        changed
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
    ) -> (Argb, Argb) {
        if self.disabled {
            (
                disabled_content_with(s.on_surface, levels),
                disabled_container_with(s.on_surface, levels),
            )
        } else {
            (s.primary, s.on_surface_variant)
        }
    }

    fn key_target(&self, key: u32) -> Option<f32> {
        let step = self.precision.step();
        let max = self.max as f32;
        // In RTL, Left increases and Right decreases.
        let (right, left) = if self.rtl {
            (KEY_LEFT, KEY_RIGHT)
        } else {
            (KEY_RIGHT, KEY_LEFT)
        };
        match key {
            k if k == right || k == KEY_UP => Some(self.current() + step),
            k if k == left || k == KEY_DOWN => Some(self.current() - step),
            KEY_PAGE_UP => Some(self.current() + 1.0),
            KEY_PAGE_DOWN => Some(self.current() - 1.0),
            KEY_HOME => Some(0.0),
            KEY_END => Some(max),
            _ => None,
        }
    }
}

impl Md3Rating {
    iron_controls::interaction_event_builders!(field interaction);

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        let changed = self.sync_props();
        let mut active = false;
        for spring in &mut self.springs {
            active |= spring.tick(dt);
        }
        let live = self.fade.is_styled().then(|| self.interaction_state());
        active |= self.fade.tick(|| live.unwrap_or_default(), dt);
        if active || changed {
            self.retained.mark(Dirty::PAINT);
        }
        changed || active
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let inside = rect.contains_point(event.client_x, event.client_y);
        if self.interactive() {
            match event.kind {
                DomEventKind::PointerDown { x, .. } if inside => {
                    self.dragging = true;
                    self.flags.pressed = true;
                    let target = self.value_at(rect, x);
                    return self.commit(target);
                }
                DomEventKind::PointerMove { x, .. } if self.dragging => {
                    let target = self.value_at(rect, x);
                    return self.commit(target);
                }
                DomEventKind::PointerUp { .. } if self.dragging => {
                    self.dragging = false;
                    self.flags.pressed = false;
                    return EventResponse::Consumed;
                }
                DomEventKind::Click if inside => return EventResponse::Consumed,
                DomEventKind::PointerCancel | DomEventKind::Blur => self.dragging = false,
                _ => {}
            }
        }
        if let Some(response) = self.flags.handle(event, rect, self.disabled) {
            return response;
        }
        if !self.interactive() {
            return EventResponse::Ignored;
        }
        if let DomEventKind::AccessibilitySetValue(text) = &event.kind {
            return match text.trim().parse::<f32>() {
                Ok(v) => self.commit(v),
                Err(_) => EventResponse::Ignored,
            };
        }
        let Some(key) = key_code(event) else {
            return EventResponse::Ignored;
        };
        match self.key_target(key) {
            Some(target) => self.commit(target),
            None => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3Rating {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_controls::interactive_leaf!(retained, interaction);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for spring in &mut self.springs {
            spring.set_motion(&ctx.motion);
        }
        if ctx.locale != self.locale {
            self.locale = ctx.locale;
            self.retained.mark(Dirty::PAINT);
        }
        self.strings = ctx.strings();
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
            }
        }
        self.sync_props();
        self.metrics = ctx.ui_metrics;
        self.min_touch = ctx.ui_metrics.components().touch_target;
        self.rtl = ctx.is_rtl();
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::Rating, &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT);
        }
        let width = self.min_touch * self.max as f32;
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(self.min_touch));
        style.min_width = CssValue::Dp(width);
        style.min_height = CssValue::Dp(self.min_touch);
        style.flex_shrink = 0.0;
        // The allocation depends only on the star count and the touch target,
        // both captured by `style`, so the memo needs no extra key.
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
        // The rating paints no background by itself: the instance style or a
        // state style that sets a fill, a border or a state layer gets one
        // around the stars, at rest too when the instance sets it at rest.
        let mix = self.state_mix(theme, rect.height);
        if !mix.is_empty() || !self.style.rest_is_empty() {
            let look = OwnLook {
                fill: Argb::TRANSPARENT,
                border: None,
                elevation: Elevation::Level0,
                radii: theme.slot(StyleSlot::Rating, rect.height).radii.to_array(),
                content: Argb::TRANSPARENT,
            }
            .styled(
                theme,
                StyleSlot::Rating,
                &self.style,
                VariantMode::of(self.disabled, false),
                rect.height,
                &mix,
            );
            let (border, width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
            let layer = mix.layer_opacity(0.0);
            if look.fill.a() > 0 || (border.a() > 0 && width > 0.0) || layer > 0.0 {
                let mut surface = shape(rect, clip, look.radii, look.fill, border, width);
                if look.elevation != Elevation::Level0 {
                    surface = surface.with_elevation(look.elevation);
                }
                surface.state_color = state_layer(mix.layer_color(theme.scheme().primary), layer);
                out.push(surface);
            }
        }
        // Every star is a glyph (or fallback path) drawn by `render_text`.
        // Focus ring only when focused; without focus nothing is emitted.
        // Focus-visible.
        if self.flags.focused
            && !self.disabled
            && iron_engine_core::core::interaction::focus_visible()
        {
            let focus = theme.focus_indicator();
            out.push(GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: clip.intersect(rect).to_array(),
                corner_radii: iron_controls::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::ExtraSmall,
                    0.0,
                ),
                border_color: focus.color(theme.scheme().primary).to_linear_f32_rgba(),
                notch_data: [0.0, 0.0, focus.width, 0.0],
                ..Default::default()
            });
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (filled, empty) = self.colors(theme.scheme(), &theme.state_layers());
        // The content color of a state style is the filled stars'; the empty
        // outline keeps its own color so the two still tell apart.
        let filled = self.state_mix(theme, rect.height).content(filled);
        let use_symbol = self
            .symbol
            .filter(|_| md3_icons::MaterialSymbolStyle::Outlined.is_available());
        for index in 0..self.max {
            let cell = self.star_rect(rect, index);
            let Some(spring) = self.springs.get(index as usize) else {
                continue;
            };
            let scale = spring.value().max(0.0);
            let size = (self.metrics.components().rating.glyph * scale)
                .round()
                .max(1.0) as u32;
            let x = cell.x + (cell.width - size as f32) * 0.5;
            let y = cell.y + (cell.height - size as f32) * 0.5;
            let fraction = (self.current() - index as f32).clamp(0.0, 1.0);
            // Outline layer first, then the fill clipped to the filled share.
            push_star(
                use_symbol,
                x,
                y,
                size,
                empty,
                clip.intersect(rect).to_array(),
                out,
            );
            if fraction > 0.0 {
                // In RTL the full part grows from the right edge of the star.
                let fill_x = if self.rtl {
                    cell.x + cell.width * (1.0 - fraction)
                } else {
                    cell.x
                };
                let fill_clip = LayoutRect::new(fill_x, cell.y, cell.width * fraction, cell.height);
                push_star(
                    use_symbol,
                    x,
                    y,
                    size,
                    filled,
                    clip.intersect(fill_clip).to_array(),
                    out,
                );
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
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

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.dragging.then_some(self.id)
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` already paints the focus ring around the whole rating.
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        for spring in &mut self.springs {
            spring.set_reduced_motion(reduced);
        }
        self.fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.value_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.readonly_bind.as_ref(), &wake);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let range = AccessibleRange::new(f64::from(self.current()), 0.0, f64::from(self.max))
            .with_step(f64::from(self.precision.step()));
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Slider, rect)
                .with_label(self.label.clone())
                .with_value(self.value_text())
                .with_range(range)
                .with_focusable(!self.disabled)
                .with_focused(self.flags.focused && !self.disabled)
                .with_disabled(self.disabled),
        )
    }
}

/// One star: Material Symbol glyph when the font is embedded, otherwise
/// the fallback vector path.
fn push_star(
    symbol: Option<char>,
    x: f32,
    y: f32,
    size: u32,
    color: Argb,
    clip: [f32; 4],
    out: &mut Vec<TextDrawCommand>,
) {
    let rgba = color.to_linear_f32_rgba();
    match symbol {
        Some(codepoint) => out.push(TextDrawCommand::symbol(
            codepoint,
            md3_icons::MaterialSymbolStyle::Outlined,
            x,
            y,
            size,
            rgba,
            clip,
        )),
        None => out.push(TextDrawCommand::icon(
            STAR_FALLBACK_PATH,
            x,
            y,
            size,
            rgba,
            clip,
        )),
    }
}

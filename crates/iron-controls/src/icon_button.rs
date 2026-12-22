//! # Material 3 Expressive icon button
//!
//! Four variants (standard, filled, tonal, outlined), toggle mode
//! (selected with a filled icon and square shape), five M3 Expressive sizes
//! (32/40/56/96/136 dp), three widths and a minimum touch target of
//! 48 dp. The accessible name is required in the constructor.

use crate::widget_kit::interaction_events::InteractionEvents;
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{ResolvedSlot, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::{CornerRadius4, CornerRole};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widget_kit::expressive_support::{
    centered, disabled_container_with, disabled_content_with, is_activation_key,
    is_activation_repeat, state_layer, ExpressiveSpring, InteractionFlags, MIN_TOUCH_TARGET_DP,
};
use crate::widget_kit::style::{paint_surface, resolve, with_variant, StyleOverride, VariantMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// M3 icon button variant.
pub enum IconButtonVariant {
    #[default]
    /// Standard icon button without fill.
    Standard,
    /// Filled icon button.
    Filled,
    /// Tonal icon button.
    Tonal,
    /// Outlined icon button.
    Outlined,
}

/// M3 Expressive icon button sizes (container height 32/40/56/96/136 dp).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconButtonSize {
    /// Extra small size.
    ExtraSmall,
    #[default]
    /// Small size.
    Small,
    /// Medium size.
    Medium,
    /// Large size.
    Large,
    /// Extra large size.
    ExtraLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Icon button width class.
pub enum IconButtonWidth {
    /// Narrow width.
    Narrow,
    #[default]
    /// Default width.
    Default,
    /// Wide width.
    Wide,
}

/// Token row of one icon button size, all values in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconButtonMetrics {
    /// Container height, in dp.
    pub container_height: f32,
    /// Container width, in dp.
    pub container_width: f32,
    /// Icon size, in dp.
    pub icon_size: u32,
    /// Corner role of the square (selected) shape.
    pub square_corner: CornerRole,
    /// Corner role while pressed.
    pub pressed_corner: CornerRole,
    /// Outline width, in dp.
    pub outline_width: f32,
}

impl IconButtonSize {
    /// Index of this size in the shared scale
    /// ([`size_scale`](crate::widget_kit::size_scale)).
    pub fn scale_index(self) -> usize {
        match self {
            Self::ExtraSmall => 0,
            Self::Small => 1,
            Self::Medium => 2,
            Self::Large => 3,
            Self::ExtraLarge => 4,
        }
    }

    /// Returns the metrics for this size with the given width class. The
    /// height, the square and pressed corners and the outline come from the
    /// scale shared with the button
    /// ([`size_scale`](crate::widget_kit::size_scale)); the icon and the
    /// widths are the icon button's own.
    pub fn metrics(self, width: IconButtonWidth) -> IconButtonMetrics {
        // (icon, narrow, default, wide)
        let (icon, narrow, default, wide) = match self {
            Self::ExtraSmall => (20, 28.0, 32.0, 40.0),
            Self::Small => (24, 32.0, 40.0, 52.0),
            Self::Medium => (24, 48.0, 56.0, 72.0),
            Self::Large => (32, 64.0, 96.0, 128.0),
            Self::ExtraLarge => (40, 104.0, 136.0, 184.0),
        };
        let step = crate::widget_kit::size_scale::step(self.scale_index());
        IconButtonMetrics {
            container_height: step.container_height,
            container_width: match width {
                IconButtonWidth::Narrow => narrow,
                IconButtonWidth::Default => default,
                IconButtonWidth::Wide => wide,
            },
            icon_size: icon,
            square_corner: step.square_corner,
            pressed_corner: step.pressed_corner,
            outline_width: step.outline_width,
        }
    }
}

/// Round → square → pressed corner morph shared by icon and toggle buttons.
/// `progress` 0 is round, 1 is square, 2 is the pressed shape.
pub fn morph_corners(round: f32, square: f32, pressed: f32, progress: f32) -> CornerRadius4 {
    let round = CornerRadius4::all(round);
    let square = CornerRadius4::all(square);
    if progress <= 1.0 {
        round.interpolate(square, progress)
    } else {
        square.interpolate(CornerRadius4::all(pressed), progress - 1.0)
    }
}

/// Icon button. `on_click` fires once per activation (pointer or Enter/Space);
/// toggleable buttons also report the new state through `on_change`.
#[derive(Clone)]
pub struct Md3IconButton {
    /// Widget identifier.
    pub id: WidgetId,
    /// Tooltip shown on hover and keyboard focus.
    tooltip: Option<crate::menus::menu::Md3Tooltip>,
    /// Icon name (Material Symbol).
    pub icon: &'static str,
    /// Icon shown while selected (usually the filled glyph).
    pub selected_icon: Option<&'static str>,
    /// Material Symbol drawn instead of `icon` when its font is embedded.
    pub symbol: Option<char>,
    /// Symbol shown when selected, if any.
    pub selected_symbol: Option<char>,
    /// Material symbol style.
    pub symbol_style: md3_icons::MaterialSymbolStyle,
    /// Accessible name of the button.
    pub accessible_name: String,
    /// Visual variant.
    pub variant: IconButtonVariant,
    /// Size.
    pub size: IconButtonSize,
    /// Width class.
    pub width: IconButtonWidth,
    /// Whether the button can be toggled.
    pub toggleable: bool,
    /// Selected state ([`with_selected`](Self::with_selected)).
    selected: bool,
    /// The selection's source when it is a signal (two-way: a user toggle
    /// writes back to a writable signal).
    selected_bind: Option<Bind<bool>>,
    /// Whether the button is disabled.
    pub disabled: bool,
    /// Callback fired on click.
    pub on_click: Option<std::rc::Rc<dyn Fn()>>,
    /// Callback fired after a user toggle, with the new state
    /// ([`with_on_change`](Self::with_on_change)).
    on_change: crate::widget_kit::callback::Callback<dyn Fn(bool)>,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    flags: InteractionFlags,
    state_motion: InteractiveTransition,
    /// Central state-layer opacities, cached from the theme in `layout`.
    state_layers: md3_design::tokens::StateLayerOpacity,
    /// Animated change between the styles of two interaction states.
    fade: crate::widget_kit::state_fade::StateFade,
    /// MD3 press ripple.
    ripple: crate::widget_kit::ripple::Ripple,
    shape_motion: ExpressiveSpring,
    /// Explicit changes over the theme's `IconButton` slot.
    style: StyleOverride,
    /// Shape changes on selection (M3 Expressive); off by default.
    expressive_selection: bool,
    /// Theme touch target, read from `CssContext` in layout.
    min_touch: f32,
    /// The common icon button sizes of the theme of the last layout.
    base: md3_design::IconButtonBaseMetrics,
    /// Retained layout and tick scheduling state.
    retained: Retained,
    reduced_motion: bool,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The loading state: a spinner in the icon's place, no activation.
    loading: crate::widget_kit::loading::Loading,
}

impl std::fmt::Debug for Md3IconButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3IconButton")
            .field("id", &self.id)
            .field("accessible_name", &self.accessible_name)
            .field("variant", &self.variant)
            .field("size", &self.size)
            .field("width", &self.width)
            .field("toggleable", &self.toggleable)
            .field("selected", &self.selected)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3IconButton {
    /// `accessible_name` is announced by screen readers; icon buttons have no
    /// visible label, so it is required.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(icon: &'static str, accessible_name: impl Into<String>) -> Self {
        Self {
            id: WidgetId::next(),
            tooltip: None,
            icon,
            selected_icon: None,
            symbol: None,
            selected_symbol: None,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            accessible_name: accessible_name.into(),
            variant: IconButtonVariant::Standard,
            size: IconButtonSize::Small,
            width: IconButtonWidth::Default,
            toggleable: false,
            selected: false,
            selected_bind: None,
            disabled: false,
            on_click: None,
            on_change: crate::widget_kit::callback::Callback::none(),
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            flags: InteractionFlags::default(),
            interaction: InteractionEvents::NONE,
            loading: crate::widget_kit::loading::Loading::new(),
            state_motion: InteractiveTransition::default(),
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            fade: Default::default(),
            ripple: Default::default(),
            shape_motion: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001),
            style: StyleOverride::NONE,
            expressive_selection: false,
            min_touch: MIN_TOUCH_TARGET_DP,
            base: md3_design::IconButtonBaseMetrics::MATERIAL3,
            retained: Retained::new(),
            reduced_motion: false,
            cursor: iron_engine_core::core::cursor::WidgetCursor::new(Some(
                iron_engine_core::core::cursor::CursorIcon::Default,
            )),
        }
    }

    /// Sets the visual variant.
    pub fn with_variant(mut self, variant: IconButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets the size.
    pub fn with_size(mut self, size: IconButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Sets the width class.
    pub fn with_width(mut self, width: IconButtonWidth) -> Self {
        self.width = width;
        self
    }

    /// Changes the size and marks the button for layout and paint, but only if it changed.
    /// Prefer this setter over writing the public `size` field, which does not mark the
    /// widget dirty.
    pub fn set_size(&mut self, size: IconButtonSize) {
        if self.size != size {
            self.size = size;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Changes the width and marks the button for layout and paint, but only if it changed.
    /// Prefer this setter over writing the public `width` field, which does not mark the
    /// widget dirty.
    pub fn set_width(&mut self, width: IconButtonWidth) {
        if self.width != width {
            self.width = width;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    /// Plain tooltip (the library's [`Md3Tooltip`](crate::menus::menu::Md3Tooltip))
    /// shown below the button while it is hovered or has keyboard focus.
    pub fn with_tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(crate::menus::menu::Md3Tooltip::new(text));
        self
    }

    /// Tooltip with a keyboard shortcut, shown as `"Play (Space)"`.
    pub fn with_tooltip_shortcut(self, text: impl Into<String>, shortcut: &str) -> Self {
        let text = text.into();
        self.with_tooltip(format!("{text} ({shortcut})"))
    }

    /// The tooltip text, if any.
    pub fn tooltip_text(&self) -> Option<&str> {
        self.tooltip.as_ref().map(|t| t.text())
    }

    /// The tooltip placed for the button at `anchor`, when it shows.
    pub fn visible_tooltip(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
    ) -> Option<crate::menus::menu::Md3Tooltip> {
        if self.disabled || !(self.flags.hovered || self.flags.focused) {
            return None;
        }
        Some(self.tooltip.as_ref()?.placed_for(anchor, clip))
    }

    /// Draws the Material Symbol `name` (for example `"play_arrow"`) when the font of
    /// [`with_symbol_style`](Self::with_symbol_style) is embedded; `icon` stays the fallback.
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = crate::widget_kit::icon_lookup::symbol_codepoint("Md3IconButton", name);
        self
    }
    /// Sets the symbol shown when selected.
    pub fn with_selected_symbol(mut self, name: &str) -> Self {
        self.selected_symbol =
            crate::widget_kit::icon_lookup::symbol_codepoint("Md3IconButton", name);
        self
    }
    /// Sets the symbol style.
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self
    }
    /// Makes the button a toggle; `selected_icon` replaces the icon while
    /// selected. The state comes from [`with_selected`](Self::with_selected)
    /// (not selected by default).
    pub fn toggleable(mut self, selected_icon: Option<&'static str>) -> Self {
        self.toggleable = true;
        self.selected_icon = selected_icon;
        self.shape_motion.snap_to(self.morph_target());
        self
    }

    /// Sets whether the button is selected, and makes it a toggle
    /// (builder): a plain bool or a graph `Signal<bool>`/`Computed`. A
    /// writable signal also receives the user's toggles (two-way, like
    /// `Md3ToggleButton::with_selected` and `Md3Chip::with_selected`).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<bool>>) -> Self {
        let (selected, bind) = selected.into().into_parts();
        self.toggleable = true;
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

    /// Turns on the expressive selection of official M3: on selection, the shape changes
    /// (round → square) and the outlined variant becomes an inverted fill. Off by
    /// default: the shape stays fixed and the selected state is indicated by color only.
    pub fn with_expressive_selection(mut self, on: bool) -> Self {
        self.expressive_selection = on;
        self.shape_motion.snap_to(self.morph_target());
        self
    }

    with_disabled_builder!(
        /// Sets whether the button is disabled.
        field disabled
    );

    with_cursor_builders!(field cursor, default "the arrow, like the native buttons");

    /// Sets the click callback.
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_click = Some(std::rc::Rc::new(callback));
        self
    }

    /// Toggleable button: called with the new state after the user
    /// toggles it (a click, Enter or Space, the accessibility action). Not
    /// called by [`set_selected`](Self::set_selected).
    pub fn with_on_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }

    /// Programmatic change; does not invoke callbacks (a bound signal is
    /// written).
    pub fn set_selected(&mut self, selected: bool) {
        let selected = selected && self.toggleable;
        if self.selected != selected {
            self.selected = selected;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if let Some(bind) = &self.selected_bind {
            bind.write(selected);
        }
    }

    /// Whether the button is selected.
    pub fn is_selected(&self) -> bool {
        self.toggleable && self.selected
    }

    /// Whether the pointer is over the button.
    pub fn is_hovered(&self) -> bool {
        self.flags.hovered
    }

    /// Whether the button is pressed.
    pub fn is_pressed(&self) -> bool {
        self.flags.pressed
    }

    /// Metrics of the current size and width.
    pub fn metrics(&self) -> IconButtonMetrics {
        let mut m = self.size.metrics(self.width);
        // The common size takes its container and icon from the theme.
        if self.size == IconButtonSize::Small {
            m.container_height = self.base.size;
            m.container_width = match self.width {
                IconButtonWidth::Narrow => self.base.narrow_width,
                IconButtonWidth::Default => self.base.size,
                IconButtonWidth::Wide => self.base.wide_width,
            };
            m.icon_size = self.base.icon_size.round().max(1.0) as u32;
        }
        m
    }

    /// Layout allocation: the container grown to the 48 dp touch target.
    pub fn touch_target(&self) -> (f32, f32) {
        let m = self.metrics();
        (
            m.container_width.max(self.min_touch),
            m.container_height.max(self.min_touch),
        )
    }

    /// Visible container centered in the allocated touch target.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        let m = self.metrics();
        centered(rect, m.container_width, m.container_height)
    }

    fn morph_target(&self) -> f32 {
        if !self.expressive_selection {
            0.0
        } else if self.flags.pressed && !self.disabled {
            2.0
        } else if self.is_selected() && self.expressive_selection {
            1.0
        } else {
            0.0
        }
    }

    style_override_builders!();

    /// Current (possibly animating) corner radii of the container: the round
    /// shape is the theme's `IconButton` slot (or this button's style), the
    /// expressive square and pressed shapes come from the size.
    pub fn corner_radii(&self, theme: &ThemeManager) -> CornerRadius4 {
        let m = self.metrics();
        let side = m.container_height.min(m.container_width);
        let slot = resolve(theme, StyleSlot::IconButton, &self.style, side);
        if self.style.radii.is_some() {
            return slot.radii;
        }
        let shape = &theme.tokens().shape;
        morph_corners(
            slot.radii.top_left,
            shape.radius(m.square_corner, side),
            shape.radius(m.pressed_corner, side),
            self.shape_motion.value(),
        )
    }

    /// What the container paints, and the content color: the variant table
    /// while the slot keeps its built-in values; fill, border and elevation
    /// that the theme or this button's style moved win over it. What the
    /// theme or the instance sets for the current interaction state goes on
    /// top (the returned mix also carries the state-layer fields).
    fn painted(
        &self,
        theme: &ThemeManager,
    ) -> (ResolvedSlot, Argb, crate::widget_kit::state_fade::StateMix) {
        let m = self.metrics();
        let side = m.container_height.min(m.container_width);
        let slot = resolve(theme, StyleSlot::IconButton, &self.style, side);
        let (container, content, outline) = self.resolve_colors(theme.scheme());
        let state = self.is_selected();
        let (mut out, shifted) = with_variant(
            theme,
            StyleSlot::IconButton,
            &slot,
            VariantMode::of(self.disabled, state),
            container,
            (outline.a() > 0).then_some((outline, m.outline_width)),
            None,
        );
        out.radii = self.corner_radii(theme);
        let content = if shifted.fill { slot.on_fill } else { content };
        let mix = self
            .fade
            .mix(theme, StyleSlot::IconButton, &self.style, side, || {
                self.interaction_state()
            });
        mix.apply(&mut out);
        (out, mix.content(content), mix)
    }

    /// The interaction state the style by state answers to.
    fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        self.flags.interaction(
            self.disabled,
            md3_design::app_style::InteractionState::REST.selected(self.is_selected()),
        )
    }

    /// (container, content, outline) colors from the theme roles.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb) {
        let selected = self.is_selected();
        if self.disabled {
            let container = match self.variant {
                IconButtonVariant::Filled | IconButtonVariant::Tonal => {
                    disabled_container_with(s.on_surface, &self.state_layers)
                }
                IconButtonVariant::Outlined if selected => {
                    disabled_container_with(s.on_surface, &self.state_layers)
                }
                _ => Argb::TRANSPARENT,
            };
            let outline = if self.variant == IconButtonVariant::Outlined && !selected {
                disabled_container_with(s.on_surface, &self.state_layers)
            } else {
                Argb::TRANSPARENT
            };
            return (
                container,
                disabled_content_with(s.on_surface, &self.state_layers),
                outline,
            );
        }
        self.enabled_variant_colors(s, selected)
    }

    /// Colors of an enabled button: what each variant and state looks like.
    // style-variant: icon button variant table (container, content, outline)
    fn enabled_variant_colors(&self, s: &DynamicScheme, selected: bool) -> (Argb, Argb, Argb) {
        match (self.variant, self.toggleable, selected) {
            (IconButtonVariant::Standard, _, true) => {
                (Argb::TRANSPARENT, s.primary, Argb::TRANSPARENT)
            }
            (IconButtonVariant::Standard, _, false) => {
                (Argb::TRANSPARENT, s.on_surface_variant, Argb::TRANSPARENT)
            }
            (IconButtonVariant::Filled, true, false) => {
                (s.surface_container, s.on_surface_variant, Argb::TRANSPARENT)
            }
            (IconButtonVariant::Filled, _, _) => (s.primary, s.on_primary, Argb::TRANSPARENT),
            (IconButtonVariant::Tonal, true, false) => {
                (s.surface_container, s.on_surface_variant, Argb::TRANSPARENT)
            }
            (IconButtonVariant::Tonal, _, _) => (
                s.secondary_container,
                s.on_secondary_container,
                Argb::TRANSPARENT,
            ),
            (IconButtonVariant::Outlined, _, true) if self.expressive_selection => {
                (s.inverse_surface, s.inverse_on_surface, Argb::TRANSPARENT)
            }
            (IconButtonVariant::Outlined, _, true) => {
                (s.secondary_container, s.on_secondary_container, s.outline)
            }
            (IconButtonVariant::Outlined, _, false) => {
                (Argb::TRANSPARENT, s.on_surface_variant, s.outline_variant)
            }
        }
    }

    fn activate(&mut self) {
        if self.toggleable {
            self.selected = !self.selected;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            if let Some(bind) = &self.selected_bind {
                bind.write(self.selected);
            }
            self.on_change.call(self.selected);
        }
        if let Some(cb) = &self.on_click {
            cb();
        }
    }
}

impl Md3IconButton {
    crate::interaction_event_builders!(field interaction, repeat);
    crate::loading_builders!(field loading, retained retained);

    /// The box of the icon, centred in the container: the spinner of a
    /// loading button is painted there.
    fn icon_rect(&self, rect: LayoutRect) -> LayoutRect {
        let size = self.metrics().icon_size as f32;
        let container = self.container_rect(rect);
        LayoutRect::new(
            container.x + (container.width - size) * 0.5,
            container.y + (container.height - size) * 0.5,
            size,
            size,
        )
    }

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
        // PAINT only when the layer or the shape moved.
        let before = (self.state_motion.value(), self.shape_motion.value());
        self.state_motion
            .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
        self.shape_motion.set_target(self.morph_target());
        let state = self.state_motion.tick(dt);
        let shape = self.shape_motion.tick(dt);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        let wave = self.ripple.tick(dt);
        if state
            || shape
            || fading
            || wave.repaint
            || before != (self.state_motion.value(), self.shape_motion.value())
        {
            self.retained.mark(Dirty::PAINT);
        }
        state || shape || fading || wave.more
    }

    /// A click or a key press of the user: the feedback of the control it
    /// is (a toggle or a push button), then the activation. The repeats of a
    /// held press activate without it.
    fn activate_by_user(&mut self) {
        if self.toggleable {
            crate::widget_kit::feedback::toggle();
        } else {
            crate::widget_kit::feedback::tap();
        }
        self.activate();
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.ripple.track(event, rect, self.disabled) {
            self.retained.mark(Dirty::PAINT);
        }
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
                self.activate_by_user();
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                self.activate_by_user();
                EventResponse::Consumed
            }
            // A held Enter or Space activates once.
            _ if is_activation_repeat(event) => EventResponse::Consumed,
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3IconButton {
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
    crate::interactive_leaf!(retained, interaction);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        self.tooltip.is_some()
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render(tip.bounds(), clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render_text(tip.bounds(), clip, theme, out);
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_selected();
        self.loading.sync();
        self.loading.set_strings(ctx.strings());
        self.loading.set_motion(&ctx.motion);
        // The motion and the ripple of the theme (and of a `ThemeScope`).
        self.state_motion.set_motion(&ctx.motion);
        self.shape_motion.set_motion(&ctx.motion);
        if self.ripple.sync(ctx, &self.style) {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(tip) = &mut self.tooltip {
            tip.set_ui_metrics(ctx.ui_metrics);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
            }
        }
        self.min_touch = ctx.ui_metrics.components().touch_target;
        let base = ctx.ui_metrics.components().icon_button;
        if self.base != base {
            self.base = base;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::IconButton, &self.style, ctx, || state)
        {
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
        let (w, h) = self.touch_target();
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h));
        style.min_width = CssValue::Dp(w);
        style.min_height = CssValue::Dp(h);
        style.flex_shrink = 0.0;
        // The allocation depends only on size, width and the touch target (all in
        // `style` and `ctx`), so the memo needs no extra key.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let ring = iron_engine_core::core::widget::FocusRing::Shape {
            rect: self.container_rect(rect),
            radii: self.corner_radii(theme).to_array(),
        };
        // A filled or tonal container is painted in the focus color: outside.
        match self.variant {
            IconButtonVariant::Filled | IconButtonVariant::Tonal => ring.outside(theme),
            _ => ring,
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (slot, content, mix) = self.painted(theme);
        let mut primitive = paint_surface(theme, &slot, self.container_rect(rect), clip, 1.0);
        primitive.state_color = state_layer(
            mix.layer_color(content),
            mix.layer_opacity(self.state_motion.value()),
        );
        let wave = self
            .ripple
            .paint(theme, &mut primitive, rect, mix.layer_color(content));
        instances.push(primitive);
        instances.extend(wave);
        // The spinner takes the icon's place, in the content color.
        self.loading.paint(
            self.icon_rect(rect),
            content,
            clip.intersect(rect),
            instances,
        );
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.loading.is_loading() {
            return;
        }
        let (_, content, _) = self.painted(theme);
        let icon = if self.is_selected() {
            self.selected_icon.unwrap_or(self.icon)
        } else {
            self.icon
        };
        let size = self.metrics().icon_size;
        let container = self.container_rect(rect);
        let symbol = if self.is_selected() {
            self.selected_symbol.or(self.symbol)
        } else {
            self.symbol
        }
        .filter(|_| self.symbol_style.is_available());
        if let Some(codepoint) = symbol {
            out.push(TextDrawCommand::symbol(
                codepoint,
                self.symbol_style,
                container.x + (container.width - size as f32) * 0.5,
                container.y + (container.height - size as f32) * 0.5,
                size,
                content.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
            return;
        }
        out.push(TextDrawCommand::icon(
            icon,
            container.x + (container.width - size as f32) * 0.5,
            container.y + (container.height - size as f32) * 0.5,
            size,
            content.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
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
        let again = self.interaction.observe(
            event,
            self.flags.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        if again && !self.loading.is_loading() {
            self.activate();
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    crate::autofocus!(widget field autofocus);

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.state_motion.set_reduced_motion(reduced);
        self.shape_motion.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.ripple.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let hold = self.interaction.tick(self.disabled);
        if hold.repeat && !self.loading.is_loading() {
            self.activate();
        }
        self.tick_inner(dt) || hold.waiting
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
            .with_label(self.accessible_name.clone())
            .with_focusable(!self.disabled)
            .with_focused(self.flags.focused && !self.disabled)
            .with_disabled(self.disabled);
        if self.toggleable {
            // Button with a typed state: the reader announces "toggle button".
            node = node.with_toggled(self.selected);
        }
        // The tooltip describes the button (`aria-describedby`),
        // unless it only repeats the name.
        if let Some(tip) = self.tooltip_text() {
            if node.label.as_deref() != Some(tip) {
                node = node.with_description(Some(tip.to_owned()));
            }
        }
        Some(self.loading.annotate(node))
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        self.loading.set_wake(&wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_symbol_name_warns_once_and_right_name_resolves() {
        let b = Md3IconButton::new("close", "Close")
            .with_symbol("button_wrong_symbol_name")
            .with_selected_symbol("button_wrong_symbol_name");
        assert_eq!(b.symbol, None);
        assert_eq!(b.selected_symbol, None);
        let n = crate::widget_kit::icon_lookup::warned_icon_names()
            .iter()
            .filter(|n| n.as_str() == "button_wrong_symbol_name")
            .count();
        assert_eq!(n, usize::from(cfg!(debug_assertions)));
        let ok = Md3IconButton::new("close", "Close").with_symbol("undo");
        assert_eq!(
            ok.symbol,
            md3_icons::find_symbol("undo").map(|s| s.codepoint)
        );
    }
}

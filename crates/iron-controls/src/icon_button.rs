//! # Material 3 Expressive icon button
//!
//! Four variants (standard, filled, tonal, outlined), toggle mode
//! (selected with a filled icon and square shape), five M3 Expressive sizes
//! (32/40/56/96/136 dp), three widths and a minimum touch target of
//! 48 dp. The accessible name is required in the constructor.

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{ResolvedSlot, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::{CornerRadius4, CornerRole};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::dirty::{Dirty, Retained};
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
    /// Returns the metrics for this size with the given width class.
    pub fn metrics(self, width: IconButtonWidth) -> IconButtonMetrics {
        // (height, icon, narrow, default, wide, square role, pressed role, outline)
        let (h, icon, narrow, default, wide, square, pressed, outline) = match self {
            Self::ExtraSmall => (
                32.0,
                20,
                28.0,
                32.0,
                40.0,
                CornerRole::Medium,
                CornerRole::Small,
                1.0,
            ),
            Self::Small => (
                40.0,
                24,
                32.0,
                40.0,
                52.0,
                CornerRole::Medium,
                CornerRole::Small,
                1.0,
            ),
            Self::Medium => (
                56.0,
                24,
                48.0,
                56.0,
                72.0,
                CornerRole::Large,
                CornerRole::Medium,
                1.0,
            ),
            Self::Large => (
                96.0,
                32,
                64.0,
                96.0,
                128.0,
                CornerRole::ExtraLarge,
                CornerRole::Large,
                2.0,
            ),
            Self::ExtraLarge => (
                136.0,
                40,
                104.0,
                136.0,
                184.0,
                CornerRole::ExtraLarge,
                CornerRole::Large,
                3.0,
            ),
        };
        IconButtonMetrics {
            container_height: h,
            container_width: match width {
                IconButtonWidth::Narrow => narrow,
                IconButtonWidth::Default => default,
                IconButtonWidth::Wide => wide,
            },
            icon_size: icon,
            square_corner: square,
            pressed_corner: pressed,
            outline_width: outline,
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
/// toggleable buttons also report the new state through `on_toggle`.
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
    /// Selected state.
    pub selected: bool,
    /// Whether the button is disabled.
    pub disabled: bool,
    /// Callback fired on click.
    pub on_click: Option<std::rc::Rc<dyn Fn()>>,
    /// Callback fired on toggle, with the new state.
    pub on_toggle: Option<std::rc::Rc<dyn Fn(bool)>>,
    flags: InteractionFlags,
    state_motion: InteractiveTransition,
    /// Central state-layer opacities, cached from the theme in `layout`.
    state_layers: md3_design::tokens::StateLayerOpacity,
    shape_motion: ExpressiveSpring,
    /// Explicit changes over the theme's `IconButton` slot.
    style: StyleOverride,
    /// Shape changes on selection (M3 Expressive); off by default.
    expressive_selection: bool,
    /// Theme touch target, read from `CssContext` in layout.
    min_touch: f32,
    /// Retained layout and tick scheduling state.
    retained: Retained,
    reduced_motion: bool,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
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
            disabled: false,
            on_click: None,
            on_toggle: None,
            flags: InteractionFlags::default(),
            state_motion: InteractiveTransition::default(),
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            shape_motion: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001),
            style: StyleOverride::NONE,
            expressive_selection: false,
            min_touch: MIN_TOUCH_TARGET_DP,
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
    /// Makes the button a toggle; `selected_icon` replaces the icon while selected.
    pub fn toggleable(mut self, selected_icon: Option<&'static str>, selected: bool) -> Self {
        self.toggleable = true;
        self.selected_icon = selected_icon;
        self.selected = selected;
        self.shape_motion.snap_to(self.morph_target());
        self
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

    /// Sets the toggle callback.
    pub fn with_on_toggle(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_toggle = Some(std::rc::Rc::new(callback));
        self
    }

    /// Alias of [`with_on_toggle`](Self::with_on_toggle) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(bool) + 'static) -> Self {
        self.with_on_toggle(callback)
    }

    /// Programmatic change; does not invoke callbacks.
    pub fn set_selected(&mut self, selected: bool) {
        self.selected = selected && self.toggleable;
        self.retained.mark(Dirty::PAINT);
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
        self.size.metrics(self.width)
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
    /// that the theme or this button's style moved win over it.
    fn painted(&self, theme: &ThemeManager) -> (ResolvedSlot, Argb) {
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
        (out, if shifted.fill { slot.on_fill } else { content })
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
            if let Some(cb) = &self.on_toggle {
                cb(self.selected);
            }
        }
        if let Some(cb) = &self.on_click {
            cb();
        }
    }
}

impl Widget for Md3IconButton {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let _ = (point, rect);
        self.cursor.resolve(self.disabled)
    }
    iron_engine_core::retained_leaf!(retained);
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
        if let Some(tip) = &mut self.tooltip {
            tip.set_ui_metrics(ctx.ui_metrics);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
            }
        }
        self.min_touch = ctx.ui_metrics.components().touch_target;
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
        iron_engine_core::core::widget::FocusRing::Shape {
            rect: self.container_rect(rect),
            radii: self.corner_radii(theme).to_array(),
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (slot, content) = self.painted(theme);
        let mut primitive = paint_surface(theme, &slot, self.container_rect(rect), clip, 1.0);
        primitive.state_color = state_layer(content, self.state_motion.value());
        instances.push(primitive);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (_, content) = self.painted(theme);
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
            // A held Enter or Space activates once.
            _ if is_activation_repeat(event) => EventResponse::Consumed,
            _ => EventResponse::Ignored,
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.state_motion.set_reduced_motion(reduced);
        self.shape_motion.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // PAINT only when the layer or the shape moved.
        let before = (self.state_motion.value(), self.shape_motion.value());
        self.state_motion
            .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
        self.shape_motion.set_target(self.morph_target());
        let state = self.state_motion.tick(dt);
        let shape = self.shape_motion.tick(dt);
        if state || shape || before != (self.state_motion.value(), self.shape_motion.value()) {
            self.retained.mark(Dirty::PAINT);
        }
        state || shape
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
        Some(node)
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

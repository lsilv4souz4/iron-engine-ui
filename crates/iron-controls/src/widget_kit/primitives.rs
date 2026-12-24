//! # Base Primitives of Material Design 3
//!
//! Md3Surface, Md3Icon, Md3Divider and Md3Badge. The press ripple lives in
//! [`ripple`](super::ripple) and the focus ring in the core.
//! All internal nodes use Flexbox containers (Display::Flex).

use super::style::{paint_surface, resolve, StyleOverride};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::StyleSlot;
use md3_design::color::Argb;

use iron_engine_core::core::dirty::Retained;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Base surface with tonal elevation and rounded corners.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Surface {
    /// Widget identifier.
    pub id: WidgetId,
    /// Explicit changes over the theme's `Surface` slot (corner, fill, border,
    /// material, elevation); empty keeps what the theme gives.
    pub style: StyleOverride,
    /// Corner geometry (rounded or inherited).
    pub corner_geometry: md3_design::shape::CornerGeometry,
    /// Explicit background color, the one escape outside the theme's roles;
    /// `None` takes the slot's fill from the theme (a role in `style.fill`
    /// follows a theme switch without rebuilding the tree).
    pub bg_color: Option<Argb>,
    /// State layer color.
    pub state_layer_color: Argb,
    /// State layer opacity (0 to 1).
    pub state_opacity: f32,
    /// Flexbox layout style of the surface.
    pub flex_style: FlexDivStyle,
    /// Backgrounds (gradients included), border style, box shadows
    /// and subtree effects over the surface's own paint; `None` paints the
    /// surface as before. See [`Md3Surface::with_box_style`].
    pub box_style: Option<Box<iron_engine_core::scene::BoxStyle>>,
    /// Retained layout, paint and tick scheduling state: bookkeeping,
    /// not appearance (it compares equal and a clone starts afresh). Build
    /// with `..Default::default()`. The other fields of a mounted surface are
    /// only reachable through `downcast_mut`, which marks everything.
    pub retained: Retained,
}

impl Default for Md3Surface {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            style: StyleOverride::NONE,
            corner_geometry: md3_design::shape::CornerGeometry::Inherit,
            bg_color: None,
            state_layer_color: Argb::TRANSPARENT,
            state_opacity: 0.0,
            flex_style: FlexDivStyle::col().with_padding_all(16.0),
            box_style: None,
            retained: Retained::new(),
        }
    }
}

impl Md3Surface {
    with_id_builder!();
    /// Styles the surface's box: what the style sets (backgrounds,
    /// border, radii, shadows) replaces the surface's own values; the rest
    /// (theme color, MD3 elevation, state layer) stays. Its subtree effects
    /// (filters, blend, mask, opacity) apply to the surface.
    pub fn with_box_style(mut self, style: iron_engine_core::scene::BoxStyle) -> Self {
        self.box_style = Some(Box::new(style));
        self
    }
    /// Explicit background color (outside the theme's roles); for a color
    /// that follows the theme use `with_style(StyleOverride::NONE.fill(..))`.
    pub fn with_bg_color(mut self, color: Argb) -> Self {
        self.bg_color = Some(color);
        self
    }
    style_override_builders!();
    /// Sets the corner geometry.
    pub fn with_corner_geometry(mut self, geometry: md3_design::shape::CornerGeometry) -> Self {
        self.corner_geometry = geometry;
        self
    }
    /// Builds the GPU primitive of the surface for `bounds`, clipped by `clip`.
    pub fn to_gpu_instance(
        &self,
        theme: &ThemeManager,
        bounds: [f32; 4],
        clip: [f32; 4],
    ) -> GpuPrimitiveInstance {
        let mut state_col = self.state_layer_color.to_linear_f32_rgba();
        state_col[3] *= self.state_opacity;
        // The escape color goes through the accessibility filter like any
        // local fill: high contrast and forced colors ignore it.
        let local = self
            .bg_color
            .map_or(self.style, |c| self.style.fill_color(c));
        let look = resolve(theme, StyleSlot::Surface, &local, bounds[3]);
        let mut instance = paint_surface(
            theme,
            &look,
            LayoutRect::new(bounds[0], bounds[1], bounds[2], bounds[3]),
            LayoutRect::new(clip[0], clip[1], clip[2], clip[3]),
            1.0,
        );
        instance.state_color = state_col;
        instance.notch_data[3] = self.corner_geometry.shader_flag();
        instance
    }
}

impl Md3Surface {
    /// Key of the public fields that are drawn (the style is
    /// compared whole, see `layout_clean`): a write to one of them, through
    /// `downcast_mut` or a held `&mut`, is found by the next layout.
    fn fields_key(&self) -> u64 {
        let mut key = iron_engine_core::layout::layout_key(&(
            debug_key(&self.style),
            self.corner_geometry as u8,
            (self.bg_color, self.state_layer_color),
            self.state_opacity.to_bits(),
        ));
        if let Some(style) = &self.box_style {
            key ^= debug_key(style);
        }
        key
    }
}

/// A key of a value that is only `Debug` (a box style), hashed as it
/// is formatted, with no allocation.
fn debug_key(value: &impl std::fmt::Debug) -> u64 {
    use std::hash::Hasher;
    struct Feed<'a>(&'a mut std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for Feed<'_> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let _ = std::fmt::write(&mut Feed(&mut hasher), format_args!("{value:?}"));
    hasher.finish()
}

impl Widget for Md3Surface {
    fn ignores_position(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    /// Also unclean once a public field changed since the last
    /// layout (the style, or a field that is drawn).
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
            && self.retained.laid_with(&self.flex_style)
            && self.retained.fields_match(self.fields_key())
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let key = self.fields_key();
        let _ = self.retained.note_fields(key);
        // A leaf box; only its style and the context lay it out.
        if let Some(node) = self.retained.recall(engine, ctx, &self.flex_style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&self.flex_style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained
            .record(engine, start, node, ctx, &self.flex_style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let instance = self.to_gpu_instance(theme, rect.to_array(), clip.to_array());
        match &self.box_style {
            Some(style) => style.paint(instance, instances),
            None => instances.push(instance),
        }
    }

    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.box_style.as_ref().and_then(|s| s.group_effects())
    }
}

/// MD3 24x24 SVG vector icon primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Icon {
    /// Widget identifier.
    pub id: WidgetId,
    /// SVG path of the icon (viewBox 24).
    pub path_data: &'static str,
    /// Material symbol (codepoint and style), when used.
    pub material_symbol: Option<(char, md3_icons::MaterialSymbolStyle)>,
    /// Icon color; `None` follows the theme (`on_surface_variant`).
    pub color: Option<Argb>,
    /// Icon size, in dp.
    pub size: f32,
    /// Color role resolved at paint time. Only one of `color` and `color_role`
    /// is set by the builders (the last call wins); a role written directly
    /// next to a color takes precedence.
    pub color_role: Option<md3_design::ColorRole>,
    /// Retained layout and tick scheduling state.
    retained: Retained,
}

impl Md3Icon {
    /// Color by theme role, read at paint time.
    pub fn with_color_role(mut self, role: md3_design::ColorRole) -> Self {
        self.color_role = Some(role);
        self.color = None;
        self
    }
    /// Explicit icon color (outside the theme's roles); replaces a color role
    /// set before, as the last call wins.
    pub fn with_color(mut self, color: Argb) -> Self {
        self.color = Some(color);
        self.color_role = None;
        self
    }
    /// Resolve on_surface at paint time, including theme changes.
    pub fn with_theme_color(self) -> Self {
        self.with_color_role(md3_design::ColorRole::OnSurface)
    }
    /// Official Material Symbol. Font bytes and codepoint metadata are embedded.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_symbol(symbol: &md3_icons::MaterialSymbol) -> Self {
        Self {
            material_symbol: Some((symbol.codepoint, md3_icons::MaterialSymbolStyle::Outlined)),
            ..Self::from_path("")
        }
    }
    /// Sets the Material Symbol style, if there is a symbol.
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        if let Some((codepoint, _)) = self.material_symbol {
            self.material_symbol = Some((codepoint, style));
        }
        self
    }
    /// Sets the icon size, clamped to 8 to 256 dp.
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = if size.is_finite() {
            size.clamp(8.0, 256.0)
        } else {
            24.0
        };
        self
    }

    /// Creates an icon with an SVG path, color and size.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(path_data: &'static str, color: Argb, size: f32) -> Self {
        Self {
            id: WidgetId::next(),
            path_data,
            material_symbol: None,
            color: Some(color),
            size,
            color_role: None,
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Creates an icon from an SVG path, with theme colors by default.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_path(path_data: &'static str) -> Self {
        Self {
            color: None,
            ..Self::new(path_data, Argb::TRANSPARENT, 24.0)
        }
    }

    /// Layout style of the icon (centered `size` box). The glyph is drawn at
    /// `size` whatever the box is, so the box never shrinks: in a row with a
    /// long text the text wraps and the gap beside the icon stays.
    pub fn flex_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(self.size))
            .with_height(CssValue::Dp(self.size));
        style.flex_shrink = 0.0;
        style
    }
}

impl Md3Icon {
    /// Key of the public fields (see [`Retained::note_fields`]).
    fn fields_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.path_data,
            self.material_symbol.map(|(c, s)| (c, s as u8)),
            self.color,
            self.size.to_bits(),
            self.color_role,
        ))
    }
}

impl Widget for Md3Icon {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained, fields = fields_key);
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        iron_engine_core::scene::GroupEffects::for_role(self.color_role)
    }
    /// Icons are decorative; wrap in a button/tile to expose an action.
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let key = self.fields_key();
        let _ = self.retained.note_fields(key);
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
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let color = if let Some(role) = self.color_role {
            role.color(theme.scheme())
        } else {
            self.color.unwrap_or(theme.scheme().on_surface_variant)
        };
        if let Some((codepoint, style)) = self.material_symbol {
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::symbol(
                codepoint,
                style,
                rect.x,
                rect.y,
                self.size.round() as u32,
                color.to_linear_f32_rgba(),
                clip.to_array(),
            ));
            return;
        }
        text_commands.push(iron_engine_core::core::widget::TextDrawCommand::icon(
            self.path_data,
            rect.x,
            rect.y,
            self.size.round() as u32,
            color.to_linear_f32_rgba(),
            clip.to_array(),
        ));
    }
}

/// MD3 horizontal or vertical divider.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Divider {
    /// Widget identifier.
    pub id: WidgetId,
    /// Whether the divider is vertical.
    pub is_vertical: bool,
    /// Divider color; `None` follows the theme (`outline_variant`).
    pub color: Option<Argb>,
    /// Divider thickness, in dp.
    pub thickness: f32,
    /// Inset at the ends, in dp.
    pub inset: f32,
    /// Retained layout and tick scheduling state. The public fields
    /// of a mounted divider are only reachable through `downcast_mut`, which
    /// marks everything.
    retained: Retained,
}

impl Md3Divider {
    /// Horizontal divider with the given color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn horizontal(color: Argb) -> Self {
        Self {
            id: WidgetId::next(),
            is_vertical: false,
            color: Some(color),
            thickness: 1.0,
            inset: 0.0,
            retained: Retained::new(),
        }
    }

    /// Horizontal divider with the theme's outline_variant color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn horizontal_default() -> Self {
        Self {
            color: None,
            ..Self::horizontal(Argb::TRANSPARENT)
        }
    }

    /// Vertical divider with the given color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn vertical(color: Argb) -> Self {
        Self {
            id: WidgetId::next(),
            is_vertical: true,
            color: Some(color),
            thickness: 1.0,
            inset: 0.0,
            retained: Retained::new(),
        }
    }

    /// Layout style of the divider.
    pub fn flex_style(&self) -> FlexDivStyle {
        if self.is_vertical {
            FlexDivStyle::row()
                .with_width(CssValue::Dp(self.thickness))
                .with_padding(self.inset, 0.0, self.inset, 0.0)
        } else {
            FlexDivStyle::row()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(self.thickness))
                .with_padding(0.0, self.inset, 0.0, self.inset)
        }
    }
}

impl Md3Divider {
    /// Key of the public fields (see [`Retained::note_fields`]).
    fn fields_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.is_vertical,
            self.color,
            self.thickness.to_bits(),
            self.inset.to_bits(),
        ))
    }
}

impl Widget for Md3Divider {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained, fields = fields_key);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let key = self.fields_key();
        let _ = self.retained.note_fields(key);
        // Orientation, thickness and inset are all in the style.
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
        let color = self.color.unwrap_or(theme.scheme().outline_variant); // style-variant: divider color (content)
        instances.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [0.0, 0.0, 0.0, 0.0],
            bg_color: color.to_linear_f32_rgba(),
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: [0.0, 0.0, 0.0, 0.0],
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            shadow_data: [0.0, 0.0, 0.0, 0.0],
            shadow_key: [0.0; 4],
            notch_data: [0.0, 0.0, 0.0, 0.0],
        });
    }
}

/// Notification or count badge (Badge).
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Badge {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    /// Displayed count; `None` for the dot badge.
    pub count: Option<u32>,
    /// Explicit background color; `None` takes the `Badge` slot's fill.
    pub bg_color: Option<Argb>,
    /// Explicit text color; `None` takes the color that reads over the fill.
    pub text_color: Option<Argb>,
    /// Explicit changes over the theme's `Badge` slot.
    style: StyleOverride,
    /// Retained layout and tick scheduling state.
    retained: Retained,
}

impl Md3Badge {
    /// Dot badge (no text) with the given color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn dot(bg_color: Argb) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            count: None,
            bg_color: Some(bg_color),
            text_color: Some(Argb::WHITE),
            style: StyleOverride::NONE,
            retained: Retained::new(),
        }
    }

    /// Dot badge with the theme's error color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn dot_default() -> Self {
        Self {
            bg_color: None,
            text_color: None,
            ..Self::dot(Argb::TRANSPARENT)
        }
    }

    /// Badge with count `c` and the given colors.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn count(c: u32, bg_color: Argb, text_color: Argb) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            count: Some(c),
            bg_color: Some(bg_color),
            text_color: Some(text_color),
            style: StyleOverride::NONE,
            retained: Retained::new(),
        }
    }

    /// Badge with count `c` and the theme's error colors.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn count_default(c: u32) -> Self {
        Self {
            bg_color: None,
            text_color: None,
            ..Self::count(c, Argb::TRANSPARENT, Argb::TRANSPARENT)
        }
    }

    style_override_builders!();

    /// The instance's style with the explicit background color folded in as
    /// a local fill (so the accessibility filter treats it like one).
    fn local(&self) -> StyleOverride {
        self.bg_color
            .map_or(self.style, |c| self.style.fill_color(c))
    }

    /// Layout style of the badge (dot or count).
    pub fn flex_style(&self) -> FlexDivStyle {
        if self.count.is_none() {
            FlexDivStyle::center()
                .with_width(CssValue::Dp(6.0))
                .with_height(CssValue::Dp(6.0))
        } else {
            let style = self.metrics.type_style(TypeRole::LabelSmall);
            FlexDivStyle::center()
                .with_width(CssValue::Dp(
                    (iron_engine_core::text::layout::TextLayout::shape_styled(
                        &self.count.unwrap_or(0).to_string(),
                        &style,
                    )
                    .width
                        + 8.0)
                        .max(style.line_height),
                ))
                .with_height(CssValue::Dp(style.line_height))
                .with_padding(0.0, 4.0, 0.0, 4.0)
        }
    }
}

impl Md3Badge {
    /// Key of the public fields (see [`Retained::note_fields`]).
    fn fields_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.count,
            self.bg_color,
            self.text_color,
            debug_key(&self.style),
        ))
    }
}

impl Widget for Md3Badge {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained, fields = fields_key);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }
    /// The count is announced (it was drawn only). The dot has no
    /// text and stays out of the tree; a badge on another widget is better
    /// announced through that widget (see `Md3BadgedBox`).
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let count = self.count?;
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::StaticText,
                rect,
            )
            .with_label(count.to_string()),
        )
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let slot = resolve(theme, StyleSlot::Badge, &self.local(), rect.height);
        // The explicit text color pairs with the explicit fill: when the
        // filter drops the fill, the text reads over the fill painted.
        let text_color = if theme.style_filter().plain {
            slot.on_fill
        } else {
            self.text_color.unwrap_or(slot.on_fill)
        };
        if let Some(count) = self.count {
            let style = self.metrics.type_style(TypeRole::LabelSmall);
            out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                count.to_string(),
                rect.x + 4.0,
                rect.y
                    + rect.height * 0.5
                    + crate::widget_kit::expressive_support::baseline_offset(style.size),
                &style,
                text_color.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let key = self.fields_key();
        let _ = self.retained.note_fields(key);
        self.metrics = ctx.ui_metrics;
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
        let slot = resolve(theme, StyleSlot::Badge, &self.local(), rect.height);
        instances.push(paint_surface(theme, &slot, rect, clip, 1.0));
    }
}

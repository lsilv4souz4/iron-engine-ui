//! # Base Primitives of Material Design 3
//!
//! Md3Surface, Md3Ripple, Md3FocusRing, Md3Icon, Md3Divider and Md3Badge.
//! All internal nodes use Flexbox containers (Display::Flex).

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::tokens::{CornerRadius4, Elevation};

use iron_engine_core::core::dirty::Retained;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Base surface with tonal elevation and rounded corners.
// The derived `PartialEq` compares `bg_role`/`border_role` by pointer (indicative only).
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Surface {
    /// Widget identifier.
    pub id: WidgetId,
    /// Tonal elevation (shadow) of the surface.
    pub elevation: Elevation,
    /// Radii of the four corners, in dp.
    pub corner_radii: CornerRadius4,
    /// Corner geometry (rounded or inherited).
    pub corner_geometry: md3_design::shape::CornerGeometry,
    /// Background color; the legacy value is replaced by the theme surface color.
    pub bg_color: Argb,
    /// Border color.
    pub border_color: Argb,
    /// Border thickness, in dp.
    pub border_width: f32,
    /// State layer color.
    pub state_layer_color: Argb,
    /// State layer opacity (0 to 1).
    pub state_opacity: f32,
    /// Flexbox layout style of the surface.
    pub flex_style: FlexDivStyle,
    /// While `bg_color` keeps the legacy `Default` value
    /// (white), painting uses `surface` from the current theme. An explicitly
    /// assigned color always wins.
    pub use_theme_colors: bool,
    /// Background color role, resolved at paint time; takes precedence over
    /// `bg_color`. The function-pointer comparison in `PartialEq` is only
    /// indicative.
    #[allow(unpredictable_function_pointer_comparisons)]
    pub bg_role: Option<fn(&md3_design::color::DynamicScheme) -> Argb>,
    /// Border color role, resolved at paint time; takes precedence over
    /// `border_color`.
    #[allow(unpredictable_function_pointer_comparisons)]
    pub border_role: Option<fn(&md3_design::color::DynamicScheme) -> Argb>,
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

/// Legacy colors of the default constructors, kept only as a sentinel.
const LEGACY_SURFACE: Argb = Argb::WHITE;
const LEGACY_ICON: Argb = Argb::from_rgb(0x49, 0x45, 0x4F);
const LEGACY_DIVIDER: Argb = Argb::from_rgb(0xCA, 0xC4, 0xD0);
const LEGACY_BADGE: Argb = Argb::from_rgb(0xB3, 0x26, 0x1E);
const LEGACY_BADGE_TEXT: Argb = Argb::WHITE;

/// Resolves the theme color when the field still has the legacy value.
fn themed(enabled: bool, current: Argb, legacy: Argb, role: Argb) -> Argb {
    if enabled && current == legacy {
        role
    } else {
        current
    }
}

impl Default for Md3Surface {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            elevation: Elevation::Level0,
            corner_radii: CornerRadius4::all(12.0),
            corner_geometry: md3_design::shape::CornerGeometry::Inherit,
            bg_color: LEGACY_SURFACE,
            border_color: Argb::TRANSPARENT,
            border_width: 0.0,
            state_layer_color: Argb::TRANSPARENT,
            state_opacity: 0.0,
            flex_style: FlexDivStyle::col().with_padding_all(16.0),
            use_theme_colors: true,
            bg_role: None,
            border_role: None,
            box_style: None,
            retained: Retained::new(),
        }
    }
}

impl Md3Surface {
    with_id_builder!();
    /// Background color by theme role, read at paint time: it follows the
    /// light/dark switch without rebuilding the tree. Takes precedence over `bg_color`.
    pub fn with_bg_role(mut self, role: fn(&md3_design::color::DynamicScheme) -> Argb) -> Self {
        self.bg_role = Some(role);
        self
    }
    /// Border color by theme role, read at paint time. The thickness remains
    /// in `border_width`.
    pub fn with_border_role(mut self, role: fn(&md3_design::color::DynamicScheme) -> Argb) -> Self {
        self.border_role = Some(role);
        self
    }
    /// Styles the surface's box: what the style sets (backgrounds,
    /// border, radii, shadows) replaces the surface's own values; the rest
    /// (theme color, MD3 elevation, state layer) stays. Its subtree effects
    /// (filters, blend, mask, opacity) apply to the surface.
    pub fn with_box_style(mut self, style: iron_engine_core::scene::BoxStyle) -> Self {
        self.box_style = Some(Box::new(style));
        self
    }
    /// Sets the corner geometry.
    pub fn with_corner_geometry(mut self, geometry: md3_design::shape::CornerGeometry) -> Self {
        self.corner_geometry = geometry;
        self
    }
    /// Builds the GPU primitive of the surface for `bounds`, clipped by `clip`.
    pub fn to_gpu_instance(&self, bounds: [f32; 4], clip: [f32; 4]) -> GpuPrimitiveInstance {
        let mut state_col = self.state_layer_color.to_linear_f32_rgba();
        state_col[3] *= self.state_opacity;

        GpuPrimitiveInstance {
            bounds,
            clip_bounds: clip,
            corner_radii: self.corner_radii.to_array(),
            bg_color: self.bg_color.to_linear_f32_rgba(),
            state_color: state_col,
            border_color: self.border_color.to_linear_f32_rgba(),
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            notch_data: [
                0.0,
                0.0,
                self.border_width,
                self.corner_geometry.shader_flag(),
            ],
            ..Default::default()
        }
        .with_elevation(self.elevation)
    }
}

impl Md3Surface {
    /// Key of the public fields that are drawn (the style is
    /// compared whole, see `layout_clean`): a write to one of them, through
    /// `downcast_mut` or a held `&mut`, is found by the next layout.
    fn fields_key(&self) -> u64 {
        let r = self.corner_radii;
        let mut key = iron_engine_core::layout::layout_key(&(
            self.elevation as u8,
            [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(f32::to_bits),
            self.corner_geometry as u8,
            (self.bg_color, self.border_color, self.state_layer_color),
            (self.border_width.to_bits(), self.state_opacity.to_bits()),
            (self.use_theme_colors, self.bg_role, self.border_role),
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
        let mut instance = self.to_gpu_instance(rect.to_array(), clip.to_array());
        let scheme = theme.scheme();
        let bg = match self.bg_role {
            Some(role) => role(scheme),
            None => themed(
                self.use_theme_colors,
                self.bg_color,
                LEGACY_SURFACE,
                scheme.surface,
            ),
        };
        instance.bg_color = bg.to_linear_f32_rgba();
        if let Some(role) = self.border_role {
            instance.border_color = role(scheme).to_linear_f32_rgba();
        }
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
// The derived `PartialEq` compares `color_role` by pointer (indicative only).
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Icon {
    /// Widget identifier.
    pub id: WidgetId,
    /// SVG path of the icon (viewBox 24).
    pub path_data: &'static str,
    /// Material symbol (codepoint and style), when used.
    pub material_symbol: Option<(char, md3_icons::MaterialSymbolStyle)>,
    /// Icon color.
    pub color: Argb,
    /// Icon size, in dp.
    pub size: f32,
    /// Whether the icon uses the theme's on_surface color.
    pub use_theme_color: bool,
    /// `from_path`/`from_symbol` paint with the theme's on_surface_variant
    /// while `color` keeps the legacy value.
    pub use_theme_defaults: bool,
    /// Color role resolved at paint time; takes precedence over `color`.
    /// The function-pointer comparison in `PartialEq` is only indicative.
    #[allow(unpredictable_function_pointer_comparisons)]
    pub color_role: Option<fn(&md3_design::color::DynamicScheme) -> Argb>,
    /// Retained layout and tick scheduling state.
    retained: Retained,
}

impl Md3Icon {
    /// Color by theme role, read at paint time.
    pub fn with_color_role(mut self, role: fn(&md3_design::color::DynamicScheme) -> Argb) -> Self {
        self.color_role = Some(role);
        self
    }
    /// Resolve on_surface at paint time, including theme changes.
    pub fn with_theme_color(mut self) -> Self {
        self.use_theme_color = true;
        self
    }
    /// Official Material Symbol. Font bytes and codepoint metadata are embedded.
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
    pub fn new(path_data: &'static str, color: Argb, size: f32) -> Self {
        Self {
            id: WidgetId::next(),
            path_data,
            material_symbol: None,
            color,
            size,
            use_theme_color: false,
            use_theme_defaults: false,
            color_role: None,
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Creates an icon from an SVG path, with theme colors by default.
    pub fn from_path(path_data: &'static str) -> Self {
        Self {
            use_theme_defaults: true,
            ..Self::new(path_data, LEGACY_ICON, 24.0)
        }
    }

    /// Layout style of the icon (centered `size` box).
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::center()
            .with_width(CssValue::Dp(self.size))
            .with_height(CssValue::Dp(self.size))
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
            (
                self.use_theme_color,
                self.use_theme_defaults,
                self.color_role,
            ),
        ))
    }
}

impl Widget for Md3Icon {
    iron_engine_core::retained_leaf!(retained, fields = fields_key);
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
            role(theme.scheme())
        } else if self.use_theme_color {
            theme.scheme().on_surface
        } else {
            themed(
                self.use_theme_defaults,
                self.color,
                LEGACY_ICON,
                theme.scheme().on_surface_variant,
            )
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
    /// Divider color.
    pub color: Argb,
    /// Divider thickness, in dp.
    pub thickness: f32,
    /// Inset at the ends, in dp.
    pub inset: f32,
    /// `horizontal_default` uses the theme's outline_variant.
    pub use_theme_colors: bool,
    /// Retained layout and tick scheduling state. The public fields
    /// of a mounted divider are only reachable through `downcast_mut`, which
    /// marks everything.
    retained: Retained,
}

impl Md3Divider {
    /// Horizontal divider with the given color.
    pub fn horizontal(color: Argb) -> Self {
        Self {
            id: WidgetId::next(),
            is_vertical: false,
            color,
            thickness: 1.0,
            inset: 0.0,
            use_theme_colors: false,
            retained: Retained::new(),
        }
    }

    /// Horizontal divider with the theme's outline_variant color.
    pub fn horizontal_default() -> Self {
        Self {
            use_theme_colors: true,
            ..Self::horizontal(LEGACY_DIVIDER)
        }
    }

    /// Vertical divider with the given color.
    pub fn vertical(color: Argb) -> Self {
        Self {
            id: WidgetId::next(),
            is_vertical: true,
            color,
            thickness: 1.0,
            inset: 0.0,
            use_theme_colors: false,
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
            self.use_theme_colors,
        ))
    }
}

impl Widget for Md3Divider {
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
        let color = themed(
            self.use_theme_colors,
            self.color,
            LEGACY_DIVIDER,
            theme.scheme().outline_variant,
        );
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
    /// Background color of the badge.
    pub bg_color: Argb,
    /// Text color of the badge.
    pub text_color: Argb,
    /// `*_default` use the theme's error/on_error.
    pub use_theme_colors: bool,
    /// Retained layout and tick scheduling state.
    retained: Retained,
}

impl Md3Badge {
    /// Dot badge (no text) with the given color.
    pub fn dot(bg_color: Argb) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            count: None,
            bg_color,
            text_color: Argb::WHITE,
            use_theme_colors: false,
            retained: Retained::new(),
        }
    }

    /// Dot badge with the theme's error color.
    pub fn dot_default() -> Self {
        Self {
            use_theme_colors: true,
            ..Self::dot(LEGACY_BADGE)
        }
    }

    /// Badge with count `c` and the given colors.
    pub fn count(c: u32, bg_color: Argb, text_color: Argb) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            count: Some(c),
            bg_color,
            text_color,
            use_theme_colors: false,
            retained: Retained::new(),
        }
    }

    /// Badge with count `c` and the theme's error colors.
    pub fn count_default(c: u32) -> Self {
        Self {
            use_theme_colors: true,
            ..Self::count(c, LEGACY_BADGE, LEGACY_BADGE_TEXT)
        }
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
            self.use_theme_colors,
        ))
    }
}

impl Widget for Md3Badge {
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
        let text_color = themed(
            self.use_theme_colors,
            self.text_color,
            LEGACY_BADGE_TEXT,
            theme.scheme().on_error,
        );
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
        let r = rect.height * 0.5;
        let bg = themed(
            self.use_theme_colors,
            self.bg_color,
            LEGACY_BADGE,
            theme.scheme().error,
        );
        instances.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [r, r, r, r],
            bg_color: bg.to_linear_f32_rgba(),
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: [0.0, 0.0, 0.0, 0.0],
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            shadow_data: [0.0, 0.0, 0.0, 0.0],
            shadow_key: [0.0; 4],
            notch_data: [0.0, 0.0, 0.0, 0.0],
        });
    }
}

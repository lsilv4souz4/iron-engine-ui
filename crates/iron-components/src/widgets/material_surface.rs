//! A reusable backdrop surface. The host composes the background before its children.
use crate::prelude::*;
use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::scene::material::{GlassTuning, MaterialEdge, GLASS_CLEAR_DIM};
use md3_design::app_style::{BorderRole, StyleSlot};

/// Time the interaction light of glass takes to fade, seconds, in the
/// Material 3 table: the `Long1` duration token, which the theme can change.
pub const GLASS_GLOW_FADE_S: f32 = 0.45;
/// How much pressed glass grows on each side, dp.
const SWELL: f32 = 2.5;
/// The interaction light at which pressed glass starts to come back.
const SWELL_UNTIL: f32 = 0.6;

#[derive(Debug)]
/// Background surface that paints a material style behind its content.
pub struct Md3Material {
    pub(super) container: FlexContainer,
    // Private, changed through `set_material` (which marks), so the
    // surface's paint is retained.
    material: MaterialStyle,
    theme_surface: bool,
    /// Glass preset resolved from the theme at paint time.
    glass: Option<GlassVariant>,
    /// Clear glass: dark layer for bright media.
    dimming: bool,
    /// Local glass tuning, over the theme's.
    tuning: GlassTuning,
    /// Local border, over the slot's: width in dp and color.
    border: Option<(f32, BorderRole)>,
    /// Slot whose theme border this surface draws when it has no local one.
    slot: Option<StyleSlot>,
    /// Glass lights up where it is pressed.
    interactive: bool,
    reduced_motion: bool,
    /// Current interaction light (0 at rest) and its centre, dp from the
    /// top-left corner.
    glow: f32,
    /// How far pressed glass is on its way to its larger size, 0 to 1.
    swell: SpringTrack,
    /// Seconds the glow takes to fade: the `Long1` duration of the theme.
    glow_fade: f32,
    glow_center: [f32; 2],
    /// Rectangle of the last paint, to place the press point.
    pub(super) painted: std::cell::Cell<LayoutRect>,
}
impl Md3Material {
    /// Creates a surface with `material` wrapping `content`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(material: MaterialStyle, content: impl Widget + 'static) -> Self {
        Self {
            container: FlexContainer::col().with_child(content),
            material,
            theme_surface: false,
            glass: None,
            dimming: false,
            tuning: GlassTuning::NONE,
            border: None,
            slot: None,
            interactive: false,
            reduced_motion: false,
            glow: 0.0,
            swell: SpringTrack::new(0.0, md3_design::motion::SpringPreset::FastSpatial),
            glow_fade: GLASS_GLOW_FADE_S,
            glow_center: [0.0; 2],
            painted: std::cell::Cell::new(LayoutRect::default()),
        }
    }

    /// Glass surface: the preset of `variant`
    /// follows the theme (light, dark, accessibility). Use it on the
    /// navigation layer (bars, menus, sheets, floating buttons), not on
    /// content, and do not mix the two variants on one screen. Corners come
    /// from `material.corner_radius` and `material.geometry`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn glass(variant: GlassVariant, content: impl Widget + 'static) -> Self {
        let mut surface = Self::new(MaterialStyle::default(), content);
        surface.glass = Some(variant);
        surface
    }

    /// Clear glass over a bright picture: adds the dark layer
    /// ([`GLASS_CLEAR_DIM`]). No effect on regular glass.
    pub fn with_dimming(mut self, dimming: bool) -> Self {
        self.dimming = dimming;
        self
    }

    /// Changes [`Self::with_dimming`] in place.
    pub fn set_dimming(&mut self, dimming: bool) {
        if self.dimming != dimming {
            self.dimming = dimming;
            self.mark_paint();
        }
    }

    /// Tunes this surface's glass over the theme's tuning for its variant:
    /// each value set here wins, the rest follows the theme and the preset.
    /// Values are limited to their range. Reduced transparency and high
    /// contrast still turn the glass opaque; no effect without a glass preset.
    pub fn with_glass_tuning(mut self, tuning: GlassTuning) -> Self {
        self.tuning = tuning.sanitized();
        self
    }

    /// Changes [`Self::with_glass_tuning`] in place.
    pub fn set_glass_tuning(&mut self, tuning: GlassTuning) {
        let tuning = tuning.sanitized();
        if self.tuning != tuning {
            self.tuning = tuning;
            self.mark_paint();
        }
    }

    /// Local glass tuning of this surface.
    pub fn glass_tuning(&self) -> GlassTuning {
        self.tuning
    }

    /// Thin border drawn by the material itself, inside its shape: same
    /// corners (also per side), same layer, and it takes the edge light and
    /// the interaction light of glass. `color` is a theme role or an `Argb`.
    /// It wins over the border of the theme slot ([`Self::with_style_slot`]).
    /// In high contrast the theme's outline replaces it (one line only);
    /// reduced transparency keeps it. Zero or negative width draws none.
    pub fn with_border(mut self, width_dp: f32, color: impl Into<BorderRole>) -> Self {
        self.border = Some((width_dp, color.into()));
        self
    }

    /// Changes [`Self::with_border`] in place.
    pub fn set_border(&mut self, width_dp: f32, color: impl Into<BorderRole>) {
        let border = Some((width_dp, color.into()));
        if self.border != border {
            self.border = border;
            self.mark_paint();
        }
    }

    /// Takes the local border back, so the slot's (if any) applies again.
    pub fn clear_border(&mut self) {
        if self.border.take().is_some() {
            self.mark_paint();
        }
    }

    /// The border set by [`Self::with_border`], width in dp and color.
    pub fn border(&self) -> Option<(f32, BorderRole)> {
        self.border
    }

    /// Draws the border that the theme gives to `slot` (set once for the app
    /// with `ThemeManager::set_slot_style` or a surface group), for every
    /// surface that names the slot. A local [`Self::with_border`] wins.
    pub fn with_style_slot(mut self, slot: StyleSlot) -> Self {
        self.slot = Some(slot);
        self
    }

    /// Continues the picture that is next to `edge` of this surface under it,
    /// mirrored and with the blur of the material, instead of showing what is
    /// behind (builder): a header image that goes on below a side bar. Glass
    /// takes it too. The picture must come before the surface in the tree.
    #[must_use]
    pub fn with_extended_backdrop(mut self, edge: MaterialEdge) -> Self {
        self.material.mirror = Some(edge);
        self
    }

    /// Material style used by the surface.
    pub fn material(&self) -> &MaterialStyle {
        &self.material
    }

    /// A new material style (repaints the surface).
    pub fn set_material(&mut self, material: MaterialStyle) {
        self.material = material;
        self.mark_paint();
    }

    /// The material style to change in place; marks the surface for repaint.
    pub fn material_mut(&mut self) -> &mut MaterialStyle {
        self.mark_paint();
        &mut self.material
    }

    pub(super) fn mark_paint(&self) {
        if let Some(flags) = self.container.dirty_flags() {
            flags.mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
    }

    /// Glass lights up from the press point (on the surface or on a child,
    /// such as a button) and fades in [`GLASS_GLOW_FADE_S`]; nothing runs at
    /// rest. Off with reduced motion and on non-glass surfaces.
    pub fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Current interaction light, 0 at rest.
    pub fn glow(&self) -> f32 {
        self.glow
    }

    fn light_up(&mut self, x: f32, y: f32) {
        if !self.interactive || self.glass.is_none() || self.reduced_motion {
            return;
        }
        let r = self.painted.get();
        if x < r.x || y < r.y || x > r.x + r.width || y > r.y + r.height {
            return;
        }
        self.glow = 1.0;
        self.swell.set_target(1.0);
        self.glow_center = [x - r.x, y - r.y];
        if let Some(flags) = self.container.dirty_flags() {
            flags.mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
    }

    /// Glass preset of this surface, if any.
    pub fn glass_variant(&self) -> Option<GlassVariant> {
        self.glass
    }
    /// Sets the layout style of the surface.
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.container.style = style;
        self
    }
    /// Old name of [`with_layout_style`](Self::with_layout_style).
    #[deprecated(since = "0.2.1", note = "use `with_layout_style`")]
    pub fn with_style(self, style: FlexDivStyle) -> Self {
        self.with_layout_style(style)
    }
    /// Resolve tint RGB/fallback from the current MD3 surface role at paint time.
    pub fn with_theme_surface(mut self) -> Self {
        self.theme_surface = true;
        self
    }
    /// Border width (dp) and linear color of this surface for `theme`: the
    /// local border, else the slot's. High contrast gives the theme's outline
    /// in one line (glass always has it; other materials when they have a
    /// border). `None` draws none.
    fn resolved_border(&self, theme: &ThemeManager) -> Option<(f32, [f32; 4])> {
        let scheme = theme.scheme();
        let chosen = self.border.or_else(|| {
            let (color, width) = theme.slot(self.slot?, 0.0).border?;
            Some((width, BorderRole::Custom(color)))
        });
        let chosen = if theme.contrast() == md3_design::color::ContrastLevel::High {
            (self.glass.is_some() || chosen.is_some()).then_some((1.0, BorderRole::Outline))
        } else {
            chosen
        };
        let (width, role) = chosen?;
        let color = role.color(scheme).to_linear_f32_rgba();
        (width.is_finite() && width > 0.0 && color[3] > 0.0).then_some((width.min(64.0), color))
    }

    fn opaque_policy(theme: &ThemeManager) -> bool {
        theme.reduced_transparency() || theme.contrast() == md3_design::color::ContrastLevel::High
    }

    pub(super) fn resolved_style(&self, theme: &ThemeManager) -> MaterialStyle {
        if let Some(variant) = self.glass {
            let mut style = MaterialStyle::glass_tuned(variant, theme, self.tuning);
            style.corner_radius = self.material.corner_radius;
            style.geometry = self.material.geometry;
            style.mirror = self.material.mirror;
            if self.dimming && variant == GlassVariant::Clear {
                style.glass.dim = GLASS_CLEAR_DIM;
            }
            if self.glow > 0.0 {
                style.glass.glow = self.glow.min(1.0);
                style.glass.glow_center = self.glow_center;
            }
            if Self::opaque_policy(theme) {
                style.reduced_transparency = true;
                style.glass = GlassOptics::default();
            }
            self.apply_border(&mut style, theme);
            return style;
        }
        let mut style = self.material;
        if self.theme_surface
            || theme.reduced_transparency()
            || theme.contrast() == md3_design::color::ContrastLevel::High
        {
            let surface = theme.scheme().surface_container.to_linear_f32_rgba();
            style.fallback = [surface[0], surface[1], surface[2]];
            if self.theme_surface {
                style.tint = [surface[0], surface[1], surface[2], style.tint[3]];
            }
        }
        if theme.reduced_transparency()
            || theme.contrast() == md3_design::color::ContrastLevel::High
        {
            style.reduced_transparency = true;
            style.refraction = 0.0;
        }
        self.apply_border(&mut style, theme);
        style
    }

    fn apply_border(&self, style: &mut MaterialStyle, theme: &ThemeManager) {
        if let Some((width, color)) = self.resolved_border(theme) {
            style.border_width = width;
            style.border_color = color;
        }
    }
}
impl Widget for Md3Material {
    fn requires_ordered_paint(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.container.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.container.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.container.cursor_at(point, rect)
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_core::layout::LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.swell.set_motion(&ctx.motion);
        self.glow_fade = ctx
            .motion
            .duration(md3_design::motion::DurationToken::Long1);
        self.container.laid_out(engine, ctx)
    }
    // The container (a `FlexContainer`) is already retained; the material only passes it through.
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        self.container.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.container.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.container.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.glow <= 0.0 && !self.swell.is_active() && self.container.tick_idle()
    }
    fn tick(&mut self, dt: f32) -> bool {
        let children = iron_engine_core::core::widget::tick_child(&mut self.container, dt);
        if self.glow > 0.0 {
            self.glow = if self.glow_fade > 0.0 {
                (self.glow - dt.max(0.0) / self.glow_fade).max(0.0)
            } else {
                0.0
            };
        }
        // Pressed glass swells and comes back as its light goes.
        if self.glow < SWELL_UNTIL {
            self.swell.set_target(0.0);
        }
        let swelling = self.swell.is_active();
        self.swell.tick(dt);
        if swelling {
            self.mark_paint();
        }
        children || self.glow > 0.0 || swelling
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.glow = 0.0;
            self.swell.snap_to(0.0);
        }
        self.container.set_reduced_motion(reduced);
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let response = self.container.dispatch_event_to_target(target, event, rect);
        if let DomEventKind::PointerDown { x, y, .. } = event.kind {
            if response != EventResponse::Ignored || target == self.id() {
                self.light_up(x, y);
            }
        }
        response
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.container.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.container.children_mut()
    }
    /// Interactive glass takes presses on its own area (not on its children).
    fn is_hit_testable(&self) -> bool {
        self.interactive && self.glass.is_some()
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.painted.set(rect);
        // Deterministic opaque fallback for custom hosts using legacy flat output.
        out.push(self.resolved_style(theme).fallback_instance(rect, clip));
    }
    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        _: &[GpuPrimitiveInstance],
        _: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if !overlay && !rect.intersect(clip).is_empty() {
            self.painted.set(rect);
            let mut style = self.resolved_style(theme);
            let grown = (self.swell.value() * SWELL).max(0.0);
            let rect = LayoutRect::new(
                rect.x - grown,
                rect.y - grown,
                rect.width + grown * 2.0,
                rect.height + grown * 2.0,
            );
            if style.corner_radius > 0.0 {
                style.corner_radius += grown;
            }
            style.glass.glow_center = style.glass.glow_center.map(|c| c + grown);
            out.push(iron_engine_core::scene::paint::PaintCommand::Material {
                rect,
                clip,
                style,
                union: None,
            });
        }
    }
}

#[cfg(test)]
mod deprecated_names {
    use super::*;

    #[test]
    #[allow(deprecated)]
    fn with_style_is_with_layout_style() {
        let style = FlexDivStyle::row().with_width(CssValue::Px(123.0));
        let old = Md3Material::new(MaterialStyle::default(), FlexContainer::col())
            .with_style(style.clone());
        assert_eq!(old.container.style, style);
    }
}

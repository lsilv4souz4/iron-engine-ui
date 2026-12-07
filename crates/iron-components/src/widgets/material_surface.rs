//! A reusable backdrop surface. The host composes the background before its children.
use crate::prelude::*;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::scene::material::GLASS_CLEAR_DIM;

/// Time the interaction light of glass takes to fade, seconds.
pub const GLASS_GLOW_FADE_S: f32 = 0.45;

#[derive(Debug)]
/// Background surface that paints a material style behind its content.
pub struct Md3Material {
    container: FlexContainer,
    // Private, changed through `set_material` (which marks), so the
    // surface's paint is retained.
    material: MaterialStyle,
    theme_surface: bool,
    /// Glass preset resolved from the theme at paint time.
    glass: Option<GlassVariant>,
    /// Clear glass: dark layer for bright media.
    dimming: bool,
    /// Glass lights up where it is pressed.
    interactive: bool,
    reduced_motion: bool,
    /// Current interaction light (0 at rest) and its centre, dp from the
    /// top-left corner.
    glow: f32,
    glow_center: [f32; 2],
    /// Rectangle of the last paint, to place the press point.
    painted: std::cell::Cell<LayoutRect>,
}
impl Md3Material {
    /// Creates a surface with `material` wrapping `content`.
    pub fn new(material: MaterialStyle, content: impl Widget + 'static) -> Self {
        Self {
            container: FlexContainer::col().with_child(content),
            material,
            theme_surface: false,
            glass: None,
            dimming: false,
            interactive: false,
            reduced_motion: false,
            glow: 0.0,
            glow_center: [0.0; 2],
            painted: std::cell::Cell::new(LayoutRect::default()),
        }
    }

    /// Glass surface: the preset of `variant`
    /// follows the theme (light, dark, accessibility). Use it on the
    /// navigation layer (bars, menus, sheets, floating buttons), not on
    /// content, and do not mix the two variants on one screen. Corners come
    /// from `material.corner_radius` and `material.geometry`.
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

    fn mark_paint(&self) {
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
    /// Resolve tint RGB/fallback from the current MD3 surface role at paint time.
    pub fn with_theme_surface(mut self) -> Self {
        self.theme_surface = true;
        self
    }
    /// High contrast: the opaque glass keeps its shape with a 1 dp outline.
    fn contrast_outline(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
    ) -> Option<GpuPrimitiveInstance> {
        if self.glass.is_none() || theme.contrast() != md3_design::color::ContrastLevel::High {
            return None;
        }
        let corner = self.material.corner_radius.max(0.0);
        Some(
            GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: [corner; 4],
                border_color: theme.scheme().outline.to_linear_f32_rgba(),
                notch_data: [0.0, 0.0, 1.0, 0.0],
                ..Default::default()
            }
            .with_corner_geometry(self.material.geometry),
        )
    }

    fn opaque_policy(theme: &ThemeManager) -> bool {
        theme.reduced_transparency() || theme.contrast() == md3_design::color::ContrastLevel::High
    }

    fn resolved_style(&self, theme: &ThemeManager) -> MaterialStyle {
        if let Some(variant) = self.glass {
            let mut style = MaterialStyle::glass(variant, theme);
            style.corner_radius = self.material.corner_radius;
            style.geometry = self.material.geometry;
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
        style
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
        self.container.layout(engine, ctx)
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
        self.glow <= 0.0 && self.container.tick_idle()
    }
    fn tick(&mut self, dt: f32) -> bool {
        let children = iron_engine_core::core::widget::tick_child(&mut self.container, dt);
        if self.glow > 0.0 {
            self.glow = (self.glow - dt.max(0.0) / GLASS_GLOW_FADE_S).max(0.0);
        }
        children || self.glow > 0.0
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.glow = 0.0;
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
        out.extend(self.contrast_outline(rect, clip, theme));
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
            let style = self.resolved_style(theme);
            out.push(iron_engine_core::scene::paint::PaintCommand::Material { rect, clip, style });
            if let Some(outline) = self.contrast_outline(rect, clip, theme) {
                out.push(iron_engine_core::scene::paint::PaintCommand::Paint {
                    primitives: vec![outline],
                    text: Vec::new(),
                });
            }
        }
    }
}

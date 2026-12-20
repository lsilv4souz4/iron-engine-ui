//! Backdrop material description (plain data); the GPU composer lives in `iron-gpu-wgpu`.
use crate::layout::LayoutRect;
use md3_design::shape::CornerGeometry;

#[derive(Debug, Clone, Copy, PartialEq)]
/// Backdrop material settings: blur, corner shape, tint and saturation.
pub struct MaterialStyle {
    /// Blur radius in logical dp. Zero keeps the backdrop sharp.
    pub radius: f32,
    /// Corner radius in logical dp.
    pub corner_radius: f32,
    /// Corner geometry used to clip the material.
    pub geometry: CornerGeometry,
    /// Linear, unpremultiplied RGBA tint.
    pub tint: [f32; 4],
    /// Saturation multiplier applied to the backdrop.
    pub saturation: f32,
    /// Optional refraction displacement, dp; bounded to 0..4.
    pub refraction: f32,
    /// Replaces the blur with a plain surface when the user asks for reduced transparency.
    pub reduced_transparency: bool,
    /// Opaque linear fallback used for reduced transparency / contrast policies.
    pub fallback: [f32; 3],
    /// Glass optics (lens, edge light, adaptation, dimming, glow). The default
    /// turns all of them off and the material draws exactly as before.
    pub glass: GlassOptics,
    /// Width of the thin border the material draws inside its own shape, dp.
    /// Zero (the default) draws none.
    pub border_width: f32,
    /// Linear, unpremultiplied RGBA color of the border.
    pub border_color: [f32; 4],
    /// Progressive material: at full strength on one line and gone on the
    /// other. `None` (the default) is uniform.
    pub ramp: Option<MaterialRamp>,
    /// Fine noise over the material (0..=1), against the color bands of a
    /// wide blur. Zero (the default) draws none.
    pub grain: f32,
    /// Fills the material with the picture next to this side, mirrored,
    /// instead of what is behind it.
    pub mirror: Option<MaterialEdge>,
}

/// Direction in which a progressive material fades, in fractions of its
/// rectangle (`[0, 0]` is the top left corner, `[1, 1]` the bottom right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialRamp {
    /// Where the material has its full strength.
    pub from: [f32; 2],
    /// Where nothing of it is left and the backdrop is sharp.
    pub to: [f32; 2],
}

impl MaterialRamp {
    /// Full strength at `edge`, gone at the opposite side.
    pub fn from_edge(edge: MaterialEdge) -> Self {
        let (from, to) = match edge {
            MaterialEdge::Top => ([0.0, 0.0], [0.0, 1.0]),
            MaterialEdge::Bottom => ([0.0, 1.0], [0.0, 0.0]),
            MaterialEdge::Left => ([0.0, 0.0], [1.0, 0.0]),
            MaterialEdge::Right => ([1.0, 0.0], [0.0, 0.0]),
        };
        Self { from, to }
    }

    fn valid(self) -> bool {
        self.from
            .iter()
            .chain(&self.to)
            .all(|v| v.is_finite() && v.abs() <= 16.0)
            && self.from != self.to
    }
}

/// A side of a material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialEdge {
    /// The top side.
    Top,
    /// The right side.
    Right,
    /// The bottom side.
    Bottom,
    /// The left side.
    Left,
}

/// Most shapes one [`MaterialUnion`] draws.
pub const MAX_UNION_SHAPES: usize = 8;

/// One shape of a [`MaterialUnion`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialShape {
    /// Rectangle of the shape, in the space of the material.
    pub rect: LayoutRect,
    /// Corner radius in logical dp.
    pub radius: f32,
}

/// Shapes drawn as one piece of material: those closer than `reach` flow
/// into each other with a rounded neck, and part again as they move away.
/// All of them read the backdrop once, so glass never shows other glass.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialUnion {
    shapes: Vec<MaterialShape>,
    reach: f32,
}

impl MaterialUnion {
    /// Joins `shapes` (the first [`MAX_UNION_SHAPES`]; empty ones are left
    /// out) that are up to `reach` dp apart. `None` without a visible shape.
    pub fn new(shapes: impl IntoIterator<Item = MaterialShape>, reach: f32) -> Option<Self> {
        let shapes: Vec<_> = shapes
            .into_iter()
            .filter(|s| {
                s.rect.to_array().iter().all(|v| v.is_finite())
                    && s.rect.width > 0.0
                    && s.rect.height > 0.0
                    && s.radius.is_finite()
            })
            .take(MAX_UNION_SHAPES)
            .collect();
        (!shapes.is_empty()).then(|| Self {
            shapes,
            reach: if reach.is_finite() {
                reach.clamp(0.0, 256.0)
            } else {
                0.0
            },
        })
    }

    /// The shapes joined here.
    pub fn shapes(&self) -> &[MaterialShape] {
        &self.shapes
    }

    /// Distance in dp at which two shapes start to touch.
    pub fn reach(&self) -> f32 {
        self.reach
    }

    /// The rectangle around every shape: the one its material command takes.
    /// The joined outline never leaves it.
    pub fn bounds(&self) -> LayoutRect {
        let mut edges = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for s in &self.shapes {
            edges[0] = edges[0].min(s.rect.x);
            edges[1] = edges[1].min(s.rect.y);
            edges[2] = edges[2].max(s.rect.x + s.rect.width);
            edges[3] = edges[3].max(s.rect.y + s.rect.height);
        }
        let [left, top, right, bottom] = edges;
        LayoutRect::new(left, top, right - left, bottom - top)
    }

    /// The smallest corner of the shapes, dp: the corner of [`Self::bounds`].
    pub fn corner_radius(&self) -> f32 {
        let smallest = |r: f32, s: &MaterialShape| {
            let half = s.rect.width.min(s.rect.height) * 0.5;
            r.min(s.radius.clamp(0.0, half))
        };
        self.shapes.iter().fold(f32::MAX, smallest)
    }
}

/// Rows of [`MaterialStyle::detail_uniforms`].
pub const DETAIL_ROWS: usize = 13;

/// Optical layer of a glass material. Every
/// field off (zero) reproduces the plain blurred material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassOptics {
    /// Lens depth near the edges, dp (0..=24): the backdrop bends along the
    /// shape normal in a band twice as wide, as light does through a
    /// curved rim.
    pub lens: f32,
    /// Edge light intensity (0..=1): a thin highlight on the rim facing the
    /// light and a weaker one on the opposite rim.
    pub specular: f32,
    /// Direction the light comes from, degrees on screen (0 = right, 90 =
    /// down, 225 = top left). One light for the whole window.
    pub light_angle: f32,
    /// How much the backdrop luminance is pulled into `luminance_range`
    /// (0..=1), so text on the glass stays legible over any content.
    pub adaptive: f32,
    /// Relative luminance range kept by `adaptive`, `[low, high]` in 0..=1.
    pub luminance_range: [f32; 2],
    /// Dark layer over the backdrop (0..=1); 0.35 for clear glass over a
    /// bright picture.
    pub dim: f32,
    /// Interaction light (0..=1), a soft radial glow around `glow_center`.
    pub glow: f32,
    /// Centre of the glow, dp from the top-left corner of the material.
    pub glow_center: [f32; 2],
}

impl Default for GlassOptics {
    fn default() -> Self {
        Self {
            lens: 0.0,
            specular: 0.0,
            light_angle: 225.0,
            adaptive: 0.0,
            luminance_range: [0.0, 1.0],
            dim: 0.0,
            glow: 0.0,
            glow_center: [0.0, 0.0],
        }
    }
}

impl GlassOptics {
    /// `true` when any optical effect is on.
    pub fn is_active(self) -> bool {
        self.lens > 0.0
            || self.specular > 0.0
            || self.adaptive > 0.0
            || self.dim > 0.0
            || self.glow > 0.0
    }

    /// All values finite and within range.
    pub fn valid(self) -> bool {
        let [low, high] = self.luminance_range;
        [
            self.lens,
            self.specular,
            self.light_angle,
            self.adaptive,
            low,
            high,
            self.dim,
            self.glow,
            self.glow_center[0],
            self.glow_center[1],
        ]
        .iter()
        .all(|v| v.is_finite())
            && (0.0..=24.0).contains(&self.lens)
            && [self.specular, self.adaptive, self.dim, self.glow, low, high]
                .iter()
                .all(|v| (0.0..=1.0).contains(v))
            && low <= high
    }
}
impl Default for MaterialStyle {
    fn default() -> Self {
        Self {
            radius: 16.0,
            corner_radius: 16.0,
            geometry: CornerGeometry::Continuous,
            tint: [0.9, 0.9, 0.9, 0.3],
            saturation: 1.0,
            refraction: 0.0,
            reduced_transparency: false,
            fallback: [0.9; 3],
            glass: GlassOptics::default(),
            border_width: 0.0,
            border_color: [0.0; 4],
            ramp: None,
            grain: 0.0,
            mirror: None,
        }
    }
}
pub use md3_design::glass::{GlassTuning, GlassVariant};

/// Minimum contrast ratio between the theme text (`on_surface`) and regular
/// glass (WCAG AA for body text).
pub const GLASS_TEXT_CONTRAST: f32 = 4.5;

/// Dimming of clear glass over a bright picture.
pub const GLASS_CLEAR_DIM: f32 = 0.35;

fn relative_luminance(rgb: [f32; 4]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

impl MaterialStyle {
    /// Glass preset for `variant`, from the theme: tint and fallback from
    /// `surface_container`, and (regular) a luminance range that keeps the
    /// theme text at [`GLASS_TEXT_CONTRAST`] over any backdrop.
    ///
    /// The app-level tuning of the theme for `variant`
    /// (`DesignConfig::with_glass_tuning`) is already applied.
    pub fn glass(variant: GlassVariant, theme: &crate::core::theme::ThemeManager) -> Self {
        Self::glass_tuned(variant, theme, GlassTuning::NONE)
    }

    /// [`Self::glass`] with the tuning of one surface over the theme's. The
    /// glass intensity of the theme comes last, so it scales a tuned surface
    /// like any other.
    pub fn glass_tuned(
        variant: GlassVariant,
        theme: &crate::core::theme::ThemeManager,
        tuning: GlassTuning,
    ) -> Self {
        let mut style = Self::glass_preset(variant, theme);
        style.apply_glass_tuning(tuning.over(theme.glass_tuning(variant)));
        style.scale_glass(theme.glass_intensity());
        style.glass.light_angle += theme.light_turn();
        style
    }

    /// Goes from this glass (`intensity` 1) to an opaque surface (0): less
    /// blur, lens and light, color back to normal, and a denser tint.
    fn scale_glass(&mut self, intensity: f32) {
        if intensity >= 1.0 {
            return;
        }
        self.radius *= intensity;
        self.glass.lens *= intensity;
        self.glass.specular *= intensity;
        self.saturation = 1.0 + (self.saturation - 1.0) * intensity;
        self.tint[3] = 1.0 - (1.0 - self.tint[3]) * intensity;
    }

    /// Applies `tuning` over the style: each value it sets replaces the
    /// current one (limited to its range), the rest stays. Values the preset
    /// derives from others (the luminance range follows the theme text, not
    /// the tint) are kept.
    pub fn apply_glass_tuning(&mut self, tuning: GlassTuning) {
        let t = tuning.sanitized();
        if let Some(v) = t.blur {
            self.radius = v;
        }
        if let Some(v) = t.tint_opacity {
            self.tint[3] = v;
        }
        if let Some(v) = t.saturation {
            self.saturation = v;
        }
        if let Some(v) = t.adaptive {
            self.glass.adaptive = v;
        }
        if let Some(v) = t.lens {
            self.glass.lens = v;
        }
        if let Some(v) = t.specular {
            self.glass.specular = v;
        }
        if let Some(v) = t.light_angle {
            self.glass.light_angle = v;
        }
        if let Some(v) = t.grain {
            self.grain = v;
        }
    }

    fn glass_preset(variant: GlassVariant, theme: &crate::core::theme::ThemeManager) -> Self {
        let scheme = theme.scheme();
        let surface = scheme.surface_container.to_linear_f32_rgba();
        let text = relative_luminance(scheme.on_surface.to_linear_f32_rgba());
        let dark = theme.is_dark();
        let c = GLASS_TEXT_CONTRAST;
        let luminance_range = if dark {
            [0.0, ((text + 0.05) / c - 0.05).clamp(0.0, 1.0)]
        } else {
            [(c * (text + 0.05) - 0.05).clamp(0.0, 1.0), 1.0]
        };
        let base = Self {
            radius: 20.0,
            corner_radius: 16.0,
            geometry: CornerGeometry::Continuous,
            tint: [
                surface[0],
                surface[1],
                surface[2],
                if dark { 0.45 } else { 0.35 },
            ],
            saturation: 1.6,
            refraction: 0.0,
            reduced_transparency: false,
            fallback: [surface[0], surface[1], surface[2]],
            glass: GlassOptics {
                lens: 8.0,
                specular: 0.6,
                light_angle: 225.0,
                adaptive: 1.0,
                luminance_range,
                ..GlassOptics::default()
            },
            border_width: 0.0,
            border_color: [0.0; 4],
            ramp: None,
            grain: 0.0,
            mirror: None,
        };
        match variant {
            GlassVariant::Regular => base,
            GlassVariant::Clear => Self {
                radius: 3.0,
                tint: [surface[0], surface[1], surface[2], 0.06],
                saturation: 1.2,
                glass: GlassOptics {
                    lens: 10.0,
                    specular: 0.8,
                    light_angle: 225.0,
                    ..GlassOptics::default()
                },
                ..base
            },
        }
    }

    /// Returns the padding in pixels) needed around the rectangle for the blur at `scale`.
    pub fn filter_padding(self, scale: f32) -> u32 {
        let radius = if self.reduced_transparency {
            0.0
        } else {
            (self.radius * scale).min(512.0)
        };
        let lens = if self.reduced_transparency {
            0.0
        } else {
            self.glass.lens * scale
        };
        (radius * 4.0 + self.refraction * scale + lens + 4.0)
            .ceil()
            .min(4096.0) as u32
    }
    /// How far outside `rect` (the same unit as `scale` gives) the backdrop is
    /// read: the blur's support, and the mirrored picture when there is one.
    pub fn backdrop_padding(self, rect: LayoutRect, scale: f32) -> u32 {
        let mirrored = match self.mirror {
            Some(_) if self.reduced_transparency => 0.0,
            Some(MaterialEdge::Left | MaterialEdge::Right) => rect.width,
            Some(MaterialEdge::Top | MaterialEdge::Bottom) => rect.height,
            None => 0.0,
        };
        self.filter_padding(scale)
            .saturating_add(mirrored.clamp(0.0, 8192.0).ceil() as u32)
    }

    /// The values the material shader reads for the ramp, the grain, the
    /// mirrored picture and the joined shapes. `rect` is the material's, in
    /// physical pixels; both renderers fill their uniforms from here.
    pub fn detail_uniforms(
        &self,
        rect: LayoutRect,
        scale: f32,
        union: Option<&MaterialUnion>,
    ) -> [[f32; 4]; DETAIL_ROWS] {
        let mut out = [[0.0; 4]; DETAIL_ROWS];
        let [ramp, info, mirror, rest @ ..] = &mut out;
        let at = |p: [f32; 2]| [rect.x + p[0] * rect.width, rect.y + p[1] * rect.height];
        if let (Some(r), false) = (self.ramp, self.reduced_transparency) {
            let ([fx, fy], [tx, ty]) = (at(r.from), at(r.to));
            *ramp = [fx, fy, tx, ty];
            // At least one pixel, so a ramp without blur still fades.
            info[0] = (self.radius * scale * 0.35).clamp(1.0, 24.0);
        }
        if !self.reduced_transparency {
            info[1] = self.grain;
            *mirror = match self.mirror {
                None => [0.0; 4],
                Some(MaterialEdge::Left) => [1.0, rect.x, 0.0, 0.0],
                Some(MaterialEdge::Right) => [1.0, rect.x + rect.width, 0.0, 0.0],
                Some(MaterialEdge::Top) => [2.0, rect.y, 0.0, 0.0],
                Some(MaterialEdge::Bottom) => [2.0, rect.y + rect.height, 0.0, 0.0],
            };
        }
        if let Some(union) = union {
            info[2] = union.shapes.len() as f32;
            // The smooth minimum bridges a gap of half its width.
            info[3] = (union.reach * 2.0 * scale).max(1e-3);
            let (rects, radii) = rest.split_at_mut(MAX_UNION_SHAPES);
            let corners = radii.iter_mut().flatten();
            for ((shape, row), corner) in union.shapes.iter().zip(rects).zip(corners) {
                *row = shape.rect.to_array().map(|v| v * scale);
                *corner = shape.radius.max(0.0) * scale;
            }
        }
        out
    }

    /// Returns the flat-color instance used when the material cannot be drawn.
    pub fn fallback_instance(
        self,
        rect: crate::layout::LayoutRect,
        clip: crate::layout::LayoutRect,
    ) -> super::instance::GpuPrimitiveInstance {
        let color = self.fallback.map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.9
            }
        });
        let corner = if self.corner_radius.is_finite() {
            self.corner_radius.max(0.0)
        } else {
            0.0
        };
        let border = self.border_width.is_finite() && self.border_width > 0.0;
        super::instance::GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [corner; 4],
            bg_color: [color[0], color[1], color[2], 1.0],
            border_color: if border { self.border_color } else { [0.0; 4] },
            notch_data: [0.0, 0.0, if border { self.border_width } else { 0.0 }, 0.0],
            ..Default::default()
        }
        .with_corner_geometry(self.geometry)
    }
    /// Returns true when all values are finite and within range.
    pub fn valid(self) -> bool {
        [
            self.radius,
            self.corner_radius,
            self.saturation,
            self.refraction,
            self.border_width,
        ]
        .iter()
        .chain(self.tint.iter())
        .chain(self.border_color.iter())
        .chain(self.fallback.iter())
        .all(|v| v.is_finite())
            && (0.0..=128.0).contains(&self.radius)
            && self.corner_radius >= 0.0
            && (0.0..=2.0).contains(&self.saturation)
            && (0.0..=4.0).contains(&self.refraction)
            && self.glass.valid()
            && (0.0..=64.0).contains(&self.border_width)
            && (0.0..=1.0).contains(&self.grain)
            && self.ramp.is_none_or(MaterialRamp::valid)
            && self.border_color.iter().all(|v| (0.0..=1.0).contains(v))
            && self
                .tint
                .iter()
                .chain(self.fallback.iter())
                .all(|v| (0.0..=1.0).contains(v))
    }
}

#[cfg(test)]
mod glass_tests {
    use super::{GlassOptics, MaterialStyle};

    #[test]
    fn the_lens_widens_the_backdrop_read_and_reduced_transparency_drops_it() {
        let plain = MaterialStyle::default();
        let lens = MaterialStyle {
            glass: GlassOptics {
                lens: 10.0,
                ..GlassOptics::default()
            },
            ..plain
        };
        assert_eq!(lens.filter_padding(2.0), plain.filter_padding(2.0) + 20);
        let reduced = MaterialStyle {
            reduced_transparency: true,
            ..lens
        };
        assert_eq!(reduced.filter_padding(2.0), 4);
        assert!(!GlassOptics::default().is_active());
        assert!(lens.glass.is_active() && lens.valid());
    }
}

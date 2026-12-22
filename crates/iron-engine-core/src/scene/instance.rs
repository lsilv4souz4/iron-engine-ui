//! # 2D primitive instance with SDF for the GPU renderer
//!
//! Compact, safe data structure for instancing via wgpu and bytemuck.

#[cfg(feature = "gpu-pod")]
use bytemuck::{Pod, Zeroable};

/// Primitive instance sent to the GPU in primitive.wgsl.
///
/// Colors are linear and not premultiplied; the shader premultiplies and
/// applies the edge coverage exactly once (`PREMULTIPLIED_ALPHA` blend).
///
/// Shadows: `shadow_data` and `shadow_key` are two independent layers in the
/// format `[offset_y, blur_radius, spread, opacity]` (CSS `box-shadow`
/// semantics, black color). For MD3 elevation use
/// [`GpuPrimitiveInstance::with_elevation`], which puts the ambient light in
/// `shadow_data` and the key light in `shadow_key`. Layers with zero opacity
/// are not drawn.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "gpu-pod", derive(Pod, Zeroable))]
pub struct GpuPrimitiveInstance {
    /// Position and size as `x, y, width, height` in logical dp; the GPU projects them once.
    pub bounds: [f32; 4], // x, y, width, height (logical dp; GPU projects once)
    /// Clipping rectangle as `x, y, width, height`.
    pub clip_bounds: [f32; 4], // scissor/clipping rect (x, y, w, h)
    /// Corner radii: top left, top right, bottom right, bottom left.
    pub corner_radii: [f32; 4], // top_left, top_right, bottom_right, bottom_left (CornerRadius4)
    /// Surface color, linear RGBA.
    pub bg_color: [f32; 4], // Linear RGBA surface color
    /// State layer color, linear RGBA with its opacity included.
    pub state_color: [f32; 4], // State layer color (linear RGBA with opacity baked in)
    /// Border color or focus ring color, linear RGBA.
    pub border_color: [f32; 4], // Border color or focus ring
    /// Ripple position x, position y, radius and alpha.
    pub ripple_data: [f32; 4], // ripple_x, ripple_y, ripple_radius, ripple_alpha
    /// Ambient shadow layer: offset y, blur radius, spread and opacity.
    pub shadow_data: [f32; 4], // camada 1 (ambient MD3): offset_y, blur_radius, spread, opacity
    /// Notch start x, notch end x, border width and flags.
    pub notch_data: [f32; 4], // notch_x_start, notch_x_end, border_width, flags
    /// Key shadow layer: offset y, blur radius, spread and opacity.
    pub shadow_key: [f32; 4], // camada 2 (key MD3): offset_y, blur_radius, spread, opacity
}

impl Default for GpuPrimitiveInstance {
    fn default() -> Self {
        Self {
            bounds: [0.0, 0.0, 0.0, 0.0],
            clip_bounds: [-1e4, -1e4, 2e4, 2e4],
            corner_radii: [0.0, 0.0, 0.0, 0.0],
            bg_color: [0.0, 0.0, 0.0, 0.0],
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: [0.0, 0.0, 0.0, 0.0],
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            shadow_data: [0.0, 0.0, 0.0, 0.0],
            notch_data: [0.0, 0.0, 0.0, 0.0],
            shadow_key: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

impl GpuPrimitiveInstance {
    /// Mode: fill, state layer, ripple, border and the two MD3 shadow
    /// layers, as before paint modes (every unstyled primitive).
    pub const MODE_CLASSIC: u32 = 0;
    /// Mode: one band of a linear gradient. `ripple_data` holds the gradient
    /// line `[x0, y0, x1, y1]` relative to `bounds.xy` (logical dp).
    pub const MODE_LINEAR: u32 = 1;
    /// Mode: one band of a radial (elliptical) gradient; `ripple_data` holds
    /// the center and radii `[cx, cy, rx, ry]` relative to `bounds.xy`.
    pub const MODE_RADIAL: u32 = 2;
    /// Mode: one band of a conic (sweep) gradient; `ripple_data` holds the
    /// center and start angle `[cx, cy, radians, 0]` (clockwise from the top).
    pub const MODE_CONIC: u32 = 3;
    /// Mode: an outer box shadow of color `bg_color`, drawn only outside the
    /// rounded box (CSS `box-shadow`); `ripple_data` holds `[offset_x,
    /// offset_y, blur, spread]`.
    pub const MODE_SHADOW: u32 = 4;
    /// Mode: an inset box shadow of color `bg_color`, drawn only inside the
    /// rounded box (CSS `box-shadow: inset`); `ripple_data` as in
    /// [`MODE_SHADOW`](Self::MODE_SHADOW).
    pub const MODE_INSET_SHADOW: u32 = 5;
    /// Style flag of [`MODE_SHADOW`](Self::MODE_SHADOW): the shadow is light,
    /// added to what is below it.
    pub const SHADOW_GLOW: u32 = 1;
    /// Style flag (low bits): a dashed border, dashes three widths long with
    /// gaps of three widths, fitted to the perimeter.
    pub const BORDER_DASHED: u32 = 1;
    /// Style flag: a dotted border, round dots one width across, one width
    /// apart.
    pub const BORDER_DOTTED: u32 = 2;
    /// Style flag: a double border, two lines a third of the width each.
    pub const BORDER_DOUBLE: u32 = 3;
    /// Classic-mode flag: the ripple in `ripple_data` is tinted with
    /// `state_color.rgb` and composited over the fill with the alpha of
    /// `ripple_data[3]` at its origin, so it also shows over a transparent
    /// fill. Without it the ripple is the white wave of the first version.
    /// Shares its bit with [`BAND_FROM_START`](Self::BAND_FROM_START), which
    /// only the gradient band modes read.
    pub const RIPPLE_TINTED: u32 = 4;
    /// Band flag: the band also owns gradient positions before its start.
    pub const BAND_FROM_START: u32 = 4;
    /// Band flag: the band also owns gradient positions after its end.
    pub const BAND_TO_END: u32 = 8;

    /// Paint code packed in `notch_data[3]` above the corner geometry
    /// flag: `notch_data[3] = geometry + 4 * (flags + 16 * mode)`, where
    /// `geometry` is -1, 0 or 1 (see [`Self::with_corner_geometry`]). Every
    /// unstyled primitive has code 0, so its bytes are unchanged.
    fn paint_code(&self) -> u32 {
        // floor((w + 1.5) / 4): any geometry flag in [-1.5, 2.5) is code 0,
        // as the shader decodes it; NaN and negatives are 0 too.
        ((self.notch_data[3] + 1.5) * 0.25).floor().max(0.0) as u32
    }

    /// Border width in dp (`notch_data[2]`); 0 is no border.
    pub fn border_width(&self) -> f32 {
        self.notch_data[2]
    }

    /// Drawing mode, one of the `MODE_*` constants.
    pub fn mode(&self) -> u32 {
        self.paint_code() >> 4
    }

    /// Border style (`BORDER_*`, two low bits) and `BAND_*` flags.
    pub fn style_flags(&self) -> u32 {
        self.paint_code() & 15
    }

    /// The corner geometry flag of `notch_data[3]` without the paint code.
    pub fn corner_geometry_flag(&self) -> f32 {
        self.notch_data[3] - 4.0 * self.paint_code() as f32
    }

    /// Sets the drawing mode (`MODE_*`) and the style flags
    /// (`BORDER_*` | `BAND_*`), keeping the corner geometry. The modes other
    /// than [`MODE_CLASSIC`](Self::MODE_CLASSIC) read their geometry from
    /// `ripple_data` and, for gradient bands, the band range `[start, end)`
    /// from `notch_data[0..2]`; they draw no ripple, notch or border. In the
    /// band modes `bg_color` (at `start`) and `state_color` (at `end`) are
    /// **sRGB-encoded, not premultiplied**, and are interpolated
    /// premultiplied in sRGB, like CSS.
    pub fn with_paint_mode(mut self, mode: u32, flags: u32) -> Self {
        let code = (mode.min(7) << 4) | (flags & 15);
        self.notch_data[3] = self.corner_geometry_flag() + 4.0 * code as f32;
        self
    }

    /// Gives the primitive a ripple wave centred at (`x`, `y`) in logical dp,
    /// `radius` dp wide, in `tint` with `alpha` at its centre (falling to
    /// zero at the radius), keeping the corner geometry and the border
    /// style. The tint goes in `state_color.rgb`: a primitive whose state
    /// layer has another color needs a second primitive for the wave. Only
    /// [`MODE_CLASSIC`](Self::MODE_CLASSIC) primitives draw it.
    pub fn with_ripple(mut self, x: f32, y: f32, radius: f32, alpha: f32, tint: [f32; 3]) -> Self {
        self.set_ripple(x, y, radius, alpha, tint);
        self
    }

    /// [`Self::with_ripple`] in place.
    pub fn set_ripple(&mut self, x: f32, y: f32, radius: f32, alpha: f32, tint: [f32; 3]) {
        if self.mode() != Self::MODE_CLASSIC {
            return;
        }
        self.ripple_data = [x, y, radius, alpha];
        self.state_color = [tint[0], tint[1], tint[2], self.state_color[3]];
        let code = self.paint_code() | Self::RIPPLE_TINTED;
        self.notch_data[3] = self.corner_geometry_flag() + 4.0 * code as f32;
    }

    /// Whether the ripple of this primitive is tinted
    /// ([`RIPPLE_TINTED`](Self::RIPPLE_TINTED)).
    pub fn ripple_tinted(&self) -> bool {
        self.mode() == Self::MODE_CLASSIC && self.style_flags() & Self::RIPPLE_TINTED != 0
    }

    /// Gives the primitive the theme's corner geometry `flag` unless it
    /// chose one (a geometry flag of 0 inherits), keeping the paint code.
    ///
    /// A shape with round ends stays a circle or a capsule in every family: a
    /// continuous corner as large as half the side would make it a box.
    #[inline]
    pub fn inherit_corner_geometry(&mut self, flag: f32) {
        let flag = if flag > 0.0 && self.has_round_ends() {
            md3_design::shape::CornerGeometry::Circular.shader_flag()
        } else {
            flag
        };
        let w = self.notch_data[3];
        if w == 0.0 {
            self.notch_data[3] = flag;
        } else if w >= 2.5 && self.corner_geometry_flag() == 0.0 {
            self.notch_data[3] = w + flag;
        }
    }

    /// Whether every rounded corner takes up half of the short side.
    fn has_round_ends(&self) -> bool {
        let [_, _, w, h] = self.bounds;
        let full = w.min(h) * 0.49;
        self.corner_radii.iter().any(|r| *r > 0.0)
            && self.corner_radii.iter().all(|r| *r <= 0.0 || *r >= full)
    }

    /// Select the same contour for fill, stroke and shadow without growing the
    /// instance buffer. notch_data.w is reserved for this geometry discriminator
    /// (plus the paint code above it, which this keeps).
    pub fn with_corner_geometry(mut self, geometry: md3_design::shape::CornerGeometry) -> Self {
        let code = self.paint_code();
        self.notch_data[3] = geometry.shader_flag() + 4.0 * code as f32;
        self
    }

    /// Both MD3 shadow layers of `elevation`: ambient in `shadow_data`, key in
    /// `shadow_key`.
    pub fn with_elevation(mut self, elevation: md3_design::tokens::Elevation) -> Self {
        self.shadow_data = elevation.to_shader_params();
        self.shadow_key = elevation.to_key_shader_params();
        self
    }

    /// [`Self::with_elevation`] with the shadows of the theme's
    /// [`ElevationConfig`](md3_design::tokens::ElevationConfig): level heights
    /// and shadow strength set by the app.
    pub fn with_elevation_config(
        mut self,
        elevation: md3_design::tokens::Elevation,
        config: &md3_design::tokens::ElevationConfig,
    ) -> Self {
        self.shadow_data = elevation.to_shader_params_with(config);
        self.shadow_key = elevation.to_key_shader_params_with(config);
        self
    }

    /// Logical distance the drawn quad (and the damage rect) extends past
    /// `bounds` on every side to contain both shadow layers. Must match
    /// `layer_margin` in the primitive shader (whose extra anti-aliasing fringe
    /// is covered by the 2 px pad of the damage planner). NaN propagates so
    /// callers can reject invalid data.
    pub fn shadow_margin(&self) -> f32 {
        let (a, b) = (
            layer_margin(self.shadow_data),
            layer_margin(self.shadow_key),
        );
        let c = if self.mode() == Self::MODE_SHADOW {
            box_shadow_margin(self.ripple_data, self.bg_color[3])
        } else {
            0.0
        };
        // f32::max ignores NaN; keep it visible instead.
        if a.is_nan() || b.is_nan() || c.is_nan() {
            return f32::NAN;
        }
        a.max(b).max(c)
    }
}

/// `max(|dx|, |dy|) + 3σ + spread` plus one pixel of coverage, for
/// an outer box shadow `[dx, dy, blur, spread]` of alpha `alpha`.
fn box_shadow_margin(shadow: [f32; 4], alpha: f32) -> f32 {
    let [dx, dy, blur, spread] = shadow;
    if shadow.iter().any(|v| v.is_nan()) || alpha.is_nan() {
        return f32::NAN;
    }
    if alpha <= 0.0 {
        return 0.0;
    }
    dx.abs().max(dy.abs()) + blur.max(0.0) * 1.5 + spread.max(0.0) + 1.0
}

/// `|offset| + 3σ + spread` (σ = blur / 2) plus one pixel of edge coverage.
/// Zero-opacity layers are skipped exactly as in the shader.
fn layer_margin(layer: [f32; 4]) -> f32 {
    let [offset, blur, spread, opacity] = layer;
    if layer.iter().any(|v| v.is_nan()) {
        return f32::NAN;
    }
    if opacity <= 0.0 {
        return 0.0;
    }
    offset.abs() + blur.max(0.0) * 1.5 + spread.max(0.0) + 1.0
}

#[cfg(test)]
mod tests {
    use super::GpuPrimitiveInstance as P;

    #[test]
    fn the_instance_stays_160_bytes() {
        // The paint code keeps the common primitive at its original size: every
        // primitive of every app is uploaded each frame it changes.
        assert_eq!(std::mem::size_of::<P>(), 160);
    }

    #[test]
    fn the_paint_code_sits_above_the_corner_geometry() {
        for geometry in [-1.0, 0.0, 1.0] {
            let plain = P {
                notch_data: [0.0, 0.0, 0.0, geometry],
                ..Default::default()
            };
            assert_eq!((plain.mode(), plain.style_flags()), (0, 0));
            let styled = plain.with_paint_mode(P::MODE_CONIC, P::BAND_TO_END | P::BORDER_DOTTED);
            assert_eq!(styled.mode(), P::MODE_CONIC);
            assert_eq!(styled.style_flags(), P::BAND_TO_END | P::BORDER_DOTTED);
            assert_eq!(styled.corner_geometry_flag(), geometry);
            // Clearing the code gives the plain bytes back.
            assert_eq!(styled.with_paint_mode(0, 0), plain);
        }
        let mut inherit = P::default().with_paint_mode(P::MODE_SHADOW, 0);
        inherit.inherit_corner_geometry(1.0);
        assert_eq!(
            (inherit.mode(), inherit.corner_geometry_flag()),
            (P::MODE_SHADOW, 1.0)
        );
        let chosen = inherit;
        inherit.inherit_corner_geometry(-1.0);
        assert_eq!(inherit, chosen);
        let mut plain = P::default();
        plain.inherit_corner_geometry(-1.0);
        assert_eq!(plain.notch_data[3], -1.0);
    }

    #[test]
    fn round_ends_stay_round_in_the_continuous_family() {
        let flag = |radii: [f32; 4]| {
            let mut p = P {
                bounds: [0.0, 0.0, 52.0, 32.0],
                corner_radii: radii,
                ..Default::default()
            };
            p.inherit_corner_geometry(1.0);
            p.corner_geometry_flag()
        };
        assert_eq!(flag([16.0; 4]), -1.0, "a capsule");
        assert_eq!(flag([16.0, 0.0, 0.0, 16.0]), -1.0, "half of one");
        assert_eq!(flag([12.0; 4]), 1.0, "a card");
        assert_eq!(flag([16.0, 4.0, 4.0, 16.0]), 1.0);
    }
}

//! Shape: corner geometry (the "shape family") and the corner radius scale.
//!
//! Continuous corners: a quarter superellipse of exponent four joins straight
//! edges with zero curvature (G2). Not a reproduction of Apple's private curve.
//! The field uses gradient normalization near the contour, not exact distance.

use crate::tokens::ShapeCorner;

/// Corner family used by every surface that does not override it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CornerGeometry {
    /// Resolve through the theme during widget-tree painting; standalone GPU
    /// instances fall back to circular corners.
    #[default]
    Inherit,
    /// Plain circular arcs.
    Circular,
    /// Continuous (smoothed) corners.
    Continuous,
}

/// The shape family of a design. Same type as [`CornerGeometry`]; the alias
/// names the role it plays in [`DesignConfig`](crate::DesignConfig).
pub type ShapeFamily = CornerGeometry;

impl CornerGeometry {
    /// Encoding read by the renderer's rounded-rectangle shader: `0` inherit,
    /// `-1` circular, `1` continuous. A plain number, so this crate stays free
    /// of GPU types.
    pub fn shader_flag(self) -> f32 {
        match self {
            Self::Inherit => 0.0,
            Self::Circular => -1.0,
            Self::Continuous => 1.0,
        }
    }
    /// Symmetric approximate distance field, in logical pixels. The independent
    /// oracle in revision_7_geometry samples normal bands up to half the radius:
    /// measured error <0.0002*r for a 0.05*r band, <0.035*r for a 0.5*r band.
    /// These are regression bounds on the sampled domain, not a proof for all
    /// positions. Thick strokes/shadows far from the contour remain approximate.
    pub fn distance(self, point: [f32; 2], half_size: [f32; 2], radius: f32) -> Option<f32> {
        if !point
            .iter()
            .chain(half_size.iter())
            .chain([radius].iter())
            .all(|v| v.is_finite())
            || half_size.iter().any(|v| *v < 0.0)
        {
            return None;
        }
        let radius = radius.clamp(0.0, half_size[0].min(half_size[1]));
        let q = [
            point[0].abs() - half_size[0] + radius,
            point[1].abs() - half_size[1] + radius,
        ];
        let positive = [q[0].max(0.0), q[1].max(0.0)];
        let inside = q[0].max(q[1]).min(0.0);
        if self != Self::Continuous {
            return Some(inside + positive[0].hypot(positive[1]) - radius);
        }
        let scale = positive[0].max(positive[1]);
        if scale < 1e-6 {
            return Some(inside - radius);
        }
        let v = [positive[0] / scale, positive[1] / scale];
        let norm = (v[0].powi(4) + v[1].powi(4)).sqrt().sqrt();
        let gradient = v[0].powi(3).hypot(v[1].powi(3)) / norm.powi(3);
        Some((scale * norm - radius) / gradient.max(1e-6))
    }
}

/// Resolved shape tokens: the family plus the Material 3 (Expressive) corner
/// scale in dp. `full` is not stored: it is half of the component height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTokens {
    /// Corner family; never [`CornerGeometry::Inherit`] once resolved.
    pub family: CornerGeometry,
    /// No rounding.
    pub none: f32,
    /// Extra small radius.
    pub extra_small: f32,
    /// Small radius.
    pub small: f32,
    /// Medium radius.
    pub medium: f32,
    /// Large radius.
    pub large: f32,
    /// Large radius, increased variant.
    pub large_increased: f32,
    /// Extra large radius.
    pub extra_large: f32,
    /// Extra large radius, increased variant.
    pub extra_large_increased: f32,
    /// Extra extra large radius.
    pub extra_extra_large: f32,
}

impl ShapeTokens {
    /// Material 3 corner scale with `family` (`Inherit` resolves to circular).
    pub fn material3(family: CornerGeometry) -> Self {
        let r = |c: ShapeCorner| c.radius_dp(0.0);
        Self {
            family: if family == CornerGeometry::Inherit {
                CornerGeometry::Circular
            } else {
                family
            },
            none: r(ShapeCorner::None),
            extra_small: r(ShapeCorner::ExtraSmall),
            small: r(ShapeCorner::Small),
            medium: r(ShapeCorner::Medium),
            large: r(ShapeCorner::Large),
            large_increased: r(ShapeCorner::LargeIncreased),
            extra_large: r(ShapeCorner::ExtraLarge),
            extra_large_increased: r(ShapeCorner::ExtraLargeIncreased),
            extra_extra_large: r(ShapeCorner::ExtraExtraLarge),
        }
    }

    /// Radius in dp of `corner` for a component `height` dp tall.
    pub fn radius(&self, corner: ShapeCorner, height: f32) -> f32 {
        match corner {
            ShapeCorner::None => self.none,
            ShapeCorner::ExtraSmall => self.extra_small,
            ShapeCorner::Small => self.small,
            ShapeCorner::Medium => self.medium,
            ShapeCorner::Large => self.large,
            ShapeCorner::LargeIncreased => self.large_increased,
            ShapeCorner::ExtraLarge => self.extra_large,
            ShapeCorner::ExtraLargeIncreased => self.extra_large_increased,
            ShapeCorner::ExtraExtraLarge => self.extra_extra_large,
            ShapeCorner::Full => (height / 2.0).max(0.0),
        }
    }
}

impl Default for ShapeTokens {
    fn default() -> Self {
        Self::material3(CornerGeometry::Circular)
    }
}

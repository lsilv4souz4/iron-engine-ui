//! Shape: corner geometry (the "shape family") and the corner radius scale.
//!
//! Continuous corners: a quarter superellipse of exponent four joins straight
//! edges with zero curvature (G2). Not a reproduction of Apple's private curve.
//! The field uses gradient normalization near the contour, not exact distance.
// Indices are enum discriminants or positions in fixed-size tables of the same
// length, in range by construction.
#![allow(clippy::indexing_slicing)]

use crate::tokens::{sane_dp, CornerRadius4, CornerRole};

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

/// Adjustable radii of the corner scale, in dp. `Full` is never stored: it is
/// half of the component height. The default is Material 3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeScale {
    dp: [f32; CornerRole::SCALE_LEN],
}

impl ShapeScale {
    /// Material 3: 0, 2, 4, 8, 12, 16, 20, 28, 32, 48 dp.
    pub const MATERIAL3: Self = Self {
        dp: [0.0, 2.0, 4.0, 8.0, 12.0, 16.0, 20.0, 28.0, 32.0, 48.0],
    };

    /// Radius in dp of `role`; `None` for `Full` (it depends on the height).
    pub fn corner(&self, role: CornerRole) -> Option<f32> {
        role.scale_index().map(|i| self.dp[i])
    }

    /// The scale with `role` set to `dp` (finite and at least 0; otherwise the
    /// value is ignored). `Full` has no stored value and is ignored.
    pub fn with_corner(mut self, role: CornerRole, dp: f32) -> Self {
        if let Some(i) = role.scale_index() {
            self.dp[i] = sane_dp(dp, self.dp[i]);
        }
        self
    }

    /// Every radius multiplied by `factor` ("rounder" above 1, "squarer"
    /// below); a factor that is not finite and non-negative is ignored.
    pub fn scaled(mut self, factor: f32) -> Self {
        if factor.is_finite() && factor >= 0.0 {
            for v in &mut self.dp {
                *v *= factor;
            }
        }
        self
    }

    /// Applies the roles that `patch` sets.
    pub fn patched(mut self, patch: &ShapeScalePatch) -> Self {
        for role in CornerRole::ALL {
            if let Some(v) = role.scale_index().and_then(|i| patch.dp[i]) {
                self = self.with_corner(role, v);
            }
        }
        self
    }
}

impl Default for ShapeScale {
    fn default() -> Self {
        Self::MATERIAL3
    }
}

/// Per-role radii (dp) that a [`ThemeOverride`](crate::ThemeOverride) changes
/// over the inherited [`ShapeScale`]. Empty by default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShapeScalePatch {
    dp: [Option<f32>; CornerRole::SCALE_LEN],
}

impl ShapeScalePatch {
    /// Sets `role` to `dp` (`Full` is ignored).
    pub fn with_corner(mut self, role: CornerRole, dp: f32) -> Self {
        if let Some(i) = role.scale_index() {
            self.dp[i] = Some(dp);
        }
        self
    }
    /// `true` when no role is set.
    pub fn is_empty(&self) -> bool {
        self.dp.iter().all(Option::is_none)
    }
}

/// Which corners of the box are rounded.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CornerSides {
    /// All four.
    #[default]
    All,
    /// Top left and top right (filled text field, tab).
    Top,
    /// Bottom left and bottom right.
    Bottom,
    /// The leading side (left in LTR, right in RTL).
    Start,
    /// The trailing side.
    End,
}

impl CornerSides {
    /// Which corners `[top_left, top_right, bottom_right, bottom_left]` are
    /// rounded; `Start` and `End` follow the text direction.
    pub fn rounded(self, rtl: bool) -> [bool; 4] {
        match (self, rtl) {
            (Self::All, _) => [true; 4],
            (Self::Top, _) => [true, true, false, false],
            (Self::Bottom, _) => [false, false, true, true],
            (Self::Start, false) | (Self::End, true) => [true, false, false, true],
            (Self::End, false) | (Self::Start, true) => [false, true, true, false],
        }
    }
}

/// Resolved shape tokens: the family plus the corner scale in dp (Material 3
/// by default, adjustable through [`ShapeScale`]). `full` is not stored: it is
/// half of the component height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTokens {
    /// Corner family; never [`CornerGeometry::Inherit`] once resolved.
    pub family: CornerGeometry,
    /// No rounding.
    pub none: f32,
    /// Minimal radius (2 dp in Material 3).
    pub minimal: f32,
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
        Self::from_scale(family, ShapeScale::MATERIAL3)
    }

    /// The tokens of `scale` with `family` (`Inherit` resolves to circular).
    pub fn from_scale(family: CornerGeometry, scale: ShapeScale) -> Self {
        let d = |role| scale.corner(role).unwrap_or(0.0);
        Self {
            family: if family == CornerGeometry::Inherit {
                CornerGeometry::Circular
            } else {
                family
            },
            none: d(CornerRole::None),
            minimal: d(CornerRole::Minimal),
            extra_small: d(CornerRole::ExtraSmall),
            small: d(CornerRole::Small),
            medium: d(CornerRole::Medium),
            large: d(CornerRole::Large),
            large_increased: d(CornerRole::LargeIncreased),
            extra_large: d(CornerRole::ExtraLarge),
            extra_large_increased: d(CornerRole::ExtraLargeIncreased),
            extra_extra_large: d(CornerRole::ExtraExtraLarge),
        }
    }

    /// Radius in dp of `corner` for a component `height` dp tall.
    pub fn radius(&self, corner: CornerRole, height: f32) -> f32 {
        match corner {
            CornerRole::None => self.none,
            CornerRole::Minimal => self.minimal,
            CornerRole::ExtraSmall => self.extra_small,
            CornerRole::Small => self.small,
            CornerRole::Medium => self.medium,
            CornerRole::Large => self.large,
            CornerRole::LargeIncreased => self.large_increased,
            CornerRole::ExtraLarge => self.extra_large,
            CornerRole::ExtraLargeIncreased => self.extra_large_increased,
            CornerRole::ExtraExtraLarge => self.extra_extra_large,
            CornerRole::Full => (height / 2.0).max(0.0),
        }
    }

    /// The four radii of `role` for a box `height` tall, rounded on `sides`
    /// (left to right text direction; see [`Self::radii_dir`]).
    pub fn radii(&self, role: CornerRole, sides: CornerSides, height: f32) -> CornerRadius4 {
        self.radii_dir(role, sides, height, false)
    }

    /// [`Self::radii`] where `Start` and `End` follow the text direction.
    pub fn radii_dir(
        &self,
        role: CornerRole,
        sides: CornerSides,
        height: f32,
        rtl: bool,
    ) -> CornerRadius4 {
        let r = self.radius(role, height);
        let (tl, tr, br, bl) = match (sides, rtl) {
            (CornerSides::All, _) => (r, r, r, r),
            (CornerSides::Top, _) => (r, r, 0.0, 0.0),
            (CornerSides::Bottom, _) => (0.0, 0.0, r, r),
            (CornerSides::Start, false) | (CornerSides::End, true) => (r, 0.0, 0.0, r),
            (CornerSides::End, false) | (CornerSides::Start, true) => (0.0, r, r, 0.0),
        };
        CornerRadius4 {
            top_left: tl,
            top_right: tr,
            bottom_right: br,
            bottom_left: bl,
        }
    }

    /// Radius of a shape nested in a parent of `outer_radius` with `gap` dp
    /// between them: `max(outer - gap, 0)`.
    pub fn concentric(outer_radius: f32, gap: f32) -> f32 {
        (outer_radius - gap).max(0.0)
    }
}

impl Default for ShapeTokens {
    fn default() -> Self {
        Self::material3(CornerGeometry::Circular)
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn default_tokens_are_the_material3_values() {
        let t = ShapeTokens::default();
        for role in CornerRole::ALL {
            assert_eq!(t.radius(role, 40.0), role.radius_dp(40.0), "{role:?}");
        }
    }

    #[test]
    fn scale_changes_the_resolved_radius() {
        let t = ShapeTokens::from_scale(
            CornerGeometry::Circular,
            ShapeScale::MATERIAL3
                .scaled(2.0)
                .with_corner(CornerRole::Small, 5.0),
        );
        assert_eq!(t.medium, 24.0);
        assert_eq!(t.small, 5.0);
        assert_eq!(t.radius(CornerRole::Full, 40.0), 20.0);
        let bad = ShapeScale::MATERIAL3
            .with_corner(CornerRole::Small, f32::NAN)
            .scaled(-1.0);
        assert_eq!(bad, ShapeScale::MATERIAL3);
    }

    #[test]
    fn sides_and_concentric() {
        let t = ShapeTokens::default();
        let top = t.radii(CornerRole::ExtraSmall, CornerSides::Top, 56.0);
        assert_eq!(top.to_array(), [4.0, 4.0, 0.0, 0.0]);
        let start = t.radii_dir(CornerRole::Small, CornerSides::Start, 40.0, true);
        assert_eq!(start.to_array(), [0.0, 8.0, 8.0, 0.0]);
        assert_eq!(ShapeTokens::concentric(12.0, -1.0), 13.0);
        assert_eq!(ShapeTokens::concentric(4.0, 8.0), 0.0);
    }
}

//! Lights (glTF `KHR_lights_punctual`; the Three.js `DirectionalLight`,
//! `PointLight` and `SpotLight`). A light lives on a [`Node`](crate::Node):
//! the node's position places it and its -Z axis aims it.

/// What kind of light, and its shape.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum LightKind {
    /// Parallel rays from far away (the sun). Intensity in lux.
    Directional,
    /// From one point in every direction. Intensity in candela.
    Point {
        /// Distance where the light reaches zero (`0`: no limit).
        range: f32,
    },
    /// A cone from one point. Intensity in candela.
    Spot {
        /// Distance where the light reaches zero (`0`: no limit).
        range: f32,
        /// Angle from the axis where the falloff starts, radians.
        inner_angle: f32,
        /// Angle from the axis where the light ends, radians.
        outer_angle: f32,
    },
}

/// `value` when finite, otherwise zero (no light, no cone).
fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// A light: kind, linear color and intensity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// Shape of the light.
    pub kind: LightKind,
    /// Linear RGB color.
    pub color: [f32; 3],
    /// Brightness (lux for directional, candela for point and spot).
    pub intensity: f32,
    /// Casts shadows (directional lights only; the first one in scene
    /// order that asks for it gets the shadow map).
    pub cast_shadows: bool,
}

impl Light {
    /// A white sun of `intensity` lux, shining along the node's -Z.
    pub fn directional(intensity: f32) -> Self {
        Self {
            kind: LightKind::Directional,
            color: [1.0; 3],
            intensity: finite_or_zero(intensity),
            cast_shadows: false,
        }
    }

    /// A white bulb of `intensity` candela.
    pub fn point(intensity: f32) -> Self {
        Self {
            kind: LightKind::Point { range: 0.0 },
            color: [1.0; 3],
            intensity: finite_or_zero(intensity),
            cast_shadows: false,
        }
    }

    /// A white spot of `intensity` candela with a cone of `outer_angle`
    /// radians (the soft edge starts at 80% of it).
    pub fn spot(intensity: f32, outer_angle: f32) -> Self {
        let outer_angle = finite_or_zero(outer_angle);
        Self {
            kind: LightKind::Spot {
                range: 0.0,
                inner_angle: outer_angle * 0.8,
                outer_angle,
            },
            color: [1.0; 3],
            intensity: finite_or_zero(intensity),
            cast_shadows: false,
        }
    }

    /// Turns shadows on or off (directional lights).
    pub fn with_shadows(mut self, cast: bool) -> Self {
        self.cast_shadows = cast;
        self
    }

    /// Replaces the linear color.
    pub fn with_color(mut self, color: [f32; 3]) -> Self {
        self.color = color;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_light_with_nan_intensity_is_finite() {
        let light = Light::point(f32::NAN);
        assert!(light.intensity.is_finite());
    }

    #[test]
    fn directional_light_with_infinite_intensity_is_finite() {
        let light = Light::directional(f32::INFINITY);
        assert!(light.intensity.is_finite());
    }

    #[test]
    fn spot_light_with_nan_angle_has_finite_cone() {
        let light = Light::spot(100.0, f32::NAN);
        assert!(matches!(light.kind, LightKind::Spot { .. }));
        if let LightKind::Spot {
            inner_angle,
            outer_angle,
            ..
        } = light.kind
        {
            assert!(inner_angle.is_finite() && outer_angle.is_finite());
        }
    }
}

//! Orbit controls (the Three.js `OrbitControls`): the camera circles a
//! target point. Dragging turns it, the wheel or a pinch moves it nearer or
//! farther, and a pan slides the target in the screen plane.
//!
//! Pure state, no events and no clock: [`Md3Scene3D`](crate::widget::Md3Scene3D)
//! feeds it, and tests drive it directly. There is no inertia, so the scene
//! stops the moment the hand does (zero work at rest).

use crate::camera::{Camera, Projection};
use crate::math::{Aabb, Vec3};
use std::f32::consts::FRAC_PI_2;

/// Highest and lowest elevation: just short of straight up and down, where
/// the "up" direction would flip.
const PITCH_LIMIT: f32 = FRAC_PI_2 - 0.01;

/// A camera orbiting [`target`](Self::target).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitControls {
    /// The point the camera looks at and circles.
    pub target: Vec3,
    /// Distance from the target.
    pub distance: f32,
    /// Angle around +Y, radians (0: the camera on +Z looking at -Z).
    pub yaw: f32,
    /// Elevation, radians (positive: looking from above).
    pub pitch: f32,
    /// Nearest allowed distance.
    pub min_distance: f32,
    /// Farthest allowed distance.
    pub max_distance: f32,
    /// Radians turned per logical pixel dragged.
    pub rotate_speed: f32,
}

impl Default for OrbitControls {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            distance: 5.0,
            yaw: 0.0,
            pitch: 0.3,
            min_distance: 0.1,
            max_distance: 1000.0,
            rotate_speed: 0.008,
        }
    }
}

impl OrbitControls {
    /// Controls that reproduce `camera`'s position around its target.
    /// A camera with a non-finite eye or target gives the default controls.
    pub fn from_camera(camera: &Camera) -> Self {
        if !(camera.eye.is_finite() && camera.target.is_finite()) {
            return Self::default();
        }
        let offset = camera.eye - camera.target;
        let distance = offset.length().max(1e-3);
        let pitch = (offset.y / distance).clamp(-1.0, 1.0).asin();
        let yaw = offset.x.atan2(offset.z);
        Self {
            target: camera.target,
            distance,
            yaw,
            pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
            ..Self::default()
        }
    }

    /// The camera position.
    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * sy, sp, cp * cy) * self.distance
    }

    /// `base` (its projection) placed by these controls.
    pub fn camera(&self, base: &Camera) -> Camera {
        Camera {
            eye: self.eye(),
            target: self.target,
            up: Vec3::Y,
            projection: base.projection,
        }
    }

    /// Turns by a drag of `dx`, `dy` logical pixels: right turns the scene
    /// to the right, down looks from higher up.
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        self.yaw -= dx * self.rotate_speed;
        self.yaw = self.yaw.rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + dy * self.rotate_speed).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Moves nearer (`factor > 1`) or farther (`factor < 1`).
    pub fn zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance / factor).clamp(self.min_distance, self.max_distance);
        }
    }

    /// Slides the target with the hand: a drag of `dx`, `dy` logical pixels
    /// in a view `view_height` pixels tall moves what is under the pointer
    /// along with it (at the target's depth).
    pub fn pan(&mut self, dx: f32, dy: f32, view_height: f32, projection: &Projection) {
        if view_height <= 0.0 || !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        let world_height = match *projection {
            Projection::Perspective { fov_y, .. } => 2.0 * self.distance * (fov_y * 0.5).tan(),
            Projection::Orthographic { height, .. } => height,
        };
        let per_pixel = world_height / view_height;
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        self.target = self.target - right * (dx * per_pixel) + up * (dy * per_pixel);
    }

    /// Aims at the center of `bounds` and backs off until the whole box
    /// fits a perspective view of `fov_y` radians (the "frame all" button).
    /// A box with a NaN or infinite corner changes nothing.
    pub fn frame(&mut self, bounds: &Aabb, fov_y: f32) {
        if !(bounds.min.is_finite() && bounds.max.is_finite() && fov_y.is_finite()) {
            return;
        }
        let radius = (bounds.size().length() * 0.5).max(1e-3);
        self.target = bounds.center();
        let half = (fov_y * 0.5).clamp(0.05, 1.5);
        self.distance = (radius / half.sin() * 1.05).clamp(self.min_distance, self.max_distance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_camera_with_nan_eye_gives_finite_controls() {
        let cam = Camera {
            eye: Vec3::new(f32::NAN, 1.0, 5.0),
            ..Camera::default()
        };
        let orbit = OrbitControls::from_camera(&cam);
        assert!(orbit.yaw.is_finite() && orbit.pitch.is_finite() && orbit.distance.is_finite());
        assert!(orbit.eye().is_finite());
    }

    #[test]
    fn from_camera_with_infinite_target_keeps_orbit_state_finite() {
        let cam = Camera {
            target: Vec3::new(0.0, f32::INFINITY, 0.0),
            ..Camera::default()
        };
        let orbit = OrbitControls::from_camera(&cam);
        assert!(orbit.pitch.is_finite() && orbit.yaw.is_finite());
    }
}

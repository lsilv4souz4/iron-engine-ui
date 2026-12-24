//! Cameras: [`Camera`] with a perspective or orthographic [`Projection`].

use crate::math::{Mat4, Vec3};
use crate::ray::Ray;

/// How the camera maps the view to the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Projection {
    /// Things far away look smaller (the Three.js `PerspectiveCamera`).
    Perspective {
        /// Vertical field of view, radians.
        fov_y: f32,
        /// Near clip distance (> 0).
        near: f32,
        /// Far clip distance (> near).
        far: f32,
    },
    /// No foreshortening (the Three.js `OrthographicCamera`): CAD, maps,
    /// isometric views.
    Orthographic {
        /// Visible height in world units; the width follows the aspect.
        height: f32,
        /// Near clip distance.
        near: f32,
        /// Far clip distance.
        far: f32,
    },
}

impl Default for Projection {
    fn default() -> Self {
        Self::Perspective {
            fov_y: 45_f32.to_radians(),
            near: 0.05,
            far: 500.0,
        }
    }
}

/// A camera at `eye` looking at `target`, with `up` as the screen's up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Where the camera is.
    pub eye: Vec3,
    /// The point at the center of the view.
    pub target: Vec3,
    /// Up direction of the screen (usually +Y).
    pub up: Vec3,
    /// Perspective or orthographic.
    pub projection: Projection,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.0, 0.0, 5.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            projection: Projection::default(),
        }
    }
}

/// Eye used in place of a non-finite one (the default camera's eye).
const FALLBACK_EYE: Vec3 = Vec3::new(0.0, 0.0, 5.0);
/// Visible height used in place of a zero, negative or non-finite one.
const FALLBACK_HEIGHT: f32 = 1.0;
/// Clip planes used in place of an invalid pair (the default ones).
const FALLBACK_NEAR: f32 = 0.05;
const FALLBACK_FAR: f32 = 500.0;

/// `point` when every component is finite, otherwise `fallback`.
fn finite_point(point: Vec3, fallback: Vec3) -> Vec3 {
    if point.is_finite() {
        point
    } else {
        fallback
    }
}

/// `(near, far)` when they form a valid clip range (`near` above zero,
/// `far` beyond it, both finite); otherwise the default range.
fn clip_range(near: f32, far: f32) -> (f32, f32) {
    if near.is_finite() && far.is_finite() && near > 0.0 && far > near {
        (near, far)
    } else {
        (FALLBACK_NEAR, FALLBACK_FAR)
    }
}

impl Camera {
    /// A perspective camera with a vertical field of view in degrees.
    /// A non-finite `eye` or `target` is replaced by the default one, so the
    /// camera always compares equal to itself.
    pub fn perspective(eye: Vec3, target: Vec3, fov_y_degrees: f32) -> Self {
        let fov_y_degrees = if fov_y_degrees.is_finite() {
            fov_y_degrees
        } else {
            45.0
        };
        Self {
            eye: finite_point(eye, FALLBACK_EYE),
            target: finite_point(target, Vec3::ZERO),
            up: Vec3::Y,
            projection: Projection::Perspective {
                fov_y: fov_y_degrees.to_radians(),
                near: FALLBACK_NEAR,
                far: FALLBACK_FAR,
            },
        }
    }

    /// An orthographic camera showing `height` world units vertically.
    /// A non-finite `eye` or `target` is replaced by the default one.
    pub fn orthographic(eye: Vec3, target: Vec3, height: f32) -> Self {
        Self {
            eye: finite_point(eye, FALLBACK_EYE),
            target: finite_point(target, Vec3::ZERO),
            up: Vec3::Y,
            projection: Projection::Orthographic {
                height,
                near: FALLBACK_NEAR,
                far: FALLBACK_FAR,
            },
        }
    }

    /// World to view space. Falls back to the identity when `eye` equals
    /// `target`; when `up` is parallel to the view it picks another up.
    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye, self.target, self.up)
            .or_else(|| Mat4::look_at_rh(self.eye, self.target, Vec3::Z))
            .unwrap_or(Mat4::IDENTITY)
    }

    /// View to clip space for a viewport of `aspect` = width / height.
    /// A degenerate clip range or height (equal near and far, zero height)
    /// is replaced by the default one, so the matrix stays finite.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        match self.projection {
            Projection::Perspective { fov_y, near, far } => {
                let (near, far) = clip_range(near, far);
                Mat4::perspective_rh(fov_y, aspect, near, far)
            }
            Projection::Orthographic { height, near, far } => {
                let height = if height.is_finite() && height > 0.0 {
                    height
                } else {
                    FALLBACK_HEIGHT
                };
                let (near, far) = clip_range(near, far);
                let h = height * 0.5;
                let w = h * aspect;
                Mat4::orthographic_rh(-w, w, -h, h, near, far)
            }
        }
    }

    /// World to clip space.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view()
    }

    /// The ray under a point of the viewport, in normalized device
    /// coordinates (`x` and `y` from -1 to 1, +Y up). For pixels use
    /// [`ray_from_pixel`](Self::ray_from_pixel).
    pub fn ray_from_ndc(&self, x: f32, y: f32, aspect: f32) -> Option<Ray> {
        let inv = self.view_projection(aspect).inverse()?;
        let near = inv.transform_point3(Vec3::new(x, y, 0.0));
        let far = inv.transform_point3(Vec3::new(x, y, 1.0));
        // A perspective ray starts at the eye (as in Three.js), so hit
        // distances are distances from the camera.
        let origin = match self.projection {
            Projection::Perspective { .. } => self.eye,
            Projection::Orthographic { .. } => near,
        };
        Ray::new(origin, far - near)
    }

    /// The ray under pixel `(px, py)` (origin top left, +Y down) of a
    /// viewport `width` x `height` pixels: what a click hits.
    pub fn ray_from_pixel(&self, px: f32, py: f32, width: f32, height: f32) -> Option<Ray> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = px / width * 2.0 - 1.0;
        let y = 1.0 - py / height * 2.0;
        self.ray_from_ndc(x, y, width / height)
    }

    /// Distance from `eye` to `target`.
    pub fn distance(&self) -> f32 {
        self.eye.distance(self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_finite(m: &Mat4) -> bool {
        m.cols.iter().flatten().all(|c| c.is_finite())
    }

    #[test]
    // Comparing a value with itself is the point: a NaN field would make it unequal.
    #[allow(clippy::eq_op)]
    fn perspective_with_nan_eye_builds_a_camera_equal_to_itself() {
        let cam = Camera::perspective(Vec3::new(f32::NAN, 0.0, 5.0), Vec3::ZERO, 45.0);
        assert!(
            cam.eye.is_finite(),
            "NaN eye must be cleaned at construction"
        );
        assert_eq!(cam, cam, "a camera key must compare equal to itself");
    }

    #[test]
    // Comparing a value with itself is the point: a NaN field would make it unequal.
    #[allow(clippy::eq_op)]
    fn orthographic_with_infinite_target_builds_finite_camera() {
        let cam = Camera::orthographic(
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(f32::INFINITY, 0.0, 0.0),
            2.0,
        );
        assert!(cam.target.is_finite());
        assert_eq!(cam, cam);
    }

    #[test]
    fn perspective_with_equal_near_and_far_gives_finite_matrix() {
        let cam = Camera {
            projection: Projection::Perspective {
                fov_y: 0.8,
                near: 1.0,
                far: 1.0,
            },
            ..Camera::default()
        };
        assert!(all_finite(&cam.projection_matrix(1.5)));
        assert!(cam.ray_from_pixel(10.0, 10.0, 100.0, 100.0).is_some());
    }

    #[test]
    fn orthographic_with_zero_height_gives_finite_matrix() {
        let cam = Camera {
            projection: Projection::Orthographic {
                height: 0.0,
                near: 0.05,
                far: 500.0,
            },
            ..Camera::default()
        };
        assert!(all_finite(&cam.projection_matrix(1.0)));
    }
}

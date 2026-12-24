//! 3D math: [`Vec3`], [`Vec4`], [`Quat`] and the column-major [`Mat4`].
//!
//! Conventions (the same as glTF and WGSL):
//!
//! * right-handed, +Y up, the camera looks down -Z;
//! * matrices are column-major (`cols[c][r]`) and multiply column vectors
//!   (`m * v`), so `a * b` applies `b` first;
//! * clip space depth runs from 0 (near) to 1 (far), as in wgpu.

use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

/// A 3D vector (a point or a direction).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
    /// Z.
    pub z: f32,
}

impl Vec3 {
    /// All zeros.
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    /// All ones.
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
    /// +X.
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    /// +Y (up).
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    /// +Z (towards the default camera).
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    /// A vector from its components.
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// The same value in every component.
    pub const fn splat(v: f32) -> Self {
        Self::new(v, v, v)
    }

    /// Dot product.
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    /// Cross product (right-handed).
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    /// Length.
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// Squared length.
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// Unit vector in the same direction; zero stays zero.
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > f32::EPSILON {
            self / len
        } else {
            Self::ZERO
        }
    }

    /// Component-wise product.
    pub fn mul_elem(self, o: Self) -> Self {
        Self::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }

    /// Component-wise minimum.
    pub fn min(self, o: Self) -> Self {
        Self::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    /// Component-wise maximum.
    pub fn max(self, o: Self) -> Self {
        Self::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }

    /// Linear interpolation: `self` at `t = 0`, `o` at `t = 1`.
    pub fn lerp(self, o: Self, t: f32) -> Self {
        self + (o - self) * t
    }

    /// Distance between two points.
    pub fn distance(self, o: Self) -> f32 {
        (self - o).length()
    }

    /// `[x, y, z]`.
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    /// From `[x, y, z]`.
    pub const fn from_array(a: [f32; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }

    /// Extends with `w`.
    pub const fn extend(self, w: f32) -> Vec4 {
        Vec4::new(self.x, self.y, self.z, w)
    }

    /// `true` when every component is finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// `true` when each component is within `eps` of `o`'s.
    pub fn abs_diff_eq(self, o: Self, eps: f32) -> bool {
        (self.x - o.x).abs() <= eps && (self.y - o.y).abs() <= eps && (self.z - o.z).abs() <= eps
    }
}

impl Add for Vec3 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl SubAssign for Vec3 {
    fn sub_assign(&mut self, o: Self) {
        *self = *self - o;
    }
}
impl Mul<f32> for Vec3 {
    type Output = Self;
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}
impl Div<f32> for Vec3 {
    type Output = Self;
    fn div(self, s: f32) -> Self {
        Self::new(self.x / s, self.y / s, self.z / s)
    }
}
impl Neg for Vec3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

/// A 4D vector (homogeneous point, color or plane).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec4 {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
    /// Z.
    pub z: f32,
    /// W.
    pub w: f32,
}

impl Vec4 {
    /// A vector from its components.
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    /// Drops `w`.
    pub const fn truncate(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }

    /// `[x, y, z, w]`.
    pub const fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    /// Dot product.
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }
}

/// A rotation as a unit quaternion (`x, y, z` vector part, `w` scalar part,
/// the glTF order).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    /// X of the vector part.
    pub x: f32,
    /// Y of the vector part.
    pub y: f32,
    /// Z of the vector part.
    pub z: f32,
    /// Scalar part.
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    /// No rotation.
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    /// From raw components (normalize if they are not unit length).
    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    /// Rotation of `angle` radians around `axis` (right-hand rule).
    /// A zero or non-finite axis, or a non-finite angle, gives the identity.
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        if !(angle.is_finite() && axis.is_finite() && axis.length() > f32::EPSILON) {
            return Self::IDENTITY;
        }
        let axis = axis.normalize();
        let (s, c) = (angle * 0.5).sin_cos();
        Self::from_xyzw(axis.x * s, axis.y * s, axis.z * s, c)
    }

    /// Yaw around +Y, then pitch around +X, then roll around +Z
    /// (`Y * X * Z`), radians. The usual order for orbiting cameras.
    pub fn from_yaw_pitch_roll(yaw: f32, pitch: f32, roll: f32) -> Self {
        Self::from_axis_angle(Vec3::Y, yaw)
            * Self::from_axis_angle(Vec3::X, pitch)
            * Self::from_axis_angle(Vec3::Z, roll)
    }

    /// Unit length; a zero quaternion becomes the identity.
    pub fn normalize(self) -> Self {
        let len = self.dot(self).sqrt();
        if len > f32::EPSILON {
            Self::from_xyzw(self.x / len, self.y / len, self.z / len, self.w / len)
        } else {
            Self::IDENTITY
        }
    }

    /// Dot product of the four components.
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }

    /// The inverse of a unit quaternion.
    pub fn conjugate(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, self.w)
    }

    /// Rotates a vector.
    pub fn rotate(self, v: Vec3) -> Vec3 {
        let q = Vec3::new(self.x, self.y, self.z);
        let t = q.cross(v) * 2.0;
        v + t * self.w + q.cross(t)
    }

    /// Spherical interpolation along the shortest arc.
    pub fn slerp(self, o: Self, t: f32) -> Self {
        let mut cos = self.dot(o);
        let mut o = o;
        if cos < 0.0 {
            cos = -cos;
            o = Self::from_xyzw(-o.x, -o.y, -o.z, -o.w);
        }
        if cos > 0.9995 {
            return Self::from_xyzw(
                self.x + (o.x - self.x) * t,
                self.y + (o.y - self.y) * t,
                self.z + (o.z - self.z) * t,
                self.w + (o.w - self.w) * t,
            )
            .normalize();
        }
        let angle = cos.clamp(-1.0, 1.0).acos();
        let sin = angle.sin();
        let a = ((1.0 - t) * angle).sin() / sin;
        let b = (t * angle).sin() / sin;
        Self::from_xyzw(
            self.x * a + o.x * b,
            self.y * a + o.y * b,
            self.z * a + o.z * b,
            self.w * a + o.w * b,
        )
    }

    /// `[x, y, z, w]`.
    pub const fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }
}

impl Mul for Quat {
    type Output = Self;
    /// `a * b` rotates by `b` first, then by `a`.
    fn mul(self, o: Self) -> Self {
        Self::from_xyzw(
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        )
    }
}

/// A 4x4 matrix, column-major (`cols[c]` is column `c`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// The four columns.
    pub cols: [[f32; 4]; 4],
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    /// The identity.
    pub const IDENTITY: Self = Self {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// From four columns.
    pub const fn from_cols(cols: [[f32; 4]; 4]) -> Self {
        Self { cols }
    }

    /// From 16 floats in column-major order (the glTF `matrix` layout).
    pub const fn from_cols_array(a: [f32; 16]) -> Self {
        Self::from_cols([
            [a[0], a[1], a[2], a[3]],
            [a[4], a[5], a[6], a[7]],
            [a[8], a[9], a[10], a[11]],
            [a[12], a[13], a[14], a[15]],
        ])
    }

    /// The 16 floats in column-major order (ready for a GPU buffer).
    pub const fn to_cols_array(self) -> [f32; 16] {
        let c = self.cols;
        [
            c[0][0], c[0][1], c[0][2], c[0][3], c[1][0], c[1][1], c[1][2], c[1][3], c[2][0],
            c[2][1], c[2][2], c[2][3], c[3][0], c[3][1], c[3][2], c[3][3],
        ]
    }

    /// Element at row `r`, column `c` (`None` out of range).
    pub fn get(&self, r: usize, c: usize) -> Option<f32> {
        self.cols.get(c).and_then(|col| col.get(r)).copied()
    }

    /// A translation.
    pub const fn from_translation(t: Vec3) -> Self {
        Self::from_cols([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [t.x, t.y, t.z, 1.0],
        ])
    }

    /// A non-uniform scale.
    pub const fn from_scale(s: Vec3) -> Self {
        Self::from_cols([
            [s.x, 0.0, 0.0, 0.0],
            [0.0, s.y, 0.0, 0.0],
            [0.0, 0.0, s.z, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// A rotation.
    pub fn from_quat(q: Quat) -> Self {
        let q = q.normalize();
        let (x2, y2, z2) = (q.x + q.x, q.y + q.y, q.z + q.z);
        let (xx, xy, xz) = (q.x * x2, q.x * y2, q.x * z2);
        let (yy, yz, zz) = (q.y * y2, q.y * z2, q.z * z2);
        let (wx, wy, wz) = (q.w * x2, q.w * y2, q.w * z2);
        Self::from_cols([
            [1.0 - (yy + zz), xy + wz, xz - wy, 0.0],
            [xy - wz, 1.0 - (xx + zz), yz + wx, 0.0],
            [xz + wy, yz - wx, 1.0 - (xx + yy), 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// Translation * rotation * scale (the glTF node order).
    pub fn from_trs(t: Vec3, r: Quat, s: Vec3) -> Self {
        let m = Self::from_quat(r);
        let c = m.cols;
        Self::from_cols([
            [c[0][0] * s.x, c[0][1] * s.x, c[0][2] * s.x, 0.0],
            [c[1][0] * s.y, c[1][1] * s.y, c[1][2] * s.y, 0.0],
            [c[2][0] * s.z, c[2][1] * s.z, c[2][2] * s.z, 0.0],
            [t.x, t.y, t.z, 1.0],
        ])
    }

    /// Right-handed view matrix: the camera at `eye` looking at `target`.
    /// `None` when `eye == target` or `up` is parallel to the view.
    pub fn look_at_rh(eye: Vec3, target: Vec3, up: Vec3) -> Option<Self> {
        let f = (target - eye).normalize();
        let s = f.cross(up).normalize();
        if f == Vec3::ZERO || s == Vec3::ZERO {
            return None;
        }
        let u = s.cross(f);
        Some(Self::from_cols([
            [s.x, u.x, -f.x, 0.0],
            [s.y, u.y, -f.y, 0.0],
            [s.z, u.z, -f.z, 0.0],
            [-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0],
        ]))
    }

    /// Right-handed perspective, depth 0 (near) to 1 (far).
    pub fn perspective_rh(fov_y: f32, aspect: f32, near: f32, far: f32) -> Self {
        let f = 1.0 / (fov_y * 0.5).tan();
        let range = near - far;
        Self::from_cols([
            [f / aspect, 0.0, 0.0, 0.0],
            [0.0, f, 0.0, 0.0],
            [0.0, 0.0, far / range, -1.0],
            [0.0, 0.0, near * far / range, 0.0],
        ])
    }

    /// Right-handed orthographic box, depth 0 (near) to 1 (far).
    pub fn orthographic_rh(
        left: f32,
        right: f32,
        bottom: f32,
        top: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let rl = 1.0 / (right - left);
        let tb = 1.0 / (top - bottom);
        let range = 1.0 / (near - far);
        Self::from_cols([
            [2.0 * rl, 0.0, 0.0, 0.0],
            [0.0, 2.0 * tb, 0.0, 0.0],
            [0.0, 0.0, range, 0.0],
            [
                -(left + right) * rl,
                -(top + bottom) * tb,
                near * range,
                1.0,
            ],
        ])
    }

    /// Row `r` as a vector.
    fn row(&self, r: usize) -> Vec4 {
        let c = &self.cols;
        let at = |col: &[f32; 4]| col.get(r).copied().unwrap_or(0.0);
        Vec4::new(at(&c[0]), at(&c[1]), at(&c[2]), at(&c[3]))
    }

    /// `self * v`.
    pub fn mul_vec4(&self, v: Vec4) -> Vec4 {
        let c = &self.cols;
        Vec4::new(
            c[0][0] * v.x + c[1][0] * v.y + c[2][0] * v.z + c[3][0] * v.w,
            c[0][1] * v.x + c[1][1] * v.y + c[2][1] * v.z + c[3][1] * v.w,
            c[0][2] * v.x + c[1][2] * v.y + c[2][2] * v.z + c[3][2] * v.w,
            c[0][3] * v.x + c[1][3] * v.y + c[2][3] * v.z + c[3][3] * v.w,
        )
    }

    /// Transforms a point (`w = 1`, with the perspective divide).
    pub fn transform_point3(&self, p: Vec3) -> Vec3 {
        let v = self.mul_vec4(p.extend(1.0));
        if v.w.abs() > f32::EPSILON && v.w != 1.0 {
            v.truncate() / v.w
        } else {
            v.truncate()
        }
    }

    /// Transforms a direction (`w = 0`: no translation).
    pub fn transform_vector3(&self, d: Vec3) -> Vec3 {
        self.mul_vec4(d.extend(0.0)).truncate()
    }

    /// The translation column.
    pub fn translation(&self) -> Vec3 {
        let c = self.cols[3];
        Vec3::new(c[0], c[1], c[2])
    }

    /// Rows become columns.
    pub fn transpose(&self) -> Self {
        Self::from_cols([
            self.row(0).to_array(),
            self.row(1).to_array(),
            self.row(2).to_array(),
            self.row(3).to_array(),
        ])
    }

    /// The 2x2 sub-determinants shared by [`determinant`](Self::determinant)
    /// and [`inverse`](Self::inverse), named `aRC` = row `R`, column `C`.
    fn minors(&self) -> ([f32; 16], [f32; 6], [f32; 6]) {
        let m = |r: usize, c: usize| self.get(r, c).unwrap_or(0.0);
        let a = [
            m(0, 0),
            m(0, 1),
            m(0, 2),
            m(0, 3),
            m(1, 0),
            m(1, 1),
            m(1, 2),
            m(1, 3),
            m(2, 0),
            m(2, 1),
            m(2, 2),
            m(2, 3),
            m(3, 0),
            m(3, 1),
            m(3, 2),
            m(3, 3),
        ];
        let [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = a;
        let s = [
            a00 * a11 - a10 * a01,
            a00 * a12 - a10 * a02,
            a00 * a13 - a10 * a03,
            a01 * a12 - a11 * a02,
            a01 * a13 - a11 * a03,
            a02 * a13 - a12 * a03,
        ];
        let c = [
            a20 * a31 - a30 * a21,
            a20 * a32 - a30 * a22,
            a20 * a33 - a30 * a23,
            a21 * a32 - a31 * a22,
            a21 * a33 - a31 * a23,
            a22 * a33 - a32 * a23,
        ];
        (a, s, c)
    }

    /// Determinant.
    pub fn determinant(&self) -> f32 {
        let (_, [s0, s1, s2, s3, s4, s5], [c0, c1, c2, c3, c4, c5]) = self.minors();
        s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0
    }

    /// The inverse; `None` for a singular matrix.
    pub fn inverse(&self) -> Option<Self> {
        let (a, [s0, s1, s2, s3, s4, s5], [c0, c1, c2, c3, c4, c5]) = self.minors();
        let [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = a;
        let det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
        if det.abs() < f32::MIN_POSITIVE || !det.is_finite() {
            return None;
        }
        let k = 1.0 / det;
        // `iRC` = row `R`, column `C` of the inverse.
        let i00 = (a11 * c5 - a12 * c4 + a13 * c3) * k;
        let i01 = (-a01 * c5 + a02 * c4 - a03 * c3) * k;
        let i02 = (a31 * s5 - a32 * s4 + a33 * s3) * k;
        let i03 = (-a21 * s5 + a22 * s4 - a23 * s3) * k;
        let i10 = (-a10 * c5 + a12 * c2 - a13 * c1) * k;
        let i11 = (a00 * c5 - a02 * c2 + a03 * c1) * k;
        let i12 = (-a30 * s5 + a32 * s2 - a33 * s1) * k;
        let i13 = (a20 * s5 - a22 * s2 + a23 * s1) * k;
        let i20 = (a10 * c4 - a11 * c2 + a13 * c0) * k;
        let i21 = (-a00 * c4 + a01 * c2 - a03 * c0) * k;
        let i22 = (a30 * s4 - a31 * s2 + a33 * s0) * k;
        let i23 = (-a20 * s4 + a21 * s2 - a23 * s0) * k;
        let i30 = (-a10 * c3 + a11 * c1 - a12 * c0) * k;
        let i31 = (a00 * c3 - a01 * c1 + a02 * c0) * k;
        let i32 = (-a30 * s3 + a31 * s1 - a32 * s0) * k;
        let i33 = (a20 * s3 - a21 * s1 + a22 * s0) * k;
        Some(Self::from_cols([
            [i00, i10, i20, i30],
            [i01, i11, i21, i31],
            [i02, i12, i22, i32],
            [i03, i13, i23, i33],
        ]))
    }

    /// Splits an affine matrix without shear into translation, rotation
    /// and scale (a negative determinant flips the X scale).
    pub fn to_trs(&self) -> (Vec3, Quat, Vec3) {
        let [c0, c1, c2, _] = self.cols;
        let col = |c: [f32; 4]| Vec3::new(c[0], c[1], c[2]);
        let mut sx = col(c0).length();
        let sy = col(c1).length();
        let sz = col(c2).length();
        if self.determinant() < 0.0 {
            sx = -sx;
        }
        let safe = |v: f32| if v.abs() > f32::EPSILON { v } else { 1.0 };
        let (x, y, z) = (col(c0) / safe(sx), col(c1) / safe(sy), col(c2) / safe(sz));
        // Rotation matrix (columns x, y, z) to quaternion.
        let (m00, m11, m22) = (x.x, y.y, z.z);
        let trace = m00 + m11 + m22;
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Quat::from_xyzw((y.z - z.y) / s, (z.x - x.z) / s, (x.y - y.x) / s, 0.25 * s)
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
            Quat::from_xyzw(0.25 * s, (y.x + x.y) / s, (z.x + x.z) / s, (y.z - z.y) / s)
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
            Quat::from_xyzw((y.x + x.y) / s, 0.25 * s, (z.y + y.z) / s, (z.x - x.z) / s)
        } else {
            let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
            Quat::from_xyzw((z.x + x.z) / s, (z.y + y.z) / s, 0.25 * s, (x.y - y.x) / s)
        };
        (self.translation(), q.normalize(), Vec3::new(sx, sy, sz))
    }

    /// `true` when each element is within `eps` of `o`'s.
    pub fn abs_diff_eq(&self, o: &Self, eps: f32) -> bool {
        self.to_cols_array()
            .iter()
            .zip(o.to_cols_array().iter())
            .all(|(a, b)| (a - b).abs() <= eps)
    }
}

impl Mul for Mat4 {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self::from_cols([
            self.mul_vec4(Vec4::new(
                o.cols[0][0],
                o.cols[0][1],
                o.cols[0][2],
                o.cols[0][3],
            ))
            .to_array(),
            self.mul_vec4(Vec4::new(
                o.cols[1][0],
                o.cols[1][1],
                o.cols[1][2],
                o.cols[1][3],
            ))
            .to_array(),
            self.mul_vec4(Vec4::new(
                o.cols[2][0],
                o.cols[2][1],
                o.cols[2][2],
                o.cols[2][3],
            ))
            .to_array(),
            self.mul_vec4(Vec4::new(
                o.cols[3][0],
                o.cols[3][1],
                o.cols[3][2],
                o.cols[3][3],
            ))
            .to_array(),
        ])
    }
}

impl MulAssign for Mat4 {
    fn mul_assign(&mut self, o: Self) {
        *self = *self * o;
    }
}

/// An axis-aligned box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    /// Smallest corner.
    pub min: Vec3,
    /// Largest corner.
    pub max: Vec3,
}

impl Aabb {
    /// A box from two corners (in any order).
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// A box centered at `center` with half sizes `half`.
    pub fn from_center_half(center: Vec3, half: Vec3) -> Self {
        Self::new(center - half, center + half)
    }

    /// The smallest box holding all `points`; `None` when empty.
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        Some(it.fold(Self::new(first, first), |b, p| b.include(p)))
    }

    /// Grows to include `p`.
    pub fn include(self, p: Vec3) -> Self {
        Self {
            min: self.min.min(p),
            max: self.max.max(p),
        }
    }

    /// The smallest box holding both.
    pub fn union(self, o: Self) -> Self {
        Self {
            min: self.min.min(o.min),
            max: self.max.max(o.max),
        }
    }

    /// The center.
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Full size per axis.
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// The eight corners.
    pub fn corners(&self) -> [Vec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            Vec3::new(a.x, a.y, a.z),
            Vec3::new(b.x, a.y, a.z),
            Vec3::new(a.x, b.y, a.z),
            Vec3::new(b.x, b.y, a.z),
            Vec3::new(a.x, a.y, b.z),
            Vec3::new(b.x, a.y, b.z),
            Vec3::new(a.x, b.y, b.z),
            Vec3::new(b.x, b.y, b.z),
        ]
    }

    /// The box holding this one after `m` (still axis-aligned).
    pub fn transformed(&self, m: &Mat4) -> Self {
        let corners = self.corners();
        let mut out = Self::new(
            m.transform_point3(corners[0]),
            m.transform_point3(corners[0]),
        );
        for c in corners {
            out = out.include(m.transform_point3(c));
        }
        out
    }
}

#[cfg(test)]
mod r61_t12_tests {
    use super::*;

    #[test]
    fn quat_from_zero_axis_is_identity() {
        let q = Quat::from_axis_angle(Vec3::ZERO, 1.0);
        assert_eq!(
            q,
            Quat::IDENTITY,
            "a rotation around no axis is no rotation"
        );
    }

    #[test]
    fn quat_from_nan_angle_is_identity() {
        let q = Quat::from_axis_angle(Vec3::Y, f32::NAN);
        assert_eq!(q, Quat::IDENTITY);
    }
}

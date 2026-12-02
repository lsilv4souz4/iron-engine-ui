//! CAM16 Color Appearance Model

use crate::color::srgb::Argb;
use crate::color::viewing_conditions::ViewingConditions;

#[derive(Debug, Clone, Copy, PartialEq)]
/// CAM16 color appearance: hue, chroma, lightness J, brightness Q, colorfulness M and saturation S.
pub struct Cam16 {
    /// Hue in degrees (0..360).
    pub hue: f64,
    /// Chroma (C).
    pub chroma: f64,
    /// Lightness (J).
    pub j: f64,
    /// Brightness (Q).
    pub q: f64,
    /// Colorfulness (M).
    pub m: f64,
    /// Saturation (S).
    pub s: f64,
}

impl Cam16 {
    /// Creates the CAM16 of an ARGB color under the default viewing conditions.
    pub fn from_argb(argb: Argb) -> Self {
        Self::from_argb_in_viewing_conditions(argb, &ViewingConditions::standard())
    }

    /// Creates the CAM16 of an ARGB color under the given viewing conditions.
    pub fn from_argb_in_viewing_conditions(argb: Argb, vc: &ViewingConditions) -> Self {
        let xyz = argb.to_xyz();
        Self::from_xyz_in_viewing_conditions(xyz[0], xyz[1], xyz[2], vc)
    }

    /// Creates the CAM16 from XYZ (0..100 scale) under the given conditions.
    pub fn from_xyz_in_viewing_conditions(x: f64, y: f64, z: f64, vc: &ViewingConditions) -> Self {
        // XYZ to CAM16 RGB (the exact inverse of the matrix used in to_argb)
        let r_c = 0.401288 * x + 0.650173 * y - 0.051461 * z;
        let g_c = -0.250268 * x + 1.204414 * y + 0.045854 * z;
        let b_c = -0.002079 * x + 0.048952 * y + 0.953127 * z;

        // Chromatic adaptation
        let r_d = vc.rgb_d[0] * r_c;
        let g_d = vc.rgb_d[1] * g_c;
        let b_d = vc.rgb_d[2] * b_c;

        // Nonlinear response
        let r_af = ((vc.fl * r_d.abs()) / 100.0).powf(0.42);
        let g_af = ((vc.fl * g_d.abs()) / 100.0).powf(0.42);
        let b_af = ((vc.fl * b_d.abs()) / 100.0).powf(0.42);

        let r_a = r_d.signum() * 400.0 * r_af / (r_af + 27.13);
        let g_a = g_d.signum() * 400.0 * g_af / (g_af + 27.13);
        let b_a = b_d.signum() * 400.0 * b_af / (b_af + 27.13);

        // Opponent components
        let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
        let b = (r_a + g_a - 2.0 * b_a) / 9.0;
        let u = (20.0 * r_a + 20.0 * g_a + 21.0 * b_a) / 20.0;
        let p2 = (40.0 * r_a + 20.0 * g_a + b_a) / 20.0;

        let atan_degrees = b.atan2(a).to_degrees();
        let hue = atan_degrees.rem_euclid(360.0);

        let hue_radians = hue.to_radians();
        let ac = p2 * vc.nbb;
        let j = 100.0 * (ac / vc.aw).powf(vc.c * vc.z);
        let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;

        let e_t = 0.25 * ((hue_radians + 2.0).cos() + 3.8);
        let p1 = (50000.0 / 13.0) * e_t * vc.nc * vc.ncb;
        let t = p1 * a.hypot(b) / (u + 0.305);
        let alpha = t.powf(0.9) * vc.chroma_factor;
        let c = alpha * (j / 100.0).sqrt();
        let m = c * vc.fl_root;
        let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();

        Self {
            hue,
            chroma: c,
            j,
            q,
            m,
            s,
        }
    }

    /// Builds a CAM16 from J (lightness), C (chroma) and h (hue) under the default conditions.
    pub fn from_jch(j: f64, chroma: f64, hue: f64) -> Self {
        let vc = ViewingConditions::standard();
        let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;
        let m = chroma * vc.fl_root;
        let alpha = chroma / (j / 100.0).sqrt().max(1e-12);
        let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();
        Self {
            hue: hue.rem_euclid(360.0),
            chroma,
            j,
            q,
            m,
            s,
        }
    }

    /// CAM16-UCS perceptual distance (ΔE).
    pub fn distance(&self, other: &Self) -> f64 {
        let (j1, a1, b1) = self.ucs();
        let (j2, a2, b2) = other.ucs();
        let d = ((j1 - j2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt();
        1.41 * d.powf(0.63)
    }

    fn ucs(&self) -> (f64, f64, f64) {
        let jstar = (1.0 + 100.0 * 0.007) * self.j / (1.0 + 0.007 * self.j);
        let mstar = (1.0 / 0.0228) * (1.0 + 0.0228 * self.m).ln();
        let h = self.hue.to_radians();
        (jstar, mstar * h.cos(), mstar * h.sin())
    }

    /// Converts to ARGB under the default viewing conditions.
    pub fn to_argb(self) -> Argb {
        self.to_argb_in_viewing_conditions(&ViewingConditions::standard())
    }

    /// Converts to ARGB under the given viewing conditions.
    pub fn to_argb_in_viewing_conditions(self, vc: &ViewingConditions) -> Argb {
        let [x, y, z] = self.to_xyz_in_viewing_conditions(vc);
        Argb::from_xyz(x, y, z)
    }

    /// Converts to XYZ (0..100 scale) without gamut clamping.
    pub fn to_xyz_in_viewing_conditions(self, vc: &ViewingConditions) -> [f64; 3] {
        let alpha = if self.chroma == 0.0 || self.j == 0.0 {
            0.0
        } else {
            self.chroma / (self.j / 100.0).sqrt()
        };

        let t = (alpha / vc.chroma_factor).powf(1.0 / 0.9);
        let h_rad = self.hue.to_radians();

        let e_t = 0.25 * ((h_rad + 2.0).cos() + 3.8);
        let a_c = vc.aw * (self.j / 100.0).powf(1.0 / (vc.c * vc.z));
        let p_1 = 50000.0 / 13.0 * vc.nc * vc.ncb * e_t;
        let p_2 = a_c / vc.nbb;

        let h_sin = h_rad.sin();
        let h_cos = h_rad.cos();

        let gamma = 23.0 * (p_2 + 0.305) * t / (23.0 * p_1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
        let a = gamma * h_cos;
        let b = gamma * h_sin;

        let r_a = (460.0 * p_2 + 451.0 * a + 288.0 * b) / 1403.0;
        let g_a = (460.0 * p_2 - 891.0 * a - 261.0 * b) / 1403.0;
        let b_a = (460.0 * p_2 - 220.0 * a - 6300.0 * b) / 1403.0;

        let inv = |c_a: f64| -> f64 {
            let base = (27.13 * c_a.abs() / (400.0 - c_a.abs()).max(1e-9)).powf(1.0 / 0.42);
            c_a.signum() * (100.0 / vc.fl) * base
        };

        let r_f = inv(r_a) / vc.rgb_d[0];
        let g_f = inv(g_a) / vc.rgb_d[1];
        let b_f = inv(b_a) / vc.rgb_d[2];

        // Inverse: CAM16 RGB -> XYZ
        let x = 1.86206786 * r_f - 1.01125463 * g_f + 0.14918677 * b_f;
        let y = 0.38752654 * r_f + 0.62144744 * g_f - 0.00897398 * b_f;
        let z = -0.01584150 * r_f - 0.03412294 * g_f + 1.04996444 * b_f;
        [x, y, z]
    }
}

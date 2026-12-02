//! Default viewing conditions for the CAM16 model (CIECAM02/CAM16)

#[derive(Debug, Clone, Copy, PartialEq)]
/// Viewing conditions of the CAM16 model, with the derived constants.
pub struct ViewingConditions {
    /// Background luminance index (n).
    pub n: f64,
    /// Reference white brightness (Aw).
    pub aw: f64,
    /// Background induction factor (Nbb).
    pub nbb: f64,
    /// Background chromatic induction factor (Ncb).
    pub ncb: f64,
    /// Surround impact exponent (c).
    pub c: f64,
    /// Chromatic induction factor (Nc).
    pub nc: f64,
    /// Chromatic adaptation factors (D) for RGB.
    pub rgb_d: [f64; 3],
    /// Adaptation luminance factor (FL).
    pub fl: f64,
    /// Fourth root of FL.
    pub fl_root: f64,
    /// Nonlinearity exponent (z).
    pub z: f64,
    /// `(1.64 - 0.29^n)^0.73`, the factor between chroma and the `t` term of
    /// CAM16. It depends on the background alone, so it is computed here
    /// once instead of with two `powf` in every conversion.
    pub chroma_factor: f64,
}

impl ViewingConditions {
    /// Default Material Design viewing conditions (sRGB D65, adaptation luminance 40 cd/m², 50% background).
    /// sRGB/D65 viewing conditions with a mid-gray background. Computed once
    /// per process: every CAM16 conversion uses it (COR-04).
    pub fn standard() -> Self {
        static STANDARD: std::sync::OnceLock<ViewingConditions> = std::sync::OnceLock::new();
        *STANDARD.get_or_init(|| {
            Self::create(
                &[95.047, 100.0, 108.883], // D65
                (200.0 / std::f64::consts::PI * Self::y_from_lstar(50.0)) / 100.0,
                50.0,
                2.0,
                false,
            )
        })
    }

    fn y_from_lstar(lstar: f64) -> f64 {
        if lstar > 8.0 {
            let cube = (lstar + 16.0) / 116.0;
            cube * cube * cube * 100.0
        } else {
            // COR-03: linear segment Y = L* / kappa, kappa = 24389 / 27. The old
            // expression divided by epsilon as well (~113x too large).
            lstar * (27.0 / 24389.0) * 100.0
        }
    }

    /// Creates the conditions from the white point, adaptation luminance, background, surround and illuminant.
    pub fn create(
        white_point: &[f64; 3],
        adapting_luminance: f64,
        background_lstar: f64,
        surround: f64,
        discounting_illuminant: bool,
    ) -> Self {
        let background_lstar = background_lstar.max(0.1);
        let xyz = white_point;
        // XYZ -> CAM16 RGB matrix (the one of Cam16::from_xyz_in_viewing_conditions)
        let r_w = 0.401288 * xyz[0] + 0.650173 * xyz[1] - 0.051461 * xyz[2];
        let g_w = -0.250268 * xyz[0] + 1.204414 * xyz[1] + 0.045854 * xyz[2];
        let b_w = -0.002079 * xyz[0] + 0.048952 * xyz[1] + 0.953127 * xyz[2];

        let f = 0.8 + surround / 10.0;
        let c = if f >= 0.9 {
            lerp(0.59, 0.69, (f - 0.9) * 10.0)
        } else {
            lerp(0.525, 0.59, (f - 0.8) * 10.0)
        };

        let d = if discounting_illuminant {
            1.0
        } else {
            f * (1.0 - (1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp())
        }
        .clamp(0.0, 1.0);

        let nc = f;
        let rgb_d = [
            d * (100.0 / r_w) + 1.0 - d,
            d * (100.0 / g_w) + 1.0 - d,
            d * (100.0 / b_w) + 1.0 - d,
        ];

        let k = 1.0 / (5.0 * adapting_luminance + 1.0);
        let k4 = k * k * k * k;
        let k4_f = 1.0 - k4;
        let fl = k4 * adapting_luminance + 0.1 * k4_f * k4_f * (5.0 * adapting_luminance).cbrt();

        let n = Self::y_from_lstar(background_lstar) / white_point[1];
        let z = 1.48 + n.sqrt();
        let nbb = 0.725 / n.powf(0.2);
        let ncb = nbb;

        let rgb_a_factors = [
            ((fl * rgb_d[0] * r_w) / 100.0).powf(0.42),
            ((fl * rgb_d[1] * g_w) / 100.0).powf(0.42),
            ((fl * rgb_d[2] * b_w) / 100.0).powf(0.42),
        ];

        let rgb_a = [
            400.0 * rgb_a_factors[0] / (rgb_a_factors[0] + 27.13),
            400.0 * rgb_a_factors[1] / (rgb_a_factors[1] + 27.13),
            400.0 * rgb_a_factors[2] / (rgb_a_factors[2] + 27.13),
        ];

        let aw = (2.0 * rgb_a[0] + rgb_a[1] + 0.05 * rgb_a[2]) * nbb;

        Self {
            n,
            aw,
            nbb,
            ncb,
            c,
            nc,
            rgb_d,
            fl,
            fl_root: fl.powf(0.25),
            z,
            chroma_factor: (1.64 - 0.29_f64.powf(n)).powf(0.73),
        }
    }
}

#[inline]
fn lerp(start: f64, stop: f64, amount: f64) -> f64 {
    (1.0 - amount) * start + amount * stop
}

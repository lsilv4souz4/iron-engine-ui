//! YUV → RGB color matrices (BT.601 and BT.709, limited or full range).

/// The video's color matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Matrix {
    /// SD (ITU-R BT.601).
    Bt601,
    /// HD (ITU-R BT.709).
    Bt709,
}

impl Matrix {
    /// MediaCodec's `color-standard` (1 = BT.709, 2 and 4 = BT.601); without
    /// it, video of 720 lines or more is BT.709.
    pub fn pick(standard: Option<i32>, height: u32) -> Self {
        match standard {
            Some(1) => Self::Bt709,
            Some(2 | 4) => Self::Bt601,
            _ if height >= 720 => Self::Bt709,
            _ => Self::Bt601,
        }
    }

    /// Luma weights (`Kr`, `Kb`).
    fn weights(self) -> (f32, f32) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
        }
    }
}

/// The `[r, g, b]` rows of the conversion: each channel is
/// `dot(row, [y, u, v, 1])`, with `y`, `u`, `v` in 0..1 as they come out of a
/// `Unorm` texture.
pub fn coefficients(matrix: Matrix, full_range: bool) -> [[f32; 4]; 3] {
    let (kr, kb) = matrix.weights();
    let kg = 1.0 - kr - kb;
    let (y_scale, y_offset, c_scale) = if full_range {
        (1.0, 0.0, 1.0)
    } else {
        (255.0 / 219.0, -16.0 / 219.0, 255.0 / 224.0)
    };
    let center = 128.0 / 255.0;
    let v_r = 2.0 * (1.0 - kr) * c_scale;
    let u_b = 2.0 * (1.0 - kb) * c_scale;
    let u_g = -2.0 * kb * (1.0 - kb) / kg * c_scale;
    let v_g = -2.0 * kr * (1.0 - kr) / kg * c_scale;
    [
        [y_scale, 0.0, v_r, y_offset - v_r * center],
        [y_scale, u_g, v_g, y_offset - (u_g + v_g) * center],
        [y_scale, u_b, 0.0, y_offset - u_b * center],
    ]
}

/// The same conversion on the CPU, for one pixel: the tests' reference and a
/// fallback for those without a GPU.
pub fn yuv_to_rgb(y: u8, u: u8, v: u8, matrix: Matrix, full_range: bool) -> [u8; 3] {
    let input = [
        f32::from(y) / 255.0,
        f32::from(u) / 255.0,
        f32::from(v) / 255.0,
        1.0,
    ];
    coefficients(matrix, full_range).map(|row| {
        let value: f32 = row.iter().zip(input).map(|(a, b)| a * b).sum();
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limited_range_black_white_and_grey() {
        for matrix in [Matrix::Bt601, Matrix::Bt709] {
            assert_eq!(yuv_to_rgb(16, 128, 128, matrix, false), [0, 0, 0]);
            assert_eq!(yuv_to_rgb(235, 128, 128, matrix, false), [255, 255, 255]);
            assert_eq!(yuv_to_rgb(255, 128, 128, matrix, true), [255, 255, 255]);
            let [r, g, b] = yuv_to_rgb(126, 128, 128, matrix, false);
            assert!(r == g && g == b && (127..=129).contains(&r));
        }
    }

    #[test]
    fn primaries_come_out_saturated() {
        // Vermelho puro em BT.601 de faixa limitada: Y 81, U 90, V 240.
        let [r, g, b] = yuv_to_rgb(81, 90, 240, Matrix::Bt601, false);
        assert!(r >= 253 && g <= 2 && b <= 2, "{r} {g} {b}");
        // Azul puro em BT.709 de faixa limitada: Y 32, U 240, V 118.
        let [r, g, b] = yuv_to_rgb(32, 240, 118, Matrix::Bt709, false);
        assert!(r <= 2 && g <= 3 && b >= 253, "{r} {g} {b}");
    }

    #[test]
    fn matrix_follows_the_decoder_or_the_height() {
        assert_eq!(Matrix::pick(Some(1), 480), Matrix::Bt709);
        assert_eq!(Matrix::pick(Some(4), 1080), Matrix::Bt601);
        assert_eq!(Matrix::pick(None, 1080), Matrix::Bt709);
        assert_eq!(Matrix::pick(None, 480), Matrix::Bt601);
    }
}

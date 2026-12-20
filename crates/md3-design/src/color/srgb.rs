//! sRGB, Hex and CIELAB L* conversions

/// Represents an ARGB color packed into a u32 integer (0xAARRGGBB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Argb(pub u32);

impl Argb {
    /// Transparent (alpha 0).
    pub const TRANSPARENT: Self = Self(0x00000000);
    /// Opaque black.
    pub const BLACK: Self = Self(0xFF000000);
    /// Opaque white.
    pub const WHITE: Self = Self(0xFFFFFFFF);

    #[inline]
    /// Creates from the integer 0xAARRGGBB.
    pub const fn from_u32(val: u32) -> Self {
        Self(val)
    }

    #[inline]
    /// Creates an opaque color from the RGB components.
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(0xFF000000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    #[inline]
    /// Creates a color from the ARGB components.
    pub const fn from_argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    #[inline]
    /// Returns the color with the alpha channel replaced.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self(((a as u32) << 24) | (self.0 & 0x00FFFFFF))
    }

    #[inline]
    /// Alpha channel (0..255).
    pub const fn a(self) -> u8 {
        ((self.0 >> 24) & 0xFF) as u8
    }

    #[inline]
    /// Red channel (0..255).
    pub const fn r(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    #[inline]
    /// Green channel (0..255).
    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    #[inline]
    /// Blue channel (0..255).
    pub const fn b(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    /// Hexadecimal representation `#RRGGBB`.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r(), self.g(), self.b())
    }

    /// Hexadecimal representation `#AARRGGBB`.
    pub fn to_hex_with_alpha(self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            self.a(),
            self.r(),
            self.g(),
            self.b()
        )
    }

    /// Parses hexadecimal of 3, 6 or 8 digits, with or without `#`; returns None if invalid.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let clean = hex.trim().trim_start_matches('#');
        // Byte slicing below is only valid for ASCII hexadecimal input.
        // Only hexadecimal digits; from_str_radix would accept "+".
        if !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match clean.len() {
            6 => {
                let v = u32::from_str_radix(clean, 16).ok()?;
                Some(Self(0xFF000000 | v))
            }
            8 => {
                let v = u32::from_str_radix(clean, 16).ok()?;
                Some(Self(v))
            }
            3 => {
                let r = u8::from_str_radix(&clean[0..1], 16).ok()?;
                let g = u8::from_str_radix(&clean[1..2], 16).ok()?;
                let b = u8::from_str_radix(&clean[2..3], 16).ok()?;
                Some(Self::from_rgb(r * 17, g * 17, b * 17))
            }
            _ => None,
        }
    }

    /// Converts a linear component to delinearized sRGB (gamma).
    pub fn delinearized(rgb_comp: f64) -> f64 {
        if rgb_comp <= 0.0031308 {
            rgb_comp * 12.92 * 255.0
        } else {
            (1.055 * rgb_comp.powf(1.0 / 2.4) - 0.055) * 255.0
        }
    }

    /// Converts an sRGB component (0..255) to linearized sRGB.
    ///
    /// Read from a table of the 256 possible answers, built once
    /// from the sRGB transfer formula, so each value is the same
    /// bit for bit and no call pays a `powf`: every widget that paints
    /// converts its colours through here.
    #[inline]
    pub fn linearized(rgb_comp: u8) -> f64 {
        linear_tables()
            .wide
            .get(usize::from(rgb_comp))
            .copied()
            .unwrap_or_default()
    }

    /// Converts ARGB to CIE 1931 XYZ tristimulus coordinates.
    pub fn to_xyz(self) -> [f64; 3] {
        let r = Self::linearized(self.r());
        let g = Self::linearized(self.g());
        let b = Self::linearized(self.b());

        let x = 0.41233895 * r + 0.35762064 * g + 0.18051042 * b;
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let z = 0.01932141 * r + 0.11916382 * g + 0.95034478 * b;

        [x * 100.0, y * 100.0, z * 100.0]
    }

    /// Converts XYZ coordinates to ARGB (clamp 0..255).
    pub fn from_xyz(x: f64, y: f64, z: f64) -> Self {
        let x = x / 100.0;
        let y = y / 100.0;
        let z = z / 100.0;

        let r_lin = 3.2413774792388685 * x - 1.5376652402851851 * y - 0.49885366846268053 * z;
        let g_lin = -0.9691452513005321 * x + 1.8758853451067872 * y + 0.0415559265582928 * z;
        let b_lin = 0.05562093689691305 * x - 0.20395524564742123 * y + 1.0569715142428786 * z;

        let r = Self::delinearized(r_lin).round().clamp(0.0, 255.0) as u8;
        let g = Self::delinearized(g_lin).round().clamp(0.0, 255.0) as u8;
        let b = Self::delinearized(b_lin).round().clamp(0.0, 255.0) as u8;

        Self::from_rgb(r, g, b)
    }

    /// Returns the relative luminance Y in XYZ space (0..100).
    pub fn y_from_lstar(lstar: f64) -> f64 {
        if lstar > 8.0 {
            let cube = (lstar + 16.0) / 116.0;
            cube * cube * cube * 100.0
        } else {
            lstar * (27.0 / 24389.0) * 100.0
        }
    }

    /// Returns the perceptual lightness L* (Tone 0..100) of CIELAB from luminance Y.
    pub fn lstar_from_y(y: f64) -> f64 {
        let y = y / 100.0;
        let e = 216.0 / 24389.0;
        let k = 24389.0 / 27.0;
        if y > e {
            116.0 * y.cbrt() - 16.0
        } else {
            k * y
        }
    }

    /// Returns the perceptual Tone L* (0..100) of this color.
    pub fn tone(self) -> f64 {
        let xyz = self.to_xyz();
        Self::lstar_from_y(xyz[1])
    }

    /// Converts to an sRGB-normalized RGBA array (0.0..=1.0).
    #[inline]
    pub fn to_f32_rgba(self) -> [f32; 4] {
        [
            self.r() as f32 / 255.0,
            self.g() as f32 / 255.0,
            self.b() as f32 / 255.0,
            self.a() as f32 / 255.0,
        ]
    }

    /// The color of a linear RGBA array: the inverse of
    /// [`to_linear_f32_rgba`](Self::to_linear_f32_rgba).
    pub fn from_linear_f32_rgba([r, g, b, a]: [f32; 4]) -> Self {
        let component = |v: f32| {
            let v = Self::delinearized(f64::from(v.clamp(0.0, 1.0)) * 100.0);
            v.round().clamp(0.0, 255.0) as u8
        };
        let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self::from_rgb(component(r), component(g), component(b)).with_alpha(alpha)
    }

    /// Converts to a linearized RGBA array (0.0..=1.0) for wgpu rendering pipelines.
    #[inline]
    pub fn to_linear_f32_rgba(self) -> [f32; 4] {
        let narrow = &linear_tables().narrow;
        let linear = |component: u8| {
            narrow
                .get(usize::from(component))
                .copied()
                .unwrap_or_default()
        };
        [
            linear(self.r()),
            linear(self.g()),
            linear(self.b()),
            self.a() as f32 / 255.0,
        ]
    }
}

/// The sRGB transfer function for one component (0..255), by the formula.
fn linearized_formula(rgb_comp: u8) -> f64 {
    let normalized = f64::from(rgb_comp) / 255.0;
    if normalized <= 0.04045 {
        normalized / 12.92
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4)
    }
}

/// The 256 answers of [`linearized_formula`], as `f64` for the colour science
/// and as `f32` for the renderer.
struct LinearTables {
    wide: [f64; 256],
    narrow: [f32; 256],
}

fn linear_tables() -> &'static LinearTables {
    static TABLES: std::sync::OnceLock<LinearTables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables = LinearTables {
            wide: [0.0; 256],
            narrow: [0.0; 256],
        };
        for (component, (wide, narrow)) in
            (0..=u8::MAX).zip(tables.wide.iter_mut().zip(tables.narrow.iter_mut()))
        {
            *wide = linearized_formula(component);
            *narrow = *wide as f32;
        }
        tables
    })
}

#[cfg(test)]
mod linear_table_tests {
    use super::*;

    /// The table is the formula, for every component, bit for bit.
    #[test]
    fn the_table_is_the_formula_bit_for_bit() {
        for component in 0..=u8::MAX {
            let formula = linearized_formula(component);
            assert_eq!(Argb::linearized(component).to_bits(), formula.to_bits());
            let colour = Argb::from_argb(component, component, 255 - component, component / 2);
            let linear = colour.to_linear_f32_rgba();
            assert_eq!(linear[0].to_bits(), (formula as f32).to_bits());
            assert_eq!(
                linear[1].to_bits(),
                (linearized_formula(255 - component) as f32).to_bits()
            );
            assert_eq!(
                linear[2].to_bits(),
                (linearized_formula(component / 2) as f32).to_bits()
            );
            assert_eq!(linear[3], f32::from(component) / 255.0);
        }
    }
}

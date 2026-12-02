//! Materials: [`Material`] is the glTF metallic-roughness model (the
//! Three.js `MeshStandardMaterial`).

use crate::texture::TextureRef;

/// A color in **linear** light, straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearRgba {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Opacity.
    pub a: f32,
}

impl LinearRgba {
    /// White, opaque.
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);
    /// Black, opaque.
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    /// From linear components.
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// From 8-bit sRGB (the usual `#rrggbb` color), opaque.
    pub fn from_srgb8(r: u8, g: u8, b: u8) -> Self {
        Self::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), 1.0)
    }

    /// From a `0xRRGGBB` sRGB value, opaque.
    pub fn hex(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self::from_srgb8(r, g, b)
    }

    /// Replaces the opacity.
    pub const fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }

    /// `[r, g, b, a]`.
    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// One 8-bit sRGB channel to linear light.
pub fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// How the surface's alpha is used (glTF `alphaMode`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum AlphaMode {
    /// Alpha is ignored: the surface is solid.
    #[default]
    Opaque,
    /// Pixels with alpha below the cutoff are not drawn; the rest is solid.
    Mask {
        /// Threshold (glTF default 0.5).
        cutoff: f32,
    },
    /// See-through: drawn after the solid objects, back to front.
    Blend,
}

/// A surface: color, metalness, roughness and emitted light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// Base color (albedo for dielectrics, reflectance for metals).
    pub base_color: LinearRgba,
    /// 0 = dielectric (plastic, wood), 1 = metal.
    pub metallic: f32,
    /// 0 = mirror-smooth, 1 = fully rough.
    pub roughness: f32,
    /// Light the surface emits itself (linear RGB, not affected by lights).
    pub emissive: [f32; 3],
    /// How alpha is used.
    pub alpha_mode: AlphaMode,
    /// Draw both faces (no back-face culling).
    pub double_sided: bool,
    /// Multiplies `base_color` (sRGB image).
    pub base_color_texture: Option<TextureRef>,
    /// Roughness in green and metalness in blue, multiplying the factors
    /// (linear image).
    pub metallic_roughness_texture: Option<TextureRef>,
    /// Tangent-space normal map (linear image).
    pub normal_texture: Option<TextureRef>,
    /// Strength of the normal map's tilt (1 = as authored).
    pub normal_scale: f32,
    /// Ambient occlusion in red (linear image): dims the ambient light.
    pub occlusion_texture: Option<TextureRef>,
    /// How much the occlusion texture dims (0 to 1).
    pub occlusion_strength: f32,
    /// Multiplies `emissive` (sRGB image).
    pub emissive_texture: Option<TextureRef>,
}

impl Default for Material {
    /// Light gray plastic, the glTF default material.
    fn default() -> Self {
        Self {
            base_color: LinearRgba::WHITE,
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive_texture: None,
        }
    }
}

impl Material {
    /// A dielectric of `color` with roughness 0.5.
    pub fn color(color: LinearRgba) -> Self {
        Self {
            base_color: color,
            ..Self::default()
        }
    }

    /// A metal of `color` with `roughness`.
    pub fn metal(color: LinearRgba, roughness: f32) -> Self {
        Self {
            base_color: color,
            metallic: 1.0,
            roughness,
            ..Self::default()
        }
    }

    /// Replaces the roughness.
    pub fn with_roughness(mut self, roughness: f32) -> Self {
        self.roughness = roughness;
        self
    }

    /// Replaces the metalness.
    pub fn with_metallic(mut self, metallic: f32) -> Self {
        self.metallic = metallic;
        self
    }

    /// Replaces the emitted light.
    pub fn with_emissive(mut self, emissive: [f32; 3]) -> Self {
        self.emissive = emissive;
        self
    }

    /// Replaces the alpha mode.
    pub fn with_alpha_mode(mut self, alpha_mode: AlphaMode) -> Self {
        self.alpha_mode = alpha_mode;
        self
    }

    /// Multiplies the base color by an sRGB image.
    pub fn with_base_color_texture(mut self, texture: TextureRef) -> Self {
        self.base_color_texture = Some(texture);
        self
    }

    /// Adds a tangent-space normal map.
    pub fn with_normal_texture(mut self, texture: TextureRef) -> Self {
        self.normal_texture = Some(texture);
        self
    }

    /// Draws both faces.
    pub fn with_double_sided(mut self, double_sided: bool) -> Self {
        self.double_sided = double_sided;
        self
    }
}

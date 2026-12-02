//! Images and how materials sample them (the glTF `image`, `sampler` and
//! `textureInfo`; the Three.js `Texture`).
//!
//! An [`Image`] is straight (not premultiplied) RGBA8 pixels kept by the
//! [`Scene`](crate::Scene). Whether it holds colors (sRGB) or data (linear)
//! depends on where a material uses it, as in glTF: the base color and
//! emissive textures are sRGB, the metal-roughness, normal and occlusion
//! textures are linear. The renderer builds its mipmaps once.

use std::sync::Arc;

/// Names an [`Image`] added with [`Scene::add_image`](crate::Scene::add_image).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImageId(pub(crate) u32);

impl ImageId {
    /// Index in the scene's image list.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// Straight RGBA8 pixels, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

/// Why an image was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureImageError {
    /// Zero, or over 8192 per side.
    InvalidSize,
    /// `pixels.len() != width * height * 4`.
    WrongLength,
}

impl std::fmt::Display for TextureImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidSize => "image size must be 1 to 8192 per side",
            Self::WrongLength => "image byte length is not width * height * 4",
        })
    }
}

impl std::error::Error for TextureImageError {}

impl Image {
    /// An image from straight RGBA8 pixels (checked).
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, TextureImageError> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(TextureImageError::InvalidSize);
        }
        if pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(TextureImageError::WrongLength);
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
        })
    }

    /// A one-pixel image.
    pub fn solid(rgba: [u8; 4]) -> Self {
        Self {
            width: 1,
            height: 1,
            pixels: Arc::new(rgba.to_vec()),
        }
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// What happens outside the 0..1 texture coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Wrap {
    /// The image tiles (the glTF default).
    #[default]
    Repeat,
    /// The edge pixels stretch.
    ClampToEdge,
    /// The image tiles, mirrored every other time.
    MirroredRepeat,
}

/// How texels are blended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Filter {
    /// Smooth (bilinear, trilinear between mipmaps).
    #[default]
    Linear,
    /// Blocky (pixel art).
    Nearest,
}

/// How a texture is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Sampler {
    /// Horizontal wrap.
    pub wrap_u: Wrap,
    /// Vertical wrap.
    pub wrap_v: Wrap,
    /// Filter when the texture is enlarged.
    pub mag: Filter,
    /// Filter when the texture is reduced (with mipmaps).
    pub min: Filter,
}

/// An image as a material uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureRef {
    /// The image.
    pub image: ImageId,
    /// How it is sampled.
    pub sampler: Sampler,
    /// Which texture coordinates: 0 the vertices' `uv`, 1 the mesh's
    /// second set ([`Mesh::uv1`](crate::Mesh::uv1), the glTF
    /// `TEXCOORD_1`; `uv` when the mesh has none). Other values read set 0.
    pub tex_coord: u32,
}

impl TextureRef {
    /// `image` with the default sampler (repeat, linear).
    pub fn new(image: ImageId) -> Self {
        Self {
            image,
            sampler: Sampler::default(),
            tex_coord: 0,
        }
    }

    /// Replaces the sampler.
    pub fn with_sampler(mut self, sampler: Sampler) -> Self {
        self.sampler = sampler;
        self
    }

    /// Reads texture coordinate set `set` (0 or 1, see
    /// [`tex_coord`](Self::tex_coord)).
    pub fn with_tex_coord(mut self, set: u32) -> Self {
        self.tex_coord = set;
        self
    }
}

fn srgb_to_linear_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = crate::material::srgb_to_linear(i as u8);
        }
        t
    })
}

fn linear_to_srgb8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// The mipmap chain below `image` (each level half the size, down to 1x1),
/// averaged in linear light when `srgb` (so reduced textures do not darken).
pub(crate) fn mip_chain(image: &Image, srgb: bool) -> Vec<(u32, u32, Vec<u8>)> {
    let table = srgb_to_linear_table();
    let mut levels = Vec::new();
    let (mut w, mut h) = (image.width, image.height);
    let mut prev: Vec<u8> = image.pixels.as_ref().clone();
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0f32; 4];
                let mut n = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    let at = ((sy * w + sx) * 4) as usize;
                    let Some(px) = prev
                        .get(at..at + 4)
                        .and_then(|p| <[u8; 4]>::try_from(p).ok())
                    else {
                        continue;
                    };
                    for (sum, &v) in acc.iter_mut().zip(px.iter()).take(3) {
                        *sum += if srgb {
                            table.get(usize::from(v)).copied().unwrap_or(0.0)
                        } else {
                            f32::from(v) / 255.0
                        };
                    }
                    acc[3] += f32::from(px[3]) / 255.0;
                    n += 1.0;
                }
                let at = ((y * nw + x) * 4) as usize;
                if let Some(out) = next.get_mut(at..at + 4) {
                    for (o, sum) in out.iter_mut().zip(acc.iter()).take(3) {
                        let v = sum / n;
                        *o = if srgb {
                            linear_to_srgb8(v)
                        } else {
                            (v * 255.0).round() as u8
                        };
                    }
                    if let Some(alpha) = out.get_mut(3) {
                        *alpha = (acc[3] / n * 255.0).round() as u8;
                    }
                }
            }
        }
        levels.push((nw, nh, next.clone()));
        prev = next;
        w = nw;
        h = nh;
    }
    levels
}

//! GPU side of materials: one bind group per material (a uniform with the
//! factors, five textures and five samplers), the uploaded images with
//! their mipmaps, and the samplers. Everything is cached and kept while
//! some node of the scene uses it (hidden nodes included).

use crate::material::{AlphaMode, Material};
use crate::scene::{MaterialId, Scene};
use crate::texture::{mip_chain, Filter, Image, ImageId, Sampler, TextureRef, Wrap};
use bytemuck::{Pod, Zeroable};
use std::collections::{HashMap, HashSet};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    base_color: [f32; 4],
    /// rgb emissive, w = 1 when a normal map is bound.
    emissive: [f32; 4],
    /// metallic, roughness, alpha cutoff (0 = none), normal scale.
    params: [f32; 4],
    /// x occlusion strength, y = 1 for an opaque surface (the shader then
    /// ignores the base color texture's alpha too), z = bit i set when
    /// texture slot i reads the second texture coordinates.
    params2: [f32; 4],
}

/// Bit i set when texture slot i (base color, metal-roughness, normal,
/// occlusion, emissive) reads texture coordinate set 1.
fn uv1_mask(m: &Material) -> u32 {
    [
        m.base_color_texture,
        m.metallic_roughness_texture,
        m.normal_texture,
        m.occlusion_texture,
        m.emissive_texture,
    ]
    .iter()
    .enumerate()
    .filter(|(_, t)| t.is_some_and(|t| t.tex_coord == 1))
    .fold(0, |mask, (i, _)| mask | (1 << i))
}

impl MaterialUniform {
    fn new(m: &Material) -> Self {
        let mut base = m.base_color.to_array();
        let opaque = m.alpha_mode == AlphaMode::Opaque;
        let cutoff = match m.alpha_mode {
            AlphaMode::Opaque => {
                base[3] = 1.0;
                0.0
            }
            // A cutoff of exactly 0 keeps everything: nudge it above 0 so
            // the shader still treats the surface as masked (solid).
            AlphaMode::Mask { cutoff } => cutoff.max(1e-6),
            AlphaMode::Blend => 0.0,
        };
        Self {
            base_color: base,
            emissive: [
                m.emissive[0],
                m.emissive[1],
                m.emissive[2],
                if m.normal_texture.is_some() { 1.0 } else { 0.0 },
            ],
            params: [m.metallic, m.roughness, cutoff, m.normal_scale],
            params2: [
                m.occlusion_strength.clamp(0.0, 1.0),
                if opaque { 1.0 } else { 0.0 },
                uv1_mask(m) as f32,
                0.0,
            ],
        }
    }
}

#[derive(Debug)]
struct GpuImage {
    view: wgpu::TextureView,
    used: bool,
}

#[derive(Debug)]
struct GpuMaterial {
    value: Material,
    _uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    used: bool,
}

/// `None` is the default material (nodes without one).
pub(crate) type MaterialKey = (u64, Option<MaterialId>);

/// The cache.
#[derive(Debug)]
pub(crate) struct MaterialCache {
    pub(crate) layout: wgpu::BindGroupLayout,
    images: HashMap<(u64, ImageId, bool), GpuImage>,
    samplers: HashMap<Sampler, wgpu::Sampler>,
    white_srgb: wgpu::TextureView,
    white_linear: wgpu::TextureView,
    flat_normal: wgpu::TextureView,
    /// The 1x1 defaults, written on the first frame (`new` has no queue).
    pending_defaults: Vec<(wgpu::Texture, [u8; 4])>,
    materials: HashMap<MaterialKey, GpuMaterial>,
    /// Images uploaded during the current frame.
    pub(crate) uploads: u32,
    /// Texture slots of this frame's draws whose image is missing.
    pub(crate) missing_images: u32,
}

const SLOTS: u32 = 5;

fn upload_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &Image,
    srgb: bool,
) -> Option<wgpu::TextureView> {
    let mut mips = mip_chain(image, srgb);
    // Past the device's limit, the first mipmap level that fits becomes
    // the top one (halving keeps the aspect ratio, filtered in linear
    // light): a smaller texture instead of a failed upload.
    let max = device.limits().max_texture_dimension_2d.max(1);
    let fits = |w: u32, h: u32| w <= max && h <= max;
    let (width, height, top) = if fits(image.width(), image.height()) {
        (image.width(), image.height(), None)
    } else {
        let skip = mips.iter().position(|(w, h, _)| fits(*w, *h))?;
        let mut rest = mips.split_off(skip).into_iter();
        let (w, h, px) = rest.next()?;
        mips = rest.collect();
        (w, h, Some(px))
    };
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene3d image"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: u32::try_from(mips.len() + 1).unwrap_or(1),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write = |level: u32, w: u32, h: u32, px: &[u8]| {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    };
    write(0, width, height, top.as_deref().unwrap_or(image.pixels()));
    for (i, (w, h, px)) in mips.iter().enumerate() {
        write(u32::try_from(i + 1).unwrap_or(1), *w, *h, px);
    }
    Some(texture.create_view(&Default::default()))
}

fn address(w: Wrap) -> wgpu::AddressMode {
    match w {
        Wrap::Repeat => wgpu::AddressMode::Repeat,
        Wrap::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        Wrap::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    }
}

fn filter(f: Filter) -> wgpu::FilterMode {
    match f {
        Filter::Linear => wgpu::FilterMode::Linear,
        Filter::Nearest => wgpu::FilterMode::Nearest,
    }
}

fn solid_texture(device: &wgpu::Device, srgb: bool) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene3d default image"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

impl MaterialCache {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for i in 0..SLOTS {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 1 + i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 1 + SLOTS + i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d material"),
            entries: &entries,
        });
        let white_srgb = solid_texture(device, true);
        let white_linear = solid_texture(device, false);
        let flat_normal = solid_texture(device, false);
        Self {
            layout,
            images: HashMap::new(),
            samplers: HashMap::new(),
            white_srgb: white_srgb.create_view(&Default::default()),
            white_linear: white_linear.create_view(&Default::default()),
            flat_normal: flat_normal.create_view(&Default::default()),
            pending_defaults: vec![
                (white_srgb, [255; 4]),
                (white_linear, [255; 4]),
                (flat_normal, [128, 128, 255, 255]),
            ],
            materials: HashMap::new(),
            uploads: 0,
            missing_images: 0,
        }
    }

    /// Marks everything unused before a frame.
    pub(crate) fn begin(&mut self, queue: &wgpu::Queue) {
        for (texture, rgba) in self.pending_defaults.drain(..) {
            queue.write_texture(
                texture.as_image_copy(),
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.uploads = 0;
        self.missing_images = 0;
        for m in self.materials.values_mut() {
            m.used = false;
        }
        for i in self.images.values_mut() {
            i.used = false;
        }
    }

    /// Drops what the frame did not use, except the materials in `keep`
    /// (those of hidden nodes still in scene `uid`) and their images.
    pub(crate) fn end(&mut self, uid: u64, keep: &HashSet<Option<MaterialId>>) {
        self.materials
            .retain(|(scene, id), m| m.used || (*scene == uid && keep.contains(id)));
        for ((scene, _), m) in &self.materials {
            if m.used {
                continue;
            }
            let v = &m.value;
            for (t, srgb) in [
                (v.base_color_texture, true),
                (v.metallic_roughness_texture, false),
                (v.normal_texture, false),
                (v.occlusion_texture, false),
                (v.emissive_texture, true),
            ] {
                if let Some(g) = t.and_then(|t| self.images.get_mut(&(*scene, t.image, srgb))) {
                    g.used = true;
                }
            }
        }
        self.images.retain(|_, i| i.used);
    }

    fn sampler(&mut self, device: &wgpu::Device, s: Sampler) -> wgpu::Sampler {
        self.samplers
            .entry(s)
            .or_insert_with(|| {
                device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("scene3d sampler"),
                    address_mode_u: address(s.wrap_u),
                    address_mode_v: address(s.wrap_v),
                    mag_filter: filter(s.mag),
                    min_filter: filter(s.min),
                    mipmap_filter: match s.min {
                        Filter::Linear => wgpu::MipmapFilterMode::Linear,
                        Filter::Nearest => wgpu::MipmapFilterMode::Nearest,
                    },
                    anisotropy_clamp: 1,
                    ..Default::default()
                })
            })
            .clone()
    }

    fn image_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        texture: Option<TextureRef>,
        srgb: bool,
    ) -> Option<wgpu::TextureView> {
        let t = texture?;
        let key = (scene.uid(), t.image, srgb);
        if let Some(g) = self.images.get_mut(&key) {
            g.used = true;
            return Some(g.view.clone());
        }
        let image = scene.image(t.image)?;
        let view = upload_image(device, queue, image, srgb)?;
        self.uploads += 1;
        self.images.insert(
            key,
            GpuImage {
                view: view.clone(),
                used: true,
            },
        );
        Some(view)
    }

    /// The bind group of a material, built or rebuilt when it changed.
    pub(crate) fn group(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        id: Option<MaterialId>,
    ) -> wgpu::BindGroup {
        let value = cache_value(
            id.and_then(|m| scene.material(m))
                .copied()
                .unwrap_or_default(),
        );
        let key = (scene.uid(), id);
        // Keep the images of an unchanged material alive too.
        let textures = [
            (value.base_color_texture, true),
            (value.metallic_roughness_texture, false),
            (value.normal_texture, false),
            (value.occlusion_texture, false),
            (value.emissive_texture, true),
        ];
        // A texture whose image the scene does not have (an id of another
        // scene, say) shows the neutral default; count it so it is not silent.
        for (t, _) in textures {
            if t.is_some_and(|t| scene.image(t.image).is_none()) {
                self.missing_images += 1;
            }
        }
        if let Some(m) = self.materials.get(&key) {
            if m.value == value {
                let group = m.group.clone();
                for (t, srgb) in textures {
                    if let Some(t) = t {
                        if let Some(g) = self.images.get_mut(&(scene.uid(), t.image, srgb)) {
                            g.used = true;
                        }
                    }
                }
                if let Some(m) = self.materials.get_mut(&key) {
                    m.used = true;
                }
                return group;
            }
        }
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d material"),
            size: std::mem::size_of::<MaterialUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &uniform,
            0,
            bytemuck::bytes_of(&MaterialUniform::new(&value)),
        );
        let defaults = [
            self.white_srgb.clone(),
            self.white_linear.clone(),
            self.flat_normal.clone(),
            self.white_linear.clone(),
            self.white_srgb.clone(),
        ];
        let mut views = Vec::with_capacity(SLOTS as usize);
        let mut samplers = Vec::with_capacity(SLOTS as usize);
        for ((t, srgb), fallback) in textures.into_iter().zip(defaults) {
            views.push(
                self.image_view(device, queue, scene, t, srgb)
                    .unwrap_or(fallback),
            );
            samplers.push(self.sampler(device, t.map(|t| t.sampler).unwrap_or_default()));
        }
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        for (i, v) in views.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + i as u32,
                resource: wgpu::BindingResource::TextureView(v),
            });
        }
        for (i, s) in samplers.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + SLOTS + i as u32,
                resource: wgpu::BindingResource::Sampler(s),
            });
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d material"),
            layout: &self.layout,
            entries: &entries,
        });
        self.materials.insert(
            key,
            GpuMaterial {
                value,
                _uniform: uniform,
                group: group.clone(),
                used: true,
            },
        );
        group
    }

    /// Images kept on the GPU.
    pub(crate) fn image_count(&self) -> usize {
        self.images.len()
    }
}

/// The value a cache entry is compared with and uploaded from. A NaN or
/// infinite field is replaced by the default one: NaN is never equal to
/// itself, so a key holding it would miss on every frame.
fn cache_value(value: Material) -> Material {
    let default = Material::default();
    let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
    let alpha_mode = match value.alpha_mode {
        AlphaMode::Mask { cutoff } => AlphaMode::Mask {
            cutoff: finite(cutoff, 0.5),
        },
        other => other,
    };
    let color = value.base_color;
    Material {
        base_color: crate::material::LinearRgba::new(
            finite(color.r, 1.0),
            finite(color.g, 1.0),
            finite(color.b, 1.0),
            finite(color.a, 1.0),
        ),
        metallic: finite(value.metallic, default.metallic),
        roughness: finite(value.roughness, default.roughness),
        emissive: value.emissive.map(|c| finite(c, 0.0)),
        alpha_mode,
        normal_scale: finite(value.normal_scale, default.normal_scale),
        occlusion_strength: finite(value.occlusion_strength, default.occlusion_strength),
        ..value
    }
}

#[cfg(test)]
mod r61_t12_tests {
    use super::*;

    #[test]
    fn material_with_nan_roughness_compares_equal_to_itself() {
        let m = Material {
            roughness: f32::NAN,
            ..Material::default()
        };
        let a = cache_value(m);
        assert_eq!(a, cache_value(m), "a cache key must match itself");
        assert!(
            a.roughness.is_finite(),
            "NaN roughness must not reach the shader"
        );
    }

    #[test]
    fn material_with_nan_alpha_cutoff_compares_equal_to_itself() {
        let m = Material {
            alpha_mode: AlphaMode::Mask { cutoff: f32::NAN },
            ..Material::default()
        };
        assert_eq!(cache_value(m), cache_value(m));
    }
}

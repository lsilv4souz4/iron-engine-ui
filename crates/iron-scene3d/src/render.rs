//! GPU drawing (wgpu 30): [`SceneRenderer`] draws a [`Scene`] into a
//! [`RenderTarget`], a texture the UI shows with zero copies.
//!
//! One forward pass with PBR (the glTF metallic-roughness model), up to
//! [`MAX_LIGHTS`] lights, a depth buffer and optional 4x MSAA. Solid
//! surfaces go first, then see-through ones from back to front. The output
//! is linear light, premultiplied alpha, stored in an sRGB texture: what
//! the UI compositor samples.
//!
//! Materials sample up to five textures (base color, metal-roughness,
//! normal, occlusion, emissive), each with its own sampler and mipmaps.
//!
//! The renderer uploads each mesh and image once (a mesh again only when
//! [`Scene::set_mesh`] replaces it); per frame it writes only the small
//! draw and light arrays, and a material's uniform when it changed. [`SceneRenderer::render_if_changed`]
//! does nothing when the scene, the camera and the target are the same as
//! last time: zero work at rest.

use crate::camera::{Camera, Projection};
use crate::fxaa::Fxaa;
use crate::gpu_material::MaterialCache;
use crate::light::LightKind;
use crate::material::AlphaMode;
use crate::math::{Aabb, Mat4, Vec3};
use crate::mesh::{SkinVertex, Vertex};
use crate::scene::{MaterialId, MeshId, NodeId, Scene};
use crate::shadow::{light_view_proj, ShadowMap};
use bytemuck::{Pod, Zeroable};
use iron_engine_core::scene::{TextureError, TextureHandle};
use iron_gpu_wgpu::WgpuTextureExt;
use std::collections::{HashMap, HashSet};

/// Lights beyond this count are ignored (the first ones in scene order
/// are kept).
pub const MAX_LIGHTS: usize = 16;

/// Format of [`RenderTarget`]'s color texture: sRGB, premultiplied alpha.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// How the light values become screen colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ToneMapping {
    /// Values above 1 are clipped.
    None,
    /// Khronos PBR Neutral: keeps base colors true and rolls off highlights
    /// (the Three.js `NeutralToneMapping`).
    #[default]
    Neutral,
}

/// Per-frame drawing options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderSettings {
    /// Background, linear and premultiplied (default: transparent, so the
    /// UI surface shows through).
    pub clear: [f32; 4],
    /// Multiplies every light value before tone mapping.
    pub exposure: f32,
    /// Highlight handling.
    pub tone_mapping: ToneMapping,
    /// A node drawn tinted, with its subtree (hover or selection).
    pub highlight: Option<NodeId>,
    /// Linear light added to the highlighted node's surfaces.
    pub highlight_color: [f32; 3],
    /// Smooths edges with FXAA after drawing (cheap anti-aliasing for
    /// targets without MSAA; off by default).
    pub fxaa: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            clear: [0.0; 4],
            exposure: 1.0,
            tone_mapping: ToneMapping::Neutral,
            highlight: None,
            highlight_color: [0.08, 0.16, 0.45],
            fxaa: false,
        }
    }
}

/// What one frame drew.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderStats {
    /// Draw calls.
    pub draws: u32,
    /// Triangles submitted.
    pub triangles: u64,
    /// Lights used.
    pub lights: u32,
    /// Meshes uploaded this frame (0 at steady state).
    pub uploads: u32,
    /// Draws in the shadow pass (0 without a shadow-casting light).
    pub shadow_casters: u32,
    /// Copies of meshes drawn (instances count one each).
    pub instances: u32,
    /// Visible lights left out because the frame holds at most
    /// [`MAX_LIGHTS`].
    pub lights_dropped: u32,
    /// Texture slots (per draw) whose image the scene does not have, or
    /// could not be uploaded: they show the neutral default instead.
    pub missing_images: u32,
}

/// Why [`SceneRenderer::render`] drew nothing. No frame is remembered as
/// done after an error, so the next call tries again.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SceneRenderError {
    /// The target and the renderer use different sample counts.
    SampleCountMismatch {
        /// The target's sample count.
        target: u32,
        /// The renderer's sample count.
        renderer: u32,
    },
    /// A mesh buffer is larger than the device allows.
    MeshTooLarge {
        /// The mesh.
        mesh: MeshId,
        /// Size of its largest buffer, bytes.
        bytes: u64,
        /// The device's `max_buffer_size`.
        limit: u64,
    },
    /// A count does not fit in 32 bits (what the GPU indexes with).
    TooManyItems(&'static str),
}

impl std::fmt::Display for SceneRenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SampleCountMismatch { target, renderer } => write!(
                f,
                "the target has {target} samples but the renderer was made for {renderer}"
            ),
            Self::MeshTooLarge { mesh, bytes, limit } => write!(
                f,
                "mesh {mesh:?} needs a {bytes}-byte buffer; the device allows {limit}"
            ),
            Self::TooManyItems(what) => write!(f, "too many {what} for one frame"),
        }
    }
}

impl std::error::Error for SceneRenderError {}

/// The textures a scene is drawn into: color (shown by the UI), depth and,
/// with MSAA, a multisampled color that resolves into the color texture.
#[derive(Debug)]
pub struct RenderTarget {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    depth_view: wgpu::TextureView,
    size: [u32; 2],
    sample_count: u32,
    handle: Option<TextureHandle>,
}

impl RenderTarget {
    /// Textures of `width` x `height` pixels with `sample_count` 1 or 4
    /// (other values become 1). A size past the device's
    /// `max_texture_dimension_2d` (and 8192) is scaled down to fit,
    /// keeping its aspect ratio; [`size`](Self::size) tells the result.
    pub fn new(device: &wgpu::Device, width: u32, height: u32, sample_count: u32) -> Self {
        let size = fit_size(
            [width, height],
            device.limits().max_texture_dimension_2d.min(8192),
        );
        let sample_count = if sample_count == 4 { 4 } else { 1 };
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let texture = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture(
            "scene3d color",
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let msaa_view = (sample_count > 1).then(|| {
            texture(
                "scene3d msaa",
                COLOR_FORMAT,
                sample_count,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default())
        });
        let depth = texture(
            "scene3d depth",
            DEPTH_FORMAT,
            sample_count,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        Self {
            color_view: color.create_view(&Default::default()),
            color,
            msaa_view,
            depth_view: depth.create_view(&Default::default()),
            size,
            sample_count,
            handle: None,
        }
    }

    /// Size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// 1 or 4.
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// The color texture (for readback in tests and tools).
    pub fn color_texture(&self) -> &wgpu::Texture {
        &self.color
    }

    /// The [`TextureHandle`] the UI draws (`Md3Image`,
    /// `PaintCommand::ExternalTexture`), registered on first use. Call on
    /// the UI thread; the target must live on the UI's device.
    pub fn texture_handle(&mut self) -> Result<TextureHandle, TextureError> {
        if let Some(h) = self.handle {
            if h.is_live() {
                return Ok(h);
            }
        }
        let h = TextureHandle::from_wgpu(self.color_view.clone(), self.size, COLOR_FORMAT)?;
        self.handle = Some(h);
        Ok(h)
    }

    /// Shows this target in a handle the UI already draws, made earlier with
    /// `TextureHandle::create_gpu_backed` (so a widget can exist before the
    /// GPU does). Call on the UI thread.
    pub fn attach_handle(&mut self, handle: TextureHandle) -> Result<(), TextureError> {
        handle.replace_wgpu(self.color_view.clone(), self.size, COLOR_FORMAT)?;
        self.handle = Some(handle);
        Ok(())
    }

    /// Recreates the textures at a new size, keeping the same handle (the
    /// UI swaps to the new view). No-op when the size is the same.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let max = device.limits().max_texture_dimension_2d.min(8192);
        if fit_size([width, height], max) == self.size {
            return;
        }
        let next = Self::new(device, width, height, self.sample_count);
        let handle = self.handle.take();
        *self = next;
        if let Some(h) = handle {
            if h.replace_wgpu(self.color_view.clone(), self.size, COLOR_FORMAT)
                .is_ok()
            {
                self.handle = Some(h);
            }
        }
    }

    /// Releases the UI handle (the textures go when the target drops).
    pub fn release(&mut self) {
        if let Some(h) = self.handle.take() {
            h.release();
        }
    }
}

/// `size` with each side in `1..=max`, scaled down as a whole (same aspect
/// ratio) when a side is past `max`.
pub(crate) fn fit_size(size: [u32; 2], max: u32) -> [u32; 2] {
    let max = max.max(1);
    let [w, h] = size.map(|v| v.max(1));
    let longest = w.max(h);
    if longest <= max {
        return [w, h];
    }
    let scale = |v: u32| {
        let scaled = (u64::from(v) * u64::from(max) + u64::from(longest) / 2) / u64::from(longest);
        u32::try_from(scaled).unwrap_or(max).clamp(1, max)
    };
    [scale(w), scale(h)]
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    view_proj: [f32; 16],
    eye: [f32; 4],
    ambient: [f32; 4],
    counts: [u32; 4],
    exposure: [f32; 4],
    light_view_proj: [f32; 16],
    /// x = 1 with shadows, y = normal offset (world units), z = index of
    /// the shadowed light.
    shadow: [f32; 4],
    /// Sky colors (rgb); `env_top.w` = intensity, 0 without a sky.
    env_top: [f32; 4],
    env_horizon: [f32; 4],
    env_bottom: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    position_kind: [f32; 4],
    direction_range: [f32; 4],
    color_intensity: [f32; 4],
    cone: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GpuDraw {
    model: [f32; 16],
    normal: [f32; 16],
    /// rgb added to the lit color (highlight), w unused.
    tint: [f32; 4],
    /// x = first joint matrix of a skinned draw in the joint array, y = 1
    /// when skinned, z = 1 when the mesh has a second texture coordinate
    /// set (vertex buffer 2).
    skin: [u32; 4],
}

#[derive(Debug)]
struct GpuMesh {
    version: u64,
    vertices: wgpu::Buffer,
    /// Joints and weights, for skinned meshes.
    skin: Option<wgpu::Buffer>,
    /// The second texture coordinates, when the mesh has them.
    uv1: Option<wgpu::Buffer>,
    indices: wgpu::Buffer,
    index_count: u32,
}

/// A storage buffer that grows by doubling.
#[derive(Debug)]
struct Storage {
    buffer: wgpu::Buffer,
    capacity: u64,
    label: &'static str,
}

impl Storage {
    fn new(device: &wgpu::Device, label: &'static str, bytes: u64) -> Self {
        let capacity = bytes.max(256).next_power_of_two();
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity,
            label,
        }
    }

    /// Writes `data`; `true` when the buffer was recreated (bind groups
    /// must be rebuilt).
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> bool {
        let len = data.len() as u64;
        let grew = len > self.capacity;
        if grew {
            *self = Self::new(device, self.label, len);
        }
        if !data.is_empty() {
            queue.write_buffer(&self.buffer, 0, data);
        }
        grew
    }
}

/// A camera as a cache key: its numbers compared by their bits. `f32` NaN is
/// never equal to itself, so a camera with a NaN field set through the
/// public fields would miss the key on every frame; the same bits are equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CameraKey([u32; 13]);

impl CameraKey {
    /// The key of `camera`.
    pub(crate) fn new(camera: &Camera) -> Self {
        let (kind, a, near, far) = match camera.projection {
            Projection::Perspective { fov_y, near, far } => (0, fov_y, near, far),
            Projection::Orthographic { height, near, far } => (1, height, near, far),
        };
        let [ex, ey, ez] = camera.eye.to_array();
        let [tx, ty, tz] = camera.target.to_array();
        let [ux, uy, uz] = camera.up.to_array();
        Self([
            ex.to_bits(),
            ey.to_bits(),
            ez.to_bits(),
            tx.to_bits(),
            ty.to_bits(),
            tz.to_bits(),
            ux.to_bits(),
            uy.to_bits(),
            uz.to_bits(),
            kind,
            a.to_bits(),
            near.to_bits(),
            far.to_bits(),
        ])
    }
}

/// What the last frame was drawn from (for [`SceneRenderer::render_if_changed`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameKey {
    scene: u64,
    revision: u64,
    camera: CameraKey,
    size: [u32; 2],
    settings: RenderSettings,
}

/// Draws [`Scene`]s on a wgpu device (usually the UI's, from
/// `iron_gpu_wgpu::GpuContext`).
#[derive(Debug)]
pub struct SceneRenderer {
    sample_count: u32,
    /// Indexed by [`pipeline_index`].
    pipelines: [wgpu::RenderPipeline; 8],
    frame_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    frame_uniform: wgpu::Buffer,
    lights: Storage,
    draws: Storage,
    joints: Storage,
    frame_group: wgpu::BindGroup,
    draw_group: wgpu::BindGroup,
    meshes: HashMap<(u64, MeshId), GpuMesh>,
    materials: MaterialCache,
    shadow: ShadowMap,
    /// Made on the first frame that asks for FXAA.
    fxaa: Option<Fxaa>,
    last: Option<FrameKey>,
}

/// Which of the eight pipelines draws an item.
fn pipeline_index(blend: bool, double_sided: bool, skinned: bool) -> usize {
    usize::from(skinned) * 4 + usize::from(blend) * 2 + usize::from(double_sided)
}

struct DrawItem {
    mesh: MeshId,
    /// First entry in the draw array, and how many instances.
    first: u32,
    count: u32,
    skinned: bool,
    material: Option<MaterialId>,
    blend: bool,
    /// Alpha-tested (cut-out holes must not cast shadows).
    mask: bool,
    double_sided: bool,
    depth: f32,
}

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl SceneRenderer {
    /// A renderer for targets with `sample_count` 1 or 4.
    pub fn new(device: &wgpu::Device, sample_count: u32) -> Self {
        let sample_count = if sample_count == 4 { 4 } else { 1 };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d pbr"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pbr.wgsl").into()),
        });
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d frame"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d draws"),
            entries: &[
                storage_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1, wgpu::ShaderStages::VERTEX),
            ],
        });
        let materials = MaterialCache::new(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&draw_layout),
                Some(&materials.layout),
            ],
            immediate_size: 0,
        });
        let skin_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![3 => Uint16x4, 4 => Float32x4],
        };
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x3, 2 => Float32x2
            ],
        };
        // Buffer 2: the second texture coordinates. A mesh without them
        // binds its vertex buffer there (in range, never read: the draw's
        // flag picks `uv`), so it pays no memory for them.
        let uv1_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 2]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![5 => Float32x2],
        };
        let pipeline = |blend: bool, cull: bool, skinned: bool| {
            let plain = [Some(mesh_layout.clone()), None, Some(uv1_layout.clone())];
            let with_skin = [
                Some(mesh_layout.clone()),
                Some(skin_layout.clone()),
                Some(uv1_layout.clone()),
            ];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scene3d pbr"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if skinned { "vs_skinned" } else { "vs_main" }),
                    compilation_options: Default::default(),
                    buffers: if skinned { &with_skin } else { &plain },
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: cull.then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(!blend),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // In `pipeline_index` order: skinned, blend, double-sided.
        let pipelines = [
            pipeline(false, true, false),
            pipeline(false, false, false),
            pipeline(true, true, false),
            pipeline(true, false, false),
            pipeline(false, true, true),
            pipeline(false, false, true),
            pipeline(true, true, true),
            pipeline(true, false, true),
        ];
        let frame_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights = Storage::new(device, "scene3d lights", 0);
        let draws = Storage::new(device, "scene3d draws", 0);
        let joints = Storage::new(device, "scene3d joints", 0);
        let shadow = ShadowMap::new(device, &draw_layout, &materials.layout);
        let frame_group =
            Self::frame_group(device, &frame_layout, &frame_uniform, &lights, &shadow);
        let draw_group = Self::draw_group(device, &draw_layout, &draws, &joints);
        Self {
            sample_count,
            pipelines,
            frame_layout,
            draw_layout,
            frame_uniform,
            lights,
            draws,
            joints,
            frame_group,
            draw_group,
            meshes: HashMap::new(),
            materials,
            shadow,
            fxaa: None,
            last: None,
        }
    }

    fn frame_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        lights: &Storage,
        shadow: &ShadowMap,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d frame"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&shadow.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&shadow.sampler),
                },
            ],
        })
    }

    fn draw_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        draws: &Storage,
        joints: &Storage,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d draws"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: draws.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: joints.buffer.as_entire_binding(),
                },
            ],
        })
    }

    /// 1 or 4: targets must match.
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Number of meshes kept on the GPU.
    pub fn gpu_mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Number of images (texture uses) kept on the GPU.
    pub fn gpu_image_count(&self) -> usize {
        self.materials.image_count()
    }

    /// Side of the shadow map in texels, once a frame with a
    /// shadow-casting light made it (`None` before: no memory spent).
    pub fn gpu_shadow_map_size(&self) -> Option<u32> {
        self.shadow.allocated_size()
    }

    /// `true` when [`render_if_changed`](Self::render_if_changed) would draw.
    pub fn needs_render(
        &self,
        scene: &Scene,
        camera: &Camera,
        target: &RenderTarget,
        settings: &RenderSettings,
    ) -> bool {
        self.last != Some(Self::key(scene, camera, target, settings))
    }

    fn key(
        scene: &Scene,
        camera: &Camera,
        target: &RenderTarget,
        settings: &RenderSettings,
    ) -> FrameKey {
        FrameKey {
            scene: scene.uid(),
            revision: scene.revision(),
            camera: CameraKey::new(camera),
            size: target.size,
            settings: *settings,
        }
    }

    /// Draws only when the scene, the camera, the target size or the
    /// settings changed since the last frame; `None` when nothing was done.
    pub fn render_if_changed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        camera: &Camera,
        target: &RenderTarget,
        settings: &RenderSettings,
    ) -> Result<Option<RenderStats>, SceneRenderError> {
        if !self.needs_render(scene, camera, target, settings) {
            return Ok(None);
        }
        self.render(device, queue, scene, camera, target, settings)
            .map(Some)
    }

    /// Draws the scene and submits the work on `queue`. Submit before the UI
    /// frame that samples the target (queue order makes it finished).
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        camera: &Camera,
        target: &RenderTarget,
        settings: &RenderSettings,
    ) -> Result<RenderStats, SceneRenderError> {
        if target.sample_count != self.sample_count {
            return Err(SceneRenderError::SampleCountMismatch {
                target: target.sample_count,
                renderer: self.sample_count,
            });
        }
        let mut stats = RenderStats::default();
        let aspect = target.size[0] as f32 / target.size[1] as f32;
        let view_proj = camera.view_projection(aspect);
        let view = camera.view();

        // Lights, materials and draws of this frame.
        let mut lights = Vec::new();
        let mut draws = Vec::new();
        let mut items = Vec::new();
        let tint = settings.highlight_color;
        // The first directional light that casts shadows, and the box
        // around everything that casts them.
        let mut shadow_light: Option<(usize, Vec3)> = None;
        // Joint matrices of every skinned draw, one after another.
        let mut joints: Vec<[f32; 16]> = Vec::new();
        let mut casters: Option<Aabb> = None;
        // Meshes and materials of every node still in the scene, shown or
        // hidden: their GPU data stays, so showing a node again is free.
        let mut kept_meshes: HashSet<MeshId> = HashSet::new();
        let mut kept_materials: HashSet<Option<MaterialId>> = HashSet::new();
        let mut dropped_lights = 0u32;
        let mut overflow: Option<&'static str> = None;
        // The highlighted node and every node below it. The walk visits a
        // parent before its children, so each node only looks at its parent
        // here: one set lookup per node, instead of a walk up to the root.
        let mut lit_nodes: HashSet<NodeId> = HashSet::new();
        scene.walk(&mut |id, node, world, visible| {
            let lit = settings.highlight.is_some() && {
                let below = settings.highlight == Some(id)
                    || scene.parent(id).is_some_and(|p| lit_nodes.contains(&p));
                if below {
                    lit_nodes.insert(id);
                }
                below
            };
            if let Some(mesh) = node.mesh() {
                kept_meshes.insert(mesh);
                kept_materials.insert(node.material().filter(|m| scene.material(*m).is_some()));
            }
            if !visible {
                return;
            }
            if let Some(light) = node.light() {
                if lights.len() < MAX_LIGHTS {
                    if shadow_light.is_none()
                        && light.cast_shadows
                        && light.kind == LightKind::Directional
                    {
                        let dir = world.transform_vector3(-Vec3::Z);
                        shadow_light = Some((lights.len(), dir));
                    }
                    lights.push(gpu_light(&light, world));
                } else {
                    dropped_lights += 1;
                }
            }
            let Some(mesh) = node.mesh() else { return };
            if scene.mesh(mesh).is_none() {
                return;
            }
            let material_id = node.material().filter(|m| scene.material(*m).is_some());
            let material = material_id.and_then(|m| scene.material(m));
            let blend = material.is_some_and(|m| m.alpha_mode == AlphaMode::Blend);
            let mask = material.is_some_and(|m| matches!(m.alpha_mode, AlphaMode::Mask { .. }));
            let double_sided = material.is_some_and(|m| m.double_sided);
            // Skinned: the joints place the mesh (the node's own transform
            // is ignored, as in glTF). Padded to the mesh's highest joint,
            // so no vertex reads another draw's matrices.
            let joint_mats = scene.skinning_matrices(node);
            let skinned = joint_mats.is_some();
            let Ok(joint_offset) = u32::try_from(joints.len()) else {
                overflow = Some("joint matrices");
                return;
            };
            // One model matrix per copy drawn: the node, or each instance.
            let (models, place): (Vec<Mat4>, Vec<Mat4>) = match joint_mats {
                Some(mats) => {
                    joints.extend(mats.iter().map(|m| m.to_cols_array()));
                    (vec![Mat4::IDENTITY], mats)
                }
                None => {
                    let models: Vec<Mat4> = match node.instances() {
                        Some(list) => list.iter().map(|t| *world * t.matrix()).collect(),
                        None => vec![*world],
                    };
                    (models.clone(), models)
                }
            };
            if models.is_empty() {
                return;
            }
            let bounds = scene.mesh(mesh).and_then(|m| m.bounds());
            // World box: every joint's placement of the bind-pose box
            // (generous for skinned meshes, exact for the others).
            let world_box = bounds.and_then(|b| {
                place
                    .iter()
                    .map(|m| b.transformed(m))
                    .reduce(|a, c| a.union(c))
            });
            let center = world_box.map_or(world.translation(), |b| b.center());
            let depth = view.transform_point3(center).z;
            if !blend {
                if let Some(wb) = world_box {
                    casters = Some(casters.map_or(wb, |c| c.union(wb)));
                }
            }
            let has_uv1 = scene.mesh(mesh).is_some_and(|m| m.uv1().is_some());
            let Ok(first) = u32::try_from(draws.len()) else {
                overflow = Some("draws");
                return;
            };
            let Ok(count) = u32::try_from(models.len()) else {
                overflow = Some("instances");
                return;
            };
            for model in &models {
                let normal = model.inverse().map_or(*model, |inv| inv.transpose());
                draws.push(GpuDraw {
                    model: model.to_cols_array(),
                    normal: normal.to_cols_array(),
                    skin: [joint_offset, u32::from(skinned), u32::from(has_uv1), 0],
                    tint: if lit {
                        [tint[0], tint[1], tint[2], 0.0]
                    } else {
                        [0.0; 4]
                    },
                });
            }
            items.push(DrawItem {
                mesh,
                first,
                count,
                skinned,
                material: material_id,
                blend,
                mask,
                double_sided,
                depth,
            });
        });
        if let Some(what) = overflow {
            return Err(SceneRenderError::TooManyItems(what));
        }
        // At most `MAX_LIGHTS`, so this always fits.
        let light_count = u32::try_from(lights.len()).unwrap_or(u32::MAX);
        stats.lights = light_count;
        stats.lights_dropped = dropped_lights;
        check_meshes(device, scene, &items)?;
        if lights.is_empty() {
            // A storage binding cannot be empty.
            lights.push(GpuLight::zeroed());
        }

        // Order: solid first (as visited), then see-through back to front
        // (view space z is negative in front of the camera).
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|a, b| {
            let (ia, ib) = (items.get(*a), items.get(*b));
            match (ia, ib) {
                (Some(x), Some(y)) => match (x.blend, y.blend) {
                    (false, true) => std::cmp::Ordering::Less,
                    (true, false) => std::cmp::Ordering::Greater,
                    (true, true) => x.depth.total_cmp(&y.depth),
                    (false, false) => a.cmp(b),
                },
                _ => a.cmp(b),
            }
        });

        let shadow = match (shadow_light, casters) {
            (Some((index, dir)), Some(bounds)) => {
                light_view_proj(dir, &bounds).map(|(vp, texel)| (index, vp, texel))
            }
            _ => None,
        };
        let eye = camera.eye;
        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            ambient: {
                let a = scene.ambient();
                [a[0], a[1], a[2], 0.0]
            },
            counts: [light_count, 0, 0, 0],
            exposure: [
                settings.exposure,
                match settings.tone_mapping {
                    ToneMapping::None => 0.0,
                    ToneMapping::Neutral => 1.0,
                },
                0.0,
                0.0,
            ],
            light_view_proj: shadow.map_or(Mat4::IDENTITY, |s| s.1).to_cols_array(),
            shadow: match shadow {
                Some((index, _, texel)) => [1.0, texel * 1.5, index as f32, 0.0],
                None => [0.0; 4],
            },
            env_top: scene.environment().map_or([0.0; 4], |e| {
                [e.top[0], e.top[1], e.top[2], e.intensity.max(0.0)]
            }),
            env_horizon: scene.environment().map_or([0.0; 4], |e| {
                [e.horizon[0], e.horizon[1], e.horizon[2], 0.0]
            }),
            env_bottom: scene
                .environment()
                .map_or([0.0; 4], |e| [e.bottom[0], e.bottom[1], e.bottom[2], 0.0]),
        };
        queue.write_buffer(&self.frame_uniform, 0, bytemuck::bytes_of(&frame));
        let mut rebuild_frame = self
            .lights
            .write(device, queue, bytemuck::cast_slice(&lights));
        // The full shadow map is made on the first frame that needs it.
        if shadow.is_some() {
            rebuild_frame |= self.shadow.ensure(device);
        }
        if joints.is_empty() {
            // A storage binding cannot be empty.
            joints.push(Mat4::IDENTITY.to_cols_array());
        }
        let mut rebuild_draw = self
            .draws
            .write(device, queue, bytemuck::cast_slice(&draws));
        rebuild_draw |= self
            .joints
            .write(device, queue, bytemuck::cast_slice(&joints));
        if rebuild_frame {
            self.frame_group = Self::frame_group(
                device,
                &self.frame_layout,
                &self.frame_uniform,
                &self.lights,
                &self.shadow,
            );
        }
        if rebuild_draw {
            self.draw_group =
                Self::draw_group(device, &self.draw_layout, &self.draws, &self.joints);
        }

        // Meshes: upload new or replaced ones; drop the ones no node of
        // this scene uses any more (hidden nodes keep theirs), and
        // replaced versions.
        let uid = scene.uid();
        self.meshes.retain(|(scene_uid, id), g| {
            *scene_uid == uid
                && kept_meshes.contains(id)
                && scene.mesh_version(*id) == Some(g.version)
        });
        for item in &items {
            let key = (uid, item.mesh);
            if self.meshes.contains_key(&key) {
                continue;
            }
            if let Some(mesh) = scene.mesh(item.mesh) {
                let version = scene.mesh_version(item.mesh).unwrap_or(0);
                self.meshes
                    .insert(key, upload_mesh(device, queue, mesh, version));
                stats.uploads += 1;
            }
        }

        // Material bind groups (and their images), one per draw.
        self.materials.begin(queue);
        let groups: Vec<wgpu::BindGroup> = items
            .iter()
            .map(|item| self.materials.group(device, queue, scene, item.material))
            .collect();
        self.materials.end(uid, &kept_materials);
        stats.uploads += self.materials.uploads;
        stats.missing_images = self.materials.missing_images;

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("scene3d"),
        });
        if let Some((_, vp, _)) = shadow {
            let draws: Vec<crate::shadow::ShadowDraw<'_>> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.blend)
                .filter_map(|(i, item)| {
                    let g = self.meshes.get(&(scene.uid(), item.mesh))?;
                    Some(crate::shadow::ShadowDraw {
                        vertices: &g.vertices,
                        skin: if item.skinned { g.skin.as_ref() } else { None },
                        uv1: g.uv1.as_ref().unwrap_or(&g.vertices),
                        indices: &g.indices,
                        index_count: g.index_count,
                        first: item.first,
                        count: item.count,
                        // Masked surfaces cut their holes in the shadow
                        // too; solid ones stay on the depth-only path.
                        material: if item.mask { groups.get(i) } else { None },
                    })
                })
                .collect();
            self.shadow
                .record(queue, &mut encoder, &vp, &self.draw_group, &draws);
            stats.shadow_casters = u32::try_from(draws.len()).unwrap_or(0);
        }
        // With FXAA the scene goes to a scratch texture first.
        let scratch = if settings.fxaa {
            self.fxaa
                .get_or_insert_with(|| Fxaa::new(device))
                .scratch_view(device, target.size)
        } else {
            None
        };
        {
            let [r, g, b, a] = settings.clear.map(f64::from);
            let out = scratch.as_ref().unwrap_or(&target.color_view);
            let (view, resolve_target) = match &target.msaa_view {
                Some(msaa) => (msaa, Some(out)),
                None => (out, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_bind_group(1, &self.draw_group, &[]);
            for i in order {
                let Some(item) = items.get(i) else { continue };
                let Some(gpu) = self.meshes.get(&(scene.uid(), item.mesh)) else {
                    continue;
                };
                let skin = if item.skinned {
                    gpu.skin.as_ref()
                } else {
                    None
                };
                let index = pipeline_index(item.blend, item.double_sided, skin.is_some());
                let Some(pipeline) = self.pipelines.get(index) else {
                    continue;
                };
                let Some(group) = groups.get(i) else { continue };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(2, group, &[]);
                pass.set_vertex_buffer(0, gpu.vertices.slice(..));
                if let Some(skin) = skin {
                    pass.set_vertex_buffer(1, skin.slice(..));
                }
                pass.set_vertex_buffer(2, gpu.uv1.as_ref().unwrap_or(&gpu.vertices).slice(..));
                pass.set_index_buffer(gpu.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..gpu.index_count, 0, item.first..item.first + item.count);
                stats.draws += 1;
                stats.instances += item.count;
                stats.triangles += u64::from(gpu.index_count / 3) * u64::from(item.count);
            }
        }
        if scratch.is_some() {
            if let Some(fxaa) = &self.fxaa {
                fxaa.record(&mut encoder, &target.color_view);
            }
        }
        queue.submit([encoder.finish()]);
        self.last = Some(Self::key(scene, camera, target, settings));
        Ok(stats)
    }
}

fn gpu_light(light: &crate::light::Light, world: &Mat4) -> GpuLight {
    let position = world.translation();
    let direction = world.transform_vector3(-Vec3::Z).normalize();
    let (kind, range, cone) = match light.kind {
        LightKind::Directional => (0.0, 0.0, [0.0; 4]),
        LightKind::Point { range } => (1.0, range, [0.0; 4]),
        LightKind::Spot {
            range,
            inner_angle,
            outer_angle,
        } => (2.0, range, [inner_angle.cos(), outer_angle.cos(), 0.0, 0.0]),
    };
    GpuLight {
        position_kind: [position.x, position.y, position.z, kind],
        direction_range: [direction.x, direction.y, direction.z, range],
        color_intensity: [
            light.color[0],
            light.color[1],
            light.color[2],
            light.intensity,
        ],
        cone,
    }
}

fn upload_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mesh: &crate::mesh::Mesh,
    version: u64,
) -> GpuMesh {
    let buffer = |label, usage: wgpu::BufferUsages, data: &[u8]| {
        let b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (data.len() as u64).max(4).next_multiple_of(4),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !data.is_empty() {
            queue.write_buffer(&b, 0, data);
        }
        b
    };
    GpuMesh {
        version,
        vertices: buffer(
            "scene3d vertices",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(mesh.vertices()),
        ),
        indices: buffer(
            "scene3d indices",
            wgpu::BufferUsages::INDEX,
            bytemuck::cast_slice(mesh.indices()),
        ),
        skin: mesh.skin().map(|skin| {
            buffer(
                "scene3d skin",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(skin),
            )
        }),
        uv1: mesh.uv1().map(|uv1| {
            buffer(
                "scene3d uv1",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(uv1),
            )
        }),
        // `check_meshes` refused counts past 32 bits before this.
        index_count: u32::try_from(mesh.indices().len()).unwrap_or(u32::MAX),
    }
}

/// Refuses meshes the device or the GPU's 32-bit counters cannot hold,
/// before anything is created or written.
fn check_meshes(
    device: &wgpu::Device,
    scene: &Scene,
    items: &[DrawItem],
) -> Result<(), SceneRenderError> {
    let limit = device.limits().max_buffer_size;
    for item in items {
        let Some(mesh) = scene.mesh(item.mesh) else {
            continue;
        };
        if u32::try_from(mesh.indices().len()).is_err() {
            return Err(SceneRenderError::TooManyItems("mesh indices"));
        }
        let bytes = [
            std::mem::size_of_val(mesh.vertices()),
            std::mem::size_of_val(mesh.indices()),
            mesh.skin().map_or(0, std::mem::size_of_val),
            mesh.uv1().map_or(0, std::mem::size_of_val),
        ]
        .into_iter()
        .max()
        .unwrap_or(0) as u64;
        if bytes > limit {
            return Err(SceneRenderError::MeshTooLarge {
                mesh: item.mesh,
                bytes,
                limit,
            });
        }
    }
    Ok(())
}

//! Shadows of one directional light (the Three.js `DirectionalLight` with
//! `castShadow`): a depth map seen from the light, fitted to the scene's
//! bounds, sampled with a 3x3 percentage-closer filter.

use crate::math::{Aabb, Mat4, Vec3};
use crate::mesh::{SkinVertex, Vertex};
use bytemuck::{Pod, Zeroable};

/// Side of the shadow map in texels.
pub(crate) const SHADOW_SIZE: u32 = 2048;
const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct LightUniform {
    view_proj: [f32; 16],
}

/// One draw of the depth pass.
pub(crate) struct ShadowDraw<'a> {
    pub(crate) vertices: &'a wgpu::Buffer,
    /// Joints and weights of a skinned draw.
    pub(crate) skin: Option<&'a wgpu::Buffer>,
    /// The second texture coordinates (the vertex buffer when the mesh has
    /// none), read by masked draws.
    pub(crate) uv1: &'a wgpu::Buffer,
    pub(crate) indices: &'a wgpu::Buffer,
    pub(crate) index_count: u32,
    /// First draw entry and number of instances.
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// The material of an alpha-masked draw: its base color alpha is
    /// tested against the cutoff (`None`: solid, depth only).
    pub(crate) material: Option<&'a wgpu::BindGroup>,
}

/// The map, its pipelines and the light's matrix.
#[derive(Debug)]
pub(crate) struct ShadowMap {
    /// A 1x1 placeholder until the first frame with a shadow-casting
    /// light ([`ensure`](Self::ensure)), then the full map: views without
    /// shadows never pay for its memory.
    pub(crate) view: wgpu::TextureView,
    /// Side of `view` once the real map exists.
    allocated: Option<u32>,
    pub(crate) sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    skinned: wgpu::RenderPipeline,
    /// Alpha-tested: a fragment stage discards below the cutoff.
    masked: wgpu::RenderPipeline,
    masked_skinned: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// World to light clip space for a light shining along `direction`,
/// covering `bounds` tightly; also the world size of one texel.
pub(crate) fn light_view_proj(direction: Vec3, bounds: &Aabb) -> Option<(Mat4, f32)> {
    let dir = direction.normalize();
    if dir == Vec3::ZERO {
        return None;
    }
    let center = bounds.center();
    let radius = (bounds.size().length() * 0.5).max(1e-3);
    let eye = center - dir * (radius * 2.0);
    let view = Mat4::look_at_rh(eye, center, Vec3::Y)
        .or_else(|| Mat4::look_at_rh(eye, center, Vec3::Z))?;
    // The box in light view space.
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for c in bounds.corners() {
        let p = view.transform_point3(c);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    // A little margin so filtering at the edges stays inside the map.
    let pad = (hi.x - lo.x).max(hi.y - lo.y) * 0.02 + 1e-3;
    let (near, far) = (-hi.z - pad, -lo.z + pad);
    let proj = Mat4::orthographic_rh(
        lo.x - pad,
        hi.x + pad,
        lo.y - pad,
        hi.y + pad,
        near.max(1e-4),
        far,
    );
    let texel = ((hi.x - lo.x).max(hi.y - lo.y) + 2.0 * pad) / SHADOW_SIZE as f32;
    Some((proj * view, texel))
}

fn depth_texture(device: &wgpu::Device, side: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene3d shadow map"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHADOW_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

impl ShadowMap {
    pub(crate) fn new(
        device: &wgpu::Device,
        draw_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture = depth_texture(device, 1);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d shadow sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d shadow light"),
            size: std::mem::size_of::<LightUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d shadow light"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d shadow light"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d shadow"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d shadow"),
            bind_group_layouts: &[Some(&layout), Some(draw_layout)],
            immediate_size: 0,
        });
        // The masked pipelines also read the material (group 2, the same
        // bind groups the main pass uses).
        let masked_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d shadow masked"),
            bind_group_layouts: &[Some(&layout), Some(draw_layout), Some(material_layout)],
            immediate_size: 0,
        });
        let position = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        };
        // Position and texture coordinate (after the normal).
        let position_uv_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: std::mem::offset_of!(Vertex, uv) as u64,
                shader_location: 2,
            },
        ];
        let position_uv = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &position_uv_attrs,
        };
        let skin = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![3 => Uint16x4, 4 => Float32x4],
        };
        let uv1 = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 2]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![5 => Float32x2],
        };
        let make = |entry: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], masked: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scene3d shadow"),
                layout: Some(if masked {
                    &masked_layout
                } else {
                    &pipeline_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    // Both faces: thin and open meshes still cast.
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: SHADOW_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    // Slope-scaled bias against shadow acne.
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                fragment: masked.then(|| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_shadow_masked"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make("vs_shadow", &[Some(position.clone())], false);
        let skinned = make(
            "vs_shadow_skinned",
            &[Some(position), Some(skin.clone())],
            false,
        );
        let masked = make(
            "vs_shadow_masked",
            &[Some(position_uv.clone()), None, Some(uv1.clone())],
            true,
        );
        let masked_skinned = make(
            "vs_shadow_masked_skinned",
            &[Some(position_uv), Some(skin), Some(uv1)],
            true,
        );
        Self {
            view: texture.create_view(&Default::default()),
            allocated: None,
            sampler,
            pipeline,
            skinned,
            masked,
            masked_skinned,
            uniform,
            group,
        }
    }

    /// Makes the full map on first use; `true` when it was just made
    /// (bind groups holding [`view`](Self::view) must be rebuilt).
    pub(crate) fn ensure(&mut self, device: &wgpu::Device) -> bool {
        if self.allocated.is_some() {
            return false;
        }
        self.view = depth_texture(device, SHADOW_SIZE).create_view(&Default::default());
        self.allocated = Some(SHADOW_SIZE);
        true
    }

    /// Side of the map in texels, once made.
    pub(crate) fn allocated_size(&self) -> Option<u32> {
        self.allocated
    }

    /// Records the depth pass for every shadow caster.
    pub(crate) fn record(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view_proj: &Mat4,
        draw_group: &wgpu::BindGroup,
        draws: &[ShadowDraw<'_>],
    ) {
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&LightUniform {
                view_proj: view_proj.to_cols_array(),
            }),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene3d shadow"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(1, draw_group, &[]);
        for d in draws {
            let pipeline = match (d.skin.is_some(), d.material.is_some()) {
                (false, false) => &self.pipeline,
                (true, false) => &self.skinned,
                (false, true) => &self.masked,
                (true, true) => &self.masked_skinned,
            };
            pass.set_pipeline(pipeline);
            if let Some(skin) = d.skin {
                pass.set_vertex_buffer(1, skin.slice(..));
            }
            if let Some(material) = d.material {
                pass.set_bind_group(2, material, &[]);
                pass.set_vertex_buffer(2, d.uv1.slice(..));
            }
            pass.set_vertex_buffer(0, d.vertices.slice(..));
            pass.set_index_buffer(d.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..d.index_count, 0, d.first..d.first + d.count);
        }
    }
}

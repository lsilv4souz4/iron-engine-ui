//! GPU conversion pass: uploads the planes and draws a triangle that
//! covers the target, sampling luma and chroma with linear filtering (scaling to the
//! target size comes for free).

use crate::video_yuv::frame::{Layout, Plane, PlaneFrame, YuvError};
use crate::video_yuv::{coefficients, Matrix};

const SHADER: &str = r"
struct Params {
    r: vec4<f32>,
    g: vec4<f32>,
    b: vec4<f32>,
    mode: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var plane_y: texture_2d<f32>;
@group(0) @binding(2) var plane_u: texture_2d<f32>;
@group(0) @binding(3) var plane_v: texture_2d<f32>;
@group(0) @binding(4) var linear: sampler;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Varyings {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    var out: Varyings;
    out.position = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4<f32> {
    let luma = textureSample(plane_y, linear, in.uv).r;
    // Chroma siting: mode.y = 0 centered, 1 left, 2 left and at the
    // top. At the left, chroma sample i falls on luma column 2i, a
    // quarter of a chroma texel before the center the filter assumes.
    let siting = vec2<f32>(
        select(0.0, 0.25, params.mode.y != 0u),
        select(0.0, 0.25, params.mode.y == 2u),
    );
    let chroma_uv = in.uv + siting / vec2<f32>(textureDimensions(plane_u));
    let first = textureSample(plane_u, linear, chroma_uv);
    let second = textureSample(plane_v, linear, chroma_uv).r;
    // NV12: U and V interleaved in the same plane (r, g). I420: separate planes.
    let v = select(first.g, second, params.mode.x == 1u);
    let yuv = vec4<f32>(luma, first.r, v, 1.0);
    let rgb = vec3<f32>(dot(params.r, yuv), dot(params.g, yuv), dot(params.b, yuv));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
";

/// Where each 4:2:0 chroma sample sits relative to the luma.
///
/// The default is [`ChromaSiting::Left`], the one of MPEG-2, H.264 and HEVC
/// (`AVCHROMA_LOC_LEFT` in ffmpeg). Use another position when the video
/// reports one (for example `KEY_CHROMA_SITING` or the VUI `chroma_sample_loc_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChromaSiting {
    /// Between the two luma columns and the two luma rows (MPEG-1, JPEG).
    Center,
    /// On the even luma column, between two rows (MPEG-2, H.264, HEVC).
    #[default]
    Left,
    /// On the even luma column and row (`AVCHROMA_LOC_TOPLEFT`).
    TopLeft,
}

/// Bytes of the parameter block: three matrix rows and the mode.
const PARAMS_SIZE: u64 = 64;

/// Textures for one frame size and layout, reused across frames.
#[derive(Debug)]
struct Planes {
    key: (Layout, u32, u32),
    textures: Vec<wgpu::Texture>,
    bind_group: wgpu::BindGroup,
}

/// Converts YUV 4:2:0 frames to RGB on a target of the format given at creation.
#[derive(Debug)]
pub struct YuvConverter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    planes: Option<Planes>,
    siting: ChromaSiting,
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl YuvConverter {
    /// Prepares the pass for `target_format` targets (use a non-sRGB format).
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("YUV to RGB"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("YUV to RGB"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE),
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("YUV to RGB"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("YUV to RGB"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("YUV to RGB"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("YUV to RGB"),
            size: PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            sampler,
            params,
            planes: None,
            siting: ChromaSiting::default(),
        }
    }

    /// Chroma siting used from the next [upload](Self::upload) on.
    pub fn set_chroma_siting(&mut self, siting: ChromaSiting) {
        self.siting = siting;
    }

    /// Chroma siting in use.
    pub fn chroma_siting(&self) -> ChromaSiting {
        self.siting
    }

    /// Uploads the planes of `frame` (recreating the textures only when the
    /// size or the layout changes) and writes the color matrix.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &PlaneFrame<'_>,
    ) -> Result<(), YuvError> {
        let planes = frame.planes()?;
        let Some(luma) = planes.first() else {
            return Err(YuvError::Empty);
        };
        let key = (frame.layout, luma.width, luma.height);
        if self
            .planes
            .as_ref()
            .is_none_or(|current| current.key != key)
        {
            self.planes = self.create_planes(device, &planes, key);
        }
        if let Some(current) = &self.planes {
            for (texture, plane) in current.textures.iter().zip(&planes) {
                write_plane(queue, texture, frame.data, plane);
            }
        }
        queue.write_buffer(
            &self.params,
            0,
            &params_bytes(frame.layout, frame.matrix, frame.full_range, self.siting),
        );
        Ok(())
    }

    /// Draws the last uploaded frame into `target`, filling the whole target.
    /// With no uploaded frame, draws nothing.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let Some(planes) = &self.planes else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("YUV to RGB"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &planes.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn create_planes(
        &self,
        device: &wgpu::Device,
        planes: &[Plane],
        key: (Layout, u32, u32),
    ) -> Option<Planes> {
        let textures: Vec<wgpu::Texture> = planes
            .iter()
            .map(|plane| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("plano YUV"),
                    size: wgpu::Extent3d {
                        width: plane.width,
                        height: plane.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: if plane.texel == 2 {
                        wgpu::TextureFormat::Rg8Unorm
                    } else {
                        wgpu::TextureFormat::R8Unorm
                    },
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
            .collect();
        let views: Vec<wgpu::TextureView> = textures
            .iter()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        // NV12 has two planes: the UV also takes the place of V (the shader does not read it).
        let (y, u, v) = match views.as_slice() {
            [y, uv] => (y, uv, uv),
            [y, u, v] => (y, u, v),
            _ => return None,
        };
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("YUV to RGB"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(y),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(u),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(v),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Some(Planes {
            key,
            textures,
            bind_group,
        })
    }
}

fn write_plane(queue: &wgpu::Queue, texture: &wgpu::Texture, data: &[u8], plane: &Plane) {
    queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: plane.offset as u64,
            bytes_per_row: u32::try_from(plane.bytes_per_row).ok(),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: plane.width,
            height: plane.height,
            depth_or_array_layers: 1,
        },
    );
}

/// The three matrix rows and the mode (x: 0 = NV12, 1 = I420; y: chroma
/// siting), as the shader reads them.
fn params_bytes(
    layout: Layout,
    matrix: Matrix,
    full_range: bool,
    siting: ChromaSiting,
) -> [u8; PARAMS_SIZE as usize] {
    let mut bytes = [0u8; PARAMS_SIZE as usize];
    let values = coefficients(matrix, full_range).into_iter().flatten();
    let mode: u32 = match layout {
        Layout::Nv12 => 0,
        Layout::I420 => 1,
    };
    let siting: u32 = match siting {
        ChromaSiting::Center => 0,
        ChromaSiting::Left => 1,
        ChromaSiting::TopLeft => 2,
    };
    let words = values
        .map(f32::to_le_bytes)
        .chain([mode.to_le_bytes(), siting.to_le_bytes()]);
    for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *chunk = word;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_put_the_matrix_rows_first_and_the_mode_last() {
        let bytes = params_bytes(Layout::I420, Matrix::Bt709, false, ChromaSiting::TopLeft);
        let first = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        assert!((first - 255.0 / 219.0).abs() < 1e-6);
        assert_eq!(&bytes[48..52], &1u32.to_le_bytes());
        assert_eq!(&bytes[52..56], &2u32.to_le_bytes());
        assert_eq!(
            &params_bytes(Layout::Nv12, Matrix::Bt601, true, ChromaSiting::Center)[48..56],
            &[0; 8]
        );
    }
}

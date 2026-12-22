//! Compositing of effect groups ([`PaintCommand::Effects`]).
//!
//! The ordered executor opens a group like an opacity group: the scene
//! pixels under the group's region are copied aside (the *backdrop*) and
//! the region is cleared to transparent, so the subtree draws into an
//! isolated layer in place. At the end the layer is copied out and these
//! passes run, each a full-screen triangle scissored to the region that
//! writes back into the scene:
//!
//! ```text
//! color filter ... layer -> scene, copy back      (straight sRGB, like the Canvas)
//! blur ........... horizontal, copy back, vertical, copy back (linear, premultiplied)
//! composite ...... mask x opacity, then blend onto the backdrop
//! ```
//!
//! No texture beyond the opacity group's two is needed: the scene region is
//! the scratch. Outside the region the layer counts as transparent, so a
//! blur at the region edge fades instead of reading foreign pixels; the
//! damage planner always gives a blurred group its whole region.
//!
//! The pipeline is built on the first group, so apps without effects pay
//! nothing. Parameters and bind groups are cached by value: a steady scene
//! creates no buffer and no bind group per frame.
//!
//! [`PaintCommand::Effects`]: iron_engine_core::scene::PaintCommand::Effects
use super::memory::TrackedBuffer;
use super::GpuMemoryTracker;
use iron_engine_core::scene::shader_effect::ShaderSource;
use iron_engine_core::scene::{
    Affine2, BlendMode, BoxMask, ColorMatrix, Projective2, ShaderEffect,
};
use std::cell::RefCell;
use std::sync::Weak;

/// Most cached parameter buffers / bind groups (a group uses one per pass).
const CACHE: usize = 48;

/// Pass selector (`mode.x`).
const MODE_COLOR: f32 = 0.0;
const MODE_BLUR_X: f32 = 1.0;
const MODE_BLUR_Y: f32 = 2.0;
const MODE_COMPOSITE: f32 = 3.0;

/// Most taps on each side of a blur pass; wider blurs step over pixels.
const MAX_TAPS: f32 = 48.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct EffectParams {
    /// Region of the layer in the scene: x, y, width, height (pixels).
    roi: [f32; 4],
    /// Pass, blend mode code, opacity, mask kind.
    mode: [f32; 4],
    /// Blur σ (px), tap step (px), taps per side, mask anti-aliasing width
    /// (mask units per pixel).
    blur: [f32; 4],
    /// Color matrix rows (4×5, straight sRGB colors).
    matrix: [[f32; 4]; 5],
    /// Physical pixel → mask space (box-local dp), as two rows.
    inverse_x: [f32; 4],
    inverse_y: [f32; 4],
    /// Box size (`[0, 0, w, h]`) and corner radii of the mask.
    mask_rect: [f32; 4],
    mask_radii: [f32; 4],
    /// Polygon vertex count.
    poly_info: [f32; 4],
    /// Polygon vertices, two per vec4.
    poly: [[f32; 4]; 32],
    /// Where in the flat layer a pixel of the group seen in perspective comes
    /// from: the rows of a 3x3 matrix between pixels. The last value is 1
    /// when there is a perspective.
    source: [[f32; 4]; 3],
}

impl EffectParams {
    fn new(roi: [u32; 4], mode: f32) -> Self {
        Self {
            roi: roi.map(|v| v as f32),
            mode: [mode, 0.0, 1.0, 0.0],
            blur: [0.0; 4],
            matrix: [[0.0; 4]; 5],
            inverse_x: [1.0, 0.0, 0.0, 0.0],
            inverse_y: [0.0, 1.0, 0.0, 0.0],
            mask_rect: [0.0; 4],
            mask_radii: [0.0; 4],
            poly_info: [0.0; 4],
            poly: [[0.0; 4]; 32],
            source: [[0.0; 4]; 3],
        }
    }

    /// Sees the group in the perspective `projection` (between pixels).
    pub(crate) fn projected(mut self, projection: Option<Projective2>) -> Self {
        if let Some(back) = projection.and_then(Projective2::inverse) {
            self.source = back.0.map(|[a, b, c]| [a, b, c, 1.0]);
        }
        self
    }

    /// A color-matrix pass.
    pub(crate) fn color(roi: [u32; 4], m: &ColorMatrix) -> Self {
        let mut p = Self::new(roi, MODE_COLOR);
        for (i, v) in m.0.iter().enumerate() {
            if let Some(cell) = p.matrix.get_mut(i / 4).and_then(|r| r.get_mut(i % 4)) {
                *cell = *v;
            }
        }
        p
    }

    /// One direction of a Gaussian blur of `sigma` physical pixels.
    pub(crate) fn blur(roi: [u32; 4], sigma: f32, vertical: bool) -> Self {
        let mut p = Self::new(roi, if vertical { MODE_BLUR_Y } else { MODE_BLUR_X });
        let reach = (3.0 * sigma).ceil().max(1.0);
        let step = (reach / MAX_TAPS).ceil().max(1.0);
        p.blur = [sigma, step, (reach / step).ceil(), 0.0];
        p
    }

    /// A pass of the app's `effect` over a box of `size`; `to_box` maps a
    /// physical pixel to the box and `to_pixel` back. The polygon of the mask
    /// carries its numbers.
    pub(crate) fn shader(
        roi: [u32; 4],
        effect: &ShaderEffect,
        size: [f32; 2],
        to_box: Affine2,
        to_pixel: Affine2,
    ) -> Self {
        let rows = |m: Affine2| {
            let [a, b, c, d, x, y] = m.0;
            [[a, c, x, 0.0], [b, d, y, 0.0]]
        };
        let mut p = Self::new(roi, MODE_COMPOSITE);
        [p.inverse_x, p.inverse_y] = rows(to_box);
        p.mask_rect = [0.0, 0.0, size[0], size[1]];
        let values = effect.values.as_chunks::<4>().0.iter().copied();
        for (slot, row) in p.poly.iter_mut().zip(values.chain(rows(to_pixel))) {
            *slot = row;
        }
        p
    }

    /// The final pass: mask, opacity and blend onto the backdrop.
    /// `to_mask` maps a physical pixel to the box-local mask space; `aa` is
    /// the size of one pixel in that space.
    pub(crate) fn composite(
        roi: [u32; 4],
        blend: BlendMode,
        opacity: f32,
        mask: Option<(&BoxMask, [f32; 2], iron_engine_core::scene::Affine2, f32)>,
    ) -> Self {
        let mut p = Self::new(roi, MODE_COMPOSITE);
        p.mode[1] = blend.code() as f32;
        p.mode[2] = opacity;
        if let Some((mask, size, to_mask, aa)) = mask {
            let [a, b, c, d, x, y] = to_mask.0;
            p.inverse_x = [a, c, x, 0.0];
            p.inverse_y = [b, d, y, 0.0];
            p.blur[3] = aa;
            p.mode[3] = mask.shader_kind() as f32;
            p.mask_rect = [0.0, 0.0, size[0], size[1]];
            match mask {
                BoxMask::RoundedRect(radii) => p.mask_radii = radii.to_array(),
                BoxMask::Ellipse => {}
                BoxMask::Path(poly) => {
                    p.poly_info[0] = poly.len().min(64) as f32;
                    // Two vertices per vec4.
                    for (cell, pair) in p.poly.iter_mut().zip(poly.chunks(2)) {
                        for (slot, value) in cell.iter_mut().zip(pair.iter().flatten()) {
                            *slot = *value;
                        }
                    }
                }
            }
        }
        p
    }
}

type BindingKey = (
    wgpu::TextureView,
    wgpu::TextureView,
    wgpu::Buffer,
    wgpu::BindGroup,
);

/// An app effect: its source, its number and its pipeline, `None` when the
/// source has an error.
type AppShader = (Weak<ShaderSource>, u64, Option<wgpu::RenderPipeline>);

/// Pipeline and caches of the group passes (one per scene format).
#[derive(Debug)]
pub(crate) struct GroupCompositor {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    /// The app's effects, compiled.
    shaders: RefCell<Vec<AppShader>>,
    parameters: RefCell<Vec<(EffectParams, TrackedBuffer)>>,
    bindings: RefCell<Vec<BindingKey>>,
}

impl GroupCompositor {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let source = format!("{GROUP_WGSL}\n{}", crate::effects_blend::BLEND_WGSL);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Effect group shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Effect group resources"),
            entries: &[
                texture(0),
                texture(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<EffectParams>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline = group_pipeline(device, &layout, &shader, ["vs", "fs"], format);
        Self {
            layout,
            pipeline,
            format,
            shaders: RefCell::default(),
            parameters: RefCell::default(),
            bindings: RefCell::default(),
        }
    }

    /// The pipeline of the app's `effect`, compiled the first time; `None`
    /// when its source has an error.
    pub(crate) fn shader(
        &self,
        device: &wgpu::Device,
        effect: &ShaderEffect,
    ) -> Option<wgpu::RenderPipeline> {
        let shader = &effect.shader;
        let mut kept = self.shaders.borrow_mut();
        if let Some((_, _, pipeline)) = kept.iter().find(|(_, id, _)| *id == shader.id()) {
            return pipeline.clone();
        }
        kept.retain(|(source, ..)| source.strong_count() > 0);
        // The app's code goes first, so that an error names its own line.
        let source = format!("{}\n{SHADER_PRELUDE}", shader.wgsl());
        let (layout, format) = (&self.layout, self.format);
        let built = crate::ordered::with_pipeline_stack(move || {
            super::material::validated(device, || {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Component shader"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
                group_pipeline(device, layout, &module, ["iron_vs", "iron_fs"], format)
            })
            .map_err(|error| error.to_string())
        });
        let pipeline = match built {
            Ok(pipeline) => Some(pipeline),
            Err(why) => {
                shader.refuse(&why);
                None
            }
        };
        kept.push((shader.downgrade(), shader.id(), pipeline.clone()));
        pipeline
    }

    /// Encodes one pass: reads `layer` (and `backdrop` in the composite),
    /// writes `target` inside the region. Returns the uniform bytes and bind
    /// groups it had to create (zero on a cached pass).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        memory: &GpuMemoryTracker,
        layer: &wgpu::TextureView,
        backdrop: &wgpu::TextureView,
        target: &wgpu::TextureView,
        params: &EffectParams,
        shader: Option<&wgpu::RenderPipeline>,
    ) -> (u64, u64) {
        let mut created = (0, 0);
        let buffer = {
            let mut parameters = self.parameters.borrow_mut();
            if let Some((_, buffer)) = parameters.iter().find(|(p, _)| p == params) {
                buffer.clone()
            } else {
                let buffer = memory.create_buffer_init(
                    device,
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("Effect group parameters"),
                        contents: bytemuck::bytes_of(params),
                        usage: wgpu::BufferUsages::UNIFORM,
                    },
                );
                if parameters.len() == CACHE {
                    parameters.remove(0);
                }
                parameters.push((*params, buffer.clone()));
                created.0 = std::mem::size_of::<EffectParams>() as u64;
                buffer
            }
        };
        buffer.track(encoder);
        let bind_group = {
            let mut bindings = self.bindings.borrow_mut();
            let found = bindings.iter().find_map(|(a, b, u, g)| {
                (a == layer && b == backdrop && *u == *buffer).then(|| g.clone())
            });
            match found {
                Some(group) => group,
                None => {
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Effect group bindings"),
                        layout: &self.layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(layer),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(backdrop),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: buffer.as_entire_binding(),
                            },
                        ],
                    });
                    if bindings.len() == CACHE {
                        bindings.remove(0);
                    }
                    bindings.push((
                        layer.clone(),
                        backdrop.clone(),
                        (*buffer).clone(),
                        group.clone(),
                    ));
                    created.1 = 1;
                    group
                }
            }
        };
        let [x, y, w, h] = params.roi.map(|v| v as u32);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Effect group pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(shader.unwrap_or(&self.pipeline));
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_scissor_rect(x, y, w, h);
        pass.draw(0..3, 0..1);
        created
    }

    /// Forget bind groups that may reference replaced textures.
    pub(crate) fn clear_bindings(&self) {
        self.bindings.borrow_mut().clear();
    }
}

/// A full-screen triangle that replaces what the scissor lets through.
fn group_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    module: &wgpu::ShaderModule,
    [vertex, fragment]: [&str; 2],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Effect group layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Effect group pass"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: crate::cache_for_new_pipeline(device).as_ref(),
    })
}

/// What an app's shader is compiled with
/// ([`iron_engine_core::scene::shader_effect`]). The layout is that of the
/// other passes; its names start with `iron_` to leave the others to the app.
const SHADER_PRELUDE: &str = r#"
struct IronParams {
    roi: vec4<f32>,
    unused: array<vec4<f32>, 7>,
    box_x: vec4<f32>,
    box_y: vec4<f32>,
    area: vec4<f32>,
    unused_too: array<vec4<f32>, 2>,
    numbers: array<vec4<f32>, 4>,
    pixel_x: vec4<f32>,
    pixel_y: vec4<f32>,
    rest: array<vec4<f32>, 29>,
};
@group(0) @binding(0) var iron_layer: texture_2d<f32>;
@group(0) @binding(1) var iron_backdrop: texture_2d<f32>;
@group(0) @binding(2) var<uniform> iron_u: IronParams;

@vertex fn iron_vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

fn value(index: u32) -> f32 {
    let i = min(index, 15u);
    return iron_u.numbers[i / 4u][i % 4u];
}

fn box_size() -> vec2<f32> { return iron_u.area.zw; }

fn iron_texel(at: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(iron_u.roi.zw);
    if (any(at < vec2<i32>(0)) || any(at >= size)) { return vec4<f32>(0.0); }
    return textureLoad(iron_layer, at, 0);
}

fn layer(at: vec2<f32>) -> vec4<f32> {
    let place = vec3<f32>(at, 1.0);
    let pixel = vec2<f32>(dot(iron_u.pixel_x.xyz, place), dot(iron_u.pixel_y.xyz, place));
    let p = pixel - iron_u.roi.xy - vec2<f32>(0.5);
    let base = floor(p);
    let t = p - base;
    let i = vec2<i32>(clamp(base, vec2<f32>(-2.0), iron_u.roi.zw));
    let top = mix(iron_texel(i), iron_texel(i + vec2<i32>(1, 0)), t.x);
    let bottom = mix(iron_texel(i + vec2<i32>(0, 1)), iron_texel(i + vec2<i32>(1, 1)), t.x);
    return mix(top, bottom, t.y);
}

@fragment fn iron_fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec3<f32>(position.xy, 1.0);
    let at = vec2<f32>(dot(iron_u.box_x.xyz, pixel), dot(iron_u.box_y.xyz, pixel));
    return effect(at);
}
"#;

/// WGSL of the group passes; `blend_px` comes from `effects_blend`.
const GROUP_WGSL: &str = r#"
struct Params {
    roi: vec4<f32>,
    mode: vec4<f32>,
    blur: vec4<f32>,
    matrix: array<vec4<f32>, 5>,
    inverse_x: vec4<f32>,
    inverse_y: vec4<f32>,
    mask_rect: vec4<f32>,
    mask_radii: vec4<f32>,
    poly_info: vec4<f32>,
    poly: array<vec4<f32>, 32>,
    source_x: vec4<f32>,
    source_y: vec4<f32>,
    source_w: vec4<f32>,
};
@group(0) @binding(0) var layer: texture_2d<f32>;
@group(0) @binding(1) var backdrop: texture_2d<f32>;
@group(0) @binding(2) var<uniform> u: Params;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

// Layer texel at region-relative `at`; transparent outside the region.
fn layer_at(at: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(u.roi.zw);
    if (any(at < vec2<i32>(0)) || any(at >= size)) { return vec4<f32>(0.0); }
    return textureLoad(layer, at, 0);
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}
// Linear premultiplied <-> sRGB premultiplied.
fn premul_srgb(p: vec4<f32>) -> vec4<f32> {
    if (p.a <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(to_srgb(p.rgb / p.a) * p.a, p.a);
}
fn premul_linear(p: vec4<f32>) -> vec4<f32> {
    if (p.a <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(to_linear(p.rgb / p.a) * p.a, p.a);
}

fn color_matrix(p: vec4<f32>) -> vec4<f32> {
    // Straight sRGB in, like ColorMatrix::apply on the Canvas bytes.
    var c = vec4<f32>(0.0, 0.0, 0.0, p.a);
    if (p.a > 0.0) { c = vec4<f32>(to_srgb(p.rgb / p.a), p.a); }
    var o: array<f32, 4>;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let base = i * 5u;
        var v = 0.0;
        for (var j = 0u; j < 5u; j = j + 1u) {
            let k = base + j;
            let m = u.matrix[k / 4u][k % 4u];
            if (j < 4u) { v = v + m * c[j]; } else { v = v + m; }
        }
        o[i] = clamp(v, 0.0, 1.0);
    }
    return vec4<f32>(to_linear(vec3<f32>(o[0], o[1], o[2])) * o[3], o[3]);
}

fn blur(at: vec2<i32>, axis: vec2<i32>) -> vec4<f32> {
    let sigma = max(u.blur.x, 1e-3);
    let step = i32(u.blur.y);
    let taps = i32(u.blur.z);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = -taps; k <= taps; k = k + 1) {
        let d = f32(k * step);
        let w = exp(-(d * d) / (2.0 * sigma * sigma));
        sum = sum + layer_at(at + axis * (k * step)) * w;
        total = total + w;
    }
    return sum / max(total, 1e-6);
}

fn sd_round_rect(p: vec2<f32>, half: vec2<f32>, r4: vec4<f32>) -> f32 {
    var r = r4.x;
    if (p.x > 0.0) {
        if (p.y > 0.0) { r = r4.z; } else { r = r4.y; }
    } else {
        if (p.y > 0.0) { r = r4.w; } else { r = r4.x; }
    }
    r = clamp(r, 0.0, max(0.0, min(half.x, half.y)));
    let q = abs(p) - half + vec2<f32>(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0))) - r;
}

fn sd_ellipse(p: vec2<f32>, radii: vec2<f32>) -> f32 {
    let r = max(radii, vec2<f32>(1e-4));
    let k0 = length(p / r);
    let k1 = length(p / (r * r));
    if (k1 <= 1e-6) { return -min(r.x, r.y); }
    return k0 * (k0 - 1.0) / k1;
}

fn poly_point(i: u32) -> vec2<f32> {
    let v = u.poly[i / 2u];
    if ((i % 2u) == 0u) { return v.xy; }
    return v.zw;
}

// Signed distance to the polygon ("non-zero" inside is negative).
fn sd_polygon(p: vec2<f32>) -> f32 {
    let n = u32(u.poly_info.x);
    if (n < 3u) { return 1e9; }
    var best = 1e9;
    var wind = 0;
    for (var i = 0u; i < n; i = i + 1u) {
        let a = poly_point(i);
        let b = poly_point((i + 1u) % n);
        let e = b - a;
        let w = p - a;
        let t = clamp(dot(w, e) / max(dot(e, e), 1e-12), 0.0, 1.0);
        best = min(best, length(w - e * t));
        let side = e.x * w.y - w.x * e.y;
        if (a.y <= p.y) {
            if (b.y > p.y && side > 0.0) { wind = wind + 1; }
        } else if (b.y <= p.y && side < 0.0) {
            wind = wind - 1;
        }
    }
    if (wind != 0) { return -best; }
    return best;
}

fn mask_coverage(pixel: vec2<f32>) -> f32 {
    let kind = u32(u.mode.w);
    if (kind == 0u) { return 1.0; }
    let world = vec3<f32>(pixel, 1.0);
    let local = vec2<f32>(dot(u.inverse_x.xyz, world), dot(u.inverse_y.xyz, world));
    let half = u.mask_rect.zw * 0.5;
    var d = 1e9;
    if (kind == 1u) {
        d = sd_round_rect(local - half, half, u.mask_radii);
    } else if (kind == 2u) {
        d = sd_ellipse(local - half, half);
    } else {
        d = sd_polygon(local);
    }
    return clamp(0.5 - d / max(u.blur.w, 1e-4), 0.0, 1.0);
}

// The layer between four texels.
fn layer_between(pixel: vec2<f32>) -> vec4<f32> {
    let p = pixel - u.roi.xy - vec2<f32>(0.5);
    let base = floor(p);
    let t = p - base;
    let at = vec2<i32>(base);
    let top = mix(layer_at(at), layer_at(at + vec2<i32>(1, 0)), t.x);
    let bottom = mix(layer_at(at + vec2<i32>(0, 1)), layer_at(at + vec2<i32>(1, 1)), t.x);
    return mix(top, bottom, t.y);
}

// Place in the flat layer (xy) of a pixel of the group in perspective; z is
// not positive behind the viewer.
fn flat_place(pixel: vec2<f32>) -> vec3<f32> {
    let p = vec3<f32>(pixel, 1.0);
    let w = dot(u.source_w.xyz, p);
    return vec3<f32>(vec2<f32>(dot(u.source_x.xyz, p), dot(u.source_y.xyz, p)) / max(w, 1e-6), w);
}

// The finished layer under its mask. In perspective, the mean of as many
// samples as the pixel covers of the layer, up to 5 x 5.
fn masked_layer(pixel: vec2<f32>) -> vec4<f32> {
    if (u.source_w.w < 0.5) {
        return layer_at(vec2<i32>(pixel - u.roi.xy)) * mask_coverage(pixel);
    }
    let here = flat_place(pixel);
    let right = flat_place(pixel + vec2<f32>(1.0, 0.0));
    let below = flat_place(pixel + vec2<f32>(0.0, 1.0));
    let reach = max(distance(right.xy, here.xy), distance(below.xy, here.xy));
    let count = i32(clamp(ceil(reach - 0.25), 1.0, 5.0));
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < count; j = j + 1) {
        for (var i = 0; i < count; i = i + 1) {
            let offset = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(count) - 0.5;
            let at = flat_place(pixel + offset);
            if (at.z > 1e-6) { sum = sum + layer_between(at.xy) * mask_coverage(at.xy); }
        }
    }
    return sum / f32(count * count);
}

@fragment fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy - u.roi.xy);
    let mode = u32(u.mode.x);
    if (mode == 0u) { return color_matrix(layer_at(at)); }
    if (mode == 1u) { return blur(at, vec2<i32>(1, 0)); }
    if (mode == 2u) { return blur(at, vec2<i32>(0, 1)); }
    let source = masked_layer(position.xy) * clamp(u.mode.z, 0.0, 1.0);
    let below = textureLoad(backdrop, at, 0);
    let blend = u32(u.mode.y);
    if (blend == 3u) {
        // Source-over in the scene's linear space, like every other draw.
        return source + below * (1.0 - source.a);
    }
    // Other modes in sRGB, like the Canvas and CSS.
    return premul_linear(blend_px(premul_srgb(source), premul_srgb(below), blend, 1.0));
}
"#;

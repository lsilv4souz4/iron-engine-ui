//! The CPU half of the ordered renderer: the paint tree as a flat list, the
//! pixels each step touches, and the values the shaders read. It follows
//! `iron-gpu-wgpu` (`ordered.rs`, `damage.rs`, `vector_pipeline.rs`,
//! `group_effects.rs`, `material.rs`), where these parts are private.
#![allow(clippy::indexing_slicing)] // Fixed-size uniform arrays, indices bounded by `take`.

use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::material::{MaterialStyle, MaterialUnion, DETAIL_ROWS};
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::transform::{Affine2, TransformClip};
use iron_engine_core::scene::vector::{
    clip_polygon, stroke_runs, tessellate_fill_rule, StrokeStyle, VectorItem, VectorPaint,
    VectorScene, MAX_CLIP_POINTS, MAX_STOPS,
};
use iron_engine_core::scene::{BoxMask, CanvasColor, ColorMatrix, GroupEffects, Projective2};

/// Deepest clip stack the shaders hold.
pub const MAX_CLIPS: usize = 32;

/// One step of the flat scene.
pub enum Op<'a> {
    /// Shapes and text in the window's own space.
    Layer(crate::Layer<'a>),
    Draw(&'a PaintCommand, Affine2, Vec<TransformClip>),
    BeginOpacity(f32),
    EndOpacity,
    BeginEffects(Group<'a>),
    EndEffects,
}

/// An effect group: its effects, its box and the state where it was opened.
pub struct Group<'a> {
    pub effects: &'a GroupEffects,
    pub rect: LayoutRect,
    pub matrix: Affine2,
    pub clips: Vec<TransformClip>,
}

/// The paint tree as painter-ordered steps, with absolute matrices and clips.
pub fn flatten<'a>(
    commands: &'a [PaintCommand],
    matrix: Affine2,
    clips: &[TransformClip],
    out: &mut Vec<Op<'a>>,
) {
    for command in commands {
        match command {
            PaintCommand::ScopedPaint {
                matrix: local,
                clips: local_clips,
                ..
            } => {
                let next = local.then(matrix);
                if next.inverse().is_none() || clips.len() + local_clips.len() > MAX_CLIPS {
                    continue;
                }
                let mut clips = clips.to_vec();
                clips.extend(local_clips.iter().map(|c| TransformClip {
                    rect: c.rect,
                    transform: c.transform.then(matrix),
                }));
                out.push(Op::Draw(command, next, clips));
            }
            PaintCommand::Transform {
                matrix: local,
                clip,
                opacity,
                commands,
            } => {
                let next = local.then(matrix);
                let opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if next.inverse().is_none() || clips.len() >= MAX_CLIPS || opacity == 0.0 {
                    continue;
                }
                let mut clips = clips.to_vec();
                clips.push(TransformClip {
                    rect: *clip,
                    transform: matrix,
                });
                if opacity < 1.0 {
                    out.push(Op::BeginOpacity(opacity));
                }
                flatten(commands, next, &clips, out);
                if opacity < 1.0 {
                    out.push(Op::EndOpacity);
                }
            }
            PaintCommand::Effects {
                rect,
                effects,
                commands,
            } => {
                if effects.is_hidden() {
                    continue;
                }
                if effects.is_identity() {
                    flatten(commands, matrix, clips, out);
                    continue;
                }
                out.push(Op::BeginEffects(Group {
                    effects,
                    rect: *rect,
                    matrix,
                    clips: clips.to_vec(),
                }));
                flatten(commands, matrix, clips, out);
                out.push(Op::EndEffects);
            }
            _ => out.push(Op::Draw(command, matrix, clips.to_vec())),
        }
    }
}

/// The physical pixels each step may write, rounded outwards (a group: its
/// contents plus the blur halo, inside its clips and mask).
pub fn bounds(ops: &[Op<'_>], viewport: LayoutRect, scale: f32) -> Vec<LayoutRect> {
    let mut bounds = vec![LayoutRect::default(); ops.len()];
    let mut groups: Vec<(usize, LayoutRect)> = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        match op {
            Op::Layer(_) => bounds[index] = viewport,
            Op::Draw(command, matrix, clips) => {
                let on_screen = |r| transformed(r, *matrix, clips, viewport, scale);
                bounds[index] = match command {
                    PaintCommand::Paint { primitives, text }
                    | PaintCommand::ScopedPaint {
                        primitives, text, ..
                    } => {
                        let shapes = primitives.iter().map(|p| match primitive_area(p) {
                            Some(area) => on_screen(area),
                            None => viewport,
                        });
                        let runs = text.iter().map(|t| {
                            let [x, y, w, h] = t.clip_bounds;
                            on_screen(LayoutRect::new(x, y, w, h))
                        });
                        shapes.chain(runs).fold(LayoutRect::default(), union)
                    }
                    PaintCommand::Material {
                        rect, clip, style, ..
                    } => {
                        let mut all = clips.clone();
                        all.push(TransformClip {
                            rect: *clip,
                            transform: *matrix,
                        });
                        transformed(
                            style.painted_rect(*rect, 1.0),
                            *matrix,
                            &all,
                            viewport,
                            scale,
                        )
                    }
                    PaintCommand::ExternalTexture { .. } => on_screen(command.texture_area()),
                    PaintCommand::Vector { .. } => on_screen(command.vector_area()),
                    PaintCommand::Transform { .. } | PaintCommand::Effects { .. } => {
                        LayoutRect::default()
                    }
                };
                if let Some((_, bound)) = groups.last_mut() {
                    *bound = union(*bound, bounds[index]);
                }
            }
            Op::BeginOpacity(_) | Op::BeginEffects(_) => {
                groups.push((index, LayoutRect::default()));
            }
            Op::EndOpacity | Op::EndEffects => {
                let Some((start, mut bound)) = groups.pop() else {
                    continue;
                };
                if let Some(Op::BeginEffects(group)) = ops.get(start) {
                    bound = group_area(group, bound, viewport, scale);
                }
                bounds[start] = bound;
                bounds[index] = bound;
                if let Some((_, parent)) = groups.last_mut() {
                    *parent = union(*parent, bound);
                }
            }
        }
    }
    bounds
}

fn group_area(
    group: &Group<'_>,
    contents: LayoutRect,
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    let halo = group.effects.extent() * scale * group.matrix.max_scale();
    let halo = if halo.is_finite() {
        halo.ceil().min(4096.0)
    } else {
        4096.0
    };
    let logical = LayoutRect::new(0.0, 0.0, viewport.width / scale, viewport.height / scale);
    let clip = transformed(logical, Affine2::IDENTITY, &group.clips, viewport, scale);
    let mut area = clip;
    if let Some(mask) = &group.effects.mask {
        let local = match mask {
            BoxMask::Path(points) => {
                let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for [x, y] in points.iter() {
                    lo = [lo[0].min(*x), lo[1].min(*y)];
                    hi = [hi[0].max(*x), hi[1].max(*y)];
                }
                if points.is_empty() {
                    LayoutRect::default()
                } else {
                    let (x, y) = (group.rect.x + lo[0], group.rect.y + lo[1]);
                    LayoutRect::new(x, y, hi[0] - lo[0], hi[1] - lo[1])
                }
            }
            _ => group.rect,
        };
        let mask = transformed(local, group.matrix, &group.clips, viewport, scale);
        area = area.intersect(mask);
    }
    let flat = integer_rect(expand(contents, halo).intersect(area), viewport);
    match group.effects.pixel_projection(group.matrix, scale) {
        Some(projection) if !flat.is_empty() => {
            // Drawn flat and then where it is seen: the group needs both.
            let seen = projection
                .bounds(flat)
                .map_or(clip, |r| expand(r, 2.0).intersect(clip));
            integer_rect(union(flat, seen), viewport)
        }
        _ => flat,
    }
}

/// What the vertex shader covers for `p`, shadows included; `None` when the
/// numbers are not usable and the whole viewport must be assumed.
fn primitive_area(p: &GpuPrimitiveInstance) -> Option<LayoutRect> {
    let [x, y, w, h] = p.bounds;
    let [cx, cy, cw, ch] = p.clip_bounds;
    let (rect, clip) = (LayoutRect::new(x, y, w, h), LayoutRect::new(cx, cy, cw, ch));
    let margin = p.shadow_margin();
    let usable = finite(rect) && finite(clip) && margin.is_finite();
    (usable && w >= 0.0 && h >= 0.0 && margin >= 0.0).then(|| expand(rect, margin).intersect(clip))
}

fn union(a: LayoutRect, b: LayoutRect) -> LayoutRect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    LayoutRect::new(x, y, right - x, bottom - y)
}

pub fn finite(rect: LayoutRect) -> bool {
    rect.to_array().iter().all(|v| v.is_finite())
}

fn expand(r: LayoutRect, pad: f32) -> LayoutRect {
    if r.is_empty() {
        return r;
    }
    LayoutRect::new(
        r.x - pad,
        r.y - pad,
        r.width + 2.0 * pad,
        r.height + 2.0 * pad,
    )
}

fn integer_rect(r: LayoutRect, viewport: LayoutRect) -> LayoutRect {
    let r = r.intersect(viewport);
    if r.is_empty() {
        return LayoutRect::default();
    }
    let (x, y) = (r.x.floor(), r.y.floor());
    LayoutRect::new(
        x,
        y,
        (r.x + r.width).ceil() - x,
        (r.y + r.height).ceil() - y,
    )
    .intersect(viewport)
}

fn transformed(
    r: LayoutRect,
    matrix: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    if !finite(r) || !matrix.0.iter().all(|v| v.is_finite()) {
        return viewport;
    }
    if r.is_empty() {
        return LayoutRect::default();
    }
    let mut result = matrix.bounds(r);
    for clip in clips {
        if !finite(clip.rect) || clip.transform.inverse().is_none() {
            return viewport;
        }
        result = result.intersect(clip.transform.bounds(clip.rect));
    }
    if !finite(result) {
        return viewport;
    }
    let [x, y, w, h] = result.to_array().map(|v| v * scale);
    integer_rect(expand(LayoutRect::new(x, y, w, h), 2.0), viewport)
}

/// The rows of an affine matrix as the shaders read them.
fn rows(matrix: Affine2) -> [f32; 8] {
    let [a, b, c, d, x, y] = matrix.0;
    [a, c, x, 0.0, b, d, y, 0.0]
}

/// The clip count and the 32 clip slots.
fn clip_uniforms(clips: &[TransformClip], out: &mut Vec<f32>) {
    let end = out.len() + 4 + MAX_CLIPS * 12;
    out.extend([clips.len().min(MAX_CLIPS) as f32, 0.0, 0.0, 0.0]);
    for clip in clips.iter().take(MAX_CLIPS) {
        out.extend(rows(clip.transform.inverse().unwrap_or(Affine2::IDENTITY)));
        out.extend(clip.rect.to_array());
    }
    out.resize(end, 0.0);
}

/// `PrimitiveUniforms`: viewport, scale, matrix and clips (1600 bytes).
pub fn scene_uniforms(
    size: [u32; 2],
    scale: f32,
    matrix: Affine2,
    clips: &[TransformClip],
) -> Vec<f32> {
    let mut out = Vec::with_capacity(400);
    out.extend([size[0] as f32, size[1] as f32, scale, 0.0]);
    out.extend(rows(matrix));
    clip_uniforms(clips, &mut out);
    out
}

/// `Params` of the material shader, in its field order (1952 bytes).
pub struct MaterialParams {
    pub bounds: [f32; 4],
    pub crop: [f32; 4],
    pub tint: [f32; 4],
    /// `[mode, corner radius or opacity, corner geometry, saturation]`.
    pub settings: [f32; 4],
    pub extra: [f32; 4],
    pub glass: [[f32; 4]; 3],
    pub border: [f32; 4],
    pub detail: [[f32; 4]; DETAIL_ROWS],
    pub inverse: Affine2,
    pub local_clip: [f32; 4],
    pub clips: Vec<TransformClip>,
}

impl MaterialParams {
    /// The group opacity pass over `region`.
    pub fn opacity(region: [u32; 4], opacity: f32) -> Self {
        Self {
            bounds: [0.0; 4],
            crop: region.map(|v| v as f32),
            tint: [0.0; 4],
            settings: [4.0, opacity, 0.0, 0.0],
            extra: [0.0; 4],
            glass: [[0.0; 4]; 3],
            border: [0.0; 4],
            detail: [[0.0; 4]; DETAIL_ROWS],
            inverse: Affine2::IDENTITY,
            local_clip: [0.0; 4],
            clips: Vec::new(),
        }
    }

    pub fn floats(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(488);
        for part in [self.bounds, self.crop, self.tint, self.settings, self.extra] {
            out.extend(part);
        }
        out.extend(self.glass.iter().flatten());
        out.extend(self.border);
        out.extend(self.detail.iter().flatten());
        out.extend(rows(self.inverse));
        out.extend(self.local_clip);
        clip_uniforms(&self.clips, &mut out);
        out
    }
}

/// A material ready to draw: the pixels it writes, the backdrop it reads and
/// how many times the backdrop is halved to blur it.
pub struct MaterialPlan {
    pub write: [u32; 4],
    pub read: [u32; 4],
    pub levels: usize,
    pub params: MaterialParams,
    /// The opaque color that replaces the backdrop (reduced transparency).
    pub fallback: Option<[f32; 3]>,
}

/// `None` when nothing of the material is on the screen.
pub fn material(
    size: [u32; 2],
    scale: f32,
    (rect, clip, style, union): (
        LayoutRect,
        LayoutRect,
        MaterialStyle,
        Option<&MaterialUnion>,
    ),
    matrix: Affine2,
    clips: &[TransformClip],
) -> Option<MaterialPlan> {
    let grow = |r: LayoutRect| {
        let [x, y, w, h] = r.to_array().map(|v| v * scale);
        LayoutRect::new(x, y, w, h)
    };
    let physical = |mut m: Affine2| {
        m.0[4] *= scale;
        m.0[5] *= scale;
        m
    };
    let (rect, clip, matrix) = (grow(rect), grow(clip), physical(matrix));
    if clip.width <= 0.0 || clip.height <= 0.0 {
        return None;
    }
    let clips: Vec<TransformClip> = clips
        .iter()
        .map(|c| TransformClip {
            rect: grow(c.rect),
            transform: physical(c.transform),
        })
        .collect();
    let mut area = matrix
        .bounds(style.painted_rect(rect, scale))
        .intersect(matrix.bounds(clip));
    for c in &clips {
        area = area.intersect(c.transform.bounds(c.rect));
    }
    let [width, height] = size;
    let pixel = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let (left, top) = (pixel(area.x.floor(), width), pixel(area.y.floor(), height));
    let right = pixel((area.x + area.width).ceil(), width);
    let bottom = pixel((area.y + area.height).ceil(), height);
    if left >= right || top >= bottom {
        return None;
    }
    let reduced = style.reduced_transparency;
    let radius = if reduced {
        0.0
    } else {
        (style.radius * scale).min(512.0)
    };
    let levels = if radius < 0.5 {
        0
    } else {
        ((radius + 1.0).log2().ceil() as usize).clamp(1, 6)
    };
    let write = [left, top, right - left, bottom - top];
    let read = style.backdrop_area(matrix.bounds(rect), write, size, scale);
    let glass = style.glass;
    Some(MaterialPlan {
        write,
        read,
        levels,
        fallback: reduced.then_some(style.fallback),
        params: MaterialParams {
            bounds: rect.to_array(),
            crop: read.map(|v| v as f32),
            tint: style.tint,
            settings: [
                0.0,
                style.corner_radius * scale,
                style.corner_flag(rect, scale),
                style.saturation,
            ],
            extra: [
                (style.refraction * scale).min(64.0),
                (style.border_width * scale).min(64.0),
                0.0,
                0.0,
            ],
            glass: [
                [
                    (glass.lens * scale).min(256.0),
                    glass.specular,
                    glass.light_angle.to_radians(),
                    glass.adaptive,
                ],
                [
                    glass.dim,
                    glass.glow,
                    rect.x + glass.glow_center[0] * scale,
                    rect.y + glass.glow_center[1] * scale,
                ],
                [
                    0.0,
                    glass.luminance_range[0],
                    glass.luminance_range[1],
                    scale,
                ],
            ],
            border: style.border_color,
            detail: style.detail_uniforms(rect, scale, union),
            inverse: matrix.inverse()?,
            local_clip: clip.to_array(),
            clips,
        },
    })
}

/// The passes that close an effect group, in order (720 bytes each).
pub fn group_passes(group: &Group<'_>, region: [u32; 4], scale: f32) -> Vec<Vec<f32>> {
    const COLOR: f32 = 0.0;
    const BLUR_X: f32 = 1.0;
    const BLUR_Y: f32 = 2.0;
    const COMPOSITE: f32 = 3.0;
    const MAX_TAPS: f32 = 48.0;
    // roi, mode, blur, color matrix (5), inverse (2), mask rect, mask radii,
    // polygon count, polygon (32), perspective (3).
    let pass = |mode: f32| {
        let mut p = vec![0.0f32; 192];
        p[0..4].copy_from_slice(&region.map(|v| v as f32));
        p[4] = mode;
        p[6] = 1.0;
        p[32..40].copy_from_slice(&rows(Affine2::IDENTITY));
        p
    };
    let color = |matrix: &ColorMatrix| {
        let mut p = pass(COLOR);
        p[12..32].copy_from_slice(&matrix.0);
        p
    };
    let blur = |mode: f32, sigma: f32| {
        let mut p = pass(mode);
        let reach = (3.0 * sigma).ceil().max(1.0);
        let step = (reach / MAX_TAPS).ceil().max(1.0);
        p[8..11].copy_from_slice(&[sigma, step, (reach / step).ceil()]);
        p
    };
    let px = scale * group.matrix.max_scale();
    let mut passes = Vec::new();
    for filter in &group.effects.filters {
        if let Some(matrix) = filter.color_matrix() {
            passes.push(color(&matrix));
            continue;
        }
        let sigma = filter.blur_sigma() * px;
        if sigma.is_finite() && sigma >= 0.1 {
            passes.push(blur(BLUR_X, sigma));
            passes.push(blur(BLUR_Y, sigma));
        }
    }
    let mut last = pass(COMPOSITE);
    last[5] = group.effects.blend.code() as f32;
    last[6] = group.effects.clamped_opacity();
    let to_box = Affine2::translation(group.rect.x, group.rect.y)
        .then(group.matrix)
        .then(Affine2::scale(scale, scale));
    if let (Some(mask), Some(inverse)) = (&group.effects.mask, to_box.inverse()) {
        last[7] = mask.shader_kind() as f32;
        last[11] = 1.0 / px.max(1e-3);
        last[32..40].copy_from_slice(&rows(inverse));
        last[42..44].copy_from_slice(&[group.rect.width, group.rect.height]);
        match mask {
            BoxMask::RoundedRect(radii) => last[44..48].copy_from_slice(&radii.to_array()),
            BoxMask::Ellipse => {}
            BoxMask::Path(points) => {
                last[48] = points.len().min(64) as f32;
                let cells = last[52..180].iter_mut();
                for (cell, value) in cells.zip(points.iter().flatten()) {
                    *cell = *value;
                }
            }
        }
    }
    let back = group
        .effects
        .pixel_projection(group.matrix, scale)
        .and_then(Projective2::inverse);
    if let Some(Projective2(rows)) = back {
        for (slot, [a, b, c]) in last[180..].as_chunks_mut::<4>().0.iter_mut().zip(rows) {
            *slot = [a, b, c, 1.0];
        }
    }
    passes.push(last);
    passes
}

/// `TextureUniforms` after the scene part; `None` when nothing is visible.
pub fn texture_uniforms(command: &PaintCommand) -> Option<[f32; 24]> {
    let PaintCommand::ExternalTexture {
        rect,
        uv,
        shape,
        radii,
        opacity,
        ..
    } = command
    else {
        return None;
    };
    let quad = command.texture_area();
    let mut out = [0.0; 24];
    let parts = [
        quad.to_array(),
        rect.to_array(),
        *uv,
        shape.to_array(),
        *radii,
        [opacity.min(1.0), 0.0, 0.0, 0.0],
    ];
    for (slot, value) in out.iter_mut().zip(parts.iter().flatten()) {
        *slot = *value;
    }
    let usable = out.iter().all(|v| v.is_finite()) && opacity.is_finite() && *opacity > 0.0;
    (usable && !quad.is_empty()).then_some(out)
}

/// `VectorParams` (816 bytes, after the scene part of the uniforms).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VectorParams {
    pub inverse: [f32; 8],
    /// `[paint kind, stops, opacity, point shape]`.
    pub paint: [f32; 4],
    paint_geo: [f32; 4],
    stop_offsets: [f32; 8],
    stop_colors: [[f32; 4]; 8],
    /// `[half width in pixels, cap, join, miter limit]`.
    pub stroke: [f32; 4],
    dash_info: [f32; 4],
    dash: [f32; 8],
    poly_info: [f32; 4],
    poly: [f32; 128],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VectorKind {
    Fill,
    Stroke,
    Points,
    Rects,
    Segments,
    Mesh,
}

/// One item of a vector scene: ranges `(first byte, vertices or instances)`.
pub struct VectorDraw {
    pub kind: VectorKind,
    pub ranges: Vec<(u32, u32)>,
    pub params: VectorParams,
    /// Width in dp of strokes and segments (the half width depends on scale).
    pub width: f32,
    pub clip: Option<LayoutRect>,
}

impl VectorParams {
    fn new() -> Self {
        Self {
            inverse: [0.0; 8],
            paint: [0.0, 1.0, 1.0, 0.0],
            paint_geo: [0.0; 4],
            stop_offsets: [0.0; 8],
            stop_colors: [[0.0; 4]; 8],
            stroke: [0.0, 0.0, 0.0, 4.0],
            dash_info: [0.0; 4],
            dash: [0.0; 8],
            poly_info: [0.0; 4],
            poly: [0.0; 128],
        }
    }

    fn set_paint(&mut self, paint: &VectorPaint) {
        let stops = paint.stops();
        self.paint[0] = paint.code() as f32;
        self.paint[1] = stops.len().min(MAX_STOPS) as f32;
        self.paint_geo = paint.geometry();
        for (i, s) in stops.iter().take(MAX_STOPS).enumerate() {
            self.stop_offsets[i] = s.offset;
            let c = s.color;
            self.stop_colors[i] = [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0);
        }
    }

    fn set_stroke(&mut self, style: &StrokeStyle) {
        self.stroke = [
            0.0,
            style.cap.code() as f32,
            style.join.code() as f32,
            style.miter(),
        ];
        if let Some(dash) = style.dash_pattern() {
            self.dash_info = [dash.len as f32, dash.total, dash.offset, 0.0];
            for (slot, value) in self.dash.iter_mut().zip(dash.pattern.iter()) {
                *slot = *value;
            }
        }
    }

    /// The scene uniforms with these parameters after them.
    pub fn after(&self, mut scene: Vec<f32>) -> Vec<f32> {
        scene.extend(self.inverse);
        scene.extend(self.paint);
        scene.extend(self.paint_geo);
        scene.extend(self.stop_offsets);
        scene.extend(self.stop_colors.iter().flatten());
        scene.extend(self.stroke);
        scene.extend(self.dash_info);
        scene.extend(self.dash);
        scene.extend(self.poly_info);
        scene.extend(self.poly);
        scene
    }
}

fn push(data: &mut Vec<u32>, values: &[f32]) {
    data.extend(values.iter().map(|v| v.to_bits()));
}

/// The geometry of `scene` as one vertex buffer, and its items. Scenes with
/// canvas layers, clips, images or patterns (`has_effects`) are not covered.
pub fn vector_scene(scene: &VectorScene) -> (Vec<u32>, Vec<VectorDraw>) {
    let color = |c: CanvasColor| u32::from_le_bytes([c.r, c.g, c.b, c.a]);
    let mut data: Vec<u32> = Vec::new();
    let mut draws = Vec::with_capacity(scene.draws().len());
    for item in scene.draws() {
        let mut params = VectorParams::new();
        let mut width = 0.0;
        let mut ranges = Vec::new();
        let at = data.len() as u32 * 4;
        let even_odd = matches!(item.item, VectorItem::FillEvenOdd { .. });
        let kind = match &item.item {
            VectorItem::Fill { path, paint } | VectorItem::FillEvenOdd { path, paint } => {
                params.set_paint(paint);
                let vertices = tessellate_fill_rule(path, even_odd);
                for v in &vertices {
                    push(&mut data, &v.pos);
                    push(&mut data, &v.extrude);
                    push(&mut data, &[v.alpha]);
                    push(&mut data, &v.lo);
                    push(&mut data, &v.hi);
                }
                ranges.push((at, vertices.len() as u32));
                VectorKind::Fill
            }
            VectorItem::Stroke { path, style, paint } => {
                params.set_paint(paint);
                params.set_stroke(style);
                width = style.width;
                let mut at = at;
                for run in stroke_runs(path) {
                    for v in &run {
                        push(&mut data, v);
                    }
                    ranges.push((at, run.len().saturating_sub(3) as u32));
                    at += run.len() as u32 * 12;
                }
                VectorKind::Stroke
            }
            VectorItem::Points { shape, points } => {
                params.paint[3] = shape.code() as f32;
                for p in points {
                    push(&mut data, &[p.x, p.y, p.radius]);
                    data.push(color(p.color));
                }
                ranges.push((at, points.len() as u32));
                VectorKind::Points
            }
            VectorItem::Rects { rects } => {
                for r in rects {
                    push(&mut data, &r.rect.to_array());
                    data.push(color(r.color));
                    push(&mut data, &[r.radius]);
                }
                ranges.push((at, rects.len() as u32));
                VectorKind::Rects
            }
            VectorItem::Segments {
                width: w,
                cap,
                segments,
            } => {
                width = *w;
                params.stroke[1] = cap.code() as f32;
                for s in segments {
                    push(&mut data, &[s.a.0, s.a.1, s.b.0, s.b.1]);
                    data.push(color(s.color));
                }
                ranges.push((at, segments.len() as u32));
                VectorKind::Segments
            }
            VectorItem::Mesh { vertices } => {
                for v in vertices {
                    push(&mut data, &[v.x, v.y]);
                    data.push(color(v.color));
                }
                ranges.push((at, (vertices.len() / 3 * 3) as u32));
                VectorKind::Mesh
            }
            _ => continue,
        };
        if let Some(path) = &item.clip_path {
            let points = clip_polygon(path);
            params.poly_info[0] = points.len().min(MAX_CLIP_POINTS) as f32;
            for (slot, value) in params.poly.iter_mut().zip(points.iter().flatten()) {
                *slot = *value;
            }
        }
        ranges.retain(|r| r.1 > 0);
        draws.push(VectorDraw {
            kind,
            ranges,
            params,
            width,
            clip: item.clip,
        });
    }
    (data, draws)
}

/// The uniforms of one vector item, or `None` when it draws nothing.
pub fn vector_uniforms(
    draw: &VectorDraw,
    size: [u32; 2],
    scale: f32,
    local: Affine2,
    base: &[TransformClip],
    opacity: f32,
) -> Option<Vec<f32>> {
    let mut clips = base.to_vec();
    clips.extend(draw.clip.map(|rect| TransformClip {
        rect,
        transform: local,
    }));
    if clips.len() > MAX_CLIPS || draw.ranges.is_empty() {
        return None;
    }
    let mut params = draw.params;
    params.inverse = rows(local.inverse()?);
    params.paint[2] = opacity.min(1.0);
    if matches!(draw.kind, VectorKind::Stroke | VectorKind::Segments) {
        params.stroke[0] = StrokeStyle::new(draw.width).half_width_px(scale);
        if params.stroke[0] <= 0.0 {
            return None;
        }
    }
    Some(params.after(scene_uniforms(size, scale, local, &clips)))
}

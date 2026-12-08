#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Conservative physical damage and backdrop dependency closure.
//!
//! The retained scene is a digest, not a copy.
//! Each flattened op keeps a 64-bit structural hash of its payload (every
//! primitive byte, text string, color, clip and icon path, plus its matrix
//! and clip stack) and the physical bounds of every primitive and text run,
//! computed once when the frame is planned. A frame equal to the previous
//! one is recognized by comparing hashes instead of the full command tree,
//! and nothing is cloned for the cache. Two different payloads that collide
//! in 64 bits would be treated as unchanged; that is the accepted trade-off.
use super::{
    Affine2, GpuPrimitiveInstance, MaterialStyle, PaintCommand, TransformClip, ordered::OrderedOp,
};
use iron_engine_core::{core::widget::TextDrawCommand, layout::LayoutRect};
use std::hash::{Hash, Hasher};

/// Word-at-a-time multiply-rotate hash (no external crate). Each step is a
/// bijection of the input word for a fixed state, so a change confined to a
/// single 8-byte word always changes the result. Bulk bytes run on two
/// independent lanes (even/odd words) for instruction-level parallelism.
#[derive(Debug, Default)]
pub(super) struct SceneHasher(u64, u64);
const K: u64 = 0x51_7c_c1_b7_27_22_0a_95;
impl SceneHasher {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(K);
    }
    fn floats(&mut self, values: &[f32]) {
        for v in values {
            self.mix(u64::from(v.to_bits()));
        }
    }
}
impl Hasher for SceneHasher {
    fn finish(&self) -> u64 {
        // A change in either lane alone changes the result.
        self.0 ^ self.1.rotate_left(32)
    }
    fn write(&mut self, bytes: &[u8]) {
        let (pairs, tail) = bytes.as_chunks::<16>();
        for pair in pairs {
            let (a, b) = pair.split_at(8);
            let mut word = [0; 8];
            word.copy_from_slice(a);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(K);
            word.copy_from_slice(b);
            self.1 = (self.1.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(K);
        }
        let (words, rest) = tail.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.mix(u64::from_le_bytes(word) ^ ((rest.len() as u64) << 56));
        }
    }
    fn write_u64(&mut self, value: u64) {
        self.mix(value);
    }
    fn write_u32(&mut self, value: u32) {
        self.mix(u64::from(value));
    }
    fn write_u8(&mut self, value: u8) {
        self.mix(u64::from(value));
    }
    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }
}
pub(super) fn hash_primitive(p: &GpuPrimitiveInstance) -> u64 {
    let mut h = SceneHasher::default();
    h.write(bytemuck::bytes_of(p));
    h.finish()
}
fn hash_text_into(t: &TextDrawCommand, h: &mut SceneHasher) {
    t.text.hash(h);
    let [r, g, b, a] = t.color.map(f32::to_bits);
    let [cx, cy, cw, ch] = t.clip_bounds.map(f32::to_bits);
    let words = [
        t.x.to_bits(),
        t.baseline_y.to_bits(),
        t.size_pt,
        r,
        g,
        b,
        a,
        cx,
        cy,
        cw,
        ch,
        u32::from(t.weight),
    ];
    h.write(bytemuck::cast_slice(&words));
    t.icon_path.hash(h);
    t.owned_icon_path.as_deref().hash(h);
    t.material_symbol.hash(h);
    hash_effects(&t.effects, h);
}
/// Effects change the pixels of a run: italic, OpenType features, variation
/// axes, word spacing, decoration and shadows all take part in the hash
/// (plain text hashes three bytes more).
fn hash_effects(e: &iron_engine_core::core::widget::TextEffects, h: &mut SceneHasher) {
    h.write_u8(u8::from(e.italic));
    h.write_u8(e.features.len() as u8);
    for (tag, value) in e.features.iter() {
        h.write_u32(tag);
        h.write_u32(u32::from(value));
    }
    h.write_u8(e.variations.len() as u8);
    for (tag, value) in e.variations.iter() {
        h.write_u32(tag);
        h.write_u32(value.to_bits());
    }
    h.write_u32(e.word_spacing.to_bits());
    if let Some(d) = &e.decoration {
        h.write_u8(d.lines.bits());
        h.write_u8(d.style as u8);
        h.write_u32(d.thickness.map_or(u32::MAX, f32::to_bits));
        h.write_u32(d.underline_offset.map_or(u32::MAX, f32::to_bits));
        h.floats(&d.color.unwrap_or([-1.0; 4]));
    }
    for s in e.shadows.iter().flat_map(|s| s.iter()) {
        h.floats(&[s.dx, s.dy, s.blur]);
        h.floats(&s.color);
    }
}
pub(super) fn hash_text(t: &TextDrawCommand) -> u64 {
    let mut h = SceneHasher::default();
    hash_text_into(t, &mut h);
    h.finish()
}
fn hash_clips(clips: &[TransformClip], h: &mut SceneHasher) {
    h.write_usize(clips.len());
    for c in clips {
        h.floats(&c.rect.to_array());
        h.floats(&c.transform.0);
    }
}
fn hash_style(style: &MaterialStyle, h: &mut SceneHasher) {
    h.floats(&[
        style.radius,
        style.corner_radius,
        style.saturation,
        style.refraction,
        style.border_width,
    ]);
    h.floats(&style.border_color);
    h.write_u8(style.geometry as u8);
    h.floats(&style.tint);
    h.write_u8(u8::from(style.reduced_transparency));
    h.floats(&style.fallback);
    let g = style.glass;
    h.floats(&[
        g.lens,
        g.specular,
        g.light_angle,
        g.adaptive,
        g.luminance_range[0],
        g.luminance_range[1],
        g.dim,
        g.glow,
        g.glow_center[0],
        g.glow_center[1],
    ]);
}
/// Every value of a group's effects (filters, blend, mask, opacity).
pub(super) fn hash_group_effects(e: &iron_engine_core::scene::GroupEffects, h: &mut SceneHasher) {
    use iron_engine_core::scene::{BoxFilter, BoxMask};
    h.write_usize(e.filters.len());
    for f in &e.filters {
        match f {
            BoxFilter::Blur(v) => {
                h.write_u8(0);
                h.floats(&[*v]);
            }
            other => {
                h.write_u8(1);
                h.floats(
                    &other
                        .color_matrix()
                        .unwrap_or(iron_engine_core::scene::ColorMatrix::IDENTITY)
                        .0,
                );
            }
        }
    }
    h.write_u32(e.blend.code());
    h.floats(&[e.opacity]);
    match &e.mask {
        None => h.write_u8(0),
        Some(BoxMask::RoundedRect(r)) => {
            h.write_u8(1);
            h.floats(&r.to_array());
        }
        Some(BoxMask::Ellipse) => h.write_u8(2),
        Some(BoxMask::Path(poly)) => {
            h.write_u8(3);
            h.write_usize(poly.len());
            for p in poly.iter() {
                h.floats(p);
            }
        }
    }
}
/// Hash of one command, recursing into transform scopes.
fn hash_command(command: &PaintCommand, h: &mut SceneHasher) {
    match command {
        PaintCommand::ScopedPaint {
            matrix,
            clips,
            primitives,
            text,
        } => {
            h.write_u8(1);
            h.floats(&matrix.0);
            hash_clips(clips, h);
            h.write_usize(primitives.len());
            h.write(bytemuck::cast_slice(primitives));
            h.write_usize(text.len());
            for t in text {
                hash_text_into(t, h);
            }
        }
        PaintCommand::Transform {
            matrix,
            clip,
            opacity,
            commands,
        } => {
            h.write_u8(2);
            h.floats(&matrix.0);
            h.floats(&clip.to_array());
            h.floats(&[*opacity]);
            h.write_usize(commands.len());
            for c in commands {
                hash_command(c, h);
            }
        }
        PaintCommand::Effects {
            rect,
            effects,
            commands,
        } => {
            h.write_u8(7);
            h.floats(&rect.to_array());
            hash_group_effects(effects, h);
            h.write_usize(commands.len());
            for c in commands {
                hash_command(c, h);
            }
        }
        PaintCommand::Paint { primitives, text } => {
            h.write_u8(3);
            h.write_usize(primitives.len());
            h.write(bytemuck::cast_slice(primitives));
            h.write_usize(text.len());
            for t in text {
                hash_text_into(t, h);
            }
        }
        PaintCommand::Material { rect, clip, style } => {
            h.write_u8(4);
            h.floats(&rect.to_array());
            h.floats(&clip.to_array());
            hash_style(style, h);
        }
        PaintCommand::ExternalTexture {
            texture,
            generation,
            rect,
            uv,
            shape,
            radii,
            clip,
            opacity,
            filter,
        } => {
            h.write_u8(5);
            h.write_u64(texture.id());
            h.write_u64(*generation);
            h.floats(&rect.to_array());
            h.floats(uv);
            h.floats(&shape.to_array());
            h.floats(radii);
            h.floats(&clip.to_array());
            h.floats(&[*opacity]);
            h.write_u8(*filter as u8);
        }
        PaintCommand::Vector {
            scene,
            transform,
            clip,
            opacity,
        } => {
            // Scene identity, not the data: O(1) with 1 million points.
            h.write_u8(6);
            h.write_u64(scene.id());
            h.write_u64(scene.generation());
            h.floats(&transform.0);
            h.floats(&clip.to_array());
            h.floats(&[*opacity]);
        }
    }
}
/// Structural hash of a whole scene, without flattening or allocating.
pub(super) fn scene_hash(commands: &[PaintCommand]) -> u64 {
    let mut h = SceneHasher::default();
    h.write_usize(commands.len());
    for c in commands {
        hash_command(c, &mut h);
    }
    h.finish()
}
/// Retained summary of one flattened op.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum OpDigest {
    Draw {
        /// Effective matrix and clip stack.
        state: u64,
        /// The command itself (kind, local scope, primitives and text).
        payload: u64,
        primitives: Vec<(u64, LayoutRect)>,
        text: Vec<(u64, LayoutRect)>,
    },
    Material {
        hash: u64,
        style: MaterialStyle,
    },
    /// An external texture draw (payload includes its generation).
    Texture(u64),
    BeginOpacity(u32),
    EndOpacity,
    /// An effect group: hash of its effects, matrix, clips and box,
    /// and whether it reads neighbouring pixels (a blur), which makes any
    /// damage touching it repaint the whole group.
    BeginEffects {
        hash: u64,
        whole: bool,
    },
    EndEffects,
}
impl OpDigest {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Draw {
                    state: a,
                    payload: pa,
                    ..
                },
                Self::Draw {
                    state: b,
                    payload: pb,
                    ..
                },
            ) => a == b && pa == pb,
            (Self::Material { hash: a, .. }, Self::Material { hash: b, .. }) => a == b,
            (Self::Texture(a), Self::Texture(b)) => a == b,
            (Self::BeginOpacity(a), Self::BeginOpacity(b)) => a == b,
            (Self::EndOpacity, Self::EndOpacity) => true,
            (Self::BeginEffects { hash: a, .. }, Self::BeginEffects { hash: b, .. }) => a == b,
            (Self::EndEffects, Self::EndEffects) => true,
            _ => false,
        }
    }
}
/// Digest and physical bounds of every flattened op. Bounds follow the same
/// rules as painting: draw bounds are the union of their primitives and text
/// runs, opacity scopes take the union of their contents.
pub(super) fn digest(
    ops: &[OrderedOp<'_>],
    viewport: LayoutRect,
    scale: f32,
) -> (Vec<OpDigest>, Vec<LayoutRect>) {
    let mut digests = Vec::with_capacity(ops.len());
    let mut bounds = vec![LayoutRect::default(); ops.len()];
    // (begin index, union of the contents, limits of an effect group).
    let mut groups: Vec<(usize, LayoutRect, Option<GroupLimits>)> = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        match op {
            OrderedOp::Draw(c, m, clips) => {
                let mut state = SceneHasher::default();
                state.floats(&m.0);
                hash_clips(clips, &mut state);
                let mut payload = SceneHasher::default();
                match c {
                    PaintCommand::Paint { primitives, text }
                    | PaintCommand::ScopedPaint {
                        primitives, text, ..
                    } => {
                        // Payload = kind + local scope + item hashes, so each
                        // byte is hashed once.
                        if let PaintCommand::ScopedPaint { matrix, clips, .. } = c {
                            payload.write_u8(1);
                            payload.floats(&matrix.0);
                            hash_clips(clips, &mut payload);
                        } else {
                            payload.write_u8(3);
                        }
                        let mut bound = LayoutRect::default();
                        payload.write_usize(primitives.len());
                        let primitives: Vec<_> = primitives
                            .iter()
                            .map(|p| {
                                let b = primitive_bounds(p, *m, clips, viewport, scale);
                                bound = union(bound, b);
                                let h = hash_primitive(p);
                                payload.write_u64(h);
                                (h, b)
                            })
                            .collect();
                        payload.write_usize(text.len());
                        let text: Vec<_> = text
                            .iter()
                            .map(|t| {
                                let b = text_bounds(t, *m, clips, viewport, scale);
                                bound = union(bound, b);
                                let h = hash_text(t);
                                payload.write_u64(h);
                                (h, b)
                            })
                            .collect();
                        bounds[index] = bound;
                        digests.push(OpDigest::Draw {
                            state: state.finish(),
                            payload: payload.finish(),
                            primitives,
                            text,
                        });
                    }
                    PaintCommand::Material { style, .. } => {
                        bounds[index] = material_bounds(c, *m, clips, viewport, scale);
                        hash_command(c, &mut payload);
                        payload.write_u64(state.finish());
                        digests.push(OpDigest::Material {
                            hash: payload.finish(),
                            style: *style,
                        });
                    }
                    PaintCommand::ExternalTexture { .. } => {
                        bounds[index] = transformed(c.texture_area(), *m, clips, viewport, scale);
                        hash_command(c, &mut payload);
                        payload.write_u64(state.finish());
                        digests.push(OpDigest::Texture(payload.finish()));
                    }
                    PaintCommand::Vector { .. } => {
                        bounds[index] = transformed(c.vector_area(), *m, clips, viewport, scale);
                        hash_command(c, &mut payload);
                        payload.write_u64(state.finish());
                        digests.push(OpDigest::Texture(payload.finish()));
                    }
                    PaintCommand::Transform { .. } | PaintCommand::Effects { .. } => {
                        // Flattening never emits scopes as draws.
                        hash_command(c, &mut payload);
                        digests.push(OpDigest::Draw {
                            state: state.finish(),
                            payload: payload.finish(),
                            primitives: Vec::new(),
                            text: Vec::new(),
                        });
                    }
                }
                if let Some((_, bound, _)) = groups.last_mut() {
                    *bound = union(*bound, bounds[index]);
                }
            }
            OrderedOp::BeginOpacity(opacity) => {
                digests.push(OpDigest::BeginOpacity(opacity.to_bits()));
                groups.push((index, LayoutRect::default(), None));
            }
            OrderedOp::BeginEffects(group) => {
                let mut h = SceneHasher::default();
                hash_group_effects(group.effects, &mut h);
                h.floats(&group.matrix.0);
                hash_clips(&group.clips, &mut h);
                h.floats(&group.rect.to_array());
                let limits = group_limits(group, viewport, scale);
                digests.push(OpDigest::BeginEffects {
                    hash: h.finish(),
                    whole: limits.halo > 0.0,
                });
                groups.push((index, LayoutRect::default(), Some(limits)));
            }
            OrderedOp::EndOpacity | OrderedOp::EndEffects => {
                digests.push(if matches!(op, OrderedOp::EndOpacity) {
                    OpDigest::EndOpacity
                } else {
                    OpDigest::EndEffects
                });
                if let Some((start, mut bound, limits)) = groups.pop() {
                    if let Some(limits) = limits {
                        // The blur spreads the contents; the clips and the
                        // mask bound what the group can write.
                        bound = integer_rect(
                            expand(bound, limits.halo).intersect(limits.area),
                            viewport,
                        );
                    }
                    bounds[start] = bound;
                    bounds[index] = bound;
                    if let Some((_, parent, _)) = groups.last_mut() {
                        *parent = union(*parent, bound);
                    }
                }
            }
        }
    }
    (digests, bounds)
}
/// How far an effect group can reach, in physical pixels.
#[derive(Debug, Clone, Copy)]
struct GroupLimits {
    /// Blur halo (3σ of every blur, added up).
    halo: f32,
    /// What the clip stack and the mask let the group write.
    area: LayoutRect,
}
fn group_limits(
    group: &super::ordered::EffectGroup<'_>,
    viewport: LayoutRect,
    scale: f32,
) -> GroupLimits {
    let halo = super::ordered::group_halo_px(group, scale);
    let logical = LayoutRect::new(0.0, 0.0, viewport.width / scale, viewport.height / scale);
    let mut area = transformed(logical, Affine2::IDENTITY, &group.clips, viewport, scale);
    if let Some(mask) = &group.effects.mask {
        let local = match mask {
            iron_engine_core::scene::BoxMask::Path(poly) => {
                let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for p in poly.iter() {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                }
                if poly.is_empty() {
                    LayoutRect::default()
                } else {
                    LayoutRect::new(
                        group.rect.x + lo[0],
                        group.rect.y + lo[1],
                        hi[0] - lo[0],
                        hi[1] - lo[1],
                    )
                }
            }
            _ => group.rect,
        };
        area = area.intersect(transformed(
            local,
            group.matrix,
            &group.clips,
            viewport,
            scale,
        ));
    }
    GroupLimits { halo, area }
}
/// Approximate retained size of a digest, reported as the scene cache size.
pub(super) fn digest_bytes(digests: &[OpDigest]) -> usize {
    digests
        .iter()
        .map(|d| {
            std::mem::size_of::<OpDigest>()
                + match d {
                    OpDigest::Draw {
                        primitives, text, ..
                    } => {
                        std::mem::size_of_val(primitives.as_slice())
                            + std::mem::size_of_val(text.as_slice())
                    }
                    _ => 0,
                }
        })
        .sum()
}

pub(super) fn union(a: LayoutRect, b: LayoutRect) -> LayoutRect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    LayoutRect::new(
        x,
        y,
        (a.x + a.width).max(b.x + b.width) - x,
        (a.y + a.height).max(b.y + b.height) - y,
    )
}
fn finite(rect: LayoutRect) -> bool {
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
fn transformed(
    r: LayoutRect,
    m: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    if !finite(r) || !m.0.iter().all(|v| v.is_finite()) {
        return viewport;
    }
    if r.is_empty() {
        return LayoutRect::default();
    }
    let mut result = m.bounds(r);
    for c in clips {
        if !finite(c.rect) || c.transform.inverse().is_none() {
            return viewport;
        }
        result = result.intersect(c.transform.bounds(c.rect));
    }
    if !finite(result) {
        return viewport;
    }
    let [x, y, w, h] = result.to_array().map(|v| v * scale);
    // Includes fractional SDF coverage/rounding; outward rounding occurs only
    // after all transformed clip bounds are applied.
    let r = expand(LayoutRect::new(x, y, w, h), 2.0).intersect(viewport);
    integer_rect(r, viewport)
}
pub(super) fn primitive_bounds(
    p: &GpuPrimitiveInstance,
    m: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    let rect = LayoutRect::new(p.bounds[0], p.bounds[1], p.bounds[2], p.bounds[3]);
    let clip = LayoutRect::new(
        p.clip_bounds[0],
        p.clip_bounds[1],
        p.clip_bounds[2],
        p.clip_bounds[3],
    );
    // Same expansion as the vertex shader: both shadow layers, offset included.
    let margin = p.shadow_margin();
    if !finite(rect) || !finite(clip) || !margin.is_finite() {
        return viewport;
    }
    if rect.width < 0.0 || rect.height < 0.0 || margin < 0.0 {
        return viewport;
    }
    transformed(
        expand(rect, margin).intersect(clip),
        m,
        clips,
        viewport,
        scale,
    )
}
pub(super) fn glyph_bounds(
    g: &super::text_pipeline::GpuGlyphInstance,
    m: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    let [x, y, w, h] = g.bounds;
    let [cx, cy, cw, ch] = g.clip_bounds;
    transformed(
        LayoutRect::new(x, y, w, h).intersect(LayoutRect::new(cx, cy, cw, ch)),
        m,
        clips,
        viewport,
        scale,
    )
}
pub(super) fn text_bounds(
    t: &TextDrawCommand,
    m: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    // Arbitrary fonts/SVGs can overhang their advances. The actual shader clip,
    // rather than an estimated typographic box, is the safe dirty bound.
    let [x, y, w, h] = t.clip_bounds;
    transformed(LayoutRect::new(x, y, w, h), m, clips, viewport, scale)
}
fn material_bounds(
    command: &PaintCommand,
    m: Affine2,
    clips: &[TransformClip],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    if let PaintCommand::Material { rect, clip, .. } = command {
        let mut all = clips.to_vec();
        all.push(TransformClip {
            rect: *clip,
            transform: m,
        });
        transformed(*rect, m, &all, viewport, scale)
    } else {
        LayoutRect::default()
    }
}
fn integer_rect(r: LayoutRect, viewport: LayoutRect) -> LayoutRect {
    if !finite(r) {
        return viewport;
    }
    if r.is_empty() {
        return LayoutRect::default();
    }
    let x = r.x.floor().max(0.0);
    let y = r.y.floor().max(0.0);
    let right = (r.x + r.width).ceil().min(viewport.width);
    let bottom = (r.y + r.height).ceil().min(viewport.height);
    LayoutRect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}
/// Damage of two draws with the same matrix and clips: the stored bounds of
/// every positionally differing primitive or text run, old and new.
fn diff_draw(old: &OpDigest, new: &OpDigest) -> Option<LayoutRect> {
    let (
        OpDigest::Draw {
            state: a,
            primitives: ap,
            text: at,
            ..
        },
        OpDigest::Draw {
            state: b,
            primitives: bp,
            text: bt,
            ..
        },
    ) = (old, new)
    else {
        return None;
    };
    if a != b {
        return None;
    }
    let mut damage = LayoutRect::default();
    for (a, b) in [(ap, bp), (at, bt)] {
        for i in 0..a.len().max(b.len()) {
            let (x, y) = (a.get(i), b.get(i));
            if x.map(|v| v.0) != y.map(|v| v.0) {
                for (_, bound) in [x, y].into_iter().flatten() {
                    damage = union(damage, *bound);
                }
            }
        }
    }
    Some(damage)
}
pub(super) fn plan(
    old: &[OpDigest],
    new: &[OpDigest],
    old_bounds: &[LayoutRect],
    new_bounds: &[LayoutRect],
    viewport: LayoutRect,
    scale: f32,
) -> LayoutRect {
    let mut damage = changed_ops(old, new, old_bounds, new_bounds);
    // Reconstruct the BACKDROP as it was before each material. Replaying only
    // its output over the previous final frame would blur foreground/old blur.
    let mut dependencies = Vec::new();
    for (ops, bounds) in [(old, old_bounds), (new, new_bounds)] {
        for (i, op) in ops.iter().enumerate() {
            // A blurred group reads its neighbours, so damage touching
            // it repaints all of it (a partial layer would miss what the blur
            // pulls in from outside the damaged rectangle).
            if let OpDigest::BeginEffects { whole: true, .. } = op {
                dependencies.push((bounds[i], bounds[i]));
            }
            if let OpDigest::Material { style, .. } = op {
                if !style.valid() {
                    return viewport;
                }
                let read = integer_rect(
                    expand(bounds[i], style.filter_padding(scale) as f32 + 2.0).intersect(viewport),
                    viewport,
                );
                dependencies.push((bounds[i], read));
            }
        }
    }
    if damage.is_empty() {
        return damage;
    }
    for _ in 0..=dependencies.len() {
        let before = damage;
        for (write, read) in &dependencies {
            if !damage.intersect(*read).is_empty() || !damage.intersect(*write).is_empty() {
                damage = union(damage, union(*write, *read)).intersect(viewport);
            }
        }
        if damage == before {
            return integer_rect(damage, viewport);
        }
    }
    viewport
}

/// The bounds of what differs between two flattened scenes. The
/// common prefix and suffix are skipped. When the middle keeps its length,
/// ops are compared in place (a changed draw damages only its changed
/// primitives and text, `diff_draw`). Otherwise ops are matched by content,
/// as the flat path does: what only one scene has damages its
/// bounds, and matched ops off the longest run in the old order (their
/// paint order changed) damage theirs. An op entering at the front no
/// longer damages every op after it, which did not move on screen.
fn changed_ops(
    old: &[OpDigest],
    new: &[OpDigest],
    old_bounds: &[LayoutRect],
    new_bounds: &[LayoutRect],
) -> LayoutRect {
    let bound = |bounds: &[LayoutRect], i: usize| bounds.get(i).copied().unwrap_or_default();
    let prefix = old.iter().zip(new).take_while(|(a, b)| a.same(b)).count();
    let suffix = old
        .iter()
        .skip(prefix)
        .rev()
        .zip(new.iter().skip(prefix).rev())
        .take_while(|(a, b)| a.same(b))
        .count();
    let old_middle = prefix..old.len() - suffix;
    let new_middle = prefix..new.len() - suffix;
    let mut damage = LayoutRect::default();
    if old_middle.len() == new_middle.len() {
        for (i, j) in old_middle.zip(new_middle) {
            let (Some(a), Some(b)) = (old.get(i), new.get(j)) else {
                continue;
            };
            if a.same(b) {
                continue;
            }
            let rect = diff_draw(a, b)
                .unwrap_or_else(|| union(bound(old_bounds, i), bound(new_bounds, j)));
            damage = union(damage, rect);
        }
        return damage;
    }
    let mut unmatched: std::collections::HashMap<OpKey, std::collections::VecDeque<usize>> =
        std::collections::HashMap::with_capacity(old_middle.len());
    for i in old_middle.clone() {
        if let Some(op) = old.get(i) {
            unmatched.entry(op.key()).or_default().push_back(i);
        }
    }
    // Old position of each matched new op, in new order.
    let mut matched: Vec<(usize, usize)> = Vec::new();
    for j in new_middle {
        let Some(op) = new.get(j) else {
            continue;
        };
        match unmatched.get_mut(&op.key()).and_then(|q| q.pop_front()) {
            Some(i) => matched.push((i, j)),
            None => damage = union(damage, bound(new_bounds, j)),
        }
    }
    for &i in unmatched.values().flatten() {
        damage = union(damage, bound(old_bounds, i));
    }
    let positions: Vec<usize> = matched.iter().map(|m| m.0).collect();
    let kept = longest_increasing(&positions);
    for (k, &(i, j)) in matched.iter().enumerate() {
        if !kept.get(k).copied().unwrap_or(false) {
            damage = union(damage, union(bound(old_bounds, i), bound(new_bounds, j)));
        }
    }
    damage
}

/// What [`OpDigest::same`] compares, as a map key.
type OpKey = (u8, u64, u64);

impl OpDigest {
    fn key(&self) -> OpKey {
        match self {
            Self::Draw { state, payload, .. } => (0, *state, *payload),
            Self::Material { hash, .. } => (1, *hash, 0),
            Self::Texture(hash) => (2, *hash, 0),
            Self::BeginOpacity(alpha) => (3, u64::from(*alpha), 0),
            Self::EndOpacity => (4, 0, 0),
            Self::BeginEffects { hash, .. } => (5, *hash, 0),
            Self::EndEffects => (6, 0, 0),
        }
    }
}

/// Marks the entries of the longest strictly increasing run of `positions`
/// (patience sorting, O(n log n)). Shared by the flat and ordered
/// damage diffs.
pub(super) fn longest_increasing(positions: &[usize]) -> Vec<bool> {
    // tails[l]: index in `positions` ending the best run of length l + 1.
    let mut tails: Vec<usize> = Vec::new();
    let mut parent: Vec<Option<usize>> = vec![None; positions.len()];
    for (k, pos) in positions.iter().enumerate() {
        let at = tails.partition_point(|&t| positions.get(t).is_some_and(|m| m < pos));
        if at > 0 {
            if let Some(p) = parent.get_mut(k) {
                *p = tails.get(at - 1).copied();
            }
        }
        match tails.get_mut(at) {
            Some(slot) => *slot = k,
            None => tails.push(k),
        }
    }
    let mut kept = vec![false; positions.len()];
    let mut cursor = tails.last().copied();
    while let Some(k) = cursor {
        if let Some(slot) = kept.get_mut(k) {
            *slot = true;
        }
        cursor = parent.get(k).copied().flatten();
    }
    kept
}

/// Side of a damage tile, in physical pixels (WebRender uses 128 for UI;
/// smaller tiles cut more of the space between two distant changes).
pub(super) const DAMAGE_TILE: u32 = 64;
/// More regions than this are drawn as their bounding rectangle.
pub(super) const MAX_DAMAGE_REGIONS: usize = 8;

/// Tiled damage (decision 6): the tiles touched by each changed item instead
/// of one rectangle around all of them. Only for scenes made of plain draws
/// (old and new): materials read their backdrop and opacity groups composite
/// a layer over one rectangle, so they keep [`plan`]. Returns the dirty tiles
/// merged into at most [`MAX_DAMAGE_REGIONS`] disjoint integer rectangles, or
/// `None` when the single rectangle of [`plan`] is as good (one region, or
/// tiles covering at least 3/4 of it).
pub(super) fn plan_tiles(
    old: &[OpDigest],
    new: &[OpDigest],
    old_bounds: &[LayoutRect],
    new_bounds: &[LayoutRect],
    viewport: LayoutRect,
    single: LayoutRect,
) -> Option<Vec<LayoutRect>> {
    let plain = |ops: &[OpDigest]| ops.iter().all(|op| matches!(op, OpDigest::Draw { .. }));
    if single.is_empty() || !plain(old) || !plain(new) || !finite(viewport) {
        return None;
    }
    let tile = DAMAGE_TILE as f32;
    let cols = (viewport.width / tile).ceil().max(0.0) as usize;
    let rows = (viewport.height / tile).ceil().max(0.0) as usize;
    if cols == 0 || rows == 0 {
        return None;
    }
    let mut dirty = vec![false; cols * rows];
    // One changed item covering 3/4 of the single rectangle already makes
    // tiles pointless (scrolling): stop before marking the rest.
    let hopeless = single.width * single.height * 0.75;
    let mut mark = |r: LayoutRect| -> bool {
        let r = r.intersect(viewport);
        if r.is_empty() || !finite(r) {
            return true;
        }
        if r.width * r.height >= hopeless {
            return false;
        }
        let c0 = ((r.x / tile).floor() as usize).min(cols);
        let r0 = (r.y / tile).floor() as usize;
        let c1 = (((r.x + r.width) / tile).ceil() as usize).clamp(c0, cols);
        let r1 = ((r.y + r.height) / tile).ceil() as usize;
        for row in r0..r1.min(rows) {
            if let Some(cells) = dirty.get_mut(row * cols + c0..row * cols + c1) {
                cells.fill(true);
            }
        }
        true
    };
    for i in 0..old.len().max(new.len()) {
        let (a, b) = (old.get(i), new.get(i));
        if let (Some(a), Some(b)) = (a, b) {
            if a.same(b) {
                continue;
            }
            if let Some(rects) = diff_draw_rects(a, b) {
                if !rects.into_iter().all(&mut mark) {
                    return None;
                }
                continue;
            }
        }
        if !mark(old_bounds.get(i).copied().unwrap_or_default())
            || !mark(new_bounds.get(i).copied().unwrap_or_default())
        {
            return None;
        }
    }
    // Row runs, then runs with the same columns in consecutive rows merge.
    let mut spans: Vec<(usize, usize, usize, usize)> = Vec::new(); // c0, c1, r0, r1
    for row in 0..rows {
        let mut col = 0;
        while col < cols {
            if !dirty[row * cols + col] {
                col += 1;
                continue;
            }
            let start = col;
            while col < cols && dirty[row * cols + col] {
                col += 1;
            }
            if let Some(span) = spans
                .iter_mut()
                .find(|s| s.0 == start && s.1 == col && s.3 == row)
            {
                span.3 = row + 1;
            } else {
                spans.push((start, col, row, row + 1));
            }
        }
    }
    if spans.len() <= 1 || spans.len() > MAX_DAMAGE_REGIONS {
        return None;
    }
    let rects: Vec<LayoutRect> = spans
        .iter()
        .map(|&(c0, c1, r0, r1)| {
            let x = c0 as f32 * tile;
            let y = r0 as f32 * tile;
            integer_rect(
                LayoutRect::new(x, y, (c1 as f32 * tile) - x, (r1 as f32 * tile) - y)
                    .intersect(viewport),
                viewport,
            )
        })
        .collect();
    let area: f32 = rects.iter().map(|r| r.width * r.height).sum();
    (area * 4.0 < single.width * single.height * 3.0).then_some(rects)
}
/// [`diff_draw`] without the union: one rectangle per differing item.
fn diff_draw_rects(old: &OpDigest, new: &OpDigest) -> Option<Vec<LayoutRect>> {
    let (
        OpDigest::Draw {
            state: a,
            primitives: ap,
            text: at,
            ..
        },
        OpDigest::Draw {
            state: b,
            primitives: bp,
            text: bt,
            ..
        },
    ) = (old, new)
    else {
        return None;
    };
    if a != b {
        return None;
    }
    let mut rects = Vec::new();
    for (a, b) in [(ap, bp), (at, bt)] {
        for i in 0..a.len().max(b.len()) {
            let (x, y) = (a.get(i), b.get(i));
            if x.map(|v| v.0) != y.map(|v| v.0) {
                rects.extend([x, y].into_iter().flatten().map(|(_, bound)| *bound));
            }
        }
    }
    Some(rects)
}

/// Upper bound on retained command payload (including SVG Arc contents). Refuse
/// deep/oversized metadata instead of creating an unbounded scene cache.
pub(super) fn metadata_bytes(commands: &[PaintCommand], budget: usize) -> Option<usize> {
    fn add(commands: &[PaintCommand], budget: usize, total: &mut usize, depth: usize) -> bool {
        if depth > 128 {
            return false;
        }
        *total = total.saturating_add(std::mem::size_of_val(commands));
        if *total > budget {
            return false;
        }
        for c in commands {
            match c {
                PaintCommand::Transform { commands, .. }
                | PaintCommand::Effects { commands, .. } => {
                    if !add(commands, budget, total, depth + 1) {
                        return false;
                    }
                }
                PaintCommand::Paint { primitives, text }
                | PaintCommand::ScopedPaint {
                    primitives, text, ..
                } => {
                    *total = total
                        .saturating_add(std::mem::size_of_val(primitives.as_slice()))
                        .saturating_add(std::mem::size_of_val(text.as_slice()));
                    for t in text {
                        *total = total
                            .saturating_add(t.text.len())
                            .saturating_add(t.owned_icon_path.as_ref().map_or(0, |p| p.len()));
                    }
                    if let PaintCommand::ScopedPaint { clips, .. } = c {
                        *total = total.saturating_add(std::mem::size_of_val(clips.as_slice()));
                    }
                }
                _ => {}
            }
            if *total > budget {
                return false;
            }
        }
        true
    }
    let mut bytes = 0;
    add(commands, budget, &mut bytes, 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    //! Pure CPU tests of the damage planner; no adapter required.
    use super::*;
    use crate::{MaterialStyle, ordered::flatten};

    const VIEWPORT: LayoutRect = LayoutRect::new(0.0, 0.0, 200.0, 200.0);

    fn quad(x: f32, y: f32, w: f32, h: f32, color: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: [x, y, w, h],
            bg_color: [color, color, color, 1.0],
            ..Default::default()
        }
    }
    fn paint(p: GpuPrimitiveInstance) -> PaintCommand {
        PaintCommand::Paint {
            primitives: vec![p],
            text: vec![],
        }
    }
    fn rect(x: f32, y: f32, w: f32, h: f32) -> PaintCommand {
        paint(quad(x, y, w, h, 1.0))
    }
    fn material(x: f32, y: f32, w: f32, h: f32) -> PaintCommand {
        PaintCommand::Material {
            rect: LayoutRect::new(x, y, w, h),
            clip: VIEWPORT,
            style: MaterialStyle {
                radius: 4.0, // filter_padding(1.0) = 4 * 4 + 4 = 20
                ..Default::default()
            },
        }
    }
    fn group(opacity: f32, commands: Vec<PaintCommand>) -> PaintCommand {
        PaintCommand::Transform {
            matrix: Affine2::IDENTITY,
            clip: VIEWPORT,
            opacity,
            commands,
        }
    }
    fn damage(old: &[PaintCommand], new: &[PaintCommand]) -> LayoutRect {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        flatten(old, Affine2::IDENTITY, &[], &mut a);
        flatten(new, Affine2::IDENTITY, &[], &mut b);
        let (ad, ab) = digest(&a, VIEWPORT, 1.0);
        let (bd, bb) = digest(&b, VIEWPORT, 1.0);
        plan(&ad, &bd, &ab, &bb, VIEWPORT, 1.0)
    }
    fn tiles(old: &[PaintCommand], new: &[PaintCommand]) -> Option<Vec<LayoutRect>> {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        flatten(old, Affine2::IDENTITY, &[], &mut a);
        flatten(new, Affine2::IDENTITY, &[], &mut b);
        let (ad, ab) = digest(&a, VIEWPORT, 1.0);
        let (bd, bb) = digest(&b, VIEWPORT, 1.0);
        let single = plan(&ad, &bd, &ab, &bb, VIEWPORT, 1.0);
        plan_tiles(&ad, &bd, &ab, &bb, VIEWPORT, single)
    }
    #[test]
    fn distant_changes_get_separate_tiles_that_cover_them() {
        let old = [rect(4.0, 4.0, 4.0, 4.0), rect(180.0, 180.0, 4.0, 4.0)];
        let new = [rect(4.0, 4.0, 5.0, 4.0), rect(180.0, 180.0, 5.0, 4.0)];
        let regions = tiles(&old, &new).unwrap_or_default();
        assert_eq!(regions.len(), 2, "{regions:?}");
        for changed in [padded(4.0, 4.0, 5.0, 4.0), padded(180.0, 180.0, 5.0, 4.0)] {
            assert!(regions.iter().any(|r| contains(*r, changed)), "{regions:?}");
        }
        // One change, or a material anywhere: the single rectangle.
        assert!(tiles(&old[..1], &new[..1]).is_none());
        let with_material = |mut v: Vec<PaintCommand>| {
            v.push(material(100.0, 100.0, 10.0, 10.0));
            v
        };
        assert!(tiles(&with_material(old.to_vec()), &with_material(new.to_vec())).is_none());
    }
    /// Draw bounds: logical rect plus the 2 px coverage pad.
    fn padded(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
        LayoutRect::new(x - 2.0, y - 2.0, w + 4.0, h + 4.0)
    }
    fn contains(outer: LayoutRect, inner: LayoutRect) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height <= outer.y + outer.height
    }

    #[test]
    fn identical_scenes_have_no_damage() {
        let scene = [
            rect(10.0, 10.0, 20.0, 20.0),
            material(80.0, 80.0, 40.0, 40.0),
        ];
        assert!(damage(&scene, &scene).is_empty());
    }

    #[test]
    fn changed_primitive_damages_only_its_padded_bounds() {
        let old = [rect(10.0, 10.0, 20.0, 20.0), rect(100.0, 100.0, 20.0, 20.0)];
        let new = [
            rect(10.0, 10.0, 20.0, 20.0),
            paint(quad(100.0, 100.0, 20.0, 20.0, 0.5)),
        ];
        assert_eq!(damage(&old, &new), padded(100.0, 100.0, 20.0, 20.0));
    }

    #[test]
    fn fractional_bounds_round_outward() {
        let old = [rect(10.25, 10.75, 5.5, 5.0)];
        let new = [paint(quad(10.25, 10.75, 5.5, 5.0, 0.0))];
        // 8.25..17.75 x 8.75..17.75 rounded outward.
        assert_eq!(damage(&old, &new), LayoutRect::new(8.0, 8.0, 10.0, 10.0));
    }

    /// An op entering the scene damages its own bounds, not every op
    /// after it (they did not move on screen). The ordered plan compared ops
    /// by position, as the flat one did before.
    #[test]
    fn insertion_at_start_damages_only_what_came_in() {
        let a = rect(10.0, 10.0, 10.0, 10.0);
        let b = rect(150.0, 150.0, 10.0, 10.0);
        let c = rect(80.0, 20.0, 10.0, 10.0);
        let d = damage(&[a.clone(), b.clone()], &[c, a, b]);
        assert_eq!(d, padded(80.0, 20.0, 10.0, 10.0));
    }

    /// Two ops that swap paint order damage both; the rest stays.
    #[test]
    fn a_reordered_op_damages_its_bounds() {
        let a = rect(10.0, 10.0, 10.0, 10.0);
        let b = rect(150.0, 150.0, 10.0, 10.0);
        let c = rect(80.0, 20.0, 10.0, 10.0);
        let e = rect(40.0, 100.0, 10.0, 10.0);
        let d = damage(
            &[a.clone(), b.clone(), c.clone(), e.clone()],
            &[a, c.clone(), b.clone(), e],
        );
        assert!(
            contains(d, padded(80.0, 20.0, 10.0, 10.0))
                || contains(d, padded(150.0, 150.0, 10.0, 10.0)),
            "{d:?}"
        );
        assert!(!contains(d, padded(10.0, 10.0, 10.0, 10.0)), "{d:?}");
    }

    #[test]
    fn removal_damages_the_removed_bounds() {
        let a = rect(10.0, 10.0, 10.0, 10.0);
        let b = rect(150.0, 150.0, 10.0, 10.0);
        assert_eq!(
            damage(&[a.clone(), b], &[a]),
            padded(150.0, 150.0, 10.0, 10.0)
        );
    }

    #[test]
    fn opacity_only_change_damages_the_group() {
        let content = || vec![rect(30.0, 40.0, 20.0, 10.0), rect(60.0, 40.0, 10.0, 10.0)];
        let d = damage(&[group(1.0, content())], &[group(0.5, content())]);
        assert_eq!(d, LayoutRect::new(28.0, 38.0, 44.0, 14.0));
    }

    fn effects(
        filters: Vec<iron_engine_core::scene::BoxFilter>,
        commands: Vec<PaintCommand>,
    ) -> PaintCommand {
        PaintCommand::Effects {
            rect: LayoutRect::new(20.0, 20.0, 100.0, 100.0),
            effects: std::sync::Arc::new(iron_engine_core::scene::GroupEffects {
                filters,
                ..Default::default()
            }),
            commands,
        }
    }

    #[test]
    fn a_blurred_group_repaints_whole_and_a_color_group_only_its_change() {
        use iron_engine_core::scene::BoxFilter;
        let content = |x: f32| vec![rect(20.0, 20.0, 100.0, 100.0), rect(x, 50.0, 10.0, 10.0)];
        // Color filter: per pixel, so only the moved square (old and new).
        let gray = vec![BoxFilter::Grayscale(1.0)];
        let d = damage(
            &[effects(gray.clone(), content(30.0))],
            &[effects(gray, content(40.0))],
        );
        assert_eq!(d, LayoutRect::new(28.0, 48.0, 24.0, 14.0));
        // Blur of 2 dp: the group's whole box plus 3σ (6 px) of halo.
        let blur = vec![BoxFilter::Blur(2.0)];
        let d = damage(
            &[effects(blur.clone(), content(30.0))],
            &[effects(blur, content(40.0))],
        );
        assert_eq!(d, LayoutRect::new(12.0, 12.0, 116.0, 116.0));
        // Changing the effects themselves damages the whole group.
        let d = damage(
            &[effects(vec![BoxFilter::Sepia(1.0)], content(30.0))],
            &[effects(vec![BoxFilter::Sepia(0.5)], content(30.0))],
        );
        assert_eq!(d, LayoutRect::new(18.0, 18.0, 104.0, 104.0));
    }

    #[test]
    fn shadow_layers_extend_primitive_bounds() {
        let shadowed =
            quad(60.0, 60.0, 20.0, 20.0, 1.0).with_elevation(md3_design::tokens::Elevation::Level3);
        // Ambient: |4| + 8 * 1.5 + 3 + 1 = 20 > key: 1 + 4.5 + 0 + 1.
        assert_eq!(shadowed.shadow_margin(), 20.0);
        let recolored = GpuPrimitiveInstance {
            bg_color: [0.0; 4],
            ..shadowed
        };
        assert_eq!(
            damage(&[paint(shadowed)], &[paint(recolored)]),
            padded(40.0, 40.0, 60.0, 60.0)
        );
        let invalid = GpuPrimitiveInstance {
            shadow_key: [f32::NAN, 2.0, 0.0, 0.3],
            ..shadowed
        };
        assert_eq!(damage(&[paint(shadowed)], &[paint(invalid)]), VIEWPORT);
    }

    #[test]
    fn damage_inside_a_material_read_halo_rebuilds_its_backdrop() {
        // Primitive at x 40..50 touches the material's read halo (60 - 22)
        // without touching the material itself.
        let old = [
            rect(40.0, 70.0, 10.0, 10.0),
            material(60.0, 60.0, 40.0, 40.0),
        ];
        let new = [
            paint(quad(40.0, 70.0, 10.0, 10.0, 0.0)),
            material(60.0, 60.0, 40.0, 40.0),
        ];
        let d = damage(&old, &new);
        // Material write bounds (2 px pad) and read halo (+ 20 + 2).
        assert!(contains(d, padded(60.0, 60.0, 40.0, 40.0)), "{d:?}");
        assert!(
            contains(d, LayoutRect::new(36.0, 36.0, 88.0, 88.0)),
            "{d:?}"
        );
        // Far from any halo: unchanged.
        let old = [rect(0.0, 0.0, 4.0, 4.0), material(120.0, 120.0, 40.0, 40.0)];
        let new = [
            paint(quad(0.0, 0.0, 4.0, 4.0, 0.0)),
            material(120.0, 120.0, 40.0, 40.0),
        ];
        assert_eq!(damage(&old, &new), LayoutRect::new(0.0, 0.0, 6.0, 6.0));
    }

    #[test]
    fn material_dependency_closure_converges_across_a_chain() {
        // Damage reaches m1's halo; m1's grown region reaches m2's halo.
        let chain = |color| {
            vec![
                paint(quad(10.0, 90.0, 6.0, 6.0, color)),
                material(30.0, 80.0, 30.0, 30.0),
                material(100.0, 80.0, 30.0, 30.0),
                rect(185.0, 185.0, 5.0, 5.0),
            ]
        };
        let d = damage(&chain(1.0), &chain(0.0));
        assert!(contains(d, padded(100.0, 80.0, 30.0, 30.0)), "{d:?}");
        assert!(contains(VIEWPORT, d));
        assert_eq!(d, integer_rect(d, VIEWPORT), "integer and converged");
        // The unrelated corner primitive stays outside the closure.
        assert!(
            d.intersect(padded(185.0, 185.0, 5.0, 5.0)).is_empty(),
            "{d:?}"
        );
    }
}

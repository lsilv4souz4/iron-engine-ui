//! Hashes of what a frame shows. Two frames with the same one look the same:
//! the second need not be drawn. Nothing of the scene is kept.
//!
//! Two different scenes that collide in 64 bits would be taken for the same;
//! that is the accepted trade-off.
#![allow(clippy::indexing_slicing)] // Fixed-size chunks.
use super::instance::GpuPrimitiveInstance;
use super::{material::MaterialStyle, paint::PaintCommand, transform::TransformClip};
use crate::core::widget::TextDrawCommand;
use crate::layout::LayoutRect;
use std::hash::{Hash, Hasher};

/// Word-at-a-time multiply-rotate hash (no external crate). Each step is a
/// bijection of the input word for a fixed state, so a change confined to a
/// single 8-byte word always changes the result. Bulk bytes run on two
/// independent lanes (even/odd words) for instruction-level parallelism.
#[derive(Debug, Default)]
pub struct SceneHasher(u64, u64);
const K: u64 = 0x51_7c_c1_b7_27_22_0a_95;
impl SceneHasher {
    /// Adds one word.
    #[inline]
    pub fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(K);
    }
    /// Adds every value, bit by bit.
    pub fn floats(&mut self, values: &[f32]) {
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
/// Every byte of a primitive.
pub fn hash_primitive(p: &GpuPrimitiveInstance) -> u64 {
    let mut h = SceneHasher::default();
    h.write(bytemuck::bytes_of(p));
    h.finish()
}
/// [`hash_text`] into a hash already started.
pub fn hash_text_into(t: &TextDrawCommand, h: &mut SceneHasher) {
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
fn hash_effects(e: &crate::core::widget::TextEffects, h: &mut SceneHasher) {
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
    if let Some(ink) = &e.ink {
        if let Some(stroke) = &ink.stroke {
            h.write_u8(1);
            h.floats(&[stroke.width]);
            h.floats(&stroke.color);
        }
        if let Some(gradient) = &ink.gradient {
            h.write_u8(2);
            h.floats(&ink.area);
            let [_, _, width, height] = ink.area;
            if let Some((mode, geometry)) = gradient.geometry(width, height) {
                h.write_u32(mode);
                h.floats(&geometry);
            }
            for stop in gradient.stops() {
                h.floats(&[stop.offset]);
                h.write_u32(stop.color.0);
            }
        }
    }
}
/// Everything that changes the pixels of a text run.
pub fn hash_text(t: &TextDrawCommand) -> u64 {
    let mut h = SceneHasher::default();
    hash_text_into(t, &mut h);
    h.finish()
}

/// Every value of a stack of clips.
pub fn hash_clips(clips: &[TransformClip], h: &mut SceneHasher) {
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
pub fn hash_group_effects(e: &crate::scene::GroupEffects, h: &mut SceneHasher) {
    use crate::scene::{BoxFilter, BoxMask};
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
                        .unwrap_or(crate::scene::ColorMatrix::IDENTITY)
                        .0,
                );
            }
        }
    }
    h.write_u64(e.shader.as_ref().map_or(0, |s| s.shader.id()));
    if let Some(effect) = &e.shader {
        h.floats(&effect.values);
        h.floats(&[effect.safe_reach()]);
    }
    h.write_u32(e.blend.code());
    h.floats(&[e.opacity]);
    h.write_u8(u8::from(e.projection.is_some()));
    for row in e.projection.iter().flat_map(|p| p.0) {
        h.floats(&row);
    }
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
pub fn hash_command(command: &PaintCommand, h: &mut SceneHasher) {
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
        PaintCommand::Material {
            rect,
            clip,
            style,
            union,
        } => {
            h.write_u8(4);
            h.floats(&rect.to_array());
            h.floats(&clip.to_array());
            hash_style(style, h);
            // The same values the shader reads, so nothing drawn is missed.
            let detail = style.detail_uniforms(*rect, 1.0, union.as_deref());
            h.floats(detail.as_flattened());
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
/// Hash of an ordered scene, scopes included, without flattening or
/// allocating: two scenes with the same one draw the same picture.
pub fn scene_hash(commands: &[PaintCommand]) -> u64 {
    let mut h = SceneHasher::default();
    h.write_usize(commands.len());
    for c in commands {
        hash_command(c, &mut h);
    }
    h.finish()
}

/// A scene without effects, as the window shows it.
#[derive(Debug, Clone, Copy)]
pub struct FlatScene<'a> {
    /// Shapes and text, then the shapes and text over them.
    pub layers: [(&'a [GpuPrimitiveInstance], &'a [TextDrawCommand]); 2],
    /// Linear color behind everything.
    pub background: [f32; 4],
    /// Pixels of the window.
    pub size: [u32; 2],
    /// Physical pixels per logical pixel.
    pub scale: f32,
}

impl FlatScene<'_> {
    /// Hash of what is inside the window: something that changes outside of
    /// it, or out of its own clip, leaves the hash as it was. The fonts are
    /// part of it, so text that waits for a font counts as changed when the
    /// font arrives.
    pub fn digest(&self) -> u64 {
        let mut h = SceneHasher::default();
        h.floats(&self.background);
        h.floats(&[self.scale]);
        h.mix(u64::from(self.size[0]) << 32 | u64::from(self.size[1]));
        h.mix(crate::text::layout::TextLayout::font_revision());
        for style in md3_icons::MaterialSymbolStyle::ALL {
            h.write_u8(u8::from(style.registered_font().is_some()));
        }
        let [width, height] = self.size.map(|v| v as f32 / self.scale);
        // A pixel more on each side: the anti-aliased edge.
        let window = LayoutRect::new(-1.0, -1.0, width + 2.0, height + 2.0);
        for (primitives, text) in self.layers {
            for p in primitives.iter().filter(|p| primitive_shows(p, window)) {
                h.write(bytemuck::bytes_of(p));
            }
            // So that a shape of one layer is not taken for one of the next.
            h.mix(K);
            for t in text.iter().filter(|t| shows(t.clip_bounds, window)) {
                hash_text_into(t, &mut h);
            }
            h.mix(K);
        }
        h.finish()
    }
}

/// `area` has some part in `window`. A value that is not finite counts: what
/// it draws is not known here.
fn shows([x, y, width, height]: [f32; 4], window: LayoutRect) -> bool {
    let out = x >= window.x + window.width
        || y >= window.y + window.height
        || x + width <= window.x
        || y + height <= window.y
        || width <= 0.0
        || height <= 0.0;
    !out || ![x, y, width, height].iter().all(|v| v.is_finite())
}

fn primitive_shows(p: &GpuPrimitiveInstance, window: LayoutRect) -> bool {
    if !shows(p.clip_bounds, window) {
        return false;
    }
    let [x, y, width, height] = p.clip_bounds;
    let clip = LayoutRect::new(x - 1.0, y - 1.0, width + 2.0, height + 2.0);
    // A clip that is not finite leaves the whole window.
    let window = match p.clip_bounds.iter().all(|v| v.is_finite()) {
        true => window.intersect(clip),
        false => window,
    };
    let margin = p.shadow_margin();
    let [x, y, width, height] = p.bounds;
    let area = [
        x - margin,
        y - margin,
        width + 2.0 * margin,
        height + 2.0 * margin,
    ];
    shows(area, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(y: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: [10.0, y, 50.0, 20.0],
            clip_bounds: [0.0, 0.0, 1000.0, 1000.0],
            ..Default::default()
        }
    }

    fn digest(shapes: &[GpuPrimitiveInstance], text: &[TextDrawCommand]) -> u64 {
        FlatScene {
            layers: [(shapes, text), (&[], &[])],
            background: [0.0; 4],
            size: [200, 200],
            scale: 2.0,
        }
        .digest()
    }

    #[test]
    fn what_only_an_ordered_scene_holds_changes_its_hash(
    ) -> Result<(), crate::scene::texture::TextureError> {
        use crate::scene::paint::TextureFilter;
        use crate::scene::texture::TextureHandle;
        use crate::scene::transform::Affine2;
        let area = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
        let moved = |dx: f32, opacity: f32| {
            vec![PaintCommand::Transform {
                matrix: Affine2([1.0, 0.0, 0.0, 1.0, dx, 0.0]),
                clip: area,
                opacity,
                commands: vec![PaintCommand::Paint {
                    primitives: vec![shape(10.0)],
                    text: Vec::new(),
                }],
            }]
        };
        let still = scene_hash(&moved(0.0, 1.0));
        assert_eq!(still, scene_hash(&moved(0.0, 1.0)));
        assert_ne!(still, scene_hash(&moved(4.0, 1.0)), "the matrix");
        assert_ne!(still, scene_hash(&moved(0.0, 0.5)), "the opacity");

        let material = |width: f32| {
            vec![PaintCommand::Material {
                rect: LayoutRect::new(0.0, 0.0, width, 40.0),
                clip: area,
                style: MaterialStyle::default(),
                union: None,
            }]
        };
        assert_eq!(scene_hash(&material(50.0)), scene_hash(&material(50.0)));
        assert_ne!(scene_hash(&material(50.0)), scene_hash(&material(60.0)));

        let texture = TextureHandle::create_gpu_backed(4, 4)?;
        let video = |generation| {
            vec![PaintCommand::ExternalTexture {
                texture,
                generation,
                rect: area,
                uv: [0.0, 0.0, 1.0, 1.0],
                shape: area,
                radii: [0.0; 4],
                clip: area,
                opacity: 1.0,
                filter: TextureFilter::Linear,
            }]
        };
        assert_eq!(scene_hash(&video(1)), scene_hash(&video(1)));
        assert_ne!(scene_hash(&video(1)), scene_hash(&video(2)), "a new image");
        Ok(())
    }

    #[test]
    fn only_what_is_inside_the_window_counts() {
        // The window is 100 by 100 in logical pixels.
        let shown = digest(&[shape(10.0)], &[]);
        assert_eq!(shown, digest(&[shape(10.0), shape(150.0)], &[]));
        assert_eq!(shown, digest(&[shape(-40.0), shape(10.0)], &[]));
        assert_ne!(shown, digest(&[shape(10.0), shape(90.0)], &[]));
        assert_ne!(shown, digest(&[shape(10.5)], &[]));
        assert_ne!(shown, digest(&[], &[]));
    }

    #[test]
    fn a_shape_out_of_its_clip_does_not_count() {
        let mut clipped = shape(60.0);
        clipped.clip_bounds = [0.0, 0.0, 100.0, 40.0];
        assert_eq!(digest(&[], &[]), digest(&[clipped], &[]));
    }

    #[test]
    fn a_shadow_that_reaches_the_window_counts() {
        let mut below = shape(110.0);
        assert_eq!(digest(&[], &[]), digest(&[below], &[]));
        below.shadow_data = [0.0, 20.0, 0.0, 0.5];
        assert_ne!(digest(&[], &[]), digest(&[below], &[]));
    }

    #[test]
    fn text_out_of_its_clip_does_not_count_and_visible_text_does() {
        let style = crate::core::metrics::UiMetrics::default()
            .type_style(crate::core::metrics::TypeRole::BodyMedium);
        let text = |clip_y: f32, word: &str| {
            let clip = [0.0, clip_y, 100.0, 20.0];
            TextDrawCommand::styled(word.to_owned(), 0.0, clip_y, &style, [1.0; 4], clip)
        };
        assert_eq!(digest(&[], &[]), digest(&[], &[text(120.0, "a")]));
        assert_ne!(
            digest(&[], &[text(20.0, "a")]),
            digest(&[], &[text(20.0, "b")])
        );
    }

    #[test]
    fn the_order_and_the_layer_count() {
        let (a, b) = (shape(10.0), shape(20.0));
        assert_ne!(digest(&[a, b], &[]), digest(&[b, a], &[]));
        let over = FlatScene {
            layers: [(&[], &[]), (&[a], &[])],
            background: [0.0; 4],
            size: [200, 200],
            scale: 2.0,
        };
        assert_ne!(digest(&[a], &[]), over.digest());
    }

    #[test]
    fn a_value_that_is_not_finite_is_taken_as_visible() {
        assert_ne!(digest(&[], &[]), digest(&[shape(f32::NAN)], &[]));
    }
}

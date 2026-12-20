//! The direct (flat) frame: base primitives and base text in one pass, then
//! overlay primitives and overlay text in a pass each, with the same counters the
//! ordered executor reports ([`CompositionStats`]) and an optional GPU
//! timestamp scope around all of them.
use super::{
    pipeline::PassWork, CompositionStats, GpuPrimitiveInstance, GpuProfiler, PrimitiveRenderer,
    RenderFrameParams, RenderTextParams, TextRenderer,
};
use iron_engine_core::core::widget::TextDrawCommand;

/// One flat frame's inputs.
#[derive(Debug)]
pub struct FlatFrame<'a> {
    /// Device used to record the frame's passes.
    pub device: &'a wgpu::Device,
    /// Queue used to upload per-frame data.
    pub queue: &'a wgpu::Queue,
    /// Encoder that records all passes of the frame.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Target texture view the frame is rendered into.
    pub view: &'a wgpu::TextureView,
    /// Target width in physical pixels.
    pub width: u32,
    /// Target height in physical pixels.
    pub height: u32,
    /// Scale factor applied to logical coordinates.
    pub scale_factor: f32,
    /// Color used to clear the target before drawing, premultiplied for a
    /// see-through window (`iron_engine_core::scene::blend::window_clear`).
    pub clear_color: wgpu::Color,
    /// Base primitive instances, drawn in the first pass.
    pub instances: &'a [GpuPrimitiveInstance],
    /// Base text draw commands, drawn after the primitives in the same pass.
    pub text: &'a [TextDrawCommand],
    /// Overlay primitive instances, drawn in the second pass.
    pub overlay_instances: &'a [GpuPrimitiveInstance],
    /// Overlay text draw commands, drawn in the last pass.
    pub overlay_text: &'a [TextDrawCommand],
}

/// [`window_clear`](iron_engine_core::scene::blend::window_clear) of a color
/// of wgpu.
pub(crate) fn window_clear(color: wgpu::Color) -> wgpu::Color {
    if color.a >= 1.0 {
        return color;
    }
    let wgpu::Color { r, g, b, a } = color;
    let [r, g, b, a] = iron_engine_core::scene::blend::window_clear([r, g, b, a].map(|v| v as f32));
    let [r, g, b, a] = [r, g, b, a].map(f64::from);
    wgpu::Color { r, g, b, a }
}

/// Encodes a flat frame and returns its counters. With a `profiler` whose
/// device has `TIMESTAMP_QUERY`, the passes are enclosed in a timestamp
/// scope and `gpu_profile_tag` names the sample that will arrive after the
/// host submits the encoder (`None` when the scope could not be encoded).
/// Atlas resets/drops are the text renderer's cumulative counters, like in
/// the ordered executor.
pub fn encode_flat_frame(
    frame: FlatFrame<'_>,
    primitives: &mut PrimitiveRenderer,
    text: Option<&mut TextRenderer>,
    profiler: Option<&GpuProfiler>,
) -> CompositionStats {
    let FlatFrame {
        device,
        queue,
        encoder,
        view,
        width,
        height,
        scale_factor,
        clear_color,
        instances,
        text: base_text,
        overlay_instances,
        overlay_text,
    } = frame;
    let mut text = text;
    let mut passes = |encoder: &mut wgpu::CommandEncoder| {
        let mut stats = CompositionStats::default();
        // 1 and 2. Base primitives (the pass clears the target) and base text
        // in one pass: opening a pass costs far more than a draw. The uploads
        // of both go first, as a pass cannot hold them.
        let mut base = RenderFrameParams {
            device,
            queue,
            encoder: &mut *encoder,
            view,
            width,
            height,
            scale_factor,
            clear_color,
            clear: true,
            instances,
        };
        let mut drawn = primitives.prepare(&mut base, false);
        drawn.render_passes = 1;
        let mut glyphs = PassWork::default();
        if let Some(text) = text.as_deref_mut() {
            text.begin_scene_at_scale(scale_factor);
            text.queue_commands(base_text);
            glyphs = text.prepare(
                &mut RenderTextParams {
                    device,
                    queue,
                    encoder: &mut *encoder,
                    view,
                    width,
                    height,
                    scale_factor,
                    is_overlay: false,
                },
                false,
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Base Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: primitives.target_operations(true, clear_color),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            primitives.draw(&mut pass, true, instances.len(), None, &mut drawn);
            if let Some(text) = text.as_deref() {
                text.draw(&mut pass, false, None, &mut glyphs);
            }
        }
        drawn.add_to(&mut stats, false);
        glyphs.add_to(&mut stats, true);
        // 3. Overlay primitives (menus, drag previews), without clearing.
        if !overlay_instances.is_empty() {
            primitives
                .render(RenderFrameParams {
                    device,
                    queue,
                    encoder: &mut *encoder,
                    view,
                    width,
                    height,
                    scale_factor,
                    clear_color,
                    clear: false,
                    instances: overlay_instances,
                })
                .add_to(&mut stats, false);
        }
        // 4. Overlay text.
        if !overlay_text.is_empty() {
            if let Some(text) = text.as_deref_mut() {
                text.begin_frame();
                text.queue_commands(overlay_text);
                text.render(RenderTextParams {
                    device,
                    queue,
                    encoder: &mut *encoder,
                    view,
                    width,
                    height,
                    scale_factor,
                    is_overlay: true,
                })
                .add_to(&mut stats, true);
            }
        }
        if let Some(text) = text.as_deref() {
            let atlas = text.atlas.stats();
            stats.glyph_atlas_resets = atlas.resets;
            stats.glyph_atlas_dropped = atlas.dropped_glyphs;
            stats.glyph_atlas_grows = atlas.grows;
            stats.glyph_atlas_compactions = atlas.compactions;
            stats.glyph_atlas_evicted = atlas.evicted_glyphs;
        }
        stats
    };
    let mut stats = match profiler {
        Some(profiler) => {
            let tag = super::profiler::next_gpu_tag();
            let (mut stats, measured) = profiler.try_measure(encoder, tag, &mut passes);
            stats.gpu_profile_tag = measured.then_some(tag);
            stats
        }
        None => passes(encoder),
    };
    stats.repainted_pixels = u64::from(width) * u64::from(height);
    stats
}

/// What one draw list produced last frame: one (hash, physical
/// bounds) per primitive or text run, in paint order.
type Digest = Vec<(u64, iron_engine_core::layout::LayoutRect)>;

/// Partial repaint of the flat frame.
///
/// The frame is drawn into a texture of its own that persists between
/// frames, then copied to the window. Only the region where the frame
/// changed is drawn again: each primitive and text run keeps a hash and its
/// physical bounds (the shadow margin of the vertex shader for primitives,
/// the shader clip for text), and the region is the union of the bounds of
/// every positionally differing entry, old and new. The window surface is
/// never read back, so a surface that does not keep its previous contents
/// (Android, any swapchain) is fine.
///
/// A whole frame is drawn when the texture is (re)created (first frame,
/// resize, rotation, a lost surface reported through
/// [`invalidate`](Self::invalidate)) and every
/// [`with_full_every`](Self::with_full_every) frames.
#[derive(Debug)]
pub struct FlatDamage {
    target: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// The persistent texture in the GPU memory tracker (admission
    /// budgets read it); dropped with the texture.
    target_memory: crate::memory::Allocation,
    previous: [Digest; 4],
    frames_since_full: u32,
    full_every: u32,
    show: bool,
    base: Vec<GpuPrimitiveInstance>,
    /// Clear color and scale of the last frame: pixels no primitive covers
    /// depend on them, so a change draws a whole frame.
    surface_key: Option<(wgpu::Color, f32, u64)>,
    /// The last frame went straight to the window, so the
    /// persistent frame is behind and the next one redraws it whole.
    stale: bool,
    /// A region above this fraction of the window goes straight to it.
    direct_above: f32,
    /// So does a frame that costs less drawn whole than in part.
    light_direct: bool,
}

impl Default for FlatDamage {
    fn default() -> Self {
        Self::new()
    }
}

impl FlatDamage {
    /// Partial repaint with a whole frame every 600 frames.
    pub fn new() -> Self {
        Self {
            target: None,
            target_memory: crate::memory::Allocation::default(),
            previous: Default::default(),
            frames_since_full: 0,
            full_every: 600,
            show: false,
            base: Vec::new(),
            surface_key: None,
            stale: false,
            direct_above: DIRECT_ABOVE,
            light_direct: false,
        }
    }
    /// Draws a whole frame every `frames` frames (at least 1: always whole).
    pub fn with_full_every(mut self, frames: u32) -> Self {
        self.full_every = frames.max(1);
        self
    }
    /// When the changed region covers more than `fraction` of the
    /// window (0.6 by default), the frame is drawn whole straight into the
    /// window, without the persistent frame and its copy; the next partial
    /// frame redraws the persistent frame whole. `1.0` or more never does.
    pub fn with_direct_above(mut self, fraction: f32) -> Self {
        self.direct_above = if fraction.is_nan() {
            DIRECT_ABOVE
        } else {
            fraction.max(0.0)
        };
        self
    }
    /// A light frame is drawn whole straight into the window: a partial one
    /// copies the whole window after the region, which costs more when little
    /// is painted over little. Off by default.
    pub fn with_light_frames_direct(mut self, on: bool) -> Self {
        self.light_direct = on;
        self
    }
    /// Debug mode: tints the repainted region of each frame on the window
    /// (never in the persistent texture, so it does not accumulate).
    pub fn set_show_damage(&mut self, show: bool) {
        self.show = show;
    }

    /// The repainted region is tinted.
    pub fn shows_damage(&self) -> bool {
        self.show
    }
    /// The next frame is drawn whole (surface lost or reconfigured).
    pub fn invalidate(&mut self) {
        self.target = None;
        self.target_memory = crate::memory::Allocation::default();
    }
    /// Bytes held by the persistent texture, for budgets: its pixels times
    /// the bytes of its format (8 with an EDR half-float surface; it
    /// counted 4 for every format).
    pub fn retained_bytes(&self) -> u64 {
        self.target.as_ref().map_or(0, |(t, _)| texture_bytes(t))
    }
    /// The window texture can take a copy of the persistent frame.
    pub fn supports(output: &wgpu::Texture) -> bool {
        output.usage().contains(wgpu::TextureUsages::COPY_DST)
    }
}

fn digest_primitives(
    list: &[GpuPrimitiveInstance],
    viewport: iron_engine_core::layout::LayoutRect,
    scale: f32,
    out: &mut Digest,
) {
    out.clear();
    out.extend(list.iter().map(|p| {
        (
            super::damage::hash_primitive(p),
            super::damage::primitive_bounds(p, super::Affine2::IDENTITY, &[], viewport, scale),
        )
    }));
}

fn digest_text(
    list: &[TextDrawCommand],
    viewport: iron_engine_core::layout::LayoutRect,
    scale: f32,
    out: &mut Digest,
) {
    out.clear();
    out.extend(list.iter().map(|t| {
        (
            super::damage::hash_text(t),
            super::damage::text_bounds(t, super::Affine2::IDENTITY, &[], viewport, scale),
        )
    }));
}

/// Drawing every list whole paints fewer pixels than drawing the `changed`
/// ones again and copying the `window`.
fn is_light(lists: &[Digest; 4], changed: u64, window: u64) -> bool {
    let painted: f64 = lists
        .iter()
        .flatten()
        .map(|(_, r)| f64::from(r.width.max(0.0)) * f64::from(r.height.max(0.0)))
        .sum();
    let window = window.max(1) as f64;
    painted * (1.0 - (changed as f64 / window).min(1.0)) <= window
}

/// Default fraction of the window above which a frame goes straight
/// to it ([`FlatDamage::with_direct_above`]).
const DIRECT_ABOVE: f32 = 0.6;

/// Most rectangles repainted in one frame; more changes merge into them.
const MAX_REGIONS: usize = 4;

/// One entry as the diff matches it: its hash and the bits of its bounds.
fn entry_key(e: &(u64, iron_engine_core::layout::LayoutRect)) -> (u64, [u32; 4]) {
    let r = e.1;
    (e.0, [r.x, r.y, r.width, r.height].map(f32::to_bits))
}

/// Adds to `regions` (see [`add_region`]) the bounds of what
/// differs between two frames by content, not by position: entries only
/// one frame has (the old bounds of what left, the new bounds of what came)
/// and common entries whose paint order changed. An entry entering the list
/// no longer marks every entry after it, which did not move on screen.
///
/// The common prefix and suffix are skipped; in between, each new entry
/// takes the first unmatched old entry with the same key, and the matched
/// entries off the longest increasing run of old positions are the ones
/// whose order changed.
fn changed_regions(
    old: &Digest,
    new: &Digest,
    regions: &mut Vec<iron_engine_core::layout::LayoutRect>,
) {
    let same =
        |a: &(u64, iron_engine_core::layout::LayoutRect),
         b: &(u64, iron_engine_core::layout::LayoutRect)| { entry_key(a) == entry_key(b) };
    let prefix = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (
        old.get(prefix..).unwrap_or_default(),
        new.get(prefix..).unwrap_or_default(),
    );
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let (old, new) = (
        old.get(..old.len() - suffix).unwrap_or_default(),
        new.get(..new.len() - suffix).unwrap_or_default(),
    );
    if old.is_empty() && new.is_empty() {
        return;
    }
    let mut unmatched: std::collections::HashMap<
        (u64, [u32; 4]),
        std::collections::VecDeque<usize>,
    > = std::collections::HashMap::with_capacity(old.len());
    for (i, e) in old.iter().enumerate() {
        unmatched.entry(entry_key(e)).or_default().push_back(i);
    }
    // Old position of each matched new entry, in new order.
    let mut matched: Vec<(usize, iron_engine_core::layout::LayoutRect)> = Vec::new();
    for e in new {
        match unmatched.get_mut(&entry_key(e)).and_then(|q| q.pop_front()) {
            Some(i) => matched.push((i, e.1)),
            None => add_region(regions, e.1),
        }
    }
    for e in unmatched.values().flatten().filter_map(|&i| old.get(i)) {
        add_region(regions, e.1);
    }
    let positions: Vec<usize> = matched.iter().map(|m| m.0).collect();
    let kept = super::damage::longest_increasing(&positions);
    for (k, (_, bounds)) in matched.iter().enumerate() {
        if !kept.get(k).copied().unwrap_or(false) {
            add_region(regions, *bounds);
        }
    }
}

fn area(r: iron_engine_core::layout::LayoutRect) -> f32 {
    r.width.max(0.0) * r.height.max(0.0)
}

/// Keeps at most [`MAX_REGIONS`] rectangles: `r` joins one it touches, else
/// gets its own, else joins the one that grows least. [`settle_regions`]
/// then merges rectangles a join made overlap, so no pixel is drawn twice.
fn add_region(
    regions: &mut Vec<iron_engine_core::layout::LayoutRect>,
    r: iron_engine_core::layout::LayoutRect,
) {
    if r.is_empty() {
        return;
    }
    if let Some(o) = regions.iter_mut().find(|o| !o.intersect(r).is_empty()) {
        *o = union_rect(*o, r);
        return;
    }
    if regions.len() < MAX_REGIONS {
        regions.push(r);
        return;
    }
    let growth = |o: &iron_engine_core::layout::LayoutRect| area(union_rect(*o, r)) - area(*o);
    if let Some(o) = regions
        .iter_mut()
        .min_by(|a, b| growth(a).total_cmp(&growth(b)))
    {
        *o = union_rect(*o, r);
    }
}

/// Merges overlapping rectangles until none overlap.
fn settle_regions(regions: &mut Vec<iron_engine_core::layout::LayoutRect>) {
    loop {
        let pair = (0..regions.len()).find_map(|i| {
            ((i + 1)..regions.len()).find_map(|j| {
                let (a, b) = (regions.get(i)?, regions.get(j)?);
                (!a.intersect(*b).is_empty()).then_some((i, j))
            })
        });
        let Some((i, j)) = pair else {
            return;
        };
        let other = regions.swap_remove(j);
        if let Some(slot) = regions.get_mut(i) {
            *slot = union_rect(*slot, other);
        }
    }
}

fn union_rect(
    a: iron_engine_core::layout::LayoutRect,
    b: iron_engine_core::layout::LayoutRect,
) -> iron_engine_core::layout::LayoutRect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    iron_engine_core::layout::LayoutRect::new(x, y, right - x, bottom - y)
}

/// Logical bytes of a texture: its pixels times the bytes of a texel of its
/// format (4 when the format has no plain texel size).
fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let texel = texture.format().block_copy_size(None).map_or(4, u64::from);
    u64::from(texture.width()) * u64::from(texture.height()) * texel
}

/// Merges the pixel rectangles that overlap. Regions disjoint in
/// logical units can share a row or column once rounded out to whole pixels,
/// and every region is drawn in the same pass: a shared pixel would be drawn
/// twice over itself (translucent text and edges blended twice).
fn settle_scissors(scissors: &mut Vec<[u32; 4]>) {
    let overlap = |a: &[u32; 4], b: &[u32; 4]| {
        a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
    };
    loop {
        let pair = (0..scissors.len()).find_map(|i| {
            ((i + 1)..scissors.len()).find_map(|j| {
                let (a, b) = (scissors.get(i)?, scissors.get(j)?);
                overlap(a, b).then_some((i, j))
            })
        });
        let Some((i, j)) = pair else {
            return;
        };
        let b = scissors.swap_remove(j);
        if let Some(a) = scissors.get_mut(i) {
            let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
            let x1 = (a[0] + a[2]).max(b[0] + b[2]);
            let y1 = (a[1] + a[3]).max(b[1] + b[3]);
            *a = [x0, y0, x1 - x0, y1 - y0];
        }
    }
}

/// Whole physical pixels covering `r`, inside the target.
fn scissor_of(
    r: iron_engine_core::layout::LayoutRect,
    width: u32,
    height: u32,
) -> Option<[u32; 4]> {
    if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() {
        return Some([0, 0, width, height]);
    }
    let x0 = r.x.floor().clamp(0.0, width as f32) as u32;
    let y0 = r.y.floor().clamp(0.0, height as f32) as u32;
    let x1 = (r.x + r.width).ceil().clamp(0.0, width as f32) as u32;
    let y1 = (r.y + r.height).ceil().clamp(0.0, height as f32) as u32;
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// An opaque rectangle of `color` covering the physical `scissor` (in
/// logical units), a little larger so its antialiased edge falls outside it.
fn fill(scissor: [u32; 4], scale: f32, color: [f32; 4]) -> GpuPrimitiveInstance {
    let s = scale.max(f32::EPSILON);
    let [x, y, w, h] = scissor.map(|v| v as f32 / s);
    let pad = 4.0 / s;
    let rect = [x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad];
    GpuPrimitiveInstance {
        bounds: rect,
        clip_bounds: rect,
        bg_color: color,
        ..Default::default()
    }
}

/// [`encode_flat_frame`] with partial repaint. `output` is the
/// texture behind `frame.view`; it must accept copies
/// ([`FlatDamage::supports`]), otherwise the whole frame is drawn straight
/// into it as before. The counters report the repainted region
/// (`damage_rect`, `repainted_pixels`, `partial_repaint`, `scene_reused`).
/// With a `profiler`, one timestamp scope encloses the whole frame: every
/// region pass and the copy to the window.
pub fn encode_flat_frame_damaged(
    frame: FlatFrame<'_>,
    output: &wgpu::Texture,
    damage: &mut FlatDamage,
    primitives: &mut PrimitiveRenderer,
    text: Option<&mut TextRenderer>,
    profiler: Option<&GpuProfiler>,
) -> CompositionStats {
    let Some(profiler) = profiler else {
        return damaged_frame(frame, output, damage, primitives, text);
    };
    let FlatFrame {
        device,
        queue,
        encoder,
        view,
        width,
        height,
        scale_factor,
        clear_color,
        instances,
        text: runs,
        overlay_instances,
        overlay_text,
    } = frame;
    let tag = super::profiler::next_gpu_tag();
    let (mut stats, measured) = profiler.try_measure(encoder, tag, |encoder| {
        damaged_frame(
            FlatFrame {
                device,
                queue,
                encoder,
                view,
                width,
                height,
                scale_factor,
                clear_color,
                instances,
                text: runs,
                overlay_instances,
                overlay_text,
            },
            output,
            damage,
            primitives,
            text,
        )
    });
    stats.gpu_profile_tag = measured.then_some(tag);
    stats
}

fn damaged_frame(
    frame: FlatFrame<'_>,
    output: &wgpu::Texture,
    damage: &mut FlatDamage,
    primitives: &mut PrimitiveRenderer,
    text: Option<&mut TextRenderer>,
) -> CompositionStats {
    if !FlatDamage::supports(output) || frame.width == 0 || frame.height == 0 {
        damage.invalidate();
        primitives.set_upload_diff(false);
        let mut text = text;
        if let Some(text) = text.as_deref_mut() {
            text.set_upload_diff(false);
        }
        let mut stats = encode_flat_frame(frame, primitives, text, None);
        stats.flat_damage = iron_engine_core::scene::FlatDamageState::NoCopySurface;
        return stats;
    }
    let (width, height, scale) = (frame.width, frame.height, frame.scale_factor);
    let format = output.format();
    let fresh = damage
        .target
        .as_ref()
        .is_none_or(|(t, _)| t.width() != width || t.height() != height || t.format() != format);
    let viewport = iron_engine_core::layout::LayoutRect::new(0.0, 0.0, width as f32, height as f32);
    let mut current: [Digest; 4] = Default::default();
    digest_primitives(frame.instances, viewport, scale, &mut current[0]);
    digest_text(frame.text, viewport, scale, &mut current[1]);
    digest_primitives(frame.overlay_instances, viewport, scale, &mut current[2]);
    digest_text(frame.overlay_text, viewport, scale, &mut current[3]);
    damage.frames_since_full += 1;
    // Pixels no primitive covers follow the clear color; glyphs follow the
    // fonts (one loaded late leaves the same text commands).
    let fonts = iron_engine_core::text::layout::TextLayout::font_revision();
    let surface_key = Some((frame.clear_color, scale, fonts));
    let restyled = std::mem::replace(&mut damage.surface_key, surface_key) != surface_key;
    let mut whole_reason = if fresh {
        Some(iron_engine_core::scene::FlatWholeReason::NewTarget)
    } else if restyled {
        Some(iron_engine_core::scene::FlatWholeReason::SurfaceChanged)
    } else if damage.frames_since_full >= damage.full_every {
        Some(iron_engine_core::scene::FlatWholeReason::Periodic)
    } else {
        None
    };
    let mut regions = Vec::new();
    if whole_reason.is_none() {
        for (old, new) in damage.previous.iter().zip(&current) {
            changed_regions(old, new, &mut regions);
        }
        settle_regions(&mut regions);
    }
    damage.previous = current;
    let mut scissors: Vec<[u32; 4]> = regions
        .into_iter()
        .filter_map(|r| scissor_of(r, width, height))
        .collect();
    settle_scissors(&mut scissors);
    // A change covering most of the window (scrolling, a full-screen
    // animation) is drawn whole straight into it: drawing the region into
    // the persistent frame and copying all of it would cost more.
    let window = u64::from(width) * u64::from(height);
    let changed: u64 = scissors
        .iter()
        .map(|s| u64::from(s[2]) * u64::from(s[3]))
        .sum();
    let large =
        whole_reason.is_none() && changed as f64 > f64::from(damage.direct_above) * window as f64;
    if large || (damage.light_direct && !damage.show && is_light(&damage.previous, changed, window))
    {
        damage.stale = true;
        // Same instance layout as a partial frame (empty fill slots first),
        // so the uploads of the next frames still diff against it.
        damage.base.clear();
        damage.base.extend(std::iter::repeat_n(
            GpuPrimitiveInstance::default(),
            MAX_REGIONS,
        ));
        damage.base.extend_from_slice(frame.instances);
        primitives.set_keep_target(false);
        primitives.set_damage_scissors(&[]);
        primitives.set_upload_diff(true);
        let mut text = text;
        if let Some(text) = text.as_deref_mut() {
            text.set_damage_scissors(&[]);
            text.set_upload_diff(true);
        }
        let mut stats = encode_flat_frame(
            FlatFrame {
                instances: &damage.base,
                ..frame
            },
            primitives,
            text,
            None,
        );
        stats.flat_damage = iron_engine_core::scene::FlatDamageState::Whole(if large {
            iron_engine_core::scene::FlatWholeReason::Large
        } else {
            iron_engine_core::scene::FlatWholeReason::Light
        });
        return stats;
    }
    if fresh {
        let texture = frame.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Persistent flat frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        damage.target_memory = primitives
            .memory()
            .allocate(texture_bytes(&texture), crate::GpuMemoryKind::FrameTexture);
        damage.target = Some((texture, view));
    }
    damage.target_memory.track(frame.encoder);
    // After a direct frame the persistent frame is behind: draw it whole.
    if whole_reason.is_none() && damage.stale {
        whole_reason = Some(iron_engine_core::scene::FlatWholeReason::AfterDirect);
    }
    let whole = whole_reason.is_some();
    if whole {
        damage.frames_since_full = 0;
        damage.stale = false;
        scissors = vec![[0, 0, width, height]];
    }
    let mut stats = CompositionStats::default();
    let Some((target_texture, target_view)) = damage.target.as_ref() else {
        return encode_flat_frame(frame, primitives, text, None);
    };
    if scissors.is_empty() {
        stats.scene_reused = true;
        stats.repainted_pixels = 0;
        stats.partial_repaint = true;
    } else {
        let clear = [
            frame.clear_color.r as f32,
            frame.clear_color.g as f32,
            frame.clear_color.b as f32,
            frame.clear_color.a as f32,
        ];
        // Each region is filled with the clear color, then everything is
        // drawn again clipped to it; outside them the previous frame stays.
        // The fills of every region go in one list, the same for each pass,
        // so the uploads of the passes agree. There are always MAX_REGIONS
        // of them (unused ones empty), so the scene keeps its place in the
        // buffer and only what changed in it is uploaded again.
        damage.base.clear();
        let fills = scissors
            .iter()
            .filter(|_| !whole)
            .map(|s| fill(*s, scale, clear));
        damage.base.extend(
            fills
                .chain(std::iter::repeat(GpuPrimitiveInstance::default()))
                .take(MAX_REGIONS),
        );
        damage.base.extend_from_slice(frame.instances);
        primitives.set_keep_target(!whole);
        primitives.set_upload_diff(true);
        let mut text = text;
        if let Some(text) = text.as_deref_mut() {
            text.set_upload_diff(true);
        }
        // One encoding for every region. Each pass draws its list
        // once per region, under that region's scissor; the scene, the
        // text and the uploads are prepared once. It drew a whole frame
        // per region (four passes each, all the text queued again), and a
        // later region could rewrite the glyph list an earlier one had
        // drawn with. The regions do not overlap (`settle_scissors`), so
        // nothing is drawn twice over itself.
        primitives.set_damage_scissors(&scissors);
        if let Some(text) = text.as_deref_mut() {
            text.set_damage_scissors(&scissors);
        }
        {
            let pass = encode_flat_frame(
                FlatFrame {
                    device: frame.device,
                    queue: frame.queue,
                    encoder: &mut *frame.encoder,
                    view: target_view,
                    width,
                    height,
                    scale_factor: scale,
                    clear_color: frame.clear_color,
                    instances: &damage.base,
                    text: frame.text,
                    overlay_instances: frame.overlay_instances,
                    overlay_text: frame.overlay_text,
                },
                primitives,
                text.as_deref_mut(),
                None,
            );
            stats.accumulate(&pass);
        }
        for scissor in &scissors {
            stats.repainted_pixels += u64::from(scissor[2]) * u64::from(scissor[3]);
            stats.damage_rect = Some(stats.damage_rect.map_or(*scissor, |d| {
                let (x0, y0) = (d[0].min(scissor[0]), d[1].min(scissor[1]));
                let x1 = (d[0] + d[2]).max(scissor[0] + scissor[2]);
                let y1 = (d[1] + d[3]).max(scissor[1] + scissor[3]);
                [x0, y0, x1 - x0, y1 - y0]
            }));
        }
        stats.damage_regions = scissors.len() as u32;
        primitives.set_damage_scissors(&[]);
        primitives.set_keep_target(false);
        if let Some(text) = &mut text {
            text.set_damage_scissors(&[]);
        }
        stats.partial_repaint = !whole;
    }
    stats.flat_damage = whole_reason.map_or(
        iron_engine_core::scene::FlatDamageState::Partial,
        iron_engine_core::scene::FlatDamageState::Whole,
    );
    frame.encoder.copy_texture_to_texture(
        target_texture.as_image_copy(),
        output.as_image_copy(),
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    stats.window_copy_bytes = window * u64::from(format.block_copy_size(None).unwrap_or(4));
    for scissor in scissors.iter().copied().filter(|_| damage.show) {
        let tint = GpuPrimitiveInstance {
            bg_color: [0.9, 0.1, 0.1, 0.25],
            ..fill(scissor, scale, [0.0; 4])
        };
        // A buffer of its own: the overlay buffer may already hold this
        // frame's overlay instances.
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            frame.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Damage highlight"),
                contents: bytemuck::bytes_of(&tint),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        primitives.set_damage_scissors(&[scissor]);
        primitives.render_prepared(
            super::RenderFrameParams {
                device: frame.device,
                queue: frame.queue,
                encoder: &mut *frame.encoder,
                view: frame.view,
                width,
                height,
                scale_factor: scale,
                clear_color: frame.clear_color,
                clear: false,
                instances: std::slice::from_ref(&tint),
            },
            Some(buffer.slice(..)),
        );
        primitives.set_damage_scissors(&[]);
    }
    stats
}

#[cfg(test)]
mod region_tests {
    use super::*;
    use iron_engine_core::layout::LayoutRect;

    /// Regions apart in dp that share a pixel once rounded out are
    /// merged, so the one pass that draws every region never draws a pixel
    /// twice; regions apart in pixels stay apart.
    #[test]
    fn regions_sharing_a_pixel_are_merged() {
        let a = scissor_of(LayoutRect::new(0.0, 0.0, 10.4, 5.0), 100, 100);
        let b = scissor_of(LayoutRect::new(10.6, 0.0, 5.0, 5.0), 100, 100);
        let far = scissor_of(LayoutRect::new(50.0, 50.0, 5.0, 5.0), 100, 100);
        let mut scissors: Vec<[u32; 4]> = [a, b, far].into_iter().flatten().collect();
        assert_eq!(scissors.len(), 3);
        settle_scissors(&mut scissors);
        assert_eq!(scissors, vec![[0, 0, 16, 5], [50, 50, 5, 5]]);
    }

    fn regions_of(rects: &[LayoutRect]) -> Vec<LayoutRect> {
        let mut regions = Vec::new();
        for r in rects {
            add_region(&mut regions, *r);
        }
        settle_regions(&mut regions);
        regions
    }

    /// Two changes far apart repaint two small areas, not the box around both.
    #[test]
    fn distant_changes_stay_apart() {
        let regions = regions_of(&[
            LayoutRect::new(0.0, 0.0, 10.0, 10.0),
            LayoutRect::new(900.0, 700.0, 10.0, 10.0),
        ]);
        assert_eq!(regions.len(), 2);
        assert!(regions.iter().map(|r| area(*r)).sum::<f32>() <= 200.0);
    }

    fn cards(n: usize) -> Digest {
        (0..n)
            .map(|i| {
                let (x, y) = ((i % 20) as f32 * 50.0, (i / 20) as f32 * 40.0);
                (i as u64 + 1, LayoutRect::new(x, y, 40.0, 30.0))
            })
            .collect()
    }

    fn changed(old: &Digest, new: &Digest) -> Vec<LayoutRect> {
        let mut regions = Vec::new();
        changed_regions(old, new, &mut regions);
        settle_regions(&mut regions);
        regions
    }

    /// One item entering the list near the front repaints only that
    /// item, not every item after it (they did not move on screen).
    #[test]
    fn an_inserted_item_repaints_only_itself() {
        let old = cards(200);
        let mut new = old.clone();
        let badge = LayoutRect::new(5.0, 5.0, 10.0, 10.0);
        new.insert(1, (9_999, badge));
        let regions = changed(&old, &new);
        let total: f32 = regions.iter().map(|r| area(*r)).sum();
        assert!(total <= area(badge) + 0.01, "{regions:?}");
        // And the same item leaving.
        let regions = changed(&new, &old);
        let total: f32 = regions.iter().map(|r| area(*r)).sum();
        assert!(total <= area(badge) + 0.01, "{regions:?}");
    }

    /// Two overlapping items that swap paint order repaint where
    /// they overlap (the pixels that change), though both still exist.
    #[test]
    fn a_paint_order_swap_repaints_the_swapped_items() {
        let a = (1, LayoutRect::new(0.0, 0.0, 40.0, 30.0));
        let b = (2, LayoutRect::new(20.0, 10.0, 40.0, 30.0));
        let c = (3, LayoutRect::new(500.0, 500.0, 40.0, 30.0));
        let regions = changed(&vec![a, b, c], &vec![b, a, c]);
        let overlap = a.1.intersect(b.1);
        assert!(
            regions
                .iter()
                .any(|g| area(g.intersect(overlap)) >= area(overlap) - 0.01),
            "{overlap:?} not covered by {regions:?}"
        );
        assert!(
            regions.iter().all(|g| g.intersect(c.1).is_empty()),
            "the untouched item is not repainted: {regions:?}"
        );
    }

    /// Never more than four areas, and none overlapping (no pixel twice).
    #[test]
    fn many_changes_merge_into_four_disjoint_areas() {
        let rects: Vec<LayoutRect> = (0..40)
            .map(|i| LayoutRect::new((i * 37 % 800) as f32, (i * 53 % 600) as f32, 30.0, 30.0))
            .collect();
        let regions = regions_of(&rects);
        assert!(regions.len() <= MAX_REGIONS);
        for (i, a) in regions.iter().enumerate() {
            for b in regions.iter().skip(i + 1) {
                assert!(a.intersect(*b).is_empty(), "{a:?} overlaps {b:?}");
            }
        }
        for r in &rects {
            assert!(
                regions
                    .iter()
                    .any(|g| area(g.intersect(*r)) >= area(*r) - 0.01),
                "{r:?} not covered"
            );
        }
    }
}

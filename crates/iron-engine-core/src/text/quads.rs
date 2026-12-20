//! Text draw commands turned into glyph quads: shaping, atlas lookups, pixel
//! snapping and the cache of shaped runs. No GPU object lives here, so every
//! renderer queues text the same way and only draws the quads its own way.
#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.

mod styled;

use crate::core::widget::TextDrawCommand;
use crate::text::atlas::{CachedGlyph, GlyphAtlas};
use crate::text::layout::TextLayout;
#[cfg(feature = "gpu-pod")]
use bytemuck::{Pod, Zeroable};

/// Offset added to `u` of color glyph instances: `u >= 1.5` samples the RGBA page.
pub const COLOR_GLYPH_U_OFFSET: f32 = 2.0;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
#[cfg_attr(feature = "gpu-pod", derive(Pod, Zeroable))]
/// One glyph quad: destination, atlas coordinates, color and clip rectangle.
pub struct GpuGlyphInstance {
    /// Destination rectangle (x, y, width, height).
    pub bounds: [f32; 4],
    /// Glyph rectangle in atlas UV space.
    pub uv_bounds: [f32; 4],
    /// Glyph tint color (RGBA).
    pub color: [f32; 4],
    /// Clip rectangle the glyph is restricted to.
    pub clip_bounds: [f32; 4],
}

/// Upper bound of cached runs; past it the cache restarts at the next scene.
const RUN_CACHE_MAX_RUNS: usize = 8192;

/// One shaped glyph of a cached run and its atlas lookup (`None` = no bitmap).
#[derive(Clone, Copy)]
struct RunGlyph {
    x_offset: f32,
    y_offset: f32,
    advance: f32,
    glyph: Option<CachedGlyph>,
}

/// Places a run's glyphs at the pen position, snapped to the physical pixel grid.
fn emit_run(
    out: &mut Vec<GpuGlyphInstance>,
    run: &[RunGlyph],
    start_x: f32,
    baseline_y: f32,
    scale: f32,
    color: [f32; 4],
    clip_bounds: [f32; 4],
) {
    let snap = |v: f32| (v * scale).round() / scale;
    let mut pen_x = start_x;
    for g in run {
        if let Some(glyph) = g.glyph {
            if glyph.width > 0.0 && glyph.height > 0.0 {
                let gx = snap(pen_x + g.x_offset) + glyph.left / scale;
                let gy = snap(baseline_y - g.y_offset) - glyph.top / scale;
                let mut uv_bounds = glyph.uv_bounds;
                if glyph.color {
                    uv_bounds[0] += COLOR_GLYPH_U_OFFSET;
                    uv_bounds[2] += COLOR_GLYPH_U_OFFSET;
                }
                out.push(GpuGlyphInstance {
                    bounds: [gx, gy, glyph.width / scale, glyph.height / scale],
                    uv_bounds,
                    color,
                    clip_bounds,
                });
            }
        }
        pen_x += g.advance;
    }
}

/// Cached runs: (size, weight, raster px bits) -> text -> glyphs.
type RunCache = std::collections::HashMap<
    (u32, u16, u32),
    std::collections::HashMap<Box<str>, Box<[RunGlyph]>>,
>;

/// The state that turns text commands into glyph quads between frames: the
/// raster scale of the scene and the shaped runs already looked up in the
/// atlas. The renderer owns the [`GlyphAtlas`] and the list of quads and
/// passes both to every call.
pub struct GlyphRuns {
    raster_scale: f32,
    reset_this_scene: bool,
    /// Atlas lookups of already shaped runs, by (size, weight, raster px bits)
    /// and text. Valid only for `run_cache_epoch` and `run_cache_revision`.
    run_cache: RunCache,
    run_cache_len: usize,
    run_cache_epoch: u64,
    run_cache_revision: u64,
    /// Runs with effects (italic, word spacing, decoration, shadows), same
    /// validity as `run_cache`.
    styled_cache: styled::StyledCache,
}

impl std::fmt::Debug for GlyphRuns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphRuns")
            .field("raster_scale", &self.raster_scale)
            .field("run_cache_len", &self.run_cache_len)
            .finish_non_exhaustive()
    }
}

impl Default for GlyphRuns {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphRuns {
    /// An empty cache at raster scale 1.
    pub fn new() -> Self {
        Self {
            raster_scale: 1.0,
            reset_this_scene: false,
            run_cache: std::collections::HashMap::new(),
            run_cache_len: 0,
            run_cache_epoch: 0,
            run_cache_revision: 0,
            styled_cache: std::collections::HashMap::new(),
        }
    }

    /// Starts a scene rasterized at `scale` physical pixels per logical unit
    /// (queued geometry stays logical). Drops the cached runs when the fonts
    /// changed or the cache is past its bound.
    pub fn begin_scene(&mut self, atlas: &mut GlyphAtlas, scale: f32) {
        self.raster_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        atlas.prepare_scene();
        let revision = TextLayout::synced_font_revision();
        if revision != self.run_cache_revision || self.run_cache_len > RUN_CACHE_MAX_RUNS {
            self.clear_run_cache();
            self.run_cache_revision = revision;
        }
        self.reset_this_scene = false;
    }

    /// The raster scale of the commands queued next, for content under a
    /// transform (clamped to 1/8..16; not finite means 1).
    pub fn set_transform_raster_scale(&mut self, scale: f32) {
        self.raster_scale = if scale.is_finite() {
            scale.clamp(0.125, 16.0)
        } else {
            1.0
        };
    }

    /// Queues formatted text with a type style weight (`0` = theme weight),
    /// using the real typographic shaping to position glyphs, combining
    /// diacritical marks, ligatures and ZWJ sequences.
    ///
    /// Glyphs are rasterized at the exact physical size `size_pt * scale`
    /// and their origin is snapped to the physical pixel grid, so hinted stems stay
    /// crisp and bitmaps match the logical advances at fractional DPI.
    #[allow(clippy::too_many_arguments)]
    pub fn queue_text_weighted(
        &mut self,
        atlas: &mut GlyphAtlas,
        out: &mut Vec<GpuGlyphInstance>,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        size_pt: u32,
        weight: u16,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        if text.is_empty() || clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        let px = size_pt as f32 * scale;
        let epoch = atlas.cache_epoch();
        if epoch != self.run_cache_epoch {
            self.clear_run_cache();
            self.run_cache_epoch = epoch;
        }
        let key = (size_pt, weight, px.to_bits());
        if let Some(run) = self.run_cache.get(&key).and_then(|runs| runs.get(text)) {
            emit_run(out, run, start_x, baseline_y, scale, color, clip_bounds);
            return;
        }
        let layout = TextLayout::shape_weighted(text, size_pt, weight);
        let overflows = atlas.stats().overflow_events;
        let run: Box<[RunGlyph]> = layout
            .glyphs
            .iter()
            .map(|g| RunGlyph {
                x_offset: g.x_offset,
                y_offset: g.y_offset,
                advance: g.advance,
                glyph: atlas.get_or_rasterize_shaped_px(g, px),
            })
            .collect();
        emit_run(out, &run, start_x, baseline_y, scale, color, clip_bounds);
        // A run that hit a full atlas is retried next time instead of keeping
        // its dropped glyphs; the atlas epoch covers resets.
        if atlas.stats().overflow_events == overflows && atlas.cache_epoch() == epoch {
            self.run_cache
                .entry(key)
                .or_default()
                .insert(Box::from(text), run);
            self.run_cache_len += 1;
        }
    }

    fn clear_run_cache(&mut self) {
        self.run_cache.clear();
        self.styled_cache.clear();
        self.run_cache_len = 0;
    }

    /// Queues widget text commands (text, Material Symbols and vector icons).
    ///
    /// If the atlas fills up while queuing, it grows (or, at its
    /// maximum size, evicts the least recently used rasters) and the whole
    /// list is queued again so every instance uses the new UVs; a full reset
    /// is the last resort, once per frame, so no glyph of this frame is lost.
    /// Glyphs already queued earlier in the same frame keep this method from
    /// moving rasters (their UVs would be invalidated); the next scene then
    /// makes room. Glyphs that still do not fit are counted in
    /// `atlas.stats().dropped_glyphs`.
    pub fn queue_commands(
        &mut self,
        atlas: &mut GlyphAtlas,
        out: &mut Vec<GpuGlyphInstance>,
        commands: &[TextDrawCommand],
    ) {
        let fresh_frame = out.is_empty();
        let before = atlas.stats().overflow_events;
        let epoch = atlas.cache_epoch();
        atlas.set_moves_allowed(fresh_frame);
        self.queue_commands_once(atlas, out, commands);
        atlas.set_moves_allowed(true);
        if !fresh_frame {
            return;
        }
        if atlas.cache_epoch() != epoch && atlas.stats().overflow_events == before {
            // Rasters moved (grow or repack) but all fit: queue with new UVs.
            out.clear();
            self.queue_commands_once(atlas, out, commands);
        } else if !self.reset_this_scene && atlas.stats().overflow_events != before {
            atlas.reset();
            self.reset_this_scene = true;
            out.clear();
            self.queue_commands_once(atlas, out, commands);
        }
    }

    /// Queues `commands` once, with no retry when rasters move in the atlas.
    pub fn queue_commands_once(
        &mut self,
        atlas: &mut GlyphAtlas,
        out: &mut Vec<GpuGlyphInstance>,
        commands: &[TextDrawCommand],
    ) {
        for cmd in commands {
            if let Some(symbol) = cmd.material_symbol {
                self.queue_symbol(
                    atlas,
                    out,
                    symbol,
                    cmd.effects.variations,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.color,
                    cmd.clip_bounds,
                );
            } else if let Some(path) = cmd.vector_data() {
                self.queue_icon(
                    atlas,
                    out,
                    path,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.color,
                    cmd.clip_bounds,
                );
            } else if !cmd.effects.is_none() {
                let epoch = atlas.cache_epoch();
                if epoch != self.run_cache_epoch {
                    self.clear_run_cache();
                    self.run_cache_epoch = epoch;
                }
                styled::queue_styled(atlas, &mut self.styled_cache, out, cmd, self.raster_scale);
            } else {
                self.queue_text_weighted(
                    atlas,
                    out,
                    &cmd.text,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.weight,
                    cmd.color,
                    cmd.clip_bounds,
                );
            }
        }
    }

    /// Queues a Material Symbol centered in its `size` box, with clipping.
    #[allow(clippy::too_many_arguments)]
    pub fn queue_symbol(
        &mut self,
        atlas: &mut GlyphAtlas,
        out: &mut Vec<GpuGlyphInstance>,
        symbol: (char, md3_icons::MaterialSymbolStyle),
        axes: crate::text::opentype::FontVariations,
        x: f32,
        y: f32,
        size: u32,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        let (codepoint, style) = symbol;
        if clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        if let Some(glyph) =
            atlas.get_or_rasterize_symbol_with(codepoint, style, axes, size as f32 * scale)
        {
            out.push(GpuGlyphInstance {
                bounds: [
                    x + (size as f32 - glyph.width / scale) * 0.5,
                    y + (size as f32 - glyph.height / scale) * 0.5,
                    glyph.width / scale,
                    glyph.height / scale,
                ],
                uv_bounds: glyph.uv_bounds,
                color,
                clip_bounds,
            });
        }
    }

    /// Queues an icon rasterized from `path_data` at `size_dp` scaled to pixels; skipped when the clip is empty.
    #[allow(clippy::too_many_arguments)]
    pub fn queue_icon(
        &mut self,
        atlas: &mut GlyphAtlas,
        out: &mut Vec<GpuGlyphInstance>,
        path_data: &str,
        x: f32,
        y: f32,
        size_dp: u32,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        if clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        if let Some(glyph) = atlas.get_or_rasterize_icon_px(path_data, size_dp as f32 * scale) {
            out.push(GpuGlyphInstance {
                bounds: [x, y, glyph.width / scale, glyph.height / scale],
                uv_bounds: glyph.uv_bounds,
                color,
                clip_bounds,
            });
        }
    }
}

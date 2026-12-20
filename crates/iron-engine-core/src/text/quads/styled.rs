//! Text runs with effects: italic, word spacing (justification),
//! decoration lines and shadows, turned into glyph quads of the text pipeline.
//!
//! Plain runs never come here (`TextEffects::is_none`), so their instances are
//! exactly the ones of the plain path. A styled run is shaped once and kept
//! with its atlas lookups, its decoration metrics and the shadow rasters it
//! used, so a steady frame only emits quads.
#![allow(clippy::indexing_slicing)] // Hot per-frame path, indices from the same loops.

use super::{GpuGlyphInstance, COLOR_GLYPH_U_OFFSET};
use crate::core::widget::TextDrawCommand;
use crate::text::atlas::GlyphAtlas;
use crate::text::effects::{DecorationLines, TextDecoration, TextInk, TextShadow};
use crate::text::layout::{is_word_separator, TextLayout};
use crate::text::CachedGlyph;
use std::collections::HashMap;
use std::sync::Arc;

/// Decoration positions of a run's primary face, in dp.
#[derive(Debug, Clone, Copy, Default)]
struct DecorationMetrics {
    /// Baseline down to the top of the underline.
    underline: f32,
    /// Font underline/strikeout thickness.
    stroke: f32,
    /// Baseline up to the top of the strikeout stroke.
    strike: f32,
    /// Baseline up to the ascent (overline).
    ascent: f32,
}

/// One shaped glyph of a styled run.
#[derive(Clone, Copy)]
struct StyledGlyph {
    x_offset: f32,
    y_offset: f32,
    advance: f32,
    /// A word separator: word spacing goes after it.
    separator: bool,
    glyph: Option<CachedGlyph>,
}

/// A styled run kept between frames.
pub(super) struct StyledRun {
    layout: Arc<TextLayout>,
    glyphs: Box<[StyledGlyph]>,
    separators: usize,
    advance: f32,
    metrics: DecorationMetrics,
    /// Shadow rasters by blur key (1/16 px), one per glyph.
    shadows: Vec<(u32, Box<[Option<CachedGlyph>]>)>,
    /// Outline rasters by width key (1/16 px), one per glyph.
    strokes: Vec<(u32, Box<[Option<CachedGlyph>]>)>,
}

/// Steps a gradient is drawn in: enough for the eye not to find them.
const GRADIENT_STEPS: f32 = 96.0;

/// Cuts the mask quads of `out` from `start` on into cells of whole physical
/// pixels, each in its color of the gradient. The cells share their edges and
/// their atlas texels with the quad they come from, so the letters are the
/// same; a gradient along one axis is cut along that axis only.
fn fill_with_gradient(
    out: &mut Vec<GpuGlyphInstance>,
    start: usize,
    ink: &TextInk,
    (x, baseline): (f32, f32),
    scale: f32,
    text_color: [f32; 4],
) {
    let [ax, ay, width, height] = ink.area;
    let Some(sampler) = ink.gradient.as_ref().and_then(|g| g.sampler(width, height)) else {
        return;
    };
    let (left, top) = (x + ax, baseline + ay);
    let side = (sampler.extent() * scale / GRADIENT_STEPS).round().max(2.0);
    let axes = sampler.axes();
    let quads = out.split_off(start.min(out.len()));
    for quad in quads {
        // Emoji and lines with a color of their own keep it.
        if quad.uv_bounds[0] >= COLOR_GLYPH_U_OFFSET || quad.color != text_color {
            out.push(quad);
            continue;
        }
        let [qx, qy, qw, qh] = quad.bounds;
        // Cuts on a grid of the text, so neighbours agree on the color.
        let cuts = |from: f32, size: f32, cut: bool| {
            let mut cuts = vec![0.0];
            if cut {
                let first = (from * scale).round();
                let mut at = ((first / side).floor() + 1.0) * side;
                while at < first + size * scale {
                    cuts.push((at - first) / scale);
                    at += side;
                }
            }
            cuts.push(size);
            cuts
        };
        let (columns, rows) = (cuts(qx, qw, axes[0]), cuts(qy, qh, axes[1]));
        let [u0, v0, u1, v1] = quad.uv_bounds;
        for row in rows.windows(2) {
            for column in columns.windows(2) {
                let (x0, x1, y0, y1) = (column[0], column[1], row[0], row[1]);
                let u = |x: f32| u0 + (u1 - u0) * x / qw;
                let v = |y: f32| v0 + (v1 - v0) * y / qh;
                let mut color =
                    sampler.color_at(qx + (x0 + x1) * 0.5 - left, qy + (y0 + y1) * 0.5 - top);
                color[3] *= text_color[3];
                out.push(GpuGlyphInstance {
                    bounds: [qx + x0, qy + y0, x1 - x0, y1 - y0],
                    uv_bounds: [u(x0), v(y0), u(x1), v(y1)],
                    color,
                    clip_bounds: quad.clip_bounds,
                });
            }
        }
    }
}

/// Styled runs by (size, weight, font options, raster px bits) and text.
pub(super) type StyledCache =
    HashMap<(u32, u16, crate::text::opentype::FontOptions, u32), HashMap<Box<str>, StyledRun>>;

fn blur_bits(blur_px: f32) -> u32 {
    (blur_px.max(0.0) * 16.0).round() as u32
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

fn shape_run(atlas: &mut GlyphAtlas, cmd: &TextDrawCommand, px: f32) -> StyledRun {
    let text = cmd.text.as_str();
    let layout = TextLayout::shape_with(text, cmd.size_pt, cmd.weight, &cmd.effects.font());
    let mut separators = 0;
    let glyphs: Box<[StyledGlyph]> = layout
        .glyphs
        .iter()
        .map(|g| {
            let separator = text
                .get(g.cluster as usize..g.cluster_end as usize)
                .is_some_and(|c| !c.is_empty() && c.chars().all(is_word_separator));
            separators += usize::from(separator);
            StyledGlyph {
                x_offset: g.x_offset,
                y_offset: g.y_offset,
                advance: g.advance,
                separator,
                glyph: atlas.get_or_rasterize_shaped_px(g, px),
            }
        })
        .collect();
    let face = layout
        .glyphs
        .first()
        .map(|g| g.font.clone())
        .or_else(TextLayout::primary_face);
    let size = cmd.size_pt as f32;
    let metrics = face.map_or(
        DecorationMetrics {
            underline: size * 0.1,
            stroke: (size / 14.0).max(1.0),
            strike: size * 0.3,
            ascent: size * 0.9,
        },
        |face| {
            let m = face.font_ref().metrics(face.coords()).scale(size);
            let stroke = if m.stroke_size > 0.0 {
                m.stroke_size
            } else {
                size / 14.0
            };
            DecorationMetrics {
                underline: -m.underline_offset,
                stroke,
                strike: if m.strikeout_offset > 0.0 {
                    m.strikeout_offset
                } else {
                    m.x_height * 0.5 + stroke * 0.5
                },
                ascent: m.ascent,
            }
        },
    );
    StyledRun {
        advance: layout.width,
        layout,
        glyphs,
        separators,
        metrics,
        shadows: Vec::new(),
        strokes: Vec::new(),
    }
}

/// Places glyph quads at the pen position, snapped to physical pixels, with
/// `spacing` dp after each separator; `rasters` overrides the run's rasters.
#[allow(clippy::too_many_arguments)]
fn emit_glyphs(
    out: &mut Vec<GpuGlyphInstance>,
    run: &StyledRun,
    rasters: Option<&[Option<CachedGlyph>]>,
    x: f32,
    baseline: f32,
    spacing: f32,
    scale: f32,
    color: [f32; 4],
    clip: [f32; 4],
    force_mask: bool,
) {
    let snap = |v: f32| (v * scale).round() / scale;
    let mut pen = x;
    for (i, g) in run.glyphs.iter().enumerate() {
        let raster = match rasters {
            Some(list) => list.get(i).copied().flatten(),
            None => g.glyph,
        };
        if let Some(glyph) = raster.filter(|r| r.width > 0.0 && r.height > 0.0) {
            let gx = snap(pen + g.x_offset) + glyph.left / scale;
            let gy = snap(baseline - g.y_offset) - glyph.top / scale;
            let mut uv_bounds = glyph.uv_bounds;
            if glyph.color && !force_mask {
                uv_bounds[0] += COLOR_GLYPH_U_OFFSET;
                uv_bounds[2] += COLOR_GLYPH_U_OFFSET;
            }
            out.push(GpuGlyphInstance {
                bounds: [gx, gy, glyph.width / scale, glyph.height / scale],
                uv_bounds,
                color,
                clip_bounds: clip,
            });
        }
        pen += g.advance + if g.separator { spacing } else { 0.0 };
    }
}

/// Which decoration lines to draw in one pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Underline and overline: under the glyphs.
    Under,
    /// Line-through: over the glyphs.
    Over,
}

#[allow(clippy::too_many_arguments)]
fn emit_decoration(
    out: &mut Vec<GpuGlyphInstance>,
    atlas: &mut GlyphAtlas,
    run: &StyledRun,
    decoration: &TextDecoration,
    layer: Layer,
    (x, baseline, width): (f32, f32, f32),
    scale: f32,
    blur_px: f32,
    color: [f32; 4],
    clip: [f32; 4],
) {
    if width <= 0.0 {
        return;
    }
    let m = run.metrics;
    let thickness_dp = decoration.thickness.unwrap_or(m.stroke);
    let t = (thickness_dp * scale).round().max(1.0) as u32;
    let t_dp = t as f32 / scale;
    // The unblurred tile gives the distance from the top of the line to its
    // center; a blurred one (shadow) is fetched after it, so it is the last
    // raster touched before its quads are emitted.
    let Some(base) = atlas.get_or_rasterize_decoration(decoration.style, t, 0.0) else {
        return;
    };
    let band = base.center / scale;
    let tile = if blur_px > 0.0 {
        match atlas.get_or_rasterize_decoration(decoration.style, t, blur_px) {
            Some(tile) => tile,
            None => return,
        }
    } else {
        base
    };
    let glyph = tile.glyph;
    if glyph.width <= 0.0 || glyph.height <= 0.0 {
        return;
    }
    let mut tops: [Option<f32>; 3] = [None; 3];
    if layer == Layer::Under {
        if decoration.lines.contains(DecorationLines::UNDERLINE) {
            tops[0] = Some(baseline + decoration.underline_offset.unwrap_or(m.underline));
        }
        if decoration.lines.contains(DecorationLines::OVERLINE) {
            tops[1] = Some(baseline - m.ascent);
        }
    } else if decoration.lines.contains(DecorationLines::LINE_THROUGH) {
        tops[2] = Some(baseline - m.strike + t_dp * 0.5 - band);
    }
    let snap = |v: f32| (v * scale).round() / scale;
    let height = glyph.height / scale;
    let line_clip = intersect(clip, [x, -1.0e6, width, 2.0e6]);
    for top in tops.into_iter().flatten() {
        let center = top + band;
        let y = snap(center - tile.center / scale);
        if tile.period == 0 {
            // Constant profile: one quad sampling the tile's middle column.
            let [u0, v0, u1, v1] = glyph.uv_bounds;
            let u = (u0 + u1) * 0.5;
            out.push(GpuGlyphInstance {
                bounds: [snap(x), y, snap(x + width) - snap(x), height],
                uv_bounds: [u, v0, u, v1],
                color,
                clip_bounds: line_clip,
            });
        } else {
            let step = tile.period as f32 / scale;
            let mut tx = snap(x);
            while tx < x + width {
                out.push(GpuGlyphInstance {
                    bounds: [tx, y, glyph.width / scale, height],
                    uv_bounds: glyph.uv_bounds,
                    color,
                    clip_bounds: line_clip,
                });
                tx += step;
            }
        }
    }
}

/// Queues the quads of a run with effects: shadows (last first), underline
/// and overline, glyphs, line-through.
pub(super) fn queue_styled(
    atlas: &mut GlyphAtlas,
    cache: &mut StyledCache,
    out: &mut Vec<GpuGlyphInstance>,
    cmd: &TextDrawCommand,
    scale: f32,
) -> bool {
    let text = cmd.text.as_str();
    if text.is_empty() || cmd.clip_bounds[2] <= 0.0 || cmd.clip_bounds[3] <= 0.0 {
        return true;
    }
    let px = cmd.size_pt as f32 * scale;
    let effects = &cmd.effects;
    let key = (cmd.size_pt, cmd.weight, effects.font(), px.to_bits());
    let overflows = atlas.stats().overflow_events;
    let runs = cache.entry(key).or_default();
    if !runs.contains_key(text) {
        let run = shape_run(atlas, cmd, px);
        runs.insert(Box::from(text), run);
    }
    let Some(run) = runs.get_mut(text) else {
        return false;
    };
    let spacing = effects.word_spacing;
    let width = run.advance + spacing * run.separators as f32;
    let (x, baseline, clip) = (cmd.x, cmd.baseline_y, cmd.clip_bounds);
    let decoration = effects.decoration.filter(|d| !d.is_none());
    let shadows: &[TextShadow] = effects.shadows.as_deref().unwrap_or(&[]);
    for shadow in shadows.iter().rev() {
        let blur_px = shadow.blur * scale;
        let bits = blur_bits(blur_px);
        let any_color = run.glyphs.iter().any(|g| g.glyph.is_some_and(|c| c.color));
        let needs_raster = bits > 0 || any_color;
        if needs_raster && !run.shadows.iter().any(|(b, _)| *b == bits) {
            let rasters: Box<[Option<CachedGlyph>]> = run
                .layout
                .glyphs
                .iter()
                .map(|g| atlas.get_or_rasterize_shadow_px(g, px, blur_px))
                .collect();
            run.shadows.push((bits, rasters));
        }
        let rasters = run
            .shadows
            .iter()
            .find(|(b, _)| needs_raster && *b == bits)
            .map(|(_, r)| &r[..]);
        let (sx, sy) = (x + shadow.dx, baseline + shadow.dy);
        if let Some(decoration) = decoration {
            for layer in [Layer::Under, Layer::Over] {
                emit_decoration(
                    out,
                    atlas,
                    run,
                    &decoration,
                    layer,
                    (sx, sy, width),
                    scale,
                    blur_px,
                    shadow.color,
                    clip,
                );
            }
        }
        emit_glyphs(
            out,
            run,
            rasters,
            sx,
            sy,
            spacing,
            scale,
            shadow.color,
            clip,
            true,
        );
    }
    let ink = effects.ink.as_deref();
    if let Some(stroke) = ink.and_then(|i| i.stroke).filter(|s| s.width > 0.0) {
        let reach = stroke.width * scale;
        let bits = blur_bits(reach);
        if !run.strokes.iter().any(|(b, _)| *b == bits) {
            let rasters = run
                .layout
                .glyphs
                .iter()
                .map(|g| atlas.get_or_rasterize_stroke_px(g, px, reach))
                .collect();
            run.strokes.push((bits, rasters));
        }
        let rasters = run.strokes.iter().find(|(b, _)| *b == bits);
        emit_glyphs(
            out,
            run,
            rasters.map(|(_, r)| &r[..]),
            x,
            baseline,
            spacing,
            scale,
            stroke.color,
            clip,
            true,
        );
    }
    let painted = out.len();
    let line_color = |d: &TextDecoration| d.color.unwrap_or(cmd.color);
    if let Some(decoration) = decoration {
        emit_decoration(
            out,
            atlas,
            run,
            &decoration,
            Layer::Under,
            (x, baseline, width),
            scale,
            0.0,
            line_color(&decoration),
            clip,
        );
    }
    emit_glyphs(
        out, run, None, x, baseline, spacing, scale, cmd.color, clip, false,
    );
    if let Some(decoration) = decoration {
        emit_decoration(
            out,
            atlas,
            run,
            &decoration,
            Layer::Over,
            (x, baseline, width),
            scale,
            0.0,
            line_color(&decoration),
            clip,
        );
    }
    if let Some(ink) = ink.filter(|ink| ink.gradient.is_some()) {
        fill_with_gradient(out, painted, ink, (x, baseline), scale, cmd.color);
    }
    // A run that hit a full atlas is shaped again next time.
    if atlas.stats().overflow_events != overflows {
        if let Some(runs) = cache.get_mut(&key) {
            runs.remove(text);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::effects::{DecorationStyle, TextDecoration, TextStroke};
    use crate::text::FontSourceConfig;

    fn atlas() -> GlyphAtlas {
        let roboto: &[u8] =
            include_bytes!("../../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        let _ = TextLayout::set_primary_font(Arc::from(roboto), 0);
        GlyphAtlas::with_font_config(
            512,
            FontSourceConfig {
                system_fonts: false,
                ..FontSourceConfig::default()
            },
        )
    }

    fn quads(atlas: &mut GlyphAtlas, cmd: &TextDrawCommand) -> Vec<GpuGlyphInstance> {
        let (mut cache, mut out) = (StyledCache::new(), Vec::new());
        queue_styled(atlas, &mut cache, &mut out, cmd, 1.0);
        out
    }

    fn plain(text: &str) -> TextDrawCommand {
        TextDrawCommand::text(
            text,
            10.0,
            40.0,
            20,
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 800.0, 100.0],
        )
    }

    #[test]
    fn italic_glyphs_are_skewed_rasters() {
        let mut atlas = atlas();
        let upright = quads(&mut atlas, &plain("Il"));
        let italic = quads(&mut atlas, &plain("Il").with_italic(true));
        assert_eq!(upright.len(), 2);
        assert_eq!(italic.len(), 2);
        // A vertical stem slanted by 14 degrees needs a wider bitmap.
        let width = |q: &GpuGlyphInstance| q.bounds[2];
        assert!(
            width(&italic[0]) > width(&upright[0]) + 2.0,
            "{italic:?} {upright:?}"
        );
        assert_ne!(italic[0].uv_bounds, upright[0].uv_bounds);
    }

    #[test]
    fn word_spacing_moves_only_glyphs_after_a_separator() {
        let mut atlas = atlas();
        let base = quads(&mut atlas, &plain("a b c"));
        let wide = quads(&mut atlas, &plain("a b c").with_word_spacing(10.0));
        assert_eq!(base.len(), 3);
        assert!((wide[0].bounds[0] - base[0].bounds[0]).abs() < 0.01);
        assert!((wide[1].bounds[0] - base[1].bounds[0] - 10.0).abs() < 1.01);
        assert!((wide[2].bounds[0] - base[2].bounds[0] - 20.0).abs() < 1.01);
    }

    #[test]
    fn decorations_and_shadows_add_quads_in_paint_order() {
        let mut atlas = atlas();
        let text = plain("Hi");
        let glyphs = quads(&mut atlas, &text.clone()).len();
        let under = TextDecoration::new(DecorationLines::UNDERLINE | DecorationLines::OVERLINE);
        let lines = quads(&mut atlas, &text.clone().with_decoration(under));
        assert_eq!(lines.len(), glyphs + 2, "two stretched lines");
        // Underline first, under the glyphs, below the baseline; overline above.
        assert!(lines[0].bounds[1] > 40.0);
        assert!(lines[1].bounds[1] < 40.0 - 10.0);
        let wavy = quads(
            &mut atlas,
            &text
                .clone()
                .with_decoration(under.with_style(DecorationStyle::Wavy).with_thickness(2.0)),
        );
        assert!(wavy.len() > glyphs + 2, "wave tiles repeat");
        let shadow = TextShadow::new(2.0, 3.0, 4.0, [0.0, 0.0, 0.0, 0.5]);
        let shaded = quads(&mut atlas, &text.clone().with_shadows(Arc::from([shadow])));
        assert_eq!(shaded.len(), glyphs * 2);
        // The blurred copy comes first, larger than the glyph and offset.
        assert!(shaded[0].bounds[2] > shaded[glyphs].bounds[2] + 4.0);
        assert_eq!(shaded[0].color, [0.0, 0.0, 0.0, 0.5]);
        let thick = TextDecoration::new(DecorationLines::UNDERLINE)
            .with_thickness(3.0)
            .with_underline_offset(6.0);
        let moved = quads(&mut atlas, &text.with_decoration(thick));
        assert!((moved[0].bounds[1] - 46.0).abs() < 0.01);
        assert!((moved[0].bounds[3] - 3.0).abs() < 0.01);
    }

    #[test]
    fn an_outline_goes_under_the_letters_and_past_them() {
        let mut atlas = atlas();
        let text = plain("Bo");
        let letters = quads(&mut atlas, &text);
        let red = [1.0, 0.0, 0.0, 1.0];
        let inked = quads(
            &mut atlas,
            &text.with_ink(TextInk {
                stroke: Some(TextStroke::new(2.0, red)),
                ..TextInk::default()
            }),
        );
        assert_eq!(inked.len(), letters.len() * 2);
        for (line, letter) in inked.iter().zip(&letters) {
            assert_eq!(line.color, red);
            for axis in [0, 1] {
                let before = letter.bounds[axis] - line.bounds[axis];
                let after = line.bounds[axis] + line.bounds[axis + 2]
                    - letter.bounds[axis]
                    - letter.bounds[axis + 2];
                assert!((1.0..=3.0).contains(&before), "{before}");
                assert!((1.0..=3.0).contains(&after), "{after}");
            }
        }
        for (seen, letter) in inked[letters.len()..].iter().zip(&letters) {
            assert_eq!(seen.bounds, letter.bounds, "the letters are the same");
            assert_eq!(seen.uv_bounds, letter.uv_bounds);
        }
    }

    #[test]
    fn a_gradient_cuts_the_letters_without_changing_their_pixels() {
        use crate::scene::box_style::Gradient;
        use md3_design::color::Argb;
        let mut atlas = atlas();
        let mut text = plain("Gradient");
        text.color[3] = 0.5;
        let letters = quads(&mut atlas, &text);
        let (red, blue) = (Argb::from_rgb(255, 0, 0), Argb::from_rgb(0, 0, 255));
        for (angle, sideways) in [(90.0, true), (180.0, false), (45.0, true)] {
            let cells = quads(
                &mut atlas,
                &text.clone().with_ink(TextInk {
                    gradient: Some(Arc::new(Gradient::linear(angle, [(0.0, red), (1.0, blue)]))),
                    area: [0.0, -15.0, 80.0, 15.0],
                    ..TextInk::default()
                }),
            );
            let area = |list: &[GpuGlyphInstance]| -> f32 {
                list.iter().map(|q| q.bounds[2] * q.bounds[3]).sum()
            };
            assert!((area(&cells) - area(&letters)).abs() < 0.5, "{angle}");
            for cell in &cells {
                assert!((cell.color[3] - 0.5).abs() < 1e-3);
                // Whole pixels, and as many texels as pixels.
                for (axis, value) in cell.bounds.iter().enumerate() {
                    assert!((value - value.round()).abs() < 1e-3, "{axis} {value}");
                }
                let texels = (cell.uv_bounds[2] - cell.uv_bounds[0]) * 512.0;
                assert!((texels - cell.bounds[2]).abs() < 0.01, "{texels}");
            }
            let end = |pick: fn(f32, f32) -> f32, channel: usize| {
                cells.iter().map(|c| c.color[channel]).fold(0.5, pick)
            };
            assert!(end(f32::max, 0) > 0.6 && end(f32::max, 2) > 0.6, "{angle}");
            let first = &cells[0];
            let uncut = if sideways { 3 } else { 2 };
            if angle != 45.0 {
                assert_eq!(first.bounds[uncut], letters[0].bounds[uncut]);
            }
        }
    }
}

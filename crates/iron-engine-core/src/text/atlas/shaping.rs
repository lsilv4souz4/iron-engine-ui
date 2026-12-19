//! `GlyphAtlas` text shaping and measurement: shaping with fallback runs,
//! cluster and text widths, and ellipsis truncation.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;
use crate::text::opentype::FontOptions;

impl GlyphAtlas {
    /// Shapes `text` at `size_pt` into positioned glyphs.
    pub fn shape_text(&mut self, text: &str, size_pt: u32) -> Vec<ShapedGlyph> {
        self.shape_text_weighted(text, size_pt, 0)
    }
    /// [`Self::shape_text`] for a type style weight: the `wght` axis
    /// gets [`md3_design::FontSettings::weight_for`]; `0` is the theme weight.
    pub fn shape_text_weighted(
        &mut self,
        text: &str,
        size_pt: u32,
        style_weight: u16,
    ) -> Vec<ShapedGlyph> {
        self.shape_text_styled(text, size_pt, style_weight, false)
    }
    /// [`Self::shape_text_weighted`] in italic when `italic`: each run uses
    /// the italic instance of its face (see `ShapedFont::is_synthetic_oblique`
    /// for fonts without an italic face).
    pub fn shape_text_styled(
        &mut self,
        text: &str,
        size_pt: u32,
        style_weight: u16,
        italic: bool,
    ) -> Vec<ShapedGlyph> {
        self.shape_text_with(text, size_pt, style_weight, &FontOptions::italic(italic))
    }
    /// [`Self::shape_text_weighted`] with `options`: italic, the
    /// OpenType features handed to the shaper (CSS `font-feature-settings`)
    /// and the variation axes of every face (CSS `font-variation-settings`,
    /// clamped to each font's range, overriding the weight, width, optical
    /// size and italic axes). Faces ignore features and axes they lack.
    pub fn shape_text_with(
        &mut self,
        text: &str,
        size_pt: u32,
        style_weight: u16,
        options: &FontOptions,
    ) -> Vec<ShapedGlyph> {
        if self.primary_font.is_none() || text.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        use swash::{
            shape::Direction,
            text::{Codepoint, Script},
        };
        // Printable ASCII the primary face draws (labels, numbers, most of
        // an interface in a Latin language) is one left-to-right run: the
        // general path below would find exactly that, one character at a time.
        if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
            let primary = self.primary_font.as_ref().filter(|f| f.covers(text));
            if let Some(face) = primary.filter(|f| f.external.is_none()).cloned() {
                let range = 0..text.len();
                out.reserve_exact(text.len());
                let run = (range, &face, Script::Latin, Direction::LeftToRight);
                self.shape_run(text, run, size_pt as f32, style_weight, options, &mut out);
                return out;
            }
        }
        let bidi = unicode_bidi::BidiInfo::new(text, None);
        for paragraph in &bidi.paragraphs {
            let (_, visual_runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for visual in visual_runs {
                let rtl = bidi.levels[visual.start].is_rtl();
                let mut runs: Vec<(usize, usize, Arc<ShapedFont>, Script)> = Vec::new();
                let mut inherited = Script::Latin;
                for (offset, cluster) in text[visual.clone()].grapheme_indices(true) {
                    let script = cluster
                        .chars()
                        .map(|ch| ch.script())
                        .find(|s| {
                            !matches!(s, Script::Common | Script::Inherited | Script::Unknown)
                        })
                        .unwrap_or(inherited);
                    inherited = script;
                    let start = visual.start + offset;
                    let Some(font) = self.resolve_font(cluster) else {
                        continue;
                    };
                    if let Some(last) = runs
                        .last_mut()
                        .filter(|run| run.2.key == font.key && run.3 == script && run.1 == start)
                    {
                        last.1 = start + cluster.len();
                    } else {
                        runs.push((start, start + cluster.len(), font, script));
                    }
                }
                if rtl {
                    runs.reverse();
                }
                let size = size_pt as f32;
                // Optical sizing: tracking after every cluster.
                let tracking = self.font_settings.tracking_em(size) * size;
                for (start, end, face, script) in runs {
                    if let Some(external) = face.external.clone() {
                        // One glyph per cluster, measured by the host.
                        let advance = (external.advance(size).unwrap_or(0.0) + tracking).max(0.0);
                        let mut clusters: Vec<ShapedGlyph> = text[start..end]
                            .grapheme_indices(true)
                            .map(|(offset, cluster)| ShapedGlyph {
                                font: face.clone(),
                                glyph_id: external.placeholder,
                                x_offset: 0.0,
                                y_offset: 0.0,
                                advance,
                                cluster: (start + offset) as u32,
                                cluster_end: (start + offset + cluster.len()) as u32,
                                rtl,
                            })
                            .collect();
                        if rtl {
                            clusters.reverse();
                        }
                        out.extend(clusters);
                        continue;
                    }
                    let direction = if rtl {
                        Direction::RightToLeft
                    } else {
                        Direction::LeftToRight
                    };
                    let run = (start..end, &face, script, direction);
                    self.shape_run(text, run, size, style_weight, options, &mut out);
                }
            }
        }
        out
    }

    /// Shapes one run of `text` (a byte range in one face, script and
    /// direction) and appends its glyphs to `out` in visual order.
    fn shape_run(
        &mut self,
        text: &str,
        (range, face, script, direction): (
            std::ops::Range<usize>,
            &Arc<ShapedFont>,
            swash::text::Script,
            swash::shape::Direction,
        ),
        size: f32,
        style_weight: u16,
        options: &FontOptions,
        out: &mut Vec<ShapedGlyph>,
    ) {
        // Optical sizing: tracking after every cluster.
        let tracking = self.font_settings.tracking_em(size) * size;
        let rtl = direction == swash::shape::Direction::RightToLeft;
        let start = range.start as u32;
        let face = self.styled_instance(face, size, style_weight, options);
        let mut shaper = self
            .shape_context
            .builder(face.font_ref())
            .normalized_coords(&face.coords)
            .features(options.features.iter())
            .script(script)
            .direction(direction)
            .size(size)
            .build();
        shaper.add_str(&text[range]);
        let first = out.len();
        shaper.shape_with(|cluster| {
            let begin = out.len();
            out.extend(cluster.glyphs.iter().map(|g| ShapedGlyph {
                font: face.clone(),
                glyph_id: g.id,
                x_offset: g.x,
                y_offset: g.y,
                advance: g.advance,
                cluster: cluster.source.start + start,
                cluster_end: cluster.source.end + start,
                rtl,
            }));
            if out.len() > begin {
                if let Some(last) = out.last_mut() {
                    last.advance = (last.advance + tracking).max(0.0);
                }
                if rtl {
                    // Reversed here and again with the whole run below, so
                    // the clusters end up in visual order, each with its
                    // glyphs as shaped.
                    out[begin..].reverse();
                }
            }
        });
        if rtl {
            out[first..].reverse();
        }
    }

    /// Width of a grapheme cluster with real shaping (same contract as `TextLayout`).
    pub fn measure_cluster(&mut self, cluster: &str, size_pt: u32) -> f32 {
        self.measure_text(cluster, size_pt)
    }

    /// Width in dp with shaping, fallback, kerning and ligatures.
    /// `TextLayout::shape` is the cached measurement contract; this method retains nothing.
    pub fn measure_text(&mut self, text: &str, size_pt: u32) -> f32 {
        self.shape_text(text, size_pt)
            .iter()
            .map(|g| g.advance)
            .sum()
    }

    /// Truncates text that exceeds the maximum width by adding an ellipsis ('…'),
    /// strictly preserving Unicode grapheme cluster boundaries.
    pub fn truncate_with_ellipsis(
        &mut self,
        text: &str,
        size_pt: u32,
        max_width_dp: f32,
    ) -> String {
        if self.measure_text(text, size_pt) <= max_width_dp {
            return text.to_string();
        }
        let ends: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let (mut lo, mut hi) = (0, ends.len().saturating_sub(1));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let candidate = format!("{}…", &text[..ends[mid]]);
            if self.measure_text(&candidate, size_pt) <= max_width_dp {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        format!("{}…", &text[..ends[lo]])
    }
}

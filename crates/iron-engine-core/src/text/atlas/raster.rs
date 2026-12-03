//! `GlyphAtlas` rasterization into the mask atlas: SVG icons, shaped glyphs
//! and single characters.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

/// Slant of a synthetic oblique, in degrees (the angle swash's synthesis uses).
pub(super) const OBLIQUE_DEGREES: f32 = 14.0;

/// Skew of a synthetic oblique in outline space (y up: the top leans right).
pub(super) fn oblique_transform() -> swash::zeno::Transform {
    swash::zeno::Transform::skew(
        swash::zeno::Angle::from_degrees(OBLIQUE_DEGREES),
        swash::zeno::Angle::ZERO,
    )
}

impl GlyphAtlas {
    /// Rasterizes a 24x24 MD3 SVG vector icon into the atlas.
    pub fn get_or_rasterize_icon(&mut self, path_data: &str, size_dp: u32) -> Option<CachedGlyph> {
        self.get_or_rasterize_icon_px(path_data, size_dp as f32)
    }
    /// SVG icon drawn at an exact physical size; the bitmap is the next whole
    /// pixel, so `width / scale` may exceed the logical size by under 1 px.
    pub fn get_or_rasterize_icon_px(&mut self, path_data: &str, px: f32) -> Option<CachedGlyph> {
        if !px.is_finite() || px <= 0.0 {
            return None;
        }
        let q = size_key(px);
        let frame = self.frame;
        if let Some(slot) = self
            .icons
            .get_mut(&q)
            .and_then(|paths| paths.get_mut(path_data))
        {
            return Some(slot.touch(frame));
        }
        let dim_f = px.ceil();
        // Reject malformed paths and impossible allocations before rasterization.
        // Zeno is the same vector rasterizer already used by Swash's font outlines.
        if path_data.len() > 16_384 || swash::zeno::validate_svg(path_data).is_err() {
            return None;
        }
        if dim_f > self.max_size.saturating_sub(4) as f32 {
            // Can never fit: counted, but no reset is requested.
            self.stats.dropped_glyphs = self.stats.dropped_glyphs.saturating_add(1);
            return None;
        }
        let dim = dim_f as u32;
        let mut raster = vec![0u8; (dim as usize) * (dim as usize)];
        let scale = px / 24.0;
        swash::zeno::Mask::new(path_data)
            .size(dim, dim)
            .transform(Some(swash::zeno::Transform::scale(scale, scale)))
            .format(Format::Alpha)
            .render_into(&mut raster, None);
        let (x, y) = self.allocate(dim, dim)?;
        self.blit(x, y, dim, dim, &raster);
        let entry = CachedGlyph {
            uv_bounds: self.uv(x, y, dim, dim),
            width: dim as f32,
            height: dim as f32,
            left: 0.0,
            top: dim as f32,
            advance: (dim as f32) + 4.0,
            color: false,
        };
        self.icons.entry(q).or_default().insert(
            path_data.to_owned(),
            Slot {
                glyph: entry,
                rect: [x, y, dim, dim],
                used: frame,
            },
        );
        Some(entry)
    }

    /// Gets or rasterizes a specific glyph identified by its glyph_id at the requested scale.
    pub fn get_or_rasterize_glyph_id(
        &mut self,
        glyph_id: u16,
        size_pt: u32,
    ) -> Option<CachedGlyph> {
        let face = self.primary_font.clone()?;
        self.rasterize_face(&face, glyph_id, size_pt as f32)
    }
    /// Returns the cached glyph for a shaped glyph, rasterizing it if needed.
    pub fn get_or_rasterize_shaped(
        &mut self,
        glyph: &ShapedGlyph,
        size_pt: u32,
    ) -> Option<CachedGlyph> {
        self.rasterize_face(&glyph.font, glyph.glyph_id, size_pt as f32)
    }
    /// Shaped glyph at an exact physical size (`size_dp * scale`).
    pub fn get_or_rasterize_shaped_px(
        &mut self,
        glyph: &ShapedGlyph,
        px: f32,
    ) -> Option<CachedGlyph> {
        self.rasterize_face(&glyph.font, glyph.glyph_id, px)
    }
    fn rasterize_face(&mut self, face: &ShapedFont, glyph_id: u16, px: f32) -> Option<CachedGlyph> {
        if !px.is_finite() || px <= 0.0 {
            return None;
        }
        let key = (face.key, glyph_id, size_key(px));
        let frame = self.frame;
        if let Some(slot) = self.glyph_id_cache.get_mut(&key) {
            return Some(slot.touch(frame));
        }
        let unplaced = |glyph: CachedGlyph| Slot {
            glyph,
            rect: [0; 4],
            used: frame,
        };
        if let Some(external) = face.external.clone() {
            return self.rasterize_external(&external, key, px);
        }
        let font_ref = face.font_ref();
        let advance = {
            let upem = font_ref.metrics(&face.coords).units_per_em;
            let adv = font_ref.glyph_metrics(&face.coords).advance_width(glyph_id);
            if upem > 0 {
                adv / upem as f32 * px
            } else {
                0.0
            }
        };
        let mut scaler = self
            .scale_context
            .builder(font_ref)
            .size(px)
            .hint(true)
            .normalized_coords(&face.coords)
            .build();

        // Color layers (COLR v0) and color bitmaps (CBDT/sbix) go to the RGBA color
        // page and keep their own colors; outlines go to the R8 mask atlas.
        let rendered = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .transform(face.oblique.then(oblique_transform))
        .render(&mut scaler, glyph_id);

        let Some(img) = rendered.filter(|img| img.placement.width > 0 && img.placement.height > 0)
        else {
            // Invisible glyph (space): nothing to store, real advance.
            let entry = CachedGlyph {
                uv_bounds: [0.0; 4],
                width: 0.0,
                height: 0.0,
                left: 0.0,
                top: 0.0,
                advance,
                color: false,
            };
            self.glyph_id_cache.insert(key, unplaced(entry));
            return Some(entry);
        };
        let (w, h) = (img.placement.width, img.placement.height);
        if matches!(img.content, swash::scale::image::Content::Color) {
            // COLR layers are composited premultiplied by swash; the page is straight.
            let premultiplied = matches!(img.source, Source::ColorOutline(_));
            let placement = (img.placement.left as f32, img.placement.top as f32);
            if let Some(cached) =
                self.store_color(&img.data, w, h, premultiplied, placement, advance)
            {
                self.glyph_id_cache.insert(key, unplaced(cached));
                return Some(cached);
            }
            return None;
        }
        let data: Vec<u8> = match img.content {
            swash::scale::image::Content::Mask => img.data,
            swash::scale::image::Content::Color => {
                img.data.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
            }
            swash::scale::image::Content::SubpixelMask => img
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0].max(p[1]).max(p[2]))
                .collect(),
        };
        let (x, y) = self.allocate(w, h)?;
        self.blit(x, y, w, h, &data);
        let cached = CachedGlyph {
            uv_bounds: self.uv(x, y, w, h),
            width: w as f32,
            height: h as f32,
            left: img.placement.left as f32,
            top: img.placement.top as f32,
            advance,
            color: false,
        };
        self.glyph_id_cache.insert(
            key,
            Slot {
                glyph: cached,
                rect: [x, y, w, h],
                used: frame,
            },
        );
        Some(cached)
    }

    /// Gets or rasterizes a character from the primary face (no fallback or shaping).
    pub fn get_or_rasterize(&mut self, ch: char, size_pt: u32) -> Option<CachedGlyph> {
        let key = (ch, size_pt);
        let frame = self.frame;
        if let Some(slot) = self
            .glyphs
            .get(&key)
            .and_then(|id| self.glyph_id_cache.get_mut(id))
        {
            return Some(slot.touch(frame));
        }
        let face = self.primary_font.clone()?;
        let glyph_id = face.font_ref().charmap().map(ch);
        let cached = self.rasterize_face(&face, glyph_id, size_pt as f32)?;
        self.glyphs
            .insert(key, (face.key, glyph_id, size_key(size_pt as f32)));
        Some(cached)
    }
}

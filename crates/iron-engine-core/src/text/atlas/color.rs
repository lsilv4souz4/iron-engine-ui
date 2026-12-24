//! Color glyphs (emoji): the RGBA color page and the `GlyphAtlas` methods
//! that store and upload it, including clusters drawn by the host.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

/// Side length of the RGBA color page (allocated on the first color glyph).
pub const COLOR_PAGE_SIZE: u32 = 1024;

/// RGBA8 (straight alpha, sRGB) page for color glyphs.
pub(super) struct ColorPage {
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    pub(super) dirty_rows: Option<(u32, u32)>,
}
impl ColorPage {
    fn new() -> Self {
        let size = COLOR_PAGE_SIZE as usize;
        Self {
            pixels: vec![0; size * size * 4],
            cursor_x: 2,
            cursor_y: 2,
            row_height: 0,
            // Zeroed, as a new texture is: only what glyphs write is sent.
            dirty_rows: None,
        }
    }
    pub(super) fn reset(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = 2;
        self.cursor_y = 2;
        self.row_height = 0;
        self.dirty_rows = Some((0, COLOR_PAGE_SIZE));
    }
}

impl GlyphAtlas {
    pub(super) fn store_color(
        &mut self,
        rgba: &[u8],
        w: u32,
        h: u32,
        premultiplied: bool,
        (left, top): (f32, f32),
        advance: f32,
    ) -> Option<CachedGlyph> {
        if w + 4 >= COLOR_PAGE_SIZE || h + 4 >= COLOR_PAGE_SIZE {
            self.stats.dropped_glyphs = self.stats.dropped_glyphs.saturating_add(1);
            return None;
        }
        let page = self.color_page.get_or_insert_with(ColorPage::new);
        let (mut x, mut y, mut row) = (page.cursor_x, page.cursor_y, page.row_height);
        if x + w + 2 >= COLOR_PAGE_SIZE {
            x = 2;
            y += row + 2;
            row = 0;
        }
        if y + h + 2 >= COLOR_PAGE_SIZE {
            self.overflowed = true;
            self.stats.overflow_events = self.stats.overflow_events.saturating_add(1);
            self.stats.dropped_glyphs = self.stats.dropped_glyphs.saturating_add(1);
            return None;
        }
        page.cursor_x = x + w + 2;
        page.cursor_y = y;
        page.row_height = row.max(h);
        let stride = COLOR_PAGE_SIZE as usize * 4;
        for row in 0..h as usize {
            let src = row * w as usize * 4;
            let dst = (y as usize + row) * stride + x as usize * 4;
            let (Some(src), Some(dst)) = (
                rgba.get(src..src + w as usize * 4),
                page.pixels.get_mut(dst..dst + w as usize * 4),
            ) else {
                continue;
            };
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                let a = s[3];
                if premultiplied && a > 0 && a < 255 {
                    for c in 0..3 {
                        d[c] = ((s[c] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                    }
                    d[3] = a;
                } else {
                    d.copy_from_slice(s);
                }
            }
        }
        page.dirty_rows = Some(
            page.dirty_rows
                .map_or((y, y + h), |(a, b)| (a.min(y), b.max(y + h))),
        );
        let size = COLOR_PAGE_SIZE as f32;
        Some(CachedGlyph {
            uv_bounds: [
                x as f32 / size,
                y as f32 / size,
                (x + w) as f32 / size,
                (y + h) as f32 / size,
            ],
            width: w as f32,
            height: h as f32,
            left,
            top,
            advance,
            color: true,
        })
    }
    /// Cluster drawn by the host's [`ClusterRasterizer`]: a bitmap with chroma
    /// (or any emoji) goes to the RGBA color page, any other to the mask atlas.
    pub(super) fn rasterize_external(
        &mut self,
        external: &ExternalCluster,
        key: (u64, u16, u32),
        px: f32,
    ) -> Option<CachedGlyph> {
        let frame = self.frame;
        let advance = external.advance(px).unwrap_or(0.0);
        let bitmap = external
            .rasterizer
            .rasterize(&external.text, px, external.emoji)
            .filter(|b| {
                b.width > 0
                    && b.height > 0
                    && b.rgba.len() as u64 == u64::from(b.width) * u64::from(b.height) * 4
            });
        let Some(bitmap) = bitmap else {
            let entry = CachedGlyph {
                uv_bounds: [0.0; 4],
                width: 0.0,
                height: 0.0,
                left: 0.0,
                top: 0.0,
                advance,
                color: false,
            };
            self.glyph_id_cache.insert(
                key,
                Slot {
                    glyph: entry,
                    rect: [0; 4],
                    used: frame,
                },
            );
            return Some(entry);
        };
        let (w, h) = (bitmap.width, bitmap.height);
        let placement = (bitmap.left as f32, bitmap.top as f32);
        if external.emoji || cluster_raster::has_chroma(&bitmap.rgba) {
            let cached = self.store_color(&bitmap.rgba, w, h, false, placement, advance)?;
            self.glyph_id_cache.insert(
                key,
                Slot {
                    glyph: cached,
                    rect: [0; 4],
                    used: frame,
                },
            );
            return Some(cached);
        }
        let alpha: Vec<u8> = bitmap
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .collect();
        let (x, y) = self.allocate(w, h)?;
        self.blit(x, y, w, h, &alpha);
        let cached = CachedGlyph {
            uv_bounds: self.uv(x, y, w, h),
            width: w as f32,
            height: h as f32,
            left: placement.0,
            top: placement.1,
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
    /// RGBA color page (straight alpha, sRGB, `COLOR_PAGE_SIZE`²) once a color
    /// glyph was rasterized.
    pub fn color_pixels(&self) -> Option<&[u8]> {
        self.color_page.as_ref().map(|p| p.pixels.as_slice())
    }
    #[doc(hidden)]
    pub fn pending_color_rows(&self) -> Option<(u32, u32)> {
        self.color_page.as_ref().and_then(|p| p.dirty_rows)
    }
    #[doc(hidden)]
    pub fn color_uploaded(&mut self) {
        if let Some(page) = &mut self.color_page {
            page.dirty_rows = None;
        }
    }
}

//! `GlyphAtlas` mask texture: dirty rows and upload, growth, repack with LRU
//! eviction, shelf allocation and UVs.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

impl GlyphAtlas {
    fn mark_dirty_rows(&mut self, start: u32, end: u32) {
        self.is_dirty = true;
        self.dirty_rows = Some(
            self.dirty_rows
                .map_or((start, end), |(a, b)| (a.min(start), b.max(end))),
        );
    }
    /// One past the last row a raster can occupy: rows below it are
    /// never sampled, so they need no upload (a new texture is zeroed).
    #[doc(hidden)]
    pub fn used_end(&self) -> u32 {
        (self.cursor_y + self.row_height + 1).min(self.height)
    }
    #[doc(hidden)]
    pub fn pending_upload_rows(&self) -> Option<(u32, u32)> {
        self.is_dirty
            .then(|| self.dirty_rows.unwrap_or((0, self.used_end())))
    }
    #[doc(hidden)]
    pub fn uploaded(&mut self) {
        self.is_dirty = false;
        self.dirty_rows = None;
    }
    /// Every row goes up at the next upload: for code that wrote
    /// [`Self::pixels`] itself (tests that paint a known patch).
    #[doc(hidden)]
    pub fn mark_pixels_dirty(&mut self) {
        self.is_dirty = true;
        self.dirty_rows = Some((0, self.height));
    }
    #[doc(hidden)]
    pub fn invalidate_upload(&mut self) {
        self.is_dirty = true;
        self.dirty_rows = Some((0, self.used_end()));
        if let Some(page) = &mut self.color_page {
            page.dirty_rows = Some((0, COLOR_PAGE_SIZE));
        }
    }

    /// Starts a scene. An atlas that overflowed in the previous scene grows,
    /// or is repacked keeping the rasters of that scene (only if even those do
    /// not fit is it fully reset); one that is close to full grows ahead of
    /// time. Rasters move only here or while [`Self::set_moves_allowed`] is on.
    pub fn prepare_scene(&mut self) {
        self.frame = self.frame.saturating_add(1);
        if self.overflowed {
            self.overflowed = false;
            let recent = self.frame.saturating_sub(1);
            if !self.grow() && !self.repack(recent) {
                self.reset();
            }
        } else if self.near_full() {
            self.grow();
        }
    }
    pub(super) fn near_full(&self) -> bool {
        self.cursor_y + self.row_height + 256 >= self.height
    }
    /// Largest side, in pixels, the mask atlas may grow to.
    pub fn max_size(&self) -> u32 {
        self.max_size
    }
    /// Caps growth at `px` (renderers pass the device's
    /// `max_texture_dimension_2d`); never below the current size.
    pub fn set_max_size(&mut self, px: u32) {
        self.max_size = px.max(self.width).max(self.height);
    }
    /// While off, a full atlas neither grows nor repacks: the request fails
    /// (and is counted) and the next [`Self::prepare_scene`] makes room.
    /// Renderers turn it off while instances queued earlier in the same scene
    /// still reference the current UVs and cannot be queued again.
    #[doc(hidden)]
    pub fn set_moves_allowed(&mut self, allowed: bool) {
        self.moves_allowed = allowed;
    }
    /// Doubles the mask texture (capped at `max_size`), keeping every raster
    /// at its pixel position; UVs are recomputed for the new size.
    fn grow(&mut self) -> bool {
        let old = self.width;
        if old >= self.max_size || self.height != old {
            return false;
        }
        let new = old.saturating_mul(2).min(self.max_size);
        let mut pixels = vec![0u8; (new as usize) * (new as usize)];
        for (row, src) in self.pixels.chunks_exact(old as usize).enumerate() {
            let dst = row * new as usize;
            if let Some(dst) = pixels.get_mut(dst..dst + old as usize) {
                dst.copy_from_slice(src);
            }
        }
        self.pixels = pixels;
        self.width = new;
        self.height = new;
        // Every raster keeps its pixel position, so a renderer copies its
        // old texture into the new one on the GPU; only the rows that were
        // dirty before need an upload from here.
        let pending = (self.is_dirty, self.dirty_rows);
        self.relocate(&HashMap::new(), false);
        (self.is_dirty, self.dirty_rows) = pending;
        self.stats.grows = self.stats.grows.saturating_add(1);
        true
    }
    /// LRU repack at the current size: keeps every raster used since scene
    /// `required`, then the most recently used others while everything fills
    /// at most half the atlas; the rest is evicted. Pixels are copied, nothing
    /// is rasterized again. `false` (and no change) when the required rasters
    /// do not fit.
    fn repack(&mut self, required: u64) -> bool {
        let mut rects: HashMap<(u32, u32), ([u32; 4], u64)> = HashMap::new();
        let mut note = |slot: &Slot| {
            if slot.rect[2] > 0 {
                let e = rects
                    .entry((slot.rect[0], slot.rect[1]))
                    .or_insert((slot.rect, slot.used));
                e.1 = e.1.max(slot.used);
            }
        };
        self.glyph_id_cache.values().for_each(&mut note);
        self.symbols.values().for_each(&mut note);
        self.effects.values().for_each(&mut note);
        self.icons
            .values()
            .flat_map(|paths| paths.values())
            .for_each(&mut note);
        let mut all: Vec<([u32; 4], u64)> = rects.into_values().collect();
        // Most recent first; ties in a stable spatial order.
        all.sort_by_key(|(r, used)| (std::cmp::Reverse(*used), r[1], r[0]));
        let budget = u64::from(self.width) * u64::from(self.height) / 2;
        let mut area = 0u64;
        let mut chosen: Vec<([u32; 4], bool)> = Vec::new();
        for (rect, used) in all {
            let cost = u64::from(rect[2] + 2) * u64::from(rect[3] + 2);
            let must = used >= required;
            if must || area + cost <= budget {
                area += cost;
                chosen.push((rect, must));
            }
        }
        // Shelf packing, tallest first.
        chosen.sort_by_key(|(r, _)| (std::cmp::Reverse(r[3]), r[1], r[0]));
        let (width, height) = (self.width, self.height);
        let (mut x, mut y, mut row) = (2u32, 2u32, 0u32);
        let mut moves: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        for (rect, must) in &chosen {
            let (w, h) = (rect[2], rect[3]);
            let (mut nx, mut ny, mut nrow) = (x, y, row);
            if nx + w + 2 >= width {
                nx = 2;
                ny += nrow + 2;
                nrow = 0;
            }
            if ny + h + 2 >= height {
                if *must {
                    return false;
                }
                continue;
            }
            moves.insert((rect[0], rect[1]), (nx, ny));
            x = nx + w + 2;
            y = ny;
            row = nrow.max(h);
        }
        let mut pixels = vec![0u8; self.pixels.len()];
        for (rect, _) in &chosen {
            let Some(&(nx, ny)) = moves.get(&(rect[0], rect[1])) else {
                continue;
            };
            for r in 0..rect[3] {
                let src = ((rect[1] + r) * width + rect[0]) as usize;
                let dst = ((ny + r) * width + nx) as usize;
                if let (Some(src), Some(dst)) = (
                    self.pixels.get(src..src + rect[2] as usize),
                    pixels.get_mut(dst..dst + rect[2] as usize),
                ) {
                    dst.copy_from_slice(src);
                }
            }
        }
        self.pixels = pixels;
        self.cursor_x = x;
        self.cursor_y = y;
        self.row_height = row;
        let evicted = self.relocate(&moves, true);
        self.stats.compactions = self.stats.compactions.saturating_add(1);
        self.stats.evicted_glyphs = self.stats.evicted_glyphs.saturating_add(evicted);
        true
    }
    /// Applies `moves` (old -> new top-left) to every mask slot and recomputes
    /// UVs; with `evict`, mask slots without a move are dropped. Renews the
    /// cache epoch and marks the whole texture for upload. Returns the number
    /// of dropped raster slots.
    fn relocate(&mut self, moves: &HashMap<(u32, u32), (u32, u32)>, evict: bool) -> u64 {
        let (fw, fh) = (self.width as f32, self.height as f32);
        let mut dropped = 0u64;
        let mut fix = |slot: &mut Slot| -> bool {
            let r = &mut slot.rect;
            if r[2] == 0 {
                return true;
            }
            if evict {
                let Some(&(nx, ny)) = moves.get(&(r[0], r[1])) else {
                    dropped += 1;
                    return false;
                };
                r[0] = nx;
                r[1] = ny;
            }
            slot.glyph.uv_bounds = [
                r[0] as f32 / fw,
                r[1] as f32 / fh,
                (r[0] + r[2]) as f32 / fw,
                (r[1] + r[3]) as f32 / fh,
            ];
            true
        };
        self.glyph_id_cache.retain(|_, s| fix(s));
        self.symbols.retain(|_, s| fix(s));
        self.effects.retain(|_, s| fix(s));
        for paths in self.icons.values_mut() {
            paths.retain(|_, s| fix(s));
        }
        self.icons.retain(|_, paths| !paths.is_empty());
        let cache = &self.glyph_id_cache;
        self.glyphs.retain(|_, key| cache.contains_key(key));
        self.cache_epoch = next_cache_epoch();
        self.is_dirty = true;
        self.dirty_rows = Some((0, self.used_end()));
        dropped
    }
    /// Clears every cached raster and invalidates the whole texture. Callers must
    /// re-queue any instance created before the reset (see `TextRenderer::queue_commands`).
    pub fn reset(&mut self) {
        self.cursor_x = 2;
        self.cursor_y = 2;
        self.row_height = 0;
        self.pixels.fill(0);
        self.glyph_id_cache.clear();
        self.cache_epoch = next_cache_epoch();
        self.glyphs.clear();
        self.icons.clear();
        self.symbols.clear();
        self.effects.clear();
        if let Some(page) = &mut self.color_page {
            page.reset();
        }
        self.overflowed = false;
        self.stats.resets = self.stats.resets.saturating_add(1);
        self.is_dirty = true;
        self.dirty_rows = Some((0, self.height));
    }

    /// Shelf allocation; `None` is always counted. A full atlas first
    /// grows (up to `max_size`), then evicts the least recently used rasters
    /// (keeping this scene's), and only then fails.
    pub(super) fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 4 >= self.max_size || h + 4 >= self.max_size {
            self.stats.dropped_glyphs = self.stats.dropped_glyphs.saturating_add(1);
            return None;
        }
        let mut repacked = false;
        loop {
            let (mut x, mut y, mut row) = (self.cursor_x, self.cursor_y, self.row_height);
            if x + w + 2 >= self.width {
                x = 2;
                y += row + 2;
                row = 0;
            }
            if y + h + 2 < self.height && w + 4 < self.width {
                self.cursor_x = x + w + 2;
                self.cursor_y = y;
                self.row_height = row.max(h);
                return Some((x, y));
            }
            if self.moves_allowed {
                if self.grow() {
                    continue;
                }
                if !repacked && self.repack(self.frame) {
                    repacked = true;
                    continue;
                }
            }
            self.overflowed = true;
            self.stats.overflow_events = self.stats.overflow_events.saturating_add(1);
            self.stats.dropped_glyphs = self.stats.dropped_glyphs.saturating_add(1);
            return None;
        }
    }
    pub(super) fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        for row in 0..h {
            let dst = ((y + row) * self.width + x) as usize;
            let src = (row * w) as usize;
            if let (Some(dst), Some(src)) = (
                self.pixels.get_mut(dst..dst + w as usize),
                data.get(src..src + w as usize),
            ) {
                dst.copy_from_slice(src);
            }
        }
        self.mark_dirty_rows(y, y + h);
    }
    pub(super) fn uv(&self, x: u32, y: u32, w: u32, h: u32) -> [f32; 4] {
        [
            x as f32 / self.width as f32,
            y as f32 / self.height as f32,
            (x + w) as f32 / self.width as f32,
            (y + h) as f32 / self.height as f32,
        ]
    }
}

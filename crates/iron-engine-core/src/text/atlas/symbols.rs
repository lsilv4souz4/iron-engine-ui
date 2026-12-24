//! `GlyphAtlas` Material Symbols: the font slot of each style and the
//! rasterization of symbol glyphs.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;
use crate::text::opentype::FontVariations;

impl Drop for GlyphAtlas {
    fn drop(&mut self) {
        // Lets `register_font` work again once no atlas holds the font.
        for style in md3_icons::MaterialSymbolStyle::ALL {
            if self
                .symbol_fonts
                .get(style.index())
                .is_some_and(Option::is_some)
            {
                style.release_font_in_use();
            }
        }
    }
}

impl GlyphAtlas {
    fn symbol_font(&mut self, style: md3_icons::MaterialSymbolStyle) -> Option<FontRef<'static>> {
        let slot = style.index();
        if self.symbol_fonts[slot].is_none() {
            // Built once per style: the CacheKey stays stable (MOT-11).
            self.symbol_fonts[slot] = crate::text::font_system::usable_face(style.font_data(), 0);
            if self.symbol_fonts[slot].is_some() {
                style.mark_font_in_use();
            }
        }
        self.symbol_fonts[slot]
    }
    /// The full embedded font of `style` when a different (subset) font is
    /// registered; used for symbols missing from the subset.
    fn symbol_builtin_font(
        &mut self,
        style: md3_icons::MaterialSymbolStyle,
    ) -> Option<FontRef<'static>> {
        let builtin = style.builtin_font_data();
        if builtin.is_empty() || style.registered_font().is_none() {
            return None;
        }
        let slot = style.index();
        let cached = self.symbol_builtin_fonts.get_mut(slot)?;
        if cached.is_none() {
            *cached = crate::text::font_system::usable_face(builtin, 0);
        }
        *cached
    }
    /// Symbols (style, codepoint) the symbol font did not have; they were
    /// drawn from the embedded full font when present, else as `.notdef`.
    /// Non-empty in a release build means the app's `iron icons` subset is
    /// out of date.
    pub fn missing_symbols(&self) -> Vec<(md3_icons::MaterialSymbolStyle, char)> {
        let mut list: Vec<_> = self.missing_symbols.iter().copied().collect();
        list.sort_by_key(|(style, cp)| (style.as_str(), *cp));
        list
    }
    /// Returns the cached glyph for the character `ch` at `size_pt`, rasterizing it if needed.
    pub fn get_or_rasterize_symbol(
        &mut self,
        codepoint: char,
        style: md3_icons::MaterialSymbolStyle,
        size: u32,
    ) -> Option<CachedGlyph> {
        self.get_or_rasterize_symbol_px(codepoint, style, size as f32)
    }
    /// Material Symbol at an exact physical size (fractional DPI).
    pub fn get_or_rasterize_symbol_px(
        &mut self,
        codepoint: char,
        style: md3_icons::MaterialSymbolStyle,
        px: f32,
    ) -> Option<CachedGlyph> {
        self.get_or_rasterize_symbol_with(codepoint, style, FontVariations::NONE, px)
    }
    /// Material Symbol with the axes of its font set (`FILL`, `wght`, `GRAD`,
    /// `opsz`). Each distinct set is a raster of its own: an animated axis
    /// goes in steps (see `FontVariations`' interpolation).
    pub fn get_or_rasterize_symbol_with(
        &mut self,
        codepoint: char,
        style: md3_icons::MaterialSymbolStyle,
        axes: FontVariations,
        px: f32,
    ) -> Option<CachedGlyph> {
        if !px.is_finite() || px <= 0.0 || px > 512.0 {
            return None;
        }
        let key = (style, codepoint, size_key(px), axes);
        let frame = self.frame;
        if let Some(slot) = self.symbols.get_mut(&key) {
            return Some(slot.touch(frame));
        }
        if !style.is_available() {
            self.unavailable_symbol_requests = self.unavailable_symbol_requests.saturating_add(1);
            return None;
        }
        let mut font = self.symbol_font(style)?;
        let mut glyph_id = font.charmap().map(codepoint);
        if glyph_id == 0 {
            // Not in the app's subset: the embedded full font (dev builds),
            // else the .notdef box plus a diagnostic (`missing_symbols`).
            if let Some(full) = self
                .symbol_builtin_font(style)
                .filter(|full| full.charmap().map(codepoint) != 0)
            {
                font = full;
                glyph_id = full.charmap().map(codepoint);
            }
            if self.missing_symbols.insert((style, codepoint)) {
                #[cfg(debug_assertions)]
                {
                    let message = format!(
                        "symbol U+{:04X} ({}) missing from the registered symbol font; run `iron icons` to update the subset",
                        u32::from(codepoint),
                        style.as_str()
                    );
                    eprintln!("iron: {message}");
                    // A GUI app has no stderr to read: the fault reaches
                    // `read_faults` and the observer (IMM-V3).
                    iron_engine_runtime::observe::record_fault("symbol_missing", message);
                }
            }
        }
        let mut scaler = self
            .scale_context
            .builder(font)
            .size(px)
            .hint(true)
            .variations(
                axes.iter()
                    .map(|(tag, value)| swash::Setting { tag, value }),
            )
            .build();
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .render(&mut scaler, glyph_id)?;
        let w = image.placement.width;
        let h = image.placement.height;
        let (x, y) = self.allocate(w, h)?;
        self.blit(x, y, w, h, &image.data);
        let cached = CachedGlyph {
            uv_bounds: self.uv(x, y, w, h),
            width: w as f32,
            height: h as f32,
            left: image.placement.left as f32,
            top: image.placement.top as f32,
            advance: px,
            color: false,
        };
        self.symbols.insert(
            key,
            Slot {
                glyph: cached,
                rect: [x, y, w, h],
                used: frame,
            },
        );
        Some(cached)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md3_icons::MaterialSymbolStyle;

    /// Each style fills its own per-style slot, for the atlas font and for
    /// the embedded font. One font is registered for all three styles:
    /// registration is once per process, and no other unit test in this
    /// binary registers symbol fonts.
    #[test]
    fn each_style_fills_its_own_slot() {
        let font = MaterialSymbolStyle::Outlined.builtin_font_data();
        for style in MaterialSymbolStyle::ALL {
            assert!(
                style.register_font(font).is_ok(),
                "{style:?} registers once"
            );
        }

        let expected = [
            (MaterialSymbolStyle::Outlined, 0),
            (MaterialSymbolStyle::Rounded, 1),
            (MaterialSymbolStyle::Sharp, 2),
        ];
        for (style, slot) in expected {
            let mut atlas = GlyphAtlas::new(16);
            assert!(atlas.symbol_font(style).is_some(), "{style:?} has a font");
            for (position, filled) in atlas.symbol_fonts.iter().enumerate() {
                assert_eq!(
                    filled.is_some(),
                    position == slot,
                    "{style:?} fills only slot {slot}"
                );
            }
        }

        let mut atlas = GlyphAtlas::new(16);
        assert!(atlas
            .symbol_builtin_font(MaterialSymbolStyle::Outlined)
            .is_some());
        for (position, filled) in atlas.symbol_builtin_fonts.iter().enumerate() {
            assert_eq!(
                filled.is_some(),
                position == 0,
                "embedded Outlined fills only slot 0"
            );
        }
    }
}

//! `GlyphAtlas` font selection: the primary and fallback faces, the family
//! settings, embedded and system faces, and the per-cluster fallback
//! resolution.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;
use crate::text::font_system::{FontLoadError, MAX_APP_FONTS, MAX_APP_FONT_BYTES};

impl GlyphAtlas {
    /// Bytes and face index of the primary face; empty bytes when no font
    /// exists. The bytes of a font compiled into the program are copied.
    pub fn primary_font_bytes(&self) -> (Arc<[u8]>, u32) {
        (self.font_data.to_arc(), self.face_index)
    }
    /// `false` when neither the system nor an embedded font provides a usable
    /// primary face. Text then shapes to nothing and measures zero.
    pub fn has_primary_font(&self) -> bool {
        self.primary_font.is_some()
    }
    /// The primary face (default instance), if any.
    pub fn primary_face(&self) -> Option<Arc<ShapedFont>> {
        self.primary_font.clone()
    }
    /// Family name of the primary face from its `name` table (diagnostics).
    pub fn primary_family_name(&self) -> Option<String> {
        let face = self.primary_font.as_ref()?;
        face_family_name(face)
    }
    /// Sets the primary font from raw font data and its face index.
    pub fn set_primary_font(&mut self, data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
        let data = FontBytes::from(data);
        let font =
            ShapedFont::new(data.clone(), index).ok_or(FontLoadError::InvalidFont { index })?;
        self.font_data = data;
        self.face_index = index;
        self.primary_font = Some(font);
        self.primary_override = true;
        self.fallback_choices.clear();
        self.glyph_id_cache.clear();
        self.effects.clear();
        self.cache_epoch = next_cache_epoch();
        self.glyphs.clear();
        Ok(())
    }
    /// App fallback face (at most 16 faces / 64 MiB of app bytes; resolved system
    /// faces are shared by the process and do not count toward this budget).
    pub fn add_fallback_font(&mut self, data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
        let app: Vec<&Arc<ShapedFont>> = self
            .fallback_fonts
            .iter()
            .filter(|f| self.is_embedded_face(f))
            .collect();
        let used: usize = app.iter().map(|font| font.data.len()).sum();
        if app.len() >= MAX_APP_FONTS || used + data.len() > MAX_APP_FONT_BYTES {
            return Err(FontLoadError::FallbackBudgetExceeded {
                fonts: app.len(),
                bytes: used + data.len(),
            });
        }
        let font = ShapedFont::new(data.into(), index)
            .ok_or(FontLoadError::InvalidFallbackFont { index })?;
        self.fallback_fonts.push(font);
        self.fallback_choices.clear();
        Ok(())
    }

    /// Family, weight and optical sizing used by [`Self::shape_text`].
    pub fn font_settings(&self) -> &md3_design::FontSettings {
        &self.font_settings
    }
    /// Applies new font settings. Returns `true` when they changed (shaped
    /// output may differ: callers must drop cached layouts).
    pub fn set_font_settings(&mut self, settings: &md3_design::FontSettings) -> bool {
        if self.font_settings == *settings {
            return false;
        }
        self.font_settings = settings.clone();
        self.apply_family();
        true
    }
    /// Embedded families available to this atlas, in fallback order for the
    /// current family setting.
    fn builtin_order(&self) -> Vec<Arc<ShapedFont>> {
        use md3_fonts::EmbeddedFamily::{Geist, Roboto};
        let order = match self.font_settings.family {
            md3_design::FontFamily::Roboto => [Roboto, Geist],
            _ => [Geist, Roboto],
        };
        order
            .iter()
            .filter_map(|family| {
                self.builtin_faces
                    .iter()
                    .find(|(f, _)| f == family)
                    .map(|(_, face)| face.clone())
            })
            .collect()
    }
    /// Primary face for the family setting: the requested family, then the
    /// other embedded family, then the system/registered default.
    pub(super) fn apply_family(&mut self) {
        self.fallback_choices.clear();
        if self.primary_override {
            return;
        }
        let named = match &self.font_settings.family {
            md3_design::FontFamily::Named(name) if !self.db.get().is_empty() => self
                .db
                .get()
                .query(&Query {
                    families: &[Family::Name(name)],
                    ..Default::default()
                })
                .and_then(|id| self.system_face(id))
                .filter(|face| face.covers(PRIMARY_PROBE)),
            _ => None,
        };
        let primary = named
            .or_else(|| self.builtin_order().into_iter().next())
            .or_else(|| self.default_primary.clone());
        if let Some(font) = &primary {
            self.font_data = font.data.clone();
            self.face_index = font.index;
        }
        self.primary_font = primary;
    }
    /// Instance of `face` for text of `size` dp under the font settings: `wght`
    /// from the base weight plus the optical offset, `wdth` from the settings
    /// and `opsz` = size when optical sizing is on. No synthetic emboldening:
    /// faces without a `wght` axis keep their own weight.
    /// Italic when `italic`: the `ital` axis set
    /// to 1 (or `slnt` to its most slanted value up to -12 degrees) when the
    /// face has one, else a sibling italic face of the same family from the
    /// system database, else a synthetic oblique (skewed outlines). Color and
    /// host-drawn faces stay upright.
    /// The axes of `options.variations` come last and override those.
    pub(super) fn styled_instance(
        &mut self,
        face: &Arc<ShapedFont>,
        size: f32,
        style_weight: u16,
        options: &crate::text::opentype::FontOptions,
    ) -> Arc<ShapedFont> {
        let italic = options.italic;
        let face = if italic {
            self.italic_base(face)
        } else {
            face.clone()
        };
        let settings = &self.font_settings;
        let weight = settings.weight_for(style_weight, size);
        let width = settings.width;
        let opsz = if settings.optical.enabled { size } else { 0.0 };
        let key = (
            face.base,
            weight.to_bits(),
            width.to_bits(),
            opsz.to_bits(),
            italic,
            options.variations,
        );
        if let Some(instance) = self.instances.get(&key) {
            return instance.clone();
        }
        // `ShapedFont::instance` takes the first setting of an axis: the
        // free variations go first so they win.
        let mut axes: Vec<(swash::Tag, f32)> = options.variations.iter().collect();
        axes.extend([
            (swash::tag_from_bytes(b"wght"), weight),
            (swash::tag_from_bytes(b"wdth"), width),
        ]);
        if opsz > 0.0 {
            axes.push((swash::tag_from_bytes(b"opsz"), opsz));
        }
        if italic {
            if face.has_axis(b"ital") {
                axes.push((swash::tag_from_bytes(b"ital"), 1.0));
            } else if face.has_axis(b"slnt") {
                axes.push((swash::tag_from_bytes(b"slnt"), -12.0));
            }
        }
        let instance = face.instance(&axes).unwrap_or_else(|| face.clone());
        if self.instances.len() >= 256 {
            self.instances.clear();
        }
        self.instances.insert(key, instance.clone());
        instance
    }
    /// Upright-or-italic base face used for italic text of `face` (cached).
    fn italic_base(&mut self, face: &Arc<ShapedFont>) -> Arc<ShapedFont> {
        if face.external.is_some()
            || face.color
            || face.oblique
            || face.has_axis(b"ital")
            || face.has_axis(b"slnt")
        {
            return face.clone();
        }
        if let Some(italic) = self.italic_faces.get(&face.base) {
            return italic.clone();
        }
        let sibling = face_family_name(face).and_then(|family| {
            let id = self.db.get().query(&Query {
                families: &[Family::Name(&family)],
                style: fontdb::Style::Italic,
                ..Default::default()
            })?;
            let info = self.db.get().face(id)?;
            (info.style != fontdb::Style::Normal).then_some(id)
        });
        let italic = sibling
            .and_then(|id| self.system_face(id))
            .filter(|f| f.base != face.base)
            .unwrap_or_else(|| face.synthetic_oblique());
        if self.italic_faces.len() >= 64 {
            self.italic_faces.clear();
        }
        self.italic_faces.insert(face.base, italic.clone());
        italic
    }
    pub(super) fn install_embedded(&mut self, data: Arc<[u8]>, index: u32) {
        let data = FontBytes::from(data);
        if self
            .fallback_fonts
            .iter()
            .any(|f| f.data.same(&data) && f.index == index)
        {
            return;
        }
        let Some(font) = ShapedFont::new(data, index) else {
            return;
        };
        if self.primary_font.is_none() && font.covers(PRIMARY_PROBE) {
            self.font_data = font.data.clone();
            self.face_index = font.index;
            self.primary_font = Some(font.clone());
        }
        if self.default_primary.is_none() && font.covers(PRIMARY_PROBE) {
            self.default_primary = Some(font.clone());
        }
        // Embedded faces are app assets: they stay ahead of system fallbacks.
        let position = self
            .fallback_fonts
            .iter()
            .position(|f| !self.is_embedded_face(f))
            .unwrap_or(self.fallback_fonts.len());
        self.fallback_fonts.insert(position, font);
        self.fallback_choices.clear();
    }
    fn is_embedded_face(&self, font: &ShapedFont) -> bool {
        !self.system_faces.values().any(|f| f.key == font.key)
    }
    /// Picks up fonts registered process-wide after this atlas was created.
    /// Returns `true` when the set of usable faces changed.
    pub fn sync_embedded_fonts(&mut self) -> bool {
        if !self.use_embedded_registry {
            return false;
        }
        let (generation, fonts) = font_system::embedded_fonts_snapshot();
        if generation == self.embedded_generation {
            return false;
        }
        self.embedded_generation = generation;
        let had_primary = self.primary_font.is_some();
        let before = self.fallback_fonts.len();
        for (data, index) in fonts {
            self.install_embedded(data, index);
        }
        if !had_primary && self.primary_font.is_some() {
            self.glyph_id_cache.clear();
            self.effects.clear();
            self.cache_epoch = next_cache_epoch();
            self.glyphs.clear();
        }
        before != self.fallback_fonts.len() || had_primary != self.primary_font.is_some()
    }
    pub(super) fn resolve_system_primary(&mut self, any_face: bool) -> Option<Arc<ShapedFont>> {
        if self.db.get().is_empty() {
            return None;
        }
        let mut ids: Vec<ID> = Vec::new();
        if any_face {
            ids.extend(self.db.get().faces().map(|f| f.id));
        } else {
            for family in primary_families() {
                if let Some(id) = self.db.get().query(&Query {
                    families: &[Family::Name(family)],
                    ..Default::default()
                }) {
                    ids.push(id);
                }
            }
            if let Some(id) = self.db.get().query(&Query {
                families: &[Family::SansSerif],
                ..Default::default()
            }) {
                ids.push(id);
            }
        }
        for id in ids {
            if let Some(font) = self.system_face(id) {
                if font.covers(PRIMARY_PROBE) {
                    return Some(font);
                }
            }
        }
        None
    }
    /// Face bytes are loaded once per process and shared by `Arc`.
    fn system_face(&mut self, id: ID) -> Option<Arc<ShapedFont>> {
        if let Some(font) = self.system_faces.get(&id) {
            return Some(font.clone());
        }
        let Some((data, index)) = font_system::shared_face_data(&self.db, id) else {
            // Unreadable bytes may be transient: the running scan is not memoized.
            self.face_load_failed = true;
            return None;
        };
        let font = ShapedFont::new(data, index)?;
        self.system_faces.insert(id, font.clone());
        Some(font)
    }

    /// Font for a grapheme cluster: primary, app/embedded fallbacks, then the
    /// platform preference list, then (once per cluster per process) the
    /// whole system database. Emoji presentation prefers color faces.
    pub(super) fn resolve_font(&mut self, cluster: &str) -> Option<Arc<ShapedFont>> {
        let wants = presentation(cluster);
        if let Some(primary) = &self.primary_font {
            if primary.covers(cluster) && (wants != Presentation::Emoji || primary.color) {
                return Some(primary.clone());
            }
        }
        if let Some(font) = self.fallback_choices.get(cluster) {
            return Some(font.clone());
        }
        let mut mono = None;
        let mut chosen = None;
        // Embedded families come before app and system fallbacks.
        let candidates: Vec<Arc<ShapedFont>> = self
            .builtin_order()
            .into_iter()
            .chain(self.fallback_fonts.iter().cloned())
            .collect();
        for font in &candidates {
            if font.covers(cluster) {
                // VS16 wants a color face, VS15 a text face; the other kind is a
                // last-resort candidate.
                let mismatch = match wants {
                    Presentation::Emoji => !font.color,
                    Presentation::Text => font.color,
                    Presentation::Default => false,
                };
                if mismatch {
                    mono.get_or_insert_with(|| font.clone());
                    continue;
                }
                chosen = Some(font.clone());
                break;
            }
        }
        if chosen.is_none() {
            chosen = self.resolve_system_fallback(cluster, wants);
        }
        if chosen.is_none() {
            // No face can draw it as asked (an emoji without a color
            // face, or a cluster no face covers): the host draws it, if it can.
            let uncovered = mono.is_none()
                && !self
                    .primary_font
                    .as_ref()
                    .is_some_and(|p| p.covers(cluster));
            if wants == Presentation::Emoji || uncovered {
                chosen = self.external_face(cluster, wants == Presentation::Emoji);
            }
        }
        let chosen = chosen.or(mono).or_else(|| {
            self.primary_font
                .clone()
                .filter(|p| p.covers(cluster))
                .or_else(|| self.primary_font.clone())
        })?;
        if self.fallback_choices.len() >= 512 {
            self.fallback_choices.clear();
        }
        if cluster.len() <= 256 {
            self.fallback_choices
                .insert(cluster.to_owned(), chosen.clone());
        }
        Some(chosen)
    }
    /// Sets a [`ClusterRasterizer`] for this atlas only, overriding the
    /// process-wide one ([`cluster_raster::install_cluster_rasterizer`]);
    /// `None` returns to it. Clears the cached font choices.
    pub fn set_cluster_rasterizer(&mut self, rasterizer: Option<Arc<dyn ClusterRasterizer>>) {
        self.cluster_rasterizer = rasterizer;
        self.fallback_choices.clear();
        self.external_faces.clear();
    }
    /// The [`ClusterRasterizer`] this atlas uses, if any.
    pub fn active_cluster_rasterizer(&self) -> Option<Arc<dyn ClusterRasterizer>> {
        self.cluster_rasterizer
            .clone()
            .or_else(cluster_raster::cluster_rasterizer)
    }
    /// Face drawing `cluster` through the cluster rasterizer, when one is
    /// active and can draw it.
    fn external_face(&mut self, cluster: &str, emoji: bool) -> Option<Arc<ShapedFont>> {
        let key = (cluster.to_owned(), emoji);
        if let Some(face) = self.external_faces.get(&key) {
            return Some(face.clone());
        }
        let rasterizer = self.active_cluster_rasterizer()?;
        let primary = self.primary_font.clone()?;
        let face = ShapedFont::external(&primary, cluster, emoji, rasterizer);
        // The host says whether it can draw the cluster at all.
        face.external.as_ref()?.advance(16.0)?;
        if self.external_faces.len() >= 1024 {
            self.external_faces.clear();
        }
        self.external_faces.insert(key, face.clone());
        Some(face)
    }
    fn resolve_system_fallback(
        &mut self,
        cluster: &str,
        wants: Presentation,
    ) -> Option<Arc<ShapedFont>> {
        let emoji = wants == Presentation::Emoji;
        if cluster.chars().all(is_cluster_control) {
            return None;
        }
        let memoized = self
            .fallback_memo
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(cluster, emoji);
        let id = match memoized {
            Some(id) => id,
            None => {
                self.face_load_failed = false;
                let found = self.scan_system(cluster, emoji);
                // A scan that could not read some face is not the database's
                // answer: the next resolution scans again.
                if !self.face_load_failed {
                    self.fallback_memo
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(cluster, emoji, found);
                }
                found
            }
        };
        // The memo holds the scan of this exact cluster: its face covers it.
        let font = self.system_face(id?)?;
        if !self.fallback_fonts.iter().any(|f| f.key == font.key) {
            if self.fallback_fonts.len() >= 32 {
                // Bounded list of resolved system faces; bytes stay shared process-wide.
                if let Some(pos) = self
                    .fallback_fonts
                    .iter()
                    .position(|f| self.system_faces.values().any(|s| s.key == f.key))
                {
                    self.fallback_fonts.remove(pos);
                }
            }
            self.fallback_fonts.push(font.clone());
        }
        Some(font)
    }
    fn scan_system(&mut self, cluster: &str, emoji: bool) -> Option<ID> {
        let families = if emoji {
            EMOJI_FAMILIES
        } else {
            fallback_families()
        };
        let mut mono = None;
        for family in families {
            let Some(id) = self.db.get().query(&Query {
                families: &[Family::Name(family)],
                ..Default::default()
            }) else {
                continue;
            };
            match self.inspect_face(id, cluster) {
                Some(false) if emoji => {
                    mono.get_or_insert(id);
                }
                Some(_) => return Some(id),
                None => {}
            }
        }
        // Last resort: inspect every face. Runs at most once per cluster per
        // database thanks to the memo in `font_system`.
        let ids: Vec<ID> = self.db.get().faces().map(|f| f.id).collect();
        for id in ids {
            match self.inspect_face(id, cluster) {
                Some(true) => return Some(id),
                Some(false) if !emoji => return Some(id),
                Some(false) => {
                    mono.get_or_insert(id);
                }
                None => {}
            }
        }
        mono
    }
    /// Whether face `id` is a color one, when it draws `cluster`. The file is
    /// not kept: only the face that is chosen is.
    fn inspect_face(&mut self, id: ID, cluster: &str) -> Option<bool> {
        if let Some(font) = self.system_faces.get(&id) {
            return font.covers(cluster).then_some(font.color);
        }
        let verdict = self.db.get().with_face_data(id, |data, index| {
            let font = crate::text::font_system::usable_face(data, index)?;
            covers(font, cluster).then(|| has_color_tables(font))
        });
        // Unreadable bytes may be transient: the running scan is not memoized.
        self.face_load_failed |= verdict.is_none();
        verdict.flatten()
    }
    /// Returns the number of fallback fonts loaded.
    pub fn fallback_font_count(&self) -> usize {
        self.fallback_fonts.len()
    }
}

//! `ShapedFont`, a loaded face with a stable `FontRef` (and the clusters drawn
//! by the host's `ClusterRasterizer`), plus the coverage and emoji
//! presentation checks used to pick a face.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

/// A loaded face, with a stable `FontRef` for the swash caches.
#[derive(Clone)]
pub struct ShapedFont {
    pub(super) data: FontBytes,
    pub(super) index: u32,
    pub(super) offset: u32,
    cache_key: CacheKey,
    pub(super) key: u64,
    pub(super) color: bool,
    /// Normalized variation coordinates of this instance (empty: default
    /// instance). Shaping and rasterization both use them.
    pub(super) coords: Vec<i16>,
    /// Key of the default instance this one derives from (itself when default).
    pub(super) base: u64,
    /// Set for a cluster drawn by the host's [`ClusterRasterizer`]:
    /// the font bytes are then only the primary face's, kept for metrics.
    pub(super) external: Option<Arc<ExternalCluster>>,
    /// Synthetic oblique: the outlines are skewed when rasterized (italic
    /// requested and the font has no italic face or axis).
    pub(super) oblique: bool,
}

/// A grapheme cluster drawn by the host's [`ClusterRasterizer`] instead of a
/// font face, with its advances cached per size.
pub(super) struct ExternalCluster {
    pub(super) text: String,
    pub(super) emoji: bool,
    pub(super) rasterizer: Arc<dyn ClusterRasterizer>,
    /// Glyph id given to its shaped glyphs: a blank glyph of the primary face
    /// (its space), so outline-based consumers draw nothing instead of tofu.
    pub(super) placeholder: u16,
    advances: Mutex<HashMap<u32, Option<f32>>>,
}
impl ExternalCluster {
    pub(super) fn advance(&self, px: f32) -> Option<f32> {
        let key = size_key(px);
        let mut advances = self.advances.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(advance) = advances.get(&key) {
            return *advance;
        }
        let advance = self
            .rasterizer
            .advance(&self.text, px, self.emoji)
            .filter(|a| a.is_finite() && *a >= 0.0);
        if advances.len() >= 64 {
            advances.clear();
        }
        advances.insert(key, advance);
        advance
    }
}
impl std::fmt::Debug for ShapedFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShapedFont")
            .field("key", &self.key)
            .field("color", &self.color)
            .finish_non_exhaustive()
    }
}
impl ShapedFont {
    pub(super) fn new(data: FontBytes, index: u32) -> Option<Arc<Self>> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let font = crate::text::font_system::usable_face(&data, index)?;
        let (offset, cache_key) = (font.offset, font.key);
        let color = has_color_tables(font);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        Some(Arc::new(Self {
            data,
            index,
            offset,
            cache_key,
            key,
            color,
            coords: Vec::new(),
            base: key,
            external: None,
            oblique: false,
        }))
    }
    /// Face standing for `cluster`, drawn by `rasterizer`; `metrics` is the
    /// primary face, whose bytes give the line metrics.
    pub(super) fn external(
        metrics: &ShapedFont,
        cluster: &str,
        emoji: bool,
        rasterizer: Arc<dyn ClusterRasterizer>,
    ) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 56);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        let placeholder = metrics.font_ref().charmap().map(' ');
        Arc::new(Self {
            data: metrics.data.clone(),
            index: metrics.index,
            offset: metrics.offset,
            cache_key: metrics.cache_key,
            key,
            color: emoji,
            coords: Vec::new(),
            base: key,
            external: Some(Arc::new(ExternalCluster {
                text: cluster.to_owned(),
                emoji,
                rasterizer,
                placeholder,
                advances: Mutex::new(HashMap::new()),
            })),
            oblique: false,
        })
    }
    /// Synthetic oblique copy of this face: same bytes and coordinates, its
    /// own identity (a different raster cache key) and skewed outlines.
    pub(super) fn synthetic_oblique(&self) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 52);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        Arc::new(Self {
            key,
            base: key,
            oblique: true,
            ..self.clone()
        })
    }
    /// True when this face draws italic by skewing upright outlines (the font
    /// had no italic face nor `ital`/`slnt` axis).
    pub fn is_synthetic_oblique(&self) -> bool {
        self.oblique
    }
    /// True when the face has the variation axis `tag` (e.g. `b"ital"`).
    pub fn has_axis(&self, tag: &[u8; 4]) -> bool {
        let tag = swash::tag_from_bytes(tag);
        self.font_ref().variations().any(|axis| axis.tag() == tag)
    }
    /// The grapheme cluster this face stands for when the host's
    /// [`ClusterRasterizer`] draws it (no font face could).
    pub fn rasterized_cluster(&self) -> Option<&str> {
        self.external.as_ref().map(|e| e.text.as_str())
    }
    /// Variable instance of this face with `settings` applied to the axes it
    /// has (unknown axes are ignored, values clamp to the axis range). `None`
    /// when the face has none of the axes.
    pub(super) fn instance(&self, settings: &[(swash::Tag, f32)]) -> Option<Arc<Self>> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 48);
        let variations = self.font_ref().variations();
        let mut any = false;
        let coords: Vec<i16> = variations
            .map(|axis| {
                settings
                    .iter()
                    .find(|(tag, _)| *tag == axis.tag())
                    .map_or(0, |(_, value)| {
                        any = true;
                        axis.normalize(*value)
                    })
            })
            .collect();
        if !any {
            return None;
        }
        Some(Arc::new(Self {
            data: self.data.clone(),
            index: self.index,
            offset: self.offset,
            cache_key: self.cache_key,
            key: NEXT.fetch_add(1, Ordering::Relaxed),
            color: self.color,
            coords,
            base: self.base,
            external: self.external.clone(),
            oblique: self.oblique,
        }))
    }
    /// Normalized variation coordinates (empty for the default instance).
    pub fn coords(&self) -> &[i16] {
        &self.coords
    }
    /// Value of axis `tag` (e.g. `b"wght"`) in this instance; `None` when the
    /// face has no such axis. Inverts the default normalization (ignores `avar`),
    /// so it is exact at the axis stops and approximate between them.
    pub fn axis_value(&self, tag: &[u8; 4]) -> Option<f32> {
        let tag = swash::tag_from_bytes(tag);
        let font = self.font_ref();
        let (position, axis) = font
            .variations()
            .enumerate()
            .find(|(_, axis)| axis.tag() == tag)?;
        let coord = self.coords.get(position).copied().unwrap_or(0);
        let t = f32::from(coord) / 16384.0;
        let (min, default, max) = (axis.min_value(), axis.default_value(), axis.max_value());
        Some(if t >= 0.0 {
            default + (max - default) * t
        } else {
            default + (default - min) * t
        })
    }
    /// Identity of the face regardless of the variable instance.
    pub fn base_key(&self) -> u64 {
        self.base
    }
    /// Stable font reference: same `CacheKey` on every call.
    pub fn font_ref(&self) -> FontRef<'_> {
        FontRef {
            data: &self.data,
            offset: self.offset,
            key: self.cache_key,
        }
    }
    /// Raw font file shared by every run/glyph that uses this face.
    pub fn data(&self) -> &FontBytes {
        &self.data
    }
    /// Index of the font face inside its font file.
    pub fn index(&self) -> u32 {
        self.index
    }
    /// The face has color glyph tables (COLR, CBDT or sbix).
    pub fn is_color(&self) -> bool {
        self.color
    }
    pub(super) fn covers(&self, text: &str) -> bool {
        covers(self.font_ref(), text)
    }
}

/// Typographic (16) or legacy (1) family name of a face.
pub fn face_family_name(face: &ShapedFont) -> Option<String> {
    use swash::StringId;
    let font = face.font_ref();
    let strings = font.localized_strings();
    [StringId::TypographicFamily, StringId::Family]
        .into_iter()
        .find_map(|id| {
            strings
                .clone()
                .find_by_id(id, Some("en"))
                .or_else(|| strings.clone().find_by_id(id, None))
        })
        .map(|s| s.chars().collect())
}

pub(super) fn has_color_tables(font: FontRef<'_>) -> bool {
    [b"COLR", b"CBDT", b"sbix"]
        .iter()
        .any(|tag| font.table(swash::tag_from_bytes(tag)).is_some())
}

/// Format controls and presentation selectors are not required in the face.
pub(super) fn is_cluster_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{200b}' | '\u{2060}'
    )
}

pub(super) fn covers(font: FontRef<'_>, text: &str) -> bool {
    let charmap = font.charmap();
    text.chars()
        .filter(|ch| !is_cluster_control(*ch))
        .all(|ch| charmap.map(ch) != 0)
}

/// Emoji presentation requested by a grapheme cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presentation {
    Default,
    Emoji,
    Text,
}

/// VS16 (U+FE0F) forces emoji, VS15 (U+FE0E) forces text; pictographs from the
/// emoji blocks, ZWJ sequences, keycaps and flags default to emoji.
pub(crate) fn presentation(cluster: &str) -> Presentation {
    if cluster.contains('\u{fe0e}') {
        return Presentation::Text;
    }
    if cluster.contains('\u{fe0f}') || cluster.contains('\u{20e3}') {
        return Presentation::Emoji;
    }
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return Presentation::Default;
    };
    let emoji_block = |c: char| matches!(c as u32, 0x1F000..=0x1FAFF);
    if emoji_block(first) || (cluster.contains('\u{200d}') && cluster.chars().any(emoji_block)) {
        Presentation::Emoji
    } else {
        Presentation::Default
    }
}

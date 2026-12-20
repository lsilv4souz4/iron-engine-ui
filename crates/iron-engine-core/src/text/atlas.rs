//! # Glyph atlas and rasterization with Swash + FontDB
//!
//! Dynamic cache of 2D glyphs in an R8Unorm texture for accelerated GPU rendering.
//!
//! Key points:
//! - each face keeps a stable `FontRef` (offset + `CacheKey` created only once),
//!   so the internal swash caches (`ShapeContext`/`ScaleContext`) hit;
//! - rasterization at the exact physical size (`f32`), with a cache keyed in 1/64 px fixed point;
//! - a full atlas does not silently lose glyphs: it counts discards, sets `overflowed` and the
//!   next `prepare_scene` (or the frame repacking in `TextRenderer`) starts over;
//! - font fallback in a deterministic per-platform order, a per-cluster memory
//!   of the system scans shared by the process (keyed by the whole
//!   cluster, never holding a scan that failed to read a face) and face bytes
//!   shared through `Arc`;
//! - VS16/emoji prefer faces with color tables (COLR/CBDT/sbix), and colored glyphs
//!   go to a dedicated RGBA page (`COLOR_PAGE_SIZE`², created on demand).
// Hot per-frame path (tessellation, glyph shaping/atlas, layout); indices are produced by the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]

use super::cluster_raster::{self, ClusterRasterizer};
use super::font_system::{self, FontBytes, FontPlatform, FontSourceConfig};
use fontdb::{Database, Family, Query, ID};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::shape::ShapeContext;
use swash::zeno::Format;
use swash::{CacheKey, FontRef};
use unicode_segmentation::UnicodeSegmentation;

/// Key of a variable instance: base face, wght, wdth and opsz bits, italic
/// and the free variation axes.
type InstanceKey = (
    u64,
    u32,
    u32,
    u32,
    bool,
    crate::text::opentype::FontVariations,
);

/// Fixed-point (1/64 px) key for exact fractional raster sizes.
fn size_key(px: f32) -> u32 {
    (px * 64.0).round().clamp(1.0, (u32::MAX / 2) as f32) as u32
}

#[derive(Debug, Clone, Copy)]
/// Glyph metrics and location of its mask or color bitmap in the atlas.
pub struct CachedGlyph {
    /// u0, v0, u1, v1 in the mask atlas, or in the RGBA color page when `color`.
    pub uv_bounds: [f32; 4],
    /// Width of the bitmap, in pixels.
    pub width: f32,
    /// Height of the bitmap, in pixels.
    pub height: f32,
    /// Horizontal offset from the pen position to the bitmap, in pixels.
    pub left: f32,
    /// Vertical offset from the baseline to the bitmap, in pixels.
    pub top: f32,
    /// Horizontal advance, in pixels.
    pub advance: f32,
    /// Full-color glyph (emoji) stored in the RGBA color page.
    pub color: bool,
}

#[derive(Debug, Clone)]
/// One glyph positioned by the shaper.
pub struct ShapedGlyph {
    /// Font the glyph belongs to.
    pub font: Arc<ShapedFont>,
    /// Glyph id inside the font.
    pub glyph_id: u16,
    /// Horizontal offset from the pen position.
    pub x_offset: f32,
    /// Vertical offset from the pen position.
    pub y_offset: f32,
    /// Horizontal advance.
    pub advance: f32,
    /// Byte index of the first character of the cluster.
    pub cluster: u32,
    /// Byte index just past the last character of the cluster.
    pub cluster_end: u32,
    /// True when the glyph is right-to-left.
    pub rtl: bool,
}

fn next_cache_epoch() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Atlas pressure counters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AtlasStats {
    /// Glyphs, symbols or icons that were not drawn because no space was left
    /// (or because they are larger than the atlas itself).
    pub dropped_glyphs: u64,
    /// Allocation failures caused by a full atlas (a reset can recover them).
    pub overflow_events: u64,
    /// Full resets (between scenes or by the renderer's repack retry). With a
    /// growing atlas this is the last resort: it happens only when the glyphs
    /// of one scene do not fit even at [`GlyphAtlas::max_size`].
    pub resets: u64,
    /// Times the mask texture doubled (up to [`GlyphAtlas::max_size`]); every
    /// cached raster is kept.
    pub grows: u64,
    /// Repacks of a full atlas at its maximum size that evicted the least
    /// recently used rasters and kept the rest.
    pub compactions: u64,
    /// Rasters dropped by those repacks (they are rasterized again on demand).
    pub evicted_glyphs: u64,
}

/// Default upper bound for the mask atlas side, in pixels (16 MiB of R8).
pub const DEFAULT_ATLAS_MAX_SIZE: u32 = 4096;

/// A cached raster: what callers get, where it lives in the mask atlas
/// (`[x, y, w, h]`, `w == 0` for empty glyphs and color-page glyphs) and the
/// scene that used it last (LRU eviction).
#[derive(Debug, Clone, Copy)]
struct Slot {
    glyph: CachedGlyph,
    rect: [u32; 4],
    used: u64,
}
impl Slot {
    fn touch(&mut self, frame: u64) -> CachedGlyph {
        self.used = frame;
        self.glyph
    }
}

/// Glyph cache and texture atlas used to rasterize text, symbols and icons.
pub struct GlyphAtlas {
    db: font_system::FontDatabase,
    scale_context: ScaleContext,
    shape_context: ShapeContext,
    font_data: FontBytes,
    primary_font: Option<Arc<ShapedFont>>,
    fallback_fonts: Vec<Arc<ShapedFont>>,
    fallback_choices: HashMap<String, Arc<ShapedFont>>,
    /// Per-atlas [`ClusterRasterizer`] overriding the process-wide one.
    cluster_rasterizer: Option<Arc<dyn ClusterRasterizer>>,
    /// Faces of clusters drawn by the cluster rasterizer, by (cluster, emoji).
    external_faces: HashMap<(String, bool), Arc<ShapedFont>>,
    system_faces: HashMap<ID, Arc<ShapedFont>>,
    /// System fallback scans of `db` by cluster: shared by every atlas over
    /// the process-wide system database, private for any other database.
    fallback_memo: font_system::SharedFallbackMemo,
    /// The bytes of a face could not be read during the current fallback
    /// scan: its result is not memoized, so a transient failure (file locked,
    /// out of resources) is retried instead of kept for the process.
    face_load_failed: bool,
    embedded_generation: u64,
    use_embedded_registry: bool,
    face_index: u32,
    /// Family, weight and optical sizing applied by `shape_text`.
    font_settings: md3_design::FontSettings,
    /// Embedded families (Geist, Roboto) available to this atlas.
    builtin_faces: Vec<(md3_fonts::EmbeddedFamily, Arc<ShapedFont>)>,
    /// Primary face when no family is embedded (system/registered).
    default_primary: Option<Arc<ShapedFont>>,
    /// `set_primary_font` was called: the family setting no longer applies.
    primary_override: bool,
    /// Variable instances by (base face, wght, wdth, opsz bits, italic, free
    /// variation axes).
    instances: HashMap<InstanceKey, Arc<ShapedFont>>,
    /// Face used for italic text of an upright face, by its base key.
    italic_faces: HashMap<u64, Arc<ShapedFont>>,
    glyph_id_cache: HashMap<(u64, u16, u32), Slot>,
    /// Process-unique id of the current contents of `glyph_id_cache`; renewed
    /// whenever cached rasters may move or disappear (see [`Self::cache_epoch`]).
    cache_epoch: u64,
    /// Primary-face characters: the key of their `glyph_id_cache` slot.
    glyphs: HashMap<(char, u32), (u64, u16, u32)>,
    icons: HashMap<u32, HashMap<String, Slot>>,
    /// Shadow masks and decoration tiles (see `effects.rs`).
    effects: HashMap<EffectKey, Slot>,
    symbols: HashMap<
        (
            md3_icons::MaterialSymbolStyle,
            char,
            u32,
            super::opentype::FontVariations,
        ),
        Slot,
    >,
    /// Scene counter (bumped by `prepare_scene`) for LRU eviction.
    frame: u64,
    /// Largest side the mask atlas may grow to.
    max_size: u32,
    /// Grow/repack may move rasters right now (see [`Self::set_moves_allowed`]).
    moves_allowed: bool,
    symbol_fonts: [Option<FontRef<'static>>; md3_icons::MaterialSymbolStyle::COUNT],
    unavailable_symbol_requests: u64,
    symbol_builtin_fonts: [Option<FontRef<'static>>; md3_icons::MaterialSymbolStyle::COUNT],
    missing_symbols: std::collections::HashSet<(md3_icons::MaterialSymbolStyle, char)>,
    stats: AtlasStats,
    overflowed: bool,
    color_page: Option<ColorPage>,
    /// Width of the atlas, in pixels.
    pub width: u32,
    /// Height of the atlas, in pixels.
    pub height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    /// Pixel data of the atlas.
    pub pixels: Vec<u8>,
    /// True when pixels changed and need to be uploaded to the GPU.
    pub is_dirty: bool,
    dirty_rows: Option<(u32, u32)>,
}

impl std::fmt::Debug for GlyphAtlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphAtlas")
            .field("glyphs_count", &self.glyph_id_cache.len())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("stats", &self.stats)
            .finish()
    }
}

impl GlyphAtlas {
    /// System fonts (process-wide database, loaded once) plus the embedded
    /// fonts registered with [`font_system::register_embedded_font`].
    pub fn new(size: u32) -> Self {
        Self::with_font_config(size, FontSourceConfig::default())
    }
    /// Explicit font sources; `system_fonts: false` reproduces a host without
    /// installed fonts (web, minimal Linux) and is used by the tests.
    ///
    /// Primary face order: platform families (Windows: Segoe UI, Roboto, Arial),
    /// generic sans-serif, embedded fonts in registration order, then any system
    /// face that covers basic Latin. Symbol-only faces are never chosen as primary.
    pub fn with_font_config(size: u32, config: FontSourceConfig) -> Self {
        let (db, fallback_memo) = if config.system_fonts {
            (
                font_system::FontDatabase::System,
                font_system::system_fallback_memo(),
            )
        } else {
            (
                font_system::FontDatabase::Own(Default::default()),
                Default::default(),
            )
        };
        let size = size.max(1);
        let mut atlas = Self {
            db,
            scale_context: ScaleContext::new(),
            shape_context: ShapeContext::new(),
            font_data: FontBytes::from(&[][..]),
            primary_font: None,
            fallback_fonts: Vec::new(),
            fallback_choices: HashMap::new(),
            cluster_rasterizer: None,
            external_faces: HashMap::new(),
            system_faces: HashMap::new(),
            fallback_memo,
            face_load_failed: false,
            embedded_generation: 0,
            use_embedded_registry: config.registered_embedded_fonts,
            face_index: 0,
            font_settings: md3_design::FontSettings::default(),
            builtin_faces: Vec::new(),
            default_primary: None,
            primary_override: false,
            instances: HashMap::new(),
            italic_faces: HashMap::new(),
            glyph_id_cache: HashMap::new(),
            cache_epoch: next_cache_epoch(),
            glyphs: HashMap::new(),
            icons: HashMap::new(),
            effects: HashMap::new(),
            symbols: HashMap::new(),
            frame: 1,
            max_size: DEFAULT_ATLAS_MAX_SIZE.max(size),
            moves_allowed: true,
            symbol_fonts: [None; md3_icons::MaterialSymbolStyle::COUNT],
            unavailable_symbol_requests: 0,
            symbol_builtin_fonts: [None; md3_icons::MaterialSymbolStyle::COUNT],
            missing_symbols: std::collections::HashSet::new(),
            stats: AtlasStats::default(),
            overflowed: false,
            color_page: None,
            width: size,
            height: size,
            cursor_x: 2,
            cursor_y: 2,
            row_height: 0,
            pixels: vec![0u8; (size as usize) * (size as usize)],
            // A new atlas is all zeros, as a new texture is: nothing to
            // upload until a raster lands (4 MiB went up for the first glyph).
            is_dirty: false,
            dirty_rows: None,
        };
        if config.builtin_fonts {
            for family in font_system::builtin_families() {
                if let Some(face) = family
                    .bytes()
                    .and_then(|data| ShapedFont::new(data.into(), 0))
                {
                    atlas.builtin_faces.push((family, face));
                }
            }
        }
        // An embedded family is always the primary face, so the system's fonts
        // are only read once some text needs one of them.
        let embedded = !atlas.builtin_faces.is_empty();
        if !embedded {
            atlas.primary_font = atlas.resolve_system_primary(false);
        }
        for (data, index) in config.embedded {
            atlas.install_embedded(data, index);
        }
        atlas.sync_embedded_fonts();
        if atlas.primary_font.is_none() && !embedded {
            atlas.primary_font = atlas.resolve_system_primary(true);
        }
        atlas.default_primary = atlas.primary_font.clone();
        atlas.apply_family();
        atlas
    }
    /// Atlas over `db` only (no embedded faces), for tests that build their
    /// own font database. It gets its own fallback memo, as any database
    /// other than the system one does.
    #[cfg(all(test, feature = "system-fonts"))]
    pub(crate) fn with_database(db: Arc<Database>) -> Self {
        let mut atlas = Self::with_font_config(
            64,
            FontSourceConfig {
                system_fonts: false,
                registered_embedded_fonts: false,
                embedded: Vec::new(),
                builtin_fonts: false,
            },
        );
        atlas.db = font_system::FontDatabase::Own(db);
        atlas
    }
    /// Identifies the current set of cached glyph rasters. While it is unchanged,
    /// every [`CachedGlyph`] returned earlier by this atlas is still valid (same
    /// UVs, same metrics); a reset, a font change or a different atlas yields a
    /// new value, never a reused one. Renderers key per-run caches on it.
    pub fn cache_epoch(&self) -> u64 {
        self.cache_epoch
    }
    /// True when the next [`Self::prepare_scene`] will move or drop rasters:
    /// an allocation failed, or the atlas is close to full and can still grow.
    pub fn needs_scene_reset(&self) -> bool {
        self.overflowed || (self.near_full() && self.width < self.max_size)
    }
    /// An allocation failed since the last reset.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }
    /// Returns the atlas pressure counters.
    pub fn stats(&self) -> AtlasStats {
        self.stats
    }
    /// Symbol rasterizations requested for a Material Symbols style whose font
    /// feature (`symbols-outlined`, `symbols-rounded`, `symbols-sharp`) is off.
    /// Such icons are skipped; a non-zero value means the app forgot a feature.
    pub fn unavailable_symbol_requests(&self) -> u64 {
        self.unavailable_symbol_requests
    }
    /// Returns the number of cached symbols.
    pub fn cached_symbol_count(&self) -> usize {
        self.symbols.len()
    }
    /// Returns the font database; the first call in the process reads the
    /// system's fonts.
    pub fn database(&self) -> &Database {
        self.db.get()
    }
}

#[cfg(test)]
mod tests;

mod color;
mod effects;
mod face;
mod families;
mod fonts;
mod packing;
mod raster;
mod shaping;
mod symbols;
pub use color::COLOR_PAGE_SIZE;
use color::*;
pub use effects::DecorationTile;
use effects::EffectKey;
use face::*;
pub use face::{face_family_name, ShapedFont};
pub(crate) use face::{presentation, Presentation};
use families::*;

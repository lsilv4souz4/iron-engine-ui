//! # Typography engine with Swash and FontDB
//!
//! Provides text measurement for the layout engine (measure functions) and MD3 typographic shaping,
//! plus the fonts shared by the process:
//!
//! - the system font database is loaded **once per process**
//!   ([`system_database`]), no longer per `GlyphAtlas`/thread/renderer;
//! - the bytes of each system font file are read once and shared
//!   through `Arc` between atlases and threads;
//! - the system fallback choice is memoized per grapheme cluster (positive
//!   and negative), so the whole database is scanned at most once per
//!   cluster; a scan that could not read some face is not memoized;
//! - [`register_embedded_font`] installs application font bytes (for example
//!   an `include_bytes!` of a bundled Roboto) used when the system has no
//!   usable font (web, minimal Linux) and as a fallback before the system fonts.

use fontdb::{Database, ID};
use md3_design::tokens::TextStyle;
pub use md3_fonts::EmbeddedFamily;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use swash::scale::ScaleContext;
use swash::shape::ShapeContext;

/// Font sources for one [`super::GlyphAtlas`].
#[derive(Debug, Clone)]
pub struct FontSourceConfig {
    /// Use the process-wide system font database.
    pub system_fonts: bool,
    /// Also use the fonts registered with [`register_embedded_font`] (including
    /// ones registered later; see `GlyphAtlas::sync_embedded_fonts`).
    pub registered_embedded_fonts: bool,
    /// Extra font files `(bytes, face index)` for this atlas only.
    pub embedded: Vec<(Arc<[u8]>, u32)>,
    /// Use the families compiled in by the `font-geist` / `font-roboto`
    /// features. They take precedence over system faces as
    /// the primary face, following `FontSettings::family`.
    pub builtin_fonts: bool,
}
impl Default for FontSourceConfig {
    fn default() -> Self {
        Self {
            system_fonts: true,
            registered_embedded_fonts: true,
            embedded: Vec::new(),
            builtin_fonts: true,
        }
    }
}

/// Bytes of an embedded family, shared by every atlas of the process
/// (copied once from the binary into an `Arc`).
pub(crate) fn builtin_font_data(family: md3_fonts::EmbeddedFamily) -> Option<Arc<[u8]>> {
    static GEIST: OnceLock<Option<Arc<[u8]>>> = OnceLock::new();
    static ROBOTO: OnceLock<Option<Arc<[u8]>>> = OnceLock::new();
    let slot = match family {
        md3_fonts::EmbeddedFamily::Geist => &GEIST,
        md3_fonts::EmbeddedFamily::Roboto => &ROBOTO,
    };
    slot.get_or_init(|| family.bytes().map(Arc::<[u8]>::from))
        .clone()
}

/// Embedded families compiled into this binary, in default fallback order.
pub fn builtin_families() -> Vec<md3_fonts::EmbeddedFamily> {
    [
        md3_fonts::EmbeddedFamily::Geist,
        md3_fonts::EmbeddedFamily::Roboto,
    ]
    .into_iter()
    .filter(|family| family.bytes().is_some())
    .collect()
}

/// Which family tables the shaper prefers when picking a primary or fallback
/// face. It is data reported by the host's [`FontDiscovery`], not a compile-time
/// `cfg`, so the same core serves every platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontPlatform {
    /// Windows system fonts.
    Windows,
    /// macOS and iOS.
    Apple,
    /// Android system fonts.
    Android,
    /// Linux, the web and anything else: generic sans-serif families.
    #[default]
    Other,
}

/// Where system fonts come from. The core never walks the filesystem on
/// its own: a host injects this once with [`install_font_discovery`] before the
/// first text is measured. A web host would implement it by adding the fonts it
/// embedded or fetched; a native host scans the OS font directories.
pub trait FontDiscovery: Send + Sync {
    /// Adds every available system font to `db`. Called at most once per process.
    fn load_system_fonts(&self, db: &mut Database);
    /// Family preference tables to use with this host.
    fn platform(&self) -> FontPlatform {
        FontPlatform::Other
    }
}

/// Discovery used when the host installs none: reports the platform from
/// `std::env::consts::OS` (empty on `wasm32-unknown-unknown`, hence
/// [`FontPlatform::Other`]) and, only when the `system-fonts` feature is
/// enabled, scans the OS font directories through fontdb.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultFontDiscovery;

impl FontDiscovery for DefaultFontDiscovery {
    #[cfg(feature = "system-fonts")]
    fn load_system_fonts(&self, db: &mut Database) {
        db.load_system_fonts();
    }
    #[cfg(not(feature = "system-fonts"))]
    fn load_system_fonts(&self, _db: &mut Database) {}
    fn platform(&self) -> FontPlatform {
        match std::env::consts::OS {
            "windows" => FontPlatform::Windows,
            "macos" | "ios" => FontPlatform::Apple,
            "android" => FontPlatform::Android,
            _ => FontPlatform::Other,
        }
    }
}

static DISCOVERY: OnceLock<Arc<dyn FontDiscovery>> = OnceLock::new();

fn discovery() -> &'static Arc<dyn FontDiscovery> {
    DISCOVERY.get_or_init(|| Arc::new(DefaultFontDiscovery))
}

/// Installs the process-wide [`FontDiscovery`]. Only effective before the first
/// text measurement or [`system_database`] call; afterwards the offered value is
/// returned in `Err`.
pub fn install_font_discovery(
    discovery: Arc<dyn FontDiscovery>,
) -> Result<(), Arc<dyn FontDiscovery>> {
    DISCOVERY.set(discovery)
}

/// Platform reported by the active [`FontDiscovery`].
pub fn font_platform() -> FontPlatform {
    discovery().platform()
}

/// Apple's own families (SF Pro, SF Compact, SF Mono, the other SF scripts,
/// New York, SF Symbols and the "System Font" / `.AppleSystemUIFont` aliases).
/// Policy: never used, on any
/// platform, even when the system has them installed.
pub(crate) fn is_apple_proprietary_font(family: &str, post_script_name: &str) -> bool {
    let family = family.trim_start_matches('.').to_ascii_lowercase();
    let family_hit = family == "sf"
        || family.starts_with("sf ")
        || family.starts_with("new york")
        || family == "system font"
        || family.starts_with("applesystemuifont");
    let ps = post_script_name.trim_start_matches('.');
    let ps_hit = ps.starts_with("NewYork")
        || ps
            .strip_prefix("SF")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()));
    family_hit || ps_hit
}

fn drop_apple_proprietary_faces(db: &mut Database) {
    let apple: Vec<ID> = db
        .faces()
        .filter(|face| {
            face.families
                .iter()
                .any(|(name, _)| is_apple_proprietary_font(name, &face.post_script_name))
                || is_apple_proprietary_font("", &face.post_script_name)
        })
        .map(|face| face.id)
        .collect();
    for id in apple {
        db.remove_face(id);
    }
}

/// Process-wide system font database, loaded on first use through the active
/// [`FontDiscovery`].
pub fn system_database() -> Arc<Database> {
    static DB: OnceLock<Arc<Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database::new();
        discovery().load_system_fonts(&mut db);
        drop_apple_proprietary_faces(&mut db);
        Arc::new(db)
    })
    .clone()
}

#[derive(Clone, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "system-fonts"), allow(dead_code))]
enum FileKey {
    Path(std::path::PathBuf),
    Face(usize, ID),
}

/// Bytes of the file holding face `id`, read once per process and shared.
pub(crate) fn shared_face_data(db: &Database, id: ID) -> Option<(Arc<[u8]>, u32)> {
    static FILES: OnceLock<Mutex<HashMap<FileKey, Arc<[u8]>>>> = OnceLock::new();
    let face = db.face(id)?;
    let key = match &face.source {
        #[cfg(feature = "system-fonts")]
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
            FileKey::Path(path.clone())
        }
        _ => FileKey::Face(db as *const Database as usize, id),
    };
    let files = FILES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(data) = files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
    {
        return Some((data, face.index));
    }
    let (data, index) = db.with_face_data(id, |data, index| (Arc::<[u8]>::from(data), index))?;
    files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, data.clone());
    Some((data, index))
}

/// Fallback scan results of one font database, keyed by the whole grapheme
/// cluster: a scan answers for the cluster it was given, so keying
/// it by the base codepoint let `🎉` plus a mark no color face draws decide
/// the face of plain `🎉`. Its IDs belong to one database: the process-wide
/// system database shares [`system_fallback_memo`], any other database gets
/// its own.
#[derive(Debug, Default)]
pub(crate) struct FallbackMemo {
    /// Text and default presentation, by cluster.
    text: HashMap<Box<str>, Option<ID>>,
    /// Emoji presentation, by cluster.
    emoji: HashMap<Box<str>, Option<ID>>,
}
impl FallbackMemo {
    /// Longest cluster kept; longer ones (stacked marks) are scanned again.
    const MAX_CLUSTER_BYTES: usize = 64;
    /// Entries kept before the memo starts over.
    const MAX_ENTRIES: usize = 65_536;
    fn side(&self, emoji: bool) -> &HashMap<Box<str>, Option<ID>> {
        if emoji {
            &self.emoji
        } else {
            &self.text
        }
    }
    /// `Some(result)` when the database was already scanned for `cluster`.
    pub(crate) fn get(&self, cluster: &str, emoji: bool) -> Option<Option<ID>> {
        self.side(emoji).get(cluster).copied()
    }
    pub(crate) fn insert(&mut self, cluster: &str, emoji: bool, id: Option<ID>) {
        if cluster.len() > Self::MAX_CLUSTER_BYTES {
            return;
        }
        if self.len() >= Self::MAX_ENTRIES {
            self.text.clear();
            self.emoji.clear();
        }
        let side = if emoji {
            &mut self.emoji
        } else {
            &mut self.text
        };
        side.insert(cluster.into(), id);
    }
    pub(crate) fn len(&self) -> usize {
        self.text.len() + self.emoji.len()
    }
}
/// Shared handle to a [`FallbackMemo`].
pub(crate) type SharedFallbackMemo = Arc<Mutex<FallbackMemo>>;
/// The memo of the process-wide [`system_database`].
pub(crate) fn system_fallback_memo() -> SharedFallbackMemo {
    static MEMO: OnceLock<SharedFallbackMemo> = OnceLock::new();
    MEMO.get_or_init(SharedFallbackMemo::default).clone()
}
/// Number of clusters whose system fallback is memoized (diagnostics/tests).
pub fn memoized_fallback_count() -> usize {
    system_fallback_memo()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}

type EmbeddedFonts = (u64, Vec<(Arc<[u8]>, u32)>);
fn embedded_registry() -> &'static RwLock<EmbeddedFonts> {
    static FONTS: OnceLock<RwLock<EmbeddedFonts>> = OnceLock::new();
    FONTS.get_or_init(|| RwLock::new((0, Vec::new())))
}

/// Most application fonts held at once: embedded ones (see
/// [`register_embedded_font`]) and the fallbacks of one atlas each.
pub(crate) const MAX_APP_FONTS: usize = 16;
/// Most bytes of application fonts held at once, per budget (64 MiB).
pub(crate) const MAX_APP_FONT_BYTES: usize = 64 * 1024 * 1024;

/// Why a font was not loaded; returned by [`register_embedded_font`],
/// `TextLayout::set_primary_font`, `TextLayout::add_fallback_font` and the
/// [`GlyphAtlas`](super::GlyphAtlas) methods of the same names.
///
/// ```
/// use iron_engine_core::text::{register_embedded_font, FontLoadError};
/// use std::sync::Arc;
///
/// let bytes: Arc<[u8]> = Arc::from(&b"not a font"[..]);
/// assert_eq!(
///     register_embedded_font(bytes, 0),
///     Err(FontLoadError::InvalidEmbeddedFont { index: 0 })
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FontLoadError {
    /// The bytes hold no font face at `index` (primary font).
    InvalidFont {
        /// The face index asked for.
        index: u32,
    },
    /// The bytes hold no font face at `index` (fallback font).
    InvalidFallbackFont {
        /// The face index asked for.
        index: u32,
    },
    /// The bytes hold no font face at `index` (embedded font).
    InvalidEmbeddedFont {
        /// The face index asked for.
        index: u32,
    },
    /// The atlas already holds 16 application fallbacks, or the new one
    /// would take them past 64 MiB.
    FallbackBudgetExceeded {
        /// Application fallbacks already held.
        fonts: usize,
        /// Their bytes plus the bytes of the refused font.
        bytes: usize,
    },
    /// The process already holds 16 embedded fonts, or the new one would
    /// take them past 64 MiB.
    EmbeddedBudgetExceeded {
        /// Embedded fonts already registered.
        fonts: usize,
        /// Their bytes plus the bytes of the refused font.
        bytes: usize,
    },
}

impl std::fmt::Display for FontLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidFont { .. } => "Invalid font",
            Self::InvalidFallbackFont { .. } => "Invalid fallback font",
            Self::InvalidEmbeddedFont { .. } => "Invalid embedded font",
            Self::FallbackBudgetExceeded { .. } => "Fallback budget exceeded",
            Self::EmbeddedBudgetExceeded { .. } => "Embedded font budget exceeded",
        })
    }
}

impl std::error::Error for FontLoadError {}

/// Registers an application font file for every atlas/shaper of the process.
///
/// Fallback order of the primary face: platform system families, generic
/// sans-serif, **registered fonts in registration order**, then any system face
/// covering basic Latin. Registered fonts are also tried before system fallbacks
/// for characters the primary face lacks. With system fonts available the
/// primary face does not change; use `TextLayout::set_primary_font` to force one.
/// At most 16 fonts / 64 MiB.
pub fn register_embedded_font(data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
    if swash::FontRef::from_index(&data, index as usize).is_none() {
        return Err(FontLoadError::InvalidEmbeddedFont { index });
    }
    let mut registry = embedded_registry()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    if registry
        .1
        .iter()
        .any(|(d, i)| *i == index && (Arc::ptr_eq(d, &data) || **d == *data))
    {
        return Ok(());
    }
    let used: usize = registry.1.iter().map(|(d, _)| d.len()).sum();
    if registry.1.len() >= MAX_APP_FONTS || used + data.len() > MAX_APP_FONT_BYTES {
        return Err(FontLoadError::EmbeddedBudgetExceeded {
            fonts: registry.1.len(),
            bytes: used + data.len(),
        });
    }
    registry.1.push((data, index));
    registry.0 = registry.0.wrapping_add(1);
    Ok(())
}

/// Registered embedded fonts, in order.
pub fn embedded_fonts() -> Vec<(Arc<[u8]>, u32)> {
    embedded_fonts_snapshot().1
}
pub(crate) fn embedded_fonts_snapshot() -> EmbeddedFonts {
    embedded_registry()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
pub(crate) fn embedded_generation() -> u64 {
    embedded_registry()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .0
}

/// Font system with a glyph database and a text shaper.
pub struct FontSystem {
    db: Arc<Database>,
    shape_context: ShapeContext,
    scale_context: ScaleContext,
}

impl std::fmt::Debug for FontSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontSystem").finish()
    }
}

impl Default for FontSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FontSystem {
    /// Shares the process-wide system database (no extra load).
    pub fn new() -> Self {
        Self {
            db: system_database(),
            shape_context: ShapeContext::new(),
            scale_context: ScaleContext::new(),
        }
    }

    /// Shared shaping metrics, matching the renderer's font selection and fallback.
    pub fn measure_text_dimensions(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, style.line_height);
        }

        let size = style.font_size.round().clamp(1.0, 512.0) as u32;
        let measure = |line: &str| super::layout::TextLayout::shape(line, size).width;
        let (width, count) = if let Some(width) = max_width.filter(|w| w.is_finite() && *w > 0.0) {
            let ranges = super::layout::wrap_line_ranges(text, size, width);
            let widest = ranges
                .iter()
                .map(|r| measure(text[r.clone()].trim_end()))
                .fold(0.0, f32::max);
            (widest, ranges.len())
        } else {
            text.split('\n').fold((0.0f32, 0usize), |(w, n), line| {
                (w.max(measure(line)), n + 1)
            })
        };
        (width, count as f32 * style.line_height)
    }

    /// Gives access to the scale context
    pub fn scale_context_mut(&mut self) -> &mut ScaleContext {
        &mut self.scale_context
    }

    /// Gives access to the shape context
    pub fn shape_context_mut(&mut self) -> &mut ShapeContext {
        &mut self.shape_context
    }

    /// Returns the database of loaded fonts.
    pub fn font_database(&self) -> &Database {
        &self.db
    }
}

#[cfg(test)]
mod apple_font_tests {
    use super::is_apple_proprietary_font;

    #[test]
    fn apple_families_and_aliases_are_recognized() {
        for (family, ps) in [
            ("SF Pro", "SFPro-Regular"),
            ("SF Pro Text", "SFProText-Regular"),
            ("SF Compact", "SFCompact-Regular"),
            ("SF Mono", "SFMono-Regular"),
            ("SF Arabic", "SFArabic-Regular"),
            ("New York", "NewYorkMedium-Regular"),
            ("System Font", ".SFNS-Regular"),
            (".AppleSystemUIFont", ""),
            ("", ".SFNS-Regular"),
            ("SF Symbols", "SFSymbols"),
        ] {
            assert!(is_apple_proprietary_font(family, ps), "{family} / {ps}");
        }
    }

    #[test]
    fn other_system_fonts_stay_available() {
        for (family, ps) in [
            ("Helvetica Neue", "HelveticaNeue"),
            ("PingFang SC", "PingFangSC-Regular"),
            ("Apple Color Emoji", "AppleColorEmoji"),
            ("Segoe UI", "SegoeUI"),
            ("Roboto", "Roboto-Regular"),
            ("Sfera", "Sfera-Regular"),
            ("Noto Sans", "NotoSans-Regular"),
        ] {
            assert!(!is_apple_proprietary_font(family, ps), "{family} / {ps}");
        }
    }
}

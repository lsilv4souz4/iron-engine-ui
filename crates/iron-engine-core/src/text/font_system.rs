//! # Typography engine with Swash and FontDB
//!
//! Provides text measurement for the layout engine (measure functions) and MD3 typographic shaping,
//! plus the fonts shared by the process:
//!
//! - the system font database is loaded **once per process**
//!   ([`system_database`]), when some text needs a font the embedded ones
//!   do not have;
//! - the bytes of each system font file are read once and shared
//!   through `Arc` between atlases and threads;
//! - the system fallback choice is memoized per grapheme cluster (positive
//!   and negative), so the whole database is scanned at most once per
//!   cluster; a scan that could not read some face is not memoized;
//! - [`register_embedded_font`] installs application font bytes (for example
//!   an `include_bytes!` of a bundled Roboto) used when the system has no
//!   usable font (web, minimal Linux) and as a fallback before the system fonts.

use fontdb::{Database, ID};
use iron_engine_runtime::guardian::{Cache, CacheUsage, Pressure};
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

/// Contents of a font file. A clone shares the bytes: those of a font compiled
/// into the program are read from the program itself, never copied.
#[derive(Clone)]
pub struct FontBytes(Contents);

#[derive(Clone)]
enum Contents {
    Program(&'static [u8]),
    Shared(Arc<[u8]>),
    Mapped(Arc<dyn AsRef<[u8]> + Send + Sync>),
}

impl FontBytes {
    /// Bytes `owner` keeps for as long as it lives, such as a mapped file. It
    /// must return the same slice every time.
    pub fn mapped(owner: Arc<dyn AsRef<[u8]> + Send + Sync>) -> Self {
        Self(Contents::Mapped(owner))
    }
    /// Bytes of private memory they take.
    fn copied(&self) -> usize {
        match &self.0 {
            Contents::Shared(bytes) => bytes.len(),
            Contents::Program(_) | Contents::Mapped(_) => 0,
        }
    }
    /// Nobody else holds these bytes (those of the program are nobody's).
    fn unshared(&self) -> bool {
        match &self.0 {
            Contents::Shared(bytes) => Arc::strong_count(bytes) == 1,
            Contents::Mapped(owner) => Arc::strong_count(owner) == 1,
            Contents::Program(_) => true,
        }
    }
    /// Both are the same bytes in memory, not only equal ones.
    pub fn same(&self, other: &Self) -> bool {
        std::ptr::eq::<[u8]>(&**self, &**other)
    }
    /// The bytes as an `Arc`: a copy when they are part of the program or of a
    /// mapped file.
    pub fn to_arc(&self) -> Arc<[u8]> {
        match &self.0 {
            Contents::Program(bytes) => Arc::from(*bytes),
            Contents::Shared(bytes) => bytes.clone(),
            Contents::Mapped(owner) => Arc::from((**owner).as_ref()),
        }
    }
}

impl std::ops::Deref for FontBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.0 {
            Contents::Program(bytes) => bytes,
            Contents::Shared(bytes) => bytes,
            Contents::Mapped(owner) => (**owner).as_ref(),
        }
    }
}

impl std::fmt::Debug for FontBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FontBytes({} bytes)", self.len())
    }
}

impl From<&'static [u8]> for FontBytes {
    fn from(bytes: &'static [u8]) -> Self {
        Self(Contents::Program(bytes))
    }
}

impl From<Arc<[u8]>> for FontBytes {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(Contents::Shared(bytes))
    }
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
    shared_system_database().clone()
}

static SYSTEM_DATABASE: OnceLock<Arc<Database>> = OnceLock::new();

fn shared_system_database() -> &'static Arc<Database> {
    SYSTEM_DATABASE.get_or_init(|| {
        let mut db = Database::new();
        discovery().load_system_fonts(&mut db);
        drop_apple_proprietary_faces(&mut db);
        Arc::new(db)
    })
}

/// Where an atlas looks fonts up by name.
pub(crate) enum FontDatabase {
    /// The process-wide [`system_database`], read when first asked for: an app
    /// whose embedded font covers its text never reads the system's fonts.
    System,
    Own(Arc<Database>),
}

impl FontDatabase {
    pub(crate) fn get(&self) -> &Database {
        match self {
            Self::System => shared_system_database(),
            Self::Own(db) => db,
        }
    }
    fn shared(&self) -> &Arc<Database> {
        match self {
            Self::System => shared_system_database(),
            Self::Own(db) => db,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "system-fonts"), allow(dead_code))]
enum FileKey {
    Path(std::path::PathBuf),
    /// A face whose bytes live in a database. The key keeps the database: an
    /// address alone could belong to another one later.
    Face(DatabaseKey, ID),
}

/// A database, equal only to itself.
#[derive(Clone)]
struct DatabaseKey(Arc<Database>);

impl PartialEq for DatabaseKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DatabaseKey {}

impl std::hash::Hash for DatabaseKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

/// Reads a system font file without copying it, or declines with `None`.
pub type FontFileReader = fn(&std::path::Path) -> Option<FontBytes>;

static FILE_READER: OnceLock<FontFileReader> = OnceLock::new();

/// Installs how the host reads the files of the system's fonts; a file it
/// declines is copied to memory. Only the first call of the process counts,
/// and it returns `true`.
pub fn install_font_file_reader(reader: FontFileReader) -> bool {
    FILE_READER.set(reader).is_ok()
}

static FILES: OnceLock<Mutex<HashMap<FileKey, FontBytes>>> = OnceLock::new();

/// System font files open in the process and the private memory their copies
/// take (diagnostics/tests). A file the host maps takes none.
pub fn open_system_fonts() -> (usize, usize) {
    FILES.get().map_or((0, 0), |files| {
        let files = files.lock().unwrap_or_else(|e| e.into_inner());
        (files.len(), files.values().map(FontBytes::copied).sum())
    })
}

/// Bytes of the file holding face `id`, opened once per process and shared.
pub(crate) fn shared_face_data(source: &FontDatabase, id: ID) -> Option<(FontBytes, u32)> {
    let db = source.shared();
    let face = db.face(id)?;
    let key = match &face.source {
        #[cfg(feature = "system-fonts")]
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
            FileKey::Path(path.clone())
        }
        _ => FileKey::Face(DatabaseKey(db.clone()), id),
    };
    let files = FILES.get_or_init(|| {
        iron_engine_runtime::guardian::register_cache(&FILES_CACHE);
        Mutex::new(HashMap::new())
    });
    if let Some(data) = files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
    {
        return Some((data, face.index));
    }
    let mapped = match &key {
        FileKey::Path(path) => FILE_READER.get().and_then(|read| read(path)),
        FileKey::Face(..) => None,
    };
    let (data, index) = match mapped {
        Some(data) => (data, face.index),
        None => db.with_face_data(id, |data, index| (Arc::<[u8]>::from(data).into(), index))?,
    };
    let mut files = files.lock().unwrap_or_else(|e| e.into_inner());
    // A database the app replaced: nobody reads its faces any more.
    files.retain(|key, data| matches!(key, FileKey::Path(_)) || !data.unshared());
    files.insert(key, data.clone());
    Some((data, index))
}

/// The open font files in the guardian's inventory.
static FILES_CACHE: Cache = Cache::new(
    "text.fonts",
    || {
        let (entries, bytes) = open_system_fonts();
        CacheUsage {
            bytes: bytes as u64,
            entries: entries as u64,
            ..CacheUsage::default()
        }
    },
    release_unused_fonts,
);

/// Closes the font files no shaped text and no atlas uses; returns the private
/// memory given back. The next text that needs one opens it again.
fn release_unused_fonts(_level: Pressure) -> usize {
    let Some(files) = FILES.get() else {
        return 0;
    };
    let mut freed = 0;
    files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, data| {
            let keep = !data.unshared();
            if !keep {
                freed += data.copied();
            }
            keep
        });
    freed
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
    /// The bytes hold no font face at `index`, or that face lacks what
    /// measuring text needs: `head`, `maxp`, a metric in `hhea` (primary font).
    InvalidFont {
        /// The face index asked for.
        index: u32,
    },
    /// The bytes hold no font face at `index`, or that face lacks what
    /// measuring text needs: `head`, `maxp`, a metric in `hhea` (fallback font).
    InvalidFallbackFont {
        /// The face index asked for.
        index: u32,
    },
    /// The bytes hold no font face at `index`, or that face lacks what
    /// measuring text needs: `head`, `maxp`, a metric in `hhea` (embedded font).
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

/// Face `index` of a font file, when text can be measured with it. The shaping
/// library counts on what the format asks for: the tables `head` and `maxp`,
/// one metric or more in `hhea`, descenders that can change sign and glyph
/// numbers of 16 bits.
pub(crate) fn usable_face(data: &[u8], index: u32) -> Option<swash::FontRef<'_>> {
    use swash::TableProvider;
    /// Where `hhea` keeps its number of metrics.
    const METRICS: std::ops::Range<usize> = 34..36;
    /// Where `hhea` and `vhea` keep their descender, and `OS/2` its
    /// typographic one.
    const DESCENDER: std::ops::Range<usize> = 6..8;
    const TYPOGRAPHIC_DESCENDER: std::ops::Range<usize> = 70..72;
    let font = swash::FontRef::from_index(data, index as usize)?;
    let table = |tag| font.table_by_tag(swash::tag_from_bytes(tag));
    let counted = table(b"hhea")
        .is_none_or(|header| header.get(METRICS).is_some_and(|count| count != [0, 0]));
    // The lowest 16-bit number has no opposite.
    let signed = [
        (b"hhea", DESCENDER),
        (b"vhea", DESCENDER),
        (b"OS/2", TYPOGRAPHIC_DESCENDER),
    ]
    .into_iter()
    .all(|(tag, place)| table(tag).is_none_or(|t| t.get(place) != Some(&[0x80, 0])));
    let usable = table(b"head").is_some()
        && table(b"maxp").is_some()
        && counted
        && signed
        && character_tables(data, font.offset).all(glyph_numbers_fit);
    usable.then_some(font)
}

/// From where each `cmap` table of a face starts to the end of the file. The
/// shaping library follows the offsets, in the directory and in the table,
/// whatever length the directory gives.
fn character_tables(data: &[u8], face: u32) -> impl Iterator<Item = &[u8]> {
    let directory = data.get(face as usize..).unwrap_or_default();
    let count = match directory {
        [_, _, _, _, high, low, ..] => u16::from_be_bytes([*high, *low]),
        _ => 0,
    };
    let (records, _) = directory.get(12..).unwrap_or_default().as_chunks::<16>();
    records
        .iter()
        .take(usize::from(count))
        .filter_map(move |record| match record {
            [b'c', b'm', b'a', b'p', _, _, _, _, a, b, c, d, ..] => {
                data.get(u32::from_be_bytes([*a, *b, *c, *d]) as usize..)
            }
            _ => None,
        })
}

/// Whether the groups of a `cmap` table (subtables of format 12) start at glyph
/// numbers of 16 bits, the only ones a font has. The shaping library reads only
/// the low byte of the format, so that byte decides here too.
fn glyph_numbers_fit(cmap: &[u8]) -> bool {
    let long = |at: usize| -> Option<u32> {
        let bytes = cmap.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    let (records, _) = cmap.get(4..).unwrap_or_default().as_chunks::<8>();
    let count = long(0).map_or(0, |version_and_count| version_and_count & 0xFFFF);
    records
        .iter()
        .take(count as usize)
        .all(|&[_, _, _, _, a, b, c, d]| {
            let offset = u32::from_be_bytes([a, b, c, d]) as usize;
            let subtable = cmap.get(offset..).unwrap_or_default();
            if !matches!(subtable, [_, 12, ..]) {
                return true;
            }
            let count = offset.checked_add(12).and_then(long).unwrap_or(0);
            // Its header takes 16 bytes, and the library reads past them without
            // asking whether they are there.
            let Some(groups) = subtable.get(16..) else {
                return false;
            };
            let (groups, _) = groups.as_chunks::<12>();
            // The first glyph is the last of the three numbers of a group.
            groups
                .iter()
                .take(count as usize)
                .all(|group| matches!(group, [.., 0, 0, _, _]))
        })
}

/// Registers an application font file for every atlas/shaper of the process.
///
/// Fallback order of the primary face: platform system families, generic
/// sans-serif, **registered fonts in registration order**, then any system face
/// covering basic Latin. Registered fonts are also tried before system fallbacks
/// for characters the primary face lacks. With system fonts available the
/// primary face does not change; use `TextLayout::set_primary_font` to force one.
/// At most 16 fonts / 64 MiB.
pub fn register_embedded_font(data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
    if usable_face(&data, index).is_none() {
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
        shared_system_database()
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

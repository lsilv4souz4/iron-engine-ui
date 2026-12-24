//! Logical metrics and font-run identities shared with the renderer's Swash shaper.
//! Fallback, UAX #9 visual order and grapheme caret stops share the same shaped runs.
// Hot per-frame path (tessellation, glyph shaping/atlas, layout); indices are produced by the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]
/// The error of [`TextLayout::set_primary_font`] and
/// [`TextLayout::add_fallback_font`], here beside them; documented at
/// `text::FontLoadError`.
pub use super::font_system::FontLoadError;
use super::opentype::{FontFeatures, FontOptions, FontVariations};
use super::{atlas::ShapedGlyph, GlyphAtlas};
use iron_engine_runtime::guardian::{Cache, CacheUsage, Pressure};
use std::{cell::RefCell, collections::HashMap, ops::Range, sync::Arc};

pub use iron_semantics::caret::CaretAffinity;
#[derive(Debug, Clone, Copy, PartialEq)]
/// Caret position in a shaped line.
pub struct TextCaret {
    /// Flat index of the grapheme boundary.
    pub index: usize,
    /// Edge the caret is attached to.
    pub affinity: CaretAffinity,
    /// Horizontal position of the caret, in logical pixels.
    pub x: f32,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
/// Horizontal position, width and direction of one grapheme.
pub struct GraphemeMetrics {
    /// Left edge, in logical pixels.
    pub x: f32,
    /// Width, in logical pixels.
    pub width: f32,
    /// True when the grapheme is laid out right to left.
    pub rtl: bool,
}

#[derive(Debug, Clone)]
/// Shaped text layout with its glyphs and total width.
pub struct TextLayout {
    /// Shaped glyphs in visual order.
    pub glyphs: Vec<ShapedGlyph>,
    /// Total width, in logical pixels.
    pub width: f32,
    /// Where a caret can stand: found the first time one is asked for, which
    /// for most texts is never.
    carets: std::sync::OnceLock<Box<Carets>>,
    metrics: Vec<GraphemeMetrics>,
    /// Byte offsets of every grapheme boundary of the shaped text, plus its end.
    boundaries: Vec<usize>,
    /// The min-content width of the shaped paragraph under the plain rules
    /// of the line breaker, found on first use (see `TextLayout::min_content`).
    min_content: LazyWidth,
}

/// Caret stops of a shaped text.
#[derive(Debug, Clone)]
struct Carets {
    /// By grapheme boundary.
    stops: Vec<f32>,
    /// In visual order; two may belong to one logical boundary.
    positions: Vec<TextCaret>,
}

/// A width found on first use and kept: the bits of an `f32`, or
/// [`LazyWidth::UNSET`] until then. Four bytes, so it sits in the padding
/// after `TextLayout::width` and the shaped entry does not grow (a
/// `OnceLock<f32>` made it 8 bytes larger, which measured 1% slower on a
/// cache that misses every lookup). Threads that race compute the same
/// number, so a plain store is enough.
#[derive(Debug)]
struct LazyWidth(std::sync::atomic::AtomicU32);

impl LazyWidth {
    /// A NaN pattern no measured width has.
    const UNSET: u32 = u32::MAX;

    const fn new() -> Self {
        Self(std::sync::atomic::AtomicU32::new(Self::UNSET))
    }

    fn get(&self) -> Option<f32> {
        let bits = self.0.load(std::sync::atomic::Ordering::Relaxed);
        (bits != Self::UNSET).then(|| f32::from_bits(bits))
    }

    fn get_or_init(&self, find: impl FnOnce() -> f32) -> f32 {
        if let Some(width) = self.get() {
            return width;
        }
        let width = find();
        self.0
            .store(width.to_bits(), std::sync::atomic::Ordering::Relaxed);
        width
    }
}

impl Clone for LazyWidth {
    fn clone(&self) -> Self {
        Self(std::sync::atomic::AtomicU32::new(
            self.0.load(std::sync::atomic::Ordering::Relaxed),
        ))
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Counters for the text layout caches.
pub struct TextCacheStats {
    /// Wrap cache lookups that found an entry.
    pub wrap_hits: u64,
    /// Wrap cache lookups that missed.
    pub wrap_misses: u64,
    /// Entries in the wrap cache.
    pub wrap_entries: usize,
    /// Shaping cache lookups that found an entry.
    pub hits: u64,
    /// Shaping cache lookups that missed.
    pub misses: u64,
    /// Entries evicted from the caches.
    pub evictions: u64,
    /// Entries in the shaping cache.
    pub entries: usize,
    /// Bytes retained by the caches.
    pub retained_bytes: usize,
    /// Peak bytes retained by the caches.
    pub peak_retained_bytes: usize,
    /// Byte budget of the caches.
    pub budget_bytes: usize,
    /// Count limits (default 512 shaped runs / 256 wraps), see `set_cache_entry_limits`.
    pub max_entries: usize,
    /// Maximum number of wrap cache entries.
    pub max_wrap_entries: usize,
    /// Non-empty texts shaped while no usable font existed (they measure zero).
    pub shaped_without_font: u64,
}
/// Painted frames an entry may go unused before `end_frame` drops it; generous
/// enough for a blinking caret or a toggled panel to keep its entries.
const SWEEP_FRAMES: u64 = 3;
/// Painted frames between two sweeps.
const SWEEP_EVERY: u64 = 4;
/// A short text (a label that goes back and forth between two names, a
/// counter that repeats) may go unused for longer: its entry costs little and
/// shaping it again costs as much as shaping a longer one. Four seconds of
/// animation at 60 frames per second.
const SHORT_SWEEP_FRAMES: u64 = 240;
/// Largest entry [`SHORT_SWEEP_FRAMES`] is for.
const SHORT_ENTRY_BYTES: usize = 2 * 1024;
/// All the unused short entries together keep at most this, so a heavy screen
/// that closed still gives its memory back at once.
const SHORT_UNUSED_BUDGET: usize = 128 * 1024;
/// The count limits never evict an entry touched in the current or the last
/// painted frame: a frame that paints more texts than the limit (800 tab
/// labels against 512) would otherwise reshape all of them on every frame,
/// each miss evicting a text the same frame still needs. Such a
/// frame keeps its texts above the count limit; the byte budget still bounds
/// the memory, and `end_frame` drops them once they go unused.
const PROTECTED_FRAMES: u64 = 2;
/// A full cache evicts its oldest `limit / EVICT_BATCH_DIVISOR` extra entries
/// at once, so the O(entries) scan is paid once per batch of misses.
const EVICT_BATCH_DIVISOR: usize = 8;
/// An entry is kept only when it takes at most `budget / this` bytes, so one
/// huge text cannot push every other entry out. A fixed
/// limit of 4096 bytes of text was too small: a 6 KB paragraph was shaped
/// again on every call.
const MAX_ENTRY_BUDGET_DIVISOR: usize = 4;
struct CacheEntry {
    layout: Arc<TextLayout>,
    bytes: usize,
    used: u64,
    /// Painted frame that last touched the entry (see `TextLayout::end_frame`).
    frame: u64,
}
/// Lines of a wrap cache entry: plain ranges (`wrap_line_ranges*`) or lines
/// with their hyphen flag (`wrap_lines_with`).
#[derive(Clone)]
enum WrapLines {
    Plain(Arc<[Range<usize>]>),
    Styled(Arc<[WrappedLine]>),
}
/// Wrap cache key: size, weight, width bits, font settings, and the options of
/// `wrap_lines_with` (`None` for the plain wrap).
type WrapKey = (u32, u16, u32, u64, Option<WrapOptions>);
struct WrapEntry {
    lines: WrapLines,
    bytes: usize,
    used: u64,
    /// Painted frame that last touched the entry.
    frame: u64,
}
struct LayoutService {
    stats: TextCacheStats,
    clock: u64,
    /// Painted-frame counter, advanced only by `TextLayout::end_frame`.
    frame: u64,
    /// Painted frame in which a scan left no entry old enough to give way to
    /// a new one. What comes in or is used after it in the same frame is
    /// newer, so the texts that follow need no scan: a screen that brings
    /// thousands of them paid one each.
    shapes_settled: Option<u64>,
    /// The same for the wraps.
    wraps_settled: Option<u64>,
    revision: u64,
    embedded_generation: u64,
    shaper: GlyphAtlas,
    /// `FontSettings::fingerprint` of the shaper (family, weight, tracking):
    /// part of every cache key.
    settings: u64,
    /// Shapes by (size, weight, font options, settings) and text.
    cache: HashMap<(u32, u16, FontOptions, u64), HashMap<String, CacheEntry>>,
    wraps: HashMap<WrapKey, HashMap<String, WrapEntry>>,
    /// Widths of the pieces of [`wrap_line_ranges_in_pieces`].
    pieces: PieceCache,
}

/// Byte budget of the piece widths (its own: a shaped run of a
/// 9 KB Arabic piece holds about 500 KB of glyphs, carets and positions,
/// and the 8 MB of the shaping cache held about 16 of them, so the pieces
/// of a long window evicted each other before any was reused).
const PIECE_BUDGET: usize = 16 * 1024 * 1024;

/// What the line breaker reads of a shaped piece, about 12 bytes
/// per grapheme.
#[derive(Debug)]
struct PieceWidths {
    /// Grapheme boundaries of the piece, ending with its length.
    boundaries: Vec<usize>,
    /// Width of each grapheme.
    widths: Vec<f32>,
}

#[derive(Debug)]
struct PieceEntry {
    widths: std::rc::Rc<PieceWidths>,
    used: u64,
    bytes: usize,
}

/// (size, weight, font settings) of a piece.
type PieceKey = (u32, u16, u64);

/// Piece widths by (size, weight, font settings) and text.
#[derive(Debug, Default)]
struct PieceCache {
    runs: HashMap<PieceKey, HashMap<Box<str>, PieceEntry>>,
    bytes: usize,
}

impl PieceCache {
    fn insert(&mut self, key: PieceKey, text: &str, entry: PieceEntry) {
        if self.bytes + entry.bytes > PIECE_BUDGET {
            // Drop the oldest until a quarter of the budget is free.
            let mut ages: Vec<(u64, PieceKey, Box<str>)> = self
                .runs
                .iter()
                .flat_map(|(k, runs)| runs.iter().map(move |(t, e)| (e.used, *k, t.clone())))
                .collect();
            ages.sort_unstable_by_key(|(used, _, _)| *used);
            for (_, k, t) in ages {
                if self.bytes + entry.bytes <= PIECE_BUDGET / 4 * 3 {
                    break;
                }
                if let Some(old) = self.runs.get_mut(&k).and_then(|runs| runs.remove(&t)) {
                    self.bytes = self.bytes.saturating_sub(old.bytes);
                }
            }
            self.runs.retain(|_, runs| !runs.is_empty());
        }
        self.bytes += entry.bytes;
        self.runs.entry(key).or_default().insert(text.into(), entry);
    }
}

iron_thread_store::thread_store! {
    // No raster storage beyond a byte; the font database itself is process-wide.
    static SERVICE: RefCell<LayoutService> = RefCell::new(LayoutService {
        stats: TextCacheStats {
            budget_bytes: 8 * 1024 * 1024,
            max_entries: 512,
            max_wrap_entries: 256,
            ..Default::default()
        },
        clock: 0,
        frame: 0,
        shapes_settled: None,
        wraps_settled: None,
        revision: 0,
        embedded_generation: super::font_system::embedded_generation(),
        shaper: {
            iron_engine_runtime::guardian::register_cache(&TEXT_CACHE);
            GlyphAtlas::new(1)
        },
        settings: md3_design::FontSettings::default().fingerprint(),
        cache: HashMap::new(),
        wraps: HashMap::new(),
        pieces: PieceCache::default(),
    });
}
/// Share of the budget the caches keep when memory is asked back while the
/// screen stays: the most recent texts, which are the ones on it.
const MODERATE_DIVISOR: usize = 4;

/// The text caches of the asking thread in the guardian's inventory.
static TEXT_CACHE: Cache = Cache::new(
    "text.layout",
    || {
        SERVICE.with(|s| {
            let Ok(s) = s.try_borrow() else {
                return CacheUsage::default();
            };
            let t = &s.stats;
            CacheUsage {
                bytes: (t.retained_bytes + s.pieces.bytes) as u64,
                budget_bytes: Some((t.budget_bytes + PIECE_BUDGET) as u64),
                entries: (t.entries
                    + t.wrap_entries
                    + s.pieces.runs.values().map(HashMap::len).sum::<usize>())
                    as u64,
                hits: Some(t.hits + t.wrap_hits),
                misses: Some(t.misses + t.wrap_misses),
                evictions: Some(t.evictions),
            }
        })
    },
    |level| SERVICE.with(|s| s.try_borrow_mut().map_or(0, |mut s| s.purge(level))),
);

impl LayoutService {
    /// Gives memory back; returns the bytes freed. Text on screen keeps its
    /// glyphs: the widgets hold them.
    fn purge(&mut self, level: Pressure) -> usize {
        let before = self.stats.retained_bytes + self.pieces.bytes;
        if level == Pressure::Moderate {
            let budget = self.stats.budget_bytes;
            // As if the budget were a share of it, for this one pass.
            self.evict_for_bytes(budget - budget / MODERATE_DIVISOR);
            self.pieces = PieceCache::default();
        } else {
            self.clear();
            // `clear` keeps the tables.
            self.cache = HashMap::new();
            self.wraps = HashMap::new();
        }
        before.saturating_sub(self.stats.retained_bytes)
    }
    /// Fonts registered process-wide after this thread started shaping.
    fn sync_embedded_fonts(&mut self) {
        let generation = super::font_system::embedded_generation();
        if generation == self.embedded_generation {
            return;
        }
        self.embedded_generation = generation;
        if self.shaper.sync_embedded_fonts() {
            self.revision = self.revision.wrapping_add(1);
            self.clear();
        }
    }
    fn evict_oldest(&mut self) -> bool {
        let shape = self
            .cache
            .values()
            .flat_map(|runs| runs.values())
            .map(|e| e.used)
            .min();
        let wrap = self
            .wraps
            .values()
            .flat_map(|runs| runs.values())
            .map(|e| e.used)
            .min();
        if wrap.is_some_and(|w| shape.is_none_or(|s| w < s)) {
            self.evict_oldest_wrap()
        } else {
            self.evict_oldest_shape()
        }
    }
    fn evict_oldest_wrap(&mut self) -> bool {
        let victim = self
            .wraps
            .iter()
            .flat_map(|(key, runs)| runs.iter().map(move |(text, e)| (*key, text, e.used)))
            .min_by_key(|(_, _, used)| *used)
            .map(|(key, text, _)| (key, text.clone()));
        let Some((key, text)) = victim else {
            return false;
        };
        if let Some(entry) = self.wraps.get_mut(&key).and_then(|runs| runs.remove(&text)) {
            self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(entry.bytes);
            self.stats.wrap_entries -= 1;
            self.stats.evictions = self.stats.evictions.saturating_add(1);
        }
        self.wraps.retain(|_, runs| !runs.is_empty());
        true
    }
    fn evict_oldest_shape(&mut self) -> bool {
        let victim = self
            .cache
            .iter()
            .flat_map(|(size, runs)| {
                runs.iter()
                    .map(move |(text, entry)| (*size, text, entry.used))
            })
            .min_by_key(|(_, _, used)| *used)
            .map(|(size, text, _)| (size, text.clone()));
        let Some((size, text)) = victim else {
            return false;
        };
        if let Some(entry) = self
            .cache
            .get_mut(&size)
            .and_then(|runs| runs.remove(&text))
        {
            self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(entry.bytes);
            self.stats.entries -= 1;
            self.stats.evictions = self.stats.evictions.saturating_add(1);
        }
        self.cache.retain(|_, runs| !runs.is_empty());
        true
    }
    /// Evicts the `count` least recently used shaped runs in one scan.
    /// `evict_oldest_shape` scans every entry per victim, so a list scrolled
    /// past the count limit paid O(entries) per miss; this pays it once per
    /// batch. `used` stamps come from one clock, so they are unique.
    ///
    /// Only entries untouched for at least `min_age` painted frames are
    /// candidates (0: every entry).
    fn evict_oldest_shapes(&mut self, count: usize, min_age: u64) {
        let frame = self.frame;
        if min_age > 0 && self.shapes_settled == Some(frame) {
            return;
        }
        let stale = |entry_frame: u64| frame.saturating_sub(entry_frame) >= min_age;
        let mut stamps: Vec<u64> = self
            .cache
            .values()
            .flat_map(|runs| runs.values().filter(|e| stale(e.frame)).map(|e| e.used))
            .collect();
        if min_age > 0 && count >= stamps.len() {
            self.shapes_settled = Some(frame);
        }
        if count == 0 || stamps.is_empty() {
            return;
        }
        let nth = count.min(stamps.len()) - 1;
        let (_, &mut cutoff, _) = stamps.select_nth_unstable(nth);
        let (mut freed, mut dropped) = (0usize, 0usize);
        for runs in self.cache.values_mut() {
            runs.retain(|_, e| {
                let keep = e.used > cutoff || !stale(e.frame);
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    dropped += 1;
                }
                keep
            });
        }
        self.cache.retain(|_, runs| !runs.is_empty());
        self.stats.entries = self.stats.entries.saturating_sub(dropped);
        self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(freed);
        self.stats.evictions = self.stats.evictions.saturating_add(dropped as u64);
    }
    /// Frees room for `incoming` bytes under the byte budget, plus an eighth
    /// of the budget of slack, evicting least recently used entries of both
    /// caches in one pass (`evict_oldest` scanned everything per victim).
    fn evict_for_bytes(&mut self, incoming: usize) {
        let budget = self.stats.budget_bytes;
        if self.stats.retained_bytes.saturating_add(incoming) <= budget {
            return;
        }
        let target = budget
            .saturating_sub(incoming)
            .saturating_sub(budget / EVICT_BATCH_DIVISOR);
        let mut all: Vec<(u64, usize)> = self
            .cache
            .values()
            .flat_map(|runs| runs.values().map(|e| (e.used, e.bytes)))
            .chain(
                self.wraps
                    .values()
                    .flat_map(|runs| runs.values().map(|e| (e.used, e.bytes))),
            )
            .collect();
        all.sort_unstable_by_key(|(used, _)| *used);
        let mut retained = self.stats.retained_bytes;
        let mut cutoff = None;
        for (used, bytes) in all {
            if retained <= target {
                break;
            }
            retained = retained.saturating_sub(bytes);
            cutoff = Some(used);
        }
        let Some(cutoff) = cutoff else {
            return;
        };
        let (mut freed, mut shapes, mut wraps) = (0usize, 0usize, 0usize);
        for runs in self.cache.values_mut() {
            runs.retain(|_, e| {
                let keep = e.used > cutoff;
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    shapes += 1;
                }
                keep
            });
        }
        for runs in self.wraps.values_mut() {
            runs.retain(|_, e| {
                let keep = e.used > cutoff;
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    wraps += 1;
                }
                keep
            });
        }
        self.cache.retain(|_, runs| !runs.is_empty());
        self.wraps.retain(|_, runs| !runs.is_empty());
        self.stats.entries = self.stats.entries.saturating_sub(shapes);
        self.stats.wrap_entries = self.stats.wrap_entries.saturating_sub(wraps);
        self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(freed);
        self.stats.evictions = self.stats.evictions.saturating_add((shapes + wraps) as u64);
    }
    /// Batch counterpart of `evict_oldest_wrap`, see `evict_oldest_shapes`.
    ///
    /// Only entries untouched for at least `min_age` painted frames are
    /// candidates (0: every entry).
    fn evict_oldest_wraps(&mut self, count: usize, min_age: u64) {
        let frame = self.frame;
        if min_age > 0 && self.wraps_settled == Some(frame) {
            return;
        }
        let stale = |entry_frame: u64| frame.saturating_sub(entry_frame) >= min_age;
        let mut stamps: Vec<u64> = self
            .wraps
            .values()
            .flat_map(|runs| runs.values().filter(|e| stale(e.frame)).map(|e| e.used))
            .collect();
        if min_age > 0 && count >= stamps.len() {
            self.wraps_settled = Some(frame);
        }
        if count == 0 || stamps.is_empty() {
            return;
        }
        let nth = count.min(stamps.len()) - 1;
        let (_, &mut cutoff, _) = stamps.select_nth_unstable(nth);
        let (mut freed, mut dropped) = (0usize, 0usize);
        for runs in self.wraps.values_mut() {
            runs.retain(|_, e| {
                let keep = e.used > cutoff || !stale(e.frame);
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    dropped += 1;
                }
                keep
            });
        }
        self.wraps.retain(|_, runs| !runs.is_empty());
        self.stats.wrap_entries = self.stats.wrap_entries.saturating_sub(dropped);
        self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(freed);
        self.stats.evictions = self.stats.evictions.saturating_add(dropped as u64);
    }
    /// Drops entries untouched for more than `SWEEP_FRAMES` painted frames;
    /// short ones last [`SHORT_SWEEP_FRAMES`], within [`SHORT_UNUSED_BUDGET`].
    fn sweep_unused(&mut self) {
        let (frame, mut freed, mut dropped) = (self.frame, 0usize, 0usize);
        let mut short_unused = 0usize;
        for runs in self.cache.values_mut() {
            runs.retain(|_, e| {
                let unused = frame.saturating_sub(e.frame);
                let mut keep = unused <= SWEEP_FRAMES;
                if !keep && unused <= SHORT_SWEEP_FRAMES && e.bytes <= SHORT_ENTRY_BYTES {
                    short_unused = short_unused.saturating_add(e.bytes);
                    keep = short_unused <= SHORT_UNUSED_BUDGET;
                }
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    dropped += 1;
                    self.stats.entries = self.stats.entries.saturating_sub(1);
                }
                keep
            });
        }
        for runs in self.wraps.values_mut() {
            runs.retain(|_, e| {
                let keep = frame.saturating_sub(e.frame) <= SWEEP_FRAMES;
                if !keep {
                    freed = freed.saturating_add(e.bytes);
                    dropped += 1;
                    self.stats.wrap_entries = self.stats.wrap_entries.saturating_sub(1);
                }
                keep
            });
        }
        if dropped > 0 {
            self.cache.retain(|_, runs| !runs.is_empty());
            self.wraps.retain(|_, runs| !runs.is_empty());
            self.stats.retained_bytes = self.stats.retained_bytes.saturating_sub(freed);
            self.stats.evictions = self.stats.evictions.saturating_add(dropped as u64);
        }
    }
    fn clear(&mut self) {
        self.stats.evictions = self
            .stats
            .evictions
            .saturating_add((self.stats.entries + self.stats.wrap_entries) as u64);
        self.stats.entries = 0;
        self.stats.wrap_entries = 0;
        self.stats.retained_bytes = 0;
        self.cache.clear();
        self.wraps.clear();
        self.pieces = PieceCache::default();
    }
}

/// Grapheme boundaries and widths of `text` shaped whole, as
/// [`TextLayout::shape_weighted`] gives them (`weight` already a style weight
/// key), kept in the piece cache instead of the shaping cache.
fn piece_widths(text: &str, size_dp: u32, weight: u16) -> std::rc::Rc<PieceWidths> {
    SERVICE.with(|service| {
        let mut s = service.borrow_mut();
        s.sync_embedded_fonts();
        s.clock = s.clock.wrapping_add(1);
        let clock = s.clock;
        let key = (size_dp, weight, s.settings);
        if let Some(entry) = s
            .pieces
            .runs
            .get_mut(&key)
            .and_then(|runs| runs.get_mut(text))
        {
            entry.used = clock;
            return entry.widths.clone();
        }
        let glyphs = s
            .shaper
            .shape_text_with(text, size_dp, weight, &FontOptions::italic(false));
        let boundaries = grapheme_boundaries(text);
        let metrics = grapheme_metrics(&boundaries, &glyphs, |_, _, _| {});
        let widths = std::rc::Rc::new(PieceWidths {
            widths: metrics.iter().map(|m| m.width).collect(),
            boundaries,
        });
        let bytes = text.len()
            + widths.boundaries.len() * std::mem::size_of::<usize>()
            + widths.widths.len() * std::mem::size_of::<f32>()
            + 64;
        if bytes <= PIECE_BUDGET / 8 {
            s.pieces.insert(
                key,
                text,
                PieceEntry {
                    widths: widths.clone(),
                    used: clock,
                    bytes,
                },
            );
        }
        widths
    })
}
/// A text cache budget above [`TextCacheBudgetError::MAX_BYTES`] (64 MiB);
/// returned by [`TextLayout::set_cache_budget`], which then changes nothing.
///
/// ```
/// use iron_engine_core::text::layout::TextLayout;
/// use iron_engine_core::text::TextCacheBudgetError;
///
/// let bytes = TextCacheBudgetError::MAX_BYTES + 1;
/// assert_eq!(TextLayout::set_cache_budget(bytes), Err(TextCacheBudgetError { bytes }));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextCacheBudgetError {
    /// The refused budget, in bytes.
    pub bytes: usize,
}

impl TextCacheBudgetError {
    /// The largest budget accepted, in bytes (64 MiB).
    pub const MAX_BYTES: usize = 64 * 1024 * 1024;
}

impl std::fmt::Display for TextCacheBudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Text cache budget exceeds 64 MiB")
    }
}

impl std::error::Error for TextCacheBudgetError {}

impl TextLayout {
    /// Estimated retained shaping + wrapping payload, excluding fonts/hash buckets and Arcs
    /// held by consumers. Eviction does not change font revision or rendering.
    pub fn cache_stats() -> TextCacheStats {
        SERVICE.with(|s| s.borrow().stats)
    }
    /// Sets the byte budget of the text caches.
    pub fn set_cache_budget(bytes: usize) -> Result<(), TextCacheBudgetError> {
        if bytes > TextCacheBudgetError::MAX_BYTES {
            return Err(TextCacheBudgetError { bytes });
        }
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.budget_bytes = bytes;
            while s.stats.retained_bytes > bytes {
                if !s.evict_oldest() {
                    break;
                }
            }
        });
        Ok(())
    }
    /// Marks the end of a painted frame and drops entries unused for the last few
    /// painted frames, releasing memory after a heavy screen closes. Call it only
    /// when a frame was actually painted: idle time never advances the counter, so
    /// nothing is swept (or even visited) while idle. Cost is O(entries).
    pub fn end_frame() {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.frame = s.frame.wrapping_add(1);
            // Every entry is looked at, so not on every frame.
            if s.frame % SWEEP_EVERY == 0 {
                s.sweep_unused();
            }
        });
    }
    /// Clears the text caches.
    pub fn clear_cache() {
        SERVICE.with(|s| s.borrow_mut().clear());
    }
    /// Resets the cache counters.
    pub fn reset_cache_stats() {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.wrap_hits = 0;
            s.stats.wrap_misses = 0;
            s.stats.hits = 0;
            s.stats.misses = 0;
            s.stats.evictions = 0;
            s.stats.peak_retained_bytes = s.stats.retained_bytes;
        });
    }
    /// Estimates the bytes used by this layout.
    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.glyphs.capacity() * std::mem::size_of::<ShapedGlyph>()
            // What the carets take once asked for, counted from the start: the
            // budget holds whatever is asked later.
            + self.boundaries.len()
                * (std::mem::size_of::<f32>() + 2 * std::mem::size_of::<TextCaret>())
            + self.metrics.capacity() * std::mem::size_of::<GraphemeMetrics>()
            + self.boundaries.capacity() * std::mem::size_of::<usize>()
    }
    /// Count limits of the shaping and wrap caches. Both still share the
    /// byte budget of `set_cache_budget`. Lowering a limit evicts the oldest entries.
    pub fn set_cache_entry_limits(shapes: usize, wraps: usize) {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.max_entries = shapes;
            s.stats.max_wrap_entries = wraps;
            let (shape_excess, wrap_excess) = (
                s.stats.entries.saturating_sub(shapes),
                s.stats.wrap_entries.saturating_sub(wraps),
            );
            s.evict_oldest_shapes(shape_excess, 0);
            s.evict_oldest_wraps(wrap_excess, 0);
        });
    }
    /// `false` when this thread's shaper has no usable font (no system font and
    /// no embedded font registered): every text then measures zero.
    pub fn has_font() -> bool {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.sync_embedded_fonts();
            s.shaper.has_primary_font()
        })
    }
    /// [`Self::font_revision`] after picking up newly registered embedded fonts,
    /// exactly as the next shaping call would: while it is unchanged, shaping the
    /// same run again yields the same glyphs.
    pub fn synced_font_revision() -> u64 {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.sync_embedded_fonts();
            s.revision
        })
    }
    /// UI-thread epoch used by retained scenes. Only successful configuration
    /// changes invalidate pixels; shaping cache eviction does not change fonts.
    pub fn font_revision() -> u64 {
        SERVICE.with(|s| s.borrow().revision)
    }
    /// UI-thread font configuration; measured runs retain their face for rasterization.
    pub fn set_primary_font(data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.shaper.set_primary_font(data, index)?;
            s.revision = s.revision.wrapping_add(1);
            s.clear();
            Ok(())
        })
    }
    /// Applies the theme's family, weight and optical sizing to this thread's
    /// shaper. Cheap when unchanged; on a change the font revision is
    /// bumped and the caches are cleared (their keys also carry the settings
    /// fingerprint). Returns whether anything changed.
    pub fn set_font_settings(settings: &md3_design::FontSettings) -> bool {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            if !s.shaper.set_font_settings(settings) {
                return false;
            }
            s.settings = settings.fingerprint();
            s.revision = s.revision.wrapping_add(1);
            s.clear();
            true
        })
    }
    /// Font settings of this thread's shaper.
    pub fn font_settings() -> md3_design::FontSettings {
        SERVICE.with(|s| s.borrow().shaper.font_settings().clone())
    }
    /// Primary face of this thread's shaper, if any.
    pub fn primary_face() -> Option<Arc<super::atlas::ShapedFont>> {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.sync_embedded_fonts();
            s.shaper.primary_face()
        })
    }
    /// Adds a font used as fallback for glyphs missing in the primary font.
    pub fn add_fallback_font(data: Arc<[u8]>, index: u32) -> Result<(), FontLoadError> {
        SERVICE.with(|s| {
            let mut s = s.borrow_mut();
            s.shaper.add_fallback_font(data, index)?;
            s.revision = s.revision.wrapping_add(1);
            s.clear();
            Ok(())
        })
    }
    /// Missing glyphs remain observable without logging user text or passwords.
    pub fn missing_glyphs(&self) -> usize {
        self.glyphs.iter().filter(|g| g.glyph_id == 0).count()
    }
    /// Uses the same primary face and algorithm as TextRenderer, in logical dp.
    /// At most 512 shaped runs plus 256 wrap results by default (each taking
    /// at most a quarter of the budget). Both caches share the same 8 MiB
    /// default payload budget; their count limits are separate
    /// (`set_cache_entry_limits`).
    pub fn shape(text: &str, size_dp: u32) -> Arc<Self> {
        Self::shape_weighted(text, size_dp, 0)
    }
    /// Width of one line of `text` in a type style, in dp, measured
    /// with the same shaper and fonts that paint it (cached). For a size
    /// alone use [`measure_size`](Self::measure_size). Example:
    /// `TextLayout::measure("00:01:23", &metrics.type_style(TypeRole::LabelLarge))`.
    pub fn measure(text: &str, style: &md3_design::TypeStyle) -> f32 {
        Self::shape_styled(text, style).width
    }
    /// Width of one line of `text` at `size_dp` in the theme weight.
    pub fn measure_size(text: &str, size_dp: u32) -> f32 {
        Self::shape(text, size_dp).width
    }
    /// Text shaped in a resolved Material 3 type style.
    pub fn shape_styled(text: &str, style: &md3_design::TypeStyle) -> Arc<Self> {
        Self::shape_weighted(text, style.size, style.weight)
    }
    /// Text shaped with a type style weight; `0` is the theme weight.
    /// The weight is part of the cache key.
    pub fn shape_weighted(text: &str, size_dp: u32, weight: u16) -> Arc<Self> {
        Self::shape_face(text, size_dp, weight, false)
    }
    /// Text shaped with a weight and, when `italic`, the italic instance of
    /// each face (an italic face or axis, else a synthetic oblique, see
    /// `ShapedFont::is_synthetic_oblique`). Italic is part of the cache key.
    pub fn shape_face(text: &str, size_dp: u32, weight: u16, italic: bool) -> Arc<Self> {
        Self::shape_with(text, size_dp, weight, &FontOptions::italic(italic))
    }
    /// Text shaped with a weight and `options`: italic, OpenType
    /// features (CSS `font-feature-settings`) and variation axes (CSS
    /// `font-variation-settings`), see [`GlyphAtlas::shape_text_with`]. The
    /// options are part of the cache key, so runs that differ only in them
    /// never share an entry.
    pub fn shape_with(text: &str, size_dp: u32, weight: u16, options: &FontOptions) -> Arc<Self> {
        let weight = md3_design::FontSettings::style_weight_key(weight);
        SERVICE.with(|service| {
            let mut s = service.borrow_mut();
            s.sync_embedded_fonts();
            s.clock = s.clock.wrapping_add(1);
            let clock = s.clock;
            let frame = s.frame;
            let key = (size_dp, weight, *options, s.settings);
            if let Some(entry) = s.cache.get_mut(&key).and_then(|runs| runs.get_mut(text)) {
                entry.used = clock;
                entry.frame = frame;
                let layout = entry.layout.clone();
                s.stats.hits = s.stats.hits.saturating_add(1);
                return layout;
            }
            s.stats.misses = s.stats.misses.saturating_add(1);
            let glyphs = s.shaper.shape_text_with(text, size_dp, weight, options);
            if glyphs.is_empty() && !text.is_empty() && !s.shaper.has_primary_font() {
                s.stats.shaped_without_font = s.stats.shaped_without_font.saturating_add(1);
            }
            let boundaries = grapheme_boundaries(text);
            let metrics = grapheme_metrics(&boundaries, &glyphs, |_, _, _| {});
            let layout = Arc::new(Self {
                width: glyphs.iter().map(|g| g.advance).sum(),
                carets: std::sync::OnceLock::new(),
                metrics,
                glyphs,
                boundaries,
                min_content: LazyWidth::new(),
            });
            let bytes = layout.estimated_bytes().saturating_add(text.len());
            if bytes <= s.stats.budget_bytes / MAX_ENTRY_BUDGET_DIVISOR && s.stats.max_entries > 0 {
                if s.stats.entries >= s.stats.max_entries {
                    let max = s.stats.max_entries;
                    let excess = s.stats.entries + 1 - max;
                    s.evict_oldest_shapes(excess + max / EVICT_BATCH_DIVISOR, PROTECTED_FRAMES);
                }
                s.evict_for_bytes(bytes);
                while s.stats.retained_bytes.saturating_add(bytes) > s.stats.budget_bytes {
                    if !s.evict_oldest() {
                        break;
                    }
                }
                s.cache.entry(key).or_default().insert(
                    text.to_owned(),
                    CacheEntry {
                        layout: layout.clone(),
                        bytes,
                        used: clock,
                        frame,
                    },
                );
                s.stats.entries += 1;
                s.stats.retained_bytes = s.stats.retained_bytes.saturating_add(bytes);
                s.stats.peak_retained_bytes =
                    s.stats.peak_retained_bytes.max(s.stats.retained_bytes);
            }
            layout
        })
    }
    /// The min-content width of `paragraph`, the text this layout was
    /// shaped from (one paragraph, no mandatory break inside), by the
    /// opportunities of the plain line breaker (`linebreak::widest_unit`).
    /// One pass over the graphemes the first time; the answer then stays with
    /// the shaped entry, so every later measure of the same paragraph, in any
    /// widget, is the cache lookup alone.
    fn min_content(&self, paragraph: &str) -> f32 {
        self.min_content.get_or_init(|| {
            super::linebreak::widest_unit(
                paragraph,
                &self.boundaries,
                |index| self.metrics.get(index).map_or(0.0, |m| m.width),
                None,
            )
        })
    }
    /// The advance of grapheme `index` in the styled wrap: a soft hyphen
    /// (U+00AD) measures zero there, whatever glyph the font has for it.
    fn styled_advance(&self, paragraph: &str, index: usize) -> f32 {
        let soft = match (self.boundaries.get(index), self.boundaries.get(index + 1)) {
            (Some(start), Some(end)) => paragraph.get(*start..*end) == Some("\u{ad}"),
            _ => false,
        };
        if soft {
            0.0
        } else {
            self.metrics.get(index).map_or(0.0, |m| m.width)
        }
    }
    fn carets(&self) -> &Carets {
        self.carets.get_or_init(|| {
            Box::new(Carets {
                stops: caret_stops(&self.boundaries, &self.glyphs),
                positions: caret_positions(&self.boundaries, &self.glyphs),
            })
        })
    }
    /// Grapheme stop in visual coordinates; RTL ligatures reverse their fractions.
    pub fn caret_x(&self, _text: &str, grapheme: usize) -> f32 {
        self.carets()
            .stops
            .get(grapheme.min(self.carets().stops.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0.0)
    }
    /// Two visual positions may belong to one logical boundary in bidi text.
    pub fn caret(&self, index: usize, affinity: CaretAffinity) -> TextCaret {
        self.carets()
            .positions
            .iter()
            .find(|p| p.index == index && p.affinity == affinity)
            .copied()
            .or_else(|| {
                self.carets()
                    .positions
                    .iter()
                    .find(|p| p.index == index)
                    .copied()
            })
            .unwrap_or(TextCaret {
                index: index.min(self.carets().stops.len().saturating_sub(1)),
                affinity,
                x: self.caret_x("", index),
            })
    }
    /// Returns the caret closest to the horizontal position `x`.
    pub fn hit_test_caret(&self, x: f32) -> TextCaret {
        self.carets()
            .positions
            .iter()
            .min_by(|a, b| {
                (a.x - x).abs().total_cmp(&(b.x - x).abs()).then_with(|| {
                    (a.affinity == CaretAffinity::Trailing)
                        .cmp(&(b.affinity == CaretAffinity::Trailing))
                })
            })
            .copied()
            .unwrap_or(TextCaret {
                index: 0,
                affinity: CaretAffinity::Leading,
                x: 0.0,
            })
    }
    /// Returns the caret that follows or precedes `caret` in visual order.
    pub fn visual_caret_neighbor(&self, caret: TextCaret, right: bool) -> TextCaret {
        let current = self.caret(caret.index, caret.affinity);
        self.carets()
            .positions
            .iter()
            .filter(|p| {
                if right {
                    p.x > current.x + 1e-4
                } else {
                    p.x < current.x - 1e-4
                }
            })
            .min_by(|a, b| (a.x - current.x).abs().total_cmp(&(b.x - current.x).abs()))
            .copied()
            .unwrap_or(current)
    }
    /// Returns the metrics of each grapheme in the layout.
    pub fn grapheme_metrics(&self) -> &[GraphemeMetrics] {
        &self.metrics
    }
    /// Returns the grapheme index closest to the horizontal position `x`.
    pub fn hit_test_x(&self, x: f32) -> usize {
        self.carets()
            .stops
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (**a - x).abs().total_cmp(&(**b - x).abs()))
            .map_or(0, |(index, _)| index)
    }
    /// Visual arrow navigation. Logical selection remains in grapheme indices.
    pub fn visual_neighbor(&self, index: usize, right: bool) -> usize {
        let current = self.caret_x("", index);
        self.carets()
            .stops
            .iter()
            .enumerate()
            .filter(|(_, x)| {
                if right {
                    **x > current + 1e-4
                } else {
                    **x < current - 1e-4
                }
            })
            .min_by(|(_, a), (_, b)| (**a - current).abs().total_cmp(&(**b - current).abs()))
            .map_or(index, |(i, _)| i)
    }
    /// Byte offset of every grapheme boundary of the shaped text, ending with its length.
    pub fn grapheme_boundaries(&self) -> &[usize] {
        &self.boundaries
    }
    /// Disjoint visual segments, including a logical selection across bidi runs.
    /// Grapheme boundaries come from the shaped text itself (computed once at
    /// shaping); `_text` is kept for API compatibility and ignored.
    pub fn selection_spans(
        &self,
        _text: &str,
        selection: std::ops::Range<usize>,
    ) -> Vec<(f32, f32)> {
        let boundaries = &self.boundaries;
        let (mut output, mut x, mut i) = (Vec::<(f32, f32)>::new(), 0.0, 0);
        while i < self.glyphs.len() {
            let glyph = &self.glyphs[i];
            let mut end = i + 1;
            while end < self.glyphs.len()
                && self.glyphs[end].cluster == glyph.cluster
                && self.glyphs[end].cluster_end == glyph.cluster_end
            {
                end += 1;
            }
            let width: f32 = self.glyphs[i..end].iter().map(|g| g.advance).sum();
            let first = boundaries.partition_point(|b| *b < glyph.cluster as usize);
            let last = boundaries.partition_point(|b| *b < glyph.cluster_end as usize);
            let left = first.max(selection.start);
            let right = last.min(selection.end);
            if left < right && last > first {
                let a = (left - first) as f32 / (last - first) as f32;
                let b = (right - first) as f32 / (last - first) as f32;
                output.push((
                    x + width * if glyph.rtl { 1.0 - b } else { a },
                    width * (b - a),
                ));
            }
            x += width;
            i = end;
        }
        output.sort_by(|a, b| a.0.total_cmp(&b.0));
        output
    }
}

fn grapheme_boundaries(text: &str) -> Vec<usize> {
    // Printable ASCII: every byte is a grapheme.
    if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
        return (0..=text.len()).collect();
    }
    unicode_segmentation::UnicodeSegmentation::grapheme_indices(text, true)
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect()
}

/// Caret positions in visual order, one before and one after each grapheme.
fn caret_positions(boundaries: &[usize], glyphs: &[ShapedGlyph]) -> Vec<TextCaret> {
    let mut positions = Vec::with_capacity(boundaries.len() * 2);
    grapheme_metrics(boundaries, glyphs, |index, start, finish| {
        positions.push(TextCaret {
            index,
            affinity: CaretAffinity::Leading,
            x: start,
        });
        positions.push(TextCaret {
            index: index + 1,
            affinity: CaretAffinity::Trailing,
            x: finish,
        });
    });
    if positions.is_empty() {
        positions.push(TextCaret {
            index: 0,
            affinity: CaretAffinity::Leading,
            x: 0.0,
        });
    }
    positions
}

/// The place of each grapheme. `each` gets them in visual order: its index
/// and where it starts and ends in reading direction.
fn grapheme_metrics(
    boundaries: &[usize],
    glyphs: &[ShapedGlyph],
    mut each: impl FnMut(usize, f32, f32),
) -> Vec<GraphemeMetrics> {
    let mut metrics = vec![GraphemeMetrics::default(); boundaries.len().saturating_sub(1)];
    let (mut x, mut i) = (0.0, 0);
    while i < glyphs.len() {
        let glyph = &glyphs[i];
        let mut end = i + 1;
        while end < glyphs.len()
            && glyphs[end].cluster == glyph.cluster
            && glyphs[end].cluster_end == glyph.cluster_end
        {
            end += 1;
        }
        let width: f32 = glyphs[i..end].iter().map(|g| g.advance).sum();
        let first = boundaries
            .partition_point(|b| *b < glyph.cluster as usize)
            .min(metrics.len());
        let last = boundaries
            .partition_point(|b| *b < glyph.cluster_end as usize)
            .min(metrics.len());
        let count = last.saturating_sub(first).max(1);
        for (j, metric) in metrics.iter_mut().enumerate().take(last).skip(first) {
            let before = (j - first) as f32 / count as f32;
            let after = (j + 1 - first) as f32 / count as f32;
            let start = x + width * if glyph.rtl { 1.0 - before } else { before };
            let finish = x + width * if glyph.rtl { 1.0 - after } else { after };
            each(j, start, finish);
            // The width comes from the cluster's own advance, not from
            // the difference of two absolute positions: far along a long
            // paragraph those lose precision (the sum of a line's widths
            // drifted by about a pixel), and the wrap of a line depended on
            // where the line sat in the paragraph.
            *metric = GraphemeMetrics {
                x: start.min(finish),
                width: (width * (after - before)).abs(),
                rtl: glyph.rtl,
            };
        }
        x += width;
        i = end;
    }
    metrics
}

fn caret_stops(boundaries: &[usize], glyphs: &[ShapedGlyph]) -> Vec<f32> {
    let mut stops = vec![0.0; boundaries.len()];
    let (mut x, mut i) = (0.0, 0);
    while i < glyphs.len() {
        let glyph = &glyphs[i];
        let mut end = i + 1;
        while end < glyphs.len()
            && glyphs[end].cluster == glyph.cluster
            && glyphs[end].cluster_end == glyph.cluster_end
        {
            end += 1;
        }
        let width: f32 = glyphs[i..end].iter().map(|g| g.advance).sum();
        let first = boundaries.partition_point(|b| *b < glyph.cluster as usize);
        let last = boundaries
            .partition_point(|b| *b < glyph.cluster_end as usize)
            .min(stops.len() - 1);
        for (index, stop) in stops.iter_mut().enumerate().take(last + 1).skip(first) {
            let fraction = (index - first) as f32 / (last - first).max(1) as f32;
            *stop = x + width * if glyph.rtl { 1.0 - fraction } else { fraction };
        }
        x += width;
        i = end;
    }
    stops
}
/// Word wrapping as owned strings. Allocates one `String` per line on
/// every call; prefer [`wrap_line_ranges`] or [`wrap_line_count`] on hot paths.
/// See [`wrap_line_ranges`] for the line breaking rules.
pub fn wrap_lines(text: &str, size_dp: u32, width: f32) -> Vec<String> {
    wrap_line_ranges(text, size_dp, width)
        .iter()
        .map(|range| text[range.clone()].to_owned())
        .collect()
}

/// Number of wrapped lines without materializing them (cache hit: no allocation).
pub fn wrap_line_count(text: &str, size_dp: u32, width: f32) -> usize {
    wrap_line_ranges(text, size_dp, width).len()
}

/// The number of lines of [`wrap_line_ranges_weighted`]. A text that fits in
/// one, most of an interface, is answered from its shaping, with no entry in
/// the wrap cache: a layout measures many texts that are never painted.
pub(crate) fn measured_line_count(text: &str, size_dp: u32, weight: u16, width: f32) -> usize {
    let mut paragraphs = super::linebreak::paragraphs(text);
    if let (Some(only), None) = (paragraphs.next(), paragraphs.next()) {
        let only = text.get(only).unwrap_or_default();
        if TextLayout::shape_weighted(only, size_dp, weight).width <= width.max(1.0) {
            return 1;
        }
    }
    wrap_line_ranges_weighted(text, size_dp, weight, width).len()
}

/// Wrapped lines as byte ranges of `text`, shared from the cache.
///
/// Breaks at word boundaries (spaces hang at the end of the line and do not
/// count toward its width; hyphens, ZWSP, CJK ideographs and emoji also offer
/// opportunities; NBSP glues), at `\n`, `\r\n` and `\r`, and splits at grapheme
/// boundaries only a single word wider than `width`. Each paragraph is shaped
/// once: the cost is linear in its length. `\r` is excluded from lines.
pub fn wrap_line_ranges(text: &str, size_dp: u32, width: f32) -> Arc<[Range<usize>]> {
    wrap_line_ranges_weighted(text, size_dp, 0, width)
}
/// Distance from the vertical center of a text line down to its baseline for
/// a font of `size` dp: the widgets' usual approximation of 0.35 em. The
/// layout engine aligns text by it (`AlignItems::Baseline`), and the widgets
/// draw text with it, so both agree.
pub fn baseline_offset(size: u32) -> f32 {
    size as f32 * 0.35
}

/// [`wrap_line_ranges`] for a type style weight; `0` is the theme weight.
pub fn wrap_line_ranges_weighted(
    text: &str,
    size_dp: u32,
    weight: u16,
    width: f32,
) -> Arc<[Range<usize>]> {
    let weight = md3_design::FontSettings::style_weight_key(weight);
    let width = if width.is_finite() {
        width.max(1.0)
    } else {
        f32::MAX
    };
    let cached = wrap_cache_get(text, size_dp, weight, width, None);
    if let Some(WrapLines::Plain(lines)) = cached {
        return lines;
    }
    // Do not hold a RefCell borrow across shaping.
    let lines: Arc<[Range<usize>]> = wrap_ranges_uncached(text, size_dp, weight, width).into();
    let bytes = std::mem::size_of::<WrapEntry>()
        .saturating_add(text.len())
        .saturating_add(lines.len() * std::mem::size_of::<Range<usize>>());
    wrap_cache_put(
        text,
        (size_dp, weight, width, None),
        WrapLines::Plain(lines.clone()),
        bytes,
    );
    lines
}
/// Looks `text` up in the wrap cache (counting the hit or miss).
fn wrap_cache_get(
    text: &str,
    size_dp: u32,
    weight: u16,
    width: f32,
    options: Option<WrapOptions>,
) -> Option<WrapLines> {
    SERVICE.with(|service| {
        let mut s = service.borrow_mut();
        let key = (size_dp, weight, width.to_bits(), s.settings, options);
        s.clock = s.clock.wrapping_add(1);
        let clock = s.clock;
        let frame = s.frame;
        let result = s
            .wraps
            .get_mut(&key)
            .and_then(|runs| runs.get_mut(text))
            .map(|entry| {
                entry.used = clock;
                entry.frame = frame;
                entry.lines.clone()
            });
        if result.is_some() {
            s.stats.wrap_hits = s.stats.wrap_hits.saturating_add(1);
        } else {
            s.stats.wrap_misses = s.stats.wrap_misses.saturating_add(1);
        }
        result
    })
}
/// Stores a wrap result (key: size, weight, width, options) under the
/// count and byte limits.
fn wrap_cache_put(
    text: &str,
    (size_dp, weight, width, options): (u32, u16, f32, Option<WrapOptions>),
    lines: WrapLines,
    bytes: usize,
) {
    SERVICE.with(|service| {
        let mut s = service.borrow_mut();
        if bytes > s.stats.budget_bytes / MAX_ENTRY_BUDGET_DIVISOR || s.stats.max_wrap_entries == 0
        {
            return;
        }
        if s.stats.wrap_entries >= s.stats.max_wrap_entries {
            let max = s.stats.max_wrap_entries;
            let excess = s.stats.wrap_entries + 1 - max;
            s.evict_oldest_wraps(excess + max / EVICT_BATCH_DIVISOR, PROTECTED_FRAMES);
        }
        s.evict_for_bytes(bytes);
        while s.stats.retained_bytes.saturating_add(bytes) > s.stats.budget_bytes {
            if !s.evict_oldest() {
                break;
            }
        }
        s.clock = s.clock.wrapping_add(1);
        let used = s.clock;
        let frame = s.frame;
        let key = (size_dp, weight, width.to_bits(), s.settings, options);
        s.wraps.entry(key).or_default().insert(
            text.to_owned(),
            WrapEntry {
                lines,
                bytes,
                used,
                frame,
            },
        );
        s.stats.wrap_entries += 1;
        s.stats.retained_bytes = s.stats.retained_bytes.saturating_add(bytes);
        s.stats.peak_retained_bytes = s.stats.peak_retained_bytes.max(s.stats.retained_bytes);
    });
}
fn wrap_ranges_uncached(text: &str, size_dp: u32, weight: u16, width: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    for paragraph in super::linebreak::paragraphs(text) {
        let slice = &text[paragraph.clone()];
        // One shape per paragraph; it is also the cached run used for painting
        // when the whole paragraph fits.
        let layout = TextLayout::shape_weighted(slice, size_dp, weight);
        if slice.is_empty() || layout.width <= width {
            lines.push(paragraph);
            continue;
        }
        let widths: Vec<f32> = layout.metrics.iter().map(|m| m.width).collect();
        super::linebreak::break_at_boundaries(
            slice,
            &layout.boundaries,
            &widths,
            width,
            &mut lines,
            paragraph.start,
        );
    }
    lines
}

/// Does cutting `text` at byte `at` leave the shaping unchanged?
/// Shaping a few characters on each side of `at` together, and each side
/// alone, gives the same graphemes with the same widths (no ligature,
/// kerning or joining across the cut). The line breaker reads only those
/// widths, so wrapping text shaped in pieces split at such cuts gives the
/// lines of the text shaped whole. `false` off a char boundary.
pub fn is_clean_cut(text: &str, at: usize, size_dp: u32, weight: u16) -> bool {
    cut_sides(text, at, size_dp, weight) == (true, true)
}

/// Does text shaped alone from byte `at` on keep the graphemes and
/// widths it has in the whole `text`? The right side of [`is_clean_cut`]:
/// kerning across the cut goes on the glyph before it, so a window that
/// starts at `at` wraps as the whole text does from there even in a font
/// that kerns every pair (Geist). A ligature or joining across the cut still
/// fails. `false` off a char boundary.
pub fn is_clean_start(text: &str, at: usize, size_dp: u32, weight: u16) -> bool {
    cut_sides(text, at, size_dp, weight).1
}

/// Whether the left and the right side of a cut at `at` keep their graphemes
/// and widths when shaped alone (see [`is_clean_cut`]).
fn cut_sides(text: &str, at: usize, size_dp: u32, weight: u16) -> (bool, bool) {
    const CHARS: usize = 8;
    let (Some(before), Some(after)) = (text.get(..at), text.get(at..)) else {
        return (false, false);
    };
    if before.is_empty() || after.is_empty() {
        return (true, true);
    }
    let a = before
        .char_indices()
        .rev()
        .nth(CHARS - 1)
        .map_or(0, |(i, _)| i);
    let b = after
        .char_indices()
        .nth(CHARS)
        .map_or(text.len(), |(i, _)| at + i);
    let shape = |r: Range<usize>| {
        text.get(r)
            .map(|t| TextLayout::shape_weighted(t, size_dp, weight))
    };
    let (Some(joint), Some(left), Some(right)) = (shape(a..b), shape(a..at), shape(at..b)) else {
        return (false, false);
    };
    let widths =
        |l: &TextLayout| -> Vec<u32> { l.metrics.iter().map(|g| g.width.to_bits()).collect() };
    let (jw, lw, rw) = (widths(&joint), widths(&left), widths(&right));
    let k = lw.len();
    let jb = joint.grapheme_boundaries();
    // Both sides need a grapheme boundary of the joint text at the cut.
    let split = jb.get(k) == Some(&(at - a));
    let left_ok =
        split && jb.get(..=k) == Some(left.grapheme_boundaries()) && jw.get(..k) == Some(&lw[..]);
    let right_ok = split
        && jb.get(k..).is_some_and(|tail| {
            tail.iter()
                .map(|x| x - (at - a))
                .eq(right.grapheme_boundaries().iter().copied())
        })
        && jw.get(k..) == Some(&rw[..]);
    (left_ok, right_ok)
}

/// Bytes per piece of [`wrap_line_ranges_in_pieces`].
const WRAP_PIECE: usize = 4096;
/// Char boundaries tried for a clean cut at each piece end.
const WRAP_PIECE_TRIES: usize = 8;
/// Bytes of the next piece shaped with each piece (at least the eight
/// chars [`is_clean_cut`] reads), so its last glyphs get their kerning and
/// joining with what follows, as in the whole paragraph.
const WRAP_PIECE_CONTEXT: usize = 32;

/// [`wrap_line_ranges_weighted`] for long text, with the same lines,
/// shaping each paragraph in pieces of about 4 KB (`WRAP_PIECE`) split at
/// clean starts ([`is_clean_start`]) instead of whole. Each piece is
/// shaped with the first 32 bytes of the next one and keeps
/// only its own widths, so a cut need not be clean on its left side: Geist,
/// the default font, kerns almost every pair of letters, no cut inside a word
/// was clean on both sides and a giant word was shaped whole (153 ms for a
/// Delete in a 1 MB word, against 15 ms in Roboto). The pieces go through the
/// shaping cache, so text that repeats (a long run of one pattern, whose
/// line breaks all move after an edit) is shaped once per distinct piece
/// instead of once per byte. A paragraph without clean cuts (letters joined
/// end to end), or short enough to fit near one line, is shaped whole as in
/// [`wrap_line_ranges_weighted`]. Not cached (the pieces are).
pub fn wrap_line_ranges_in_pieces(
    text: &str,
    size_dp: u32,
    weight: u16,
    width: f32,
) -> Vec<Range<usize>> {
    let weight = md3_design::FontSettings::style_weight_key(weight);
    let width = if width.is_finite() {
        width.max(1.0)
    } else {
        f32::MAX
    };
    let mut lines = Vec::new();
    for paragraph in super::linebreak::paragraphs(text) {
        let Some(slice) = text.get(paragraph.clone()) else {
            continue;
        };
        let pieces = clean_pieces(slice, size_dp, weight);
        if pieces.len() < 2 {
            lines.extend(
                wrap_ranges_uncached(slice, size_dp, weight, width)
                    .into_iter()
                    .map(|r| r.start + paragraph.start..r.end + paragraph.start),
            );
            continue;
        }
        let mut boundaries = vec![0];
        let mut widths = Vec::with_capacity(slice.len());
        let mut whole = false;
        for piece in pieces.windows(2) {
            let [from, to] = piece else { continue };
            let mut end = (to + WRAP_PIECE_CONTEXT).min(slice.len());
            while !slice.is_char_boundary(end) {
                end += 1;
            }
            let Some(part) = slice.get(*from..end) else {
                continue;
            };
            // Only the widths, from their own cache.
            let shaped = piece_widths(part, size_dp, weight);
            // The graphemes up to the cut, which the shaping with the
            // context must also end at (else shape the paragraph whole).
            let Some(k) = shaped.boundaries.iter().position(|&b| b == to - from) else {
                whole = true;
                break;
            };
            let own = shaped.boundaries.get(1..=k).unwrap_or_default();
            boundaries.extend(own.iter().map(|b| b + from));
            widths.extend_from_slice(shaped.widths.get(..k).unwrap_or_default());
        }
        if whole {
            lines.extend(
                wrap_ranges_uncached(slice, size_dp, weight, width)
                    .into_iter()
                    .map(|r| r.start + paragraph.start..r.end + paragraph.start),
            );
            continue;
        }
        // Whole, the paragraph fits on one line when its glyph advances add
        // up to at most `width`; added in pieces the sum may differ in its
        // last bits, so near the width shape it whole to decide the same.
        let sum: f32 = widths.iter().sum();
        if sum <= width * 1.001 + 1.0 {
            lines.extend(
                wrap_ranges_uncached(slice, size_dp, weight, width)
                    .into_iter()
                    .map(|r| r.start + paragraph.start..r.end + paragraph.start),
            );
            continue;
        }
        super::linebreak::break_at_boundaries(
            slice,
            &boundaries,
            &widths,
            width,
            &mut lines,
            paragraph.start,
        );
    }
    lines
}

/// A content-defined cut candidate is a char boundary where the
/// gear hash of the bytes before it has these low bits clear: about one
/// position in 2,048.
const CUT_MASK: u64 = (1 << 11) - 1;
/// Content-defined candidates tried per piece (each costs the three
/// tiny shapes of [`is_clean_start`]) before the cut by position.
const CUT_CANDIDATES: usize = 32;

/// One pseudo-random word per byte value (splitmix64), for the
/// gear hash of [`clean_pieces`].
const fn gear_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut state: u64 = 0x7071_7273_7475_7677;
    let mut i = 0;
    while i < 256 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        table[i] = z ^ (z >> 31);
        i += 1;
    }
    table
}
static GEAR: [u64; 256] = gear_table();

/// Piece ends of `slice` for [`wrap_line_ranges_in_pieces`]: `0`,
/// clean starts about [`WRAP_PIECE`] bytes apart, and `slice.len()`.
///
/// The cuts are chosen by content first: the first clean cut
/// among the positions where a hash of the few bytes before them hits
/// [`CUT_MASK`], from half a piece on. An edit then leaves the pieces after
/// it the same strings even when the window being wrapped starts somewhere
/// else, so they come from the shaping cache. (The cuts used to be counted
/// from the window start: an edit in a word of letters joined end to end,
/// whose lines never meet the old ones again, reshaped the whole rest of
/// the paragraph, about 140 ms in 1 MB.) Text where no candidate is clean
/// falls back to the cut by position, as before.
fn clean_pieces(slice: &str, size_dp: u32, weight: u16) -> Vec<usize> {
    let bytes = slice.as_bytes();
    let mut ends = vec![0];
    let mut at = 0;
    while slice.len() - at > 2 * WRAP_PIECE {
        let lo = at + WRAP_PIECE / 2;
        let hi = (at + 2 * WRAP_PIECE).min(slice.len());
        let mut hash = 0u64;
        let mut candidates = 0;
        let mut by_content = None;
        // The hash of a position reads only the bytes just before it
        // (the low bits of a gear hash forget older bytes).
        for (i, byte) in bytes.iter().enumerate().take(hi).skip(lo - 16) {
            hash = (hash << 1).wrapping_add(GEAR.get(usize::from(*byte)).copied().unwrap_or(0));
            let cut = i + 1;
            if cut < lo || hash & CUT_MASK != 0 || !slice.is_char_boundary(cut) {
                continue;
            }
            if is_clean_start(slice, cut, size_dp, weight) {
                by_content = Some(cut);
                break;
            }
            candidates += 1;
            if candidates >= CUT_CANDIDATES {
                break;
            }
        }
        if let Some(cut) = by_content {
            ends.push(cut);
            at = cut;
            continue;
        }
        let mut cut = at + WRAP_PIECE;
        while !slice.is_char_boundary(cut) {
            cut += 1;
        }
        let found = slice
            .get(cut..)
            .into_iter()
            .flat_map(|rest| rest.char_indices().map(move |(i, _)| cut + i))
            .take(WRAP_PIECE_TRIES)
            .find(|&c| is_clean_start(slice, c, size_dp, weight));
        at = cut;
        if let Some(c) = found {
            ends.push(c);
            at = c;
        }
    }
    ends.push(slice.len());
    ends
}

/// Fit a single line without splitting an extended grapheme. Empty when even the ellipsis cannot fit.
pub fn ellipsize(text: &str, font_size: u32, width: f32) -> String {
    ellipsize_weighted(text, font_size, 0, width)
}
/// [`ellipsize`] for a type style weight; `0` is the theme weight.
pub fn ellipsize_weighted(text: &str, font_size: u32, weight: u16, width: f32) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if width <= 0.0 || !width.is_finite() {
        return String::new();
    }
    if TextLayout::shape_weighted(text, font_size, weight).width <= width {
        return text.to_owned();
    }
    if TextLayout::shape_weighted("…", font_size, weight).width > width {
        return String::new();
    }
    let ends: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let (mut lo, mut hi) = (0, ends.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = format!("{}…", &text[..ends[mid]]);
        if TextLayout::shape_weighted(&candidate, font_size, weight).width <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}…", &text[..ends[lo]])
}

/// [`wrap_lines`] for a type style weight; `0` is the theme weight.
pub fn wrap_lines_weighted(text: &str, size_dp: u32, weight: u16, width: f32) -> Vec<String> {
    wrap_line_ranges_weighted(text, size_dp, weight, width)
        .iter()
        .map(|range| text[range.clone()].to_owned())
        .collect()
}

/// Options of [`wrap_lines_with`]: the font slant, OpenType features and
/// variation axes, and the CSS `hyphens` and `text-wrap: balance` behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WrapOptions {
    /// Measure with the italic face (see [`TextLayout::shape_face`]).
    pub italic: bool,
    /// OpenType features the lines are measured with.
    pub features: FontFeatures,
    /// Variation axes the lines are measured with.
    pub variations: FontVariations,
    /// Where words may break with a hyphen.
    pub hyphens: super::hyphenation::Hyphens,
    /// CSS `text-wrap: balance`: paragraphs of up to [`BALANCE_MAX_LINES`]
    /// lines keep their line count but take the narrowest width that does,
    /// so the lines come out of similar length (titles, headings).
    pub balance: bool,
}

impl WrapOptions {
    /// The shaping options of the lines: italic, features and variations.
    pub fn font(&self) -> FontOptions {
        FontOptions {
            italic: self.italic,
            features: self.features,
            variations: self.variations,
        }
    }
}

/// Longest paragraph, in lines, that [`WrapOptions::balance`] balances;
/// longer ones keep the greedy breaks (as browsers limit balancing).
pub const BALANCE_MAX_LINES: usize = 6;

/// One line of [`wrap_lines_with`]: its byte range and whether it ends at a
/// hyphenation break (soft hyphen or automatic), which then shows a hyphen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrappedLine {
    /// Byte range of the line in the wrapped text (hanging spaces included,
    /// `\r`/`\n` excluded).
    pub range: Range<usize>,
    /// The line breaks inside a word: draw a hyphen after it.
    pub hyphen: bool,
}

/// The hyphen drawn at the end of a line broken inside a word.
pub const HYPHEN: &str = "-";

/// Word separators that justification and word spacing widen (CSS: U+0020
/// and U+00A0).
pub fn is_word_separator(ch: char) -> bool {
    matches!(ch, ' ' | '\u{a0}')
}

/// True when the first strong letter of `text` is right-to-left (UAX #9 rules
/// P2/P3): the paragraph's start is its right edge.
pub fn paragraph_is_rtl(text: &str) -> bool {
    unicode_bidi::get_base_direction(text) == unicode_bidi::Direction::Rtl
}

/// [`wrap_line_ranges_weighted`] with [`WrapOptions`]: italic measurement,
/// hyphenation (the line plus its hyphen fits the width) and balanced lines.
/// Cached like the plain wrap, keyed also by the options. Soft hyphens
/// (U+00AD) measure zero: draw each line without them (see [`display_line`]).
pub fn wrap_lines_with(
    text: &str,
    size_dp: u32,
    weight: u16,
    width: f32,
    options: WrapOptions,
) -> Arc<[WrappedLine]> {
    let weight = md3_design::FontSettings::style_weight_key(weight);
    let width = if width.is_finite() {
        width.max(1.0)
    } else {
        f32::MAX
    };
    if let Some(WrapLines::Styled(lines)) =
        wrap_cache_get(text, size_dp, weight, width, Some(options))
    {
        return lines;
    }
    let lines: Arc<[WrappedLine]> =
        wrap_styled_uncached(text, size_dp, weight, width, options).into();
    let bytes = std::mem::size_of::<WrapEntry>()
        .saturating_add(text.len())
        .saturating_add(lines.len() * std::mem::size_of::<WrappedLine>());
    wrap_cache_put(
        text,
        (size_dp, weight, width, Some(options)),
        WrapLines::Styled(lines.clone()),
        bytes,
    );
    lines
}

/// Text to draw for a wrapped line: without soft hyphens, plus [`HYPHEN`]
/// when it breaks inside a word. Borrowed when nothing changes.
pub fn display_line<'a>(text: &'a str, line: &WrappedLine) -> std::borrow::Cow<'a, str> {
    let piece = text.get(line.range.clone()).unwrap_or_default();
    if !line.hyphen && !piece.contains('\u{ad}') {
        return std::borrow::Cow::Borrowed(piece);
    }
    let mut out: String = piece.chars().filter(|c| *c != '\u{ad}').collect();
    if line.hyphen {
        let kept = out.trim_end().len();
        out.truncate(kept);
        out.push_str(HYPHEN);
    }
    std::borrow::Cow::Owned(out)
}

/// The width of the hyphen a line of [`wrap_lines_with`] shows when it
/// breaks inside a word; zero when `options` allow no such break.
fn hyphen_width(size_dp: u32, weight: u16, options: &WrapOptions) -> f32 {
    if options.hyphens == super::hyphenation::Hyphens::None {
        0.0
    } else {
        TextLayout::shape_with(HYPHEN, size_dp, weight, &options.font()).width
    }
}

fn wrap_styled_uncached(
    text: &str,
    size_dp: u32,
    weight: u16,
    width: f32,
    options: WrapOptions,
) -> Vec<WrappedLine> {
    use super::hyphenation::Hyphens;
    let mut lines = Vec::new();
    let mut points = Vec::new();
    let mut scratch = Vec::new();
    for paragraph in super::linebreak::paragraphs(text) {
        let slice = &text[paragraph.clone()];
        let layout = TextLayout::shape_with(slice, size_dp, weight, &options.font());
        let widths: Vec<f32> = (0..layout.metrics.len())
            .map(|index| layout.styled_advance(slice, index))
            .collect();
        let total: f32 = widths.iter().sum();
        if slice.is_empty() || total <= width {
            lines.push(WrappedLine {
                range: paragraph,
                hyphen: false,
            });
            continue;
        }
        points.clear();
        if let Hyphens::Auto(language) = options.hyphens {
            super::hyphenation::paragraph_points(slice, language, &mut points);
        }
        let rules = super::linebreak::HyphenRules {
            points: &points,
            hyphen_width: hyphen_width(size_dp, weight, &options),
            soft: options.hyphens != Hyphens::None,
        };
        let run = |max: f32, out: &mut Vec<WrappedLine>| {
            super::linebreak::break_hyphenated(
                slice,
                &layout.boundaries,
                &widths,
                max,
                &rules,
                out,
                paragraph.start,
            );
        };
        scratch.clear();
        run(width, &mut scratch);
        let count = scratch.len();
        if options.balance && (2..=BALANCE_MAX_LINES).contains(&count) {
            // Narrowest width that keeps the line count (the greedy count only
            // grows as the width shrinks), to half a dp.
            let (mut lo, mut hi) = ((total / count as f32).max(1.0), width.min(total));
            let mut best = None;
            for _ in 0..24 {
                if hi - lo <= 0.5 {
                    break;
                }
                let mid = (lo + hi) * 0.5;
                let mut trial = Vec::with_capacity(count);
                run(mid, &mut trial);
                if trial.len() <= count {
                    hi = mid;
                    best = Some(trial);
                } else {
                    lo = mid;
                }
            }
            if let Some(best) = best {
                scratch = best;
            }
        }
        lines.append(&mut scratch);
    }
    lines
}

/// Like [`ellipsize_weighted`] but always ends in "…": the longest grapheme
/// prefix of `text` (trailing spaces dropped) that fits `width` with the
/// ellipsis, for the last line of a clamped paragraph. Empty when even the
/// ellipsis does not fit. The ellipsis follows the logical end, so it lands
/// on the left of a right-to-left line.
///
/// `font` is the shaping of the run (italic, features, variations).
pub fn ellipsize_end(
    text: &str,
    font_size: u32,
    weight: u16,
    font: &FontOptions,
    width: f32,
) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    const ELLIPSIS: &str = "\u{2026}";
    if width <= 0.0 || !width.is_finite() {
        return String::new();
    }
    let measure = |s: &str| TextLayout::shape_with(s, font_size, weight, font).width;
    let text = text.trim_end();
    let whole = format!("{text}{ELLIPSIS}");
    if measure(&whole) <= width {
        return whole;
    }
    if measure(ELLIPSIS) > width {
        return String::new();
    }
    let ends: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let (mut lo, mut hi) = (0, ends.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = format!("{}{ELLIPSIS}", text[..ends[mid]].trim_end());
        if measure(&candidate) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}{ELLIPSIS}", text[..ends[lo]].trim_end())
}

#[cfg(test)]
mod sweep_tests {
    use super::*;

    fn fresh() {
        TextLayout::set_cache_entry_limits(4096, 4096);
        TextLayout::clear_cache();
    }

    #[test]
    fn unused_entries_are_swept_after_a_few_painted_frames() {
        fresh();
        for i in 0..1000 {
            TextLayout::shape(&format!("row {i}"), 14);
        }
        TextLayout::end_frame();
        // Enough frames for a sweep to find them old enough wherever the
        // frame count stood: on wasm every test shares the thread's count.
        for _ in 0..SWEEP_FRAMES + SWEEP_EVERY {
            for i in 0..10 {
                TextLayout::shape(&format!("row {i}"), 14);
            }
            TextLayout::end_frame();
        }
        // Short texts stay a little longer, but only within their budget.
        let st = TextLayout::cache_stats();
        assert!(st.entries < 1000, "{st:?}");
        assert!(st.retained_bytes <= SHORT_UNUSED_BUDGET + 10 * SHORT_ENTRY_BYTES);
        for _ in 0..=SHORT_SWEEP_FRAMES + SWEEP_EVERY {
            for i in 0..10 {
                TextLayout::shape(&format!("row {i}"), 14);
            }
            TextLayout::end_frame();
        }
        assert_eq!(TextLayout::cache_stats().entries, 10);
        TextLayout::clear_cache();
    }

    // A label that alternates between two names was shaped again at every
    // change: the name it left was dropped three painted frames later.
    #[test]
    fn a_label_that_comes_back_is_not_shaped_again() {
        fresh();
        let long = "a paragraph long enough to be worth giving back ".repeat(8);
        TextLayout::shape("K12", 14);
        TextLayout::shape(&long, 14);
        for _ in 0..100 {
            TextLayout::shape("• K12", 14);
            TextLayout::end_frame();
        }
        TextLayout::reset_cache_stats();
        TextLayout::shape("K12", 14);
        let st = TextLayout::cache_stats();
        assert_eq!((st.hits, st.misses), (1, 0), "{st:?}");
        // The long one was given back.
        TextLayout::shape(&long, 14);
        assert_eq!(TextLayout::cache_stats().misses, 1);
        TextLayout::clear_cache();
    }

    #[test]
    fn text_used_every_frame_survives_and_hits() {
        fresh();
        TextLayout::shape("caret", 14);
        for _ in 0..20 {
            TextLayout::end_frame();
            TextLayout::shape("caret", 14);
        }
        TextLayout::reset_cache_stats();
        TextLayout::shape("caret", 14);
        let st = TextLayout::cache_stats();
        assert_eq!((st.hits, st.misses, st.entries), (1, 0, 1));
        TextLayout::clear_cache();
    }

    #[test]
    fn full_cache_evicts_least_recently_used_in_a_batch() {
        TextLayout::set_cache_entry_limits(16, 16);
        TextLayout::clear_cache();
        for i in 0..16 {
            TextLayout::shape(&format!("lru {i}"), 14);
        }
        // Texts of the last two painted frames are never evicted by count.
        TextLayout::end_frame();
        TextLayout::end_frame();
        TextLayout::shape("lru 0", 14); // now the most recent
        TextLayout::shape("lru new", 14);
        let st = TextLayout::cache_stats();
        assert!(st.entries <= 16 && st.entries >= 16 - 16 / EVICT_BATCH_DIVISOR);
        TextLayout::reset_cache_stats();
        TextLayout::shape("lru 0", 14);
        TextLayout::shape("lru new", 14);
        TextLayout::shape("lru 1", 14); // oldest: evicted
        let st = TextLayout::cache_stats();
        assert_eq!((st.hits, st.misses), (2, 1));
        TextLayout::set_cache_entry_limits(4, 4);
        assert_eq!(TextLayout::cache_stats().entries, 4);
        TextLayout::clear_cache();
    }

    // A frame that paints more texts than the count limit
    // (800 tab labels against 512) reshaped every one of them on every
    // frame: each miss evicted texts the same frame still needed.
    #[test]
    fn a_frame_larger_than_the_count_limit_is_shaped_once() {
        TextLayout::set_cache_entry_limits(16, 16);
        TextLayout::clear_cache();
        let texts: Vec<String> = (0..40).map(|i| format!("frame set {i}")).collect();
        for t in &texts {
            TextLayout::shape(t, 14);
            wrap_line_count(t, 14, 30.0);
        }
        TextLayout::end_frame();
        TextLayout::reset_cache_stats();
        for t in &texts {
            TextLayout::shape(t, 14);
            wrap_line_count(t, 14, 30.0);
        }
        TextLayout::shape("frame set new", 14);
        let st = TextLayout::cache_stats();
        assert_eq!((st.hits, st.misses), (40, 1), "{st:?}");
        assert_eq!((st.wrap_hits, st.wrap_misses), (40, 0), "{st:?}");
        // Texts left out of two painted frames are evictable again.
        for _ in 0..2 {
            TextLayout::shape("frame set new", 14);
            TextLayout::end_frame();
        }
        TextLayout::shape("frame set newer", 14);
        assert!(TextLayout::cache_stats().entries <= 16);
        TextLayout::set_cache_entry_limits(512, 256);
        TextLayout::clear_cache();
    }

    #[test]
    fn a_budget_past_the_limit_is_a_named_error_and_changes_nothing() {
        fresh();
        let before = TextLayout::cache_stats().budget_bytes;
        let bytes = TextCacheBudgetError::MAX_BYTES + 1;
        let err = TextLayout::set_cache_budget(bytes);
        assert_eq!(err, Err(TextCacheBudgetError { bytes }));
        assert_eq!(
            err.map_err(|e| e.to_string()),
            Err("Text cache budget exceeds 64 MiB".to_string())
        );
        assert_eq!(TextLayout::cache_stats().budget_bytes, before);
        assert!(TextLayout::set_cache_budget(TextCacheBudgetError::MAX_BYTES).is_ok());
        assert!(TextLayout::set_cache_budget(before).is_ok());
    }

    #[test]
    fn byte_budget_keeps_recent_entries_and_stays_within_budget() {
        fresh();
        let budget = 64 * 1024;
        assert!(TextLayout::set_cache_budget(budget).is_ok());
        for i in 0..2000 {
            TextLayout::shape(&format!("budget {i}"), 14);
            TextLayout::shape("budget keep", 14);
            assert!(TextLayout::cache_stats().retained_bytes <= budget);
        }
        TextLayout::reset_cache_stats();
        TextLayout::shape("budget keep", 14);
        TextLayout::shape("budget 1999", 14);
        assert_eq!(TextLayout::cache_stats().hits, 2);
        assert!(TextLayout::set_cache_budget(8 * 1024 * 1024).is_ok());
        TextLayout::clear_cache();
    }

    #[test]
    fn nothing_is_swept_without_painted_frames() {
        fresh();
        for i in 0..50 {
            TextLayout::shape(&format!("idle {i}"), 14);
        }
        let before = TextLayout::cache_stats();
        let after = TextLayout::cache_stats();
        assert_eq!(before, after);
        assert_eq!(after.entries, 50);
        TextLayout::clear_cache();
    }
}

#[cfg(test)]
mod eviction_bench {
    use super::*;

    /// Micro-benchmark (ignored): a long list scrolled past the shaping and
    /// wrap caches, so every lookup misses and evicts. Prints iron-bench
    /// `--samples` lines (`series\tms ms ...`) for `iron-bench compare`.
    #[test]
    #[ignore = "measurement: run with --release -- --ignored --nocapture"]
    fn cache_thrash_samples() {
        let rows: Vec<String> = (0..6000).map(|i| format!("Line {i} of the list")).collect();
        for (name, shapes, wraps) in [("thrash_512", 512, 256), ("thrash_4096", 4096, 4096)] {
            TextLayout::set_cache_entry_limits(shapes, wraps);
            TextLayout::clear_cache();
            let mut samples = Vec::new();
            for _ in 0..8 {
                let t = crate::time::Instant::now();
                for row in &rows {
                    std::hint::black_box(TextLayout::shape(row, 14).width);
                    std::hint::black_box(wrap_line_count(row, 14, 60.0));
                }
                samples.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let line: Vec<String> = samples.iter().map(|s| format!("{s:.3}")).collect();
            println!("{name}\t{}", line.join(" "));
        }
        TextLayout::clear_cache();
    }
}

#[cfg(test)]
mod styled_wrap_tests {
    use super::super::hyphenation::{HyphenationLanguage, Hyphens};
    use super::*;

    fn roboto() {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
    }

    fn shown(text: &str, lines: &[WrappedLine]) -> Vec<String> {
        lines
            .iter()
            .map(|l| display_line(text, l).trim_end().to_owned())
            .collect()
    }

    /// The wrap in pieces gives the lines of the whole wrap, for
    /// giant words (periodic, varied with ligatures and kerned pairs), text
    /// with spaces and line breaks, and a paragraph that just fits; and a
    /// periodic giant word is shaped once per distinct piece.
    #[test]
    fn wrap_in_pieces_matches_the_whole_wrap() {
        roboto();
        wrap_in_pieces_matches_the_whole_wrap_in_this_font();
    }

    /// The same in Geist, the default font, which kerns almost every
    /// pair of letters. No cut inside a word was clean on both sides, so a
    /// giant word was one piece, shaped whole.
    #[test]
    fn wrap_in_pieces_matches_the_whole_wrap_with_kerning() {
        let geist: &[u8] = include_bytes!("../../../md3-fonts/assets/geist/Geist-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(geist), 0).is_ok());
        let weight = md3_design::FontSettings::style_weight_key(400);
        let pieces = clean_pieces(&"ab".repeat(250_000), 16, weight);
        assert!(pieces.len() > 60, "{} pieces", pieces.len());
        wrap_in_pieces_matches_the_whole_wrap_in_this_font();
    }

    fn wrap_in_pieces_matches_the_whole_wrap_in_this_font() {
        let mut seed: u64 = 0x70_02;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        let letters = b"abcdefghijklmnopqrstuvwxyzfflfiAVTo";
        let varied: String = (0..60_000)
            .map(|_| char::from(letters.get(next(letters.len())).copied().unwrap_or(b'a')))
            .collect();
        let words: String = (0..12_000)
            .map(|i| match i % 97 {
                0 => "linha\n",
                n if n % 3 == 0 => "palavra ",
                _ => "fi AV ",
            })
            .collect();
        let periodic = "ab".repeat(30_000);
        let fit = "x".repeat(9_000);
        let fit_width = TextLayout::shape_weighted(&fit, 16, 400).width;
        for (text, width) in [
            (periodic.as_str(), 300.0),
            (varied.as_str(), 517.0),
            (words.as_str(), 400.0),
            ("fi".repeat(20_000).as_str(), 333.0),
            (fit.as_str(), fit_width),
            (fit.as_str(), fit_width - 0.01),
        ] {
            let whole = wrap_line_ranges_weighted(text, 16, 400, width);
            let pieces = wrap_line_ranges_in_pieces(text, 16, 400, width);
            assert_eq!(&whole[..], &pieces[..], "{}", text.get(..12).unwrap_or(""));
        }
        TextLayout::clear_cache();
        TextLayout::reset_cache_stats();
        let long = "ab".repeat(250_000);
        let lines = wrap_line_ranges_in_pieces(&long, 16, 400, 300.0);
        assert!(lines.len() > 1_000);
        let misses = TextLayout::cache_stats().misses;
        assert!(misses < 40, "{misses} shapes for a repeated pattern");
    }

    #[test]
    fn automatic_hyphenation_breaks_inside_words_and_fits_the_hyphen() {
        roboto();
        let text = "A hifenização automática de palavras";
        let width = TextLayout::shape("A hifeniza-", 16).width + 0.5;
        let plain = wrap_lines_with(text, 16, 0, width, WrapOptions::default());
        assert!(plain.iter().all(|l| !l.hyphen));
        let options = WrapOptions {
            hyphens: Hyphens::Auto(HyphenationLanguage::Portuguese),
            ..WrapOptions::default()
        };
        let lines = wrap_lines_with(text, 16, 0, width, options);
        let drawn = shown(text, &lines);
        assert_eq!(drawn.first().map(String::as_str), Some("A hifeniza-"));
        assert!(lines.len() <= plain.len());
        for line in drawn.iter() {
            assert!(TextLayout::shape(line, 16).width <= width + 0.01, "{line}");
        }
        // Cached by the options too: the second call hits.
        TextLayout::reset_cache_stats();
        let again = wrap_lines_with(text, 16, 0, width, options);
        assert_eq!(again, lines);
        assert_eq!(TextLayout::cache_stats().wrap_hits, 1);
    }

    #[test]
    fn soft_hyphens_show_a_hyphen_only_where_the_line_breaks() {
        roboto();
        let text = "super\u{ad}cali\u{ad}fragil";
        let width = TextLayout::shape("supercali-", 16).width + 0.5;
        let lines = wrap_lines_with(text, 16, 0, width, WrapOptions::default());
        assert_eq!(shown(text, &lines), vec!["supercali-", "fragil"]);
        let none = WrapOptions {
            hyphens: Hyphens::None,
            ..WrapOptions::default()
        };
        let lines = wrap_lines_with(text, 16, 0, width, none);
        assert!(lines.iter().all(|l| !l.hyphen), "{lines:?}");
    }

    #[test]
    fn balanced_lines_keep_the_count_and_even_out_the_lengths() {
        roboto();
        let text = "Balanced titles read better on two lines";
        let width = TextLayout::shape("Balanced titles read better on", 16).width + 1.0;
        let greedy = wrap_lines_with(text, 16, 0, width, WrapOptions::default());
        let options = WrapOptions {
            balance: true,
            ..WrapOptions::default()
        };
        let balanced = wrap_lines_with(text, 16, 0, width, options);
        assert_eq!(greedy.len(), 2);
        assert_eq!(balanced.len(), 2);
        let widths = |lines: &[WrappedLine]| -> Vec<f32> {
            shown(text, lines)
                .iter()
                .map(|l| TextLayout::shape(l, 16).width)
                .collect()
        };
        let (g, b) = (widths(&greedy), widths(&balanced));
        let spread = |w: &[f32]| {
            w.iter().copied().fold(0.0, f32::max) - w.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(spread(&b) < spread(&g) * 0.5, "{g:?} vs {b:?}");
    }

    #[test]
    fn ellipsize_end_is_grapheme_safe_and_follows_the_logical_end() {
        roboto();
        let text = "Cafe\u{301} com leite";
        let width = TextLayout::shape("Cafe\u{301} c\u{2026}", 16).width + 0.1;
        assert_eq!(
            ellipsize_end(text, 16, 0, &FontOptions::NONE, width),
            "Cafe\u{301} c\u{2026}"
        );
        let cut = ellipsize_end(
            text,
            16,
            0,
            &FontOptions::NONE,
            TextLayout::shape("Caf\u{2026}", 16).width + 0.1,
        );
        assert_eq!(cut, "Caf\u{2026}", "never splits e + combining acute");
        assert_eq!(
            ellipsize_end("ok", 16, 0, &FontOptions::NONE, 1000.0),
            "ok\u{2026}"
        );
        assert!(paragraph_is_rtl("\u{5e9}\u{5dc}\u{5d5}\u{5dd} abc"));
        assert!(!paragraph_is_rtl("abc \u{5e9}"));
    }

    #[test]
    fn features_and_variations_are_part_of_the_shaping_key() {
        use crate::text::opentype::{FontFeatures, FontVariations};
        let geist: &[u8] = include_bytes!("../../../md3-fonts/assets/geist/Geist-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(geist), 0).is_ok());
        let tabular = FontOptions {
            features: FontFeatures::new().tabular_numbers(),
            ..FontOptions::NONE
        };
        let bold = FontOptions {
            variations: FontVariations::new().weight(800.0),
            ..FontOptions::NONE
        };
        let ids = |l: &TextLayout| l.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>();
        let plain = TextLayout::shape_with("18", 16, 0, &FontOptions::NONE);
        let tab = TextLayout::shape_with("18", 16, 0, &tabular);
        let heavy = TextLayout::shape_with("18", 16, 0, &bold);
        assert_ne!(ids(&plain), ids(&tab), "tnum picks the tabular figures");
        assert!(plain.width != tab.width);
        assert!(heavy.width != plain.width);
        let face = |l: &TextLayout| l.glyphs.first().map(|g| g.font.clone());
        assert!(face(&plain)
            .zip(face(&heavy))
            .is_some_and(|(a, b)| a.coords() != b.coords()));
        // Each one is cached under its own key: asking again hits.
        let misses = TextLayout::cache_stats().misses;
        let again = TextLayout::shape_with("18", 16, 0, &tabular);
        assert!(Arc::ptr_eq(&again, &tab));
        assert!(Arc::ptr_eq(
            &TextLayout::shape_with("18", 16, 0, &FontOptions::NONE),
            &plain
        ));
        assert!(Arc::ptr_eq(
            &TextLayout::shape_with("18", 16, 0, &bold),
            &heavy
        ));
        assert_eq!(TextLayout::cache_stats().misses, misses);
        // Same settings written in another order share the entry.
        let reordered = FontOptions {
            features: FontFeatures::new().off(b"pnum").on(b"tnum"),
            ..FontOptions::NONE
        };
        assert!(Arc::ptr_eq(
            &TextLayout::shape_with("18", 16, 0, &reordered),
            &tab
        ));
        // The wrap measures with them too.
        let options = WrapOptions {
            features: FontFeatures::new().tabular_numbers(),
            ..WrapOptions::default()
        };
        let text = "11 11";
        let proportional = TextLayout::shape("11 11", 16).width;
        let fixed = TextLayout::shape_with(text, 16, 0, &tabular).width;
        assert!(fixed > proportional + 2.0, "{fixed} vs {proportional}");
        let width = (proportional + fixed) * 0.5;
        assert_eq!(
            wrap_lines_with(text, 16, 0, width, WrapOptions::default()).len(),
            1
        );
        assert_eq!(wrap_lines_with(text, 16, 0, width, options).len(), 2);
    }

    #[test]
    fn italic_is_part_of_the_shaping_key_and_uses_an_italic_face() {
        roboto();
        let upright = TextLayout::shape_face("Italic", 16, 0, false);
        let italic = TextLayout::shape_face("Italic", 16, 0, true);
        let face = italic.glyphs.first().map(|g| g.font.clone());
        assert!(face.is_some_and(|f| f.is_synthetic_oblique()
            || f.has_axis(b"ital")
            || f.has_axis(b"slnt")));
        assert!(upright
            .glyphs
            .first()
            .is_some_and(|g| !g.font.is_synthetic_oblique()));
    }
}

/// The width of the longest line of `text`: its max-content width.
/// Lines end where the line breaker ends them (`\n`, `\r\n` and a lone
/// `\r`), so the number is the one the wrap starts from. Each paragraph is
/// shaped once, and that shaping is the run the cache keeps for painting.
pub fn max_content_width(text: &str, size_dp: u32, weight: u16, font: &FontOptions) -> f32 {
    super::linebreak::paragraphs(text)
        .map(|range| {
            let paragraph = text.get(range).unwrap_or_default();
            TextLayout::shape_with(paragraph, size_dp, weight, font).width
        })
        .fold(0.0f32, f32::max)
}

/// The width of the widest unit of `text` the plain line
/// breaker ([`wrap_line_ranges_weighted`]) keeps whole: its min-content
/// width. A unit runs between two break opportunities
/// (`linebreak::can_break_between`): a no-break space or a word joiner
/// glues, a hyphen before a letter or a soft hyphen allows a break, and so
/// does any boundary next to an ideograph. Spaces hang at the end of a unit
/// and do not count; a space inside one does. It is the narrowest width at
/// which the breaker splits no word.
///
/// The number comes from `linebreak::widest_unit`, which reads the same
/// opportunities as the breaker, over the paragraph already shaped, and it
/// is kept with that shaped entry: the first measure of a paragraph costs
/// one pass over its graphemes, the next ones the cache lookup.
pub fn min_content_width(text: &str, size_dp: u32, weight: u16, font: &FontOptions) -> f32 {
    let mut widest = 0.0f32;
    for range in super::linebreak::paragraphs(text) {
        let paragraph = text.get(range).unwrap_or_default();
        if paragraph.is_empty() {
            continue;
        }
        let layout = TextLayout::shape_with(paragraph, size_dp, weight, font);
        widest = widest.max(layout.min_content(paragraph));
    }
    widest
}

/// [`min_content_width`] under the rules of [`wrap_lines_with`]: the
/// narrowest width at which that wrap, with the same `options`, splits no
/// word. It differs from the plain minimum where the two wraps differ:
///
/// - `hyphens: none`: a soft hyphen (U+00AD) is no break, the word is whole;
/// - `hyphens: manual` and `auto`: a piece that ends at a soft hyphen needs
///   room for the hyphen the line shows;
/// - `hyphens: auto`: the points the patterns find are opportunities too,
///   so a long word is as narrow as its widest piece with its hyphen.
///
/// A paragraph without soft hyphens, outside `hyphens: auto`, has the plain
/// minimum, read from its shaped entry.
pub fn min_content_width_with(text: &str, size_dp: u32, weight: u16, options: WrapOptions) -> f32 {
    use super::hyphenation::Hyphens;
    let font = options.font();
    let mut widest = 0.0f32;
    let mut points = Vec::new();
    for range in super::linebreak::paragraphs(text) {
        let paragraph = text.get(range).unwrap_or_default();
        if paragraph.is_empty() {
            continue;
        }
        let layout = TextLayout::shape_with(paragraph, size_dp, weight, &font);
        let automatic = match options.hyphens {
            Hyphens::Auto(language) => Some(language),
            _ => None,
        };
        if automatic.is_none() && !paragraph.contains('\u{ad}') {
            widest = widest.max(layout.min_content(paragraph));
            continue;
        }
        points.clear();
        if let Some(language) = automatic {
            super::hyphenation::paragraph_points(paragraph, language, &mut points);
        }
        let rules = super::linebreak::HyphenRules {
            points: &points,
            hyphen_width: hyphen_width(size_dp, weight, &options),
            soft: options.hyphens != Hyphens::None,
        };
        widest = widest.max(super::linebreak::widest_unit(
            paragraph,
            &layout.boundaries,
            |index| layout.styled_advance(paragraph, index),
            Some(&rules),
        ));
    }
    widest
}

/// The intrinsic widths of a text come from the line breaker's own
/// rules, so that the narrowest width a text is asked to fit in is the
/// narrowest it can wrap at without splitting what the breaker keeps whole.
#[cfg(test)]
mod intrinsic_tests {
    use super::*;

    fn roboto() {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
    }

    const SIZE: u32 = 16;

    fn width(text: &str) -> f32 {
        TextLayout::shape(text, SIZE).width
    }

    fn min_max(text: &str) -> (f32, f32) {
        let font = FontOptions::default();
        (
            min_content_width(text, SIZE, 0, &font),
            max_content_width(text, SIZE, 0, &font),
        )
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    /// Wrapped at `at`, whether some line starts where the breaker allows no
    /// break: a word split in the middle.
    fn splits_a_word(text: &str, at: f32) -> bool {
        use unicode_segmentation::UnicodeSegmentation;
        let lines = wrap_line_ranges_weighted(text, SIZE, 0, at);
        lines.windows(2).any(|pair| {
            let boundary = pair[1].start;
            // A mandatory break (the paragraph ended) is not a split.
            if text[pair[0].end..boundary].contains(['\n', '\r']) {
                return false;
            }
            let before = text[..boundary].graphemes(true).next_back().unwrap_or("");
            let after = text[boundary..].graphemes(true).next().unwrap_or("");
            !super::super::linebreak::can_break_between(before, after)
        })
    }

    #[test]
    fn a_plain_phrase_is_as_narrow_as_its_widest_word() {
        roboto();
        let (min, max) = min_max("uma frase simples aqui");
        assert!(near(min, width("simples")), "{min}");
        assert!(near(max, width("uma frase simples aqui")), "{max}");
    }

    /// A no-break space glues what it joins: "10 km" is one unit.
    #[test]
    fn a_no_break_space_keeps_its_neighbours_in_one_unit() {
        roboto();
        let text = "10\u{a0}km";
        let (min, _) = min_max(text);
        assert!(near(min, width(text)), "{min} against {}", width(text));
    }

    /// A break is allowed after a hyphen before a letter: the unit is a part.
    #[test]
    fn a_hyphen_lets_a_compound_break_after_it() {
        roboto();
        let (min, _) = min_max("pré-requisito");
        assert!(near(min, width("requisito").max(width("pré-"))), "{min}");
    }

    /// Between ideographs a break is allowed everywhere: the unit is one.
    #[test]
    fn japanese_breaks_between_characters() {
        roboto();
        let text = "日本語です";
        let (min, _) = min_max(text);
        assert!(min < width(text) * 0.6, "{min} of {}", width(text));
    }

    /// A lone carriage return ends a line, as `\n` does.
    #[test]
    fn a_lone_carriage_return_is_a_line_end() {
        roboto();
        let (_, max) = min_max("aaaa\rbb");
        assert!(near(max, width("aaaa")), "{max}");
        let (_, max) = min_max("aaaa\nbb\r\ncccccc");
        assert!(near(max, width("cccccc")), "{max}");
    }

    /// Trailing spaces hang: they are not part of an unbreakable unit.
    #[test]
    fn spaces_hang_and_are_not_counted() {
        roboto();
        let (min, _) = min_max("palavra    outra");
        assert!(near(min, width("palavra").max(width("outra"))), "{min}");
        let (min, _) = min_max("");
        assert_eq!(min, 0.0);
    }

    /// One shaping, and one cache entry, per paragraph: not one per word.
    #[test]
    fn the_minimum_shapes_the_paragraph_once() {
        roboto();
        TextLayout::clear_cache();
        let text = "um dois tres quatro cinco seis sete oito nove dez onze doze treze catorze";
        let before = TextLayout::cache_stats();
        min_content_width(text, SIZE, 0, &FontOptions::default());
        let after = TextLayout::cache_stats();
        assert_eq!(after.entries - before.entries, 1, "{after:?}");
        assert_eq!(after.misses - before.misses, 1, "{after:?}");
    }

    /// The property that makes the number mean something: wrapped at the
    /// minimum, no word is split; a little narrower, one is.
    #[test]
    fn the_minimum_is_the_narrowest_width_that_splits_no_word() {
        roboto();
        for text in [
            "uma frase simples aqui",
            "10\u{a0}km de distância",
            "pré-requisito e co-operação",
            "日本語です。これは文章です",
            "super\u{ad}cali\u{ad}fragil texto",
            "linha um\nlinha dois bem maior\rfim",
            "  espaços  no começo e no fim  ",
            "aaaaaaaaaaaaaaaa bbb",
        ] {
            let (min, _) = min_max(text);
            assert!(!splits_a_word(text, min + 0.01), "{text:?} at {min}");
            assert!(splits_a_word(text, min - 1.5), "{text:?} just under {min}");
        }
    }
}

/// A long paragraph is shaped once, not on every call. The cache
/// refused any text over 4096 bytes, so a single 6 KB paragraph was shaped
/// again (2 ms) each time it was measured, wrapped or painted.
#[cfg(test)]
mod long_text_tests {
    use super::*;

    fn roboto() {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
        let _ = TextLayout::set_cache_budget(8 * 1024 * 1024);
        TextLayout::set_cache_entry_limits(512, 256);
        TextLayout::clear_cache();
        TextLayout::reset_cache_stats();
    }

    fn paragraph(bytes: usize) -> String {
        let words = ["lorem", "ipsum", "dolor", "sit", "amet", "consectetur"];
        let mut s = String::new();
        let mut i = 0;
        while s.len() < bytes {
            s.push_str(words[i % words.len()]);
            s.push(' ');
            i += 1;
        }
        s
    }

    #[test]
    fn a_long_paragraph_is_shaped_once() {
        roboto();
        let text = paragraph(12_000);
        let first = TextLayout::shape(&text, 16);
        let second = TextLayout::shape(&text, 16);
        assert!(Arc::ptr_eq(&first, &second), "the second call re-shaped");
        let stats = TextLayout::cache_stats();
        assert_eq!((stats.misses, stats.hits), (1, 1));
    }

    #[test]
    fn texts_past_the_limit_settle_the_frame_and_the_next_ones_still_evict() {
        roboto();
        TextLayout::set_cache_entry_limits(16, 16);
        let settled = || SERVICE.with(|s| s.borrow().shapes_settled);
        let bring = |from: usize, count: usize| {
            for i in from..from + count {
                TextLayout::shape(&i.to_string(), 16);
            }
        };
        let age = || (0..PROTECTED_FRAMES).for_each(|_| TextLayout::end_frame());
        bring(0, 16);
        age();
        // More new texts than fit: the old ones go, what the frame uses stays.
        bring(1000, 40);
        assert!(settled().is_some(), "one scan was enough for the frame");
        assert_eq!(TextLayout::cache_stats().entries, 40);
        // Later those are the old ones, and the new texts push them out.
        age();
        bring(2000, 40);
        assert_eq!(TextLayout::cache_stats().entries, 40);
        TextLayout::set_cache_entry_limits(512, 256);
    }

    #[test]
    fn the_measured_line_count_is_the_one_of_the_wrap() {
        roboto();
        for text in [
            "",
            "a",
            "one two three",
            "one\ntwo",
            "one\n",
            "ab  ",
            "a-b c",
        ] {
            for width in [0.0, 1.0, 8.0, 20.0, 40.0, 90.0, 400.0, f32::INFINITY] {
                assert_eq!(
                    measured_line_count(text, 16, 0, width),
                    wrap_line_ranges_weighted(text, 16, 0, width).len(),
                    "{text:?} in {width}"
                );
            }
        }
    }

    #[test]
    fn a_long_paragraph_wrapped_twice_is_wrapped_once() {
        roboto();
        let text = paragraph(12_000);
        let first = wrap_line_ranges_weighted(&text, 16, 0, 400.0);
        let second = wrap_line_ranges_weighted(&text, 16, 0, 400.0);
        assert!(Arc::ptr_eq(&first, &second), "the second call re-wrapped");
    }

    /// The limit is the cache's own budget: an entry over a quarter of it is
    /// still not kept, so one huge text cannot push everything else out.
    #[test]
    fn a_text_over_a_quarter_of_the_budget_is_not_kept() {
        roboto();
        let text = paragraph(12_000);
        let bytes = TextLayout::shape(&text, 16).estimated_bytes() + text.len();
        TextLayout::clear_cache();
        TextLayout::reset_cache_stats();
        assert!(TextLayout::set_cache_budget(bytes * 3).is_ok());
        let first = TextLayout::shape(&text, 16);
        let second = TextLayout::shape(&text, 16);
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(TextLayout::cache_stats().entries, 0);
        assert!(TextLayout::set_cache_budget(bytes * 5).is_ok());
        let first = TextLayout::shape(&text, 16);
        let second = TextLayout::shape(&text, 16);
        assert!(Arc::ptr_eq(&first, &second));
    }
}

/// The minimum width of a text and the line breaker answer from one
/// rule, for the plain wrap and for every `hyphens` setting of
/// `wrap_lines_with`. The check is the one that gives the number a meaning:
/// wrapped at exactly its minimum, no line is wider than it and no word is
/// split; one point narrower, the breaker cannot do that.
#[cfg(test)]
mod min_content_rule_tests {
    use super::super::hyphenation::{HyphenationLanguage, Hyphens};
    use super::super::linebreak;
    use super::*;

    fn roboto() {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
    }

    const SIZE: u32 = 16;
    const SHY: &str = "\u{ad}";

    /// `None` is the plain wrap (`wrap_line_ranges_weighted`).
    type Mode = Option<Hyphens>;

    fn modes() -> [Mode; 4] {
        [
            None,
            Some(Hyphens::None),
            Some(Hyphens::Manual),
            Some(Hyphens::Auto(HyphenationLanguage::Portuguese)),
        ]
    }

    fn options(hyphens: Hyphens) -> WrapOptions {
        WrapOptions {
            hyphens,
            ..WrapOptions::default()
        }
    }

    fn minimum(text: &str, mode: Mode) -> f32 {
        match mode {
            None => min_content_width(text, SIZE, 0, &FontOptions::default()),
            Some(hyphens) => min_content_width_with(text, SIZE, 0, options(hyphens)),
        }
    }

    fn wrapped(text: &str, mode: Mode, width: f32) -> Vec<WrappedLine> {
        match mode {
            None => wrap_line_ranges_weighted(text, SIZE, 0, width)
                .iter()
                .map(|range| WrappedLine {
                    range: range.clone(),
                    hyphen: false,
                })
                .collect(),
            Some(hyphens) => wrap_lines_with(text, SIZE, 0, width, options(hyphens)).to_vec(),
        }
    }

    /// The width a line takes: the advances of its graphemes in the shaped
    /// paragraph, without the spaces that hang at its end, a soft hyphen
    /// measuring zero in the styled wrap, plus the hyphen the line shows.
    fn line_width(text: &str, mode: Mode, line: &WrappedLine) -> f32 {
        let paragraph = linebreak::paragraphs(text)
            .find(|p| p.start <= line.range.start && line.range.end <= p.end)
            .unwrap_or(0..0);
        let slice = &text[paragraph.clone()];
        let layout = TextLayout::shape(slice, SIZE);
        let (mut width, mut counted) = (0.0f32, 0.0f32);
        for (metrics, bounds) in layout.metrics.iter().zip(layout.boundaries.windows(2)) {
            let (start, end) = (paragraph.start + bounds[0], paragraph.start + bounds[1]);
            if start < line.range.start || end > line.range.end {
                continue;
            }
            let grapheme = &text[start..end];
            if !(mode.is_some() && grapheme == SHY) {
                width += metrics.width;
            }
            if !grapheme.chars().all(linebreak::is_break_space) {
                counted = width;
            }
        }
        if line.hyphen {
            counted += TextLayout::shape(HYPHEN, SIZE).width;
        }
        counted
    }

    /// Whether the line that follows `line` may start where it does.
    fn break_is_allowed(text: &str, mode: Mode, line: &WrappedLine, next: &WrappedLine) -> bool {
        use unicode_segmentation::UnicodeSegmentation;
        let at = next.range.start;
        // A mandatory break (the paragraph ended).
        if text[line.range.end..at].contains(['\n', '\r']) {
            return true;
        }
        let before = text[..at].graphemes(true).next_back().unwrap_or("");
        let after = text[at..].graphemes(true).next().unwrap_or("");
        match mode {
            None => linebreak::can_break_between(before, after),
            Some(hyphens) if before == SHY => hyphens != Hyphens::None && line.hyphen,
            Some(hyphens) => {
                if linebreak::can_break_between(before, after) {
                    return !line.hyphen;
                }
                let Hyphens::Auto(language) = hyphens else {
                    return false;
                };
                let paragraph = linebreak::paragraphs(text)
                    .find(|p| p.start <= at && at <= p.end)
                    .unwrap_or(0..0);
                let mut points = Vec::new();
                super::super::hyphenation::paragraph_points(
                    &text[paragraph.clone()],
                    language,
                    &mut points,
                );
                line.hyphen && points.contains(&(at - paragraph.start))
            }
        }
    }

    /// Wrapped at `width`: `Ok` when every line fits and no word is split.
    fn honoured(text: &str, mode: Mode, width: f32) -> Result<(), String> {
        let lines = wrapped(text, mode, width);
        for line in &lines {
            let taken = line_width(text, mode, line);
            if taken > width + 0.001 {
                return Err(format!(
                    "line {:?} takes {taken}, over {width}",
                    &text[line.range.clone()]
                ));
            }
        }
        for pair in lines.windows(2) {
            if !break_is_allowed(text, mode, &pair[0], &pair[1]) {
                return Err(format!(
                    "word split: {:?} | {:?} at {width}",
                    &text[pair[0].range.clone()],
                    &text[pair[1].range.clone()]
                ));
            }
        }
        Ok(())
    }

    /// The whole property for one text and one mode.
    fn check(text: &str, mode: Mode) -> Result<(), String> {
        let min = minimum(text, mode);
        honoured(text, mode, min)
            .map_err(|e| format!("{mode:?} {text:?}: at its minimum {min}: {e}"))?;
        if min > 2.0 && honoured(text, mode, min - 1.0).is_ok() {
            return Err(format!(
                "{mode:?} {text:?}: the minimum {min} is too wide, {} is enough",
                min - 1.0
            ));
        }
        Ok(())
    }

    fn check_all(texts: &[&str]) {
        let failures: Vec<String> = texts
            .iter()
            .flat_map(|text| modes().map(|mode| check(text, mode)))
            .filter_map(Result::err)
            .collect();
        assert!(
            failures.is_empty(),
            "{} of {} failed:\n{}",
            failures.len(),
            texts.len() * modes().len(),
            failures.join("\n")
        );
    }

    /// The three texts the review pointed at hold in every
    /// mode, not only in the plain wrap.
    #[test]
    fn no_break_space_hyphen_and_japanese() {
        roboto();
        check_all(&["10\u{a0}km", "pré-requisito", "日本語です"]);
    }

    /// A space the breaker cannot break at (the next character glues) is in
    /// the middle of a unit and takes room in the line: it counts.
    #[test]
    fn a_space_inside_a_glued_unit_counts() {
        roboto();
        let text = "total: \u{a0}100 km";
        let unit = TextLayout::shape("total: \u{a0}100", SIZE).width;
        let min = minimum(text, None);
        assert!((min - unit).abs() < 0.5, "{min} against {unit}");
        check_all(&[text, "a \u{a0}b", "fim \u{2060}— e depois"]);
    }

    /// `hyphens: none`: a soft hyphen is not a break, so the word is whole.
    #[test]
    fn without_hyphenation_a_soft_hyphen_is_no_break() {
        roboto();
        let text = "super\u{ad}cali\u{ad}fragil";
        let whole = TextLayout::shape("supercalifragil", SIZE).width;
        let min = minimum(text, Some(Hyphens::None));
        assert!((min - whole).abs() < 0.5, "{min} against {whole}");
        assert_eq!(check(text, Some(Hyphens::None)), Ok(()));
    }

    /// A line that ends at a soft hyphen shows a hyphen: the piece needs room
    /// for it.
    #[test]
    fn a_soft_hyphen_break_needs_room_for_its_hyphen() {
        roboto();
        let text = "inconstitucional\u{ad}mente";
        let piece = TextLayout::shape("inconstitucional", SIZE).width;
        let hyphen = TextLayout::shape(HYPHEN, SIZE).width;
        let min = minimum(text, Some(Hyphens::Manual));
        assert!((min - (piece + hyphen)).abs() < 0.5, "{min}");
        assert_eq!(check(text, Some(Hyphens::Manual)), Ok(()));
    }

    /// `hyphens: auto`: the points the patterns find are break
    /// opportunities, so a long word is as narrow as its widest piece.
    #[test]
    fn automatic_hyphenation_narrows_the_minimum() {
        roboto();
        let text = "inconstitucionalissimamente";
        let whole = TextLayout::shape(text, SIZE).width;
        let auto = Some(Hyphens::Auto(HyphenationLanguage::Portuguese));
        let min = minimum(text, auto);
        assert!(min < whole * 0.5, "{min} of {whole}");
        assert_eq!(check(text, auto), Ok(()));
        // Without automatic points the word is whole.
        let manual = minimum(text, Some(Hyphens::Manual));
        assert!((manual - whole).abs() < 0.5, "{manual} against {whole}");
    }

    #[test]
    fn the_rule_holds_for_mixed_texts_in_every_mode() {
        roboto();
        check_all(&[
            "uma frase simples aqui",
            "10\u{a0}km de distância",
            "pré-requisito e co-operação",
            "日本語です。これは文章です",
            "super\u{ad}cali\u{ad}fragil texto",
            "linha um\nlinha dois bem maior\rfim",
            "  espaços  no começo e no fim  ",
            "aaaaaaaaaaaaaaaa bbb",
            "o extra\u{ad}ordinariamente longo",
            "a bb\u{ad}cccc",
            "responsabilidade administrativa extraordinária",
            "preço: R$\u{a0}1.234,56 (à vista)",
            "「日本語」と English の混在-text",
            "x\u{200b}y\u{200b}zzzz wwww",
            "",
            "   ",
        ]);
    }

    /// Texts put together from pieces of every class the breaker tells
    /// apart, by a fixed sequence: the same texts on every run.
    #[test]
    fn the_rule_holds_for_generated_texts() {
        roboto();
        const PIECES: [&str; 24] = [
            "a",
            "de",
            "casa",
            "palavra",
            "extraordinariamente",
            "km",
            "10",
            "R$",
            " ",
            " ",
            " ",
            "  ",
            "\u{a0}",
            "-",
            "\u{ad}",
            "\u{ad}",
            "\u{200b}",
            "日本",
            "語。",
            "(",
            ")",
            ",",
            "\u{2060}",
            "\n",
        ];
        let mut state = 0x2545_f491u32;
        let mut next = |n: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % n
        };
        let texts: Vec<String> = (0..300)
            .map(|_| {
                (0..2 + next(9))
                    .map(|_| PIECES[next(PIECES.len())])
                    .collect()
            })
            .collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        check_all(&texts);
    }

    /// The layout engine asks for the minimum of the wrap it then counts the
    /// lines with: a `width: min-content` box around a text is as wide as
    /// that minimum, and the text in it has one line per piece.
    #[test]
    fn the_layout_measures_the_minimum_of_its_own_wrap() -> Result<(), Box<dyn std::error::Error>> {
        use crate::css::{AlignItems, CssContext, CssSizeKeyword, CssValue, FlexDivStyle};
        use crate::layout::engine::{TextMeasure, TextMeasureWrap};
        use crate::layout::LayoutEngine;
        roboto();
        const LINE: f32 = 20.0;
        let ctx = CssContext::new(800.0, 600.0);
        let text = "inconstitucional\u{ad}mente";
        for mode in modes() {
            let mut engine = LayoutEngine::new();
            let leaf = engine.create_text_node(
                &FlexDivStyle::col(),
                &ctx,
                TextMeasure {
                    text: text.to_owned(),
                    size_dp: SIZE,
                    weight: 0,
                    line_height: LINE,
                    horizontal_padding: 0.0,
                    fixed_height: 0.0,
                    wrap: TextMeasureWrap {
                        options: mode.map(options),
                        max_lines: None,
                    },
                },
            )?;
            let boxed = engine.create_flex_node(
                &FlexDivStyle::col().with_width_keyword(CssSizeKeyword::MinContent),
                &ctx,
            )?;
            let column = engine.create_flex_node(
                &FlexDivStyle::col()
                    .with_width(CssValue::Dp(500.0))
                    .with_height(CssValue::Dp(400.0))
                    .with_align_items(AlignItems::Stretch),
                &ctx,
            )?;
            engine.set_children(boxed, &[leaf])?;
            engine.set_children(column, &[boxed])?;
            engine.compute_layout(column, 500.0, 400.0)?;
            let rect = engine.node_layout(leaf).ok_or("no layout")?;
            let min = minimum(text, mode).ceil();
            assert_eq!(rect.width, min, "{mode:?}");
            let lines = wrapped(text, mode, min);
            assert_eq!(rect.height, lines.len() as f32 * LINE, "{mode:?}");
            assert_eq!(honoured(text, mode, min), Ok(()), "{mode:?}");
        }
        Ok(())
    }

    /// The answer is kept with the shaped paragraph: the pass over the
    /// graphemes runs once, and the styled wrap reads the same answer when
    /// its rules are the plain ones (no soft hyphen, no automatic points).
    #[test]
    fn the_minimum_stays_with_the_shaped_paragraph() {
        roboto();
        let text = "um texto medido uma vez e guardado";
        let font = FontOptions::default();
        let shaped = TextLayout::shape_with(text, SIZE, 0, &font);
        assert_eq!(shaped.min_content.get(), None);
        let min = min_content_width(text, SIZE, 0, &font);
        assert_eq!(shaped.min_content.get(), Some(min));
        assert_eq!(
            min_content_width_with(text, SIZE, 0, WrapOptions::default()),
            min
        );
        let misses = TextLayout::cache_stats().misses;
        min_content_width(text, SIZE, 0, &font);
        assert_eq!(TextLayout::cache_stats().misses, misses);
    }

    /// The cost of one minimum-width measure of a paragraph already shaped.
    /// Run in release:
    /// `cargo test --release -p iron-engine-core --lib min_content_cost -- --nocapture`;
    /// with `IRON_TIME_BUDGETS` set the cost is held to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn min_content_cost() {
        /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
        /// battery sets it, alone and in release).
        fn time_budgets() -> bool {
            std::env::var_os("IRON_TIME_BUDGETS").is_some()
        }
        roboto();
        let words = ["lorem", "ipsum", "dolor", "sit", "amet", "consectetur"];
        let paragraph = |n: usize| {
            (0..n)
                .map(|i| words[i % words.len()])
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (name, text) in [
            ("2 words", paragraph(2)),
            ("14 words", paragraph(14)),
            ("1000 words", paragraph(1000)),
        ] {
            let font = FontOptions::default();
            let shape = TextLayout::shape(&text, SIZE);
            const CALLS: u32 = 20_000;
            let start = crate::time::Instant::now();
            let mut sum = 0.0f32;
            for _ in 0..CALLS {
                sum += min_content_width(std::hint::black_box(&text), SIZE, 0, &font);
            }
            let plain = start.elapsed().as_secs_f64() * 1e9 / f64::from(CALLS);
            let start = crate::time::Instant::now();
            for _ in 0..CALLS {
                sum += min_content_width_with(
                    std::hint::black_box(&text),
                    SIZE,
                    0,
                    WrapOptions::default(),
                );
            }
            let styled = start.elapsed().as_secs_f64() * 1e9 / f64::from(CALLS);
            println!(
                "{name:<12} plain {plain:>9.0} ns   styled {styled:>9.0} ns   ({} graphemes, {sum})",
                shape.metrics.len()
            );
            if time_budgets() {
                // About 174 / 188 ns (2 words), 223 / 231 ns (14 words) and
                // 3.8 / 3.9 us (1000 words), plain / styled, here (release, Windows);
                // the limit leaves room for a slower run.
                let (plain_max, styled_max) = match name {
                    "2 words" => (480.0, 480.0),
                    "14 words" => (560.0, 580.0),
                    _ => (9_500.0, 10_000.0),
                };
                assert!(plain < plain_max, "{name}: plain {plain:.0} ns");
                assert!(styled < styled_max, "{name}: styled {styled:.0} ns");
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod piece_cache_tests {
    use super::*;

    fn entry(bytes: usize, used: u64) -> PieceEntry {
        PieceEntry {
            widths: std::rc::Rc::new(PieceWidths {
                boundaries: vec![0],
                widths: Vec::new(),
            }),
            used,
            bytes,
        }
    }

    /// The piece widths stay within their budget, dropping the
    /// oldest first.
    #[test]
    fn the_piece_cache_keeps_its_budget_and_drops_the_oldest() {
        let mut cache = PieceCache::default();
        let key = (16, 400, 0);
        let size = PIECE_BUDGET / 10;
        for i in 0..40u64 {
            cache.insert(key, &format!("piece {i}"), entry(size, i));
            assert!(cache.bytes <= PIECE_BUDGET, "{} bytes", cache.bytes);
        }
        let runs = &cache.runs[&key];
        assert!(runs.contains_key("piece 39"), "the newest stays");
        assert!(!runs.contains_key("piece 0"), "the oldest went");
    }

    /// A piece's widths are those of the text shaped whole.
    #[test]
    fn piece_widths_match_the_shaped_text() {
        let text = "Wrap pieces read only the widths of each grapheme.";
        let weight = md3_design::FontSettings::style_weight_key(400);
        let shaped = TextLayout::shape_weighted(text, 16, weight);
        let piece = piece_widths(text, 16, weight);
        assert_eq!(piece.boundaries, shaped.grapheme_boundaries());
        let widths: Vec<f32> = shaped.metrics.iter().map(|m| m.width).collect();
        assert_eq!(piece.widths, widths);
    }
}

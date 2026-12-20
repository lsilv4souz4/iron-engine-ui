//! OpenType features and font variations, as in CSS Fonts 4
//! (`font-feature-settings`, `font-variant-numeric`, `font-variant-ligatures`,
//! `font-variant-caps`, `font-variant-position`, `font-variation-settings`).
//!
//! [`FontFeatures`] is handed to the shaper (swash) and [`FontVariations`]
//! picks the variable instance of every face; both are part of the shaping
//! cache key ([`TextLayout::shape_with`](super::layout::TextLayout::shape_with)),
//! and the variations also of the raster cache (each instance is its own face).
//!
//! Both are small `Copy` values with a fixed capacity
//! ([`FontFeatures::CAPACITY`], [`FontVariations::CAPACITY`]): they travel in
//! every text draw command and cache key without allocating. They are kept
//! sorted by tag, so two settings with the same entries are equal (and share
//! the cache) whatever order they were written in. Setting a tag again
//! replaces its value, as the last declaration wins in CSS.
//!
//! A feature or axis the font does not have is ignored by that font, as in
//! CSS; axis values are clamped to the font's range.

/// A 4-byte OpenType tag (`b"tnum"`, `b"GRAD"`) as the big-endian `u32` swash uses.
/// `None` unless every byte is printable ASCII (0x20..=0x7E), as the
/// OpenType spec requires.
fn tag_bits(tag: &[u8; 4]) -> Option<u32> {
    tag.iter()
        .all(|b| (0x20..=0x7e).contains(b))
        .then(|| u32::from_be_bytes(*tag))
}

/// Tag text of `bits` for debug output.
fn tag_text(bits: u32) -> String {
    bits.to_be_bytes().iter().map(|b| char::from(*b)).collect()
}

/// `ssNN` / `cvNN` tag for `n` (two decimal digits).
fn numbered_tag(prefix: [u8; 2], n: u8) -> [u8; 4] {
    [prefix[0], prefix[1], b'0' + n / 10 % 10, b'0' + n % 10]
}

/// Sets `bits` to `value` in the first `len` (sorted) entries of `items`,
/// inserting it in order when absent and there is room. Returns the new length.
fn sorted_set<T: Copy + Default>(items: &mut [(u32, T)], len: usize, bits: u32, value: T) -> usize {
    let Some(live) = items.get_mut(..len) else {
        return len;
    };
    let at = live.partition_point(|(t, _)| *t < bits);
    if let Some(slot) = live.get_mut(at).filter(|(t, _)| *t == bits) {
        slot.1 = value;
        return len;
    }
    if len >= items.len() {
        return len;
    }
    if let Some(tail) = items.get_mut(at..=len) {
        tail.rotate_right(1);
        if let Some(first) = tail.first_mut() {
            *first = (bits, value);
        }
    }
    len + 1
}

/// Removes `bits` from the first `len` entries of `items` (keeping the order
/// and zeroing the freed slot). Returns the new length.
fn sorted_unset<T: Copy + Default>(items: &mut [(u32, T)], len: usize, bits: u32) -> usize {
    let Some(live) = items.get_mut(..len) else {
        return len;
    };
    let Some(at) = live.iter().position(|(t, _)| *t == bits) else {
        return len;
    };
    if let Some(tail) = live.get_mut(at..) {
        tail.rotate_left(1);
        if let Some(last) = tail.last_mut() {
            *last = (0, T::default());
        }
    }
    len - 1
}

/// OpenType feature settings of a text run (CSS `font-feature-settings`).
///
/// Build with the named helpers ([`Self::tabular_numbers`],
/// [`Self::common_ligatures`], ...) or with raw tags ([`Self::set`]):
///
/// ```
/// use iron_engine_core::text::opentype::FontFeatures;
/// let digits = FontFeatures::new().tabular_numbers().slashed_zero();
/// assert_eq!(digits.get(b"tnum"), Some(1));
/// let raw = FontFeatures::new().set(b"ss02", 1).off(b"liga");
/// assert_eq!(raw.get(b"liga"), Some(0));
/// ```
///
/// Value `0` turns a feature off, `1` on; features with alternates
/// (`salt`, `cvNN`, `aalt`) take the alternate's index. Unset features keep
/// the shaper defaults (`liga`, `clig`, `calt`, `kern` on, the rest off).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct FontFeatures {
    len: u8,
    items: [(u32, u16); FontFeatures::CAPACITY],
}

/// Only the settings in use are hashed, not the empty places after them:
/// this is part of the key of every shaped text, looked up several times per
/// text and frame, almost always with no setting at all. Equal values have
/// equal settings in use, so they still hash the same.
impl std::hash::Hash for FontFeatures {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.items
            .get(..usize::from(self.len))
            .unwrap_or_default()
            .hash(state);
    }
}

impl FontFeatures {
    /// Most settings one value holds; setting a new tag beyond it is ignored.
    pub const CAPACITY: usize = 16;
    /// No setting: the shaper defaults.
    pub const NONE: Self = Self {
        len: 0,
        items: [(0, 0); Self::CAPACITY],
    };
    /// No setting (same as [`Self::NONE`]).
    pub const fn new() -> Self {
        Self::NONE
    }
    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Number of settings.
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }
    /// The settings as (big-endian tag, value), sorted by tag.
    pub fn iter(&self) -> impl Iterator<Item = (u32, u16)> + '_ {
        self.items.iter().take(self.len()).copied()
    }
    /// Value set for `tag`, if any.
    pub fn get(&self, tag: &[u8; 4]) -> Option<u16> {
        let bits = tag_bits(tag)?;
        self.iter().find(|(t, _)| *t == bits).map(|(_, v)| v)
    }
    /// Same settings with the raw feature `tag` at `value` (replacing an
    /// earlier value). Tags that are not 4 printable ASCII bytes are ignored,
    /// as is a new tag once [`Self::CAPACITY`] settings are held.
    pub fn set(mut self, tag: &[u8; 4], value: u16) -> Self {
        let Some(bits) = tag_bits(tag) else {
            return self;
        };
        self.len = sorted_set(&mut self.items, usize::from(self.len), bits, value) as u8;
        self
    }
    /// Same settings without `tag` (back to the shaper default).
    pub fn unset(mut self, tag: &[u8; 4]) -> Self {
        let Some(bits) = tag_bits(tag) else {
            return self;
        };
        self.len = sorted_unset(&mut self.items, usize::from(self.len), bits) as u8;
        self
    }
    /// Turns `tag` on (value 1).
    pub fn on(self, tag: &[u8; 4]) -> Self {
        self.set(tag, 1)
    }
    /// Turns `tag` off (value 0).
    pub fn off(self, tag: &[u8; 4]) -> Self {
        self.set(tag, 0)
    }
    fn toggle(self, tag: &[u8; 4], on: bool) -> Self {
        self.set(tag, u16::from(on))
    }
    /// Figures of one width, for columns of numbers and counters that must
    /// not jitter (CSS `font-variant-numeric: tabular-nums`; `tnum` on,
    /// `pnum` off).
    pub fn tabular_numbers(self) -> Self {
        self.on(b"tnum").off(b"pnum")
    }
    /// Figures of their own widths (CSS `proportional-nums`; `pnum` on,
    /// `tnum` off).
    pub fn proportional_numbers(self) -> Self {
        self.on(b"pnum").off(b"tnum")
    }
    /// Figures of capital height (CSS `lining-nums`; `lnum` on, `onum` off).
    pub fn lining_numbers(self) -> Self {
        self.on(b"lnum").off(b"onum")
    }
    /// Figures with ascenders and descenders, for running text (CSS
    /// `oldstyle-nums`; `onum` on, `lnum` off).
    pub fn oldstyle_numbers(self) -> Self {
        self.on(b"onum").off(b"lnum")
    }
    /// Zero with a slash or dot, told apart from O (CSS `slashed-zero`; `zero`).
    pub fn slashed_zero(self) -> Self {
        self.on(b"zero")
    }
    /// Diagonal fractions such as 1/2 (CSS `diagonal-fractions`; `frac`).
    pub fn fractions(self) -> Self {
        self.on(b"frac")
    }
    /// Ordinal forms such as 1a, 2o (CSS `ordinal`; `ordn`).
    pub fn ordinals(self) -> Self {
        self.on(b"ordn")
    }
    /// Common ligatures such as fi, ffi (CSS `common-ligatures` /
    /// `no-common-ligatures`; `liga` and `clig`). On by default.
    pub fn common_ligatures(self, on: bool) -> Self {
        self.toggle(b"liga", on).toggle(b"clig", on)
    }
    /// Decorative ligatures such as ct, st (CSS `discretionary-ligatures`; `dlig`).
    pub fn discretionary_ligatures(self, on: bool) -> Self {
        self.toggle(b"dlig", on)
    }
    /// Historical ligatures (CSS `historical-ligatures`; `hlig`).
    pub fn historical_ligatures(self, on: bool) -> Self {
        self.toggle(b"hlig", on)
    }
    /// Contextual alternates (CSS `contextual` / `no-contextual`; `calt`).
    /// On by default.
    pub fn contextual_alternates(self, on: bool) -> Self {
        self.toggle(b"calt", on)
    }
    /// Pair kerning (CSS `font-kerning`; `kern`). On by default.
    pub fn kerning(self, on: bool) -> Self {
        self.toggle(b"kern", on)
    }
    /// Small capitals from lowercase (CSS `font-variant-caps: small-caps`; `smcp`).
    pub fn small_caps(self) -> Self {
        self.on(b"smcp")
    }
    /// Small capitals from both cases (CSS `all-small-caps`; `smcp` and `c2sc`).
    pub fn all_small_caps(self) -> Self {
        self.on(b"smcp").on(b"c2sc")
    }
    /// Punctuation and symbols shifted for all-caps text (`case`).
    pub fn case_sensitive_forms(self) -> Self {
        self.on(b"case")
    }
    /// Superscript glyphs (CSS `font-variant-position: super`; `sups`).
    pub fn superscript(self) -> Self {
        self.on(b"sups").off(b"subs")
    }
    /// Subscript glyphs (CSS `font-variant-position: sub`; `subs`).
    pub fn subscript(self) -> Self {
        self.on(b"subs").off(b"sups")
    }
    /// Stylistic set `n` (`ss01`..`ss20`); other numbers are ignored.
    pub fn stylistic_set(self, n: u8) -> Self {
        if (1..=20).contains(&n) {
            self.on(&numbered_tag(*b"ss", n))
        } else {
            self
        }
    }
    /// Character variant `n` (`cv01`..`cv99`) with alternate `value` (`1`
    /// is the first alternate, `0` turns it off); other numbers are ignored.
    pub fn character_variant(self, n: u8, value: u16) -> Self {
        if (1..=99).contains(&n) {
            self.set(&numbered_tag(*b"cv", n), value)
        } else {
            self
        }
    }
}

impl std::fmt::Debug for FontFeatures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(self.iter().map(|(t, v)| (tag_text(t), v)))
            .finish()
    }
}

/// Variation axis settings of a text run (CSS `font-variation-settings`):
/// any axis of a variable font (`GRAD`, `slnt`, `XTRA`, `opsz`, custom tags),
/// clamped to the font's range. They override the axes the engine sets from
/// the weight, the width, the optical size and italic.
///
/// ```
/// use iron_engine_core::text::opentype::FontVariations;
/// let v = FontVariations::new().grade(-50.0).set(b"XTRA", 468.0);
/// assert_eq!(v.get(b"GRAD"), Some(-50.0));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct FontVariations {
    len: u8,
    /// (big-endian tag, `f32` bits); `-0.0` is stored as `0.0`.
    items: [(u32, u32); FontVariations::CAPACITY],
}

/// Only the settings in use are hashed, not the empty places after them:
/// this is part of the key of every shaped text, looked up several times per
/// text and frame, almost always with no setting at all. Equal values have
/// equal settings in use, so they still hash the same.
impl std::hash::Hash for FontVariations {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.items
            .get(..usize::from(self.len))
            .unwrap_or_default()
            .hash(state);
    }
}

impl FontVariations {
    /// Most axes one value holds; a new axis beyond it is ignored.
    pub const CAPACITY: usize = 8;
    /// No setting: the engine's axes only.
    pub const NONE: Self = Self {
        len: 0,
        items: [(0, 0); Self::CAPACITY],
    };
    /// No setting (same as [`Self::NONE`]).
    pub const fn new() -> Self {
        Self::NONE
    }
    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Number of axes set.
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }
    /// The settings as (big-endian tag, value), sorted by tag.
    pub fn iter(&self) -> impl Iterator<Item = (u32, f32)> + '_ {
        self.items
            .iter()
            .take(self.len())
            .map(|(t, v)| (*t, f32::from_bits(*v)))
    }
    /// Value set for axis `tag`, if any.
    pub fn get(&self, tag: &[u8; 4]) -> Option<f32> {
        let bits = tag_bits(tag)?;
        self.iter().find(|(t, _)| *t == bits).map(|(_, v)| v)
    }
    /// Same settings with axis `tag` at `value` (replacing an earlier value).
    /// Non-finite values, tags that are not 4 printable ASCII bytes and a new
    /// axis once [`Self::CAPACITY`] are held are ignored.
    pub fn set(mut self, tag: &[u8; 4], value: f32) -> Self {
        let Some(bits) = tag_bits(tag) else {
            return self;
        };
        if !value.is_finite() {
            return self;
        }
        let value = (value + 0.0).to_bits();
        self.len = sorted_set(&mut self.items, usize::from(self.len), bits, value) as u8;
        self
    }
    /// Same settings without axis `tag`.
    pub fn unset(mut self, tag: &[u8; 4]) -> Self {
        let Some(bits) = tag_bits(tag) else {
            return self;
        };
        self.len = sorted_unset(&mut self.items, usize::from(self.len), bits) as u8;
        self
    }
    /// Weight axis (`wght`), overriding the type style weight.
    pub fn weight(self, value: f32) -> Self {
        self.set(b"wght", value)
    }
    /// Width axis (`wdth`, percent of normal).
    pub fn width(self, value: f32) -> Self {
        self.set(b"wdth", value)
    }
    /// Slant axis (`slnt`, degrees; negative leans right).
    pub fn slant(self, degrees: f32) -> Self {
        self.set(b"slnt", degrees)
    }
    /// Optical size axis (`opsz`), overriding the automatic optical size.
    pub fn optical_size(self, value: f32) -> Self {
        self.set(b"opsz", value)
    }
    /// Grade axis (`GRAD`): weight without changing the advances, e.g. to
    /// compensate light text on dark backgrounds.
    pub fn grade(self, value: f32) -> Self {
        self.set(b"GRAD", value)
    }
}

/// Steps of an animated axis: each distinct value is a new raster of every
/// glyph it shows, so an animation stops at this many places and no more.
pub const ANIMATED_AXIS_STEPS: f32 = 16.0;

/// Blends axis by axis, in [`ANIMATED_AXIS_STEPS`] steps, so an animation of
/// any length fills the glyph atlas with a known number of rasters. An axis
/// set on one side only has no value to blend with: it changes at the middle.
impl md3_design::motion::Interpolate for FontVariations {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let t = (t * ANIMATED_AXIS_STEPS).round() / ANIMATED_AXIS_STEPS;
        let near = if t < 0.5 { self } else { to };
        let mut out = *near;
        for (item, (tag, _)) in out.items.iter_mut().zip(near.iter()) {
            let on = |side: &Self| side.iter().find(|(other, _)| *other == tag).map(|(_, v)| v);
            if let (Some(a), Some(b)) = (on(self), on(to)) {
                item.1 = (a + (b - a) * t + 0.0).to_bits();
            }
        }
        out
    }
}

impl std::fmt::Debug for FontVariations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(self.iter().map(|(t, v)| (tag_text(t), v)))
            .finish()
    }
}

/// Everything beyond size and weight that changes how a run is shaped: italic,
/// OpenType features and variation axes. Part of every shaping cache key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FontOptions {
    /// Italic face (see [`TextLayout::shape_face`](super::layout::TextLayout::shape_face)).
    pub italic: bool,
    /// OpenType feature settings.
    pub features: FontFeatures,
    /// Variation axis settings.
    pub variations: FontVariations,
}

impl FontOptions {
    /// Upright, no feature nor variation: the plain shaping.
    pub const NONE: Self = Self {
        italic: false,
        features: FontFeatures::NONE,
        variations: FontVariations::NONE,
    };
    /// Only italic set.
    pub const fn italic(italic: bool) -> Self {
        Self {
            italic,
            features: FontFeatures::NONE,
            variations: FontVariations::NONE,
        }
    }
    /// True when it shapes as plain text.
    pub fn is_none(&self) -> bool {
        !self.italic && self.features.is_empty() && self.variations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_are_canonical_and_the_last_value_wins() {
        let a = FontFeatures::new().on(b"tnum").off(b"liga").on(b"zero");
        let b = FontFeatures::new()
            .on(b"zero")
            .on(b"liga")
            .on(b"tnum")
            .off(b"liga");
        assert_eq!(a, b, "order does not matter, later values replace");
        assert_eq!(a.len(), 3);
        assert_eq!(a.get(b"liga"), Some(0));
        assert_eq!(a.unset(b"liga").get(b"liga"), None);
        assert_eq!(
            a.unset(b"liga"),
            FontFeatures::new().on(b"tnum").on(b"zero")
        );
        assert!(FontFeatures::new().set(b"tn\x01m", 1).is_empty());
        let mut full = FontFeatures::new();
        for n in 1..=20 {
            full = full.stylistic_set(n);
        }
        assert_eq!(full.len(), FontFeatures::CAPACITY);
        assert_eq!(full.get(b"ss16"), Some(1));
        assert_eq!(full.get(b"ss17"), None, "beyond the capacity: ignored");
        assert_eq!(
            FontFeatures::new().character_variant(7, 2).get(b"cv07"),
            Some(2)
        );
        assert!(FontFeatures::new().stylistic_set(21).is_empty());
        assert_eq!(
            FontFeatures::new().tabular_numbers().proportional_numbers(),
            FontFeatures::new().on(b"pnum").off(b"tnum")
        );
    }

    #[test]
    fn variations_ignore_bad_values_and_normalize_negative_zero() {
        let v = FontVariations::new().grade(-0.0).set(b"XTRA", f32::NAN);
        assert_eq!(v.get(b"GRAD"), Some(0.0));
        assert_eq!(v, FontVariations::new().grade(0.0));
        assert_eq!(v.get(b"XTRA"), None);
        assert_eq!(
            FontVariations::new().weight(300.0).width(80.0),
            FontVariations::new()
                .width(80.0)
                .weight(500.0)
                .weight(300.0)
        );
        assert!(FontOptions::NONE.is_none());
        assert!(!FontOptions::italic(true).is_none());
    }
}

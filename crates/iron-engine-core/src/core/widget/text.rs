//! Widget draw text: the `IntoText`, `DrawText` and `TextDrawCommand` conversions.

/// Anything a text draw command can take its string from. An
/// `Arc<str>` is shared, not copied: a widget that keeps its label as `Arc<str>`
/// emits it every frame with a reference-count increment and no allocation.
/// `&str`, `String`, `&String`, `Cow<str>` and `Box<str>` allocate once, like
/// the `String` field this replaced.
pub trait IntoText {
    /// Converts the value into a shared string.
    fn into_text(self) -> std::sync::Arc<str>;
}

impl IntoText for std::sync::Arc<str> {
    fn into_text(self) -> std::sync::Arc<str> {
        self
    }
}
impl IntoText for &std::sync::Arc<str> {
    fn into_text(self) -> std::sync::Arc<str> {
        self.clone()
    }
}
impl IntoText for &str {
    fn into_text(self) -> std::sync::Arc<str> {
        self.into()
    }
}
impl IntoText for String {
    fn into_text(self) -> std::sync::Arc<str> {
        self.into()
    }
}
impl IntoText for &String {
    fn into_text(self) -> std::sync::Arc<str> {
        self.as_str().into()
    }
}
impl IntoText for Box<str> {
    fn into_text(self) -> std::sync::Arc<str> {
        self.into()
    }
}
impl IntoText for std::borrow::Cow<'_, str> {
    fn into_text(self) -> std::sync::Arc<str> {
        self.as_ref().into()
    }
}
impl IntoText for &std::borrow::Cow<'_, str> {
    fn into_text(self) -> std::sync::Arc<str> {
        self.as_ref().into()
    }
}

/// The string of a [`TextDrawCommand`]: a shared `Arc<str>` that reads like a
/// `String` (derefs to `str`, compares with `str`, `&str` and `String`, prints
/// like a string). Cloning a command clones a reference count, not the bytes.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DrawText(std::sync::Arc<str>);

impl Default for DrawText {
    fn default() -> Self {
        Self::empty()
    }
}

impl DrawText {
    /// The empty string, shared: icons and symbols carry it every frame without
    /// allocating.
    pub fn empty() -> Self {
        static EMPTY: std::sync::OnceLock<std::sync::Arc<str>> = std::sync::OnceLock::new();
        Self(EMPTY.get_or_init(|| std::sync::Arc::from("")).clone())
    }
    /// The text as `&str` (the `String::as_str` this type replaces).
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// The shared string, to keep it or hand it to another command.
    pub fn as_arc(&self) -> &std::sync::Arc<str> {
        &self.0
    }
    /// Consumes the text and returns the shared string.
    pub fn into_arc(self) -> std::sync::Arc<str> {
        self.0
    }
}
impl std::ops::Deref for DrawText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl AsRef<str> for DrawText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
impl std::borrow::Borrow<str> for DrawText {
    fn borrow(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for DrawText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}
impl std::fmt::Display for DrawText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&*self.0, f)
    }
}
impl From<std::sync::Arc<str>> for DrawText {
    fn from(text: std::sync::Arc<str>) -> Self {
        Self(text)
    }
}
impl From<&str> for DrawText {
    fn from(text: &str) -> Self {
        Self(text.into())
    }
}
impl From<String> for DrawText {
    fn from(text: String) -> Self {
        Self(text.into())
    }
}
impl PartialEq<str> for DrawText {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}
impl PartialEq<&str> for DrawText {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}
impl PartialEq<String> for DrawText {
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other.as_str()
    }
}
impl PartialEq<DrawText> for str {
    fn eq(&self, other: &DrawText) -> bool {
        self == &*other.0
    }
}
impl PartialEq<DrawText> for &str {
    fn eq(&self, other: &DrawText) -> bool {
        *self == &*other.0
    }
}
impl PartialEq<DrawText> for String {
    fn eq(&self, other: &DrawText) -> bool {
        self.as_str() == &*other.0
    }
}

/// Typographic text draw command emitted by a widget.
#[derive(Debug, Clone, PartialEq)]
pub struct TextDrawCommand {
    /// Text content of the command.
    pub text: DrawText,
    /// Horizontal position of the text.
    pub x: f32,
    /// Vertical position of the text baseline.
    pub baseline_y: f32,
    /// Font size, in points.
    pub size_pt: u32,
    /// Text color as RGBA.
    pub color: [f32; 4],
    /// Clip rectangle, as four floats.
    pub clip_bounds: [f32; 4],
    /// Icon path from the icon atlas, if any.
    pub icon_path: Option<&'static str>,
    /// Owned SVG path for bounded, runtime-generated vectors. Uses the icon atlas.
    pub owned_icon_path: Option<std::sync::Arc<str>>,
    /// Material Symbols glyph and style, if any.
    pub material_symbol: Option<(char, md3_icons::MaterialSymbolStyle)>,
    /// Type style weight (100..=900) for text; `0` = theme base weight
    /// (regular `400` is stored as `0`).
    /// Shaping uses `FontSettings::weight_for`. Ignored by icons and symbols.
    pub weight: u16,
    /// Italic, OpenType features, variation axes, word spacing, decoration
    /// and shadows of a text run ([`TextEffects::NONE`] for plain text).
    /// Ignored by icons; a symbol uses the variation axes only.
    pub effects: TextEffects,
}

/// Effects of a text run beyond size, weight and color: italic, OpenType
/// features and variation axes, extra word spacing (used by justification),
/// decoration lines and shadows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextEffects {
    /// Italic: the font's italic face when it has one (an `ital`/`slnt` axis
    /// or a sibling italic face), else a synthetic oblique. Changes shaping.
    pub italic: bool,
    /// OpenType features (CSS `font-feature-settings`). Changes shaping.
    pub features: crate::text::opentype::FontFeatures,
    /// Variation axes (CSS `font-variation-settings`), clamped to the
    /// font's range. Changes shaping and the glyph outlines.
    pub variations: crate::text::opentype::FontVariations,
    /// Extra space in dp added after every word separator (U+0020, U+00A0),
    /// as CSS `word-spacing`; justification sets it per line.
    pub word_spacing: f32,
    /// Decoration lines (underline, overline, line-through).
    pub decoration: Option<crate::text::effects::TextDecoration>,
    /// Shadows drawn under the run, the first one on top (CSS order).
    /// Shared: a widget keeps the `Arc` and every frame clones a count.
    pub shadows: Option<std::sync::Arc<[crate::text::effects::TextShadow]>>,
    /// Outline and gradient of the letters.
    pub ink: Option<std::sync::Arc<crate::text::effects::TextInk>>,
}

impl TextEffects {
    /// The shaping part of the effects: italic, features and variations.
    pub fn font(&self) -> crate::text::opentype::FontOptions {
        crate::text::opentype::FontOptions {
            italic: self.italic,
            features: self.features,
            variations: self.variations,
        }
    }
    /// No effect: the run draws exactly as before effects existed.
    pub const NONE: Self = Self {
        italic: false,
        features: crate::text::opentype::FontFeatures::NONE,
        variations: crate::text::opentype::FontVariations::NONE,
        word_spacing: 0.0,
        decoration: None,
        shadows: None,
        ink: None,
    };
    /// True when nothing is set (the renderer then takes the plain path).
    pub fn is_none(&self) -> bool {
        !self.italic
            && self.features.is_empty()
            && self.variations.is_empty()
            && self.word_spacing == 0.0
            && self.decoration.is_none_or(|d| d.is_none())
            && self.shadows.as_ref().is_none_or(|s| s.is_empty())
            && self.ink.as_ref().is_none_or(|ink| ink.is_none())
    }
}

impl TextDrawCommand {
    /// Draws a Material Symbols glyph at (x, y).
    pub fn symbol(
        codepoint: char,
        style: md3_icons::MaterialSymbolStyle,
        x: f32,
        y: f32,
        size: u32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Self {
        Self {
            text: DrawText::empty(),
            x,
            baseline_y: y,
            size_pt: size,
            color,
            clip_bounds: clip,
            icon_path: None,
            owned_icon_path: None,
            material_symbol: Some((codepoint, style)),
            weight: 0,
            effects: TextEffects::NONE,
        }
    }

    /// Draws a text run with its baseline at `baseline_y`.
    pub fn text(
        text: impl IntoText,
        x: f32,
        baseline_y: f32,
        size_pt: u32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Self {
        Self {
            text: DrawText(text.into_text()),
            x,
            baseline_y,
            size_pt,
            color,
            clip_bounds: clip,
            icon_path: None,
            owned_icon_path: None,
            material_symbol: None,
            weight: 0,
            effects: TextEffects::NONE,
        }
    }

    /// Draws an icon from the icon atlas by `path`.
    pub fn icon(
        path: &'static str,
        x: f32,
        y: f32,
        size_dp: u32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Self {
        Self {
            text: DrawText::empty(),
            x,
            baseline_y: y,
            size_pt: size_dp,
            color,
            clip_bounds: clip,
            icon_path: Some(path),
            owned_icon_path: None,
            material_symbol: None,
            weight: 0,
            effects: TextEffects::NONE,
        }
    }
    /// Draws a runtime-generated vector path.
    pub fn vector_path(
        path: impl Into<std::sync::Arc<str>>,
        x: f32,
        y: f32,
        size_dp: u32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Self {
        let mut command = Self::text("", x, y, size_dp, color, clip);
        command.owned_icon_path = Some(path.into());
        command
    }
    /// Text in a resolved Material 3 type style: size and weight
    /// come from `style` (see `UiMetrics::type_style`).
    pub fn styled(
        text: impl IntoText,
        x: f32,
        baseline_y: f32,
        style: &crate::core::metrics::TypeStyle,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Self {
        Self::text(text, x, baseline_y, style.size, color, clip).with_weight(style.weight)
    }
    /// Same command with a type style weight (`0` = theme base weight). The
    /// weight is stored canonically (`400` becomes `0`: same axis value), see
    /// `FontSettings::style_weight_key`.
    pub fn with_weight(mut self, weight: u16) -> Self {
        self.weight = md3_design::FontSettings::style_weight_key(weight);
        self
    }
    /// Same command in italic (see [`TextEffects::italic`]).
    pub fn with_italic(mut self, italic: bool) -> Self {
        self.effects.italic = italic;
        self
    }
    /// Same command with OpenType features (see [`TextEffects::features`]).
    pub fn with_font_features(mut self, features: crate::text::opentype::FontFeatures) -> Self {
        self.effects.features = features;
        self
    }
    /// Same command with variation axes (see [`TextEffects::variations`]).
    pub fn with_font_variations(
        mut self,
        variations: crate::text::opentype::FontVariations,
    ) -> Self {
        self.effects.variations = variations;
        self
    }
    /// Same command with `spacing` dp added after every word separator.
    pub fn with_word_spacing(mut self, spacing: f32) -> Self {
        self.effects.word_spacing = if spacing.is_finite() { spacing } else { 0.0 };
        self
    }
    /// Same command with decoration lines.
    pub fn with_decoration(mut self, decoration: crate::text::effects::TextDecoration) -> Self {
        self.effects.decoration = (!decoration.is_none()).then_some(decoration);
        self
    }
    /// Same command with an outline and a gradient (see [`TextEffects::ink`]).
    pub fn with_ink(mut self, ink: crate::text::effects::TextInk) -> Self {
        self.effects.ink = (!ink.is_none()).then(|| std::sync::Arc::new(ink));
        self
    }
    /// Same command with shadows (shared, see [`TextEffects::shadows`]).
    pub fn with_shadows(
        mut self,
        shadows: std::sync::Arc<[crate::text::effects::TextShadow]>,
    ) -> Self {
        self.effects.shadows = (!shadows.is_empty()).then_some(shadows);
        self
    }
    /// Same command with all of `effects`.
    pub fn with_effects(mut self, effects: TextEffects) -> Self {
        self.effects = effects;
        self
    }
    /// Owned SVG path data of a vector command, if any.
    pub fn vector_data(&self) -> Option<&str> {
        self.icon_path.or(self.owned_icon_path.as_deref())
    }
}

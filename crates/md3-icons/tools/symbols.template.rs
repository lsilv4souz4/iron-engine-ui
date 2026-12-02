//! Generated from the pinned Google Material Symbols codepoint maps. See assets/material-symbols/provenance.json.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// Visual style of the Material Symbols font.
pub enum MaterialSymbolStyle {
    /// Outlined style.
    Outlined,
    /// Rounded style.
    Rounded,
    /// Sharp style.
    Sharp,
}
/// Error of [`MaterialSymbolStyle::register_font`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterFontError {
    /// A font was already registered for this style (registration is once per process).
    AlreadyRegistered,
    /// The style's font was already read by a glyph atlas (the embedded full
    /// font is in use), so a later registration could not take effect.
    /// Register before the first frame.
    AlreadyInUse,
    /// The bytes are not a TrueType font.
    NotTrueType,
}
impl std::fmt::Display for RegisterFontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::AlreadyRegistered => "symbol font already registered for this style",
            Self::AlreadyInUse => {
                "symbol font is already in use for this style; register it before the first frame"
            }
            Self::NotTrueType => "symbol font is not a TrueType font",
        })
    }
}
impl std::error::Error for RegisterFontError {}
static REGISTERED_OUTLINED: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();
static REGISTERED_ROUNDED: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();
static REGISTERED_SHARP: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();
/// The embedded full fonts. Each one is a `static`, so it is one symbol in
/// the executable: as a literal inside `builtin_font_data`, the bytes were
/// copied into every crate that inlined the function, and a `--release`
/// build without LTO carried each font twice.
#[cfg(feature = "symbols-outlined")]
static OUTLINED_FONT: &[u8] = include_bytes!("../assets/material-symbols/Outlined.ttf");
#[cfg(feature = "symbols-rounded")]
static ROUNDED_FONT: &[u8] = include_bytes!("../assets/material-symbols/Rounded.ttf");
#[cfg(feature = "symbols-sharp")]
static SHARP_FONT: &[u8] = include_bytes!("../assets/material-symbols/Sharp.ttf");

/// Glyph atlases holding each style's font, see [`MaterialSymbolStyle::mark_font_in_use`].
static FONT_IN_USE: [std::sync::atomic::AtomicUsize; MaterialSymbolStyle::COUNT] = [
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
];
/// Symbols the engine's own components draw (alerts, menus, rating, window
/// controls, toolbar overflow, the empty state, copy button,
/// diff view, chat and dictation). `iron icons` adds them to every app subset.
pub const ENGINE_SYMBOLS: &[&str] = &[
    "arrow_downward",
    "arrow_left",
    "arrow_right",
    "audio_file",
    "check",
    "check_circle",
    "close",
    "code",
    "content_copy",
    "crop_square",
    "delete",
    "description",
    "done",
    "done_all",
    "download",
    "draft",
    "error",
    "filter_none",
    "folder_zip",
    "image",
    "inbox",
    "info",
    "keyboard_arrow_down",
    "keyboard_arrow_up",
    "mic",
    "minimize",
    "more_vert",
    "movie",
    "open_in_new",
    "picture_as_pdf",
    "refresh",
    "reply",
    "schedule",
    "select_all",
    "slideshow",
    "star",
    "stop",
    "table_chart",
    "vertical_split",
    "view_agenda",
    "warning",
];
impl MaterialSymbolStyle {
    /// Number of styles: the length of every per-style table.
    pub const COUNT: usize = 3;
    /// All styles.
    pub const ALL: [Self; Self::COUNT] = [Self::Outlined, Self::Rounded, Self::Sharp];
    /// Position of this style in the per-style tables, `0..COUNT`.
    pub const fn index(self) -> usize {
        match self {
            Self::Outlined => 0,
            Self::Rounded => 1,
            Self::Sharp => 2,
        }
    }
    /// Lower-case name (`outlined`, `rounded`, `sharp`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outlined => "outlined",
            Self::Rounded => "rounded",
            Self::Sharp => "sharp",
        }
    }
    fn registered(self) -> &'static std::sync::OnceLock<&'static [u8]> {
        match self {
            Self::Outlined => &REGISTERED_OUTLINED,
            Self::Rounded => &REGISTERED_ROUNDED,
            Self::Sharp => &REGISTERED_SHARP,
        }
    }
    /// Registers the app's own font for this style, usually the subset made
    /// by `iron icons` (`include_bytes!("../assets/icons/material-symbols-subset-outlined.ttf")`).
    /// Call it at startup, before the first frame; it then wins over the
    /// embedded font of the `symbols-*` feature, which the app can leave off.
    /// While a glyph atlas holds the style's font, a late call returns
    /// [`RegisterFontError::AlreadyInUse`] instead of being ignored.
    pub fn register_font(self, bytes: &'static [u8]) -> Result<(), RegisterFontError> {
        let magic = bytes.get(..4);
        if magic != Some(&[0, 1, 0, 0]) && magic != Some(b"true") {
            return Err(RegisterFontError::NotTrueType);
        }
        if self.registered_font().is_none()
            && FONT_IN_USE
                .get(self.index())
                .is_some_and(|users| users.load(std::sync::atomic::Ordering::Acquire) > 0)
        {
            return Err(RegisterFontError::AlreadyInUse);
        }
        self.registered()
            .set(bytes)
            .map_err(|_| RegisterFontError::AlreadyRegistered)
    }
    /// Called by a glyph atlas when it first reads this style's font. While
    /// any atlas holds the font, [`Self::register_font`] answers
    /// [`RegisterFontError::AlreadyInUse`] instead of succeeding without
    /// effect on that atlas. Pair with [`Self::release_font_in_use`].
    #[doc(hidden)]
    pub fn mark_font_in_use(self) {
        if let Some(users) = FONT_IN_USE.get(self.index()) {
            users.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
    }
    /// Called when an atlas that marked the font is dropped.
    #[doc(hidden)]
    pub fn release_font_in_use(self) {
        if let Some(users) = FONT_IN_USE.get(self.index()) {
            let mut now = users.load(std::sync::atomic::Ordering::Acquire);
            while now > 0 {
                match users.compare_exchange_weak(
                    now,
                    now - 1,
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Acquire,
                ) {
                    Ok(_) => break,
                    Err(seen) => now = seen,
                }
            }
        }
    }
    /// The font registered with [`Self::register_font`], if any.
    pub fn registered_font(self) -> Option<&'static [u8]> {
        self.registered().get().copied()
    }
    /// Whether this style has a font (registered or embedded by its feature).
    pub fn is_available(self) -> bool {
        !self.font_data().is_empty()
    }
    /// Font bytes for this style, or None when it has none.
    pub fn try_font_data(self) -> Option<&'static [u8]> {
        self.is_available().then(|| self.font_data())
    }
    /// Font bytes for this style: the registered font, else the embedded
    /// full font; empty when there is neither.
    pub fn font_data(self) -> &'static [u8] {
        self.registered_font()
            .unwrap_or_else(|| self.builtin_font_data())
    }
    /// The full font embedded by the style's `symbols-*` feature; empty when
    /// the feature is disabled.
    pub fn builtin_font_data(self) -> &'static [u8] {
        match self {
            Self::Outlined => {
                #[cfg(feature = "symbols-outlined")]
                {
                    OUTLINED_FONT
                }
                #[cfg(not(feature = "symbols-outlined"))]
                {
                    &[]
                }
            }
            Self::Rounded => {
                #[cfg(feature = "symbols-rounded")]
                {
                    ROUNDED_FONT
                }
                #[cfg(not(feature = "symbols-rounded"))]
                {
                    &[]
                }
            }
            Self::Sharp => {
                #[cfg(feature = "symbols-sharp")]
                {
                    SHARP_FONT
                }
                #[cfg(not(feature = "symbols-sharp"))]
                {
                    &[]
                }
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// A Material Symbol, identified by name and codepoint.
pub struct MaterialSymbol {
    /// Snake-case name of the symbol.
    pub name: &'static str,
    /// Unicode codepoint of the symbol in the font.
    pub codepoint: char,
}
/// Catalog of all official symbols, sorted by name.
pub static MATERIAL_SYMBOLS: &[MaterialSymbol] = &[
/*ENTRIES*/
];
/// Finds a symbol by name using binary search over the sorted catalog.
pub fn find_symbol(name: &str) -> Option<&'static MaterialSymbol> {
    MATERIAL_SYMBOLS
        .binary_search_by_key(&name, |symbol| symbol.name)
        .ok()
        .and_then(|i| MATERIAL_SYMBOLS.get(i))
}

#[cfg(test)]
mod tests {
    use super::MaterialSymbolStyle;

    /// Every index in `0..COUNT` belongs to exactly one style, and COUNT is
    /// the number of styles in `ALL`.
    #[test]
    fn count_is_the_number_of_variants() {
        assert_eq!(MaterialSymbolStyle::COUNT, MaterialSymbolStyle::ALL.len());
        let mut hits = [0_usize; MaterialSymbolStyle::COUNT];
        for style in MaterialSymbolStyle::ALL {
            if let Some(count) = hits.get_mut(style.index()) {
                *count += 1;
            }
        }
        assert!(
            hits.iter().all(|&count| count == 1),
            "hits per index: {hits:?}"
        );
    }
}

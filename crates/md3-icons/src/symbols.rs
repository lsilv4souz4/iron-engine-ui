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
    MaterialSymbol {
        name: "10k",
        codepoint: '\u{e951}',
    },
    MaterialSymbol {
        name: "10mp",
        codepoint: '\u{e952}',
    },
    MaterialSymbol {
        name: "11mp",
        codepoint: '\u{e953}',
    },
    MaterialSymbol {
        name: "123",
        codepoint: '\u{eb8d}',
    },
    MaterialSymbol {
        name: "12mp",
        codepoint: '\u{e954}',
    },
    MaterialSymbol {
        name: "13mp",
        codepoint: '\u{e955}',
    },
    MaterialSymbol {
        name: "14mp",
        codepoint: '\u{e956}',
    },
    MaterialSymbol {
        name: "15mp",
        codepoint: '\u{e957}',
    },
    MaterialSymbol {
        name: "16mp",
        codepoint: '\u{e958}',
    },
    MaterialSymbol {
        name: "17mp",
        codepoint: '\u{e959}',
    },
    MaterialSymbol {
        name: "18_up_rating",
        codepoint: '\u{f8fd}',
    },
    MaterialSymbol {
        name: "18mp",
        codepoint: '\u{e95a}',
    },
    MaterialSymbol {
        name: "19mp",
        codepoint: '\u{e95b}',
    },
    MaterialSymbol {
        name: "1k",
        codepoint: '\u{e95c}',
    },
    MaterialSymbol {
        name: "1k_plus",
        codepoint: '\u{e95d}',
    },
    MaterialSymbol {
        name: "1x_mobiledata",
        codepoint: '\u{efcd}',
    },
    MaterialSymbol {
        name: "1x_mobiledata_badge",
        codepoint: '\u{f7f1}',
    },
    MaterialSymbol {
        name: "20mp",
        codepoint: '\u{e95e}',
    },
    MaterialSymbol {
        name: "21mp",
        codepoint: '\u{e95f}',
    },
    MaterialSymbol {
        name: "22mp",
        codepoint: '\u{e960}',
    },
    MaterialSymbol {
        name: "23mp",
        codepoint: '\u{e961}',
    },
    MaterialSymbol {
        name: "24fps_select",
        codepoint: '\u{f3f2}',
    },
    MaterialSymbol {
        name: "24mp",
        codepoint: '\u{e962}',
    },
    MaterialSymbol {
        name: "2d",
        codepoint: '\u{ef37}',
    },
    MaterialSymbol {
        name: "2d_2",
        codepoint: '\u{fff0e}',
    },
    MaterialSymbol {
        name: "2k",
        codepoint: '\u{e963}',
    },
    MaterialSymbol {
        name: "2k_plus",
        codepoint: '\u{e964}',
    },
    MaterialSymbol {
        name: "2mp",
        codepoint: '\u{e965}',
    },
    MaterialSymbol {
        name: "30fps",
        codepoint: '\u{efce}',
    },
    MaterialSymbol {
        name: "30fps_select",
        codepoint: '\u{efcf}',
    },
    MaterialSymbol {
        name: "360",
        codepoint: '\u{e577}',
    },
    MaterialSymbol {
        name: "3d",
        codepoint: '\u{ed38}',
    },
    MaterialSymbol {
        name: "3d_2",
        codepoint: '\u{fff0f}',
    },
    MaterialSymbol {
        name: "3d_rotation",
        codepoint: '\u{e84d}',
    },
    MaterialSymbol {
        name: "3g_mobiledata",
        codepoint: '\u{efd0}',
    },
    MaterialSymbol {
        name: "3g_mobiledata_badge",
        codepoint: '\u{f7f0}',
    },
    MaterialSymbol {
        name: "3k",
        codepoint: '\u{e966}',
    },
    MaterialSymbol {
        name: "3k_plus",
        codepoint: '\u{e967}',
    },
    MaterialSymbol {
        name: "3mp",
        codepoint: '\u{e968}',
    },
    MaterialSymbol {
        name: "3p",
        codepoint: '\u{efd1}',
    },
    MaterialSymbol {
        name: "4g_mobiledata",
        codepoint: '\u{efd2}',
    },
    MaterialSymbol {
        name: "4g_mobiledata_badge",
        codepoint: '\u{f7ef}',
    },
    MaterialSymbol {
        name: "4g_plus_mobiledata",
        codepoint: '\u{efd3}',
    },
    MaterialSymbol {
        name: "4k",
        codepoint: '\u{e072}',
    },
    MaterialSymbol {
        name: "4k_plus",
        codepoint: '\u{e969}',
    },
    MaterialSymbol {
        name: "4mp",
        codepoint: '\u{e96a}',
    },
    MaterialSymbol {
        name: "50mp",
        codepoint: '\u{f6f3}',
    },
    MaterialSymbol {
        name: "5g",
        codepoint: '\u{ef38}',
    },
    MaterialSymbol {
        name: "5g_mobiledata_badge",
        codepoint: '\u{f7ee}',
    },
    MaterialSymbol {
        name: "5k",
        codepoint: '\u{e96b}',
    },
    MaterialSymbol {
        name: "5k_plus",
        codepoint: '\u{e96c}',
    },
    MaterialSymbol {
        name: "5mp",
        codepoint: '\u{e96d}',
    },
    MaterialSymbol {
        name: "60fps",
        codepoint: '\u{efd4}',
    },
    MaterialSymbol {
        name: "60fps_select",
        codepoint: '\u{efd5}',
    },
    MaterialSymbol {
        name: "6_ft_apart",
        codepoint: '\u{f21e}',
    },
    MaterialSymbol {
        name: "6k",
        codepoint: '\u{e96e}',
    },
    MaterialSymbol {
        name: "6k_plus",
        codepoint: '\u{e96f}',
    },
    MaterialSymbol {
        name: "6mp",
        codepoint: '\u{e970}',
    },
    MaterialSymbol {
        name: "7k",
        codepoint: '\u{e971}',
    },
    MaterialSymbol {
        name: "7k_plus",
        codepoint: '\u{e972}',
    },
    MaterialSymbol {
        name: "7mp",
        codepoint: '\u{e973}',
    },
    MaterialSymbol {
        name: "8k",
        codepoint: '\u{e974}',
    },
    MaterialSymbol {
        name: "8k_plus",
        codepoint: '\u{e975}',
    },
    MaterialSymbol {
        name: "8mp",
        codepoint: '\u{e976}',
    },
    MaterialSymbol {
        name: "9k",
        codepoint: '\u{e977}',
    },
    MaterialSymbol {
        name: "9k_plus",
        codepoint: '\u{e978}',
    },
    MaterialSymbol {
        name: "9mp",
        codepoint: '\u{e979}',
    },
    MaterialSymbol {
        name: "abc",
        codepoint: '\u{eb94}',
    },
    MaterialSymbol {
        name: "ac_unit",
        codepoint: '\u{eb3b}',
    },
    MaterialSymbol {
        name: "access_alarm",
        codepoint: '\u{e855}',
    },
    MaterialSymbol {
        name: "access_alarms",
        codepoint: '\u{e855}',
    },
    MaterialSymbol {
        name: "access_time",
        codepoint: '\u{efd6}',
    },
    MaterialSymbol {
        name: "access_time_filled",
        codepoint: '\u{efd6}',
    },
    MaterialSymbol {
        name: "accessibility",
        codepoint: '\u{e84e}',
    },
    MaterialSymbol {
        name: "accessibility_new",
        codepoint: '\u{e92c}',
    },
    MaterialSymbol {
        name: "accessible",
        codepoint: '\u{e914}',
    },
    MaterialSymbol {
        name: "accessible_forward",
        codepoint: '\u{e934}',
    },
    MaterialSymbol {
        name: "accessible_menu",
        codepoint: '\u{f34e}',
    },
    MaterialSymbol {
        name: "account_balance",
        codepoint: '\u{e84f}',
    },
    MaterialSymbol {
        name: "account_balance_wallet",
        codepoint: '\u{e850}',
    },
    MaterialSymbol {
        name: "account_box",
        codepoint: '\u{e851}',
    },
    MaterialSymbol {
        name: "account_child",
        codepoint: '\u{e852}',
    },
    MaterialSymbol {
        name: "account_child_invert",
        codepoint: '\u{e659}',
    },
    MaterialSymbol {
        name: "account_circle",
        codepoint: '\u{f20b}',
    },
    MaterialSymbol {
        name: "account_circle_filled",
        codepoint: '\u{f20b}',
    },
    MaterialSymbol {
        name: "account_circle_off",
        codepoint: '\u{f7b3}',
    },
    MaterialSymbol {
        name: "account_tree",
        codepoint: '\u{e97a}',
    },
    MaterialSymbol {
        name: "action_key",
        codepoint: '\u{f502}',
    },
    MaterialSymbol {
        name: "activity_zone",
        codepoint: '\u{e1e6}',
    },
    MaterialSymbol {
        name: "acupuncture",
        codepoint: '\u{f2c4}',
    },
    MaterialSymbol {
        name: "acute",
        codepoint: '\u{e4cb}',
    },
    MaterialSymbol {
        name: "ad",
        codepoint: '\u{e65a}',
    },
    MaterialSymbol {
        name: "ad_group",
        codepoint: '\u{e65b}',
    },
    MaterialSymbol {
        name: "ad_group_off",
        codepoint: '\u{eae5}',
    },
    MaterialSymbol {
        name: "ad_off",
        codepoint: '\u{f7b2}',
    },
    MaterialSymbol {
        name: "ad_units",
        codepoint: '\u{f2eb}',
    },
    MaterialSymbol {
        name: "adaptive_audio_mic",
        codepoint: '\u{f4cc}',
    },
    MaterialSymbol {
        name: "adaptive_audio_mic_off",
        codepoint: '\u{f4cb}',
    },
    MaterialSymbol {
        name: "adb",
        codepoint: '\u{e60e}',
    },
    MaterialSymbol {
        name: "add",
        codepoint: '\u{e145}',
    },
    MaterialSymbol {
        name: "add_2",
        codepoint: '\u{f3dd}',
    },
    MaterialSymbol {
        name: "add_a_photo",
        codepoint: '\u{e439}',
    },
    MaterialSymbol {
        name: "add_ad",
        codepoint: '\u{e72a}',
    },
    MaterialSymbol {
        name: "add_alarm",
        codepoint: '\u{e856}',
    },
    MaterialSymbol {
        name: "add_alert",
        codepoint: '\u{e003}',
    },
    MaterialSymbol {
        name: "add_box",
        codepoint: '\u{e146}',
    },
    MaterialSymbol {
        name: "add_business",
        codepoint: '\u{e729}',
    },
    MaterialSymbol {
        name: "add_call",
        codepoint: '\u{f0b7}',
    },
    MaterialSymbol {
        name: "add_card",
        codepoint: '\u{eb86}',
    },
    MaterialSymbol {
        name: "add_chart",
        codepoint: '\u{ef3c}',
    },
    MaterialSymbol {
        name: "add_circle",
        codepoint: '\u{e990}',
    },
    MaterialSymbol {
        name: "add_circle_outline",
        codepoint: '\u{e990}',
    },
    MaterialSymbol {
        name: "add_column_left",
        codepoint: '\u{f425}',
    },
    MaterialSymbol {
        name: "add_column_right",
        codepoint: '\u{f424}',
    },
    MaterialSymbol {
        name: "add_comment",
        codepoint: '\u{e266}',
    },
    MaterialSymbol {
        name: "add_diamond",
        codepoint: '\u{f49c}',
    },
    MaterialSymbol {
        name: "add_home",
        codepoint: '\u{f8eb}',
    },
    MaterialSymbol {
        name: "add_home_work",
        codepoint: '\u{f8ed}',
    },
    MaterialSymbol {
        name: "add_ic_call",
        codepoint: '\u{f0b7}',
    },
    MaterialSymbol {
        name: "add_link",
        codepoint: '\u{e178}',
    },
    MaterialSymbol {
        name: "add_location",
        codepoint: '\u{e567}',
    },
    MaterialSymbol {
        name: "add_location_alt",
        codepoint: '\u{ef3a}',
    },
    MaterialSymbol {
        name: "add_moderator",
        codepoint: '\u{e97d}',
    },
    MaterialSymbol {
        name: "add_notes",
        codepoint: '\u{e091}',
    },
    MaterialSymbol {
        name: "add_photo_alternate",
        codepoint: '\u{e43e}',
    },
    MaterialSymbol {
        name: "add_reaction",
        codepoint: '\u{e1d3}',
    },
    MaterialSymbol {
        name: "add_road",
        codepoint: '\u{ef3b}',
    },
    MaterialSymbol {
        name: "add_row_above",
        codepoint: '\u{f423}',
    },
    MaterialSymbol {
        name: "add_row_below",
        codepoint: '\u{f422}',
    },
    MaterialSymbol {
        name: "add_shopping_cart",
        codepoint: '\u{e854}',
    },
    MaterialSymbol {
        name: "add_task",
        codepoint: '\u{f23a}',
    },
    MaterialSymbol {
        name: "add_to_drive",
        codepoint: '\u{e65c}',
    },
    MaterialSymbol {
        name: "add_to_home_screen",
        codepoint: '\u{f2b9}',
    },
    MaterialSymbol {
        name: "add_to_photos",
        codepoint: '\u{e39d}',
    },
    MaterialSymbol {
        name: "add_to_queue",
        codepoint: '\u{e05c}',
    },
    MaterialSymbol {
        name: "add_triangle",
        codepoint: '\u{f48e}',
    },
    MaterialSymbol {
        name: "addchart",
        codepoint: '\u{ef3c}',
    },
    MaterialSymbol {
        name: "adf_scanner",
        codepoint: '\u{eada}',
    },
    MaterialSymbol {
        name: "adjust",
        codepoint: '\u{e39e}',
    },
    MaterialSymbol {
        name: "admin_meds",
        codepoint: '\u{e48d}',
    },
    MaterialSymbol {
        name: "admin_panel_settings",
        codepoint: '\u{ef3d}',
    },
    MaterialSymbol {
        name: "ads_click",
        codepoint: '\u{e762}',
    },
    MaterialSymbol {
        name: "agender",
        codepoint: '\u{f888}',
    },
    MaterialSymbol {
        name: "agriculture",
        codepoint: '\u{ea79}',
    },
    MaterialSymbol {
        name: "air",
        codepoint: '\u{efd8}',
    },
    MaterialSymbol {
        name: "air_freshener",
        codepoint: '\u{e2ca}',
    },
    MaterialSymbol {
        name: "air_purifier",
        codepoint: '\u{e97e}',
    },
    MaterialSymbol {
        name: "air_purifier_gen",
        codepoint: '\u{e829}',
    },
    MaterialSymbol {
        name: "airline_seat_flat",
        codepoint: '\u{e630}',
    },
    MaterialSymbol {
        name: "airline_seat_flat_angled",
        codepoint: '\u{e631}',
    },
    MaterialSymbol {
        name: "airline_seat_individual_suite",
        codepoint: '\u{e632}',
    },
    MaterialSymbol {
        name: "airline_seat_legroom_extra",
        codepoint: '\u{e633}',
    },
    MaterialSymbol {
        name: "airline_seat_legroom_normal",
        codepoint: '\u{e634}',
    },
    MaterialSymbol {
        name: "airline_seat_legroom_reduced",
        codepoint: '\u{e635}',
    },
    MaterialSymbol {
        name: "airline_seat_recline_extra",
        codepoint: '\u{e636}',
    },
    MaterialSymbol {
        name: "airline_seat_recline_normal",
        codepoint: '\u{e637}',
    },
    MaterialSymbol {
        name: "airline_stops",
        codepoint: '\u{e7d0}',
    },
    MaterialSymbol {
        name: "airlines",
        codepoint: '\u{e7ca}',
    },
    MaterialSymbol {
        name: "airplane_ticket",
        codepoint: '\u{efd9}',
    },
    MaterialSymbol {
        name: "airplanemode_active",
        codepoint: '\u{e53d}',
    },
    MaterialSymbol {
        name: "airplanemode_inactive",
        codepoint: '\u{e194}',
    },
    MaterialSymbol {
        name: "airplay",
        codepoint: '\u{e055}',
    },
    MaterialSymbol {
        name: "airport_shuttle",
        codepoint: '\u{eb3c}',
    },
    MaterialSymbol {
        name: "airware",
        codepoint: '\u{f154}',
    },
    MaterialSymbol {
        name: "airwave",
        codepoint: '\u{f154}',
    },
    MaterialSymbol {
        name: "alarm",
        codepoint: '\u{e855}',
    },
    MaterialSymbol {
        name: "alarm_add",
        codepoint: '\u{e856}',
    },
    MaterialSymbol {
        name: "alarm_off",
        codepoint: '\u{e857}',
    },
    MaterialSymbol {
        name: "alarm_on",
        codepoint: '\u{e858}',
    },
    MaterialSymbol {
        name: "alarm_pause",
        codepoint: '\u{f35b}',
    },
    MaterialSymbol {
        name: "alarm_smart_wake",
        codepoint: '\u{f6b0}',
    },
    MaterialSymbol {
        name: "album",
        codepoint: '\u{e019}',
    },
    MaterialSymbol {
        name: "align_center",
        codepoint: '\u{e356}',
    },
    MaterialSymbol {
        name: "align_end",
        codepoint: '\u{f797}',
    },
    MaterialSymbol {
        name: "align_flex_center",
        codepoint: '\u{f796}',
    },
    MaterialSymbol {
        name: "align_flex_end",
        codepoint: '\u{f795}',
    },
    MaterialSymbol {
        name: "align_flex_start",
        codepoint: '\u{f794}',
    },
    MaterialSymbol {
        name: "align_horizontal_center",
        codepoint: '\u{e00f}',
    },
    MaterialSymbol {
        name: "align_horizontal_left",
        codepoint: '\u{e00d}',
    },
    MaterialSymbol {
        name: "align_horizontal_right",
        codepoint: '\u{e010}',
    },
    MaterialSymbol {
        name: "align_items_stretch",
        codepoint: '\u{f793}',
    },
    MaterialSymbol {
        name: "align_justify_center",
        codepoint: '\u{f792}',
    },
    MaterialSymbol {
        name: "align_justify_flex_end",
        codepoint: '\u{f791}',
    },
    MaterialSymbol {
        name: "align_justify_flex_start",
        codepoint: '\u{f790}',
    },
    MaterialSymbol {
        name: "align_justify_space_around",
        codepoint: '\u{f78f}',
    },
    MaterialSymbol {
        name: "align_justify_space_between",
        codepoint: '\u{f78e}',
    },
    MaterialSymbol {
        name: "align_justify_space_even",
        codepoint: '\u{f78d}',
    },
    MaterialSymbol {
        name: "align_justify_stretch",
        codepoint: '\u{f78c}',
    },
    MaterialSymbol {
        name: "align_self_stretch",
        codepoint: '\u{f78b}',
    },
    MaterialSymbol {
        name: "align_space_around",
        codepoint: '\u{f78a}',
    },
    MaterialSymbol {
        name: "align_space_between",
        codepoint: '\u{f789}',
    },
    MaterialSymbol {
        name: "align_space_even",
        codepoint: '\u{f788}',
    },
    MaterialSymbol {
        name: "align_start",
        codepoint: '\u{f787}',
    },
    MaterialSymbol {
        name: "align_stretch",
        codepoint: '\u{f786}',
    },
    MaterialSymbol {
        name: "align_vertical_bottom",
        codepoint: '\u{e015}',
    },
    MaterialSymbol {
        name: "align_vertical_center",
        codepoint: '\u{e011}',
    },
    MaterialSymbol {
        name: "align_vertical_top",
        codepoint: '\u{e00c}',
    },
    MaterialSymbol {
        name: "all_inbox",
        codepoint: '\u{e97f}',
    },
    MaterialSymbol {
        name: "all_inclusive",
        codepoint: '\u{eb3d}',
    },
    MaterialSymbol {
        name: "all_match",
        codepoint: '\u{e093}',
    },
    MaterialSymbol {
        name: "all_out",
        codepoint: '\u{e90b}',
    },
    MaterialSymbol {
        name: "allergies",
        codepoint: '\u{e094}',
    },
    MaterialSymbol {
        name: "allergy",
        codepoint: '\u{e64e}',
    },
    MaterialSymbol {
        name: "alt_route",
        codepoint: '\u{f184}',
    },
    MaterialSymbol {
        name: "alternate_email",
        codepoint: '\u{e0e6}',
    },
    MaterialSymbol {
        name: "altitude",
        codepoint: '\u{f873}',
    },
    MaterialSymbol {
        name: "ambient_screen",
        codepoint: '\u{f6c4}',
    },
    MaterialSymbol {
        name: "ambulance",
        codepoint: '\u{f803}',
    },
    MaterialSymbol {
        name: "amend",
        codepoint: '\u{f802}',
    },
    MaterialSymbol {
        name: "amp_stories",
        codepoint: '\u{ea13}',
    },
    MaterialSymbol {
        name: "analytics",
        codepoint: '\u{ef3e}',
    },
    MaterialSymbol {
        name: "anchor",
        codepoint: '\u{f1cd}',
    },
    MaterialSymbol {
        name: "android",
        codepoint: '\u{e859}',
    },
    MaterialSymbol {
        name: "android_cell_4_bar",
        codepoint: '\u{ef06}',
    },
    MaterialSymbol {
        name: "android_cell_4_bar_alert",
        codepoint: '\u{ef09}',
    },
    MaterialSymbol {
        name: "android_cell_4_bar_off",
        codepoint: '\u{ef08}',
    },
    MaterialSymbol {
        name: "android_cell_4_bar_plus",
        codepoint: '\u{ef07}',
    },
    MaterialSymbol {
        name: "android_cell_5_bar",
        codepoint: '\u{ef02}',
    },
    MaterialSymbol {
        name: "android_cell_5_bar_alert",
        codepoint: '\u{ef05}',
    },
    MaterialSymbol {
        name: "android_cell_5_bar_off",
        codepoint: '\u{ef04}',
    },
    MaterialSymbol {
        name: "android_cell_5_bar_plus",
        codepoint: '\u{ef03}',
    },
    MaterialSymbol {
        name: "android_cell_dual_4_bar",
        codepoint: '\u{ef0d}',
    },
    MaterialSymbol {
        name: "android_cell_dual_4_bar_alert",
        codepoint: '\u{ef0f}',
    },
    MaterialSymbol {
        name: "android_cell_dual_4_bar_plus",
        codepoint: '\u{ef0e}',
    },
    MaterialSymbol {
        name: "android_cell_dual_5_bar",
        codepoint: '\u{ef0a}',
    },
    MaterialSymbol {
        name: "android_cell_dual_5_bar_alert",
        codepoint: '\u{ef0c}',
    },
    MaterialSymbol {
        name: "android_cell_dual_5_bar_plus",
        codepoint: '\u{ef0b}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar",
        codepoint: '\u{ef16}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar_alert",
        codepoint: '\u{ef1b}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar_lock",
        codepoint: '\u{ef1a}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar_off",
        codepoint: '\u{ef19}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar_plus",
        codepoint: '\u{ef18}',
    },
    MaterialSymbol {
        name: "android_wifi_3_bar_question",
        codepoint: '\u{ef17}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar",
        codepoint: '\u{ef10}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar_alert",
        codepoint: '\u{ef15}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar_lock",
        codepoint: '\u{ef14}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar_off",
        codepoint: '\u{ef13}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar_plus",
        codepoint: '\u{ef12}',
    },
    MaterialSymbol {
        name: "android_wifi_4_bar_question",
        codepoint: '\u{ef11}',
    },
    MaterialSymbol {
        name: "animated_images",
        codepoint: '\u{f49a}',
    },
    MaterialSymbol {
        name: "animation",
        codepoint: '\u{e71c}',
    },
    MaterialSymbol {
        name: "announcement",
        codepoint: '\u{e87f}',
    },
    MaterialSymbol {
        name: "antigravity",
        codepoint: '\u{fffd2}',
    },
    MaterialSymbol {
        name: "aod",
        codepoint: '\u{f2e6}',
    },
    MaterialSymbol {
        name: "aod_tablet",
        codepoint: '\u{f89f}',
    },
    MaterialSymbol {
        name: "aod_watch",
        codepoint: '\u{f6ac}',
    },
    MaterialSymbol {
        name: "apartment",
        codepoint: '\u{ea40}',
    },
    MaterialSymbol {
        name: "api",
        codepoint: '\u{f1b7}',
    },
    MaterialSymbol {
        name: "apk_document",
        codepoint: '\u{f88e}',
    },
    MaterialSymbol {
        name: "apk_install",
        codepoint: '\u{f88f}',
    },
    MaterialSymbol {
        name: "app_badging",
        codepoint: '\u{f72f}',
    },
    MaterialSymbol {
        name: "app_blocking",
        codepoint: '\u{f2e5}',
    },
    MaterialSymbol {
        name: "app_promo",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "app_registration",
        codepoint: '\u{ef40}',
    },
    MaterialSymbol {
        name: "app_settings_alt",
        codepoint: '\u{f2d9}',
    },
    MaterialSymbol {
        name: "app_shortcut",
        codepoint: '\u{f2df}',
    },
    MaterialSymbol {
        name: "apparel",
        codepoint: '\u{ef7b}',
    },
    MaterialSymbol {
        name: "approval",
        codepoint: '\u{e982}',
    },
    MaterialSymbol {
        name: "approval_delegation",
        codepoint: '\u{f84a}',
    },
    MaterialSymbol {
        name: "approval_delegation_off",
        codepoint: '\u{f2c5}',
    },
    MaterialSymbol {
        name: "apps",
        codepoint: '\u{e5c3}',
    },
    MaterialSymbol {
        name: "apps_outage",
        codepoint: '\u{e7cc}',
    },
    MaterialSymbol {
        name: "apps_plus",
        codepoint: '\u{ffea7}',
    },
    MaterialSymbol {
        name: "aq",
        codepoint: '\u{f55a}',
    },
    MaterialSymbol {
        name: "aq_indoor",
        codepoint: '\u{f55b}',
    },
    MaterialSymbol {
        name: "ar_on_you",
        codepoint: '\u{ef7c}',
    },
    MaterialSymbol {
        name: "ar_stickers",
        codepoint: '\u{e983}',
    },
    MaterialSymbol {
        name: "architecture",
        codepoint: '\u{ea3b}',
    },
    MaterialSymbol {
        name: "archive",
        codepoint: '\u{e149}',
    },
    MaterialSymbol {
        name: "area_chart",
        codepoint: '\u{e770}',
    },
    MaterialSymbol {
        name: "arming_countdown",
        codepoint: '\u{e78a}',
    },
    MaterialSymbol {
        name: "arrow_and_edge",
        codepoint: '\u{f5d7}',
    },
    MaterialSymbol {
        name: "arrow_back",
        codepoint: '\u{e5c4}',
    },
    MaterialSymbol {
        name: "arrow_back_2",
        codepoint: '\u{f43a}',
    },
    MaterialSymbol {
        name: "arrow_back_ios",
        codepoint: '\u{e5e0}',
    },
    MaterialSymbol {
        name: "arrow_back_ios_new",
        codepoint: '\u{e2ea}',
    },
    MaterialSymbol {
        name: "arrow_circle_down",
        codepoint: '\u{f181}',
    },
    MaterialSymbol {
        name: "arrow_circle_left",
        codepoint: '\u{eaa7}',
    },
    MaterialSymbol {
        name: "arrow_circle_right",
        codepoint: '\u{eaaa}',
    },
    MaterialSymbol {
        name: "arrow_circle_up",
        codepoint: '\u{f182}',
    },
    MaterialSymbol {
        name: "arrow_cool_down",
        codepoint: '\u{f4b6}',
    },
    MaterialSymbol {
        name: "arrow_downward",
        codepoint: '\u{e5db}',
    },
    MaterialSymbol {
        name: "arrow_downward_alt",
        codepoint: '\u{e984}',
    },
    MaterialSymbol {
        name: "arrow_drop_down",
        codepoint: '\u{e5c5}',
    },
    MaterialSymbol {
        name: "arrow_drop_down_circle",
        codepoint: '\u{e5c6}',
    },
    MaterialSymbol {
        name: "arrow_drop_up",
        codepoint: '\u{e5c7}',
    },
    MaterialSymbol {
        name: "arrow_forward",
        codepoint: '\u{e5c8}',
    },
    MaterialSymbol {
        name: "arrow_forward_ios",
        codepoint: '\u{e5e1}',
    },
    MaterialSymbol {
        name: "arrow_insert",
        codepoint: '\u{f837}',
    },
    MaterialSymbol {
        name: "arrow_left",
        codepoint: '\u{e5de}',
    },
    MaterialSymbol {
        name: "arrow_left_alt",
        codepoint: '\u{ef7d}',
    },
    MaterialSymbol {
        name: "arrow_menu_close",
        codepoint: '\u{f3d3}',
    },
    MaterialSymbol {
        name: "arrow_menu_open",
        codepoint: '\u{f3d2}',
    },
    MaterialSymbol {
        name: "arrow_or_edge",
        codepoint: '\u{f5d6}',
    },
    MaterialSymbol {
        name: "arrow_outward",
        codepoint: '\u{f8ce}',
    },
    MaterialSymbol {
        name: "arrow_range",
        codepoint: '\u{f69b}',
    },
    MaterialSymbol {
        name: "arrow_right",
        codepoint: '\u{e5df}',
    },
    MaterialSymbol {
        name: "arrow_right_alt",
        codepoint: '\u{e941}',
    },
    MaterialSymbol {
        name: "arrow_selector_tool",
        codepoint: '\u{f82f}',
    },
    MaterialSymbol {
        name: "arrow_shape_up",
        codepoint: '\u{eef6}',
    },
    MaterialSymbol {
        name: "arrow_shape_up_stack",
        codepoint: '\u{eef7}',
    },
    MaterialSymbol {
        name: "arrow_shape_up_stack_2",
        codepoint: '\u{eef8}',
    },
    MaterialSymbol {
        name: "arrow_split",
        codepoint: '\u{ea04}',
    },
    MaterialSymbol {
        name: "arrow_top_left",
        codepoint: '\u{f72e}',
    },
    MaterialSymbol {
        name: "arrow_top_right",
        codepoint: '\u{f72d}',
    },
    MaterialSymbol {
        name: "arrow_upload_progress",
        codepoint: '\u{f3f4}',
    },
    MaterialSymbol {
        name: "arrow_upload_ready",
        codepoint: '\u{f3f5}',
    },
    MaterialSymbol {
        name: "arrow_upward",
        codepoint: '\u{e5d8}',
    },
    MaterialSymbol {
        name: "arrow_upward_alt",
        codepoint: '\u{e986}',
    },
    MaterialSymbol {
        name: "arrow_warm_up",
        codepoint: '\u{f4b5}',
    },
    MaterialSymbol {
        name: "arrows_input",
        codepoint: '\u{f394}',
    },
    MaterialSymbol {
        name: "arrows_left_right_circle",
        codepoint: '\u{eee4}',
    },
    MaterialSymbol {
        name: "arrows_more_down",
        codepoint: '\u{f8ab}',
    },
    MaterialSymbol {
        name: "arrows_more_up",
        codepoint: '\u{f8ac}',
    },
    MaterialSymbol {
        name: "arrows_output",
        codepoint: '\u{f393}',
    },
    MaterialSymbol {
        name: "arrows_outward",
        codepoint: '\u{f72c}',
    },
    MaterialSymbol {
        name: "arrows_up_down_circle",
        codepoint: '\u{eee3}',
    },
    MaterialSymbol {
        name: "art_track",
        codepoint: '\u{e060}',
    },
    MaterialSymbol {
        name: "article",
        codepoint: '\u{ef42}',
    },
    MaterialSymbol {
        name: "article_person",
        codepoint: '\u{f368}',
    },
    MaterialSymbol {
        name: "article_shortcut",
        codepoint: '\u{f587}',
    },
    MaterialSymbol {
        name: "artist",
        codepoint: '\u{e01a}',
    },
    MaterialSymbol {
        name: "aspect_ratio",
        codepoint: '\u{e85b}',
    },
    MaterialSymbol {
        name: "assessment",
        codepoint: '\u{f0cc}',
    },
    MaterialSymbol {
        name: "assignment",
        codepoint: '\u{e85d}',
    },
    MaterialSymbol {
        name: "assignment_add",
        codepoint: '\u{f848}',
    },
    MaterialSymbol {
        name: "assignment_globe",
        codepoint: '\u{eeec}',
    },
    MaterialSymbol {
        name: "assignment_ind",
        codepoint: '\u{e85e}',
    },
    MaterialSymbol {
        name: "assignment_late",
        codepoint: '\u{e85f}',
    },
    MaterialSymbol {
        name: "assignment_return",
        codepoint: '\u{e860}',
    },
    MaterialSymbol {
        name: "assignment_returned",
        codepoint: '\u{e861}',
    },
    MaterialSymbol {
        name: "assignment_turned_in",
        codepoint: '\u{e862}',
    },
    MaterialSymbol {
        name: "assist_walker",
        codepoint: '\u{f8d5}',
    },
    MaterialSymbol {
        name: "assistant",
        codepoint: '\u{e39f}',
    },
    MaterialSymbol {
        name: "assistant_device",
        codepoint: '\u{e987}',
    },
    MaterialSymbol {
        name: "assistant_direction",
        codepoint: '\u{e988}',
    },
    MaterialSymbol {
        name: "assistant_navigation",
        codepoint: '\u{e989}',
    },
    MaterialSymbol {
        name: "assistant_on_hub",
        codepoint: '\u{f6c1}',
    },
    MaterialSymbol {
        name: "assistant_photo",
        codepoint: '\u{f0c6}',
    },
    MaterialSymbol {
        name: "assured_workload",
        codepoint: '\u{eb6f}',
    },
    MaterialSymbol {
        name: "asterisk",
        codepoint: '\u{f525}',
    },
    MaterialSymbol {
        name: "astrophotography_auto",
        codepoint: '\u{f1d9}',
    },
    MaterialSymbol {
        name: "astrophotography_off",
        codepoint: '\u{f1da}',
    },
    MaterialSymbol {
        name: "atm",
        codepoint: '\u{e573}',
    },
    MaterialSymbol {
        name: "atr",
        codepoint: '\u{ebc7}',
    },
    MaterialSymbol {
        name: "attach_email",
        codepoint: '\u{ea5e}',
    },
    MaterialSymbol {
        name: "attach_file",
        codepoint: '\u{e226}',
    },
    MaterialSymbol {
        name: "attach_file_add",
        codepoint: '\u{f841}',
    },
    MaterialSymbol {
        name: "attach_file_off",
        codepoint: '\u{f4d9}',
    },
    MaterialSymbol {
        name: "attach_money",
        codepoint: '\u{e227}',
    },
    MaterialSymbol {
        name: "attachment",
        codepoint: '\u{e2bc}',
    },
    MaterialSymbol {
        name: "attractions",
        codepoint: '\u{ea52}',
    },
    MaterialSymbol {
        name: "attribution",
        codepoint: '\u{efdb}',
    },
    MaterialSymbol {
        name: "audio_capture",
        codepoint: '\u{fff03}',
    },
    MaterialSymbol {
        name: "audio_description",
        codepoint: '\u{f58c}',
    },
    MaterialSymbol {
        name: "audio_file",
        codepoint: '\u{eb82}',
    },
    MaterialSymbol {
        name: "audio_video_receiver",
        codepoint: '\u{f5d3}',
    },
    MaterialSymbol {
        name: "audiotrack",
        codepoint: '\u{e405}',
    },
    MaterialSymbol {
        name: "auto_activity_zone",
        codepoint: '\u{f8ad}',
    },
    MaterialSymbol {
        name: "auto_awesome",
        codepoint: '\u{e65f}',
    },
    MaterialSymbol {
        name: "auto_awesome_mosaic",
        codepoint: '\u{e660}',
    },
    MaterialSymbol {
        name: "auto_awesome_motion",
        codepoint: '\u{e661}',
    },
    MaterialSymbol {
        name: "auto_delete",
        codepoint: '\u{ea4c}',
    },
    MaterialSymbol {
        name: "auto_detect_voice",
        codepoint: '\u{f83e}',
    },
    MaterialSymbol {
        name: "auto_draw_solid",
        codepoint: '\u{e98a}',
    },
    MaterialSymbol {
        name: "auto_fix",
        codepoint: '\u{e663}',
    },
    MaterialSymbol {
        name: "auto_fix_high",
        codepoint: '\u{e663}',
    },
    MaterialSymbol {
        name: "auto_fix_normal",
        codepoint: '\u{e664}',
    },
    MaterialSymbol {
        name: "auto_fix_off",
        codepoint: '\u{e665}',
    },
    MaterialSymbol {
        name: "auto_graph",
        codepoint: '\u{e4fb}',
    },
    MaterialSymbol {
        name: "auto_label",
        codepoint: '\u{f6be}',
    },
    MaterialSymbol {
        name: "auto_meeting_room",
        codepoint: '\u{f6bf}',
    },
    MaterialSymbol {
        name: "auto_mode",
        codepoint: '\u{ec20}',
    },
    MaterialSymbol {
        name: "auto_read_pause",
        codepoint: '\u{f219}',
    },
    MaterialSymbol {
        name: "auto_read_play",
        codepoint: '\u{f216}',
    },
    MaterialSymbol {
        name: "auto_schedule",
        codepoint: '\u{e214}',
    },
    MaterialSymbol {
        name: "auto_stories",
        codepoint: '\u{e666}',
    },
    MaterialSymbol {
        name: "auto_stories_off",
        codepoint: '\u{f267}',
    },
    MaterialSymbol {
        name: "auto_timer",
        codepoint: '\u{ef7f}',
    },
    MaterialSymbol {
        name: "auto_towing",
        codepoint: '\u{e71e}',
    },
    MaterialSymbol {
        name: "auto_transmission",
        codepoint: '\u{f53f}',
    },
    MaterialSymbol {
        name: "auto_videocam",
        codepoint: '\u{f6c0}',
    },
    MaterialSymbol {
        name: "autofps_select",
        codepoint: '\u{efdc}',
    },
    MaterialSymbol {
        name: "automation",
        codepoint: '\u{f421}',
    },
    MaterialSymbol {
        name: "autopause",
        codepoint: '\u{f6b6}',
    },
    MaterialSymbol {
        name: "autopay",
        codepoint: '\u{f84b}',
    },
    MaterialSymbol {
        name: "autoplay",
        codepoint: '\u{f6b5}',
    },
    MaterialSymbol {
        name: "autorenew",
        codepoint: '\u{e863}',
    },
    MaterialSymbol {
        name: "autostop",
        codepoint: '\u{f682}',
    },
    MaterialSymbol {
        name: "av1",
        codepoint: '\u{f4b0}',
    },
    MaterialSymbol {
        name: "av_timer",
        codepoint: '\u{e01b}',
    },
    MaterialSymbol {
        name: "avc",
        codepoint: '\u{f4af}',
    },
    MaterialSymbol {
        name: "avg_pace",
        codepoint: '\u{f6bb}',
    },
    MaterialSymbol {
        name: "avg_time",
        codepoint: '\u{f813}',
    },
    MaterialSymbol {
        name: "avocado_bean",
        codepoint: '\u{fffa7}',
    },
    MaterialSymbol {
        name: "award_meal",
        codepoint: '\u{f241}',
    },
    MaterialSymbol {
        name: "award_star",
        codepoint: '\u{f612}',
    },
    MaterialSymbol {
        name: "azm",
        codepoint: '\u{f6ec}',
    },
    MaterialSymbol {
        name: "b_circle",
        codepoint: '\u{eee2}',
    },
    MaterialSymbol {
        name: "baby_changing_station",
        codepoint: '\u{f19b}',
    },
    MaterialSymbol {
        name: "back_hand",
        codepoint: '\u{e764}',
    },
    MaterialSymbol {
        name: "back_to_tab",
        codepoint: '\u{f72b}',
    },
    MaterialSymbol {
        name: "background_dot_large",
        codepoint: '\u{f79e}',
    },
    MaterialSymbol {
        name: "background_dot_small",
        codepoint: '\u{f514}',
    },
    MaterialSymbol {
        name: "background_grid_small",
        codepoint: '\u{f79d}',
    },
    MaterialSymbol {
        name: "background_replace",
        codepoint: '\u{f20a}',
    },
    MaterialSymbol {
        name: "backlight_high",
        codepoint: '\u{f7ed}',
    },
    MaterialSymbol {
        name: "backlight_high_off",
        codepoint: '\u{f4ef}',
    },
    MaterialSymbol {
        name: "backlight_low",
        codepoint: '\u{f7ec}',
    },
    MaterialSymbol {
        name: "backpack",
        codepoint: '\u{f19c}',
    },
    MaterialSymbol {
        name: "backspace",
        codepoint: '\u{e14a}',
    },
    MaterialSymbol {
        name: "backup",
        codepoint: '\u{e864}',
    },
    MaterialSymbol {
        name: "backup_table",
        codepoint: '\u{ef43}',
    },
    MaterialSymbol {
        name: "badge",
        codepoint: '\u{ea67}',
    },
    MaterialSymbol {
        name: "badge_critical_battery",
        codepoint: '\u{f156}',
    },
    MaterialSymbol {
        name: "badminton",
        codepoint: '\u{f2a8}',
    },
    MaterialSymbol {
        name: "bakery_dining",
        codepoint: '\u{ea53}',
    },
    MaterialSymbol {
        name: "balance",
        codepoint: '\u{eaf6}',
    },
    MaterialSymbol {
        name: "balcony",
        codepoint: '\u{e58f}',
    },
    MaterialSymbol {
        name: "ballot",
        codepoint: '\u{e172}',
    },
    MaterialSymbol {
        name: "bar_chart",
        codepoint: '\u{e26b}',
    },
    MaterialSymbol {
        name: "bar_chart_4_bars",
        codepoint: '\u{f681}',
    },
    MaterialSymbol {
        name: "bar_chart_off",
        codepoint: '\u{f411}',
    },
    MaterialSymbol {
        name: "barcode",
        codepoint: '\u{e70b}',
    },
    MaterialSymbol {
        name: "barcode_reader",
        codepoint: '\u{f85c}',
    },
    MaterialSymbol {
        name: "barcode_scanner",
        codepoint: '\u{e70c}',
    },
    MaterialSymbol {
        name: "barefoot",
        codepoint: '\u{f871}',
    },
    MaterialSymbol {
        name: "batch_prediction",
        codepoint: '\u{f0f5}',
    },
    MaterialSymbol {
        name: "bath_bedrock",
        codepoint: '\u{f286}',
    },
    MaterialSymbol {
        name: "bath_outdoor",
        codepoint: '\u{f6fb}',
    },
    MaterialSymbol {
        name: "bath_private",
        codepoint: '\u{f6fa}',
    },
    MaterialSymbol {
        name: "bath_public_large",
        codepoint: '\u{f6f9}',
    },
    MaterialSymbol {
        name: "bath_soak",
        codepoint: '\u{f2a0}',
    },
    MaterialSymbol {
        name: "bathroom",
        codepoint: '\u{efdd}',
    },
    MaterialSymbol {
        name: "bathtub",
        codepoint: '\u{ea41}',
    },
    MaterialSymbol {
        name: "battery_0_bar",
        codepoint: '\u{ebdc}',
    },
    MaterialSymbol {
        name: "battery_1_bar",
        codepoint: '\u{f09c}',
    },
    MaterialSymbol {
        name: "battery_20",
        codepoint: '\u{f09c}',
    },
    MaterialSymbol {
        name: "battery_2_bar",
        codepoint: '\u{f09d}',
    },
    MaterialSymbol {
        name: "battery_30",
        codepoint: '\u{f09d}',
    },
    MaterialSymbol {
        name: "battery_3_bar",
        codepoint: '\u{f09e}',
    },
    MaterialSymbol {
        name: "battery_4_bar",
        codepoint: '\u{f09f}',
    },
    MaterialSymbol {
        name: "battery_50",
        codepoint: '\u{f09e}',
    },
    MaterialSymbol {
        name: "battery_5_bar",
        codepoint: '\u{f0a0}',
    },
    MaterialSymbol {
        name: "battery_60",
        codepoint: '\u{f09f}',
    },
    MaterialSymbol {
        name: "battery_6_bar",
        codepoint: '\u{f0a1}',
    },
    MaterialSymbol {
        name: "battery_80",
        codepoint: '\u{f0a0}',
    },
    MaterialSymbol {
        name: "battery_90",
        codepoint: '\u{f0a1}',
    },
    MaterialSymbol {
        name: "battery_alert",
        codepoint: '\u{e19c}',
    },
    MaterialSymbol {
        name: "battery_android_0",
        codepoint: '\u{f30d}',
    },
    MaterialSymbol {
        name: "battery_android_1",
        codepoint: '\u{f30c}',
    },
    MaterialSymbol {
        name: "battery_android_2",
        codepoint: '\u{f30b}',
    },
    MaterialSymbol {
        name: "battery_android_3",
        codepoint: '\u{f30a}',
    },
    MaterialSymbol {
        name: "battery_android_4",
        codepoint: '\u{f309}',
    },
    MaterialSymbol {
        name: "battery_android_5",
        codepoint: '\u{f308}',
    },
    MaterialSymbol {
        name: "battery_android_6",
        codepoint: '\u{f307}',
    },
    MaterialSymbol {
        name: "battery_android_alert",
        codepoint: '\u{f306}',
    },
    MaterialSymbol {
        name: "battery_android_bolt",
        codepoint: '\u{f305}',
    },
    MaterialSymbol {
        name: "battery_android_frame_1",
        codepoint: '\u{f257}',
    },
    MaterialSymbol {
        name: "battery_android_frame_2",
        codepoint: '\u{f256}',
    },
    MaterialSymbol {
        name: "battery_android_frame_3",
        codepoint: '\u{f255}',
    },
    MaterialSymbol {
        name: "battery_android_frame_4",
        codepoint: '\u{f254}',
    },
    MaterialSymbol {
        name: "battery_android_frame_5",
        codepoint: '\u{f253}',
    },
    MaterialSymbol {
        name: "battery_android_frame_6",
        codepoint: '\u{f252}',
    },
    MaterialSymbol {
        name: "battery_android_frame_alert",
        codepoint: '\u{f251}',
    },
    MaterialSymbol {
        name: "battery_android_frame_bolt",
        codepoint: '\u{f250}',
    },
    MaterialSymbol {
        name: "battery_android_frame_full",
        codepoint: '\u{f24f}',
    },
    MaterialSymbol {
        name: "battery_android_frame_plus",
        codepoint: '\u{f24e}',
    },
    MaterialSymbol {
        name: "battery_android_frame_question",
        codepoint: '\u{f24d}',
    },
    MaterialSymbol {
        name: "battery_android_frame_share",
        codepoint: '\u{f24c}',
    },
    MaterialSymbol {
        name: "battery_android_frame_shield",
        codepoint: '\u{f24b}',
    },
    MaterialSymbol {
        name: "battery_android_full",
        codepoint: '\u{f304}',
    },
    MaterialSymbol {
        name: "battery_android_plus",
        codepoint: '\u{f303}',
    },
    MaterialSymbol {
        name: "battery_android_question",
        codepoint: '\u{f302}',
    },
    MaterialSymbol {
        name: "battery_android_share",
        codepoint: '\u{f301}',
    },
    MaterialSymbol {
        name: "battery_android_shield",
        codepoint: '\u{f300}',
    },
    MaterialSymbol {
        name: "battery_change",
        codepoint: '\u{f7eb}',
    },
    MaterialSymbol {
        name: "battery_charging_20",
        codepoint: '\u{f0a2}',
    },
    MaterialSymbol {
        name: "battery_charging_20_2",
        codepoint: '\u{fff3e}',
    },
    MaterialSymbol {
        name: "battery_charging_30",
        codepoint: '\u{f0a3}',
    },
    MaterialSymbol {
        name: "battery_charging_30_2",
        codepoint: '\u{fff3d}',
    },
    MaterialSymbol {
        name: "battery_charging_50",
        codepoint: '\u{f0a4}',
    },
    MaterialSymbol {
        name: "battery_charging_50_2",
        codepoint: '\u{fff3c}',
    },
    MaterialSymbol {
        name: "battery_charging_60",
        codepoint: '\u{f0a5}',
    },
    MaterialSymbol {
        name: "battery_charging_60_2",
        codepoint: '\u{fff3b}',
    },
    MaterialSymbol {
        name: "battery_charging_80",
        codepoint: '\u{f0a6}',
    },
    MaterialSymbol {
        name: "battery_charging_80_2",
        codepoint: '\u{fff3a}',
    },
    MaterialSymbol {
        name: "battery_charging_90",
        codepoint: '\u{f0a7}',
    },
    MaterialSymbol {
        name: "battery_charging_full",
        codepoint: '\u{e1a3}',
    },
    MaterialSymbol {
        name: "battery_charging_full_2",
        codepoint: '\u{fff39}',
    },
    MaterialSymbol {
        name: "battery_error",
        codepoint: '\u{f7ea}',
    },
    MaterialSymbol {
        name: "battery_full",
        codepoint: '\u{e1a5}',
    },
    MaterialSymbol {
        name: "battery_full_alt",
        codepoint: '\u{f13b}',
    },
    MaterialSymbol {
        name: "battery_horiz_000",
        codepoint: '\u{f8ae}',
    },
    MaterialSymbol {
        name: "battery_horiz_050",
        codepoint: '\u{f8af}',
    },
    MaterialSymbol {
        name: "battery_horiz_075",
        codepoint: '\u{f8b0}',
    },
    MaterialSymbol {
        name: "battery_low",
        codepoint: '\u{f155}',
    },
    MaterialSymbol {
        name: "battery_plus",
        codepoint: '\u{f7e9}',
    },
    MaterialSymbol {
        name: "battery_profile",
        codepoint: '\u{e206}',
    },
    MaterialSymbol {
        name: "battery_saver",
        codepoint: '\u{efde}',
    },
    MaterialSymbol {
        name: "battery_share",
        codepoint: '\u{f67e}',
    },
    MaterialSymbol {
        name: "battery_status_good",
        codepoint: '\u{f67d}',
    },
    MaterialSymbol {
        name: "battery_std",
        codepoint: '\u{e1a5}',
    },
    MaterialSymbol {
        name: "battery_unknown",
        codepoint: '\u{e1a6}',
    },
    MaterialSymbol {
        name: "battery_vert_005",
        codepoint: '\u{f8b1}',
    },
    MaterialSymbol {
        name: "battery_vert_020",
        codepoint: '\u{f8b2}',
    },
    MaterialSymbol {
        name: "battery_vert_050",
        codepoint: '\u{f8b3}',
    },
    MaterialSymbol {
        name: "battery_very_low",
        codepoint: '\u{f156}',
    },
    MaterialSymbol {
        name: "beach_access",
        codepoint: '\u{eb3e}',
    },
    MaterialSymbol {
        name: "bed",
        codepoint: '\u{efdf}',
    },
    MaterialSymbol {
        name: "bedroom_baby",
        codepoint: '\u{efe0}',
    },
    MaterialSymbol {
        name: "bedroom_child",
        codepoint: '\u{efe1}',
    },
    MaterialSymbol {
        name: "bedroom_parent",
        codepoint: '\u{efe2}',
    },
    MaterialSymbol {
        name: "bedtime",
        codepoint: '\u{f159}',
    },
    MaterialSymbol {
        name: "bedtime_off",
        codepoint: '\u{eb76}',
    },
    MaterialSymbol {
        name: "beenhere",
        codepoint: '\u{e52d}',
    },
    MaterialSymbol {
        name: "beer_meal",
        codepoint: '\u{f285}',
    },
    MaterialSymbol {
        name: "bento",
        codepoint: '\u{f1f4}',
    },
    MaterialSymbol {
        name: "bia",
        codepoint: '\u{f6eb}',
    },
    MaterialSymbol {
        name: "bid_landscape",
        codepoint: '\u{e667}',
    },
    MaterialSymbol {
        name: "bid_landscape_disabled",
        codepoint: '\u{ef81}',
    },
    MaterialSymbol {
        name: "bigtop_updates",
        codepoint: '\u{e669}',
    },
    MaterialSymbol {
        name: "bike_dock",
        codepoint: '\u{f47b}',
    },
    MaterialSymbol {
        name: "bike_lane",
        codepoint: '\u{f47a}',
    },
    MaterialSymbol {
        name: "bike_scooter",
        codepoint: '\u{ef45}',
    },
    MaterialSymbol {
        name: "biotech",
        codepoint: '\u{ea3a}',
    },
    MaterialSymbol {
        name: "blanket",
        codepoint: '\u{e828}',
    },
    MaterialSymbol {
        name: "blender",
        codepoint: '\u{efe3}',
    },
    MaterialSymbol {
        name: "blind",
        codepoint: '\u{f8d6}',
    },
    MaterialSymbol {
        name: "blinds",
        codepoint: '\u{e286}',
    },
    MaterialSymbol {
        name: "blinds_2",
        codepoint: '\u{fff78}',
    },
    MaterialSymbol {
        name: "blinds_2_closed",
        codepoint: '\u{fff79}',
    },
    MaterialSymbol {
        name: "blinds_closed",
        codepoint: '\u{ec1f}',
    },
    MaterialSymbol {
        name: "block",
        codepoint: '\u{f08c}',
    },
    MaterialSymbol {
        name: "blood_pressure",
        codepoint: '\u{e097}',
    },
    MaterialSymbol {
        name: "bloodtype",
        codepoint: '\u{efe4}',
    },
    MaterialSymbol {
        name: "bluetooth",
        codepoint: '\u{e1a7}',
    },
    MaterialSymbol {
        name: "bluetooth_audio",
        codepoint: '\u{e60f}',
    },
    MaterialSymbol {
        name: "bluetooth_connected",
        codepoint: '\u{e1a8}',
    },
    MaterialSymbol {
        name: "bluetooth_disabled",
        codepoint: '\u{e1a9}',
    },
    MaterialSymbol {
        name: "bluetooth_drive",
        codepoint: '\u{efe5}',
    },
    MaterialSymbol {
        name: "bluetooth_searching",
        codepoint: '\u{e60f}',
    },
    MaterialSymbol {
        name: "blur_circular",
        codepoint: '\u{e3a2}',
    },
    MaterialSymbol {
        name: "blur_linear",
        codepoint: '\u{e3a3}',
    },
    MaterialSymbol {
        name: "blur_medium",
        codepoint: '\u{e84c}',
    },
    MaterialSymbol {
        name: "blur_off",
        codepoint: '\u{e3a4}',
    },
    MaterialSymbol {
        name: "blur_on",
        codepoint: '\u{e3a5}',
    },
    MaterialSymbol {
        name: "blur_short",
        codepoint: '\u{e8cf}',
    },
    MaterialSymbol {
        name: "boat_bus",
        codepoint: '\u{f36d}',
    },
    MaterialSymbol {
        name: "boat_railway",
        codepoint: '\u{f36c}',
    },
    MaterialSymbol {
        name: "body_fat",
        codepoint: '\u{e098}',
    },
    MaterialSymbol {
        name: "body_system",
        codepoint: '\u{e099}',
    },
    MaterialSymbol {
        name: "bolt",
        codepoint: '\u{ea0b}',
    },
    MaterialSymbol {
        name: "bolt_boost",
        codepoint: '\u{fff6a}',
    },
    MaterialSymbol {
        name: "bomb",
        codepoint: '\u{f568}',
    },
    MaterialSymbol {
        name: "book",
        codepoint: '\u{e86e}',
    },
    MaterialSymbol {
        name: "book_2",
        codepoint: '\u{f53e}',
    },
    MaterialSymbol {
        name: "book_3",
        codepoint: '\u{f53d}',
    },
    MaterialSymbol {
        name: "book_4",
        codepoint: '\u{f53c}',
    },
    MaterialSymbol {
        name: "book_5",
        codepoint: '\u{f53b}',
    },
    MaterialSymbol {
        name: "book_6",
        codepoint: '\u{f3df}',
    },
    MaterialSymbol {
        name: "book_online",
        codepoint: '\u{f2e4}',
    },
    MaterialSymbol {
        name: "book_ribbon",
        codepoint: '\u{f3e7}',
    },
    MaterialSymbol {
        name: "bookmark",
        codepoint: '\u{e8e7}',
    },
    MaterialSymbol {
        name: "bookmark_add",
        codepoint: '\u{e598}',
    },
    MaterialSymbol {
        name: "bookmark_added",
        codepoint: '\u{e599}',
    },
    MaterialSymbol {
        name: "bookmark_bag",
        codepoint: '\u{f410}',
    },
    MaterialSymbol {
        name: "bookmark_border",
        codepoint: '\u{e8e7}',
    },
    MaterialSymbol {
        name: "bookmark_check",
        codepoint: '\u{f457}',
    },
    MaterialSymbol {
        name: "bookmark_flag",
        codepoint: '\u{f456}',
    },
    MaterialSymbol {
        name: "bookmark_heart",
        codepoint: '\u{f455}',
    },
    MaterialSymbol {
        name: "bookmark_manager",
        codepoint: '\u{f7b1}',
    },
    MaterialSymbol {
        name: "bookmark_remove",
        codepoint: '\u{e59a}',
    },
    MaterialSymbol {
        name: "bookmark_stacks",
        codepoint: '\u{eee8}',
    },
    MaterialSymbol {
        name: "bookmark_star",
        codepoint: '\u{f454}',
    },
    MaterialSymbol {
        name: "bookmarks",
        codepoint: '\u{e98b}',
    },
    MaterialSymbol {
        name: "books_movies_and_music",
        codepoint: '\u{ef82}',
    },
    MaterialSymbol {
        name: "border_all",
        codepoint: '\u{e228}',
    },
    MaterialSymbol {
        name: "border_bottom",
        codepoint: '\u{e229}',
    },
    MaterialSymbol {
        name: "border_clear",
        codepoint: '\u{e22a}',
    },
    MaterialSymbol {
        name: "border_color",
        codepoint: '\u{e22b}',
    },
    MaterialSymbol {
        name: "border_horizontal",
        codepoint: '\u{e22c}',
    },
    MaterialSymbol {
        name: "border_inner",
        codepoint: '\u{e22d}',
    },
    MaterialSymbol {
        name: "border_left",
        codepoint: '\u{e22e}',
    },
    MaterialSymbol {
        name: "border_outer",
        codepoint: '\u{e22f}',
    },
    MaterialSymbol {
        name: "border_right",
        codepoint: '\u{e230}',
    },
    MaterialSymbol {
        name: "border_style",
        codepoint: '\u{e231}',
    },
    MaterialSymbol {
        name: "border_top",
        codepoint: '\u{e232}',
    },
    MaterialSymbol {
        name: "border_vertical",
        codepoint: '\u{e233}',
    },
    MaterialSymbol {
        name: "borg",
        codepoint: '\u{f40d}',
    },
    MaterialSymbol {
        name: "bottom_app_bar",
        codepoint: '\u{e730}',
    },
    MaterialSymbol {
        name: "bottom_drawer",
        codepoint: '\u{e72d}',
    },
    MaterialSymbol {
        name: "bottom_navigation",
        codepoint: '\u{e98c}',
    },
    MaterialSymbol {
        name: "bottom_panel_close",
        codepoint: '\u{f72a}',
    },
    MaterialSymbol {
        name: "bottom_panel_open",
        codepoint: '\u{f729}',
    },
    MaterialSymbol {
        name: "bottom_right_click",
        codepoint: '\u{f684}',
    },
    MaterialSymbol {
        name: "bottom_sheets",
        codepoint: '\u{e98d}',
    },
    MaterialSymbol {
        name: "box",
        codepoint: '\u{f5a4}',
    },
    MaterialSymbol {
        name: "box_add",
        codepoint: '\u{f5a5}',
    },
    MaterialSymbol {
        name: "box_edit",
        codepoint: '\u{f5a6}',
    },
    MaterialSymbol {
        name: "boy",
        codepoint: '\u{eb67}',
    },
    MaterialSymbol {
        name: "brand_awareness",
        codepoint: '\u{e98e}',
    },
    MaterialSymbol {
        name: "brand_family",
        codepoint: '\u{f4f1}',
    },
    MaterialSymbol {
        name: "branding_watermark",
        codepoint: '\u{e06b}',
    },
    MaterialSymbol {
        name: "breakfast_dining",
        codepoint: '\u{ea54}',
    },
    MaterialSymbol {
        name: "breaking_news",
        codepoint: '\u{ea08}',
    },
    MaterialSymbol {
        name: "breaking_news_alt_1",
        codepoint: '\u{f0ba}',
    },
    MaterialSymbol {
        name: "breastfeeding",
        codepoint: '\u{f856}',
    },
    MaterialSymbol {
        name: "brick",
        codepoint: '\u{f388}',
    },
    MaterialSymbol {
        name: "briefcase_meal",
        codepoint: '\u{f246}',
    },
    MaterialSymbol {
        name: "brightness_1",
        codepoint: '\u{e3fa}',
    },
    MaterialSymbol {
        name: "brightness_2",
        codepoint: '\u{f036}',
    },
    MaterialSymbol {
        name: "brightness_3",
        codepoint: '\u{e3a8}',
    },
    MaterialSymbol {
        name: "brightness_4",
        codepoint: '\u{e3a9}',
    },
    MaterialSymbol {
        name: "brightness_5",
        codepoint: '\u{e3aa}',
    },
    MaterialSymbol {
        name: "brightness_6",
        codepoint: '\u{e3ab}',
    },
    MaterialSymbol {
        name: "brightness_7",
        codepoint: '\u{e3ac}',
    },
    MaterialSymbol {
        name: "brightness_alert",
        codepoint: '\u{f5cf}',
    },
    MaterialSymbol {
        name: "brightness_auto",
        codepoint: '\u{e1ab}',
    },
    MaterialSymbol {
        name: "brightness_empty",
        codepoint: '\u{f7e8}',
    },
    MaterialSymbol {
        name: "brightness_high",
        codepoint: '\u{e1ac}',
    },
    MaterialSymbol {
        name: "brightness_low",
        codepoint: '\u{e1ad}',
    },
    MaterialSymbol {
        name: "brightness_medium",
        codepoint: '\u{e1ae}',
    },
    MaterialSymbol {
        name: "bring_your_own_ip",
        codepoint: '\u{e016}',
    },
    MaterialSymbol {
        name: "broadcast_on_home",
        codepoint: '\u{f8f8}',
    },
    MaterialSymbol {
        name: "broadcast_on_personal",
        codepoint: '\u{f8f9}',
    },
    MaterialSymbol {
        name: "broken_image",
        codepoint: '\u{e3ad}',
    },
    MaterialSymbol {
        name: "browse",
        codepoint: '\u{eb13}',
    },
    MaterialSymbol {
        name: "browse_activity",
        codepoint: '\u{f8a5}',
    },
    MaterialSymbol {
        name: "browse_gallery",
        codepoint: '\u{ebd1}',
    },
    MaterialSymbol {
        name: "browser_not_supported",
        codepoint: '\u{ef47}',
    },
    MaterialSymbol {
        name: "browser_updated",
        codepoint: '\u{e7cf}',
    },
    MaterialSymbol {
        name: "brunch_dining",
        codepoint: '\u{ea73}',
    },
    MaterialSymbol {
        name: "brush",
        codepoint: '\u{e3ae}',
    },
    MaterialSymbol {
        name: "bubble",
        codepoint: '\u{ef83}',
    },
    MaterialSymbol {
        name: "bubble_chart",
        codepoint: '\u{e6dd}',
    },
    MaterialSymbol {
        name: "bubbles",
        codepoint: '\u{f64e}',
    },
    MaterialSymbol {
        name: "bucket_check",
        codepoint: '\u{ef2a}',
    },
    MaterialSymbol {
        name: "bug_report",
        codepoint: '\u{e868}',
    },
    MaterialSymbol {
        name: "build",
        codepoint: '\u{f8cd}',
    },
    MaterialSymbol {
        name: "build_circle",
        codepoint: '\u{ef48}',
    },
    MaterialSymbol {
        name: "bullet_chart",
        codepoint: '\u{ffec7}',
    },
    MaterialSymbol {
        name: "bungalow",
        codepoint: '\u{e591}',
    },
    MaterialSymbol {
        name: "burst_mode",
        codepoint: '\u{e43c}',
    },
    MaterialSymbol {
        name: "bus_alert",
        codepoint: '\u{e98f}',
    },
    MaterialSymbol {
        name: "bus_map_pin",
        codepoint: '\u{fffa2}',
    },
    MaterialSymbol {
        name: "bus_railway",
        codepoint: '\u{f36b}',
    },
    MaterialSymbol {
        name: "business",
        codepoint: '\u{e7ee}',
    },
    MaterialSymbol {
        name: "business_center",
        codepoint: '\u{eb3f}',
    },
    MaterialSymbol {
        name: "business_chip",
        codepoint: '\u{f84c}',
    },
    MaterialSymbol {
        name: "business_messages",
        codepoint: '\u{ef84}',
    },
    MaterialSymbol {
        name: "buttons_alt",
        codepoint: '\u{e72f}',
    },
    MaterialSymbol {
        name: "cabin",
        codepoint: '\u{e589}',
    },
    MaterialSymbol {
        name: "cable",
        codepoint: '\u{efe6}',
    },
    MaterialSymbol {
        name: "cable_car",
        codepoint: '\u{f479}',
    },
    MaterialSymbol {
        name: "cached",
        codepoint: '\u{e86a}',
    },
    MaterialSymbol {
        name: "cadence",
        codepoint: '\u{f4b4}',
    },
    MaterialSymbol {
        name: "cake",
        codepoint: '\u{e7e9}',
    },
    MaterialSymbol {
        name: "cake_add",
        codepoint: '\u{f85b}',
    },
    MaterialSymbol {
        name: "calculate",
        codepoint: '\u{ea5f}',
    },
    MaterialSymbol {
        name: "calendar_add_on",
        codepoint: '\u{ef85}',
    },
    MaterialSymbol {
        name: "calendar_apps_script",
        codepoint: '\u{f0bb}',
    },
    MaterialSymbol {
        name: "calendar_check",
        codepoint: '\u{f243}',
    },
    MaterialSymbol {
        name: "calendar_clock",
        codepoint: '\u{f540}',
    },
    MaterialSymbol {
        name: "calendar_lock",
        codepoint: '\u{f242}',
    },
    MaterialSymbol {
        name: "calendar_meal",
        codepoint: '\u{f296}',
    },
    MaterialSymbol {
        name: "calendar_meal_2",
        codepoint: '\u{f240}',
    },
    MaterialSymbol {
        name: "calendar_month",
        codepoint: '\u{ebcc}',
    },
    MaterialSymbol {
        name: "calendar_today",
        codepoint: '\u{e935}',
    },
    MaterialSymbol {
        name: "calendar_view_day",
        codepoint: '\u{e936}',
    },
    MaterialSymbol {
        name: "calendar_view_month",
        codepoint: '\u{efe7}',
    },
    MaterialSymbol {
        name: "calendar_view_week",
        codepoint: '\u{efe8}',
    },
    MaterialSymbol {
        name: "call",
        codepoint: '\u{f0d4}',
    },
    MaterialSymbol {
        name: "call_end",
        codepoint: '\u{f0bc}',
    },
    MaterialSymbol {
        name: "call_end_alt",
        codepoint: '\u{f0bc}',
    },
    MaterialSymbol {
        name: "call_log",
        codepoint: '\u{e08e}',
    },
    MaterialSymbol {
        name: "call_made",
        codepoint: '\u{e0b2}',
    },
    MaterialSymbol {
        name: "call_merge",
        codepoint: '\u{e0b3}',
    },
    MaterialSymbol {
        name: "call_missed",
        codepoint: '\u{e0b4}',
    },
    MaterialSymbol {
        name: "call_missed_outgoing",
        codepoint: '\u{e0e4}',
    },
    MaterialSymbol {
        name: "call_quality",
        codepoint: '\u{f652}',
    },
    MaterialSymbol {
        name: "call_received",
        codepoint: '\u{e0b5}',
    },
    MaterialSymbol {
        name: "call_split",
        codepoint: '\u{e0b6}',
    },
    MaterialSymbol {
        name: "call_to_action",
        codepoint: '\u{e06c}',
    },
    MaterialSymbol {
        name: "camera",
        codepoint: '\u{e3af}',
    },
    MaterialSymbol {
        name: "camera_alt",
        codepoint: '\u{e412}',
    },
    MaterialSymbol {
        name: "camera_enhance",
        codepoint: '\u{e8fc}',
    },
    MaterialSymbol {
        name: "camera_front",
        codepoint: '\u{f2c9}',
    },
    MaterialSymbol {
        name: "camera_indoor",
        codepoint: '\u{efe9}',
    },
    MaterialSymbol {
        name: "camera_outdoor",
        codepoint: '\u{efea}',
    },
    MaterialSymbol {
        name: "camera_rear",
        codepoint: '\u{f2c8}',
    },
    MaterialSymbol {
        name: "camera_roll",
        codepoint: '\u{e3b3}',
    },
    MaterialSymbol {
        name: "camera_video",
        codepoint: '\u{f7a6}',
    },
    MaterialSymbol {
        name: "cameraswitch",
        codepoint: '\u{efeb}',
    },
    MaterialSymbol {
        name: "campaign",
        codepoint: '\u{ef49}',
    },
    MaterialSymbol {
        name: "camping",
        codepoint: '\u{f8a2}',
    },
    MaterialSymbol {
        name: "cancel",
        codepoint: '\u{e888}',
    },
    MaterialSymbol {
        name: "cancel_presentation",
        codepoint: '\u{e0e9}',
    },
    MaterialSymbol {
        name: "cancel_schedule_send",
        codepoint: '\u{ea39}',
    },
    MaterialSymbol {
        name: "candle",
        codepoint: '\u{f588}',
    },
    MaterialSymbol {
        name: "candlestick_chart",
        codepoint: '\u{ead4}',
    },
    MaterialSymbol {
        name: "cannabis",
        codepoint: '\u{f2f3}',
    },
    MaterialSymbol {
        name: "captive_portal",
        codepoint: '\u{f728}',
    },
    MaterialSymbol {
        name: "capture",
        codepoint: '\u{f727}',
    },
    MaterialSymbol {
        name: "car_crash",
        codepoint: '\u{ebf2}',
    },
    MaterialSymbol {
        name: "car_defrost_left",
        codepoint: '\u{f344}',
    },
    MaterialSymbol {
        name: "car_defrost_low_left",
        codepoint: '\u{f343}',
    },
    MaterialSymbol {
        name: "car_defrost_low_right",
        codepoint: '\u{f342}',
    },
    MaterialSymbol {
        name: "car_defrost_mid_left",
        codepoint: '\u{f278}',
    },
    MaterialSymbol {
        name: "car_defrost_mid_low_left",
        codepoint: '\u{f341}',
    },
    MaterialSymbol {
        name: "car_defrost_mid_low_right",
        codepoint: '\u{f277}',
    },
    MaterialSymbol {
        name: "car_defrost_mid_right",
        codepoint: '\u{f340}',
    },
    MaterialSymbol {
        name: "car_defrost_right",
        codepoint: '\u{f33f}',
    },
    MaterialSymbol {
        name: "car_fan_low_left",
        codepoint: '\u{f33e}',
    },
    MaterialSymbol {
        name: "car_fan_low_mid_left",
        codepoint: '\u{f33d}',
    },
    MaterialSymbol {
        name: "car_fan_low_right",
        codepoint: '\u{f33c}',
    },
    MaterialSymbol {
        name: "car_fan_mid_left",
        codepoint: '\u{f33b}',
    },
    MaterialSymbol {
        name: "car_fan_mid_low_right",
        codepoint: '\u{f33a}',
    },
    MaterialSymbol {
        name: "car_fan_mid_right",
        codepoint: '\u{f339}',
    },
    MaterialSymbol {
        name: "car_fan_recirculate",
        codepoint: '\u{f338}',
    },
    MaterialSymbol {
        name: "car_fan_recirculate_2",
        codepoint: '\u{fff40}',
    },
    MaterialSymbol {
        name: "car_gear",
        codepoint: '\u{f337}',
    },
    MaterialSymbol {
        name: "car_lock",
        codepoint: '\u{f336}',
    },
    MaterialSymbol {
        name: "car_mirror_heat",
        codepoint: '\u{f335}',
    },
    MaterialSymbol {
        name: "car_rental",
        codepoint: '\u{ea55}',
    },
    MaterialSymbol {
        name: "car_repair",
        codepoint: '\u{ea56}',
    },
    MaterialSymbol {
        name: "car_seat_off",
        codepoint: '\u{ffebe}',
    },
    MaterialSymbol {
        name: "car_tag",
        codepoint: '\u{f4e3}',
    },
    MaterialSymbol {
        name: "card_giftcard",
        codepoint: '\u{e8f6}',
    },
    MaterialSymbol {
        name: "card_membership",
        codepoint: '\u{e8f7}',
    },
    MaterialSymbol {
        name: "card_travel",
        codepoint: '\u{e8f8}',
    },
    MaterialSymbol {
        name: "cardio_load",
        codepoint: '\u{f4b9}',
    },
    MaterialSymbol {
        name: "cardiology",
        codepoint: '\u{e09c}',
    },
    MaterialSymbol {
        name: "cards",
        codepoint: '\u{e991}',
    },
    MaterialSymbol {
        name: "cards_stack",
        codepoint: '\u{f38f}',
    },
    MaterialSymbol {
        name: "cards_star",
        codepoint: '\u{f375}',
    },
    MaterialSymbol {
        name: "carpenter",
        codepoint: '\u{f1f8}',
    },
    MaterialSymbol {
        name: "carry_on_bag",
        codepoint: '\u{eb08}',
    },
    MaterialSymbol {
        name: "carry_on_bag_checked",
        codepoint: '\u{eb0b}',
    },
    MaterialSymbol {
        name: "carry_on_bag_inactive",
        codepoint: '\u{eb0a}',
    },
    MaterialSymbol {
        name: "carry_on_bag_question",
        codepoint: '\u{eb09}',
    },
    MaterialSymbol {
        name: "cases",
        codepoint: '\u{e992}',
    },
    MaterialSymbol {
        name: "casino",
        codepoint: '\u{eb40}',
    },
    MaterialSymbol {
        name: "cast",
        codepoint: '\u{e307}',
    },
    MaterialSymbol {
        name: "cast_connected",
        codepoint: '\u{e308}',
    },
    MaterialSymbol {
        name: "cast_for_education",
        codepoint: '\u{efec}',
    },
    MaterialSymbol {
        name: "cast_pause",
        codepoint: '\u{f5f0}',
    },
    MaterialSymbol {
        name: "cast_warning",
        codepoint: '\u{f5ef}',
    },
    MaterialSymbol {
        name: "castle",
        codepoint: '\u{eab1}',
    },
    MaterialSymbol {
        name: "category",
        codepoint: '\u{e72c}',
    },
    MaterialSymbol {
        name: "category_search",
        codepoint: '\u{f437}',
    },
    MaterialSymbol {
        name: "celebration",
        codepoint: '\u{ea65}',
    },
    MaterialSymbol {
        name: "cell_merge",
        codepoint: '\u{f82e}',
    },
    MaterialSymbol {
        name: "cell_tower",
        codepoint: '\u{ebba}',
    },
    MaterialSymbol {
        name: "cell_wifi",
        codepoint: '\u{e0ec}',
    },
    MaterialSymbol {
        name: "center_focus_strong",
        codepoint: '\u{e3b4}',
    },
    MaterialSymbol {
        name: "center_focus_weak",
        codepoint: '\u{e3b5}',
    },
    MaterialSymbol {
        name: "chair",
        codepoint: '\u{efed}',
    },
    MaterialSymbol {
        name: "chair_alt",
        codepoint: '\u{efee}',
    },
    MaterialSymbol {
        name: "chair_counter",
        codepoint: '\u{f29f}',
    },
    MaterialSymbol {
        name: "chair_fireplace",
        codepoint: '\u{f29e}',
    },
    MaterialSymbol {
        name: "chair_umbrella",
        codepoint: '\u{f29d}',
    },
    MaterialSymbol {
        name: "chalet",
        codepoint: '\u{e585}',
    },
    MaterialSymbol {
        name: "change_circle",
        codepoint: '\u{e2e7}',
    },
    MaterialSymbol {
        name: "change_history",
        codepoint: '\u{e86b}',
    },
    MaterialSymbol {
        name: "charger",
        codepoint: '\u{e2ae}',
    },
    MaterialSymbol {
        name: "charging_station",
        codepoint: '\u{f2e3}',
    },
    MaterialSymbol {
        name: "chart_data",
        codepoint: '\u{e473}',
    },
    MaterialSymbol {
        name: "chat",
        codepoint: '\u{e0c9}',
    },
    MaterialSymbol {
        name: "chat_add_on",
        codepoint: '\u{f0f3}',
    },
    MaterialSymbol {
        name: "chat_apps_script",
        codepoint: '\u{f0bd}',
    },
    MaterialSymbol {
        name: "chat_bubble",
        codepoint: '\u{e0cb}',
    },
    MaterialSymbol {
        name: "chat_bubble_off",
        codepoint: '\u{fffbb}',
    },
    MaterialSymbol {
        name: "chat_bubble_outline",
        codepoint: '\u{e0cb}',
    },
    MaterialSymbol {
        name: "chat_dashed",
        codepoint: '\u{eeed}',
    },
    MaterialSymbol {
        name: "chat_display",
        codepoint: '\u{ffeac}',
    },
    MaterialSymbol {
        name: "chat_error",
        codepoint: '\u{f7ac}',
    },
    MaterialSymbol {
        name: "chat_info",
        codepoint: '\u{f52b}',
    },
    MaterialSymbol {
        name: "chat_paste_go",
        codepoint: '\u{f6bd}',
    },
    MaterialSymbol {
        name: "chat_paste_go_2",
        codepoint: '\u{f3cb}',
    },
    MaterialSymbol {
        name: "check",
        codepoint: '\u{e668}',
    },
    MaterialSymbol {
        name: "check_alert",
        codepoint: '\u{fff85}',
    },
    MaterialSymbol {
        name: "check_box",
        codepoint: '\u{e9de}',
    },
    MaterialSymbol {
        name: "check_box_outline_blank",
        codepoint: '\u{e835}',
    },
    MaterialSymbol {
        name: "check_circle",
        codepoint: '\u{f0be}',
    },
    MaterialSymbol {
        name: "check_circle_filled",
        codepoint: '\u{f0be}',
    },
    MaterialSymbol {
        name: "check_circle_outline",
        codepoint: '\u{f0be}',
    },
    MaterialSymbol {
        name: "check_circle_unread",
        codepoint: '\u{f27e}',
    },
    MaterialSymbol {
        name: "check_in_out",
        codepoint: '\u{f6f6}',
    },
    MaterialSymbol {
        name: "check_indeterminate_small",
        codepoint: '\u{f88a}',
    },
    MaterialSymbol {
        name: "check_small",
        codepoint: '\u{f88b}',
    },
    MaterialSymbol {
        name: "checkbook",
        codepoint: '\u{e70d}',
    },
    MaterialSymbol {
        name: "checked_bag",
        codepoint: '\u{eb0c}',
    },
    MaterialSymbol {
        name: "checked_bag_question",
        codepoint: '\u{eb0d}',
    },
    MaterialSymbol {
        name: "checklist",
        codepoint: '\u{e6b1}',
    },
    MaterialSymbol {
        name: "checklist_rtl",
        codepoint: '\u{e6b3}',
    },
    MaterialSymbol {
        name: "checkroom",
        codepoint: '\u{f19e}',
    },
    MaterialSymbol {
        name: "cheer",
        codepoint: '\u{f6a8}',
    },
    MaterialSymbol {
        name: "chef_hat",
        codepoint: '\u{f357}',
    },
    MaterialSymbol {
        name: "chess",
        codepoint: '\u{f5e7}',
    },
    MaterialSymbol {
        name: "chess_bishop",
        codepoint: '\u{f261}',
    },
    MaterialSymbol {
        name: "chess_bishop_2",
        codepoint: '\u{f262}',
    },
    MaterialSymbol {
        name: "chess_king",
        codepoint: '\u{f25f}',
    },
    MaterialSymbol {
        name: "chess_king_2",
        codepoint: '\u{f260}',
    },
    MaterialSymbol {
        name: "chess_knight",
        codepoint: '\u{f25e}',
    },
    MaterialSymbol {
        name: "chess_pawn",
        codepoint: '\u{f3b6}',
    },
    MaterialSymbol {
        name: "chess_pawn_2",
        codepoint: '\u{f25d}',
    },
    MaterialSymbol {
        name: "chess_queen",
        codepoint: '\u{f25c}',
    },
    MaterialSymbol {
        name: "chess_rook",
        codepoint: '\u{f25b}',
    },
    MaterialSymbol {
        name: "chevron_backward",
        codepoint: '\u{f46b}',
    },
    MaterialSymbol {
        name: "chevron_forward",
        codepoint: '\u{f46a}',
    },
    MaterialSymbol {
        name: "chevron_left",
        codepoint: '\u{e5cb}',
    },
    MaterialSymbol {
        name: "chevron_line_up",
        codepoint: '\u{eec3}',
    },
    MaterialSymbol {
        name: "chevron_right",
        codepoint: '\u{e5cc}',
    },
    MaterialSymbol {
        name: "child_care",
        codepoint: '\u{eb41}',
    },
    MaterialSymbol {
        name: "child_friendly",
        codepoint: '\u{ef80}',
    },
    MaterialSymbol {
        name: "child_hat",
        codepoint: '\u{ef30}',
    },
    MaterialSymbol {
        name: "chip_extraction",
        codepoint: '\u{f821}',
    },
    MaterialSymbol {
        name: "chips",
        codepoint: '\u{e993}',
    },
    MaterialSymbol {
        name: "chrome_reader_mode",
        codepoint: '\u{e86d}',
    },
    MaterialSymbol {
        name: "chromecast_2",
        codepoint: '\u{f17b}',
    },
    MaterialSymbol {
        name: "chromecast_device",
        codepoint: '\u{e83c}',
    },
    MaterialSymbol {
        name: "chronic",
        codepoint: '\u{ebb2}',
    },
    MaterialSymbol {
        name: "church",
        codepoint: '\u{eaae}',
    },
    MaterialSymbol {
        name: "cinematic_blur",
        codepoint: '\u{f853}',
    },
    MaterialSymbol {
        name: "circle",
        codepoint: '\u{ef4a}',
    },
    MaterialSymbol {
        name: "circle_circle",
        codepoint: '\u{eee1}',
    },
    MaterialSymbol {
        name: "circle_notifications",
        codepoint: '\u{e994}',
    },
    MaterialSymbol {
        name: "circles",
        codepoint: '\u{e7ea}',
    },
    MaterialSymbol {
        name: "circles_ext",
        codepoint: '\u{e7ec}',
    },
    MaterialSymbol {
        name: "clarify",
        codepoint: '\u{f0bf}',
    },
    MaterialSymbol {
        name: "class",
        codepoint: '\u{e86e}',
    },
    MaterialSymbol {
        name: "clean_hands",
        codepoint: '\u{f21f}',
    },
    MaterialSymbol {
        name: "cleaning",
        codepoint: '\u{e995}',
    },
    MaterialSymbol {
        name: "cleaning_bucket",
        codepoint: '\u{f8b4}',
    },
    MaterialSymbol {
        name: "cleaning_services",
        codepoint: '\u{f0ff}',
    },
    MaterialSymbol {
        name: "clear",
        codepoint: '\u{e5cd}',
    },
    MaterialSymbol {
        name: "clear_all",
        codepoint: '\u{e0b8}',
    },
    MaterialSymbol {
        name: "clear_day",
        codepoint: '\u{f157}',
    },
    MaterialSymbol {
        name: "clear_night",
        codepoint: '\u{f159}',
    },
    MaterialSymbol {
        name: "climate_mini_split",
        codepoint: '\u{f8b5}',
    },
    MaterialSymbol {
        name: "clinical_notes",
        codepoint: '\u{e09e}',
    },
    MaterialSymbol {
        name: "clock_arrow_down",
        codepoint: '\u{f382}',
    },
    MaterialSymbol {
        name: "clock_arrow_up",
        codepoint: '\u{f381}',
    },
    MaterialSymbol {
        name: "clock_loader_10",
        codepoint: '\u{f726}',
    },
    MaterialSymbol {
        name: "clock_loader_20",
        codepoint: '\u{f725}',
    },
    MaterialSymbol {
        name: "clock_loader_40",
        codepoint: '\u{f724}',
    },
    MaterialSymbol {
        name: "clock_loader_60",
        codepoint: '\u{f723}',
    },
    MaterialSymbol {
        name: "clock_loader_80",
        codepoint: '\u{f722}',
    },
    MaterialSymbol {
        name: "clock_loader_90",
        codepoint: '\u{f721}',
    },
    MaterialSymbol {
        name: "close",
        codepoint: '\u{e5cd}',
    },
    MaterialSymbol {
        name: "close_fullscreen",
        codepoint: '\u{f1cf}',
    },
    MaterialSymbol {
        name: "close_small",
        codepoint: '\u{f508}',
    },
    MaterialSymbol {
        name: "closed_caption",
        codepoint: '\u{e996}',
    },
    MaterialSymbol {
        name: "closed_caption_add",
        codepoint: '\u{f4ae}',
    },
    MaterialSymbol {
        name: "closed_caption_disabled",
        codepoint: '\u{f1dc}',
    },
    MaterialSymbol {
        name: "closed_caption_display",
        codepoint: '\u{ffeab}',
    },
    MaterialSymbol {
        name: "closed_caption_off",
        codepoint: '\u{e996}',
    },
    MaterialSymbol {
        name: "cloud",
        codepoint: '\u{f15c}',
    },
    MaterialSymbol {
        name: "cloud_alert",
        codepoint: '\u{f3cc}',
    },
    MaterialSymbol {
        name: "cloud_circle",
        codepoint: '\u{e2be}',
    },
    MaterialSymbol {
        name: "cloud_done",
        codepoint: '\u{e2bf}',
    },
    MaterialSymbol {
        name: "cloud_download",
        codepoint: '\u{e2c0}',
    },
    MaterialSymbol {
        name: "cloud_lock",
        codepoint: '\u{f386}',
    },
    MaterialSymbol {
        name: "cloud_off",
        codepoint: '\u{e2c1}',
    },
    MaterialSymbol {
        name: "cloud_queue",
        codepoint: '\u{f15c}',
    },
    MaterialSymbol {
        name: "cloud_sync",
        codepoint: '\u{eb5a}',
    },
    MaterialSymbol {
        name: "cloud_upload",
        codepoint: '\u{e2c3}',
    },
    MaterialSymbol {
        name: "cloudy",
        codepoint: '\u{f15c}',
    },
    MaterialSymbol {
        name: "cloudy_filled",
        codepoint: '\u{f15c}',
    },
    MaterialSymbol {
        name: "cloudy_snowing",
        codepoint: '\u{e810}',
    },
    MaterialSymbol {
        name: "co2",
        codepoint: '\u{e7b0}',
    },
    MaterialSymbol {
        name: "co_present",
        codepoint: '\u{eaf0}',
    },
    MaterialSymbol {
        name: "code",
        codepoint: '\u{e86f}',
    },
    MaterialSymbol {
        name: "code_blocks",
        codepoint: '\u{f84d}',
    },
    MaterialSymbol {
        name: "code_off",
        codepoint: '\u{e4f3}',
    },
    MaterialSymbol {
        name: "code_xml",
        codepoint: '\u{fff8b}',
    },
    MaterialSymbol {
        name: "coffee",
        codepoint: '\u{efef}',
    },
    MaterialSymbol {
        name: "coffee_maker",
        codepoint: '\u{eff0}',
    },
    MaterialSymbol {
        name: "cognition",
        codepoint: '\u{e09f}',
    },
    MaterialSymbol {
        name: "cognition_2",
        codepoint: '\u{f3b5}',
    },
    MaterialSymbol {
        name: "collapse_all",
        codepoint: '\u{e944}',
    },
    MaterialSymbol {
        name: "collapse_content",
        codepoint: '\u{f507}',
    },
    MaterialSymbol {
        name: "collections",
        codepoint: '\u{e3d3}',
    },
    MaterialSymbol {
        name: "collections_bookmark",
        codepoint: '\u{e431}',
    },
    MaterialSymbol {
        name: "color_lens",
        codepoint: '\u{e40a}',
    },
    MaterialSymbol {
        name: "colorize",
        codepoint: '\u{e3b8}',
    },
    MaterialSymbol {
        name: "colors",
        codepoint: '\u{e997}',
    },
    MaterialSymbol {
        name: "combine_columns",
        codepoint: '\u{f420}',
    },
    MaterialSymbol {
        name: "comedy_mask",
        codepoint: '\u{f4d6}',
    },
    MaterialSymbol {
        name: "comic_bubble",
        codepoint: '\u{f5dd}',
    },
    MaterialSymbol {
        name: "comment",
        codepoint: '\u{e24c}',
    },
    MaterialSymbol {
        name: "comment_bank",
        codepoint: '\u{ea4e}',
    },
    MaterialSymbol {
        name: "comments_disabled",
        codepoint: '\u{e7a2}',
    },
    MaterialSymbol {
        name: "commit",
        codepoint: '\u{eaf5}',
    },
    MaterialSymbol {
        name: "communication",
        codepoint: '\u{e27c}',
    },
    MaterialSymbol {
        name: "communities",
        codepoint: '\u{eb16}',
    },
    MaterialSymbol {
        name: "communities_filled",
        codepoint: '\u{eb16}',
    },
    MaterialSymbol {
        name: "commute",
        codepoint: '\u{e940}',
    },
    MaterialSymbol {
        name: "compare",
        codepoint: '\u{e3b9}',
    },
    MaterialSymbol {
        name: "compare_arrows",
        codepoint: '\u{e915}',
    },
    MaterialSymbol {
        name: "compass_calibration",
        codepoint: '\u{e57c}',
    },
    MaterialSymbol {
        name: "component_exchange",
        codepoint: '\u{f1e7}',
    },
    MaterialSymbol {
        name: "compost",
        codepoint: '\u{e761}',
    },
    MaterialSymbol {
        name: "compress",
        codepoint: '\u{e94d}',
    },
    MaterialSymbol {
        name: "computer",
        codepoint: '\u{e31e}',
    },
    MaterialSymbol {
        name: "computer_arrow_up",
        codepoint: '\u{f2f7}',
    },
    MaterialSymbol {
        name: "computer_cancel",
        codepoint: '\u{f2f6}',
    },
    MaterialSymbol {
        name: "computer_sound",
        codepoint: '\u{eeb4}',
    },
    MaterialSymbol {
        name: "concierge",
        codepoint: '\u{f561}',
    },
    MaterialSymbol {
        name: "conditions",
        codepoint: '\u{e0a0}',
    },
    MaterialSymbol {
        name: "confirmation_number",
        codepoint: '\u{e638}',
    },
    MaterialSymbol {
        name: "congenital",
        codepoint: '\u{e0a1}',
    },
    MaterialSymbol {
        name: "connect_without_contact",
        codepoint: '\u{f223}',
    },
    MaterialSymbol {
        name: "connected_tv",
        codepoint: '\u{e998}',
    },
    MaterialSymbol {
        name: "connecting_airports",
        codepoint: '\u{e7c9}',
    },
    MaterialSymbol {
        name: "construction",
        codepoint: '\u{ea3c}',
    },
    MaterialSymbol {
        name: "contact_emergency",
        codepoint: '\u{f8d1}',
    },
    MaterialSymbol {
        name: "contact_mail",
        codepoint: '\u{e0d0}',
    },
    MaterialSymbol {
        name: "contact_page",
        codepoint: '\u{f22e}',
    },
    MaterialSymbol {
        name: "contact_phone",
        codepoint: '\u{f0c0}',
    },
    MaterialSymbol {
        name: "contact_phone_filled",
        codepoint: '\u{f0c0}',
    },
    MaterialSymbol {
        name: "contact_support",
        codepoint: '\u{e94c}',
    },
    MaterialSymbol {
        name: "contactless",
        codepoint: '\u{ea71}',
    },
    MaterialSymbol {
        name: "contactless_off",
        codepoint: '\u{f858}',
    },
    MaterialSymbol {
        name: "contacts",
        codepoint: '\u{e0ba}',
    },
    MaterialSymbol {
        name: "contacts_product",
        codepoint: '\u{e999}',
    },
    MaterialSymbol {
        name: "content_copy",
        codepoint: '\u{e14d}',
    },
    MaterialSymbol {
        name: "content_cut",
        codepoint: '\u{e14e}',
    },
    MaterialSymbol {
        name: "content_paste",
        codepoint: '\u{e14f}',
    },
    MaterialSymbol {
        name: "content_paste_go",
        codepoint: '\u{ea8e}',
    },
    MaterialSymbol {
        name: "content_paste_off",
        codepoint: '\u{e4f8}',
    },
    MaterialSymbol {
        name: "content_paste_search",
        codepoint: '\u{ea9b}',
    },
    MaterialSymbol {
        name: "contextual_token",
        codepoint: '\u{f486}',
    },
    MaterialSymbol {
        name: "contextual_token_add",
        codepoint: '\u{f485}',
    },
    MaterialSymbol {
        name: "contract",
        codepoint: '\u{f5a0}',
    },
    MaterialSymbol {
        name: "contract_delete",
        codepoint: '\u{f5a2}',
    },
    MaterialSymbol {
        name: "contract_edit",
        codepoint: '\u{f5a1}',
    },
    MaterialSymbol {
        name: "contrast",
        codepoint: '\u{eb37}',
    },
    MaterialSymbol {
        name: "contrast_circle",
        codepoint: '\u{f49f}',
    },
    MaterialSymbol {
        name: "contrast_rtl_off",
        codepoint: '\u{ec72}',
    },
    MaterialSymbol {
        name: "contrast_square",
        codepoint: '\u{f4a0}',
    },
    MaterialSymbol {
        name: "control_camera",
        codepoint: '\u{e074}',
    },
    MaterialSymbol {
        name: "control_point",
        codepoint: '\u{e990}',
    },
    MaterialSymbol {
        name: "control_point_duplicate",
        codepoint: '\u{e3bb}',
    },
    MaterialSymbol {
        name: "controller_gen",
        codepoint: '\u{e83d}',
    },
    MaterialSymbol {
        name: "conversation",
        codepoint: '\u{ef2f}',
    },
    MaterialSymbol {
        name: "conversion_path",
        codepoint: '\u{f0c1}',
    },
    MaterialSymbol {
        name: "conversion_path_off",
        codepoint: '\u{f7b4}',
    },
    MaterialSymbol {
        name: "convert_to_text",
        codepoint: '\u{f41f}',
    },
    MaterialSymbol {
        name: "conveyor_belt",
        codepoint: '\u{f867}',
    },
    MaterialSymbol {
        name: "cookie",
        codepoint: '\u{eaac}',
    },
    MaterialSymbol {
        name: "cookie_off",
        codepoint: '\u{f79a}',
    },
    MaterialSymbol {
        name: "cooking",
        codepoint: '\u{e2b6}',
    },
    MaterialSymbol {
        name: "cool_to_dry",
        codepoint: '\u{e276}',
    },
    MaterialSymbol {
        name: "copy_all",
        codepoint: '\u{e2ec}',
    },
    MaterialSymbol {
        name: "copyright",
        codepoint: '\u{e90c}',
    },
    MaterialSymbol {
        name: "coronavirus",
        codepoint: '\u{f221}',
    },
    MaterialSymbol {
        name: "corporate_fare",
        codepoint: '\u{f1d0}',
    },
    MaterialSymbol {
        name: "cottage",
        codepoint: '\u{e587}',
    },
    MaterialSymbol {
        name: "counter_0",
        codepoint: '\u{f785}',
    },
    MaterialSymbol {
        name: "counter_1",
        codepoint: '\u{f784}',
    },
    MaterialSymbol {
        name: "counter_2",
        codepoint: '\u{f783}',
    },
    MaterialSymbol {
        name: "counter_3",
        codepoint: '\u{f782}',
    },
    MaterialSymbol {
        name: "counter_4",
        codepoint: '\u{f781}',
    },
    MaterialSymbol {
        name: "counter_5",
        codepoint: '\u{f780}',
    },
    MaterialSymbol {
        name: "counter_6",
        codepoint: '\u{f77f}',
    },
    MaterialSymbol {
        name: "counter_7",
        codepoint: '\u{f77e}',
    },
    MaterialSymbol {
        name: "counter_8",
        codepoint: '\u{f77d}',
    },
    MaterialSymbol {
        name: "counter_9",
        codepoint: '\u{f77c}',
    },
    MaterialSymbol {
        name: "countertops",
        codepoint: '\u{f1f7}',
    },
    MaterialSymbol {
        name: "create",
        codepoint: '\u{f097}',
    },
    MaterialSymbol {
        name: "create_new_folder",
        codepoint: '\u{e2cc}',
    },
    MaterialSymbol {
        name: "credit_card",
        codepoint: '\u{e8a1}',
    },
    MaterialSymbol {
        name: "credit_card_clock",
        codepoint: '\u{f438}',
    },
    MaterialSymbol {
        name: "credit_card_gear",
        codepoint: '\u{f52d}',
    },
    MaterialSymbol {
        name: "credit_card_heart",
        codepoint: '\u{f52c}',
    },
    MaterialSymbol {
        name: "credit_card_off",
        codepoint: '\u{e4f4}',
    },
    MaterialSymbol {
        name: "credit_score",
        codepoint: '\u{eff1}',
    },
    MaterialSymbol {
        name: "crib",
        codepoint: '\u{e588}',
    },
    MaterialSymbol {
        name: "crisis_alert",
        codepoint: '\u{ebe9}',
    },
    MaterialSymbol {
        name: "crop",
        codepoint: '\u{e3be}',
    },
    MaterialSymbol {
        name: "crop_16_9",
        codepoint: '\u{e3bc}',
    },
    MaterialSymbol {
        name: "crop_21_9",
        codepoint: '\u{fff0a}',
    },
    MaterialSymbol {
        name: "crop_2_3",
        codepoint: '\u{fff0b}',
    },
    MaterialSymbol {
        name: "crop_3_2",
        codepoint: '\u{e3bd}',
    },
    MaterialSymbol {
        name: "crop_5_4",
        codepoint: '\u{e3bf}',
    },
    MaterialSymbol {
        name: "crop_7_5",
        codepoint: '\u{e3c0}',
    },
    MaterialSymbol {
        name: "crop_9_16",
        codepoint: '\u{f549}',
    },
    MaterialSymbol {
        name: "crop_din",
        codepoint: '\u{e3c6}',
    },
    MaterialSymbol {
        name: "crop_free",
        codepoint: '\u{e3c2}',
    },
    MaterialSymbol {
        name: "crop_landscape",
        codepoint: '\u{e3c3}',
    },
    MaterialSymbol {
        name: "crop_original",
        codepoint: '\u{e3f4}',
    },
    MaterialSymbol {
        name: "crop_portrait",
        codepoint: '\u{e3c5}',
    },
    MaterialSymbol {
        name: "crop_rotate",
        codepoint: '\u{e437}',
    },
    MaterialSymbol {
        name: "crop_square",
        codepoint: '\u{e3c6}',
    },
    MaterialSymbol {
        name: "crossword",
        codepoint: '\u{f5e5}',
    },
    MaterialSymbol {
        name: "crowdsource",
        codepoint: '\u{eb18}',
    },
    MaterialSymbol {
        name: "crown",
        codepoint: '\u{ecb3}',
    },
    MaterialSymbol {
        name: "cruelty_free",
        codepoint: '\u{e799}',
    },
    MaterialSymbol {
        name: "css",
        codepoint: '\u{eb93}',
    },
    MaterialSymbol {
        name: "csv",
        codepoint: '\u{e6cf}',
    },
    MaterialSymbol {
        name: "currency_bitcoin",
        codepoint: '\u{ebc5}',
    },
    MaterialSymbol {
        name: "currency_exchange",
        codepoint: '\u{eb70}',
    },
    MaterialSymbol {
        name: "currency_franc",
        codepoint: '\u{eafa}',
    },
    MaterialSymbol {
        name: "currency_lira",
        codepoint: '\u{eaef}',
    },
    MaterialSymbol {
        name: "currency_pound",
        codepoint: '\u{eaf1}',
    },
    MaterialSymbol {
        name: "currency_ruble",
        codepoint: '\u{eaec}',
    },
    MaterialSymbol {
        name: "currency_rupee",
        codepoint: '\u{eaf7}',
    },
    MaterialSymbol {
        name: "currency_rupee_circle",
        codepoint: '\u{f460}',
    },
    MaterialSymbol {
        name: "currency_yen",
        codepoint: '\u{eafb}',
    },
    MaterialSymbol {
        name: "currency_yuan",
        codepoint: '\u{eaf9}',
    },
    MaterialSymbol {
        name: "curtains",
        codepoint: '\u{ec1e}',
    },
    MaterialSymbol {
        name: "curtains_closed",
        codepoint: '\u{ec1d}',
    },
    MaterialSymbol {
        name: "custom_typography",
        codepoint: '\u{e732}',
    },
    MaterialSymbol {
        name: "cut",
        codepoint: '\u{f08b}',
    },
    MaterialSymbol {
        name: "cycle",
        codepoint: '\u{f854}',
    },
    MaterialSymbol {
        name: "cyclone",
        codepoint: '\u{ebd5}',
    },
    MaterialSymbol {
        name: "dangerous",
        codepoint: '\u{e99a}',
    },
    MaterialSymbol {
        name: "dark_mode",
        codepoint: '\u{e51c}',
    },
    MaterialSymbol {
        name: "dashboard",
        codepoint: '\u{e871}',
    },
    MaterialSymbol {
        name: "dashboard_2",
        codepoint: '\u{f3ea}',
    },
    MaterialSymbol {
        name: "dashboard_2_add",
        codepoint: '\u{ffee9}',
    },
    MaterialSymbol {
        name: "dashboard_2_edit",
        codepoint: '\u{fffd7}',
    },
    MaterialSymbol {
        name: "dashboard_2_gear",
        codepoint: '\u{fffd6}',
    },
    MaterialSymbol {
        name: "dashboard_customize",
        codepoint: '\u{e99b}',
    },
    MaterialSymbol {
        name: "data_alert",
        codepoint: '\u{f7f6}',
    },
    MaterialSymbol {
        name: "data_array",
        codepoint: '\u{ead1}',
    },
    MaterialSymbol {
        name: "data_check",
        codepoint: '\u{f7f2}',
    },
    MaterialSymbol {
        name: "data_exploration",
        codepoint: '\u{e76f}',
    },
    MaterialSymbol {
        name: "data_info_alert",
        codepoint: '\u{f7f5}',
    },
    MaterialSymbol {
        name: "data_loss_prevention",
        codepoint: '\u{e2dc}',
    },
    MaterialSymbol {
        name: "data_object",
        codepoint: '\u{ead3}',
    },
    MaterialSymbol {
        name: "data_saver_off",
        codepoint: '\u{eff2}',
    },
    MaterialSymbol {
        name: "data_saver_on",
        codepoint: '\u{eff3}',
    },
    MaterialSymbol {
        name: "data_table",
        codepoint: '\u{e99c}',
    },
    MaterialSymbol {
        name: "data_thresholding",
        codepoint: '\u{eb9f}',
    },
    MaterialSymbol {
        name: "data_usage",
        codepoint: '\u{eff2}',
    },
    MaterialSymbol {
        name: "database",
        codepoint: '\u{f20e}',
    },
    MaterialSymbol {
        name: "database_off",
        codepoint: '\u{f414}',
    },
    MaterialSymbol {
        name: "database_search",
        codepoint: '\u{f38e}',
    },
    MaterialSymbol {
        name: "database_upload",
        codepoint: '\u{f3dc}',
    },
    MaterialSymbol {
        name: "dataset",
        codepoint: '\u{f8ee}',
    },
    MaterialSymbol {
        name: "dataset_linked",
        codepoint: '\u{f8ef}',
    },
    MaterialSymbol {
        name: "date_range",
        codepoint: '\u{e916}',
    },
    MaterialSymbol {
        name: "deblur",
        codepoint: '\u{eb77}',
    },
    MaterialSymbol {
        name: "deceased",
        codepoint: '\u{e0a5}',
    },
    MaterialSymbol {
        name: "decimal_decrease",
        codepoint: '\u{f82d}',
    },
    MaterialSymbol {
        name: "decimal_increase",
        codepoint: '\u{f82c}',
    },
    MaterialSymbol {
        name: "deck",
        codepoint: '\u{ea42}',
    },
    MaterialSymbol {
        name: "dehaze",
        codepoint: '\u{e3c7}',
    },
    MaterialSymbol {
        name: "delete",
        codepoint: '\u{e92e}',
    },
    MaterialSymbol {
        name: "delete_forever",
        codepoint: '\u{e92b}',
    },
    MaterialSymbol {
        name: "delete_history",
        codepoint: '\u{f518}',
    },
    MaterialSymbol {
        name: "delete_outline",
        codepoint: '\u{e92e}',
    },
    MaterialSymbol {
        name: "delete_sweep",
        codepoint: '\u{e16c}',
    },
    MaterialSymbol {
        name: "delivery_dining",
        codepoint: '\u{eb28}',
    },
    MaterialSymbol {
        name: "delivery_truck_bolt",
        codepoint: '\u{f3a2}',
    },
    MaterialSymbol {
        name: "delivery_truck_speed",
        codepoint: '\u{f3a1}',
    },
    MaterialSymbol {
        name: "demography",
        codepoint: '\u{e489}',
    },
    MaterialSymbol {
        name: "density_large",
        codepoint: '\u{eba9}',
    },
    MaterialSymbol {
        name: "density_medium",
        codepoint: '\u{eb9e}',
    },
    MaterialSymbol {
        name: "density_small",
        codepoint: '\u{eba8}',
    },
    MaterialSymbol {
        name: "dentistry",
        codepoint: '\u{e0a6}',
    },
    MaterialSymbol {
        name: "departure_board",
        codepoint: '\u{e576}',
    },
    MaterialSymbol {
        name: "deployed_code",
        codepoint: '\u{f720}',
    },
    MaterialSymbol {
        name: "deployed_code_account",
        codepoint: '\u{f51b}',
    },
    MaterialSymbol {
        name: "deployed_code_alert",
        codepoint: '\u{f5f2}',
    },
    MaterialSymbol {
        name: "deployed_code_history",
        codepoint: '\u{f5f3}',
    },
    MaterialSymbol {
        name: "deployed_code_update",
        codepoint: '\u{f5f4}',
    },
    MaterialSymbol {
        name: "dermatology",
        codepoint: '\u{e0a7}',
    },
    MaterialSymbol {
        name: "description",
        codepoint: '\u{e873}',
    },
    MaterialSymbol {
        name: "deselect",
        codepoint: '\u{ebb6}',
    },
    MaterialSymbol {
        name: "design_services",
        codepoint: '\u{f10a}',
    },
    MaterialSymbol {
        name: "desk",
        codepoint: '\u{f8f4}',
    },
    MaterialSymbol {
        name: "deskphone",
        codepoint: '\u{f7fa}',
    },
    MaterialSymbol {
        name: "desktop_access_disabled",
        codepoint: '\u{e99d}',
    },
    MaterialSymbol {
        name: "desktop_cloud",
        codepoint: '\u{f3db}',
    },
    MaterialSymbol {
        name: "desktop_cloud_stack",
        codepoint: '\u{f3be}',
    },
    MaterialSymbol {
        name: "desktop_landscape",
        codepoint: '\u{f45e}',
    },
    MaterialSymbol {
        name: "desktop_landscape_add",
        codepoint: '\u{f439}',
    },
    MaterialSymbol {
        name: "desktop_mac",
        codepoint: '\u{e30b}',
    },
    MaterialSymbol {
        name: "desktop_portrait",
        codepoint: '\u{f45d}',
    },
    MaterialSymbol {
        name: "desktop_windows",
        codepoint: '\u{e30c}',
    },
    MaterialSymbol {
        name: "destruction",
        codepoint: '\u{f585}',
    },
    MaterialSymbol {
        name: "details",
        codepoint: '\u{e3c8}',
    },
    MaterialSymbol {
        name: "detection_and_zone",
        codepoint: '\u{e29f}',
    },
    MaterialSymbol {
        name: "detection_and_zone_off",
        codepoint: '\u{eebf}',
    },
    MaterialSymbol {
        name: "detector",
        codepoint: '\u{e282}',
    },
    MaterialSymbol {
        name: "detector_alarm",
        codepoint: '\u{e1f7}',
    },
    MaterialSymbol {
        name: "detector_battery",
        codepoint: '\u{e204}',
    },
    MaterialSymbol {
        name: "detector_co",
        codepoint: '\u{e2af}',
    },
    MaterialSymbol {
        name: "detector_offline",
        codepoint: '\u{e223}',
    },
    MaterialSymbol {
        name: "detector_smoke",
        codepoint: '\u{e285}',
    },
    MaterialSymbol {
        name: "detector_status",
        codepoint: '\u{e1e8}',
    },
    MaterialSymbol {
        name: "developer_board",
        codepoint: '\u{e30d}',
    },
    MaterialSymbol {
        name: "developer_board_off",
        codepoint: '\u{e4ff}',
    },
    MaterialSymbol {
        name: "developer_guide",
        codepoint: '\u{e99e}',
    },
    MaterialSymbol {
        name: "developer_mode",
        codepoint: '\u{f2e2}',
    },
    MaterialSymbol {
        name: "developer_mode_tv",
        codepoint: '\u{e874}',
    },
    MaterialSymbol {
        name: "device_band",
        codepoint: '\u{f2f5}',
    },
    MaterialSymbol {
        name: "device_hub",
        codepoint: '\u{e335}',
    },
    MaterialSymbol {
        name: "device_reset",
        codepoint: '\u{e8b3}',
    },
    MaterialSymbol {
        name: "device_swoosh_star",
        codepoint: '\u{ffeb8}',
    },
    MaterialSymbol {
        name: "device_thermostat",
        codepoint: '\u{e1ff}',
    },
    MaterialSymbol {
        name: "device_unknown",
        codepoint: '\u{f2e1}',
    },
    MaterialSymbol {
        name: "devices",
        codepoint: '\u{e326}',
    },
    MaterialSymbol {
        name: "devices_fold",
        codepoint: '\u{ebde}',
    },
    MaterialSymbol {
        name: "devices_fold_2",
        codepoint: '\u{f406}',
    },
    MaterialSymbol {
        name: "devices_off",
        codepoint: '\u{f7a5}',
    },
    MaterialSymbol {
        name: "devices_other",
        codepoint: '\u{e337}',
    },
    MaterialSymbol {
        name: "devices_wearables",
        codepoint: '\u{f6ab}',
    },
    MaterialSymbol {
        name: "dew_point",
        codepoint: '\u{f879}',
    },
    MaterialSymbol {
        name: "diagnosis",
        codepoint: '\u{e0a8}',
    },
    MaterialSymbol {
        name: "diagonal_line",
        codepoint: '\u{f41e}',
    },
    MaterialSymbol {
        name: "dialer_sip",
        codepoint: '\u{e0bb}',
    },
    MaterialSymbol {
        name: "dialogs",
        codepoint: '\u{e99f}',
    },
    MaterialSymbol {
        name: "dialpad",
        codepoint: '\u{e0bc}',
    },
    MaterialSymbol {
        name: "diamond",
        codepoint: '\u{ead5}',
    },
    MaterialSymbol {
        name: "diamond_shine",
        codepoint: '\u{f2b2}',
    },
    MaterialSymbol {
        name: "dictionary",
        codepoint: '\u{f539}',
    },
    MaterialSymbol {
        name: "difference",
        codepoint: '\u{eb7d}',
    },
    MaterialSymbol {
        name: "digital_out_of_home",
        codepoint: '\u{f1de}',
    },
    MaterialSymbol {
        name: "digital_wellbeing",
        codepoint: '\u{ef86}',
    },
    MaterialSymbol {
        name: "dine_heart",
        codepoint: '\u{f29c}',
    },
    MaterialSymbol {
        name: "dine_in",
        codepoint: '\u{f295}',
    },
    MaterialSymbol {
        name: "dine_lamp",
        codepoint: '\u{f29b}',
    },
    MaterialSymbol {
        name: "dining",
        codepoint: '\u{eff4}',
    },
    MaterialSymbol {
        name: "dinner_dining",
        codepoint: '\u{ea57}',
    },
    MaterialSymbol {
        name: "directions",
        codepoint: '\u{e52e}',
    },
    MaterialSymbol {
        name: "directions_alt",
        codepoint: '\u{f880}',
    },
    MaterialSymbol {
        name: "directions_alt_off",
        codepoint: '\u{f881}',
    },
    MaterialSymbol {
        name: "directions_bike",
        codepoint: '\u{e52f}',
    },
    MaterialSymbol {
        name: "directions_boat",
        codepoint: '\u{eff5}',
    },
    MaterialSymbol {
        name: "directions_boat_filled",
        codepoint: '\u{eff5}',
    },
    MaterialSymbol {
        name: "directions_bus",
        codepoint: '\u{eff6}',
    },
    MaterialSymbol {
        name: "directions_bus_filled",
        codepoint: '\u{eff6}',
    },
    MaterialSymbol {
        name: "directions_car",
        codepoint: '\u{eff7}',
    },
    MaterialSymbol {
        name: "directions_car_filled",
        codepoint: '\u{eff7}',
    },
    MaterialSymbol {
        name: "directions_off",
        codepoint: '\u{f10f}',
    },
    MaterialSymbol {
        name: "directions_railway",
        codepoint: '\u{eff8}',
    },
    MaterialSymbol {
        name: "directions_railway_2",
        codepoint: '\u{f462}',
    },
    MaterialSymbol {
        name: "directions_railway_filled",
        codepoint: '\u{eff8}',
    },
    MaterialSymbol {
        name: "directions_run",
        codepoint: '\u{e566}',
    },
    MaterialSymbol {
        name: "directions_subway",
        codepoint: '\u{effa}',
    },
    MaterialSymbol {
        name: "directions_subway_filled",
        codepoint: '\u{effa}',
    },
    MaterialSymbol {
        name: "directions_transit",
        codepoint: '\u{effa}',
    },
    MaterialSymbol {
        name: "directions_transit_filled",
        codepoint: '\u{effa}',
    },
    MaterialSymbol {
        name: "directions_walk",
        codepoint: '\u{e536}',
    },
    MaterialSymbol {
        name: "directory_sync",
        codepoint: '\u{e394}',
    },
    MaterialSymbol {
        name: "dirty_lens",
        codepoint: '\u{ef4b}',
    },
    MaterialSymbol {
        name: "disabled_by_default",
        codepoint: '\u{f230}',
    },
    MaterialSymbol {
        name: "disabled_visible",
        codepoint: '\u{e76e}',
    },
    MaterialSymbol {
        name: "disc_full",
        codepoint: '\u{e610}',
    },
    MaterialSymbol {
        name: "discover_tune",
        codepoint: '\u{e018}',
    },
    MaterialSymbol {
        name: "dishwasher",
        codepoint: '\u{e9a0}',
    },
    MaterialSymbol {
        name: "dishwasher_gen",
        codepoint: '\u{e832}',
    },
    MaterialSymbol {
        name: "display_add",
        codepoint: '\u{ffed2}',
    },
    MaterialSymbol {
        name: "display_external_input",
        codepoint: '\u{f7e7}',
    },
    MaterialSymbol {
        name: "display_group",
        codepoint: '\u{ffeaa}',
    },
    MaterialSymbol {
        name: "display_settings",
        codepoint: '\u{eb97}',
    },
    MaterialSymbol {
        name: "distance",
        codepoint: '\u{f6ea}',
    },
    MaterialSymbol {
        name: "diversity_1",
        codepoint: '\u{f8d7}',
    },
    MaterialSymbol {
        name: "diversity_2",
        codepoint: '\u{f8d8}',
    },
    MaterialSymbol {
        name: "diversity_3",
        codepoint: '\u{f8d9}',
    },
    MaterialSymbol {
        name: "diversity_4",
        codepoint: '\u{f857}',
    },
    MaterialSymbol {
        name: "dns",
        codepoint: '\u{e875}',
    },
    MaterialSymbol {
        name: "do_disturb",
        codepoint: '\u{f08c}',
    },
    MaterialSymbol {
        name: "do_disturb_alt",
        codepoint: '\u{f08d}',
    },
    MaterialSymbol {
        name: "do_disturb_off",
        codepoint: '\u{f08e}',
    },
    MaterialSymbol {
        name: "do_disturb_on",
        codepoint: '\u{f08f}',
    },
    MaterialSymbol {
        name: "do_not_disturb",
        codepoint: '\u{f08d}',
    },
    MaterialSymbol {
        name: "do_not_disturb_alt",
        codepoint: '\u{f08c}',
    },
    MaterialSymbol {
        name: "do_not_disturb_off",
        codepoint: '\u{f08e}',
    },
    MaterialSymbol {
        name: "do_not_disturb_on",
        codepoint: '\u{f08f}',
    },
    MaterialSymbol {
        name: "do_not_disturb_on_total_silence",
        codepoint: '\u{effb}',
    },
    MaterialSymbol {
        name: "do_not_step",
        codepoint: '\u{f19f}',
    },
    MaterialSymbol {
        name: "do_not_touch",
        codepoint: '\u{f1b0}',
    },
    MaterialSymbol {
        name: "dock",
        codepoint: '\u{f2e0}',
    },
    MaterialSymbol {
        name: "dock_to_bottom",
        codepoint: '\u{f7e6}',
    },
    MaterialSymbol {
        name: "dock_to_left",
        codepoint: '\u{f7e5}',
    },
    MaterialSymbol {
        name: "dock_to_right",
        codepoint: '\u{f7e4}',
    },
    MaterialSymbol {
        name: "docs",
        codepoint: '\u{ea7d}',
    },
    MaterialSymbol {
        name: "docs_add_on",
        codepoint: '\u{f0c2}',
    },
    MaterialSymbol {
        name: "docs_apps_script",
        codepoint: '\u{f0c3}',
    },
    MaterialSymbol {
        name: "document_scanner",
        codepoint: '\u{e5fa}',
    },
    MaterialSymbol {
        name: "document_search",
        codepoint: '\u{f385}',
    },
    MaterialSymbol {
        name: "document_share",
        codepoint: '\u{ffea6}',
    },
    MaterialSymbol {
        name: "domain",
        codepoint: '\u{e7ee}',
    },
    MaterialSymbol {
        name: "domain_add",
        codepoint: '\u{eb62}',
    },
    MaterialSymbol {
        name: "domain_disabled",
        codepoint: '\u{e0ef}',
    },
    MaterialSymbol {
        name: "domain_disabled_check",
        codepoint: '\u{ffec6}',
    },
    MaterialSymbol {
        name: "domain_verification",
        codepoint: '\u{ef4c}',
    },
    MaterialSymbol {
        name: "domain_verification_off",
        codepoint: '\u{f7b0}',
    },
    MaterialSymbol {
        name: "domino_mask",
        codepoint: '\u{f5e4}',
    },
    MaterialSymbol {
        name: "done",
        codepoint: '\u{e876}',
    },
    MaterialSymbol {
        name: "done_all",
        codepoint: '\u{e877}',
    },
    MaterialSymbol {
        name: "done_outline",
        codepoint: '\u{e92f}',
    },
    MaterialSymbol {
        name: "donut_large",
        codepoint: '\u{e917}',
    },
    MaterialSymbol {
        name: "donut_small",
        codepoint: '\u{e918}',
    },
    MaterialSymbol {
        name: "door_back",
        codepoint: '\u{effc}',
    },
    MaterialSymbol {
        name: "door_front",
        codepoint: '\u{effd}',
    },
    MaterialSymbol {
        name: "door_open",
        codepoint: '\u{e77c}',
    },
    MaterialSymbol {
        name: "door_sensor",
        codepoint: '\u{e28a}',
    },
    MaterialSymbol {
        name: "door_sliding",
        codepoint: '\u{effe}',
    },
    MaterialSymbol {
        name: "doorbell",
        codepoint: '\u{efff}',
    },
    MaterialSymbol {
        name: "doorbell_3p",
        codepoint: '\u{e1e7}',
    },
    MaterialSymbol {
        name: "doorbell_chime",
        codepoint: '\u{e1f3}',
    },
    MaterialSymbol {
        name: "double_arrow",
        codepoint: '\u{ea50}',
    },
    MaterialSymbol {
        name: "downhill_skiing",
        codepoint: '\u{e509}',
    },
    MaterialSymbol {
        name: "download",
        codepoint: '\u{f090}',
    },
    MaterialSymbol {
        name: "download_2",
        codepoint: '\u{f523}',
    },
    MaterialSymbol {
        name: "download_done",
        codepoint: '\u{f091}',
    },
    MaterialSymbol {
        name: "download_for_offline",
        codepoint: '\u{f000}',
    },
    MaterialSymbol {
        name: "downloading",
        codepoint: '\u{f001}',
    },
    MaterialSymbol {
        name: "draft",
        codepoint: '\u{e66d}',
    },
    MaterialSymbol {
        name: "draft_orders",
        codepoint: '\u{e7b3}',
    },
    MaterialSymbol {
        name: "drafts",
        codepoint: '\u{e151}',
    },
    MaterialSymbol {
        name: "drag_click",
        codepoint: '\u{f71f}',
    },
    MaterialSymbol {
        name: "drag_handle",
        codepoint: '\u{e25d}',
    },
    MaterialSymbol {
        name: "drag_indicator",
        codepoint: '\u{e945}',
    },
    MaterialSymbol {
        name: "drag_pan",
        codepoint: '\u{f71e}',
    },
    MaterialSymbol {
        name: "draw",
        codepoint: '\u{e746}',
    },
    MaterialSymbol {
        name: "draw_abstract",
        codepoint: '\u{f7f8}',
    },
    MaterialSymbol {
        name: "draw_collage",
        codepoint: '\u{f7f7}',
    },
    MaterialSymbol {
        name: "drawing_recognition",
        codepoint: '\u{eb00}',
    },
    MaterialSymbol {
        name: "dresser",
        codepoint: '\u{e210}',
    },
    MaterialSymbol {
        name: "drive_eta",
        codepoint: '\u{eff7}',
    },
    MaterialSymbol {
        name: "drive_export",
        codepoint: '\u{f41d}',
    },
    MaterialSymbol {
        name: "drive_file_move",
        codepoint: '\u{e9a1}',
    },
    MaterialSymbol {
        name: "drive_file_move_outline",
        codepoint: '\u{e9a1}',
    },
    MaterialSymbol {
        name: "drive_file_move_rtl",
        codepoint: '\u{e9a1}',
    },
    MaterialSymbol {
        name: "drive_file_rename",
        codepoint: '\u{e676}',
    },
    MaterialSymbol {
        name: "drive_file_rename_outline",
        codepoint: '\u{e9a2}',
    },
    MaterialSymbol {
        name: "drive_folder_upload",
        codepoint: '\u{e9a3}',
    },
    MaterialSymbol {
        name: "drone",
        codepoint: '\u{f25a}',
    },
    MaterialSymbol {
        name: "drone_2",
        codepoint: '\u{f259}',
    },
    MaterialSymbol {
        name: "dropdown",
        codepoint: '\u{e9a4}',
    },
    MaterialSymbol {
        name: "dropdown_menu",
        codepoint: '\u{ffef0}',
    },
    MaterialSymbol {
        name: "dropper_eye",
        codepoint: '\u{f351}',
    },
    MaterialSymbol {
        name: "dry",
        codepoint: '\u{f1b3}',
    },
    MaterialSymbol {
        name: "dry_cleaning",
        codepoint: '\u{ea58}',
    },
    MaterialSymbol {
        name: "dual_screen",
        codepoint: '\u{f6cf}',
    },
    MaterialSymbol {
        name: "duo",
        codepoint: '\u{e9a5}',
    },
    MaterialSymbol {
        name: "dvr",
        codepoint: '\u{e1b2}',
    },
    MaterialSymbol {
        name: "dynamic_feed",
        codepoint: '\u{ea14}',
    },
    MaterialSymbol {
        name: "dynamic_form",
        codepoint: '\u{f1bf}',
    },
    MaterialSymbol {
        name: "e911_avatar",
        codepoint: '\u{f11a}',
    },
    MaterialSymbol {
        name: "e911_emergency",
        codepoint: '\u{f119}',
    },
    MaterialSymbol {
        name: "e_mobiledata",
        codepoint: '\u{f002}',
    },
    MaterialSymbol {
        name: "e_mobiledata_badge",
        codepoint: '\u{f7e3}',
    },
    MaterialSymbol {
        name: "ear_sound",
        codepoint: '\u{f356}',
    },
    MaterialSymbol {
        name: "earbud_case",
        codepoint: '\u{f327}',
    },
    MaterialSymbol {
        name: "earbud_left",
        codepoint: '\u{f326}',
    },
    MaterialSymbol {
        name: "earbud_right",
        codepoint: '\u{f325}',
    },
    MaterialSymbol {
        name: "earbuds",
        codepoint: '\u{f003}',
    },
    MaterialSymbol {
        name: "earbuds_2",
        codepoint: '\u{f324}',
    },
    MaterialSymbol {
        name: "earbuds_battery",
        codepoint: '\u{f004}',
    },
    MaterialSymbol {
        name: "early_on",
        codepoint: '\u{e2ba}',
    },
    MaterialSymbol {
        name: "earthquake",
        codepoint: '\u{f64f}',
    },
    MaterialSymbol {
        name: "east",
        codepoint: '\u{f1df}',
    },
    MaterialSymbol {
        name: "ecg",
        codepoint: '\u{f80f}',
    },
    MaterialSymbol {
        name: "ecg_heart",
        codepoint: '\u{f6e9}',
    },
    MaterialSymbol {
        name: "eco",
        codepoint: '\u{ea35}',
    },
    MaterialSymbol {
        name: "eda",
        codepoint: '\u{f6e8}',
    },
    MaterialSymbol {
        name: "edgesensor_high",
        codepoint: '\u{f2ef}',
    },
    MaterialSymbol {
        name: "edgesensor_low",
        codepoint: '\u{f2ee}',
    },
    MaterialSymbol {
        name: "edit",
        codepoint: '\u{f097}',
    },
    MaterialSymbol {
        name: "edit_arrow_down",
        codepoint: '\u{f380}',
    },
    MaterialSymbol {
        name: "edit_arrow_up",
        codepoint: '\u{f37f}',
    },
    MaterialSymbol {
        name: "edit_attributes",
        codepoint: '\u{e578}',
    },
    MaterialSymbol {
        name: "edit_audio",
        codepoint: '\u{f42d}',
    },
    MaterialSymbol {
        name: "edit_calendar",
        codepoint: '\u{e742}',
    },
    MaterialSymbol {
        name: "edit_document",
        codepoint: '\u{f88c}',
    },
    MaterialSymbol {
        name: "edit_line",
        codepoint: '\u{ffea5}',
    },
    MaterialSymbol {
        name: "edit_location",
        codepoint: '\u{e568}',
    },
    MaterialSymbol {
        name: "edit_location_alt",
        codepoint: '\u{e1c5}',
    },
    MaterialSymbol {
        name: "edit_note",
        codepoint: '\u{e745}',
    },
    MaterialSymbol {
        name: "edit_notifications",
        codepoint: '\u{e525}',
    },
    MaterialSymbol {
        name: "edit_off",
        codepoint: '\u{e950}',
    },
    MaterialSymbol {
        name: "edit_road",
        codepoint: '\u{ef4d}',
    },
    MaterialSymbol {
        name: "edit_square",
        codepoint: '\u{f88d}',
    },
    MaterialSymbol {
        name: "editor_choice",
        codepoint: '\u{f528}',
    },
    MaterialSymbol {
        name: "egg",
        codepoint: '\u{eacc}',
    },
    MaterialSymbol {
        name: "egg_alt",
        codepoint: '\u{eac8}',
    },
    MaterialSymbol {
        name: "eject",
        codepoint: '\u{e8fb}',
    },
    MaterialSymbol {
        name: "elderly",
        codepoint: '\u{f21a}',
    },
    MaterialSymbol {
        name: "elderly_woman",
        codepoint: '\u{eb69}',
    },
    MaterialSymbol {
        name: "electric_bike",
        codepoint: '\u{eb1b}',
    },
    MaterialSymbol {
        name: "electric_bolt",
        codepoint: '\u{ec1c}',
    },
    MaterialSymbol {
        name: "electric_car",
        codepoint: '\u{eb1c}',
    },
    MaterialSymbol {
        name: "electric_meter",
        codepoint: '\u{ec1b}',
    },
    MaterialSymbol {
        name: "electric_moped",
        codepoint: '\u{eb1d}',
    },
    MaterialSymbol {
        name: "electric_rickshaw",
        codepoint: '\u{eb1e}',
    },
    MaterialSymbol {
        name: "electric_scooter",
        codepoint: '\u{eb1f}',
    },
    MaterialSymbol {
        name: "electrical_services",
        codepoint: '\u{f102}',
    },
    MaterialSymbol {
        name: "elevation",
        codepoint: '\u{f6e7}',
    },
    MaterialSymbol {
        name: "elevator",
        codepoint: '\u{f1a0}',
    },
    MaterialSymbol {
        name: "email",
        codepoint: '\u{e159}',
    },
    MaterialSymbol {
        name: "emergency",
        codepoint: '\u{e1eb}',
    },
    MaterialSymbol {
        name: "emergency_heat",
        codepoint: '\u{f15d}',
    },
    MaterialSymbol {
        name: "emergency_heat_2",
        codepoint: '\u{f4e5}',
    },
    MaterialSymbol {
        name: "emergency_home",
        codepoint: '\u{e82a}',
    },
    MaterialSymbol {
        name: "emergency_recording",
        codepoint: '\u{ebf4}',
    },
    MaterialSymbol {
        name: "emergency_share",
        codepoint: '\u{ebf6}',
    },
    MaterialSymbol {
        name: "emergency_share_off",
        codepoint: '\u{f59e}',
    },
    MaterialSymbol {
        name: "emoji_emotions",
        codepoint: '\u{ea22}',
    },
    MaterialSymbol {
        name: "emoji_events",
        codepoint: '\u{ea23}',
    },
    MaterialSymbol {
        name: "emoji_flags",
        codepoint: '\u{f0c6}',
    },
    MaterialSymbol {
        name: "emoji_food_beverage",
        codepoint: '\u{ea1b}',
    },
    MaterialSymbol {
        name: "emoji_language",
        codepoint: '\u{f4cd}',
    },
    MaterialSymbol {
        name: "emoji_nature",
        codepoint: '\u{ea1c}',
    },
    MaterialSymbol {
        name: "emoji_objects",
        codepoint: '\u{ea24}',
    },
    MaterialSymbol {
        name: "emoji_people",
        codepoint: '\u{ea1d}',
    },
    MaterialSymbol {
        name: "emoji_symbols",
        codepoint: '\u{ea1e}',
    },
    MaterialSymbol {
        name: "emoji_transportation",
        codepoint: '\u{ea1f}',
    },
    MaterialSymbol {
        name: "emoticon",
        codepoint: '\u{e5f3}',
    },
    MaterialSymbol {
        name: "empty_dashboard",
        codepoint: '\u{f844}',
    },
    MaterialSymbol {
        name: "enable",
        codepoint: '\u{f188}',
    },
    MaterialSymbol {
        name: "encrypted",
        codepoint: '\u{e593}',
    },
    MaterialSymbol {
        name: "encrypted_add",
        codepoint: '\u{f429}',
    },
    MaterialSymbol {
        name: "encrypted_add_circle",
        codepoint: '\u{f42a}',
    },
    MaterialSymbol {
        name: "encrypted_minus_circle",
        codepoint: '\u{f428}',
    },
    MaterialSymbol {
        name: "encrypted_off",
        codepoint: '\u{f427}',
    },
    MaterialSymbol {
        name: "endocrinology",
        codepoint: '\u{e0a9}',
    },
    MaterialSymbol {
        name: "energy",
        codepoint: '\u{e9a6}',
    },
    MaterialSymbol {
        name: "energy_program_saving",
        codepoint: '\u{f15f}',
    },
    MaterialSymbol {
        name: "energy_program_time_used",
        codepoint: '\u{f161}',
    },
    MaterialSymbol {
        name: "energy_savings_leaf",
        codepoint: '\u{ec1a}',
    },
    MaterialSymbol {
        name: "engineering",
        codepoint: '\u{ea3d}',
    },
    MaterialSymbol {
        name: "enhanced_encryption",
        codepoint: '\u{e63f}',
    },
    MaterialSymbol {
        name: "ent",
        codepoint: '\u{e0aa}',
    },
    MaterialSymbol {
        name: "enterprise",
        codepoint: '\u{e70e}',
    },
    MaterialSymbol {
        name: "enterprise_off",
        codepoint: '\u{eb4d}',
    },
    MaterialSymbol {
        name: "equal",
        codepoint: '\u{f77b}',
    },
    MaterialSymbol {
        name: "equalizer",
        codepoint: '\u{e01d}',
    },
    MaterialSymbol {
        name: "eraser_size_1",
        codepoint: '\u{f3fc}',
    },
    MaterialSymbol {
        name: "eraser_size_2",
        codepoint: '\u{f3fb}',
    },
    MaterialSymbol {
        name: "eraser_size_3",
        codepoint: '\u{f3fa}',
    },
    MaterialSymbol {
        name: "eraser_size_4",
        codepoint: '\u{f3f9}',
    },
    MaterialSymbol {
        name: "eraser_size_5",
        codepoint: '\u{f3f8}',
    },
    MaterialSymbol {
        name: "error",
        codepoint: '\u{f8b6}',
    },
    MaterialSymbol {
        name: "error_circle_rounded",
        codepoint: '\u{f8b6}',
    },
    MaterialSymbol {
        name: "error_med",
        codepoint: '\u{e49b}',
    },
    MaterialSymbol {
        name: "error_outline",
        codepoint: '\u{f8b6}',
    },
    MaterialSymbol {
        name: "escalator",
        codepoint: '\u{f1a1}',
    },
    MaterialSymbol {
        name: "escalator_warning",
        codepoint: '\u{f1ac}',
    },
    MaterialSymbol {
        name: "euro",
        codepoint: '\u{ea15}',
    },
    MaterialSymbol {
        name: "euro_symbol",
        codepoint: '\u{e926}',
    },
    MaterialSymbol {
        name: "ev_charger",
        codepoint: '\u{e56d}',
    },
    MaterialSymbol {
        name: "ev_mobiledata_badge",
        codepoint: '\u{f7e2}',
    },
    MaterialSymbol {
        name: "ev_shadow",
        codepoint: '\u{ef8f}',
    },
    MaterialSymbol {
        name: "ev_shadow_add",
        codepoint: '\u{f580}',
    },
    MaterialSymbol {
        name: "ev_shadow_minus",
        codepoint: '\u{f57f}',
    },
    MaterialSymbol {
        name: "ev_station",
        codepoint: '\u{e56d}',
    },
    MaterialSymbol {
        name: "event",
        codepoint: '\u{e878}',
    },
    MaterialSymbol {
        name: "event_available",
        codepoint: '\u{e614}',
    },
    MaterialSymbol {
        name: "event_busy",
        codepoint: '\u{e615}',
    },
    MaterialSymbol {
        name: "event_list",
        codepoint: '\u{f683}',
    },
    MaterialSymbol {
        name: "event_note",
        codepoint: '\u{e616}',
    },
    MaterialSymbol {
        name: "event_repeat",
        codepoint: '\u{eb7b}',
    },
    MaterialSymbol {
        name: "event_seat",
        codepoint: '\u{e903}',
    },
    MaterialSymbol {
        name: "event_upcoming",
        codepoint: '\u{f238}',
    },
    MaterialSymbol {
        name: "exclamation",
        codepoint: '\u{f22f}',
    },
    MaterialSymbol {
        name: "exercise",
        codepoint: '\u{f6e6}',
    },
    MaterialSymbol {
        name: "exit_to_app",
        codepoint: '\u{e879}',
    },
    MaterialSymbol {
        name: "expand",
        codepoint: '\u{e94f}',
    },
    MaterialSymbol {
        name: "expand_all",
        codepoint: '\u{e946}',
    },
    MaterialSymbol {
        name: "expand_circle_down",
        codepoint: '\u{e7cd}',
    },
    MaterialSymbol {
        name: "expand_circle_right",
        codepoint: '\u{f591}',
    },
    MaterialSymbol {
        name: "expand_circle_up",
        codepoint: '\u{f5d2}',
    },
    MaterialSymbol {
        name: "expand_content",
        codepoint: '\u{f830}',
    },
    MaterialSymbol {
        name: "expand_less",
        codepoint: '\u{e5ce}',
    },
    MaterialSymbol {
        name: "expand_more",
        codepoint: '\u{e5cf}',
    },
    MaterialSymbol {
        name: "expansion_panels",
        codepoint: '\u{ef90}',
    },
    MaterialSymbol {
        name: "expension_panels",
        codepoint: '\u{ef90}',
    },
    MaterialSymbol {
        name: "experiment",
        codepoint: '\u{e686}',
    },
    MaterialSymbol {
        name: "explicit",
        codepoint: '\u{e01e}',
    },
    MaterialSymbol {
        name: "explore",
        codepoint: '\u{e87a}',
    },
    MaterialSymbol {
        name: "explore_nearby",
        codepoint: '\u{e538}',
    },
    MaterialSymbol {
        name: "explore_off",
        codepoint: '\u{e9a8}',
    },
    MaterialSymbol {
        name: "explosion",
        codepoint: '\u{f685}',
    },
    MaterialSymbol {
        name: "export_notes",
        codepoint: '\u{e0ac}',
    },
    MaterialSymbol {
        name: "exposure",
        codepoint: '\u{e3f6}',
    },
    MaterialSymbol {
        name: "exposure_neg_1",
        codepoint: '\u{e3cb}',
    },
    MaterialSymbol {
        name: "exposure_neg_2",
        codepoint: '\u{e3cc}',
    },
    MaterialSymbol {
        name: "exposure_plus_1",
        codepoint: '\u{e800}',
    },
    MaterialSymbol {
        name: "exposure_plus_2",
        codepoint: '\u{e3ce}',
    },
    MaterialSymbol {
        name: "exposure_zero",
        codepoint: '\u{e3cf}',
    },
    MaterialSymbol {
        name: "extension",
        codepoint: '\u{e87b}',
    },
    MaterialSymbol {
        name: "extension_off",
        codepoint: '\u{e4f5}',
    },
    MaterialSymbol {
        name: "eye_tracking",
        codepoint: '\u{f4c9}',
    },
    MaterialSymbol {
        name: "eyebrow",
        codepoint: '\u{eeb3}',
    },
    MaterialSymbol {
        name: "eyeglasses",
        codepoint: '\u{f6ee}',
    },
    MaterialSymbol {
        name: "eyeglasses_2",
        codepoint: '\u{f2c7}',
    },
    MaterialSymbol {
        name: "eyeglasses_2_sound",
        codepoint: '\u{f265}',
    },
    MaterialSymbol {
        name: "eyeglasses_3",
        codepoint: '\u{ffef1}',
    },
    MaterialSymbol {
        name: "face",
        codepoint: '\u{f008}',
    },
    MaterialSymbol {
        name: "face_2",
        codepoint: '\u{f8da}',
    },
    MaterialSymbol {
        name: "face_3",
        codepoint: '\u{f8db}',
    },
    MaterialSymbol {
        name: "face_4",
        codepoint: '\u{f8dc}',
    },
    MaterialSymbol {
        name: "face_5",
        codepoint: '\u{f8dd}',
    },
    MaterialSymbol {
        name: "face_6",
        codepoint: '\u{f8de}',
    },
    MaterialSymbol {
        name: "face_down",
        codepoint: '\u{f402}',
    },
    MaterialSymbol {
        name: "face_left",
        codepoint: '\u{f401}',
    },
    MaterialSymbol {
        name: "face_nod",
        codepoint: '\u{f400}',
    },
    MaterialSymbol {
        name: "face_retouching_natural",
        codepoint: '\u{ef4e}',
    },
    MaterialSymbol {
        name: "face_retouching_off",
        codepoint: '\u{f007}',
    },
    MaterialSymbol {
        name: "face_right",
        codepoint: '\u{f3ff}',
    },
    MaterialSymbol {
        name: "face_shake",
        codepoint: '\u{f3fe}',
    },
    MaterialSymbol {
        name: "face_unlock",
        codepoint: '\u{f008}',
    },
    MaterialSymbol {
        name: "face_up",
        codepoint: '\u{f3fd}',
    },
    MaterialSymbol {
        name: "fact_check",
        codepoint: '\u{f0c5}',
    },
    MaterialSymbol {
        name: "factory",
        codepoint: '\u{ebbc}',
    },
    MaterialSymbol {
        name: "falling",
        codepoint: '\u{f60d}',
    },
    MaterialSymbol {
        name: "familiar_face_and_zone",
        codepoint: '\u{e21c}',
    },
    MaterialSymbol {
        name: "family_group",
        codepoint: '\u{eef2}',
    },
    MaterialSymbol {
        name: "family_history",
        codepoint: '\u{e0ad}',
    },
    MaterialSymbol {
        name: "family_home",
        codepoint: '\u{eb26}',
    },
    MaterialSymbol {
        name: "family_link",
        codepoint: '\u{eb19}',
    },
    MaterialSymbol {
        name: "family_restroom",
        codepoint: '\u{f1a2}',
    },
    MaterialSymbol {
        name: "family_star",
        codepoint: '\u{f527}',
    },
    MaterialSymbol {
        name: "fan_focus",
        codepoint: '\u{f334}',
    },
    MaterialSymbol {
        name: "fan_indirect",
        codepoint: '\u{f333}',
    },
    MaterialSymbol {
        name: "farsight_digital",
        codepoint: '\u{f559}',
    },
    MaterialSymbol {
        name: "fast_forward",
        codepoint: '\u{e01f}',
    },
    MaterialSymbol {
        name: "fast_rewind",
        codepoint: '\u{e020}',
    },
    MaterialSymbol {
        name: "fastfood",
        codepoint: '\u{e57a}',
    },
    MaterialSymbol {
        name: "faucet",
        codepoint: '\u{e278}',
    },
    MaterialSymbol {
        name: "favorite",
        codepoint: '\u{e87e}',
    },
    MaterialSymbol {
        name: "favorite_border",
        codepoint: '\u{e87e}',
    },
    MaterialSymbol {
        name: "fax",
        codepoint: '\u{ead8}',
    },
    MaterialSymbol {
        name: "feature_search",
        codepoint: '\u{e9a9}',
    },
    MaterialSymbol {
        name: "featured_play_list",
        codepoint: '\u{e06d}',
    },
    MaterialSymbol {
        name: "featured_seasonal_and_gifts",
        codepoint: '\u{ef91}',
    },
    MaterialSymbol {
        name: "featured_video",
        codepoint: '\u{e06e}',
    },
    MaterialSymbol {
        name: "feed",
        codepoint: '\u{f009}',
    },
    MaterialSymbol {
        name: "feedback",
        codepoint: '\u{e87f}',
    },
    MaterialSymbol {
        name: "female",
        codepoint: '\u{e590}',
    },
    MaterialSymbol {
        name: "femur",
        codepoint: '\u{f891}',
    },
    MaterialSymbol {
        name: "femur_alt",
        codepoint: '\u{f892}',
    },
    MaterialSymbol {
        name: "fence",
        codepoint: '\u{f1f6}',
    },
    MaterialSymbol {
        name: "fertile",
        codepoint: '\u{f6e5}',
    },
    MaterialSymbol {
        name: "festival",
        codepoint: '\u{ea68}',
    },
    MaterialSymbol {
        name: "fiber_dvr",
        codepoint: '\u{e05d}',
    },
    MaterialSymbol {
        name: "fiber_manual_record",
        codepoint: '\u{e061}',
    },
    MaterialSymbol {
        name: "fiber_new",
        codepoint: '\u{e05e}',
    },
    MaterialSymbol {
        name: "fiber_pin",
        codepoint: '\u{e06a}',
    },
    MaterialSymbol {
        name: "fiber_smart_record",
        codepoint: '\u{e062}',
    },
    MaterialSymbol {
        name: "file_copy",
        codepoint: '\u{e173}',
    },
    MaterialSymbol {
        name: "file_copy_off",
        codepoint: '\u{f4d8}',
    },
    MaterialSymbol {
        name: "file_download",
        codepoint: '\u{f090}',
    },
    MaterialSymbol {
        name: "file_download_done",
        codepoint: '\u{f091}',
    },
    MaterialSymbol {
        name: "file_download_off",
        codepoint: '\u{e4fe}',
    },
    MaterialSymbol {
        name: "file_export",
        codepoint: '\u{f3b2}',
    },
    MaterialSymbol {
        name: "file_json",
        codepoint: '\u{f3bb}',
    },
    MaterialSymbol {
        name: "file_map",
        codepoint: '\u{e2c5}',
    },
    MaterialSymbol {
        name: "file_map_stack",
        codepoint: '\u{f3e2}',
    },
    MaterialSymbol {
        name: "file_open",
        codepoint: '\u{eaf3}',
    },
    MaterialSymbol {
        name: "file_png",
        codepoint: '\u{f3bc}',
    },
    MaterialSymbol {
        name: "file_present",
        codepoint: '\u{ea0e}',
    },
    MaterialSymbol {
        name: "file_save",
        codepoint: '\u{f17f}',
    },
    MaterialSymbol {
        name: "file_save_off",
        codepoint: '\u{e505}',
    },
    MaterialSymbol {
        name: "file_upload",
        codepoint: '\u{f09b}',
    },
    MaterialSymbol {
        name: "file_upload_off",
        codepoint: '\u{f886}',
    },
    MaterialSymbol {
        name: "files",
        codepoint: '\u{ea85}',
    },
    MaterialSymbol {
        name: "filter",
        codepoint: '\u{e3d3}',
    },
    MaterialSymbol {
        name: "filter_1",
        codepoint: '\u{e3d0}',
    },
    MaterialSymbol {
        name: "filter_2",
        codepoint: '\u{e3d1}',
    },
    MaterialSymbol {
        name: "filter_3",
        codepoint: '\u{e3d2}',
    },
    MaterialSymbol {
        name: "filter_4",
        codepoint: '\u{e3d4}',
    },
    MaterialSymbol {
        name: "filter_5",
        codepoint: '\u{e3d5}',
    },
    MaterialSymbol {
        name: "filter_6",
        codepoint: '\u{e3d6}',
    },
    MaterialSymbol {
        name: "filter_7",
        codepoint: '\u{e3d7}',
    },
    MaterialSymbol {
        name: "filter_8",
        codepoint: '\u{e3d8}',
    },
    MaterialSymbol {
        name: "filter_9",
        codepoint: '\u{e3d9}',
    },
    MaterialSymbol {
        name: "filter_9_plus",
        codepoint: '\u{e3da}',
    },
    MaterialSymbol {
        name: "filter_alt",
        codepoint: '\u{ef4f}',
    },
    MaterialSymbol {
        name: "filter_alt_off",
        codepoint: '\u{eb32}',
    },
    MaterialSymbol {
        name: "filter_arrow_right",
        codepoint: '\u{f3d1}',
    },
    MaterialSymbol {
        name: "filter_b_and_w",
        codepoint: '\u{e3db}',
    },
    MaterialSymbol {
        name: "filter_cancel",
        codepoint: '\u{ffea4}',
    },
    MaterialSymbol {
        name: "filter_center_focus",
        codepoint: '\u{e3dc}',
    },
    MaterialSymbol {
        name: "filter_drama",
        codepoint: '\u{e3dd}',
    },
    MaterialSymbol {
        name: "filter_frames",
        codepoint: '\u{e3de}',
    },
    MaterialSymbol {
        name: "filter_hdr",
        codepoint: '\u{e3df}',
    },
    MaterialSymbol {
        name: "filter_list",
        codepoint: '\u{e152}',
    },
    MaterialSymbol {
        name: "filter_list_alt",
        codepoint: '\u{e94e}',
    },
    MaterialSymbol {
        name: "filter_list_off",
        codepoint: '\u{eb57}',
    },
    MaterialSymbol {
        name: "filter_none",
        codepoint: '\u{e3e0}',
    },
    MaterialSymbol {
        name: "filter_plus",
        codepoint: '\u{ffea3}',
    },
    MaterialSymbol {
        name: "filter_retrolux",
        codepoint: '\u{e3e1}',
    },
    MaterialSymbol {
        name: "filter_tilt_shift",
        codepoint: '\u{e3e2}',
    },
    MaterialSymbol {
        name: "filter_vintage",
        codepoint: '\u{e3e3}',
    },
    MaterialSymbol {
        name: "finance",
        codepoint: '\u{e6bf}',
    },
    MaterialSymbol {
        name: "finance_chip",
        codepoint: '\u{f84e}',
    },
    MaterialSymbol {
        name: "finance_mode",
        codepoint: '\u{ef92}',
    },
    MaterialSymbol {
        name: "find_in_page",
        codepoint: '\u{e880}',
    },
    MaterialSymbol {
        name: "find_replace",
        codepoint: '\u{e881}',
    },
    MaterialSymbol {
        name: "fingerprint",
        codepoint: '\u{e90d}',
    },
    MaterialSymbol {
        name: "fingerprint_off",
        codepoint: '\u{f49d}',
    },
    MaterialSymbol {
        name: "fire_check",
        codepoint: '\u{fffa8}',
    },
    MaterialSymbol {
        name: "fire_extinguisher",
        codepoint: '\u{f1d8}',
    },
    MaterialSymbol {
        name: "fire_hydrant",
        codepoint: '\u{f1a3}',
    },
    MaterialSymbol {
        name: "fire_truck",
        codepoint: '\u{f8f2}',
    },
    MaterialSymbol {
        name: "fireplace",
        codepoint: '\u{ea43}',
    },
    MaterialSymbol {
        name: "first_page",
        codepoint: '\u{e5dc}',
    },
    MaterialSymbol {
        name: "fit_page",
        codepoint: '\u{f77a}',
    },
    MaterialSymbol {
        name: "fit_page_height",
        codepoint: '\u{f397}',
    },
    MaterialSymbol {
        name: "fit_page_width",
        codepoint: '\u{f396}',
    },
    MaterialSymbol {
        name: "fit_screen",
        codepoint: '\u{ea10}',
    },
    MaterialSymbol {
        name: "fit_width",
        codepoint: '\u{f779}',
    },
    MaterialSymbol {
        name: "fitness_center",
        codepoint: '\u{eb43}',
    },
    MaterialSymbol {
        name: "fitness_tracker",
        codepoint: '\u{f463}',
    },
    MaterialSymbol {
        name: "fitness_trackers",
        codepoint: '\u{eef1}',
    },
    MaterialSymbol {
        name: "flag",
        codepoint: '\u{f0c6}',
    },
    MaterialSymbol {
        name: "flag_2",
        codepoint: '\u{f40f}',
    },
    MaterialSymbol {
        name: "flag_check",
        codepoint: '\u{f3d8}',
    },
    MaterialSymbol {
        name: "flag_circle",
        codepoint: '\u{eaf8}',
    },
    MaterialSymbol {
        name: "flag_filled",
        codepoint: '\u{f0c6}',
    },
    MaterialSymbol {
        name: "flaky",
        codepoint: '\u{ef50}',
    },
    MaterialSymbol {
        name: "flare",
        codepoint: '\u{e3e4}',
    },
    MaterialSymbol {
        name: "flash_auto",
        codepoint: '\u{e3e5}',
    },
    MaterialSymbol {
        name: "flash_off",
        codepoint: '\u{e3e6}',
    },
    MaterialSymbol {
        name: "flash_on",
        codepoint: '\u{e3e7}',
    },
    MaterialSymbol {
        name: "flashlight_off",
        codepoint: '\u{f00a}',
    },
    MaterialSymbol {
        name: "flashlight_on",
        codepoint: '\u{f00b}',
    },
    MaterialSymbol {
        name: "flatware",
        codepoint: '\u{f00c}',
    },
    MaterialSymbol {
        name: "flex_direction",
        codepoint: '\u{f778}',
    },
    MaterialSymbol {
        name: "flex_no_wrap",
        codepoint: '\u{f777}',
    },
    MaterialSymbol {
        name: "flex_wrap",
        codepoint: '\u{f776}',
    },
    MaterialSymbol {
        name: "flight",
        codepoint: '\u{e539}',
    },
    MaterialSymbol {
        name: "flight_class",
        codepoint: '\u{e7cb}',
    },
    MaterialSymbol {
        name: "flight_land",
        codepoint: '\u{e904}',
    },
    MaterialSymbol {
        name: "flight_takeoff",
        codepoint: '\u{e905}',
    },
    MaterialSymbol {
        name: "flights_and_hotels",
        codepoint: '\u{e9ab}',
    },
    MaterialSymbol {
        name: "flightsmode",
        codepoint: '\u{ef93}',
    },
    MaterialSymbol {
        name: "flip",
        codepoint: '\u{e3e8}',
    },
    MaterialSymbol {
        name: "flip_camera_android",
        codepoint: '\u{ea37}',
    },
    MaterialSymbol {
        name: "flip_camera_ios",
        codepoint: '\u{ea38}',
    },
    MaterialSymbol {
        name: "flip_to_back",
        codepoint: '\u{e882}',
    },
    MaterialSymbol {
        name: "flip_to_front",
        codepoint: '\u{e883}',
    },
    MaterialSymbol {
        name: "float_landscape_2",
        codepoint: '\u{f45c}',
    },
    MaterialSymbol {
        name: "float_portrait_2",
        codepoint: '\u{f45b}',
    },
    MaterialSymbol {
        name: "flood",
        codepoint: '\u{ebe6}',
    },
    MaterialSymbol {
        name: "floor",
        codepoint: '\u{f6e4}',
    },
    MaterialSymbol {
        name: "floor_lamp",
        codepoint: '\u{e21e}',
    },
    MaterialSymbol {
        name: "flourescent",
        codepoint: '\u{f07d}',
    },
    MaterialSymbol {
        name: "flowchart",
        codepoint: '\u{f38d}',
    },
    MaterialSymbol {
        name: "flowsheet",
        codepoint: '\u{e0ae}',
    },
    MaterialSymbol {
        name: "fluid",
        codepoint: '\u{e483}',
    },
    MaterialSymbol {
        name: "fluid_balance",
        codepoint: '\u{f80d}',
    },
    MaterialSymbol {
        name: "fluid_med",
        codepoint: '\u{f80c}',
    },
    MaterialSymbol {
        name: "fluorescent",
        codepoint: '\u{f07d}',
    },
    MaterialSymbol {
        name: "flutter",
        codepoint: '\u{f1dd}',
    },
    MaterialSymbol {
        name: "flutter_dash",
        codepoint: '\u{e00b}',
    },
    MaterialSymbol {
        name: "flyover",
        codepoint: '\u{f478}',
    },
    MaterialSymbol {
        name: "fmd_bad",
        codepoint: '\u{f00e}',
    },
    MaterialSymbol {
        name: "fmd_good",
        codepoint: '\u{f1db}',
    },
    MaterialSymbol {
        name: "foggy",
        codepoint: '\u{e818}',
    },
    MaterialSymbol {
        name: "folded_hands",
        codepoint: '\u{f5ed}',
    },
    MaterialSymbol {
        name: "folder",
        codepoint: '\u{e2c7}',
    },
    MaterialSymbol {
        name: "folder_check",
        codepoint: '\u{f3d7}',
    },
    MaterialSymbol {
        name: "folder_check_2",
        codepoint: '\u{f3d6}',
    },
    MaterialSymbol {
        name: "folder_code",
        codepoint: '\u{f3c8}',
    },
    MaterialSymbol {
        name: "folder_copy",
        codepoint: '\u{ebbd}',
    },
    MaterialSymbol {
        name: "folder_data",
        codepoint: '\u{f586}',
    },
    MaterialSymbol {
        name: "folder_delete",
        codepoint: '\u{eb34}',
    },
    MaterialSymbol {
        name: "folder_eye",
        codepoint: '\u{f3d5}',
    },
    MaterialSymbol {
        name: "folder_info",
        codepoint: '\u{f395}',
    },
    MaterialSymbol {
        name: "folder_limited",
        codepoint: '\u{f4e4}',
    },
    MaterialSymbol {
        name: "folder_managed",
        codepoint: '\u{f775}',
    },
    MaterialSymbol {
        name: "folder_match",
        codepoint: '\u{f3d4}',
    },
    MaterialSymbol {
        name: "folder_off",
        codepoint: '\u{eb83}',
    },
    MaterialSymbol {
        name: "folder_open",
        codepoint: '\u{e2c8}',
    },
    MaterialSymbol {
        name: "folder_shared",
        codepoint: '\u{e2c9}',
    },
    MaterialSymbol {
        name: "folder_special",
        codepoint: '\u{e617}',
    },
    MaterialSymbol {
        name: "folder_supervised",
        codepoint: '\u{f774}',
    },
    MaterialSymbol {
        name: "folder_zip",
        codepoint: '\u{eb2c}',
    },
    MaterialSymbol {
        name: "follow_the_signs",
        codepoint: '\u{f222}',
    },
    MaterialSymbol {
        name: "font_download",
        codepoint: '\u{e167}',
    },
    MaterialSymbol {
        name: "font_download_off",
        codepoint: '\u{e4f9}',
    },
    MaterialSymbol {
        name: "food_bank",
        codepoint: '\u{f1f2}',
    },
    MaterialSymbol {
        name: "foot_bones",
        codepoint: '\u{f893}',
    },
    MaterialSymbol {
        name: "footprint",
        codepoint: '\u{f87d}',
    },
    MaterialSymbol {
        name: "for_you",
        codepoint: '\u{e9ac}',
    },
    MaterialSymbol {
        name: "forest",
        codepoint: '\u{ea99}',
    },
    MaterialSymbol {
        name: "fork_chart",
        codepoint: '\u{fffa6}',
    },
    MaterialSymbol {
        name: "fork_left",
        codepoint: '\u{eba0}',
    },
    MaterialSymbol {
        name: "fork_right",
        codepoint: '\u{ebac}',
    },
    MaterialSymbol {
        name: "fork_spoon",
        codepoint: '\u{f3e4}',
    },
    MaterialSymbol {
        name: "forklift",
        codepoint: '\u{f868}',
    },
    MaterialSymbol {
        name: "format_align_center",
        codepoint: '\u{e234}',
    },
    MaterialSymbol {
        name: "format_align_justify",
        codepoint: '\u{e235}',
    },
    MaterialSymbol {
        name: "format_align_left",
        codepoint: '\u{e236}',
    },
    MaterialSymbol {
        name: "format_align_right",
        codepoint: '\u{e237}',
    },
    MaterialSymbol {
        name: "format_bold",
        codepoint: '\u{e238}',
    },
    MaterialSymbol {
        name: "format_clear",
        codepoint: '\u{e239}',
    },
    MaterialSymbol {
        name: "format_color_fill",
        codepoint: '\u{e23a}',
    },
    MaterialSymbol {
        name: "format_color_reset",
        codepoint: '\u{e23b}',
    },
    MaterialSymbol {
        name: "format_color_text",
        codepoint: '\u{e23c}',
    },
    MaterialSymbol {
        name: "format_h1",
        codepoint: '\u{f85d}',
    },
    MaterialSymbol {
        name: "format_h2",
        codepoint: '\u{f85e}',
    },
    MaterialSymbol {
        name: "format_h3",
        codepoint: '\u{f85f}',
    },
    MaterialSymbol {
        name: "format_h4",
        codepoint: '\u{f860}',
    },
    MaterialSymbol {
        name: "format_h5",
        codepoint: '\u{f861}',
    },
    MaterialSymbol {
        name: "format_h6",
        codepoint: '\u{f862}',
    },
    MaterialSymbol {
        name: "format_image_back",
        codepoint: '\u{eeb0}',
    },
    MaterialSymbol {
        name: "format_image_break_left",
        codepoint: '\u{eeaf}',
    },
    MaterialSymbol {
        name: "format_image_break_right",
        codepoint: '\u{eeae}',
    },
    MaterialSymbol {
        name: "format_image_front",
        codepoint: '\u{eead}',
    },
    MaterialSymbol {
        name: "format_image_inline_left",
        codepoint: '\u{eeac}',
    },
    MaterialSymbol {
        name: "format_image_inline_right",
        codepoint: '\u{ffffd}',
    },
    MaterialSymbol {
        name: "format_image_left",
        codepoint: '\u{f863}',
    },
    MaterialSymbol {
        name: "format_image_right",
        codepoint: '\u{f864}',
    },
    MaterialSymbol {
        name: "format_indent_decrease",
        codepoint: '\u{e23d}',
    },
    MaterialSymbol {
        name: "format_indent_increase",
        codepoint: '\u{e23e}',
    },
    MaterialSymbol {
        name: "format_ink_highlighter",
        codepoint: '\u{f82b}',
    },
    MaterialSymbol {
        name: "format_italic",
        codepoint: '\u{e23f}',
    },
    MaterialSymbol {
        name: "format_letter_spacing",
        codepoint: '\u{f773}',
    },
    MaterialSymbol {
        name: "format_letter_spacing_2",
        codepoint: '\u{f618}',
    },
    MaterialSymbol {
        name: "format_letter_spacing_standard",
        codepoint: '\u{f617}',
    },
    MaterialSymbol {
        name: "format_letter_spacing_wide",
        codepoint: '\u{f616}',
    },
    MaterialSymbol {
        name: "format_letter_spacing_wider",
        codepoint: '\u{f615}',
    },
    MaterialSymbol {
        name: "format_line_spacing",
        codepoint: '\u{e240}',
    },
    MaterialSymbol {
        name: "format_list_bulleted",
        codepoint: '\u{e241}',
    },
    MaterialSymbol {
        name: "format_list_bulleted_add",
        codepoint: '\u{f849}',
    },
    MaterialSymbol {
        name: "format_list_numbered",
        codepoint: '\u{e242}',
    },
    MaterialSymbol {
        name: "format_list_numbered_rtl",
        codepoint: '\u{e267}',
    },
    MaterialSymbol {
        name: "format_overline",
        codepoint: '\u{eb65}',
    },
    MaterialSymbol {
        name: "format_paint",
        codepoint: '\u{e243}',
    },
    MaterialSymbol {
        name: "format_paint_off",
        codepoint: '\u{fff97}',
    },
    MaterialSymbol {
        name: "format_paragraph",
        codepoint: '\u{f865}',
    },
    MaterialSymbol {
        name: "format_quote",
        codepoint: '\u{e244}',
    },
    MaterialSymbol {
        name: "format_quote_off",
        codepoint: '\u{f413}',
    },
    MaterialSymbol {
        name: "format_shapes",
        codepoint: '\u{e25e}',
    },
    MaterialSymbol {
        name: "format_size",
        codepoint: '\u{e245}',
    },
    MaterialSymbol {
        name: "format_strikethrough",
        codepoint: '\u{e246}',
    },
    MaterialSymbol {
        name: "format_text_clip",
        codepoint: '\u{f82a}',
    },
    MaterialSymbol {
        name: "format_text_overflow",
        codepoint: '\u{f829}',
    },
    MaterialSymbol {
        name: "format_text_wrap",
        codepoint: '\u{f828}',
    },
    MaterialSymbol {
        name: "format_textdirection_l_to_r",
        codepoint: '\u{e247}',
    },
    MaterialSymbol {
        name: "format_textdirection_r_to_l",
        codepoint: '\u{e248}',
    },
    MaterialSymbol {
        name: "format_textdirection_vertical",
        codepoint: '\u{f4b8}',
    },
    MaterialSymbol {
        name: "format_underlined",
        codepoint: '\u{e249}',
    },
    MaterialSymbol {
        name: "format_underlined_squiggle",
        codepoint: '\u{f885}',
    },
    MaterialSymbol {
        name: "forms_add_on",
        codepoint: '\u{f0c7}',
    },
    MaterialSymbol {
        name: "forms_apps_script",
        codepoint: '\u{f0c8}',
    },
    MaterialSymbol {
        name: "fort",
        codepoint: '\u{eaad}',
    },
    MaterialSymbol {
        name: "forum",
        codepoint: '\u{e8af}',
    },
    MaterialSymbol {
        name: "forward",
        codepoint: '\u{f57a}',
    },
    MaterialSymbol {
        name: "forward_10",
        codepoint: '\u{e056}',
    },
    MaterialSymbol {
        name: "forward_30",
        codepoint: '\u{e057}',
    },
    MaterialSymbol {
        name: "forward_5",
        codepoint: '\u{e058}',
    },
    MaterialSymbol {
        name: "forward_circle",
        codepoint: '\u{f6f5}',
    },
    MaterialSymbol {
        name: "forward_media",
        codepoint: '\u{f6f4}',
    },
    MaterialSymbol {
        name: "forward_to_inbox",
        codepoint: '\u{f187}',
    },
    MaterialSymbol {
        name: "foundation",
        codepoint: '\u{f200}',
    },
    MaterialSymbol {
        name: "fragrance",
        codepoint: '\u{f345}',
    },
    MaterialSymbol {
        name: "frame_bug",
        codepoint: '\u{eeef}',
    },
    MaterialSymbol {
        name: "frame_exclamation",
        codepoint: '\u{eeee}',
    },
    MaterialSymbol {
        name: "frame_inspect",
        codepoint: '\u{f772}',
    },
    MaterialSymbol {
        name: "frame_person",
        codepoint: '\u{f8a6}',
    },
    MaterialSymbol {
        name: "frame_person_mic",
        codepoint: '\u{f4d5}',
    },
    MaterialSymbol {
        name: "frame_person_off",
        codepoint: '\u{f7d1}',
    },
    MaterialSymbol {
        name: "frame_reload",
        codepoint: '\u{f771}',
    },
    MaterialSymbol {
        name: "frame_source",
        codepoint: '\u{f770}',
    },
    MaterialSymbol {
        name: "free_breakfast",
        codepoint: '\u{eb44}',
    },
    MaterialSymbol {
        name: "free_cancellation",
        codepoint: '\u{e748}',
    },
    MaterialSymbol {
        name: "front_hand",
        codepoint: '\u{e769}',
    },
    MaterialSymbol {
        name: "front_loader",
        codepoint: '\u{f869}',
    },
    MaterialSymbol {
        name: "full_coverage",
        codepoint: '\u{eb12}',
    },
    MaterialSymbol {
        name: "full_hd",
        codepoint: '\u{f58b}',
    },
    MaterialSymbol {
        name: "full_stacked_bar_chart",
        codepoint: '\u{f212}',
    },
    MaterialSymbol {
        name: "fullscreen",
        codepoint: '\u{e5d0}',
    },
    MaterialSymbol {
        name: "fullscreen_exit",
        codepoint: '\u{e5d1}',
    },
    MaterialSymbol {
        name: "fullscreen_portrait",
        codepoint: '\u{f45a}',
    },
    MaterialSymbol {
        name: "function",
        codepoint: '\u{f866}',
    },
    MaterialSymbol {
        name: "function_search",
        codepoint: '\u{ffea2}',
    },
    MaterialSymbol {
        name: "functions",
        codepoint: '\u{e24a}',
    },
    MaterialSymbol {
        name: "funicular",
        codepoint: '\u{f477}',
    },
    MaterialSymbol {
        name: "g_mobiledata",
        codepoint: '\u{f010}',
    },
    MaterialSymbol {
        name: "g_mobiledata_badge",
        codepoint: '\u{f7e1}',
    },
    MaterialSymbol {
        name: "g_translate",
        codepoint: '\u{e927}',
    },
    MaterialSymbol {
        name: "gallery_thumbnail",
        codepoint: '\u{f86f}',
    },
    MaterialSymbol {
        name: "game_bumper_left",
        codepoint: '\u{eee0}',
    },
    MaterialSymbol {
        name: "game_bumper_right",
        codepoint: '\u{eedf}',
    },
    MaterialSymbol {
        name: "game_button_l",
        codepoint: '\u{eede}',
    },
    MaterialSymbol {
        name: "game_button_l1",
        codepoint: '\u{eedd}',
    },
    MaterialSymbol {
        name: "game_button_l2",
        codepoint: '\u{eedc}',
    },
    MaterialSymbol {
        name: "game_button_r",
        codepoint: '\u{eedb}',
    },
    MaterialSymbol {
        name: "game_button_r1",
        codepoint: '\u{eeda}',
    },
    MaterialSymbol {
        name: "game_button_r2",
        codepoint: '\u{eed9}',
    },
    MaterialSymbol {
        name: "game_button_zl",
        codepoint: '\u{eed8}',
    },
    MaterialSymbol {
        name: "game_button_zr",
        codepoint: '\u{eed7}',
    },
    MaterialSymbol {
        name: "game_stick_l3",
        codepoint: '\u{eed6}',
    },
    MaterialSymbol {
        name: "game_stick_left",
        codepoint: '\u{eed5}',
    },
    MaterialSymbol {
        name: "game_stick_r3",
        codepoint: '\u{eed4}',
    },
    MaterialSymbol {
        name: "game_stick_right",
        codepoint: '\u{eed3}',
    },
    MaterialSymbol {
        name: "game_trigger_left",
        codepoint: '\u{eed2}',
    },
    MaterialSymbol {
        name: "game_trigger_right",
        codepoint: '\u{eed1}',
    },
    MaterialSymbol {
        name: "gamepad",
        codepoint: '\u{e30f}',
    },
    MaterialSymbol {
        name: "gamepad_circle_down",
        codepoint: '\u{eed0}',
    },
    MaterialSymbol {
        name: "gamepad_circle_left",
        codepoint: '\u{eecf}',
    },
    MaterialSymbol {
        name: "gamepad_circle_right",
        codepoint: '\u{eece}',
    },
    MaterialSymbol {
        name: "gamepad_circle_up",
        codepoint: '\u{eecd}',
    },
    MaterialSymbol {
        name: "gamepad_down",
        codepoint: '\u{eecc}',
    },
    MaterialSymbol {
        name: "gamepad_left",
        codepoint: '\u{eecb}',
    },
    MaterialSymbol {
        name: "gamepad_right",
        codepoint: '\u{eeca}',
    },
    MaterialSymbol {
        name: "gamepad_up",
        codepoint: '\u{eec9}',
    },
    MaterialSymbol {
        name: "games",
        codepoint: '\u{e30f}',
    },
    MaterialSymbol {
        name: "garage",
        codepoint: '\u{f011}',
    },
    MaterialSymbol {
        name: "garage_check",
        codepoint: '\u{f28d}',
    },
    MaterialSymbol {
        name: "garage_door",
        codepoint: '\u{e714}',
    },
    MaterialSymbol {
        name: "garage_door_open",
        codepoint: '\u{fff77}',
    },
    MaterialSymbol {
        name: "garage_home",
        codepoint: '\u{e82d}',
    },
    MaterialSymbol {
        name: "garage_money",
        codepoint: '\u{f28c}',
    },
    MaterialSymbol {
        name: "garden_cart",
        codepoint: '\u{f8a9}',
    },
    MaterialSymbol {
        name: "gas_meter",
        codepoint: '\u{ec19}',
    },
    MaterialSymbol {
        name: "gastroenterology",
        codepoint: '\u{e0f1}',
    },
    MaterialSymbol {
        name: "gate",
        codepoint: '\u{e277}',
    },
    MaterialSymbol {
        name: "gavel",
        codepoint: '\u{e90e}',
    },
    MaterialSymbol {
        name: "general_device",
        codepoint: '\u{e6de}',
    },
    MaterialSymbol {
        name: "generating_tokens",
        codepoint: '\u{e749}',
    },
    MaterialSymbol {
        name: "genetics",
        codepoint: '\u{e0f3}',
    },
    MaterialSymbol {
        name: "genres",
        codepoint: '\u{e6ee}',
    },
    MaterialSymbol {
        name: "gesture",
        codepoint: '\u{e155}',
    },
    MaterialSymbol {
        name: "gesture_select",
        codepoint: '\u{f657}',
    },
    MaterialSymbol {
        name: "get_app",
        codepoint: '\u{f090}',
    },
    MaterialSymbol {
        name: "gif",
        codepoint: '\u{e908}',
    },
    MaterialSymbol {
        name: "gif_2",
        codepoint: '\u{f40e}',
    },
    MaterialSymbol {
        name: "gif_box",
        codepoint: '\u{e7a3}',
    },
    MaterialSymbol {
        name: "girl",
        codepoint: '\u{eb68}',
    },
    MaterialSymbol {
        name: "gite",
        codepoint: '\u{e58b}',
    },
    MaterialSymbol {
        name: "glass_cup",
        codepoint: '\u{f6e3}',
    },
    MaterialSymbol {
        name: "globe",
        codepoint: '\u{e64c}',
    },
    MaterialSymbol {
        name: "globe_2_cancel",
        codepoint: '\u{fffb7}',
    },
    MaterialSymbol {
        name: "globe_2_question",
        codepoint: '\u{fffb6}',
    },
    MaterialSymbol {
        name: "globe_asia",
        codepoint: '\u{f799}',
    },
    MaterialSymbol {
        name: "globe_book",
        codepoint: '\u{f3c9}',
    },
    MaterialSymbol {
        name: "globe_clock",
        codepoint: '\u{ffed1}',
    },
    MaterialSymbol {
        name: "globe_location_pin",
        codepoint: '\u{f35d}',
    },
    MaterialSymbol {
        name: "globe_uk",
        codepoint: '\u{f798}',
    },
    MaterialSymbol {
        name: "glucose",
        codepoint: '\u{e4a0}',
    },
    MaterialSymbol {
        name: "glyphs",
        codepoint: '\u{f8a3}',
    },
    MaterialSymbol {
        name: "go_to_line",
        codepoint: '\u{f71d}',
    },
    MaterialSymbol {
        name: "golf_course",
        codepoint: '\u{eb45}',
    },
    MaterialSymbol {
        name: "gondola_lift",
        codepoint: '\u{f476}',
    },
    MaterialSymbol {
        name: "google_home_devices",
        codepoint: '\u{e715}',
    },
    MaterialSymbol {
        name: "google_plus_reshare",
        codepoint: '\u{f57a}',
    },
    MaterialSymbol {
        name: "google_tv_remote",
        codepoint: '\u{f5db}',
    },
    MaterialSymbol {
        name: "google_wifi",
        codepoint: '\u{f579}',
    },
    MaterialSymbol {
        name: "gpp_bad",
        codepoint: '\u{f012}',
    },
    MaterialSymbol {
        name: "gpp_good",
        codepoint: '\u{f013}',
    },
    MaterialSymbol {
        name: "gpp_maybe",
        codepoint: '\u{f014}',
    },
    MaterialSymbol {
        name: "gps_fixed",
        codepoint: '\u{e55c}',
    },
    MaterialSymbol {
        name: "gps_not_fixed",
        codepoint: '\u{e1b7}',
    },
    MaterialSymbol {
        name: "gps_off",
        codepoint: '\u{e1b6}',
    },
    MaterialSymbol {
        name: "grade",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "gradient",
        codepoint: '\u{e3e9}',
    },
    MaterialSymbol {
        name: "grading",
        codepoint: '\u{ea4f}',
    },
    MaterialSymbol {
        name: "grain",
        codepoint: '\u{e3ea}',
    },
    MaterialSymbol {
        name: "graph_1",
        codepoint: '\u{f3a0}',
    },
    MaterialSymbol {
        name: "graph_2",
        codepoint: '\u{f39f}',
    },
    MaterialSymbol {
        name: "graph_3",
        codepoint: '\u{f39e}',
    },
    MaterialSymbol {
        name: "graph_4",
        codepoint: '\u{f39d}',
    },
    MaterialSymbol {
        name: "graph_5",
        codepoint: '\u{f39c}',
    },
    MaterialSymbol {
        name: "graph_6",
        codepoint: '\u{f39b}',
    },
    MaterialSymbol {
        name: "graph_7",
        codepoint: '\u{f346}',
    },
    MaterialSymbol {
        name: "graph_8",
        codepoint: '\u{fffec}',
    },
    MaterialSymbol {
        name: "graphic_eq",
        codepoint: '\u{e1b8}',
    },
    MaterialSymbol {
        name: "graphic_eq_off",
        codepoint: '\u{fff98}',
    },
    MaterialSymbol {
        name: "grass",
        codepoint: '\u{f205}',
    },
    MaterialSymbol {
        name: "grid_3x3",
        codepoint: '\u{f015}',
    },
    MaterialSymbol {
        name: "grid_3x3_off",
        codepoint: '\u{f67c}',
    },
    MaterialSymbol {
        name: "grid_4x4",
        codepoint: '\u{f016}',
    },
    MaterialSymbol {
        name: "grid_goldenratio",
        codepoint: '\u{f017}',
    },
    MaterialSymbol {
        name: "grid_guides",
        codepoint: '\u{f76f}',
    },
    MaterialSymbol {
        name: "grid_layout_side",
        codepoint: '\u{fff8d}',
    },
    MaterialSymbol {
        name: "grid_off",
        codepoint: '\u{e3eb}',
    },
    MaterialSymbol {
        name: "grid_on",
        codepoint: '\u{e3ec}',
    },
    MaterialSymbol {
        name: "grid_view",
        codepoint: '\u{e9b0}',
    },
    MaterialSymbol {
        name: "grocery",
        codepoint: '\u{ef97}',
    },
    MaterialSymbol {
        name: "group",
        codepoint: '\u{ea21}',
    },
    MaterialSymbol {
        name: "group_add",
        codepoint: '\u{e7f0}',
    },
    MaterialSymbol {
        name: "group_eye",
        codepoint: '\u{ffea1}',
    },
    MaterialSymbol {
        name: "group_off",
        codepoint: '\u{e747}',
    },
    MaterialSymbol {
        name: "group_remove",
        codepoint: '\u{e7ad}',
    },
    MaterialSymbol {
        name: "group_search",
        codepoint: '\u{f3ce}',
    },
    MaterialSymbol {
        name: "group_work",
        codepoint: '\u{e886}',
    },
    MaterialSymbol {
        name: "grouped_bar_chart",
        codepoint: '\u{f211}',
    },
    MaterialSymbol {
        name: "groups",
        codepoint: '\u{f233}',
    },
    MaterialSymbol {
        name: "groups_2",
        codepoint: '\u{f8df}',
    },
    MaterialSymbol {
        name: "groups_3",
        codepoint: '\u{f8e0}',
    },
    MaterialSymbol {
        name: "guardian",
        codepoint: '\u{f4c1}',
    },
    MaterialSymbol {
        name: "gynecology",
        codepoint: '\u{e0f4}',
    },
    MaterialSymbol {
        name: "h_mobiledata",
        codepoint: '\u{f018}',
    },
    MaterialSymbol {
        name: "h_mobiledata_badge",
        codepoint: '\u{f7e0}',
    },
    MaterialSymbol {
        name: "h_plus_mobiledata",
        codepoint: '\u{f019}',
    },
    MaterialSymbol {
        name: "h_plus_mobiledata_badge",
        codepoint: '\u{f7df}',
    },
    MaterialSymbol {
        name: "hail",
        codepoint: '\u{e9b1}',
    },
    MaterialSymbol {
        name: "hallway",
        codepoint: '\u{e6f8}',
    },
    MaterialSymbol {
        name: "hanami_dango",
        codepoint: '\u{f23f}',
    },
    MaterialSymbol {
        name: "hand_bones",
        codepoint: '\u{f894}',
    },
    MaterialSymbol {
        name: "hand_gesture",
        codepoint: '\u{ef9c}',
    },
    MaterialSymbol {
        name: "hand_gesture_off",
        codepoint: '\u{f3f3}',
    },
    MaterialSymbol {
        name: "hand_meal",
        codepoint: '\u{f294}',
    },
    MaterialSymbol {
        name: "hand_package",
        codepoint: '\u{f293}',
    },
    MaterialSymbol {
        name: "handheld_controller",
        codepoint: '\u{f4c6}',
    },
    MaterialSymbol {
        name: "handshake",
        codepoint: '\u{ebcb}',
    },
    MaterialSymbol {
        name: "handwriting_recognition",
        codepoint: '\u{eb02}',
    },
    MaterialSymbol {
        name: "handyman",
        codepoint: '\u{f10b}',
    },
    MaterialSymbol {
        name: "hangout_video",
        codepoint: '\u{e0c1}',
    },
    MaterialSymbol {
        name: "hangout_video_off",
        codepoint: '\u{e0c2}',
    },
    MaterialSymbol {
        name: "hard_disk",
        codepoint: '\u{f3da}',
    },
    MaterialSymbol {
        name: "hard_drive",
        codepoint: '\u{f80e}',
    },
    MaterialSymbol {
        name: "hard_drive_2",
        codepoint: '\u{f7a4}',
    },
    MaterialSymbol {
        name: "hardware",
        codepoint: '\u{ea59}',
    },
    MaterialSymbol {
        name: "hd",
        codepoint: '\u{e052}',
    },
    MaterialSymbol {
        name: "hdr_auto",
        codepoint: '\u{f01a}',
    },
    MaterialSymbol {
        name: "hdr_auto_select",
        codepoint: '\u{f01b}',
    },
    MaterialSymbol {
        name: "hdr_enhanced_select",
        codepoint: '\u{ef51}',
    },
    MaterialSymbol {
        name: "hdr_off",
        codepoint: '\u{e3ed}',
    },
    MaterialSymbol {
        name: "hdr_off_select",
        codepoint: '\u{f01c}',
    },
    MaterialSymbol {
        name: "hdr_on",
        codepoint: '\u{e3ee}',
    },
    MaterialSymbol {
        name: "hdr_on_select",
        codepoint: '\u{f01d}',
    },
    MaterialSymbol {
        name: "hdr_plus",
        codepoint: '\u{f01e}',
    },
    MaterialSymbol {
        name: "hdr_plus_off",
        codepoint: '\u{e3ef}',
    },
    MaterialSymbol {
        name: "hdr_strong",
        codepoint: '\u{e3f1}',
    },
    MaterialSymbol {
        name: "hdr_weak",
        codepoint: '\u{e3f2}',
    },
    MaterialSymbol {
        name: "head_mounted_device",
        codepoint: '\u{f4c5}',
    },
    MaterialSymbol {
        name: "headphones",
        codepoint: '\u{f01f}',
    },
    MaterialSymbol {
        name: "headphones_battery",
        codepoint: '\u{f020}',
    },
    MaterialSymbol {
        name: "headset",
        codepoint: '\u{f01f}',
    },
    MaterialSymbol {
        name: "headset_mic",
        codepoint: '\u{e311}',
    },
    MaterialSymbol {
        name: "headset_off",
        codepoint: '\u{e33a}',
    },
    MaterialSymbol {
        name: "healing",
        codepoint: '\u{e3f3}',
    },
    MaterialSymbol {
        name: "health_and_beauty",
        codepoint: '\u{ef9d}',
    },
    MaterialSymbol {
        name: "health_and_safety",
        codepoint: '\u{e1d5}',
    },
    MaterialSymbol {
        name: "health_cross",
        codepoint: '\u{f2c3}',
    },
    MaterialSymbol {
        name: "health_metrics",
        codepoint: '\u{f6e2}',
    },
    MaterialSymbol {
        name: "heap_snapshot_large",
        codepoint: '\u{f76e}',
    },
    MaterialSymbol {
        name: "heap_snapshot_multiple",
        codepoint: '\u{f76d}',
    },
    MaterialSymbol {
        name: "heap_snapshot_thumbnail",
        codepoint: '\u{f76c}',
    },
    MaterialSymbol {
        name: "hearing",
        codepoint: '\u{e023}',
    },
    MaterialSymbol {
        name: "hearing_aid",
        codepoint: '\u{f464}',
    },
    MaterialSymbol {
        name: "hearing_aid_disabled",
        codepoint: '\u{f3b0}',
    },
    MaterialSymbol {
        name: "hearing_aid_disabled_left",
        codepoint: '\u{f2ec}',
    },
    MaterialSymbol {
        name: "hearing_aid_left",
        codepoint: '\u{f2ed}',
    },
    MaterialSymbol {
        name: "hearing_disabled",
        codepoint: '\u{f104}',
    },
    MaterialSymbol {
        name: "heart_broken",
        codepoint: '\u{eac2}',
    },
    MaterialSymbol {
        name: "heart_check",
        codepoint: '\u{f60a}',
    },
    MaterialSymbol {
        name: "heart_minus",
        codepoint: '\u{f883}',
    },
    MaterialSymbol {
        name: "heart_plus",
        codepoint: '\u{f884}',
    },
    MaterialSymbol {
        name: "heart_smile",
        codepoint: '\u{f292}',
    },
    MaterialSymbol {
        name: "heat",
        codepoint: '\u{f537}',
    },
    MaterialSymbol {
        name: "heat_pump",
        codepoint: '\u{ec18}',
    },
    MaterialSymbol {
        name: "heat_pump_balance",
        codepoint: '\u{e27e}',
    },
    MaterialSymbol {
        name: "height",
        codepoint: '\u{ea16}',
    },
    MaterialSymbol {
        name: "helicopter",
        codepoint: '\u{f60c}',
    },
    MaterialSymbol {
        name: "help",
        codepoint: '\u{e8fd}',
    },
    MaterialSymbol {
        name: "help_center",
        codepoint: '\u{f1c0}',
    },
    MaterialSymbol {
        name: "help_clinic",
        codepoint: '\u{f810}',
    },
    MaterialSymbol {
        name: "help_outline",
        codepoint: '\u{e8fd}',
    },
    MaterialSymbol {
        name: "hematology",
        codepoint: '\u{e0f6}',
    },
    MaterialSymbol {
        name: "hevc",
        codepoint: '\u{f021}',
    },
    MaterialSymbol {
        name: "hexagon",
        codepoint: '\u{eb39}',
    },
    MaterialSymbol {
        name: "hide",
        codepoint: '\u{ef9e}',
    },
    MaterialSymbol {
        name: "hide_image",
        codepoint: '\u{f022}',
    },
    MaterialSymbol {
        name: "hide_source",
        codepoint: '\u{f023}',
    },
    MaterialSymbol {
        name: "high_chair",
        codepoint: '\u{f29a}',
    },
    MaterialSymbol {
        name: "high_density",
        codepoint: '\u{f79c}',
    },
    MaterialSymbol {
        name: "high_quality",
        codepoint: '\u{e024}',
    },
    MaterialSymbol {
        name: "high_quality_off",
        codepoint: '\u{ffed6}',
    },
    MaterialSymbol {
        name: "high_res",
        codepoint: '\u{f54b}',
    },
    MaterialSymbol {
        name: "highlight",
        codepoint: '\u{e25f}',
    },
    MaterialSymbol {
        name: "highlight_alt",
        codepoint: '\u{ef52}',
    },
    MaterialSymbol {
        name: "highlight_keyboard_focus",
        codepoint: '\u{f510}',
    },
    MaterialSymbol {
        name: "highlight_mouse_cursor",
        codepoint: '\u{f511}',
    },
    MaterialSymbol {
        name: "highlight_off",
        codepoint: '\u{e888}',
    },
    MaterialSymbol {
        name: "highlight_text_cursor",
        codepoint: '\u{f512}',
    },
    MaterialSymbol {
        name: "highlighter_size_1",
        codepoint: '\u{f76b}',
    },
    MaterialSymbol {
        name: "highlighter_size_2",
        codepoint: '\u{f76a}',
    },
    MaterialSymbol {
        name: "highlighter_size_3",
        codepoint: '\u{f769}',
    },
    MaterialSymbol {
        name: "highlighter_size_4",
        codepoint: '\u{f768}',
    },
    MaterialSymbol {
        name: "highlighter_size_5",
        codepoint: '\u{f767}',
    },
    MaterialSymbol {
        name: "hiking",
        codepoint: '\u{e50a}',
    },
    MaterialSymbol {
        name: "history",
        codepoint: '\u{e8b3}',
    },
    MaterialSymbol {
        name: "history_2",
        codepoint: '\u{f3e6}',
    },
    MaterialSymbol {
        name: "history_edu",
        codepoint: '\u{ea3e}',
    },
    MaterialSymbol {
        name: "history_off",
        codepoint: '\u{f4da}',
    },
    MaterialSymbol {
        name: "history_toggle_off",
        codepoint: '\u{f17d}',
    },
    MaterialSymbol {
        name: "hive",
        codepoint: '\u{eaa6}',
    },
    MaterialSymbol {
        name: "hls",
        codepoint: '\u{eb8a}',
    },
    MaterialSymbol {
        name: "hls_off",
        codepoint: '\u{eb8c}',
    },
    MaterialSymbol {
        name: "holiday_village",
        codepoint: '\u{e58a}',
    },
    MaterialSymbol {
        name: "home",
        codepoint: '\u{e9b2}',
    },
    MaterialSymbol {
        name: "home_and_garden",
        codepoint: '\u{ef9f}',
    },
    MaterialSymbol {
        name: "home_app_logo",
        codepoint: '\u{e295}',
    },
    MaterialSymbol {
        name: "home_filled",
        codepoint: '\u{e9b2}',
    },
    MaterialSymbol {
        name: "home_health",
        codepoint: '\u{e4b9}',
    },
    MaterialSymbol {
        name: "home_improvement_and_tools",
        codepoint: '\u{efa0}',
    },
    MaterialSymbol {
        name: "home_iot_device",
        codepoint: '\u{e283}',
    },
    MaterialSymbol {
        name: "home_max",
        codepoint: '\u{f024}',
    },
    MaterialSymbol {
        name: "home_max_dots",
        codepoint: '\u{e849}',
    },
    MaterialSymbol {
        name: "home_mini",
        codepoint: '\u{f025}',
    },
    MaterialSymbol {
        name: "home_pin",
        codepoint: '\u{f14d}',
    },
    MaterialSymbol {
        name: "home_repair_service",
        codepoint: '\u{f100}',
    },
    MaterialSymbol {
        name: "home_speaker",
        codepoint: '\u{f11c}',
    },
    MaterialSymbol {
        name: "home_storage",
        codepoint: '\u{f86c}',
    },
    MaterialSymbol {
        name: "home_storage_gear",
        codepoint: '\u{fff7e}',
    },
    MaterialSymbol {
        name: "home_work",
        codepoint: '\u{f030}',
    },
    MaterialSymbol {
        name: "horizontal_align_center",
        codepoint: '\u{fff9c}',
    },
    MaterialSymbol {
        name: "horizontal_align_left",
        codepoint: '\u{fff9b}',
    },
    MaterialSymbol {
        name: "horizontal_align_right",
        codepoint: '\u{fff9a}',
    },
    MaterialSymbol {
        name: "horizontal_distribute",
        codepoint: '\u{e014}',
    },
    MaterialSymbol {
        name: "horizontal_rule",
        codepoint: '\u{f108}',
    },
    MaterialSymbol {
        name: "horizontal_split",
        codepoint: '\u{e947}',
    },
    MaterialSymbol {
        name: "host",
        codepoint: '\u{f3d9}',
    },
    MaterialSymbol {
        name: "hot_tub",
        codepoint: '\u{eb46}',
    },
    MaterialSymbol {
        name: "hotel",
        codepoint: '\u{e549}',
    },
    MaterialSymbol {
        name: "hotel_class",
        codepoint: '\u{e743}',
    },
    MaterialSymbol {
        name: "hourglass",
        codepoint: '\u{ebff}',
    },
    MaterialSymbol {
        name: "hourglass_arrow_down",
        codepoint: '\u{f37e}',
    },
    MaterialSymbol {
        name: "hourglass_arrow_up",
        codepoint: '\u{f37d}',
    },
    MaterialSymbol {
        name: "hourglass_bottom",
        codepoint: '\u{ea5c}',
    },
    MaterialSymbol {
        name: "hourglass_check",
        codepoint: '\u{fffed}',
    },
    MaterialSymbol {
        name: "hourglass_disabled",
        codepoint: '\u{ef53}',
    },
    MaterialSymbol {
        name: "hourglass_empty",
        codepoint: '\u{e88b}',
    },
    MaterialSymbol {
        name: "hourglass_full",
        codepoint: '\u{e88c}',
    },
    MaterialSymbol {
        name: "hourglass_pause",
        codepoint: '\u{f38c}',
    },
    MaterialSymbol {
        name: "hourglass_top",
        codepoint: '\u{ea5b}',
    },
    MaterialSymbol {
        name: "house",
        codepoint: '\u{ea44}',
    },
    MaterialSymbol {
        name: "house_siding",
        codepoint: '\u{f202}',
    },
    MaterialSymbol {
        name: "house_with_shield",
        codepoint: '\u{e786}',
    },
    MaterialSymbol {
        name: "houseboat",
        codepoint: '\u{e584}',
    },
    MaterialSymbol {
        name: "household_supplies",
        codepoint: '\u{efa1}',
    },
    MaterialSymbol {
        name: "hov",
        codepoint: '\u{f475}',
    },
    MaterialSymbol {
        name: "how_to_reg",
        codepoint: '\u{e174}',
    },
    MaterialSymbol {
        name: "how_to_vote",
        codepoint: '\u{e175}',
    },
    MaterialSymbol {
        name: "hr_resting",
        codepoint: '\u{f6ba}',
    },
    MaterialSymbol {
        name: "html",
        codepoint: '\u{eb7e}',
    },
    MaterialSymbol {
        name: "http",
        codepoint: '\u{e902}',
    },
    MaterialSymbol {
        name: "https",
        codepoint: '\u{e899}',
    },
    MaterialSymbol {
        name: "hub",
        codepoint: '\u{e9f4}',
    },
    MaterialSymbol {
        name: "humerus",
        codepoint: '\u{f895}',
    },
    MaterialSymbol {
        name: "humerus_alt",
        codepoint: '\u{f896}',
    },
    MaterialSymbol {
        name: "humidity_high",
        codepoint: '\u{f163}',
    },
    MaterialSymbol {
        name: "humidity_indoor",
        codepoint: '\u{f558}',
    },
    MaterialSymbol {
        name: "humidity_low",
        codepoint: '\u{f164}',
    },
    MaterialSymbol {
        name: "humidity_mid",
        codepoint: '\u{f165}',
    },
    MaterialSymbol {
        name: "humidity_percentage",
        codepoint: '\u{f87e}',
    },
    MaterialSymbol {
        name: "hvac",
        codepoint: '\u{f10e}',
    },
    MaterialSymbol {
        name: "hvac_max_defrost",
        codepoint: '\u{f332}',
    },
    MaterialSymbol {
        name: "ice_skating",
        codepoint: '\u{e50b}',
    },
    MaterialSymbol {
        name: "icecream",
        codepoint: '\u{ea69}',
    },
    MaterialSymbol {
        name: "id_card",
        codepoint: '\u{f4ca}',
    },
    MaterialSymbol {
        name: "id_card_2",
        codepoint: '\u{ffeea}',
    },
    MaterialSymbol {
        name: "identity_aware_proxy",
        codepoint: '\u{e2dd}',
    },
    MaterialSymbol {
        name: "identity_platform",
        codepoint: '\u{ebb7}',
    },
    MaterialSymbol {
        name: "ifl",
        codepoint: '\u{e025}',
    },
    MaterialSymbol {
        name: "iframe",
        codepoint: '\u{f71b}',
    },
    MaterialSymbol {
        name: "iframe_off",
        codepoint: '\u{f71c}',
    },
    MaterialSymbol {
        name: "image",
        codepoint: '\u{e3f4}',
    },
    MaterialSymbol {
        name: "image_arrow_up",
        codepoint: '\u{f317}',
    },
    MaterialSymbol {
        name: "image_aspect_ratio",
        codepoint: '\u{e6a6}',
    },
    MaterialSymbol {
        name: "image_inset",
        codepoint: '\u{f247}',
    },
    MaterialSymbol {
        name: "image_not_supported",
        codepoint: '\u{f116}',
    },
    MaterialSymbol {
        name: "image_search",
        codepoint: '\u{e43f}',
    },
    MaterialSymbol {
        name: "imagesearch_roller",
        codepoint: '\u{e9b4}',
    },
    MaterialSymbol {
        name: "imagesmode",
        codepoint: '\u{efa2}',
    },
    MaterialSymbol {
        name: "immunology",
        codepoint: '\u{e0fb}',
    },
    MaterialSymbol {
        name: "import_contacts",
        codepoint: '\u{e0e0}',
    },
    MaterialSymbol {
        name: "import_export",
        codepoint: '\u{e8d5}',
    },
    MaterialSymbol {
        name: "important_devices",
        codepoint: '\u{e912}',
    },
    MaterialSymbol {
        name: "in_home_mode",
        codepoint: '\u{e833}',
    },
    MaterialSymbol {
        name: "inactive_order",
        codepoint: '\u{e0fc}',
    },
    MaterialSymbol {
        name: "inbox",
        codepoint: '\u{e156}',
    },
    MaterialSymbol {
        name: "inbox_customize",
        codepoint: '\u{f859}',
    },
    MaterialSymbol {
        name: "inbox_text",
        codepoint: '\u{f399}',
    },
    MaterialSymbol {
        name: "inbox_text_asterisk",
        codepoint: '\u{f360}',
    },
    MaterialSymbol {
        name: "inbox_text_person",
        codepoint: '\u{f35e}',
    },
    MaterialSymbol {
        name: "inbox_text_share",
        codepoint: '\u{f35c}',
    },
    MaterialSymbol {
        name: "incomplete_circle",
        codepoint: '\u{e79b}',
    },
    MaterialSymbol {
        name: "indeterminate_check_box",
        codepoint: '\u{e909}',
    },
    MaterialSymbol {
        name: "indeterminate_question_box",
        codepoint: '\u{f56d}',
    },
    MaterialSymbol {
        name: "info",
        codepoint: '\u{e88e}',
    },
    MaterialSymbol {
        name: "info_i",
        codepoint: '\u{f59b}',
    },
    MaterialSymbol {
        name: "infrared",
        codepoint: '\u{f87c}',
    },
    MaterialSymbol {
        name: "ink_eraser",
        codepoint: '\u{e6d0}',
    },
    MaterialSymbol {
        name: "ink_eraser_off",
        codepoint: '\u{e7e3}',
    },
    MaterialSymbol {
        name: "ink_highlighter",
        codepoint: '\u{e6d1}',
    },
    MaterialSymbol {
        name: "ink_highlighter_move",
        codepoint: '\u{f524}',
    },
    MaterialSymbol {
        name: "ink_highlighter_off",
        codepoint: '\u{fff14}',
    },
    MaterialSymbol {
        name: "ink_marker",
        codepoint: '\u{e6d2}',
    },
    MaterialSymbol {
        name: "ink_pen",
        codepoint: '\u{e6d3}',
    },
    MaterialSymbol {
        name: "ink_selection",
        codepoint: '\u{ef52}',
    },
    MaterialSymbol {
        name: "inpatient",
        codepoint: '\u{e0fe}',
    },
    MaterialSymbol {
        name: "input",
        codepoint: '\u{e890}',
    },
    MaterialSymbol {
        name: "input_circle",
        codepoint: '\u{f71a}',
    },
    MaterialSymbol {
        name: "insert_chart",
        codepoint: '\u{f0cc}',
    },
    MaterialSymbol {
        name: "insert_chart_filled",
        codepoint: '\u{f0cc}',
    },
    MaterialSymbol {
        name: "insert_chart_outlined",
        codepoint: '\u{f0cc}',
    },
    MaterialSymbol {
        name: "insert_comment",
        codepoint: '\u{e24c}',
    },
    MaterialSymbol {
        name: "insert_drive_file",
        codepoint: '\u{e66d}',
    },
    MaterialSymbol {
        name: "insert_emoticon",
        codepoint: '\u{ea22}',
    },
    MaterialSymbol {
        name: "insert_invitation",
        codepoint: '\u{e878}',
    },
    MaterialSymbol {
        name: "insert_link",
        codepoint: '\u{e250}',
    },
    MaterialSymbol {
        name: "insert_page_break",
        codepoint: '\u{eaca}',
    },
    MaterialSymbol {
        name: "insert_photo",
        codepoint: '\u{e3f4}',
    },
    MaterialSymbol {
        name: "insert_text",
        codepoint: '\u{f827}',
    },
    MaterialSymbol {
        name: "insights",
        codepoint: '\u{f092}',
    },
    MaterialSymbol {
        name: "install_desktop",
        codepoint: '\u{eb71}',
    },
    MaterialSymbol {
        name: "install_mobile",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "instant_mix",
        codepoint: '\u{e026}',
    },
    MaterialSymbol {
        name: "integration_instructions",
        codepoint: '\u{ef54}',
    },
    MaterialSymbol {
        name: "interactive_space",
        codepoint: '\u{f7ff}',
    },
    MaterialSymbol {
        name: "interests",
        codepoint: '\u{e7c8}',
    },
    MaterialSymbol {
        name: "interpreter_mode",
        codepoint: '\u{e83b}',
    },
    MaterialSymbol {
        name: "inventory",
        codepoint: '\u{e179}',
    },
    MaterialSymbol {
        name: "inventory_2",
        codepoint: '\u{e1a1}',
    },
    MaterialSymbol {
        name: "invert_colors",
        codepoint: '\u{e891}',
    },
    MaterialSymbol {
        name: "invert_colors_off",
        codepoint: '\u{e0c4}',
    },
    MaterialSymbol {
        name: "ios",
        codepoint: '\u{e027}',
    },
    MaterialSymbol {
        name: "ios_share",
        codepoint: '\u{e6b8}',
    },
    MaterialSymbol {
        name: "iron",
        codepoint: '\u{e583}',
    },
    MaterialSymbol {
        name: "iso",
        codepoint: '\u{e3f6}',
    },
    MaterialSymbol {
        name: "jamboard_kiosk",
        codepoint: '\u{e9b5}',
    },
    MaterialSymbol {
        name: "japanese_curry",
        codepoint: '\u{f284}',
    },
    MaterialSymbol {
        name: "japanese_flag",
        codepoint: '\u{f283}',
    },
    MaterialSymbol {
        name: "javascript",
        codepoint: '\u{eb7c}',
    },
    MaterialSymbol {
        name: "jewelry",
        codepoint: '\u{ffedb}',
    },
    MaterialSymbol {
        name: "join",
        codepoint: '\u{f84f}',
    },
    MaterialSymbol {
        name: "join_full",
        codepoint: '\u{f84f}',
    },
    MaterialSymbol {
        name: "join_inner",
        codepoint: '\u{eaf4}',
    },
    MaterialSymbol {
        name: "join_left",
        codepoint: '\u{eaf2}',
    },
    MaterialSymbol {
        name: "join_right",
        codepoint: '\u{eaea}',
    },
    MaterialSymbol {
        name: "joystick",
        codepoint: '\u{f5ee}',
    },
    MaterialSymbol {
        name: "jump_to_element",
        codepoint: '\u{f719}',
    },
    MaterialSymbol {
        name: "kanji_alcohol",
        codepoint: '\u{f23e}',
    },
    MaterialSymbol {
        name: "kayaking",
        codepoint: '\u{e50c}',
    },
    MaterialSymbol {
        name: "kebab_dining",
        codepoint: '\u{e842}',
    },
    MaterialSymbol {
        name: "keep",
        codepoint: '\u{f027}',
    },
    MaterialSymbol {
        name: "keep_off",
        codepoint: '\u{e6f9}',
    },
    MaterialSymbol {
        name: "keep_pin",
        codepoint: '\u{f027}',
    },
    MaterialSymbol {
        name: "keep_public",
        codepoint: '\u{f56f}',
    },
    MaterialSymbol {
        name: "kettle",
        codepoint: '\u{e2b9}',
    },
    MaterialSymbol {
        name: "key",
        codepoint: '\u{e73c}',
    },
    MaterialSymbol {
        name: "key_off",
        codepoint: '\u{eb84}',
    },
    MaterialSymbol {
        name: "key_vertical",
        codepoint: '\u{f51a}',
    },
    MaterialSymbol {
        name: "key_visualizer",
        codepoint: '\u{f199}',
    },
    MaterialSymbol {
        name: "keyboard",
        codepoint: '\u{e312}',
    },
    MaterialSymbol {
        name: "keyboard_alt",
        codepoint: '\u{f028}',
    },
    MaterialSymbol {
        name: "keyboard_arrow_down",
        codepoint: '\u{e313}',
    },
    MaterialSymbol {
        name: "keyboard_arrow_left",
        codepoint: '\u{e314}',
    },
    MaterialSymbol {
        name: "keyboard_arrow_right",
        codepoint: '\u{e315}',
    },
    MaterialSymbol {
        name: "keyboard_arrow_up",
        codepoint: '\u{e316}',
    },
    MaterialSymbol {
        name: "keyboard_backspace",
        codepoint: '\u{e317}',
    },
    MaterialSymbol {
        name: "keyboard_capslock",
        codepoint: '\u{e318}',
    },
    MaterialSymbol {
        name: "keyboard_capslock_badge",
        codepoint: '\u{f7de}',
    },
    MaterialSymbol {
        name: "keyboard_command_key",
        codepoint: '\u{eae7}',
    },
    MaterialSymbol {
        name: "keyboard_control_key",
        codepoint: '\u{eae6}',
    },
    MaterialSymbol {
        name: "keyboard_double_arrow_down",
        codepoint: '\u{ead0}',
    },
    MaterialSymbol {
        name: "keyboard_double_arrow_left",
        codepoint: '\u{eac3}',
    },
    MaterialSymbol {
        name: "keyboard_double_arrow_right",
        codepoint: '\u{eac9}',
    },
    MaterialSymbol {
        name: "keyboard_double_arrow_up",
        codepoint: '\u{eacf}',
    },
    MaterialSymbol {
        name: "keyboard_external_input",
        codepoint: '\u{f7dd}',
    },
    MaterialSymbol {
        name: "keyboard_full",
        codepoint: '\u{f7dc}',
    },
    MaterialSymbol {
        name: "keyboard_hide",
        codepoint: '\u{e31a}',
    },
    MaterialSymbol {
        name: "keyboard_keys",
        codepoint: '\u{f67b}',
    },
    MaterialSymbol {
        name: "keyboard_lock",
        codepoint: '\u{f492}',
    },
    MaterialSymbol {
        name: "keyboard_lock_off",
        codepoint: '\u{f491}',
    },
    MaterialSymbol {
        name: "keyboard_off",
        codepoint: '\u{f67a}',
    },
    MaterialSymbol {
        name: "keyboard_onscreen",
        codepoint: '\u{f7db}',
    },
    MaterialSymbol {
        name: "keyboard_option_key",
        codepoint: '\u{eae8}',
    },
    MaterialSymbol {
        name: "keyboard_previous_language",
        codepoint: '\u{f7da}',
    },
    MaterialSymbol {
        name: "keyboard_return",
        codepoint: '\u{e31b}',
    },
    MaterialSymbol {
        name: "keyboard_tab",
        codepoint: '\u{e31c}',
    },
    MaterialSymbol {
        name: "keyboard_tab_rtl",
        codepoint: '\u{ec73}',
    },
    MaterialSymbol {
        name: "keyboard_voice",
        codepoint: '\u{e31d}',
    },
    MaterialSymbol {
        name: "kid_star",
        codepoint: '\u{f526}',
    },
    MaterialSymbol {
        name: "king_bed",
        codepoint: '\u{ea45}',
    },
    MaterialSymbol {
        name: "kitchen",
        codepoint: '\u{eb47}',
    },
    MaterialSymbol {
        name: "kitesurfing",
        codepoint: '\u{e50d}',
    },
    MaterialSymbol {
        name: "lab_panel",
        codepoint: '\u{e103}',
    },
    MaterialSymbol {
        name: "lab_profile",
        codepoint: '\u{e104}',
    },
    MaterialSymbol {
        name: "lab_research",
        codepoint: '\u{f80b}',
    },
    MaterialSymbol {
        name: "label",
        codepoint: '\u{e893}',
    },
    MaterialSymbol {
        name: "label_important",
        codepoint: '\u{e948}',
    },
    MaterialSymbol {
        name: "label_important_outline",
        codepoint: '\u{e948}',
    },
    MaterialSymbol {
        name: "label_off",
        codepoint: '\u{e9b6}',
    },
    MaterialSymbol {
        name: "label_outline",
        codepoint: '\u{e893}',
    },
    MaterialSymbol {
        name: "labs",
        codepoint: '\u{e105}',
    },
    MaterialSymbol {
        name: "lan",
        codepoint: '\u{eb2f}',
    },
    MaterialSymbol {
        name: "landscape",
        codepoint: '\u{e564}',
    },
    MaterialSymbol {
        name: "landscape_2",
        codepoint: '\u{f4c4}',
    },
    MaterialSymbol {
        name: "landscape_2_edit",
        codepoint: '\u{f310}',
    },
    MaterialSymbol {
        name: "landscape_2_off",
        codepoint: '\u{f4c3}',
    },
    MaterialSymbol {
        name: "landslide",
        codepoint: '\u{ebd7}',
    },
    MaterialSymbol {
        name: "language",
        codepoint: '\u{ea07}',
    },
    MaterialSymbol {
        name: "language_chinese_array",
        codepoint: '\u{f766}',
    },
    MaterialSymbol {
        name: "language_chinese_cangjie",
        codepoint: '\u{f765}',
    },
    MaterialSymbol {
        name: "language_chinese_dayi",
        codepoint: '\u{f764}',
    },
    MaterialSymbol {
        name: "language_chinese_pinyin",
        codepoint: '\u{f763}',
    },
    MaterialSymbol {
        name: "language_chinese_quick",
        codepoint: '\u{f762}',
    },
    MaterialSymbol {
        name: "language_chinese_wubi",
        codepoint: '\u{f761}',
    },
    MaterialSymbol {
        name: "language_french",
        codepoint: '\u{f760}',
    },
    MaterialSymbol {
        name: "language_gb_english",
        codepoint: '\u{f75f}',
    },
    MaterialSymbol {
        name: "language_international",
        codepoint: '\u{f75e}',
    },
    MaterialSymbol {
        name: "language_japanese_kana",
        codepoint: '\u{f513}',
    },
    MaterialSymbol {
        name: "language_korean_latin",
        codepoint: '\u{f75d}',
    },
    MaterialSymbol {
        name: "language_pinyin",
        codepoint: '\u{f75c}',
    },
    MaterialSymbol {
        name: "language_spanish",
        codepoint: '\u{f5e9}',
    },
    MaterialSymbol {
        name: "language_us",
        codepoint: '\u{f759}',
    },
    MaterialSymbol {
        name: "language_us_colemak",
        codepoint: '\u{f75b}',
    },
    MaterialSymbol {
        name: "language_us_dvorak",
        codepoint: '\u{f75a}',
    },
    MaterialSymbol {
        name: "laps",
        codepoint: '\u{f6b9}',
    },
    MaterialSymbol {
        name: "laptop",
        codepoint: '\u{e31e}',
    },
    MaterialSymbol {
        name: "laptop_car",
        codepoint: '\u{f3cd}',
    },
    MaterialSymbol {
        name: "laptop_chromebook",
        codepoint: '\u{e31f}',
    },
    MaterialSymbol {
        name: "laptop_mac",
        codepoint: '\u{e320}',
    },
    MaterialSymbol {
        name: "laptop_windows",
        codepoint: '\u{e321}',
    },
    MaterialSymbol {
        name: "lasso_select",
        codepoint: '\u{eb03}',
    },
    MaterialSymbol {
        name: "last_page",
        codepoint: '\u{e5dd}',
    },
    MaterialSymbol {
        name: "launch",
        codepoint: '\u{e89e}',
    },
    MaterialSymbol {
        name: "laundry",
        codepoint: '\u{e2a8}',
    },
    MaterialSymbol {
        name: "layers",
        codepoint: '\u{e53b}',
    },
    MaterialSymbol {
        name: "layers_clear",
        codepoint: '\u{e53c}',
    },
    MaterialSymbol {
        name: "lda",
        codepoint: '\u{e106}',
    },
    MaterialSymbol {
        name: "leaderboard",
        codepoint: '\u{f20c}',
    },
    MaterialSymbol {
        name: "leak_add",
        codepoint: '\u{e3f8}',
    },
    MaterialSymbol {
        name: "leak_remove",
        codepoint: '\u{e3f9}',
    },
    MaterialSymbol {
        name: "left_click",
        codepoint: '\u{f718}',
    },
    MaterialSymbol {
        name: "left_panel_close",
        codepoint: '\u{f717}',
    },
    MaterialSymbol {
        name: "left_panel_open",
        codepoint: '\u{f716}',
    },
    MaterialSymbol {
        name: "legend_toggle",
        codepoint: '\u{f11b}',
    },
    MaterialSymbol {
        name: "lens",
        codepoint: '\u{e3fa}',
    },
    MaterialSymbol {
        name: "lens_blur",
        codepoint: '\u{f029}',
    },
    MaterialSymbol {
        name: "letter_switch",
        codepoint: '\u{f758}',
    },
    MaterialSymbol {
        name: "library_add",
        codepoint: '\u{e03c}',
    },
    MaterialSymbol {
        name: "library_add_check",
        codepoint: '\u{e9b7}',
    },
    MaterialSymbol {
        name: "library_books",
        codepoint: '\u{e02f}',
    },
    MaterialSymbol {
        name: "library_music",
        codepoint: '\u{e030}',
    },
    MaterialSymbol {
        name: "license",
        codepoint: '\u{eb04}',
    },
    MaterialSymbol {
        name: "lift_to_talk",
        codepoint: '\u{efa3}',
    },
    MaterialSymbol {
        name: "light",
        codepoint: '\u{f02a}',
    },
    MaterialSymbol {
        name: "light_group",
        codepoint: '\u{e28b}',
    },
    MaterialSymbol {
        name: "light_group_2",
        codepoint: '\u{fff76}',
    },
    MaterialSymbol {
        name: "light_mode",
        codepoint: '\u{e518}',
    },
    MaterialSymbol {
        name: "light_mode_auto",
        codepoint: '\u{fff00}',
    },
    MaterialSymbol {
        name: "light_off",
        codepoint: '\u{e9b8}',
    },
    MaterialSymbol {
        name: "lightbulb",
        codepoint: '\u{e90f}',
    },
    MaterialSymbol {
        name: "lightbulb_2",
        codepoint: '\u{f3e3}',
    },
    MaterialSymbol {
        name: "lightbulb_circle",
        codepoint: '\u{ebfe}',
    },
    MaterialSymbol {
        name: "lightbulb_outline",
        codepoint: '\u{e90f}',
    },
    MaterialSymbol {
        name: "lightning_stand",
        codepoint: '\u{efa4}',
    },
    MaterialSymbol {
        name: "lightstrip",
        codepoint: '\u{fff75}',
    },
    MaterialSymbol {
        name: "line_axis",
        codepoint: '\u{ea9a}',
    },
    MaterialSymbol {
        name: "line_curve",
        codepoint: '\u{f757}',
    },
    MaterialSymbol {
        name: "line_end",
        codepoint: '\u{f826}',
    },
    MaterialSymbol {
        name: "line_end_arrow",
        codepoint: '\u{f81d}',
    },
    MaterialSymbol {
        name: "line_end_arrow_notch",
        codepoint: '\u{f81c}',
    },
    MaterialSymbol {
        name: "line_end_circle",
        codepoint: '\u{f81b}',
    },
    MaterialSymbol {
        name: "line_end_diamond",
        codepoint: '\u{f81a}',
    },
    MaterialSymbol {
        name: "line_end_square",
        codepoint: '\u{f819}',
    },
    MaterialSymbol {
        name: "line_start",
        codepoint: '\u{f825}',
    },
    MaterialSymbol {
        name: "line_start_arrow",
        codepoint: '\u{f818}',
    },
    MaterialSymbol {
        name: "line_start_arrow_notch",
        codepoint: '\u{f817}',
    },
    MaterialSymbol {
        name: "line_start_circle",
        codepoint: '\u{f816}',
    },
    MaterialSymbol {
        name: "line_start_diamond",
        codepoint: '\u{f815}',
    },
    MaterialSymbol {
        name: "line_start_square",
        codepoint: '\u{f814}',
    },
    MaterialSymbol {
        name: "line_style",
        codepoint: '\u{e919}',
    },
    MaterialSymbol {
        name: "line_weight",
        codepoint: '\u{e91a}',
    },
    MaterialSymbol {
        name: "linear_scale",
        codepoint: '\u{e260}',
    },
    MaterialSymbol {
        name: "link",
        codepoint: '\u{e250}',
    },
    MaterialSymbol {
        name: "link_2",
        codepoint: '\u{fffb5}',
    },
    MaterialSymbol {
        name: "link_off",
        codepoint: '\u{e16f}',
    },
    MaterialSymbol {
        name: "linked_camera",
        codepoint: '\u{e438}',
    },
    MaterialSymbol {
        name: "linked_services",
        codepoint: '\u{f535}',
    },
    MaterialSymbol {
        name: "lips",
        codepoint: '\u{eeb2}',
    },
    MaterialSymbol {
        name: "liquor",
        codepoint: '\u{ea60}',
    },
    MaterialSymbol {
        name: "list",
        codepoint: '\u{e896}',
    },
    MaterialSymbol {
        name: "list_2",
        codepoint: '\u{ffeca}',
    },
    MaterialSymbol {
        name: "list_alt",
        codepoint: '\u{e0ee}',
    },
    MaterialSymbol {
        name: "list_alt_add",
        codepoint: '\u{f756}',
    },
    MaterialSymbol {
        name: "list_alt_check",
        codepoint: '\u{f3de}',
    },
    MaterialSymbol {
        name: "list_arrow",
        codepoint: '\u{fff33}',
    },
    MaterialSymbol {
        name: "lists",
        codepoint: '\u{e9b9}',
    },
    MaterialSymbol {
        name: "live_help",
        codepoint: '\u{e0c6}',
    },
    MaterialSymbol {
        name: "live_tv",
        codepoint: '\u{e63a}',
    },
    MaterialSymbol {
        name: "living",
        codepoint: '\u{f02b}',
    },
    MaterialSymbol {
        name: "local_activity",
        codepoint: '\u{e553}',
    },
    MaterialSymbol {
        name: "local_airport",
        codepoint: '\u{e53d}',
    },
    MaterialSymbol {
        name: "local_atm",
        codepoint: '\u{e53e}',
    },
    MaterialSymbol {
        name: "local_bar",
        codepoint: '\u{e540}',
    },
    MaterialSymbol {
        name: "local_cafe",
        codepoint: '\u{eb44}',
    },
    MaterialSymbol {
        name: "local_car_wash",
        codepoint: '\u{e542}',
    },
    MaterialSymbol {
        name: "local_convenience_store",
        codepoint: '\u{e543}',
    },
    MaterialSymbol {
        name: "local_dining",
        codepoint: '\u{e561}',
    },
    MaterialSymbol {
        name: "local_drink",
        codepoint: '\u{e544}',
    },
    MaterialSymbol {
        name: "local_fire_department",
        codepoint: '\u{ef55}',
    },
    MaterialSymbol {
        name: "local_florist",
        codepoint: '\u{e545}',
    },
    MaterialSymbol {
        name: "local_gas_station",
        codepoint: '\u{e546}',
    },
    MaterialSymbol {
        name: "local_grocery_store",
        codepoint: '\u{e8cc}',
    },
    MaterialSymbol {
        name: "local_hospital",
        codepoint: '\u{e548}',
    },
    MaterialSymbol {
        name: "local_hotel",
        codepoint: '\u{e549}',
    },
    MaterialSymbol {
        name: "local_laundry_service",
        codepoint: '\u{e54a}',
    },
    MaterialSymbol {
        name: "local_library",
        codepoint: '\u{e54b}',
    },
    MaterialSymbol {
        name: "local_mall",
        codepoint: '\u{e54c}',
    },
    MaterialSymbol {
        name: "local_movies",
        codepoint: '\u{e8da}',
    },
    MaterialSymbol {
        name: "local_offer",
        codepoint: '\u{f05b}',
    },
    MaterialSymbol {
        name: "local_parking",
        codepoint: '\u{e54f}',
    },
    MaterialSymbol {
        name: "local_pharmacy",
        codepoint: '\u{e550}',
    },
    MaterialSymbol {
        name: "local_phone",
        codepoint: '\u{f0d4}',
    },
    MaterialSymbol {
        name: "local_pizza",
        codepoint: '\u{e552}',
    },
    MaterialSymbol {
        name: "local_play",
        codepoint: '\u{e553}',
    },
    MaterialSymbol {
        name: "local_police",
        codepoint: '\u{ef56}',
    },
    MaterialSymbol {
        name: "local_post_office",
        codepoint: '\u{e554}',
    },
    MaterialSymbol {
        name: "local_printshop",
        codepoint: '\u{e8ad}',
    },
    MaterialSymbol {
        name: "local_see",
        codepoint: '\u{e557}',
    },
    MaterialSymbol {
        name: "local_shipping",
        codepoint: '\u{e558}',
    },
    MaterialSymbol {
        name: "local_taxi",
        codepoint: '\u{e559}',
    },
    MaterialSymbol {
        name: "location_automation",
        codepoint: '\u{f14f}',
    },
    MaterialSymbol {
        name: "location_away",
        codepoint: '\u{f150}',
    },
    MaterialSymbol {
        name: "location_chip",
        codepoint: '\u{f850}',
    },
    MaterialSymbol {
        name: "location_city",
        codepoint: '\u{e7f1}',
    },
    MaterialSymbol {
        name: "location_disabled",
        codepoint: '\u{e1b6}',
    },
    MaterialSymbol {
        name: "location_home",
        codepoint: '\u{f152}',
    },
    MaterialSymbol {
        name: "location_off",
        codepoint: '\u{e0c7}',
    },
    MaterialSymbol {
        name: "location_on",
        codepoint: '\u{f1db}',
    },
    MaterialSymbol {
        name: "location_pin",
        codepoint: '\u{f1db}',
    },
    MaterialSymbol {
        name: "location_searching",
        codepoint: '\u{e1b7}',
    },
    MaterialSymbol {
        name: "locator_tag",
        codepoint: '\u{f8c1}',
    },
    MaterialSymbol {
        name: "lock",
        codepoint: '\u{e899}',
    },
    MaterialSymbol {
        name: "lock_clock",
        codepoint: '\u{ef57}',
    },
    MaterialSymbol {
        name: "lock_open",
        codepoint: '\u{e898}',
    },
    MaterialSymbol {
        name: "lock_open_circle",
        codepoint: '\u{f361}',
    },
    MaterialSymbol {
        name: "lock_open_right",
        codepoint: '\u{f656}',
    },
    MaterialSymbol {
        name: "lock_outline",
        codepoint: '\u{e899}',
    },
    MaterialSymbol {
        name: "lock_person",
        codepoint: '\u{f8f3}',
    },
    MaterialSymbol {
        name: "lock_reset",
        codepoint: '\u{eade}',
    },
    MaterialSymbol {
        name: "login",
        codepoint: '\u{ea77}',
    },
    MaterialSymbol {
        name: "logo_dev",
        codepoint: '\u{ead6}',
    },
    MaterialSymbol {
        name: "logout",
        codepoint: '\u{e9ba}',
    },
    MaterialSymbol {
        name: "looks",
        codepoint: '\u{e3fc}',
    },
    MaterialSymbol {
        name: "looks_0",
        codepoint: '\u{ffe97}',
    },
    MaterialSymbol {
        name: "looks_3",
        codepoint: '\u{e3fb}',
    },
    MaterialSymbol {
        name: "looks_4",
        codepoint: '\u{e3fd}',
    },
    MaterialSymbol {
        name: "looks_5",
        codepoint: '\u{e3fe}',
    },
    MaterialSymbol {
        name: "looks_6",
        codepoint: '\u{e3ff}',
    },
    MaterialSymbol {
        name: "looks_7",
        codepoint: '\u{ffe9a}',
    },
    MaterialSymbol {
        name: "looks_8",
        codepoint: '\u{ffe99}',
    },
    MaterialSymbol {
        name: "looks_9",
        codepoint: '\u{ffe98}',
    },
    MaterialSymbol {
        name: "looks_one",
        codepoint: '\u{e400}',
    },
    MaterialSymbol {
        name: "looks_two",
        codepoint: '\u{e401}',
    },
    MaterialSymbol {
        name: "loop",
        codepoint: '\u{e863}',
    },
    MaterialSymbol {
        name: "loupe",
        codepoint: '\u{e402}',
    },
    MaterialSymbol {
        name: "low_density",
        codepoint: '\u{f79b}',
    },
    MaterialSymbol {
        name: "low_priority",
        codepoint: '\u{e16d}',
    },
    MaterialSymbol {
        name: "lowercase",
        codepoint: '\u{f48a}',
    },
    MaterialSymbol {
        name: "loyalty",
        codepoint: '\u{e89a}',
    },
    MaterialSymbol {
        name: "lte_mobiledata",
        codepoint: '\u{f02c}',
    },
    MaterialSymbol {
        name: "lte_mobiledata_badge",
        codepoint: '\u{f7d9}',
    },
    MaterialSymbol {
        name: "lte_plus_mobiledata",
        codepoint: '\u{f02d}',
    },
    MaterialSymbol {
        name: "lte_plus_mobiledata_badge",
        codepoint: '\u{f7d8}',
    },
    MaterialSymbol {
        name: "luggage",
        codepoint: '\u{f235}',
    },
    MaterialSymbol {
        name: "lunch_dining",
        codepoint: '\u{ea61}',
    },
    MaterialSymbol {
        name: "lyrics",
        codepoint: '\u{ec0b}',
    },
    MaterialSymbol {
        name: "macro_auto",
        codepoint: '\u{f6f2}',
    },
    MaterialSymbol {
        name: "macro_off",
        codepoint: '\u{f8d2}',
    },
    MaterialSymbol {
        name: "magic_button",
        codepoint: '\u{f136}',
    },
    MaterialSymbol {
        name: "magic_exchange",
        codepoint: '\u{f7f4}',
    },
    MaterialSymbol {
        name: "magic_tether",
        codepoint: '\u{f7d7}',
    },
    MaterialSymbol {
        name: "magnification_large",
        codepoint: '\u{f83d}',
    },
    MaterialSymbol {
        name: "magnification_small",
        codepoint: '\u{f83c}',
    },
    MaterialSymbol {
        name: "magnify_docked",
        codepoint: '\u{f7d6}',
    },
    MaterialSymbol {
        name: "magnify_fullscreen",
        codepoint: '\u{f7d5}',
    },
    MaterialSymbol {
        name: "mail",
        codepoint: '\u{e159}',
    },
    MaterialSymbol {
        name: "mail_asterisk",
        codepoint: '\u{eef4}',
    },
    MaterialSymbol {
        name: "mail_lock",
        codepoint: '\u{ec0a}',
    },
    MaterialSymbol {
        name: "mail_off",
        codepoint: '\u{f48b}',
    },
    MaterialSymbol {
        name: "mail_outline",
        codepoint: '\u{e159}',
    },
    MaterialSymbol {
        name: "mail_shield",
        codepoint: '\u{f249}',
    },
    MaterialSymbol {
        name: "male",
        codepoint: '\u{e58e}',
    },
    MaterialSymbol {
        name: "man",
        codepoint: '\u{e4eb}',
    },
    MaterialSymbol {
        name: "man_2",
        codepoint: '\u{f8e1}',
    },
    MaterialSymbol {
        name: "man_3",
        codepoint: '\u{f8e2}',
    },
    MaterialSymbol {
        name: "man_4",
        codepoint: '\u{f8e3}',
    },
    MaterialSymbol {
        name: "manage_accounts",
        codepoint: '\u{f02e}',
    },
    MaterialSymbol {
        name: "manage_history",
        codepoint: '\u{ebe7}',
    },
    MaterialSymbol {
        name: "manage_search",
        codepoint: '\u{f02f}',
    },
    MaterialSymbol {
        name: "manga",
        codepoint: '\u{f5e3}',
    },
    MaterialSymbol {
        name: "manufacturing",
        codepoint: '\u{e726}',
    },
    MaterialSymbol {
        name: "map",
        codepoint: '\u{e55b}',
    },
    MaterialSymbol {
        name: "map_pin_heart",
        codepoint: '\u{f298}',
    },
    MaterialSymbol {
        name: "map_pin_review",
        codepoint: '\u{f297}',
    },
    MaterialSymbol {
        name: "map_search",
        codepoint: '\u{f3ca}',
    },
    MaterialSymbol {
        name: "maps_home_work",
        codepoint: '\u{f030}',
    },
    MaterialSymbol {
        name: "maps_ugc",
        codepoint: '\u{ef58}',
    },
    MaterialSymbol {
        name: "margin",
        codepoint: '\u{e9bb}',
    },
    MaterialSymbol {
        name: "mark_as_unread",
        codepoint: '\u{e9bc}',
    },
    MaterialSymbol {
        name: "mark_chat_read",
        codepoint: '\u{f18b}',
    },
    MaterialSymbol {
        name: "mark_chat_unread",
        codepoint: '\u{f189}',
    },
    MaterialSymbol {
        name: "mark_email_read",
        codepoint: '\u{f18c}',
    },
    MaterialSymbol {
        name: "mark_email_unread",
        codepoint: '\u{f18a}',
    },
    MaterialSymbol {
        name: "mark_unread_chat_alt",
        codepoint: '\u{eb9d}',
    },
    MaterialSymbol {
        name: "markdown",
        codepoint: '\u{f552}',
    },
    MaterialSymbol {
        name: "markdown_convert",
        codepoint: '\u{ffea0}',
    },
    MaterialSymbol {
        name: "markdown_copy",
        codepoint: '\u{f553}',
    },
    MaterialSymbol {
        name: "markdown_document",
        codepoint: '\u{ffe9f}',
    },
    MaterialSymbol {
        name: "markdown_paste",
        codepoint: '\u{f554}',
    },
    MaterialSymbol {
        name: "markunread",
        codepoint: '\u{e159}',
    },
    MaterialSymbol {
        name: "markunread_mailbox",
        codepoint: '\u{e89b}',
    },
    MaterialSymbol {
        name: "masked_transitions",
        codepoint: '\u{e72e}',
    },
    MaterialSymbol {
        name: "masked_transitions_add",
        codepoint: '\u{f42b}',
    },
    MaterialSymbol {
        name: "masks",
        codepoint: '\u{f218}',
    },
    MaterialSymbol {
        name: "massage",
        codepoint: '\u{f2c2}',
    },
    MaterialSymbol {
        name: "match_case",
        codepoint: '\u{f6f1}',
    },
    MaterialSymbol {
        name: "match_case_off",
        codepoint: '\u{f36f}',
    },
    MaterialSymbol {
        name: "match_word",
        codepoint: '\u{f6f0}',
    },
    MaterialSymbol {
        name: "matter",
        codepoint: '\u{e907}',
    },
    MaterialSymbol {
        name: "maximize",
        codepoint: '\u{e930}',
    },
    MaterialSymbol {
        name: "meal_dinner",
        codepoint: '\u{f23d}',
    },
    MaterialSymbol {
        name: "meal_lunch",
        codepoint: '\u{f23c}',
    },
    MaterialSymbol {
        name: "measuring_tape",
        codepoint: '\u{f6af}',
    },
    MaterialSymbol {
        name: "media_bluetooth_off",
        codepoint: '\u{f031}',
    },
    MaterialSymbol {
        name: "media_bluetooth_on",
        codepoint: '\u{f032}',
    },
    MaterialSymbol {
        name: "media_link",
        codepoint: '\u{f83f}',
    },
    MaterialSymbol {
        name: "media_output",
        codepoint: '\u{f4f2}',
    },
    MaterialSymbol {
        name: "media_output_off",
        codepoint: '\u{f4f3}',
    },
    MaterialSymbol {
        name: "mediation",
        codepoint: '\u{efa7}',
    },
    MaterialSymbol {
        name: "medical_information",
        codepoint: '\u{ebed}',
    },
    MaterialSymbol {
        name: "medical_mask",
        codepoint: '\u{f80a}',
    },
    MaterialSymbol {
        name: "medical_services",
        codepoint: '\u{f109}',
    },
    MaterialSymbol {
        name: "medication",
        codepoint: '\u{f033}',
    },
    MaterialSymbol {
        name: "medication_liquid",
        codepoint: '\u{ea87}',
    },
    MaterialSymbol {
        name: "meeting_room",
        codepoint: '\u{eb4f}',
    },
    MaterialSymbol {
        name: "memory",
        codepoint: '\u{e322}',
    },
    MaterialSymbol {
        name: "memory_alt",
        codepoint: '\u{f7a3}',
    },
    MaterialSymbol {
        name: "menstrual_health",
        codepoint: '\u{f6e1}',
    },
    MaterialSymbol {
        name: "menu",
        codepoint: '\u{e5d2}',
    },
    MaterialSymbol {
        name: "menu_book",
        codepoint: '\u{ea19}',
    },
    MaterialSymbol {
        name: "menu_book_2",
        codepoint: '\u{f291}',
    },
    MaterialSymbol {
        name: "menu_open",
        codepoint: '\u{e9bd}',
    },
    MaterialSymbol {
        name: "merge",
        codepoint: '\u{eb98}',
    },
    MaterialSymbol {
        name: "merge_type",
        codepoint: '\u{e252}',
    },
    MaterialSymbol {
        name: "message",
        codepoint: '\u{e0c9}',
    },
    MaterialSymbol {
        name: "metabolism",
        codepoint: '\u{e10b}',
    },
    MaterialSymbol {
        name: "metro",
        codepoint: '\u{f474}',
    },
    MaterialSymbol {
        name: "mfg_nest_yale_lock",
        codepoint: '\u{f11d}',
    },
    MaterialSymbol {
        name: "mic",
        codepoint: '\u{e31d}',
    },
    MaterialSymbol {
        name: "mic_alert",
        codepoint: '\u{f392}',
    },
    MaterialSymbol {
        name: "mic_double",
        codepoint: '\u{f5d1}',
    },
    MaterialSymbol {
        name: "mic_external_off",
        codepoint: '\u{ef59}',
    },
    MaterialSymbol {
        name: "mic_external_on",
        codepoint: '\u{ef5a}',
    },
    MaterialSymbol {
        name: "mic_gear",
        codepoint: '\u{eeba}',
    },
    MaterialSymbol {
        name: "mic_none",
        codepoint: '\u{e31d}',
    },
    MaterialSymbol {
        name: "mic_off",
        codepoint: '\u{e02b}',
    },
    MaterialSymbol {
        name: "microbiology",
        codepoint: '\u{e10c}',
    },
    MaterialSymbol {
        name: "microwave",
        codepoint: '\u{f204}',
    },
    MaterialSymbol {
        name: "microwave_gen",
        codepoint: '\u{e847}',
    },
    MaterialSymbol {
        name: "military_tech",
        codepoint: '\u{ea3f}',
    },
    MaterialSymbol {
        name: "mimo",
        codepoint: '\u{e9be}',
    },
    MaterialSymbol {
        name: "mimo_disconnect",
        codepoint: '\u{e9bf}',
    },
    MaterialSymbol {
        name: "mindfulness",
        codepoint: '\u{f6e0}',
    },
    MaterialSymbol {
        name: "minimize",
        codepoint: '\u{e931}',
    },
    MaterialSymbol {
        name: "minor_crash",
        codepoint: '\u{ebf1}',
    },
    MaterialSymbol {
        name: "mintmark",
        codepoint: '\u{efa9}',
    },
    MaterialSymbol {
        name: "missed_video_call",
        codepoint: '\u{f0ce}',
    },
    MaterialSymbol {
        name: "missed_video_call_filled",
        codepoint: '\u{f0ce}',
    },
    MaterialSymbol {
        name: "missing_controller",
        codepoint: '\u{e701}',
    },
    MaterialSymbol {
        name: "mist",
        codepoint: '\u{e188}',
    },
    MaterialSymbol {
        name: "mitre",
        codepoint: '\u{f547}',
    },
    MaterialSymbol {
        name: "mixture_med",
        codepoint: '\u{e4c8}',
    },
    MaterialSymbol {
        name: "mms",
        codepoint: '\u{e618}',
    },
    MaterialSymbol {
        name: "mobile",
        codepoint: '\u{e7ba}',
    },
    MaterialSymbol {
        name: "mobile_2",
        codepoint: '\u{f2db}',
    },
    MaterialSymbol {
        name: "mobile_3",
        codepoint: '\u{f2da}',
    },
    MaterialSymbol {
        name: "mobile_alert",
        codepoint: '\u{f2d3}',
    },
    MaterialSymbol {
        name: "mobile_arrow_down",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "mobile_arrow_right",
        codepoint: '\u{f2d2}',
    },
    MaterialSymbol {
        name: "mobile_arrow_up_right",
        codepoint: '\u{f2b9}',
    },
    MaterialSymbol {
        name: "mobile_block",
        codepoint: '\u{f2e5}',
    },
    MaterialSymbol {
        name: "mobile_camera",
        codepoint: '\u{f44e}',
    },
    MaterialSymbol {
        name: "mobile_camera_front",
        codepoint: '\u{f2c9}',
    },
    MaterialSymbol {
        name: "mobile_camera_rear",
        codepoint: '\u{f2c8}',
    },
    MaterialSymbol {
        name: "mobile_cancel",
        codepoint: '\u{f2ea}',
    },
    MaterialSymbol {
        name: "mobile_cast",
        codepoint: '\u{f2cc}',
    },
    MaterialSymbol {
        name: "mobile_charge",
        codepoint: '\u{f2e3}',
    },
    MaterialSymbol {
        name: "mobile_chat",
        codepoint: '\u{f79f}',
    },
    MaterialSymbol {
        name: "mobile_check",
        codepoint: '\u{f073}',
    },
    MaterialSymbol {
        name: "mobile_code",
        codepoint: '\u{f2e2}',
    },
    MaterialSymbol {
        name: "mobile_dock",
        codepoint: '\u{f2e0}',
    },
    MaterialSymbol {
        name: "mobile_dots",
        codepoint: '\u{f2d0}',
    },
    MaterialSymbol {
        name: "mobile_friendly",
        codepoint: '\u{f073}',
    },
    MaterialSymbol {
        name: "mobile_gear",
        codepoint: '\u{f2d9}',
    },
    MaterialSymbol {
        name: "mobile_hand",
        codepoint: '\u{f323}',
    },
    MaterialSymbol {
        name: "mobile_hand_left",
        codepoint: '\u{f313}',
    },
    MaterialSymbol {
        name: "mobile_hand_left_off",
        codepoint: '\u{f312}',
    },
    MaterialSymbol {
        name: "mobile_hand_off",
        codepoint: '\u{f314}',
    },
    MaterialSymbol {
        name: "mobile_info",
        codepoint: '\u{f2dc}',
    },
    MaterialSymbol {
        name: "mobile_landscape",
        codepoint: '\u{ed3e}',
    },
    MaterialSymbol {
        name: "mobile_layout",
        codepoint: '\u{f2bf}',
    },
    MaterialSymbol {
        name: "mobile_lock_landscape",
        codepoint: '\u{f2d8}',
    },
    MaterialSymbol {
        name: "mobile_lock_portrait",
        codepoint: '\u{f2be}',
    },
    MaterialSymbol {
        name: "mobile_loupe",
        codepoint: '\u{f322}',
    },
    MaterialSymbol {
        name: "mobile_menu",
        codepoint: '\u{f2d1}',
    },
    MaterialSymbol {
        name: "mobile_off",
        codepoint: '\u{e201}',
    },
    MaterialSymbol {
        name: "mobile_question",
        codepoint: '\u{f2e1}',
    },
    MaterialSymbol {
        name: "mobile_rotate",
        codepoint: '\u{f2d5}',
    },
    MaterialSymbol {
        name: "mobile_rotate_lock",
        codepoint: '\u{f2d6}',
    },
    MaterialSymbol {
        name: "mobile_screen_share",
        codepoint: '\u{f2df}',
    },
    MaterialSymbol {
        name: "mobile_screensaver",
        codepoint: '\u{f321}',
    },
    MaterialSymbol {
        name: "mobile_sensor_hi",
        codepoint: '\u{f2ef}',
    },
    MaterialSymbol {
        name: "mobile_sensor_lo",
        codepoint: '\u{f2ee}',
    },
    MaterialSymbol {
        name: "mobile_share",
        codepoint: '\u{f2df}',
    },
    MaterialSymbol {
        name: "mobile_share_stack",
        codepoint: '\u{f2de}',
    },
    MaterialSymbol {
        name: "mobile_sound",
        codepoint: '\u{f2e8}',
    },
    MaterialSymbol {
        name: "mobile_sound_2",
        codepoint: '\u{f318}',
    },
    MaterialSymbol {
        name: "mobile_sound_off",
        codepoint: '\u{f7aa}',
    },
    MaterialSymbol {
        name: "mobile_speaker",
        codepoint: '\u{f320}',
    },
    MaterialSymbol {
        name: "mobile_tap",
        codepoint: '\u{ffeb2}',
    },
    MaterialSymbol {
        name: "mobile_text",
        codepoint: '\u{f2eb}',
    },
    MaterialSymbol {
        name: "mobile_text_2",
        codepoint: '\u{f2e6}',
    },
    MaterialSymbol {
        name: "mobile_theft",
        codepoint: '\u{f2a9}',
    },
    MaterialSymbol {
        name: "mobile_ticket",
        codepoint: '\u{f2e4}',
    },
    MaterialSymbol {
        name: "mobile_unlock",
        codepoint: '\u{eeea}',
    },
    MaterialSymbol {
        name: "mobile_vibrate",
        codepoint: '\u{f2cb}',
    },
    MaterialSymbol {
        name: "mobile_wrench",
        codepoint: '\u{f2b0}',
    },
    MaterialSymbol {
        name: "mobiledata_arrows",
        codepoint: '\u{fffa3}',
    },
    MaterialSymbol {
        name: "mobiledata_off",
        codepoint: '\u{f034}',
    },
    MaterialSymbol {
        name: "mode",
        codepoint: '\u{f097}',
    },
    MaterialSymbol {
        name: "mode_comment",
        codepoint: '\u{e253}',
    },
    MaterialSymbol {
        name: "mode_cool",
        codepoint: '\u{f166}',
    },
    MaterialSymbol {
        name: "mode_cool_off",
        codepoint: '\u{f167}',
    },
    MaterialSymbol {
        name: "mode_dual",
        codepoint: '\u{f557}',
    },
    MaterialSymbol {
        name: "mode_edit",
        codepoint: '\u{f097}',
    },
    MaterialSymbol {
        name: "mode_edit_outline",
        codepoint: '\u{f097}',
    },
    MaterialSymbol {
        name: "mode_fan",
        codepoint: '\u{f168}',
    },
    MaterialSymbol {
        name: "mode_fan_2",
        codepoint: '\u{fffd0}',
    },
    MaterialSymbol {
        name: "mode_fan_off",
        codepoint: '\u{ec17}',
    },
    MaterialSymbol {
        name: "mode_heat",
        codepoint: '\u{f16a}',
    },
    MaterialSymbol {
        name: "mode_heat_cool",
        codepoint: '\u{f16b}',
    },
    MaterialSymbol {
        name: "mode_heat_off",
        codepoint: '\u{f16d}',
    },
    MaterialSymbol {
        name: "mode_night",
        codepoint: '\u{f036}',
    },
    MaterialSymbol {
        name: "mode_of_travel",
        codepoint: '\u{e7ce}',
    },
    MaterialSymbol {
        name: "mode_off_on",
        codepoint: '\u{f16f}',
    },
    MaterialSymbol {
        name: "mode_standby",
        codepoint: '\u{f037}',
    },
    MaterialSymbol {
        name: "model_training",
        codepoint: '\u{f0cf}',
    },
    MaterialSymbol {
        name: "modeling",
        codepoint: '\u{f3aa}',
    },
    MaterialSymbol {
        name: "monetization_on",
        codepoint: '\u{e263}',
    },
    MaterialSymbol {
        name: "money",
        codepoint: '\u{e57d}',
    },
    MaterialSymbol {
        name: "money_bag",
        codepoint: '\u{f3ee}',
    },
    MaterialSymbol {
        name: "money_off",
        codepoint: '\u{f038}',
    },
    MaterialSymbol {
        name: "money_off_csred",
        codepoint: '\u{f038}',
    },
    MaterialSymbol {
        name: "money_range",
        codepoint: '\u{f245}',
    },
    MaterialSymbol {
        name: "monitor",
        codepoint: '\u{ef5b}',
    },
    MaterialSymbol {
        name: "monitor_heart",
        codepoint: '\u{eaa2}',
    },
    MaterialSymbol {
        name: "monitor_weight",
        codepoint: '\u{f039}',
    },
    MaterialSymbol {
        name: "monitor_weight_gain",
        codepoint: '\u{f6df}',
    },
    MaterialSymbol {
        name: "monitor_weight_loss",
        codepoint: '\u{f6de}',
    },
    MaterialSymbol {
        name: "monitoring",
        codepoint: '\u{f190}',
    },
    MaterialSymbol {
        name: "monochrome_photos",
        codepoint: '\u{e403}',
    },
    MaterialSymbol {
        name: "monorail",
        codepoint: '\u{f473}',
    },
    MaterialSymbol {
        name: "mood",
        codepoint: '\u{ea22}',
    },
    MaterialSymbol {
        name: "mood_bad",
        codepoint: '\u{e7f3}',
    },
    MaterialSymbol {
        name: "mood_heart",
        codepoint: '\u{fffb4}',
    },
    MaterialSymbol {
        name: "moon_stars",
        codepoint: '\u{f34f}',
    },
    MaterialSymbol {
        name: "mop",
        codepoint: '\u{e28d}',
    },
    MaterialSymbol {
        name: "moped",
        codepoint: '\u{eb28}',
    },
    MaterialSymbol {
        name: "moped_package",
        codepoint: '\u{f28b}',
    },
    MaterialSymbol {
        name: "more",
        codepoint: '\u{e619}',
    },
    MaterialSymbol {
        name: "more_down",
        codepoint: '\u{f196}',
    },
    MaterialSymbol {
        name: "more_horiz",
        codepoint: '\u{e5d3}',
    },
    MaterialSymbol {
        name: "more_time",
        codepoint: '\u{ea5d}',
    },
    MaterialSymbol {
        name: "more_up",
        codepoint: '\u{f197}',
    },
    MaterialSymbol {
        name: "more_vert",
        codepoint: '\u{e5d4}',
    },
    MaterialSymbol {
        name: "mosque",
        codepoint: '\u{eab2}',
    },
    MaterialSymbol {
        name: "motion_blur",
        codepoint: '\u{f0d0}',
    },
    MaterialSymbol {
        name: "motion_mode",
        codepoint: '\u{f842}',
    },
    MaterialSymbol {
        name: "motion_photos_auto",
        codepoint: '\u{f03a}',
    },
    MaterialSymbol {
        name: "motion_photos_off",
        codepoint: '\u{e9c0}',
    },
    MaterialSymbol {
        name: "motion_photos_on",
        codepoint: '\u{e9c1}',
    },
    MaterialSymbol {
        name: "motion_photos_pause",
        codepoint: '\u{f227}',
    },
    MaterialSymbol {
        name: "motion_photos_paused",
        codepoint: '\u{f227}',
    },
    MaterialSymbol {
        name: "motion_play",
        codepoint: '\u{f40b}',
    },
    MaterialSymbol {
        name: "motion_sensor_active",
        codepoint: '\u{e792}',
    },
    MaterialSymbol {
        name: "motion_sensor_alert",
        codepoint: '\u{e784}',
    },
    MaterialSymbol {
        name: "motion_sensor_idle",
        codepoint: '\u{e783}',
    },
    MaterialSymbol {
        name: "motion_sensor_urgent",
        codepoint: '\u{e78e}',
    },
    MaterialSymbol {
        name: "motorcycle",
        codepoint: '\u{e91b}',
    },
    MaterialSymbol {
        name: "mountain_flag",
        codepoint: '\u{f5e2}',
    },
    MaterialSymbol {
        name: "mountain_steam",
        codepoint: '\u{f282}',
    },
    MaterialSymbol {
        name: "mouse",
        codepoint: '\u{e323}',
    },
    MaterialSymbol {
        name: "mouse_lock",
        codepoint: '\u{f490}',
    },
    MaterialSymbol {
        name: "mouse_lock_off",
        codepoint: '\u{f48f}',
    },
    MaterialSymbol {
        name: "move",
        codepoint: '\u{e740}',
    },
    MaterialSymbol {
        name: "move_down",
        codepoint: '\u{eb61}',
    },
    MaterialSymbol {
        name: "move_group",
        codepoint: '\u{f715}',
    },
    MaterialSymbol {
        name: "move_item",
        codepoint: '\u{f1ff}',
    },
    MaterialSymbol {
        name: "move_location",
        codepoint: '\u{e741}',
    },
    MaterialSymbol {
        name: "move_selection_down",
        codepoint: '\u{f714}',
    },
    MaterialSymbol {
        name: "move_selection_left",
        codepoint: '\u{f713}',
    },
    MaterialSymbol {
        name: "move_selection_right",
        codepoint: '\u{f712}',
    },
    MaterialSymbol {
        name: "move_selection_up",
        codepoint: '\u{f711}',
    },
    MaterialSymbol {
        name: "move_to_inbox",
        codepoint: '\u{e168}',
    },
    MaterialSymbol {
        name: "move_up",
        codepoint: '\u{eb64}',
    },
    MaterialSymbol {
        name: "moved_location",
        codepoint: '\u{e594}',
    },
    MaterialSymbol {
        name: "movie",
        codepoint: '\u{e404}',
    },
    MaterialSymbol {
        name: "movie_creation",
        codepoint: '\u{e404}',
    },
    MaterialSymbol {
        name: "movie_edit",
        codepoint: '\u{f840}',
    },
    MaterialSymbol {
        name: "movie_edit_off",
        codepoint: '\u{fff7d}',
    },
    MaterialSymbol {
        name: "movie_filter",
        codepoint: '\u{e43a}',
    },
    MaterialSymbol {
        name: "movie_info",
        codepoint: '\u{e02d}',
    },
    MaterialSymbol {
        name: "movie_off",
        codepoint: '\u{f499}',
    },
    MaterialSymbol {
        name: "movie_speaker",
        codepoint: '\u{f2a3}',
    },
    MaterialSymbol {
        name: "moving",
        codepoint: '\u{e501}',
    },
    MaterialSymbol {
        name: "moving_beds",
        codepoint: '\u{e73d}',
    },
    MaterialSymbol {
        name: "moving_ministry",
        codepoint: '\u{e73e}',
    },
    MaterialSymbol {
        name: "mp",
        codepoint: '\u{e9c3}',
    },
    MaterialSymbol {
        name: "multicooker",
        codepoint: '\u{e293}',
    },
    MaterialSymbol {
        name: "multiline_chart",
        codepoint: '\u{e6df}',
    },
    MaterialSymbol {
        name: "multimodal_hand_eye",
        codepoint: '\u{f41b}',
    },
    MaterialSymbol {
        name: "multiple_airports",
        codepoint: '\u{efab}',
    },
    MaterialSymbol {
        name: "multiple_stop",
        codepoint: '\u{f1b9}',
    },
    MaterialSymbol {
        name: "museum",
        codepoint: '\u{ea36}',
    },
    MaterialSymbol {
        name: "music_cast",
        codepoint: '\u{eb1a}',
    },
    MaterialSymbol {
        name: "music_history",
        codepoint: '\u{f2c1}',
    },
    MaterialSymbol {
        name: "music_note",
        codepoint: '\u{e405}',
    },
    MaterialSymbol {
        name: "music_note_2",
        codepoint: '\u{fffd8}',
    },
    MaterialSymbol {
        name: "music_note_add",
        codepoint: '\u{f391}',
    },
    MaterialSymbol {
        name: "music_off",
        codepoint: '\u{e440}',
    },
    MaterialSymbol {
        name: "music_video",
        codepoint: '\u{e063}',
    },
    MaterialSymbol {
        name: "my_location",
        codepoint: '\u{e55c}',
    },
    MaterialSymbol {
        name: "mystery",
        codepoint: '\u{f5e1}',
    },
    MaterialSymbol {
        name: "nat",
        codepoint: '\u{ef5c}',
    },
    MaterialSymbol {
        name: "nature",
        codepoint: '\u{e406}',
    },
    MaterialSymbol {
        name: "nature_people",
        codepoint: '\u{e407}',
    },
    MaterialSymbol {
        name: "navigate_before",
        codepoint: '\u{e5cb}',
    },
    MaterialSymbol {
        name: "navigate_next",
        codepoint: '\u{e5cc}',
    },
    MaterialSymbol {
        name: "navigation",
        codepoint: '\u{e55d}',
    },
    MaterialSymbol {
        name: "near_me",
        codepoint: '\u{e569}',
    },
    MaterialSymbol {
        name: "near_me_disabled",
        codepoint: '\u{f1ef}',
    },
    MaterialSymbol {
        name: "nearby",
        codepoint: '\u{e6b7}',
    },
    MaterialSymbol {
        name: "nearby_error",
        codepoint: '\u{f03b}',
    },
    MaterialSymbol {
        name: "nearby_off",
        codepoint: '\u{f03c}',
    },
    MaterialSymbol {
        name: "nephrology",
        codepoint: '\u{e10d}',
    },
    MaterialSymbol {
        name: "nest_audio",
        codepoint: '\u{ebbf}',
    },
    MaterialSymbol {
        name: "nest_cam_floodlight",
        codepoint: '\u{f8b7}',
    },
    MaterialSymbol {
        name: "nest_cam_indoor",
        codepoint: '\u{f11e}',
    },
    MaterialSymbol {
        name: "nest_cam_iq",
        codepoint: '\u{f11f}',
    },
    MaterialSymbol {
        name: "nest_cam_iq_outdoor",
        codepoint: '\u{f120}',
    },
    MaterialSymbol {
        name: "nest_cam_magnet_mount",
        codepoint: '\u{f8b8}',
    },
    MaterialSymbol {
        name: "nest_cam_outdoor",
        codepoint: '\u{f121}',
    },
    MaterialSymbol {
        name: "nest_cam_stand",
        codepoint: '\u{f8b9}',
    },
    MaterialSymbol {
        name: "nest_cam_wall_mount",
        codepoint: '\u{f8ba}',
    },
    MaterialSymbol {
        name: "nest_cam_wired_stand",
        codepoint: '\u{ec16}',
    },
    MaterialSymbol {
        name: "nest_clock_farsight_analog",
        codepoint: '\u{f8bb}',
    },
    MaterialSymbol {
        name: "nest_clock_farsight_digital",
        codepoint: '\u{f8bc}',
    },
    MaterialSymbol {
        name: "nest_connect",
        codepoint: '\u{f122}',
    },
    MaterialSymbol {
        name: "nest_detect",
        codepoint: '\u{f123}',
    },
    MaterialSymbol {
        name: "nest_display",
        codepoint: '\u{f124}',
    },
    MaterialSymbol {
        name: "nest_display_max",
        codepoint: '\u{f125}',
    },
    MaterialSymbol {
        name: "nest_doorbell_visitor",
        codepoint: '\u{f8bd}',
    },
    MaterialSymbol {
        name: "nest_eco_leaf",
        codepoint: '\u{f8be}',
    },
    MaterialSymbol {
        name: "nest_farsight_cool",
        codepoint: '\u{f27d}',
    },
    MaterialSymbol {
        name: "nest_farsight_dual",
        codepoint: '\u{f27c}',
    },
    MaterialSymbol {
        name: "nest_farsight_eco",
        codepoint: '\u{f27b}',
    },
    MaterialSymbol {
        name: "nest_farsight_heat",
        codepoint: '\u{f27a}',
    },
    MaterialSymbol {
        name: "nest_farsight_seasonal",
        codepoint: '\u{f279}',
    },
    MaterialSymbol {
        name: "nest_farsight_weather",
        codepoint: '\u{f8bf}',
    },
    MaterialSymbol {
        name: "nest_found_savings",
        codepoint: '\u{f8c0}',
    },
    MaterialSymbol {
        name: "nest_gale_wifi",
        codepoint: '\u{f579}',
    },
    MaterialSymbol {
        name: "nest_heat_link_e",
        codepoint: '\u{f126}',
    },
    MaterialSymbol {
        name: "nest_heat_link_gen_3",
        codepoint: '\u{f127}',
    },
    MaterialSymbol {
        name: "nest_hello_doorbell",
        codepoint: '\u{e82c}',
    },
    MaterialSymbol {
        name: "nest_locator_tag",
        codepoint: '\u{f8c1}',
    },
    MaterialSymbol {
        name: "nest_mini",
        codepoint: '\u{e789}',
    },
    MaterialSymbol {
        name: "nest_multi_room",
        codepoint: '\u{f8c2}',
    },
    MaterialSymbol {
        name: "nest_protect",
        codepoint: '\u{e68e}',
    },
    MaterialSymbol {
        name: "nest_remote",
        codepoint: '\u{f5db}',
    },
    MaterialSymbol {
        name: "nest_remote_comfort_sensor",
        codepoint: '\u{f12a}',
    },
    MaterialSymbol {
        name: "nest_secure_alarm",
        codepoint: '\u{f12b}',
    },
    MaterialSymbol {
        name: "nest_sunblock",
        codepoint: '\u{f8c3}',
    },
    MaterialSymbol {
        name: "nest_tag",
        codepoint: '\u{f8c1}',
    },
    MaterialSymbol {
        name: "nest_thermostat",
        codepoint: '\u{e68f}',
    },
    MaterialSymbol {
        name: "nest_thermostat_e_eu",
        codepoint: '\u{f12d}',
    },
    MaterialSymbol {
        name: "nest_thermostat_gen_3",
        codepoint: '\u{f12e}',
    },
    MaterialSymbol {
        name: "nest_thermostat_sensor",
        codepoint: '\u{f12f}',
    },
    MaterialSymbol {
        name: "nest_thermostat_sensor_eu",
        codepoint: '\u{f130}',
    },
    MaterialSymbol {
        name: "nest_thermostat_zirconium_eu",
        codepoint: '\u{f131}',
    },
    MaterialSymbol {
        name: "nest_true_radiant",
        codepoint: '\u{f8c4}',
    },
    MaterialSymbol {
        name: "nest_wake_on_approach",
        codepoint: '\u{f8c5}',
    },
    MaterialSymbol {
        name: "nest_wake_on_press",
        codepoint: '\u{f8c6}',
    },
    MaterialSymbol {
        name: "nest_wifi_gale",
        codepoint: '\u{f132}',
    },
    MaterialSymbol {
        name: "nest_wifi_mistral",
        codepoint: '\u{f133}',
    },
    MaterialSymbol {
        name: "nest_wifi_point",
        codepoint: '\u{f134}',
    },
    MaterialSymbol {
        name: "nest_wifi_point_vento",
        codepoint: '\u{f134}',
    },
    MaterialSymbol {
        name: "nest_wifi_pro",
        codepoint: '\u{f56b}',
    },
    MaterialSymbol {
        name: "nest_wifi_pro_2",
        codepoint: '\u{f56a}',
    },
    MaterialSymbol {
        name: "nest_wifi_router",
        codepoint: '\u{f133}',
    },
    MaterialSymbol {
        name: "network_cell",
        codepoint: '\u{e1b9}',
    },
    MaterialSymbol {
        name: "network_check",
        codepoint: '\u{e640}',
    },
    MaterialSymbol {
        name: "network_intel_node",
        codepoint: '\u{f371}',
    },
    MaterialSymbol {
        name: "network_intelligence",
        codepoint: '\u{efac}',
    },
    MaterialSymbol {
        name: "network_intelligence_history",
        codepoint: '\u{f5f6}',
    },
    MaterialSymbol {
        name: "network_intelligence_update",
        codepoint: '\u{f5f5}',
    },
    MaterialSymbol {
        name: "network_locked",
        codepoint: '\u{e61a}',
    },
    MaterialSymbol {
        name: "network_manage",
        codepoint: '\u{f7ab}',
    },
    MaterialSymbol {
        name: "network_node",
        codepoint: '\u{f56e}',
    },
    MaterialSymbol {
        name: "network_ping",
        codepoint: '\u{ebca}',
    },
    MaterialSymbol {
        name: "network_wifi",
        codepoint: '\u{e1ba}',
    },
    MaterialSymbol {
        name: "network_wifi_1_bar",
        codepoint: '\u{ebe4}',
    },
    MaterialSymbol {
        name: "network_wifi_1_bar_locked",
        codepoint: '\u{f58f}',
    },
    MaterialSymbol {
        name: "network_wifi_2_bar",
        codepoint: '\u{ebd6}',
    },
    MaterialSymbol {
        name: "network_wifi_2_bar_locked",
        codepoint: '\u{f58e}',
    },
    MaterialSymbol {
        name: "network_wifi_3_bar",
        codepoint: '\u{ebe1}',
    },
    MaterialSymbol {
        name: "network_wifi_3_bar_locked",
        codepoint: '\u{f58d}',
    },
    MaterialSymbol {
        name: "network_wifi_locked",
        codepoint: '\u{f532}',
    },
    MaterialSymbol {
        name: "neurology",
        codepoint: '\u{e10e}',
    },
    MaterialSymbol {
        name: "new_label",
        codepoint: '\u{e609}',
    },
    MaterialSymbol {
        name: "new_releases",
        codepoint: '\u{ef76}',
    },
    MaterialSymbol {
        name: "new_window",
        codepoint: '\u{f710}',
    },
    MaterialSymbol {
        name: "news",
        codepoint: '\u{e032}',
    },
    MaterialSymbol {
        name: "newsmode",
        codepoint: '\u{efad}',
    },
    MaterialSymbol {
        name: "newspaper",
        codepoint: '\u{eb81}',
    },
    MaterialSymbol {
        name: "newsstand",
        codepoint: '\u{e9c4}',
    },
    MaterialSymbol {
        name: "next_plan",
        codepoint: '\u{ef5d}',
    },
    MaterialSymbol {
        name: "next_week",
        codepoint: '\u{e16a}',
    },
    MaterialSymbol {
        name: "nfc",
        codepoint: '\u{e1bb}',
    },
    MaterialSymbol {
        name: "nfc_off",
        codepoint: '\u{f369}',
    },
    MaterialSymbol {
        name: "night_shelter",
        codepoint: '\u{f1f1}',
    },
    MaterialSymbol {
        name: "night_sight_auto",
        codepoint: '\u{f1d7}',
    },
    MaterialSymbol {
        name: "night_sight_auto_off",
        codepoint: '\u{f1f9}',
    },
    MaterialSymbol {
        name: "night_sight_max",
        codepoint: '\u{f6c3}',
    },
    MaterialSymbol {
        name: "nightlife",
        codepoint: '\u{ea62}',
    },
    MaterialSymbol {
        name: "nightlight",
        codepoint: '\u{f03d}',
    },
    MaterialSymbol {
        name: "nightlight_round",
        codepoint: '\u{f03d}',
    },
    MaterialSymbol {
        name: "nights_stay",
        codepoint: '\u{f174}',
    },
    MaterialSymbol {
        name: "no_accounts",
        codepoint: '\u{f03e}',
    },
    MaterialSymbol {
        name: "no_adult_content",
        codepoint: '\u{f8fe}',
    },
    MaterialSymbol {
        name: "no_backpack",
        codepoint: '\u{f237}',
    },
    MaterialSymbol {
        name: "no_crash",
        codepoint: '\u{ebf0}',
    },
    MaterialSymbol {
        name: "no_drinks",
        codepoint: '\u{f1a5}',
    },
    MaterialSymbol {
        name: "no_encryption",
        codepoint: '\u{f03f}',
    },
    MaterialSymbol {
        name: "no_encryption_gmailerrorred",
        codepoint: '\u{f03f}',
    },
    MaterialSymbol {
        name: "no_flash",
        codepoint: '\u{f1a6}',
    },
    MaterialSymbol {
        name: "no_food",
        codepoint: '\u{f1a7}',
    },
    MaterialSymbol {
        name: "no_luggage",
        codepoint: '\u{f23b}',
    },
    MaterialSymbol {
        name: "no_meals",
        codepoint: '\u{f1d6}',
    },
    MaterialSymbol {
        name: "no_meeting_room",
        codepoint: '\u{eb4e}',
    },
    MaterialSymbol {
        name: "no_photography",
        codepoint: '\u{f1a8}',
    },
    MaterialSymbol {
        name: "no_sim",
        codepoint: '\u{e1ce}',
    },
    MaterialSymbol {
        name: "no_sound",
        codepoint: '\u{e710}',
    },
    MaterialSymbol {
        name: "no_stroller",
        codepoint: '\u{f1af}',
    },
    MaterialSymbol {
        name: "no_transfer",
        codepoint: '\u{f1d5}',
    },
    MaterialSymbol {
        name: "noise_aware",
        codepoint: '\u{ebec}',
    },
    MaterialSymbol {
        name: "noise_control_off",
        codepoint: '\u{ebf3}',
    },
    MaterialSymbol {
        name: "noise_control_on",
        codepoint: '\u{f8a8}',
    },
    MaterialSymbol {
        name: "nordic_walking",
        codepoint: '\u{e50e}',
    },
    MaterialSymbol {
        name: "north",
        codepoint: '\u{f1e0}',
    },
    MaterialSymbol {
        name: "north_east",
        codepoint: '\u{f1e1}',
    },
    MaterialSymbol {
        name: "north_west",
        codepoint: '\u{f1e2}',
    },
    MaterialSymbol {
        name: "not_accessible",
        codepoint: '\u{f0fe}',
    },
    MaterialSymbol {
        name: "not_accessible_forward",
        codepoint: '\u{f54a}',
    },
    MaterialSymbol {
        name: "not_interested",
        codepoint: '\u{f08c}',
    },
    MaterialSymbol {
        name: "not_listed_location",
        codepoint: '\u{e575}',
    },
    MaterialSymbol {
        name: "not_started",
        codepoint: '\u{f0d1}',
    },
    MaterialSymbol {
        name: "note",
        codepoint: '\u{e66d}',
    },
    MaterialSymbol {
        name: "note_add",
        codepoint: '\u{e89c}',
    },
    MaterialSymbol {
        name: "note_alt",
        codepoint: '\u{f040}',
    },
    MaterialSymbol {
        name: "note_stack",
        codepoint: '\u{f562}',
    },
    MaterialSymbol {
        name: "note_stack_add",
        codepoint: '\u{f563}',
    },
    MaterialSymbol {
        name: "notes",
        codepoint: '\u{e26c}',
    },
    MaterialSymbol {
        name: "notification_add",
        codepoint: '\u{e399}',
    },
    MaterialSymbol {
        name: "notification_audio",
        codepoint: '\u{eec1}',
    },
    MaterialSymbol {
        name: "notification_audio_off",
        codepoint: '\u{eec0}',
    },
    MaterialSymbol {
        name: "notification_important",
        codepoint: '\u{e004}',
    },
    MaterialSymbol {
        name: "notification_multiple",
        codepoint: '\u{e6c2}',
    },
    MaterialSymbol {
        name: "notification_settings",
        codepoint: '\u{f367}',
    },
    MaterialSymbol {
        name: "notification_sound",
        codepoint: '\u{f353}',
    },
    MaterialSymbol {
        name: "notifications",
        codepoint: '\u{e7f5}',
    },
    MaterialSymbol {
        name: "notifications_active",
        codepoint: '\u{e7f7}',
    },
    MaterialSymbol {
        name: "notifications_none",
        codepoint: '\u{e7f5}',
    },
    MaterialSymbol {
        name: "notifications_off",
        codepoint: '\u{e7f6}',
    },
    MaterialSymbol {
        name: "notifications_paused",
        codepoint: '\u{e7f8}',
    },
    MaterialSymbol {
        name: "notifications_unread",
        codepoint: '\u{f4fe}',
    },
    MaterialSymbol {
        name: "numbers",
        codepoint: '\u{eac7}',
    },
    MaterialSymbol {
        name: "nutrition",
        codepoint: '\u{e110}',
    },
    MaterialSymbol {
        name: "ods",
        codepoint: '\u{e6e8}',
    },
    MaterialSymbol {
        name: "odt",
        codepoint: '\u{e6e9}',
    },
    MaterialSymbol {
        name: "offline_bolt",
        codepoint: '\u{e932}',
    },
    MaterialSymbol {
        name: "offline_pin",
        codepoint: '\u{e90a}',
    },
    MaterialSymbol {
        name: "offline_pin_off",
        codepoint: '\u{f4d0}',
    },
    MaterialSymbol {
        name: "offline_share",
        codepoint: '\u{f2de}',
    },
    MaterialSymbol {
        name: "oil_barrel",
        codepoint: '\u{ec15}',
    },
    MaterialSymbol {
        name: "okonomiyaki",
        codepoint: '\u{f281}',
    },
    MaterialSymbol {
        name: "on_device_training",
        codepoint: '\u{ebfd}',
    },
    MaterialSymbol {
        name: "on_hub_device",
        codepoint: '\u{e6c3}',
    },
    MaterialSymbol {
        name: "oncology",
        codepoint: '\u{e114}',
    },
    MaterialSymbol {
        name: "ondemand_video",
        codepoint: '\u{e63a}',
    },
    MaterialSymbol {
        name: "online_prediction",
        codepoint: '\u{f0eb}',
    },
    MaterialSymbol {
        name: "onsen",
        codepoint: '\u{f6f8}',
    },
    MaterialSymbol {
        name: "opacity",
        codepoint: '\u{e91c}',
    },
    MaterialSymbol {
        name: "open_in_browser",
        codepoint: '\u{e89d}',
    },
    MaterialSymbol {
        name: "open_in_full",
        codepoint: '\u{f1ce}',
    },
    MaterialSymbol {
        name: "open_in_new",
        codepoint: '\u{e89e}',
    },
    MaterialSymbol {
        name: "open_in_new_down",
        codepoint: '\u{f70f}',
    },
    MaterialSymbol {
        name: "open_in_new_off",
        codepoint: '\u{e4f6}',
    },
    MaterialSymbol {
        name: "open_in_phone",
        codepoint: '\u{f2d2}',
    },
    MaterialSymbol {
        name: "open_jam",
        codepoint: '\u{efae}',
    },
    MaterialSymbol {
        name: "open_run",
        codepoint: '\u{f4b7}',
    },
    MaterialSymbol {
        name: "open_with",
        codepoint: '\u{e89f}',
    },
    MaterialSymbol {
        name: "ophthalmology",
        codepoint: '\u{e115}',
    },
    MaterialSymbol {
        name: "oral_disease",
        codepoint: '\u{e116}',
    },
    MaterialSymbol {
        name: "orbit",
        codepoint: '\u{f426}',
    },
    MaterialSymbol {
        name: "order_approve",
        codepoint: '\u{f812}',
    },
    MaterialSymbol {
        name: "order_play",
        codepoint: '\u{f811}',
    },
    MaterialSymbol {
        name: "orders",
        codepoint: '\u{eb14}',
    },
    MaterialSymbol {
        name: "orthopedics",
        codepoint: '\u{f897}',
    },
    MaterialSymbol {
        name: "other_admission",
        codepoint: '\u{e47b}',
    },
    MaterialSymbol {
        name: "other_houses",
        codepoint: '\u{e58c}',
    },
    MaterialSymbol {
        name: "outbound",
        codepoint: '\u{e1ca}',
    },
    MaterialSymbol {
        name: "outbox",
        codepoint: '\u{ef5f}',
    },
    MaterialSymbol {
        name: "outbox_alt",
        codepoint: '\u{eb17}',
    },
    MaterialSymbol {
        name: "outdoor_garden",
        codepoint: '\u{e205}',
    },
    MaterialSymbol {
        name: "outdoor_grill",
        codepoint: '\u{ea47}',
    },
    MaterialSymbol {
        name: "outgoing_mail",
        codepoint: '\u{f0d2}',
    },
    MaterialSymbol {
        name: "outlet",
        codepoint: '\u{f1d4}',
    },
    MaterialSymbol {
        name: "outlined_flag",
        codepoint: '\u{f0c6}',
    },
    MaterialSymbol {
        name: "outpatient",
        codepoint: '\u{e118}',
    },
    MaterialSymbol {
        name: "outpatient_med",
        codepoint: '\u{e119}',
    },
    MaterialSymbol {
        name: "output",
        codepoint: '\u{ebbe}',
    },
    MaterialSymbol {
        name: "output_circle",
        codepoint: '\u{f70e}',
    },
    MaterialSymbol {
        name: "oven",
        codepoint: '\u{e9c7}',
    },
    MaterialSymbol {
        name: "oven_gen",
        codepoint: '\u{e843}',
    },
    MaterialSymbol {
        name: "overview",
        codepoint: '\u{e4a7}',
    },
    MaterialSymbol {
        name: "overview_key",
        codepoint: '\u{f7d4}',
    },
    MaterialSymbol {
        name: "owl",
        codepoint: '\u{f3b4}',
    },
    MaterialSymbol {
        name: "oxygen_saturation",
        codepoint: '\u{e4de}',
    },
    MaterialSymbol {
        name: "p2p",
        codepoint: '\u{f52a}',
    },
    MaterialSymbol {
        name: "pace",
        codepoint: '\u{f6b8}',
    },
    MaterialSymbol {
        name: "pacemaker",
        codepoint: '\u{e656}',
    },
    MaterialSymbol {
        name: "package",
        codepoint: '\u{e48f}',
    },
    MaterialSymbol {
        name: "package_2",
        codepoint: '\u{f569}',
    },
    MaterialSymbol {
        name: "padding",
        codepoint: '\u{e9c8}',
    },
    MaterialSymbol {
        name: "padel",
        codepoint: '\u{f2a7}',
    },
    MaterialSymbol {
        name: "page_control",
        codepoint: '\u{e731}',
    },
    MaterialSymbol {
        name: "page_footer",
        codepoint: '\u{f383}',
    },
    MaterialSymbol {
        name: "page_header",
        codepoint: '\u{f384}',
    },
    MaterialSymbol {
        name: "page_info",
        codepoint: '\u{f614}',
    },
    MaterialSymbol {
        name: "page_menu_ios",
        codepoint: '\u{eefb}',
    },
    MaterialSymbol {
        name: "pageless",
        codepoint: '\u{f509}',
    },
    MaterialSymbol {
        name: "pages",
        codepoint: '\u{e7f9}',
    },
    MaterialSymbol {
        name: "pageview",
        codepoint: '\u{e8a0}',
    },
    MaterialSymbol {
        name: "paid",
        codepoint: '\u{f041}',
    },
    MaterialSymbol {
        name: "palette",
        codepoint: '\u{e40a}',
    },
    MaterialSymbol {
        name: "pallet",
        codepoint: '\u{f86a}',
    },
    MaterialSymbol {
        name: "pan_tool",
        codepoint: '\u{e925}',
    },
    MaterialSymbol {
        name: "pan_tool_alt",
        codepoint: '\u{ebb9}',
    },
    MaterialSymbol {
        name: "pan_zoom",
        codepoint: '\u{f655}',
    },
    MaterialSymbol {
        name: "panorama",
        codepoint: '\u{e691}',
    },
    MaterialSymbol {
        name: "panorama_fish_eye",
        codepoint: '\u{e40c}',
    },
    MaterialSymbol {
        name: "panorama_horizontal",
        codepoint: '\u{e40d}',
    },
    MaterialSymbol {
        name: "panorama_photosphere",
        codepoint: '\u{e9c9}',
    },
    MaterialSymbol {
        name: "panorama_vertical",
        codepoint: '\u{e40e}',
    },
    MaterialSymbol {
        name: "panorama_wide_angle",
        codepoint: '\u{e40f}',
    },
    MaterialSymbol {
        name: "paragliding",
        codepoint: '\u{e50f}',
    },
    MaterialSymbol {
        name: "parent_child_dining",
        codepoint: '\u{f22d}',
    },
    MaterialSymbol {
        name: "park",
        codepoint: '\u{ea63}',
    },
    MaterialSymbol {
        name: "parking_meter",
        codepoint: '\u{f28a}',
    },
    MaterialSymbol {
        name: "parking_sign",
        codepoint: '\u{f289}',
    },
    MaterialSymbol {
        name: "parking_valet",
        codepoint: '\u{f288}',
    },
    MaterialSymbol {
        name: "partly_cloudy_day",
        codepoint: '\u{f172}',
    },
    MaterialSymbol {
        name: "partly_cloudy_night",
        codepoint: '\u{f174}',
    },
    MaterialSymbol {
        name: "partner_exchange",
        codepoint: '\u{f7f9}',
    },
    MaterialSymbol {
        name: "partner_heart",
        codepoint: '\u{ef2e}',
    },
    MaterialSymbol {
        name: "partner_reports",
        codepoint: '\u{efaf}',
    },
    MaterialSymbol {
        name: "party_mode",
        codepoint: '\u{e7fa}',
    },
    MaterialSymbol {
        name: "passkey",
        codepoint: '\u{f87f}',
    },
    MaterialSymbol {
        name: "passport",
        codepoint: '\u{eec4}',
    },
    MaterialSymbol {
        name: "password",
        codepoint: '\u{f042}',
    },
    MaterialSymbol {
        name: "password_2",
        codepoint: '\u{f4a9}',
    },
    MaterialSymbol {
        name: "password_2_off",
        codepoint: '\u{f4a8}',
    },
    MaterialSymbol {
        name: "patient_list",
        codepoint: '\u{e653}',
    },
    MaterialSymbol {
        name: "pattern",
        codepoint: '\u{f043}',
    },
    MaterialSymbol {
        name: "pause",
        codepoint: '\u{e034}',
    },
    MaterialSymbol {
        name: "pause_circle",
        codepoint: '\u{e1a2}',
    },
    MaterialSymbol {
        name: "pause_circle_filled",
        codepoint: '\u{e1a2}',
    },
    MaterialSymbol {
        name: "pause_circle_outline",
        codepoint: '\u{e1a2}',
    },
    MaterialSymbol {
        name: "pause_presentation",
        codepoint: '\u{e0ea}',
    },
    MaterialSymbol {
        name: "payment",
        codepoint: '\u{e8a1}',
    },
    MaterialSymbol {
        name: "payment_arrow_down",
        codepoint: '\u{f2c0}',
    },
    MaterialSymbol {
        name: "payment_card",
        codepoint: '\u{f2a1}',
    },
    MaterialSymbol {
        name: "payments",
        codepoint: '\u{ef63}',
    },
    MaterialSymbol {
        name: "pedal_bike",
        codepoint: '\u{eb29}',
    },
    MaterialSymbol {
        name: "pediatrics",
        codepoint: '\u{e11d}',
    },
    MaterialSymbol {
        name: "pen_size_1",
        codepoint: '\u{f755}',
    },
    MaterialSymbol {
        name: "pen_size_2",
        codepoint: '\u{f754}',
    },
    MaterialSymbol {
        name: "pen_size_3",
        codepoint: '\u{f753}',
    },
    MaterialSymbol {
        name: "pen_size_4",
        codepoint: '\u{f752}',
    },
    MaterialSymbol {
        name: "pen_size_5",
        codepoint: '\u{f751}',
    },
    MaterialSymbol {
        name: "pending",
        codepoint: '\u{ef64}',
    },
    MaterialSymbol {
        name: "pending_actions",
        codepoint: '\u{f1bb}',
    },
    MaterialSymbol {
        name: "pentagon",
        codepoint: '\u{eb50}',
    },
    MaterialSymbol {
        name: "people",
        codepoint: '\u{ea21}',
    },
    MaterialSymbol {
        name: "people_alt",
        codepoint: '\u{ea21}',
    },
    MaterialSymbol {
        name: "people_outline",
        codepoint: '\u{ea21}',
    },
    MaterialSymbol {
        name: "people_size_decrease",
        codepoint: '\u{ffeb1}',
    },
    MaterialSymbol {
        name: "people_size_increase",
        codepoint: '\u{ffeb0}',
    },
    MaterialSymbol {
        name: "percent",
        codepoint: '\u{eb58}',
    },
    MaterialSymbol {
        name: "percent_discount",
        codepoint: '\u{f244}',
    },
    MaterialSymbol {
        name: "performance_max",
        codepoint: '\u{e51a}',
    },
    MaterialSymbol {
        name: "pergola",
        codepoint: '\u{e203}',
    },
    MaterialSymbol {
        name: "perm_camera_mic",
        codepoint: '\u{e8a2}',
    },
    MaterialSymbol {
        name: "perm_contact_calendar",
        codepoint: '\u{e8a3}',
    },
    MaterialSymbol {
        name: "perm_data_setting",
        codepoint: '\u{e8a4}',
    },
    MaterialSymbol {
        name: "perm_device_information",
        codepoint: '\u{f2dc}',
    },
    MaterialSymbol {
        name: "perm_identity",
        codepoint: '\u{f0d3}',
    },
    MaterialSymbol {
        name: "perm_media",
        codepoint: '\u{e8a7}',
    },
    MaterialSymbol {
        name: "perm_phone_msg",
        codepoint: '\u{e8a8}',
    },
    MaterialSymbol {
        name: "perm_scan_wifi",
        codepoint: '\u{e8a9}',
    },
    MaterialSymbol {
        name: "person",
        codepoint: '\u{f0d3}',
    },
    MaterialSymbol {
        name: "person_2",
        codepoint: '\u{f8e4}',
    },
    MaterialSymbol {
        name: "person_3",
        codepoint: '\u{f8e5}',
    },
    MaterialSymbol {
        name: "person_4",
        codepoint: '\u{f8e6}',
    },
    MaterialSymbol {
        name: "person_add",
        codepoint: '\u{ea4d}',
    },
    MaterialSymbol {
        name: "person_add_alt",
        codepoint: '\u{ea4d}',
    },
    MaterialSymbol {
        name: "person_add_disabled",
        codepoint: '\u{e9cb}',
    },
    MaterialSymbol {
        name: "person_alert",
        codepoint: '\u{f567}',
    },
    MaterialSymbol {
        name: "person_apron",
        codepoint: '\u{f5a3}',
    },
    MaterialSymbol {
        name: "person_book",
        codepoint: '\u{f5e8}',
    },
    MaterialSymbol {
        name: "person_cancel",
        codepoint: '\u{f566}',
    },
    MaterialSymbol {
        name: "person_celebrate",
        codepoint: '\u{f7fe}',
    },
    MaterialSymbol {
        name: "person_check",
        codepoint: '\u{f565}',
    },
    MaterialSymbol {
        name: "person_edit",
        codepoint: '\u{f4fa}',
    },
    MaterialSymbol {
        name: "person_filled",
        codepoint: '\u{f0d3}',
    },
    MaterialSymbol {
        name: "person_heart",
        codepoint: '\u{f290}',
    },
    MaterialSymbol {
        name: "person_off",
        codepoint: '\u{e510}',
    },
    MaterialSymbol {
        name: "person_outline",
        codepoint: '\u{f0d3}',
    },
    MaterialSymbol {
        name: "person_pin",
        codepoint: '\u{e55a}',
    },
    MaterialSymbol {
        name: "person_pin_circle",
        codepoint: '\u{e56a}',
    },
    MaterialSymbol {
        name: "person_play",
        codepoint: '\u{f7fd}',
    },
    MaterialSymbol {
        name: "person_raised_hand",
        codepoint: '\u{f59a}',
    },
    MaterialSymbol {
        name: "person_remove",
        codepoint: '\u{ef66}',
    },
    MaterialSymbol {
        name: "person_search",
        codepoint: '\u{f106}',
    },
    MaterialSymbol {
        name: "person_shield",
        codepoint: '\u{e384}',
    },
    MaterialSymbol {
        name: "person_text",
        codepoint: '\u{eebd}',
    },
    MaterialSymbol {
        name: "personal_bag",
        codepoint: '\u{eb0e}',
    },
    MaterialSymbol {
        name: "personal_bag_off",
        codepoint: '\u{eb0f}',
    },
    MaterialSymbol {
        name: "personal_bag_question",
        codepoint: '\u{eb10}',
    },
    MaterialSymbol {
        name: "personal_injury",
        codepoint: '\u{e6da}',
    },
    MaterialSymbol {
        name: "personal_places",
        codepoint: '\u{e703}',
    },
    MaterialSymbol {
        name: "personal_video",
        codepoint: '\u{e63b}',
    },
    MaterialSymbol {
        name: "pest_control",
        codepoint: '\u{f0fa}',
    },
    MaterialSymbol {
        name: "pest_control_rodent",
        codepoint: '\u{f0fd}',
    },
    MaterialSymbol {
        name: "pet_supplies",
        codepoint: '\u{efb1}',
    },
    MaterialSymbol {
        name: "pets",
        codepoint: '\u{e91d}',
    },
    MaterialSymbol {
        name: "phishing",
        codepoint: '\u{ead7}',
    },
    MaterialSymbol {
        name: "phone",
        codepoint: '\u{f0d4}',
    },
    MaterialSymbol {
        name: "phone_alt",
        codepoint: '\u{f0d4}',
    },
    MaterialSymbol {
        name: "phone_android",
        codepoint: '\u{f2db}',
    },
    MaterialSymbol {
        name: "phone_bluetooth_speaker",
        codepoint: '\u{e61b}',
    },
    MaterialSymbol {
        name: "phone_callback",
        codepoint: '\u{e649}',
    },
    MaterialSymbol {
        name: "phone_cancel",
        codepoint: '\u{fff9d}',
    },
    MaterialSymbol {
        name: "phone_disabled",
        codepoint: '\u{e9cc}',
    },
    MaterialSymbol {
        name: "phone_enabled",
        codepoint: '\u{e9cd}',
    },
    MaterialSymbol {
        name: "phone_forwarded",
        codepoint: '\u{e61c}',
    },
    MaterialSymbol {
        name: "phone_in_talk",
        codepoint: '\u{e61d}',
    },
    MaterialSymbol {
        name: "phone_iphone",
        codepoint: '\u{f2da}',
    },
    MaterialSymbol {
        name: "phone_locked",
        codepoint: '\u{e61e}',
    },
    MaterialSymbol {
        name: "phone_missed",
        codepoint: '\u{e61f}',
    },
    MaterialSymbol {
        name: "phone_paused",
        codepoint: '\u{e620}',
    },
    MaterialSymbol {
        name: "phonelink",
        codepoint: '\u{e326}',
    },
    MaterialSymbol {
        name: "phonelink_erase",
        codepoint: '\u{f2ea}',
    },
    MaterialSymbol {
        name: "phonelink_lock",
        codepoint: '\u{f2be}',
    },
    MaterialSymbol {
        name: "phonelink_off",
        codepoint: '\u{f7a5}',
    },
    MaterialSymbol {
        name: "phonelink_ring",
        codepoint: '\u{f2e8}',
    },
    MaterialSymbol {
        name: "phonelink_ring_off",
        codepoint: '\u{f7aa}',
    },
    MaterialSymbol {
        name: "phonelink_setup",
        codepoint: '\u{f2d9}',
    },
    MaterialSymbol {
        name: "photo",
        codepoint: '\u{e693}',
    },
    MaterialSymbol {
        name: "photo_album",
        codepoint: '\u{e411}',
    },
    MaterialSymbol {
        name: "photo_auto_merge",
        codepoint: '\u{f530}',
    },
    MaterialSymbol {
        name: "photo_camera",
        codepoint: '\u{e412}',
    },
    MaterialSymbol {
        name: "photo_camera_back",
        codepoint: '\u{ef68}',
    },
    MaterialSymbol {
        name: "photo_camera_front",
        codepoint: '\u{ef69}',
    },
    MaterialSymbol {
        name: "photo_filter",
        codepoint: '\u{e43b}',
    },
    MaterialSymbol {
        name: "photo_frame",
        codepoint: '\u{f0d9}',
    },
    MaterialSymbol {
        name: "photo_library",
        codepoint: '\u{e413}',
    },
    MaterialSymbol {
        name: "photo_prints",
        codepoint: '\u{efb2}',
    },
    MaterialSymbol {
        name: "photo_size_select_actual",
        codepoint: '\u{e693}',
    },
    MaterialSymbol {
        name: "photo_size_select_large",
        codepoint: '\u{e433}',
    },
    MaterialSymbol {
        name: "photo_size_select_small",
        codepoint: '\u{e434}',
    },
    MaterialSymbol {
        name: "php",
        codepoint: '\u{eb8f}',
    },
    MaterialSymbol {
        name: "physical_therapy",
        codepoint: '\u{e11e}',
    },
    MaterialSymbol {
        name: "piano",
        codepoint: '\u{e521}',
    },
    MaterialSymbol {
        name: "piano_off",
        codepoint: '\u{e520}',
    },
    MaterialSymbol {
        name: "pickleball",
        codepoint: '\u{f2a6}',
    },
    MaterialSymbol {
        name: "picture_as_pdf",
        codepoint: '\u{e415}',
    },
    MaterialSymbol {
        name: "picture_in_picture",
        codepoint: '\u{e8aa}',
    },
    MaterialSymbol {
        name: "picture_in_picture_alt",
        codepoint: '\u{e911}',
    },
    MaterialSymbol {
        name: "picture_in_picture_center",
        codepoint: '\u{f550}',
    },
    MaterialSymbol {
        name: "picture_in_picture_large",
        codepoint: '\u{f54f}',
    },
    MaterialSymbol {
        name: "picture_in_picture_medium",
        codepoint: '\u{f54e}',
    },
    MaterialSymbol {
        name: "picture_in_picture_mobile",
        codepoint: '\u{f517}',
    },
    MaterialSymbol {
        name: "picture_in_picture_off",
        codepoint: '\u{f52f}',
    },
    MaterialSymbol {
        name: "picture_in_picture_small",
        codepoint: '\u{f54d}',
    },
    MaterialSymbol {
        name: "pie_chart",
        codepoint: '\u{f0da}',
    },
    MaterialSymbol {
        name: "pie_chart_filled",
        codepoint: '\u{f0da}',
    },
    MaterialSymbol {
        name: "pie_chart_outline",
        codepoint: '\u{f0da}',
    },
    MaterialSymbol {
        name: "pie_chart_outlined",
        codepoint: '\u{f0da}',
    },
    MaterialSymbol {
        name: "pill",
        codepoint: '\u{e11f}',
    },
    MaterialSymbol {
        name: "pill_off",
        codepoint: '\u{f809}',
    },
    MaterialSymbol {
        name: "pin",
        codepoint: '\u{f045}',
    },
    MaterialSymbol {
        name: "pin_drop",
        codepoint: '\u{e55e}',
    },
    MaterialSymbol {
        name: "pin_end",
        codepoint: '\u{e767}',
    },
    MaterialSymbol {
        name: "pin_history",
        codepoint: '\u{fff2e}',
    },
    MaterialSymbol {
        name: "pin_invoke",
        codepoint: '\u{e763}',
    },
    MaterialSymbol {
        name: "pin_road",
        codepoint: '\u{fff2d}',
    },
    MaterialSymbol {
        name: "pin_road_2",
        codepoint: '\u{ffeeb}',
    },
    MaterialSymbol {
        name: "pinboard",
        codepoint: '\u{f3ab}',
    },
    MaterialSymbol {
        name: "pinboard_unread",
        codepoint: '\u{f3ac}',
    },
    MaterialSymbol {
        name: "pinch",
        codepoint: '\u{eb38}',
    },
    MaterialSymbol {
        name: "pinch_zoom_in",
        codepoint: '\u{f1fa}',
    },
    MaterialSymbol {
        name: "pinch_zoom_out",
        codepoint: '\u{f1fb}',
    },
    MaterialSymbol {
        name: "pip",
        codepoint: '\u{f64d}',
    },
    MaterialSymbol {
        name: "pip_exit",
        codepoint: '\u{f70d}',
    },
    MaterialSymbol {
        name: "pivot_table_chart",
        codepoint: '\u{e9ce}',
    },
    MaterialSymbol {
        name: "place",
        codepoint: '\u{f1db}',
    },
    MaterialSymbol {
        name: "place_item",
        codepoint: '\u{f1f0}',
    },
    MaterialSymbol {
        name: "plagiarism",
        codepoint: '\u{ea5a}',
    },
    MaterialSymbol {
        name: "plane_contrails",
        codepoint: '\u{f2ac}',
    },
    MaterialSymbol {
        name: "planet",
        codepoint: '\u{f387}',
    },
    MaterialSymbol {
        name: "planner_banner_ad_pt",
        codepoint: '\u{e692}',
    },
    MaterialSymbol {
        name: "planner_review",
        codepoint: '\u{e694}',
    },
    MaterialSymbol {
        name: "play_arrow",
        codepoint: '\u{e037}',
    },
    MaterialSymbol {
        name: "play_circle",
        codepoint: '\u{e1c4}',
    },
    MaterialSymbol {
        name: "play_disabled",
        codepoint: '\u{ef6a}',
    },
    MaterialSymbol {
        name: "play_for_work",
        codepoint: '\u{e906}',
    },
    MaterialSymbol {
        name: "play_lesson",
        codepoint: '\u{f047}',
    },
    MaterialSymbol {
        name: "play_music",
        codepoint: '\u{e6ee}',
    },
    MaterialSymbol {
        name: "play_pause",
        codepoint: '\u{f137}',
    },
    MaterialSymbol {
        name: "play_shapes",
        codepoint: '\u{f7fc}',
    },
    MaterialSymbol {
        name: "playground",
        codepoint: '\u{f28e}',
    },
    MaterialSymbol {
        name: "playground_2",
        codepoint: '\u{f28f}',
    },
    MaterialSymbol {
        name: "playing_cards",
        codepoint: '\u{f5dc}',
    },
    MaterialSymbol {
        name: "playlist_add",
        codepoint: '\u{e03b}',
    },
    MaterialSymbol {
        name: "playlist_add_check",
        codepoint: '\u{e065}',
    },
    MaterialSymbol {
        name: "playlist_add_check_circle",
        codepoint: '\u{e7e6}',
    },
    MaterialSymbol {
        name: "playlist_add_circle",
        codepoint: '\u{e7e5}',
    },
    MaterialSymbol {
        name: "playlist_play",
        codepoint: '\u{e05f}',
    },
    MaterialSymbol {
        name: "playlist_remove",
        codepoint: '\u{eb80}',
    },
    MaterialSymbol {
        name: "plug_connect",
        codepoint: '\u{f35a}',
    },
    MaterialSymbol {
        name: "plumbing",
        codepoint: '\u{f107}',
    },
    MaterialSymbol {
        name: "plus_one",
        codepoint: '\u{e800}',
    },
    MaterialSymbol {
        name: "podcasts",
        codepoint: '\u{f048}',
    },
    MaterialSymbol {
        name: "podiatry",
        codepoint: '\u{e120}',
    },
    MaterialSymbol {
        name: "podium",
        codepoint: '\u{f7fb}',
    },
    MaterialSymbol {
        name: "point_of_sale",
        codepoint: '\u{f17e}',
    },
    MaterialSymbol {
        name: "point_scan",
        codepoint: '\u{f70c}',
    },
    MaterialSymbol {
        name: "poker_chip",
        codepoint: '\u{f49b}',
    },
    MaterialSymbol {
        name: "policy",
        codepoint: '\u{ea17}',
    },
    MaterialSymbol {
        name: "policy_alert",
        codepoint: '\u{f407}',
    },
    MaterialSymbol {
        name: "poll",
        codepoint: '\u{f0cc}',
    },
    MaterialSymbol {
        name: "polyline",
        codepoint: '\u{ebbb}',
    },
    MaterialSymbol {
        name: "polymer",
        codepoint: '\u{e8ab}',
    },
    MaterialSymbol {
        name: "pool",
        codepoint: '\u{eb48}',
    },
    MaterialSymbol {
        name: "portable_wifi_off",
        codepoint: '\u{f087}',
    },
    MaterialSymbol {
        name: "portrait",
        codepoint: '\u{e851}',
    },
    MaterialSymbol {
        name: "position_bottom_left",
        codepoint: '\u{f70b}',
    },
    MaterialSymbol {
        name: "position_bottom_right",
        codepoint: '\u{f70a}',
    },
    MaterialSymbol {
        name: "position_top_right",
        codepoint: '\u{f709}',
    },
    MaterialSymbol {
        name: "post",
        codepoint: '\u{e705}',
    },
    MaterialSymbol {
        name: "post_add",
        codepoint: '\u{ea20}',
    },
    MaterialSymbol {
        name: "potted_plant",
        codepoint: '\u{f8aa}',
    },
    MaterialSymbol {
        name: "power",
        codepoint: '\u{e63c}',
    },
    MaterialSymbol {
        name: "power_input",
        codepoint: '\u{e336}',
    },
    MaterialSymbol {
        name: "power_off",
        codepoint: '\u{e646}',
    },
    MaterialSymbol {
        name: "power_rounded",
        codepoint: '\u{f8c7}',
    },
    MaterialSymbol {
        name: "power_settings_circle",
        codepoint: '\u{f418}',
    },
    MaterialSymbol {
        name: "power_settings_new",
        codepoint: '\u{f8c7}',
    },
    MaterialSymbol {
        name: "prayer_times",
        codepoint: '\u{f838}',
    },
    MaterialSymbol {
        name: "precision_manufacturing",
        codepoint: '\u{f049}',
    },
    MaterialSymbol {
        name: "pregnancy",
        codepoint: '\u{f5f1}',
    },
    MaterialSymbol {
        name: "pregnant_woman",
        codepoint: '\u{f5f1}',
    },
    MaterialSymbol {
        name: "preliminary",
        codepoint: '\u{e7d8}',
    },
    MaterialSymbol {
        name: "prescriptions",
        codepoint: '\u{e121}',
    },
    MaterialSymbol {
        name: "present_to_all",
        codepoint: '\u{e0df}',
    },
    MaterialSymbol {
        name: "preview",
        codepoint: '\u{f1c5}',
    },
    MaterialSymbol {
        name: "preview_off",
        codepoint: '\u{f7af}',
    },
    MaterialSymbol {
        name: "price_change",
        codepoint: '\u{f04a}',
    },
    MaterialSymbol {
        name: "price_check",
        codepoint: '\u{f04b}',
    },
    MaterialSymbol {
        name: "print",
        codepoint: '\u{e8ad}',
    },
    MaterialSymbol {
        name: "print_add",
        codepoint: '\u{f7a2}',
    },
    MaterialSymbol {
        name: "print_connect",
        codepoint: '\u{f7a1}',
    },
    MaterialSymbol {
        name: "print_disabled",
        codepoint: '\u{e9cf}',
    },
    MaterialSymbol {
        name: "print_error",
        codepoint: '\u{f7a0}',
    },
    MaterialSymbol {
        name: "print_lock",
        codepoint: '\u{f651}',
    },
    MaterialSymbol {
        name: "priority",
        codepoint: '\u{efb4}',
    },
    MaterialSymbol {
        name: "priority_high",
        codepoint: '\u{e645}',
    },
    MaterialSymbol {
        name: "privacy",
        codepoint: '\u{f148}',
    },
    MaterialSymbol {
        name: "privacy_tip",
        codepoint: '\u{f0dc}',
    },
    MaterialSymbol {
        name: "private_connectivity",
        codepoint: '\u{e744}',
    },
    MaterialSymbol {
        name: "problem",
        codepoint: '\u{e122}',
    },
    MaterialSymbol {
        name: "procedure",
        codepoint: '\u{e651}',
    },
    MaterialSymbol {
        name: "process_chart",
        codepoint: '\u{f855}',
    },
    MaterialSymbol {
        name: "production_quantity_limits",
        codepoint: '\u{e1d1}',
    },
    MaterialSymbol {
        name: "productivity",
        codepoint: '\u{e296}',
    },
    MaterialSymbol {
        name: "progress_activity",
        codepoint: '\u{e9d0}',
    },
    MaterialSymbol {
        name: "prompt_suggestion",
        codepoint: '\u{f4f6}',
    },
    MaterialSymbol {
        name: "propane",
        codepoint: '\u{ec14}',
    },
    MaterialSymbol {
        name: "propane_tank",
        codepoint: '\u{ec13}',
    },
    MaterialSymbol {
        name: "psychiatry",
        codepoint: '\u{e123}',
    },
    MaterialSymbol {
        name: "psychology",
        codepoint: '\u{ea4a}',
    },
    MaterialSymbol {
        name: "psychology_alt",
        codepoint: '\u{f8ea}',
    },
    MaterialSymbol {
        name: "public",
        codepoint: '\u{e80b}',
    },
    MaterialSymbol {
        name: "public_off",
        codepoint: '\u{f1ca}',
    },
    MaterialSymbol {
        name: "publish",
        codepoint: '\u{e255}',
    },
    MaterialSymbol {
        name: "published_with_changes",
        codepoint: '\u{f232}',
    },
    MaterialSymbol {
        name: "pulmonology",
        codepoint: '\u{e124}',
    },
    MaterialSymbol {
        name: "pulse_alert",
        codepoint: '\u{f501}',
    },
    MaterialSymbol {
        name: "punch_clock",
        codepoint: '\u{eaa8}',
    },
    MaterialSymbol {
        name: "push_pin",
        codepoint: '\u{f10d}',
    },
    MaterialSymbol {
        name: "qr_code",
        codepoint: '\u{ef6b}',
    },
    MaterialSymbol {
        name: "qr_code_2",
        codepoint: '\u{e00a}',
    },
    MaterialSymbol {
        name: "qr_code_2_add",
        codepoint: '\u{f658}',
    },
    MaterialSymbol {
        name: "qr_code_scanner",
        codepoint: '\u{f206}',
    },
    MaterialSymbol {
        name: "query_builder",
        codepoint: '\u{efd6}',
    },
    MaterialSymbol {
        name: "query_stats",
        codepoint: '\u{e4fc}',
    },
    MaterialSymbol {
        name: "question_answer",
        codepoint: '\u{e8af}',
    },
    MaterialSymbol {
        name: "question_exchange",
        codepoint: '\u{f7f3}',
    },
    MaterialSymbol {
        name: "question_mark",
        codepoint: '\u{eb8b}',
    },
    MaterialSymbol {
        name: "queue",
        codepoint: '\u{e03c}',
    },
    MaterialSymbol {
        name: "queue_music",
        codepoint: '\u{e03d}',
    },
    MaterialSymbol {
        name: "queue_play_next",
        codepoint: '\u{e066}',
    },
    MaterialSymbol {
        name: "quick_phrases",
        codepoint: '\u{e7d1}',
    },
    MaterialSymbol {
        name: "quick_reference",
        codepoint: '\u{e46e}',
    },
    MaterialSymbol {
        name: "quick_reference_all",
        codepoint: '\u{f801}',
    },
    MaterialSymbol {
        name: "quick_reorder",
        codepoint: '\u{eb15}',
    },
    MaterialSymbol {
        name: "quickreply",
        codepoint: '\u{ef6c}',
    },
    MaterialSymbol {
        name: "quiet_time",
        codepoint: '\u{f159}',
    },
    MaterialSymbol {
        name: "quiet_time_active",
        codepoint: '\u{eb76}',
    },
    MaterialSymbol {
        name: "quiz",
        codepoint: '\u{f04c}',
    },
    MaterialSymbol {
        name: "r_mobiledata",
        codepoint: '\u{f04d}',
    },
    MaterialSymbol {
        name: "radar",
        codepoint: '\u{f04e}',
    },
    MaterialSymbol {
        name: "radio",
        codepoint: '\u{e03e}',
    },
    MaterialSymbol {
        name: "radio_button_checked",
        codepoint: '\u{e837}',
    },
    MaterialSymbol {
        name: "radio_button_partial",
        codepoint: '\u{f560}',
    },
    MaterialSymbol {
        name: "radio_button_unchecked",
        codepoint: '\u{e836}',
    },
    MaterialSymbol {
        name: "radiology",
        codepoint: '\u{e125}',
    },
    MaterialSymbol {
        name: "railway_alert",
        codepoint: '\u{e9d1}',
    },
    MaterialSymbol {
        name: "railway_alert_2",
        codepoint: '\u{f461}',
    },
    MaterialSymbol {
        name: "rainy",
        codepoint: '\u{f176}',
    },
    MaterialSymbol {
        name: "rainy_heavy",
        codepoint: '\u{f61f}',
    },
    MaterialSymbol {
        name: "rainy_light",
        codepoint: '\u{f61e}',
    },
    MaterialSymbol {
        name: "rainy_snow",
        codepoint: '\u{f61d}',
    },
    MaterialSymbol {
        name: "ramen_dining",
        codepoint: '\u{ea64}',
    },
    MaterialSymbol {
        name: "ramp_left",
        codepoint: '\u{eb9c}',
    },
    MaterialSymbol {
        name: "ramp_right",
        codepoint: '\u{eb96}',
    },
    MaterialSymbol {
        name: "range_hood",
        codepoint: '\u{e1ea}',
    },
    MaterialSymbol {
        name: "rate_review",
        codepoint: '\u{e560}',
    },
    MaterialSymbol {
        name: "rate_review_rtl",
        codepoint: '\u{e706}',
    },
    MaterialSymbol {
        name: "raven",
        codepoint: '\u{f555}',
    },
    MaterialSymbol {
        name: "raw_off",
        codepoint: '\u{f04f}',
    },
    MaterialSymbol {
        name: "raw_on",
        codepoint: '\u{f050}',
    },
    MaterialSymbol {
        name: "read_more",
        codepoint: '\u{ef6d}',
    },
    MaterialSymbol {
        name: "readiness_score",
        codepoint: '\u{f6dd}',
    },
    MaterialSymbol {
        name: "real_estate_agent",
        codepoint: '\u{e73a}',
    },
    MaterialSymbol {
        name: "rear_camera",
        codepoint: '\u{f6c2}',
    },
    MaterialSymbol {
        name: "rebase",
        codepoint: '\u{f845}',
    },
    MaterialSymbol {
        name: "rebase_edit",
        codepoint: '\u{f846}',
    },
    MaterialSymbol {
        name: "receipt",
        codepoint: '\u{e8b0}',
    },
    MaterialSymbol {
        name: "receipt_long",
        codepoint: '\u{ef6e}',
    },
    MaterialSymbol {
        name: "receipt_long_off",
        codepoint: '\u{f40a}',
    },
    MaterialSymbol {
        name: "recent_actors",
        codepoint: '\u{e03f}',
    },
    MaterialSymbol {
        name: "recent_patient",
        codepoint: '\u{f808}',
    },
    MaterialSymbol {
        name: "recenter",
        codepoint: '\u{f4c0}',
    },
    MaterialSymbol {
        name: "recommend",
        codepoint: '\u{e9d2}',
    },
    MaterialSymbol {
        name: "record_voice_over",
        codepoint: '\u{e91f}',
    },
    MaterialSymbol {
        name: "rectangle",
        codepoint: '\u{eb54}',
    },
    MaterialSymbol {
        name: "rectangle_add",
        codepoint: '\u{eec8}',
    },
    MaterialSymbol {
        name: "recycling",
        codepoint: '\u{e760}',
    },
    MaterialSymbol {
        name: "redeem",
        codepoint: '\u{e8f6}',
    },
    MaterialSymbol {
        name: "redo",
        codepoint: '\u{e15a}',
    },
    MaterialSymbol {
        name: "reduce_capacity",
        codepoint: '\u{f21c}',
    },
    MaterialSymbol {
        name: "refresh",
        codepoint: '\u{e5d5}',
    },
    MaterialSymbol {
        name: "regular_expression",
        codepoint: '\u{f750}',
    },
    MaterialSymbol {
        name: "relax",
        codepoint: '\u{f6dc}',
    },
    MaterialSymbol {
        name: "release_alert",
        codepoint: '\u{f654}',
    },
    MaterialSymbol {
        name: "remember_me",
        codepoint: '\u{f051}',
    },
    MaterialSymbol {
        name: "reminder",
        codepoint: '\u{e6c6}',
    },
    MaterialSymbol {
        name: "reminders_alt",
        codepoint: '\u{e6c6}',
    },
    MaterialSymbol {
        name: "remote_gen",
        codepoint: '\u{e83e}',
    },
    MaterialSymbol {
        name: "remove",
        codepoint: '\u{e15b}',
    },
    MaterialSymbol {
        name: "remove_circle",
        codepoint: '\u{f08f}',
    },
    MaterialSymbol {
        name: "remove_circle_outline",
        codepoint: '\u{f08f}',
    },
    MaterialSymbol {
        name: "remove_done",
        codepoint: '\u{e9d3}',
    },
    MaterialSymbol {
        name: "remove_from_queue",
        codepoint: '\u{e067}',
    },
    MaterialSymbol {
        name: "remove_moderator",
        codepoint: '\u{e9d4}',
    },
    MaterialSymbol {
        name: "remove_red_eye",
        codepoint: '\u{e8f4}',
    },
    MaterialSymbol {
        name: "remove_road",
        codepoint: '\u{ebfc}',
    },
    MaterialSymbol {
        name: "remove_selection",
        codepoint: '\u{e9d5}',
    },
    MaterialSymbol {
        name: "remove_shopping_cart",
        codepoint: '\u{e928}',
    },
    MaterialSymbol {
        name: "reopen_window",
        codepoint: '\u{f708}',
    },
    MaterialSymbol {
        name: "reorder",
        codepoint: '\u{e8fe}',
    },
    MaterialSymbol {
        name: "repartition",
        codepoint: '\u{f8e8}',
    },
    MaterialSymbol {
        name: "repeat",
        codepoint: '\u{e040}',
    },
    MaterialSymbol {
        name: "repeat_on",
        codepoint: '\u{e9d6}',
    },
    MaterialSymbol {
        name: "repeat_one",
        codepoint: '\u{e041}',
    },
    MaterialSymbol {
        name: "repeat_one_on",
        codepoint: '\u{e9d7}',
    },
    MaterialSymbol {
        name: "replace_audio",
        codepoint: '\u{f451}',
    },
    MaterialSymbol {
        name: "replace_image",
        codepoint: '\u{f450}',
    },
    MaterialSymbol {
        name: "replace_video",
        codepoint: '\u{f44f}',
    },
    MaterialSymbol {
        name: "replay",
        codepoint: '\u{e042}',
    },
    MaterialSymbol {
        name: "replay_10",
        codepoint: '\u{e059}',
    },
    MaterialSymbol {
        name: "replay_30",
        codepoint: '\u{e05a}',
    },
    MaterialSymbol {
        name: "replay_5",
        codepoint: '\u{e05b}',
    },
    MaterialSymbol {
        name: "replay_circle_filled",
        codepoint: '\u{e9d8}',
    },
    MaterialSymbol {
        name: "reply",
        codepoint: '\u{e15e}',
    },
    MaterialSymbol {
        name: "reply_all",
        codepoint: '\u{e15f}',
    },
    MaterialSymbol {
        name: "report",
        codepoint: '\u{f052}',
    },
    MaterialSymbol {
        name: "report_gmailerrorred",
        codepoint: '\u{f052}',
    },
    MaterialSymbol {
        name: "report_off",
        codepoint: '\u{e170}',
    },
    MaterialSymbol {
        name: "report_problem",
        codepoint: '\u{f083}',
    },
    MaterialSymbol {
        name: "request_page",
        codepoint: '\u{f22c}',
    },
    MaterialSymbol {
        name: "request_quote",
        codepoint: '\u{f1b6}',
    },
    MaterialSymbol {
        name: "reset_brightness",
        codepoint: '\u{f482}',
    },
    MaterialSymbol {
        name: "reset_colors",
        codepoint: '\u{ffee2}',
    },
    MaterialSymbol {
        name: "reset_exposure",
        codepoint: '\u{f266}',
    },
    MaterialSymbol {
        name: "reset_focus",
        codepoint: '\u{f481}',
    },
    MaterialSymbol {
        name: "reset_image",
        codepoint: '\u{f824}',
    },
    MaterialSymbol {
        name: "reset_iso",
        codepoint: '\u{f480}',
    },
    MaterialSymbol {
        name: "reset_settings",
        codepoint: '\u{f47f}',
    },
    MaterialSymbol {
        name: "reset_shadow",
        codepoint: '\u{f47e}',
    },
    MaterialSymbol {
        name: "reset_shutter_speed",
        codepoint: '\u{f47d}',
    },
    MaterialSymbol {
        name: "reset_tv",
        codepoint: '\u{e9d9}',
    },
    MaterialSymbol {
        name: "reset_white_balance",
        codepoint: '\u{f47c}',
    },
    MaterialSymbol {
        name: "reset_wrench",
        codepoint: '\u{f56c}',
    },
    MaterialSymbol {
        name: "resize",
        codepoint: '\u{f707}',
    },
    MaterialSymbol {
        name: "resize_window",
        codepoint: '\u{fff99}',
    },
    MaterialSymbol {
        name: "respiratory_rate",
        codepoint: '\u{e127}',
    },
    MaterialSymbol {
        name: "responsive_layout",
        codepoint: '\u{e9da}',
    },
    MaterialSymbol {
        name: "rest_area",
        codepoint: '\u{f22a}',
    },
    MaterialSymbol {
        name: "restart_alt",
        codepoint: '\u{f053}',
    },
    MaterialSymbol {
        name: "restaurant",
        codepoint: '\u{e56c}',
    },
    MaterialSymbol {
        name: "restaurant_menu",
        codepoint: '\u{e561}',
    },
    MaterialSymbol {
        name: "restore",
        codepoint: '\u{e8b3}',
    },
    MaterialSymbol {
        name: "restore_from_trash",
        codepoint: '\u{e938}',
    },
    MaterialSymbol {
        name: "restore_page",
        codepoint: '\u{e929}',
    },
    MaterialSymbol {
        name: "resume",
        codepoint: '\u{f7d0}',
    },
    MaterialSymbol {
        name: "reviews",
        codepoint: '\u{f07c}',
    },
    MaterialSymbol {
        name: "rewarded_ads",
        codepoint: '\u{efb6}',
    },
    MaterialSymbol {
        name: "rheumatology",
        codepoint: '\u{e128}',
    },
    MaterialSymbol {
        name: "rib_cage",
        codepoint: '\u{f898}',
    },
    MaterialSymbol {
        name: "rice_bowl",
        codepoint: '\u{f1f5}',
    },
    MaterialSymbol {
        name: "right_click",
        codepoint: '\u{f706}',
    },
    MaterialSymbol {
        name: "right_panel_close",
        codepoint: '\u{f705}',
    },
    MaterialSymbol {
        name: "right_panel_open",
        codepoint: '\u{f704}',
    },
    MaterialSymbol {
        name: "ring_volume",
        codepoint: '\u{f0dd}',
    },
    MaterialSymbol {
        name: "ring_volume_filled",
        codepoint: '\u{f0dd}',
    },
    MaterialSymbol {
        name: "ripples",
        codepoint: '\u{e9db}',
    },
    MaterialSymbol {
        name: "road",
        codepoint: '\u{f472}',
    },
    MaterialSymbol {
        name: "robot",
        codepoint: '\u{f882}',
    },
    MaterialSymbol {
        name: "robot_2",
        codepoint: '\u{f5d0}',
    },
    MaterialSymbol {
        name: "rocket",
        codepoint: '\u{eba5}',
    },
    MaterialSymbol {
        name: "rocket_launch",
        codepoint: '\u{eb9b}',
    },
    MaterialSymbol {
        name: "roller_shades",
        codepoint: '\u{ec12}',
    },
    MaterialSymbol {
        name: "roller_shades_closed",
        codepoint: '\u{ec11}',
    },
    MaterialSymbol {
        name: "roller_skating",
        codepoint: '\u{ebcd}',
    },
    MaterialSymbol {
        name: "roofing",
        codepoint: '\u{f201}',
    },
    MaterialSymbol {
        name: "room",
        codepoint: '\u{f1db}',
    },
    MaterialSymbol {
        name: "room_preferences",
        codepoint: '\u{f1b8}',
    },
    MaterialSymbol {
        name: "room_service",
        codepoint: '\u{eb49}',
    },
    MaterialSymbol {
        name: "rotate_90_degrees_ccw",
        codepoint: '\u{e418}',
    },
    MaterialSymbol {
        name: "rotate_90_degrees_cw",
        codepoint: '\u{eaab}',
    },
    MaterialSymbol {
        name: "rotate_auto",
        codepoint: '\u{f417}',
    },
    MaterialSymbol {
        name: "rotate_left",
        codepoint: '\u{e419}',
    },
    MaterialSymbol {
        name: "rotate_right",
        codepoint: '\u{e41a}',
    },
    MaterialSymbol {
        name: "roundabout_left",
        codepoint: '\u{eb99}',
    },
    MaterialSymbol {
        name: "roundabout_right",
        codepoint: '\u{eba3}',
    },
    MaterialSymbol {
        name: "rounded_corner",
        codepoint: '\u{e920}',
    },
    MaterialSymbol {
        name: "route",
        codepoint: '\u{eacd}',
    },
    MaterialSymbol {
        name: "router",
        codepoint: '\u{e328}',
    },
    MaterialSymbol {
        name: "router_off",
        codepoint: '\u{f2f4}',
    },
    MaterialSymbol {
        name: "routine",
        codepoint: '\u{e20c}',
    },
    MaterialSymbol {
        name: "rowing",
        codepoint: '\u{e921}',
    },
    MaterialSymbol {
        name: "rss_feed",
        codepoint: '\u{e0e5}',
    },
    MaterialSymbol {
        name: "rsvp",
        codepoint: '\u{f055}',
    },
    MaterialSymbol {
        name: "rtt",
        codepoint: '\u{e9ad}',
    },
    MaterialSymbol {
        name: "rubric",
        codepoint: '\u{eb27}',
    },
    MaterialSymbol {
        name: "rule",
        codepoint: '\u{f1c2}',
    },
    MaterialSymbol {
        name: "rule_folder",
        codepoint: '\u{f1c9}',
    },
    MaterialSymbol {
        name: "rule_settings",
        codepoint: '\u{f64c}',
    },
    MaterialSymbol {
        name: "run_circle",
        codepoint: '\u{ef6f}',
    },
    MaterialSymbol {
        name: "running_with_errors",
        codepoint: '\u{e51d}',
    },
    MaterialSymbol {
        name: "rv_hookup",
        codepoint: '\u{e642}',
    },
    MaterialSymbol {
        name: "safety_check",
        codepoint: '\u{ebef}',
    },
    MaterialSymbol {
        name: "safety_check_off",
        codepoint: '\u{f59d}',
    },
    MaterialSymbol {
        name: "safety_divider",
        codepoint: '\u{e1cc}',
    },
    MaterialSymbol {
        name: "sailing",
        codepoint: '\u{e502}',
    },
    MaterialSymbol {
        name: "salinity",
        codepoint: '\u{f876}',
    },
    MaterialSymbol {
        name: "sanitizer",
        codepoint: '\u{f21d}',
    },
    MaterialSymbol {
        name: "satellite",
        codepoint: '\u{e562}',
    },
    MaterialSymbol {
        name: "satellite_alt",
        codepoint: '\u{eb3a}',
    },
    MaterialSymbol {
        name: "sauna",
        codepoint: '\u{f6f7}',
    },
    MaterialSymbol {
        name: "save",
        codepoint: '\u{e161}',
    },
    MaterialSymbol {
        name: "save_alt",
        codepoint: '\u{f090}',
    },
    MaterialSymbol {
        name: "save_as",
        codepoint: '\u{eb60}',
    },
    MaterialSymbol {
        name: "save_clock",
        codepoint: '\u{f398}',
    },
    MaterialSymbol {
        name: "saved_search",
        codepoint: '\u{ea11}',
    },
    MaterialSymbol {
        name: "savings",
        codepoint: '\u{e2eb}',
    },
    MaterialSymbol {
        name: "scale",
        codepoint: '\u{eb5f}',
    },
    MaterialSymbol {
        name: "scan",
        codepoint: '\u{f74e}',
    },
    MaterialSymbol {
        name: "scan_delete",
        codepoint: '\u{f74f}',
    },
    MaterialSymbol {
        name: "scanner",
        codepoint: '\u{e329}',
    },
    MaterialSymbol {
        name: "scatter_plot",
        codepoint: '\u{e268}',
    },
    MaterialSymbol {
        name: "scene",
        codepoint: '\u{e2a7}',
    },
    MaterialSymbol {
        name: "schedule",
        codepoint: '\u{efd6}',
    },
    MaterialSymbol {
        name: "schedule_send",
        codepoint: '\u{ea0a}',
    },
    MaterialSymbol {
        name: "schema",
        codepoint: '\u{e4fd}',
    },
    MaterialSymbol {
        name: "school",
        codepoint: '\u{e80c}',
    },
    MaterialSymbol {
        name: "science",
        codepoint: '\u{ea4b}',
    },
    MaterialSymbol {
        name: "science_off",
        codepoint: '\u{f542}',
    },
    MaterialSymbol {
        name: "scooter",
        codepoint: '\u{f471}',
    },
    MaterialSymbol {
        name: "score",
        codepoint: '\u{e269}',
    },
    MaterialSymbol {
        name: "scoreboard",
        codepoint: '\u{ebd0}',
    },
    MaterialSymbol {
        name: "screen_lock_landscape",
        codepoint: '\u{f2d8}',
    },
    MaterialSymbol {
        name: "screen_lock_portrait",
        codepoint: '\u{f2be}',
    },
    MaterialSymbol {
        name: "screen_lock_rotation",
        codepoint: '\u{f2d6}',
    },
    MaterialSymbol {
        name: "screen_record",
        codepoint: '\u{f679}',
    },
    MaterialSymbol {
        name: "screen_rotation",
        codepoint: '\u{f2d5}',
    },
    MaterialSymbol {
        name: "screen_rotation_alt",
        codepoint: '\u{ebee}',
    },
    MaterialSymbol {
        name: "screen_rotation_up",
        codepoint: '\u{f678}',
    },
    MaterialSymbol {
        name: "screen_search_desktop",
        codepoint: '\u{ef70}',
    },
    MaterialSymbol {
        name: "screen_share",
        codepoint: '\u{e0e2}',
    },
    MaterialSymbol {
        name: "screenshot",
        codepoint: '\u{f056}',
    },
    MaterialSymbol {
        name: "screenshot_frame",
        codepoint: '\u{f677}',
    },
    MaterialSymbol {
        name: "screenshot_frame_2",
        codepoint: '\u{f374}',
    },
    MaterialSymbol {
        name: "screenshot_keyboard",
        codepoint: '\u{f7d3}',
    },
    MaterialSymbol {
        name: "screenshot_monitor",
        codepoint: '\u{ec08}',
    },
    MaterialSymbol {
        name: "screenshot_region",
        codepoint: '\u{f7d2}',
    },
    MaterialSymbol {
        name: "screenshot_tablet",
        codepoint: '\u{f697}',
    },
    MaterialSymbol {
        name: "script",
        codepoint: '\u{f45f}',
    },
    MaterialSymbol {
        name: "scrollable_header",
        codepoint: '\u{e9dc}',
    },
    MaterialSymbol {
        name: "scuba_diving",
        codepoint: '\u{ebce}',
    },
    MaterialSymbol {
        name: "sd",
        codepoint: '\u{e9dd}',
    },
    MaterialSymbol {
        name: "sd_card",
        codepoint: '\u{e623}',
    },
    MaterialSymbol {
        name: "sd_card_alert",
        codepoint: '\u{f057}',
    },
    MaterialSymbol {
        name: "sd_storage",
        codepoint: '\u{e623}',
    },
    MaterialSymbol {
        name: "sdk",
        codepoint: '\u{e720}',
    },
    MaterialSymbol {
        name: "search",
        codepoint: '\u{ef7a}',
    },
    MaterialSymbol {
        name: "search_activity",
        codepoint: '\u{f3e5}',
    },
    MaterialSymbol {
        name: "search_check",
        codepoint: '\u{f800}',
    },
    MaterialSymbol {
        name: "search_check_2",
        codepoint: '\u{f469}',
    },
    MaterialSymbol {
        name: "search_gear",
        codepoint: '\u{eefa}',
    },
    MaterialSymbol {
        name: "search_hands_free",
        codepoint: '\u{e696}',
    },
    MaterialSymbol {
        name: "search_insights",
        codepoint: '\u{f4bc}',
    },
    MaterialSymbol {
        name: "search_off",
        codepoint: '\u{ea76}',
    },
    MaterialSymbol {
        name: "seat_cool_left",
        codepoint: '\u{f331}',
    },
    MaterialSymbol {
        name: "seat_cool_right",
        codepoint: '\u{f330}',
    },
    MaterialSymbol {
        name: "seat_heat_left",
        codepoint: '\u{f32f}',
    },
    MaterialSymbol {
        name: "seat_heat_right",
        codepoint: '\u{f32e}',
    },
    MaterialSymbol {
        name: "seat_read",
        codepoint: '\u{ffeda}',
    },
    MaterialSymbol {
        name: "seat_vent_left",
        codepoint: '\u{f32d}',
    },
    MaterialSymbol {
        name: "seat_vent_right",
        codepoint: '\u{f32c}',
    },
    MaterialSymbol {
        name: "seat_window",
        codepoint: '\u{ffee1}',
    },
    MaterialSymbol {
        name: "security",
        codepoint: '\u{e32a}',
    },
    MaterialSymbol {
        name: "security_key",
        codepoint: '\u{f503}',
    },
    MaterialSymbol {
        name: "security_update",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "security_update_good",
        codepoint: '\u{f073}',
    },
    MaterialSymbol {
        name: "security_update_warning",
        codepoint: '\u{f2d3}',
    },
    MaterialSymbol {
        name: "segment",
        codepoint: '\u{e94b}',
    },
    MaterialSymbol {
        name: "select",
        codepoint: '\u{f74d}',
    },
    MaterialSymbol {
        name: "select_all",
        codepoint: '\u{e162}',
    },
    MaterialSymbol {
        name: "select_check_box",
        codepoint: '\u{f1fe}',
    },
    MaterialSymbol {
        name: "select_to_speak",
        codepoint: '\u{f7cf}',
    },
    MaterialSymbol {
        name: "select_window",
        codepoint: '\u{e6fa}',
    },
    MaterialSymbol {
        name: "select_window_2",
        codepoint: '\u{f4c8}',
    },
    MaterialSymbol {
        name: "select_window_off",
        codepoint: '\u{e506}',
    },
    MaterialSymbol {
        name: "self_care",
        codepoint: '\u{f86d}',
    },
    MaterialSymbol {
        name: "self_improvement",
        codepoint: '\u{ea78}',
    },
    MaterialSymbol {
        name: "sell",
        codepoint: '\u{f05b}',
    },
    MaterialSymbol {
        name: "sell_cloud",
        codepoint: '\u{fff7b}',
    },
    MaterialSymbol {
        name: "send",
        codepoint: '\u{e163}',
    },
    MaterialSymbol {
        name: "send_and_archive",
        codepoint: '\u{ea0c}',
    },
    MaterialSymbol {
        name: "send_money",
        codepoint: '\u{e8b7}',
    },
    MaterialSymbol {
        name: "send_time_extension",
        codepoint: '\u{eadb}',
    },
    MaterialSymbol {
        name: "send_to_mobile",
        codepoint: '\u{f2d2}',
    },
    MaterialSymbol {
        name: "sensor_door",
        codepoint: '\u{f1b5}',
    },
    MaterialSymbol {
        name: "sensor_occupied",
        codepoint: '\u{ec10}',
    },
    MaterialSymbol {
        name: "sensor_window",
        codepoint: '\u{f1b4}',
    },
    MaterialSymbol {
        name: "sensors",
        codepoint: '\u{e51e}',
    },
    MaterialSymbol {
        name: "sensors_krx",
        codepoint: '\u{f556}',
    },
    MaterialSymbol {
        name: "sensors_krx_off",
        codepoint: '\u{f515}',
    },
    MaterialSymbol {
        name: "sensors_off",
        codepoint: '\u{e51f}',
    },
    MaterialSymbol {
        name: "sentiment_calm",
        codepoint: '\u{f6a7}',
    },
    MaterialSymbol {
        name: "sentiment_content",
        codepoint: '\u{f6a6}',
    },
    MaterialSymbol {
        name: "sentiment_dissatisfied",
        codepoint: '\u{e811}',
    },
    MaterialSymbol {
        name: "sentiment_excited",
        codepoint: '\u{f6a5}',
    },
    MaterialSymbol {
        name: "sentiment_extremely_dissatisfied",
        codepoint: '\u{f194}',
    },
    MaterialSymbol {
        name: "sentiment_frustrated",
        codepoint: '\u{f6a4}',
    },
    MaterialSymbol {
        name: "sentiment_neutral",
        codepoint: '\u{e812}',
    },
    MaterialSymbol {
        name: "sentiment_sad",
        codepoint: '\u{f6a3}',
    },
    MaterialSymbol {
        name: "sentiment_satisfied",
        codepoint: '\u{e813}',
    },
    MaterialSymbol {
        name: "sentiment_satisfied_alt",
        codepoint: '\u{e813}',
    },
    MaterialSymbol {
        name: "sentiment_stressed",
        codepoint: '\u{f6a2}',
    },
    MaterialSymbol {
        name: "sentiment_very_dissatisfied",
        codepoint: '\u{e814}',
    },
    MaterialSymbol {
        name: "sentiment_very_satisfied",
        codepoint: '\u{e815}',
    },
    MaterialSymbol {
        name: "sentiment_worried",
        codepoint: '\u{f6a1}',
    },
    MaterialSymbol {
        name: "serif",
        codepoint: '\u{f4ac}',
    },
    MaterialSymbol {
        name: "server_person",
        codepoint: '\u{f3bd}',
    },
    MaterialSymbol {
        name: "service_toolbox",
        codepoint: '\u{e717}',
    },
    MaterialSymbol {
        name: "set_meal",
        codepoint: '\u{f1ea}',
    },
    MaterialSymbol {
        name: "settings",
        codepoint: '\u{e8b8}',
    },
    MaterialSymbol {
        name: "settings_accessibility",
        codepoint: '\u{f05d}',
    },
    MaterialSymbol {
        name: "settings_account_box",
        codepoint: '\u{f835}',
    },
    MaterialSymbol {
        name: "settings_alert",
        codepoint: '\u{f143}',
    },
    MaterialSymbol {
        name: "settings_applications",
        codepoint: '\u{e8b9}',
    },
    MaterialSymbol {
        name: "settings_b_roll",
        codepoint: '\u{f625}',
    },
    MaterialSymbol {
        name: "settings_backup_restore",
        codepoint: '\u{e8ba}',
    },
    MaterialSymbol {
        name: "settings_bluetooth",
        codepoint: '\u{e8bb}',
    },
    MaterialSymbol {
        name: "settings_brightness",
        codepoint: '\u{e8bd}',
    },
    MaterialSymbol {
        name: "settings_cell",
        codepoint: '\u{f2d1}',
    },
    MaterialSymbol {
        name: "settings_cinematic_blur",
        codepoint: '\u{f624}',
    },
    MaterialSymbol {
        name: "settings_ethernet",
        codepoint: '\u{e8be}',
    },
    MaterialSymbol {
        name: "settings_heart",
        codepoint: '\u{f522}',
    },
    MaterialSymbol {
        name: "settings_input_antenna",
        codepoint: '\u{e8bf}',
    },
    MaterialSymbol {
        name: "settings_input_component",
        codepoint: '\u{e8c1}',
    },
    MaterialSymbol {
        name: "settings_input_composite",
        codepoint: '\u{e8c1}',
    },
    MaterialSymbol {
        name: "settings_input_hdmi",
        codepoint: '\u{e8c2}',
    },
    MaterialSymbol {
        name: "settings_input_svideo",
        codepoint: '\u{e8c3}',
    },
    MaterialSymbol {
        name: "settings_motion_mode",
        codepoint: '\u{f833}',
    },
    MaterialSymbol {
        name: "settings_night_sight",
        codepoint: '\u{f832}',
    },
    MaterialSymbol {
        name: "settings_overscan",
        codepoint: '\u{e8c4}',
    },
    MaterialSymbol {
        name: "settings_panorama",
        codepoint: '\u{f831}',
    },
    MaterialSymbol {
        name: "settings_phone",
        codepoint: '\u{e8c5}',
    },
    MaterialSymbol {
        name: "settings_photo_camera",
        codepoint: '\u{f834}',
    },
    MaterialSymbol {
        name: "settings_power",
        codepoint: '\u{e8c6}',
    },
    MaterialSymbol {
        name: "settings_remote",
        codepoint: '\u{e8c7}',
    },
    MaterialSymbol {
        name: "settings_screen",
        codepoint: '\u{ffedf}',
    },
    MaterialSymbol {
        name: "settings_seating",
        codepoint: '\u{ef2d}',
    },
    MaterialSymbol {
        name: "settings_slow_motion",
        codepoint: '\u{f623}',
    },
    MaterialSymbol {
        name: "settings_suggest",
        codepoint: '\u{f05e}',
    },
    MaterialSymbol {
        name: "settings_system_daydream",
        codepoint: '\u{e1c3}',
    },
    MaterialSymbol {
        name: "settings_timelapse",
        codepoint: '\u{f622}',
    },
    MaterialSymbol {
        name: "settings_video_camera",
        codepoint: '\u{f621}',
    },
    MaterialSymbol {
        name: "settings_voice",
        codepoint: '\u{e8c8}',
    },
    MaterialSymbol {
        name: "settop_component",
        codepoint: '\u{e2ac}',
    },
    MaterialSymbol {
        name: "severe_cold",
        codepoint: '\u{ebd3}',
    },
    MaterialSymbol {
        name: "shades",
        codepoint: '\u{fff73}',
    },
    MaterialSymbol {
        name: "shades_closed",
        codepoint: '\u{fff74}',
    },
    MaterialSymbol {
        name: "shadow",
        codepoint: '\u{e9df}',
    },
    MaterialSymbol {
        name: "shadow_add",
        codepoint: '\u{f584}',
    },
    MaterialSymbol {
        name: "shadow_minus",
        codepoint: '\u{f583}',
    },
    MaterialSymbol {
        name: "shape_line",
        codepoint: '\u{f8d3}',
    },
    MaterialSymbol {
        name: "shape_recognition",
        codepoint: '\u{eb01}',
    },
    MaterialSymbol {
        name: "shapes",
        codepoint: '\u{e602}',
    },
    MaterialSymbol {
        name: "share",
        codepoint: '\u{e80d}',
    },
    MaterialSymbol {
        name: "share_eta",
        codepoint: '\u{e5f7}',
    },
    MaterialSymbol {
        name: "share_location",
        codepoint: '\u{f05f}',
    },
    MaterialSymbol {
        name: "share_off",
        codepoint: '\u{f6cb}',
    },
    MaterialSymbol {
        name: "share_reviews",
        codepoint: '\u{f8a4}',
    },
    MaterialSymbol {
        name: "share_windows",
        codepoint: '\u{f613}',
    },
    MaterialSymbol {
        name: "shaved_ice",
        codepoint: '\u{f225}',
    },
    MaterialSymbol {
        name: "sheets_column_swap",
        codepoint: '\u{ffe9d}',
    },
    MaterialSymbol {
        name: "sheets_rtl",
        codepoint: '\u{f823}',
    },
    MaterialSymbol {
        name: "shelf_auto_hide",
        codepoint: '\u{f703}',
    },
    MaterialSymbol {
        name: "shelf_position",
        codepoint: '\u{f702}',
    },
    MaterialSymbol {
        name: "shelves",
        codepoint: '\u{f86e}',
    },
    MaterialSymbol {
        name: "shield",
        codepoint: '\u{e9e0}',
    },
    MaterialSymbol {
        name: "shield_card",
        codepoint: '\u{fff30}',
    },
    MaterialSymbol {
        name: "shield_lock",
        codepoint: '\u{f686}',
    },
    MaterialSymbol {
        name: "shield_locked",
        codepoint: '\u{f592}',
    },
    MaterialSymbol {
        name: "shield_moon",
        codepoint: '\u{eaa9}',
    },
    MaterialSymbol {
        name: "shield_person",
        codepoint: '\u{f650}',
    },
    MaterialSymbol {
        name: "shield_question",
        codepoint: '\u{f529}',
    },
    MaterialSymbol {
        name: "shield_radar",
        codepoint: '\u{fff2f}',
    },
    MaterialSymbol {
        name: "shield_toggle",
        codepoint: '\u{f2ad}',
    },
    MaterialSymbol {
        name: "shield_watch",
        codepoint: '\u{f30f}',
    },
    MaterialSymbol {
        name: "shield_with_heart",
        codepoint: '\u{e78f}',
    },
    MaterialSymbol {
        name: "shield_with_house",
        codepoint: '\u{e78d}',
    },
    MaterialSymbol {
        name: "shift",
        codepoint: '\u{e5f2}',
    },
    MaterialSymbol {
        name: "shift_lock",
        codepoint: '\u{f7ae}',
    },
    MaterialSymbol {
        name: "shift_lock_off",
        codepoint: '\u{f483}',
    },
    MaterialSymbol {
        name: "shoe_cleats",
        codepoint: '\u{fffb3}',
    },
    MaterialSymbol {
        name: "shop",
        codepoint: '\u{e8c9}',
    },
    MaterialSymbol {
        name: "shop_2",
        codepoint: '\u{e8ca}',
    },
    MaterialSymbol {
        name: "shop_two",
        codepoint: '\u{e8ca}',
    },
    MaterialSymbol {
        name: "shopping_bag",
        codepoint: '\u{f1cc}',
    },
    MaterialSymbol {
        name: "shopping_bag_speed",
        codepoint: '\u{f39a}',
    },
    MaterialSymbol {
        name: "shopping_basket",
        codepoint: '\u{e8cb}',
    },
    MaterialSymbol {
        name: "shopping_cart",
        codepoint: '\u{e8cc}',
    },
    MaterialSymbol {
        name: "shopping_cart_checkout",
        codepoint: '\u{eb88}',
    },
    MaterialSymbol {
        name: "shopping_cart_off",
        codepoint: '\u{f4f7}',
    },
    MaterialSymbol {
        name: "shoppingmode",
        codepoint: '\u{efb7}',
    },
    MaterialSymbol {
        name: "short_stay",
        codepoint: '\u{e4d0}',
    },
    MaterialSymbol {
        name: "short_text",
        codepoint: '\u{e261}',
    },
    MaterialSymbol {
        name: "shortcut",
        codepoint: '\u{f57a}',
    },
    MaterialSymbol {
        name: "show_chart",
        codepoint: '\u{e6e1}',
    },
    MaterialSymbol {
        name: "shower",
        codepoint: '\u{f061}',
    },
    MaterialSymbol {
        name: "shuffle",
        codepoint: '\u{e043}',
    },
    MaterialSymbol {
        name: "shuffle_on",
        codepoint: '\u{e9e1}',
    },
    MaterialSymbol {
        name: "shutter_speed",
        codepoint: '\u{e43d}',
    },
    MaterialSymbol {
        name: "shutter_speed_add",
        codepoint: '\u{f57e}',
    },
    MaterialSymbol {
        name: "shutter_speed_minus",
        codepoint: '\u{f57d}',
    },
    MaterialSymbol {
        name: "sick",
        codepoint: '\u{f220}',
    },
    MaterialSymbol {
        name: "side_navigation",
        codepoint: '\u{e9e2}',
    },
    MaterialSymbol {
        name: "sign_language",
        codepoint: '\u{ebe5}',
    },
    MaterialSymbol {
        name: "sign_language_2",
        codepoint: '\u{f258}',
    },
    MaterialSymbol {
        name: "sign_language_off",
        codepoint: '\u{ffee4}',
    },
    MaterialSymbol {
        name: "signal_cellular_0_bar",
        codepoint: '\u{f0a8}',
    },
    MaterialSymbol {
        name: "signal_cellular_1_bar",
        codepoint: '\u{f0a9}',
    },
    MaterialSymbol {
        name: "signal_cellular_2_bar",
        codepoint: '\u{f0aa}',
    },
    MaterialSymbol {
        name: "signal_cellular_3_bar",
        codepoint: '\u{f0ab}',
    },
    MaterialSymbol {
        name: "signal_cellular_4_bar",
        codepoint: '\u{e1c8}',
    },
    MaterialSymbol {
        name: "signal_cellular_add",
        codepoint: '\u{f7a9}',
    },
    MaterialSymbol {
        name: "signal_cellular_alt",
        codepoint: '\u{e202}',
    },
    MaterialSymbol {
        name: "signal_cellular_alt_1_bar",
        codepoint: '\u{ebdf}',
    },
    MaterialSymbol {
        name: "signal_cellular_alt_2_bar",
        codepoint: '\u{ebe3}',
    },
    MaterialSymbol {
        name: "signal_cellular_alt_off",
        codepoint: '\u{fff8a}',
    },
    MaterialSymbol {
        name: "signal_cellular_connected_no_internet_0_bar",
        codepoint: '\u{f0ac}',
    },
    MaterialSymbol {
        name: "signal_cellular_connected_no_internet_4_bar",
        codepoint: '\u{e1cd}',
    },
    MaterialSymbol {
        name: "signal_cellular_no_sim",
        codepoint: '\u{e1ce}',
    },
    MaterialSymbol {
        name: "signal_cellular_nodata",
        codepoint: '\u{f062}',
    },
    MaterialSymbol {
        name: "signal_cellular_null",
        codepoint: '\u{e1cf}',
    },
    MaterialSymbol {
        name: "signal_cellular_off",
        codepoint: '\u{e1d0}',
    },
    MaterialSymbol {
        name: "signal_cellular_pause",
        codepoint: '\u{f5a7}',
    },
    MaterialSymbol {
        name: "signal_disconnected",
        codepoint: '\u{f239}',
    },
    MaterialSymbol {
        name: "signal_wifi_0_bar",
        codepoint: '\u{f0b0}',
    },
    MaterialSymbol {
        name: "signal_wifi_4_bar",
        codepoint: '\u{f065}',
    },
    MaterialSymbol {
        name: "signal_wifi_4_bar_lock",
        codepoint: '\u{e1e1}',
    },
    MaterialSymbol {
        name: "signal_wifi_bad",
        codepoint: '\u{f064}',
    },
    MaterialSymbol {
        name: "signal_wifi_connected_no_internet_4",
        codepoint: '\u{f064}',
    },
    MaterialSymbol {
        name: "signal_wifi_off",
        codepoint: '\u{e1da}',
    },
    MaterialSymbol {
        name: "signal_wifi_statusbar_4_bar",
        codepoint: '\u{f065}',
    },
    MaterialSymbol {
        name: "signal_wifi_statusbar_not_connected",
        codepoint: '\u{f0ef}',
    },
    MaterialSymbol {
        name: "signal_wifi_statusbar_null",
        codepoint: '\u{f067}',
    },
    MaterialSymbol {
        name: "signature",
        codepoint: '\u{f74c}',
    },
    MaterialSymbol {
        name: "signpost",
        codepoint: '\u{eb91}',
    },
    MaterialSymbol {
        name: "sim_card",
        codepoint: '\u{e32b}',
    },
    MaterialSymbol {
        name: "sim_card_alert",
        codepoint: '\u{f057}',
    },
    MaterialSymbol {
        name: "sim_card_download",
        codepoint: '\u{f068}',
    },
    MaterialSymbol {
        name: "sim_card_lock",
        codepoint: '\u{ffec1}',
    },
    MaterialSymbol {
        name: "simulation",
        codepoint: '\u{f3e1}',
    },
    MaterialSymbol {
        name: "single_arrow",
        codepoint: '\u{ffed9}',
    },
    MaterialSymbol {
        name: "single_bed",
        codepoint: '\u{ea48}',
    },
    MaterialSymbol {
        name: "sip",
        codepoint: '\u{f069}',
    },
    MaterialSymbol {
        name: "siren",
        codepoint: '\u{f3a7}',
    },
    MaterialSymbol {
        name: "siren_check",
        codepoint: '\u{f3a6}',
    },
    MaterialSymbol {
        name: "siren_open",
        codepoint: '\u{f3a5}',
    },
    MaterialSymbol {
        name: "siren_question",
        codepoint: '\u{f3a4}',
    },
    MaterialSymbol {
        name: "skateboarding",
        codepoint: '\u{e511}',
    },
    MaterialSymbol {
        name: "skeleton",
        codepoint: '\u{f899}',
    },
    MaterialSymbol {
        name: "skillet",
        codepoint: '\u{f543}',
    },
    MaterialSymbol {
        name: "skillet_cooktop",
        codepoint: '\u{f544}',
    },
    MaterialSymbol {
        name: "skip_next",
        codepoint: '\u{e044}',
    },
    MaterialSymbol {
        name: "skip_previous",
        codepoint: '\u{e045}',
    },
    MaterialSymbol {
        name: "skull",
        codepoint: '\u{f89a}',
    },
    MaterialSymbol {
        name: "skull_list",
        codepoint: '\u{f370}',
    },
    MaterialSymbol {
        name: "slab_serif",
        codepoint: '\u{f4ab}',
    },
    MaterialSymbol {
        name: "sledding",
        codepoint: '\u{e512}',
    },
    MaterialSymbol {
        name: "sleep",
        codepoint: '\u{e213}',
    },
    MaterialSymbol {
        name: "sleep_score",
        codepoint: '\u{f6b7}',
    },
    MaterialSymbol {
        name: "slide_library",
        codepoint: '\u{f822}',
    },
    MaterialSymbol {
        name: "sliders",
        codepoint: '\u{e9e3}',
    },
    MaterialSymbol {
        name: "slideshow",
        codepoint: '\u{e41b}',
    },
    MaterialSymbol {
        name: "slow_motion_video",
        codepoint: '\u{e068}',
    },
    MaterialSymbol {
        name: "smart_button",
        codepoint: '\u{f1c1}',
    },
    MaterialSymbol {
        name: "smart_card_reader",
        codepoint: '\u{f4a5}',
    },
    MaterialSymbol {
        name: "smart_card_reader_off",
        codepoint: '\u{f4a6}',
    },
    MaterialSymbol {
        name: "smart_display",
        codepoint: '\u{f06a}',
    },
    MaterialSymbol {
        name: "smart_outlet",
        codepoint: '\u{e844}',
    },
    MaterialSymbol {
        name: "smart_screen",
        codepoint: '\u{f2d0}',
    },
    MaterialSymbol {
        name: "smart_toy",
        codepoint: '\u{f06c}',
    },
    MaterialSymbol {
        name: "smartphone",
        codepoint: '\u{e7ba}',
    },
    MaterialSymbol {
        name: "smartphone_camera",
        codepoint: '\u{f44e}',
    },
    MaterialSymbol {
        name: "smb_share",
        codepoint: '\u{f74b}',
    },
    MaterialSymbol {
        name: "smoke_free",
        codepoint: '\u{eb4a}',
    },
    MaterialSymbol {
        name: "smoking_rooms",
        codepoint: '\u{eb4b}',
    },
    MaterialSymbol {
        name: "sms",
        codepoint: '\u{e625}',
    },
    MaterialSymbol {
        name: "sms_failed",
        codepoint: '\u{e87f}',
    },
    MaterialSymbol {
        name: "snail",
        codepoint: '\u{ffede}',
    },
    MaterialSymbol {
        name: "snippet_folder",
        codepoint: '\u{f1c7}',
    },
    MaterialSymbol {
        name: "snooze",
        codepoint: '\u{e046}',
    },
    MaterialSymbol {
        name: "snowboarding",
        codepoint: '\u{e513}',
    },
    MaterialSymbol {
        name: "snowflake",
        codepoint: '\u{ed5b}',
    },
    MaterialSymbol {
        name: "snowing",
        codepoint: '\u{e80f}',
    },
    MaterialSymbol {
        name: "snowing_heavy",
        codepoint: '\u{f61c}',
    },
    MaterialSymbol {
        name: "snowmobile",
        codepoint: '\u{e503}',
    },
    MaterialSymbol {
        name: "snowshoeing",
        codepoint: '\u{e514}',
    },
    MaterialSymbol {
        name: "soap",
        codepoint: '\u{f1b2}',
    },
    MaterialSymbol {
        name: "soba",
        codepoint: '\u{ef36}',
    },
    MaterialSymbol {
        name: "social_distance",
        codepoint: '\u{e1cb}',
    },
    MaterialSymbol {
        name: "social_leaderboard",
        codepoint: '\u{f6a0}',
    },
    MaterialSymbol {
        name: "solar_power",
        codepoint: '\u{ec0f}',
    },
    MaterialSymbol {
        name: "solo_dining",
        codepoint: '\u{ef35}',
    },
    MaterialSymbol {
        name: "sort",
        codepoint: '\u{e164}',
    },
    MaterialSymbol {
        name: "sort_by_alpha",
        codepoint: '\u{e053}',
    },
    MaterialSymbol {
        name: "sos",
        codepoint: '\u{ebf7}',
    },
    MaterialSymbol {
        name: "sound_detection_dog_barking",
        codepoint: '\u{f149}',
    },
    MaterialSymbol {
        name: "sound_detection_glass_break",
        codepoint: '\u{f14a}',
    },
    MaterialSymbol {
        name: "sound_detection_loud_sound",
        codepoint: '\u{f14b}',
    },
    MaterialSymbol {
        name: "sound_sampler",
        codepoint: '\u{f6b4}',
    },
    MaterialSymbol {
        name: "soundbar",
        codepoint: '\u{fff72}',
    },
    MaterialSymbol {
        name: "soup_kitchen",
        codepoint: '\u{e7d3}',
    },
    MaterialSymbol {
        name: "source",
        codepoint: '\u{f1c8}',
    },
    MaterialSymbol {
        name: "source_environment",
        codepoint: '\u{e527}',
    },
    MaterialSymbol {
        name: "source_notes",
        codepoint: '\u{e12d}',
    },
    MaterialSymbol {
        name: "south",
        codepoint: '\u{f1e3}',
    },
    MaterialSymbol {
        name: "south_america",
        codepoint: '\u{e7e4}',
    },
    MaterialSymbol {
        name: "south_east",
        codepoint: '\u{f1e4}',
    },
    MaterialSymbol {
        name: "south_west",
        codepoint: '\u{f1e5}',
    },
    MaterialSymbol {
        name: "spa",
        codepoint: '\u{eb4c}',
    },
    MaterialSymbol {
        name: "space_bar",
        codepoint: '\u{e256}',
    },
    MaterialSymbol {
        name: "space_dashboard",
        codepoint: '\u{e66b}',
    },
    MaterialSymbol {
        name: "space_dashboard_2",
        codepoint: '\u{fff8c}',
    },
    MaterialSymbol {
        name: "spatial_audio",
        codepoint: '\u{ebeb}',
    },
    MaterialSymbol {
        name: "spatial_audio_off",
        codepoint: '\u{ebe8}',
    },
    MaterialSymbol {
        name: "spatial_gallery",
        codepoint: '\u{ffeb6}',
    },
    MaterialSymbol {
        name: "spatial_speaker",
        codepoint: '\u{f4cf}',
    },
    MaterialSymbol {
        name: "spatial_tracking",
        codepoint: '\u{ebea}',
    },
    MaterialSymbol {
        name: "speaker",
        codepoint: '\u{e32d}',
    },
    MaterialSymbol {
        name: "speaker_2",
        codepoint: '\u{fff71}',
    },
    MaterialSymbol {
        name: "speaker_3",
        codepoint: '\u{ffeb7}',
    },
    MaterialSymbol {
        name: "speaker_group",
        codepoint: '\u{e32e}',
    },
    MaterialSymbol {
        name: "speaker_notes",
        codepoint: '\u{e8cd}',
    },
    MaterialSymbol {
        name: "speaker_notes_off",
        codepoint: '\u{e92a}',
    },
    MaterialSymbol {
        name: "speaker_phone",
        codepoint: '\u{e0d2}',
    },
    MaterialSymbol {
        name: "special_character",
        codepoint: '\u{f74a}',
    },
    MaterialSymbol {
        name: "specific_gravity",
        codepoint: '\u{f872}',
    },
    MaterialSymbol {
        name: "speech_to_text",
        codepoint: '\u{f8a7}',
    },
    MaterialSymbol {
        name: "speech_to_text_2",
        codepoint: '\u{ffec9}',
    },
    MaterialSymbol {
        name: "speed",
        codepoint: '\u{e9e4}',
    },
    MaterialSymbol {
        name: "speed_0_25",
        codepoint: '\u{f4d4}',
    },
    MaterialSymbol {
        name: "speed_0_2x",
        codepoint: '\u{f498}',
    },
    MaterialSymbol {
        name: "speed_0_5",
        codepoint: '\u{f4e2}',
    },
    MaterialSymbol {
        name: "speed_0_5x",
        codepoint: '\u{f497}',
    },
    MaterialSymbol {
        name: "speed_0_75",
        codepoint: '\u{f4d3}',
    },
    MaterialSymbol {
        name: "speed_0_7x",
        codepoint: '\u{f496}',
    },
    MaterialSymbol {
        name: "speed_1_2",
        codepoint: '\u{f4e1}',
    },
    MaterialSymbol {
        name: "speed_1_25",
        codepoint: '\u{f4d2}',
    },
    MaterialSymbol {
        name: "speed_1_2x",
        codepoint: '\u{f495}',
    },
    MaterialSymbol {
        name: "speed_1_5",
        codepoint: '\u{f4e0}',
    },
    MaterialSymbol {
        name: "speed_1_5x",
        codepoint: '\u{f494}',
    },
    MaterialSymbol {
        name: "speed_1_75",
        codepoint: '\u{f4d1}',
    },
    MaterialSymbol {
        name: "speed_1_7x",
        codepoint: '\u{f493}',
    },
    MaterialSymbol {
        name: "speed_2",
        codepoint: '\u{fff38}',
    },
    MaterialSymbol {
        name: "speed_2x",
        codepoint: '\u{f4eb}',
    },
    MaterialSymbol {
        name: "speed_3",
        codepoint: '\u{fff37}',
    },
    MaterialSymbol {
        name: "speed_4",
        codepoint: '\u{fff36}',
    },
    MaterialSymbol {
        name: "speed_camera",
        codepoint: '\u{f470}',
    },
    MaterialSymbol {
        name: "spellcheck",
        codepoint: '\u{e8ce}',
    },
    MaterialSymbol {
        name: "split_scene",
        codepoint: '\u{f3bf}',
    },
    MaterialSymbol {
        name: "split_scene_2",
        codepoint: '\u{ffef7}',
    },
    MaterialSymbol {
        name: "split_scene_down",
        codepoint: '\u{f2ff}',
    },
    MaterialSymbol {
        name: "split_scene_left",
        codepoint: '\u{f2fe}',
    },
    MaterialSymbol {
        name: "split_scene_right",
        codepoint: '\u{f2fd}',
    },
    MaterialSymbol {
        name: "split_scene_up",
        codepoint: '\u{f2fc}',
    },
    MaterialSymbol {
        name: "splitscreen",
        codepoint: '\u{f06d}',
    },
    MaterialSymbol {
        name: "splitscreen_add",
        codepoint: '\u{f4fd}',
    },
    MaterialSymbol {
        name: "splitscreen_bottom",
        codepoint: '\u{f676}',
    },
    MaterialSymbol {
        name: "splitscreen_landscape",
        codepoint: '\u{f459}',
    },
    MaterialSymbol {
        name: "splitscreen_landscape_add",
        codepoint: '\u{fffba}',
    },
    MaterialSymbol {
        name: "splitscreen_left",
        codepoint: '\u{f675}',
    },
    MaterialSymbol {
        name: "splitscreen_portrait",
        codepoint: '\u{f458}',
    },
    MaterialSymbol {
        name: "splitscreen_right",
        codepoint: '\u{f674}',
    },
    MaterialSymbol {
        name: "splitscreen_top",
        codepoint: '\u{f673}',
    },
    MaterialSymbol {
        name: "splitscreen_vertical_add",
        codepoint: '\u{f4fc}',
    },
    MaterialSymbol {
        name: "spo2",
        codepoint: '\u{f6db}',
    },
    MaterialSymbol {
        name: "spoke",
        codepoint: '\u{e9a7}',
    },
    MaterialSymbol {
        name: "sports",
        codepoint: '\u{ea30}',
    },
    MaterialSymbol {
        name: "sports_and_outdoors",
        codepoint: '\u{efb8}',
    },
    MaterialSymbol {
        name: "sports_bar",
        codepoint: '\u{f1f3}',
    },
    MaterialSymbol {
        name: "sports_baseball",
        codepoint: '\u{ea51}',
    },
    MaterialSymbol {
        name: "sports_basketball",
        codepoint: '\u{ea26}',
    },
    MaterialSymbol {
        name: "sports_cricket",
        codepoint: '\u{ea27}',
    },
    MaterialSymbol {
        name: "sports_esports",
        codepoint: '\u{ea28}',
    },
    MaterialSymbol {
        name: "sports_football",
        codepoint: '\u{ea29}',
    },
    MaterialSymbol {
        name: "sports_golf",
        codepoint: '\u{ea2a}',
    },
    MaterialSymbol {
        name: "sports_gymnastics",
        codepoint: '\u{ebc4}',
    },
    MaterialSymbol {
        name: "sports_handball",
        codepoint: '\u{ea33}',
    },
    MaterialSymbol {
        name: "sports_hockey",
        codepoint: '\u{ea2b}',
    },
    MaterialSymbol {
        name: "sports_kabaddi",
        codepoint: '\u{ea34}',
    },
    MaterialSymbol {
        name: "sports_martial_arts",
        codepoint: '\u{eae9}',
    },
    MaterialSymbol {
        name: "sports_mma",
        codepoint: '\u{ea2c}',
    },
    MaterialSymbol {
        name: "sports_motorsports",
        codepoint: '\u{ea2d}',
    },
    MaterialSymbol {
        name: "sports_rugby",
        codepoint: '\u{ea2e}',
    },
    MaterialSymbol {
        name: "sports_score",
        codepoint: '\u{f06e}',
    },
    MaterialSymbol {
        name: "sports_soccer",
        codepoint: '\u{ea2f}',
    },
    MaterialSymbol {
        name: "sports_tennis",
        codepoint: '\u{ea32}',
    },
    MaterialSymbol {
        name: "sports_volleyball",
        codepoint: '\u{ea31}',
    },
    MaterialSymbol {
        name: "sprinkler",
        codepoint: '\u{e29a}',
    },
    MaterialSymbol {
        name: "sprint",
        codepoint: '\u{f81f}',
    },
    MaterialSymbol {
        name: "sql",
        codepoint: '\u{fff95}',
    },
    MaterialSymbol {
        name: "square",
        codepoint: '\u{eb36}',
    },
    MaterialSymbol {
        name: "square_circle",
        codepoint: '\u{eec7}',
    },
    MaterialSymbol {
        name: "square_dot",
        codepoint: '\u{f3b3}',
    },
    MaterialSymbol {
        name: "square_foot",
        codepoint: '\u{ea49}',
    },
    MaterialSymbol {
        name: "ssid_chart",
        codepoint: '\u{eb66}',
    },
    MaterialSymbol {
        name: "stack",
        codepoint: '\u{f609}',
    },
    MaterialSymbol {
        name: "stack_group",
        codepoint: '\u{f359}',
    },
    MaterialSymbol {
        name: "stack_hexagon",
        codepoint: '\u{f41c}',
    },
    MaterialSymbol {
        name: "stack_off",
        codepoint: '\u{f608}',
    },
    MaterialSymbol {
        name: "stack_star",
        codepoint: '\u{f607}',
    },
    MaterialSymbol {
        name: "stacked_bar_chart",
        codepoint: '\u{e9e6}',
    },
    MaterialSymbol {
        name: "stacked_email",
        codepoint: '\u{e6c7}',
    },
    MaterialSymbol {
        name: "stacked_inbox",
        codepoint: '\u{e6c9}',
    },
    MaterialSymbol {
        name: "stacked_line_chart",
        codepoint: '\u{f22b}',
    },
    MaterialSymbol {
        name: "stacks",
        codepoint: '\u{f500}',
    },
    MaterialSymbol {
        name: "stadia_controller",
        codepoint: '\u{f135}',
    },
    MaterialSymbol {
        name: "stadium",
        codepoint: '\u{eb90}',
    },
    MaterialSymbol {
        name: "stairs",
        codepoint: '\u{f1a9}',
    },
    MaterialSymbol {
        name: "stairs_2",
        codepoint: '\u{f46c}',
    },
    MaterialSymbol {
        name: "star",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "star_border",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "star_border_purple500",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "star_half",
        codepoint: '\u{e839}',
    },
    MaterialSymbol {
        name: "star_outline",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "star_purple500",
        codepoint: '\u{f09a}',
    },
    MaterialSymbol {
        name: "star_rate",
        codepoint: '\u{f0ec}',
    },
    MaterialSymbol {
        name: "star_rate_half",
        codepoint: '\u{ec45}',
    },
    MaterialSymbol {
        name: "star_shine",
        codepoint: '\u{f31d}',
    },
    MaterialSymbol {
        name: "stars",
        codepoint: '\u{e8d0}',
    },
    MaterialSymbol {
        name: "stars_2",
        codepoint: '\u{f31c}',
    },
    MaterialSymbol {
        name: "start",
        codepoint: '\u{e089}',
    },
    MaterialSymbol {
        name: "stat_0",
        codepoint: '\u{e697}',
    },
    MaterialSymbol {
        name: "stat_1",
        codepoint: '\u{e698}',
    },
    MaterialSymbol {
        name: "stat_2",
        codepoint: '\u{e699}',
    },
    MaterialSymbol {
        name: "stat_3",
        codepoint: '\u{e69a}',
    },
    MaterialSymbol {
        name: "stat_minus_1",
        codepoint: '\u{e69b}',
    },
    MaterialSymbol {
        name: "stat_minus_2",
        codepoint: '\u{e69c}',
    },
    MaterialSymbol {
        name: "stat_minus_3",
        codepoint: '\u{e69d}',
    },
    MaterialSymbol {
        name: "stay_current_landscape",
        codepoint: '\u{ed3e}',
    },
    MaterialSymbol {
        name: "stay_current_portrait",
        codepoint: '\u{e7ba}',
    },
    MaterialSymbol {
        name: "stay_primary_landscape",
        codepoint: '\u{ed3e}',
    },
    MaterialSymbol {
        name: "stay_primary_portrait",
        codepoint: '\u{f2d3}',
    },
    MaterialSymbol {
        name: "steering_wheel_cool",
        codepoint: '\u{ffebd}',
    },
    MaterialSymbol {
        name: "steering_wheel_heat",
        codepoint: '\u{f32b}',
    },
    MaterialSymbol {
        name: "step",
        codepoint: '\u{f6fe}',
    },
    MaterialSymbol {
        name: "step_into",
        codepoint: '\u{f701}',
    },
    MaterialSymbol {
        name: "step_out",
        codepoint: '\u{f700}',
    },
    MaterialSymbol {
        name: "step_over",
        codepoint: '\u{f6ff}',
    },
    MaterialSymbol {
        name: "steppers",
        codepoint: '\u{e9e7}',
    },
    MaterialSymbol {
        name: "steps",
        codepoint: '\u{f6da}',
    },
    MaterialSymbol {
        name: "stethoscope",
        codepoint: '\u{f805}',
    },
    MaterialSymbol {
        name: "stethoscope_arrow",
        codepoint: '\u{f807}',
    },
    MaterialSymbol {
        name: "stethoscope_check",
        codepoint: '\u{f806}',
    },
    MaterialSymbol {
        name: "sticker",
        codepoint: '\u{e707}',
    },
    MaterialSymbol {
        name: "sticker_add",
        codepoint: '\u{eec2}',
    },
    MaterialSymbol {
        name: "sticky_note",
        codepoint: '\u{e9e8}',
    },
    MaterialSymbol {
        name: "sticky_note_2",
        codepoint: '\u{f1fc}',
    },
    MaterialSymbol {
        name: "stock_media",
        codepoint: '\u{f570}',
    },
    MaterialSymbol {
        name: "stockpot",
        codepoint: '\u{f545}',
    },
    MaterialSymbol {
        name: "stop",
        codepoint: '\u{e047}',
    },
    MaterialSymbol {
        name: "stop_circle",
        codepoint: '\u{ef71}',
    },
    MaterialSymbol {
        name: "stop_screen_share",
        codepoint: '\u{e0e3}',
    },
    MaterialSymbol {
        name: "storage",
        codepoint: '\u{e1db}',
    },
    MaterialSymbol {
        name: "store",
        codepoint: '\u{e8d1}',
    },
    MaterialSymbol {
        name: "store_mall_directory",
        codepoint: '\u{e8d1}',
    },
    MaterialSymbol {
        name: "storefront",
        codepoint: '\u{ea12}',
    },
    MaterialSymbol {
        name: "storm",
        codepoint: '\u{f070}',
    },
    MaterialSymbol {
        name: "straight",
        codepoint: '\u{eb95}',
    },
    MaterialSymbol {
        name: "straighten",
        codepoint: '\u{e41c}',
    },
    MaterialSymbol {
        name: "strategy",
        codepoint: '\u{f5df}',
    },
    MaterialSymbol {
        name: "stream",
        codepoint: '\u{e9e9}',
    },
    MaterialSymbol {
        name: "stream_apps",
        codepoint: '\u{f79f}',
    },
    MaterialSymbol {
        name: "streetview",
        codepoint: '\u{e56e}',
    },
    MaterialSymbol {
        name: "stress_management",
        codepoint: '\u{f6d9}',
    },
    MaterialSymbol {
        name: "strikethrough_s",
        codepoint: '\u{e257}',
    },
    MaterialSymbol {
        name: "stroke_full",
        codepoint: '\u{f749}',
    },
    MaterialSymbol {
        name: "stroke_partial",
        codepoint: '\u{f748}',
    },
    MaterialSymbol {
        name: "stroller",
        codepoint: '\u{f1ae}',
    },
    MaterialSymbol {
        name: "style",
        codepoint: '\u{e41d}',
    },
    MaterialSymbol {
        name: "styler",
        codepoint: '\u{e273}',
    },
    MaterialSymbol {
        name: "stylus",
        codepoint: '\u{f604}',
    },
    MaterialSymbol {
        name: "stylus_brush",
        codepoint: '\u{f366}',
    },
    MaterialSymbol {
        name: "stylus_fountain_pen",
        codepoint: '\u{f365}',
    },
    MaterialSymbol {
        name: "stylus_highlighter",
        codepoint: '\u{f364}',
    },
    MaterialSymbol {
        name: "stylus_laser_pointer",
        codepoint: '\u{f747}',
    },
    MaterialSymbol {
        name: "stylus_note",
        codepoint: '\u{f603}',
    },
    MaterialSymbol {
        name: "stylus_pen",
        codepoint: '\u{f363}',
    },
    MaterialSymbol {
        name: "stylus_pencil",
        codepoint: '\u{f362}',
    },
    MaterialSymbol {
        name: "subdirectory_arrow_left",
        codepoint: '\u{e5d9}',
    },
    MaterialSymbol {
        name: "subdirectory_arrow_right",
        codepoint: '\u{e5da}',
    },
    MaterialSymbol {
        name: "subheader",
        codepoint: '\u{e9ea}',
    },
    MaterialSymbol {
        name: "subject",
        codepoint: '\u{e8d2}',
    },
    MaterialSymbol {
        name: "subscript",
        codepoint: '\u{f111}',
    },
    MaterialSymbol {
        name: "subscriptions",
        codepoint: '\u{e064}',
    },
    MaterialSymbol {
        name: "subtitles",
        codepoint: '\u{e048}',
    },
    MaterialSymbol {
        name: "subtitles_gear",
        codepoint: '\u{f355}',
    },
    MaterialSymbol {
        name: "subtitles_off",
        codepoint: '\u{ef72}',
    },
    MaterialSymbol {
        name: "subway",
        codepoint: '\u{e56f}',
    },
    MaterialSymbol {
        name: "subway_walk",
        codepoint: '\u{f287}',
    },
    MaterialSymbol {
        name: "subwoofer",
        codepoint: '\u{fff70}',
    },
    MaterialSymbol {
        name: "summarize",
        codepoint: '\u{f071}',
    },
    MaterialSymbol {
        name: "sunny",
        codepoint: '\u{e81a}',
    },
    MaterialSymbol {
        name: "sunny_snowing",
        codepoint: '\u{e819}',
    },
    MaterialSymbol {
        name: "superscript",
        codepoint: '\u{f112}',
    },
    MaterialSymbol {
        name: "supervised_user_circle",
        codepoint: '\u{e939}',
    },
    MaterialSymbol {
        name: "supervised_user_circle_off",
        codepoint: '\u{f60e}',
    },
    MaterialSymbol {
        name: "supervisor_account",
        codepoint: '\u{e8d3}',
    },
    MaterialSymbol {
        name: "support",
        codepoint: '\u{ef73}',
    },
    MaterialSymbol {
        name: "support_agent",
        codepoint: '\u{f0e2}',
    },
    MaterialSymbol {
        name: "surfing",
        codepoint: '\u{e515}',
    },
    MaterialSymbol {
        name: "surgical",
        codepoint: '\u{e131}',
    },
    MaterialSymbol {
        name: "surround_sound",
        codepoint: '\u{e049}',
    },
    MaterialSymbol {
        name: "swap_calls",
        codepoint: '\u{e0d7}',
    },
    MaterialSymbol {
        name: "swap_driving_apps",
        codepoint: '\u{e69e}',
    },
    MaterialSymbol {
        name: "swap_driving_apps_wheel",
        codepoint: '\u{e69f}',
    },
    MaterialSymbol {
        name: "swap_horiz",
        codepoint: '\u{e8d4}',
    },
    MaterialSymbol {
        name: "swap_horizontal_circle",
        codepoint: '\u{e933}',
    },
    MaterialSymbol {
        name: "swap_vert",
        codepoint: '\u{e8d5}',
    },
    MaterialSymbol {
        name: "swap_vertical_circle",
        codepoint: '\u{e8d6}',
    },
    MaterialSymbol {
        name: "sweep",
        codepoint: '\u{e6ac}',
    },
    MaterialSymbol {
        name: "swipe",
        codepoint: '\u{e9ec}',
    },
    MaterialSymbol {
        name: "swipe_down",
        codepoint: '\u{eb53}',
    },
    MaterialSymbol {
        name: "swipe_down_alt",
        codepoint: '\u{eb30}',
    },
    MaterialSymbol {
        name: "swipe_left",
        codepoint: '\u{eb59}',
    },
    MaterialSymbol {
        name: "swipe_left_2",
        codepoint: '\u{fff94}',
    },
    MaterialSymbol {
        name: "swipe_left_alt",
        codepoint: '\u{eb33}',
    },
    MaterialSymbol {
        name: "swipe_right",
        codepoint: '\u{eb52}',
    },
    MaterialSymbol {
        name: "swipe_right_2",
        codepoint: '\u{fff93}',
    },
    MaterialSymbol {
        name: "swipe_right_alt",
        codepoint: '\u{eb56}',
    },
    MaterialSymbol {
        name: "swipe_up",
        codepoint: '\u{eb2e}',
    },
    MaterialSymbol {
        name: "swipe_up_alt",
        codepoint: '\u{eb35}',
    },
    MaterialSymbol {
        name: "swipe_vertical",
        codepoint: '\u{eb51}',
    },
    MaterialSymbol {
        name: "switch",
        codepoint: '\u{e1f4}',
    },
    MaterialSymbol {
        name: "switch_access",
        codepoint: '\u{f6fd}',
    },
    MaterialSymbol {
        name: "switch_access_2",
        codepoint: '\u{f506}',
    },
    MaterialSymbol {
        name: "switch_access_3",
        codepoint: '\u{f34d}',
    },
    MaterialSymbol {
        name: "switch_access_shortcut",
        codepoint: '\u{e7e1}',
    },
    MaterialSymbol {
        name: "switch_access_shortcut_add",
        codepoint: '\u{e7e2}',
    },
    MaterialSymbol {
        name: "switch_account",
        codepoint: '\u{e9ed}',
    },
    MaterialSymbol {
        name: "switch_camera",
        codepoint: '\u{e41e}',
    },
    MaterialSymbol {
        name: "switch_left",
        codepoint: '\u{f1d1}',
    },
    MaterialSymbol {
        name: "switch_off",
        codepoint: '\u{fff6f}',
    },
    MaterialSymbol {
        name: "switch_right",
        codepoint: '\u{f1d2}',
    },
    MaterialSymbol {
        name: "switch_video",
        codepoint: '\u{e41f}',
    },
    MaterialSymbol {
        name: "switches",
        codepoint: '\u{e733}',
    },
    MaterialSymbol {
        name: "sword_rose",
        codepoint: '\u{f5de}',
    },
    MaterialSymbol {
        name: "swords",
        codepoint: '\u{f889}',
    },
    MaterialSymbol {
        name: "symptoms",
        codepoint: '\u{e132}',
    },
    MaterialSymbol {
        name: "synagogue",
        codepoint: '\u{eab0}',
    },
    MaterialSymbol {
        name: "sync",
        codepoint: '\u{e627}',
    },
    MaterialSymbol {
        name: "sync_alt",
        codepoint: '\u{ea18}',
    },
    MaterialSymbol {
        name: "sync_arrow_down",
        codepoint: '\u{f37c}',
    },
    MaterialSymbol {
        name: "sync_arrow_up",
        codepoint: '\u{f37b}',
    },
    MaterialSymbol {
        name: "sync_desktop",
        codepoint: '\u{f41a}',
    },
    MaterialSymbol {
        name: "sync_disabled",
        codepoint: '\u{e628}',
    },
    MaterialSymbol {
        name: "sync_lock",
        codepoint: '\u{eaee}',
    },
    MaterialSymbol {
        name: "sync_problem",
        codepoint: '\u{e629}',
    },
    MaterialSymbol {
        name: "sync_saved_locally",
        codepoint: '\u{f820}',
    },
    MaterialSymbol {
        name: "sync_saved_locally_off",
        codepoint: '\u{f264}',
    },
    MaterialSymbol {
        name: "syringe",
        codepoint: '\u{e133}',
    },
    MaterialSymbol {
        name: "system_security_update",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "system_security_update_good",
        codepoint: '\u{f073}',
    },
    MaterialSymbol {
        name: "system_security_update_warning",
        codepoint: '\u{f2d3}',
    },
    MaterialSymbol {
        name: "system_update",
        codepoint: '\u{f2cd}',
    },
    MaterialSymbol {
        name: "system_update_alt",
        codepoint: '\u{e8d7}',
    },
    MaterialSymbol {
        name: "tab",
        codepoint: '\u{e8d8}',
    },
    MaterialSymbol {
        name: "tab_close",
        codepoint: '\u{f745}',
    },
    MaterialSymbol {
        name: "tab_close_inactive",
        codepoint: '\u{f3d0}',
    },
    MaterialSymbol {
        name: "tab_close_right",
        codepoint: '\u{f746}',
    },
    MaterialSymbol {
        name: "tab_duplicate",
        codepoint: '\u{f744}',
    },
    MaterialSymbol {
        name: "tab_group",
        codepoint: '\u{f743}',
    },
    MaterialSymbol {
        name: "tab_inactive",
        codepoint: '\u{f43b}',
    },
    MaterialSymbol {
        name: "tab_move",
        codepoint: '\u{f742}',
    },
    MaterialSymbol {
        name: "tab_new_right",
        codepoint: '\u{f741}',
    },
    MaterialSymbol {
        name: "tab_recent",
        codepoint: '\u{f740}',
    },
    MaterialSymbol {
        name: "tab_search",
        codepoint: '\u{f2f2}',
    },
    MaterialSymbol {
        name: "tab_unselected",
        codepoint: '\u{e8d9}',
    },
    MaterialSymbol {
        name: "table",
        codepoint: '\u{f191}',
    },
    MaterialSymbol {
        name: "table_bar",
        codepoint: '\u{ead2}',
    },
    MaterialSymbol {
        name: "table_chart",
        codepoint: '\u{e265}',
    },
    MaterialSymbol {
        name: "table_chart_view",
        codepoint: '\u{f6ef}',
    },
    MaterialSymbol {
        name: "table_convert",
        codepoint: '\u{f3c7}',
    },
    MaterialSymbol {
        name: "table_edit",
        codepoint: '\u{f3c6}',
    },
    MaterialSymbol {
        name: "table_eye",
        codepoint: '\u{f466}',
    },
    MaterialSymbol {
        name: "table_lamp",
        codepoint: '\u{e1f2}',
    },
    MaterialSymbol {
        name: "table_large",
        codepoint: '\u{f299}',
    },
    MaterialSymbol {
        name: "table_restaurant",
        codepoint: '\u{eac6}',
    },
    MaterialSymbol {
        name: "table_rows",
        codepoint: '\u{f101}',
    },
    MaterialSymbol {
        name: "table_rows_narrow",
        codepoint: '\u{f73f}',
    },
    MaterialSymbol {
        name: "table_sign",
        codepoint: '\u{ef2c}',
    },
    MaterialSymbol {
        name: "table_view",
        codepoint: '\u{f1be}',
    },
    MaterialSymbol {
        name: "tablet",
        codepoint: '\u{e32f}',
    },
    MaterialSymbol {
        name: "tablet_android",
        codepoint: '\u{e330}',
    },
    MaterialSymbol {
        name: "tablet_camera",
        codepoint: '\u{f44d}',
    },
    MaterialSymbol {
        name: "tablet_mac",
        codepoint: '\u{e331}',
    },
    MaterialSymbol {
        name: "tabs",
        codepoint: '\u{e9ee}',
    },
    MaterialSymbol {
        name: "tactic",
        codepoint: '\u{f564}',
    },
    MaterialSymbol {
        name: "tag",
        codepoint: '\u{e9ef}',
    },
    MaterialSymbol {
        name: "tag_faces",
        codepoint: '\u{ea22}',
    },
    MaterialSymbol {
        name: "takeout_dining",
        codepoint: '\u{ea74}',
    },
    MaterialSymbol {
        name: "takeout_dining_2",
        codepoint: '\u{ef34}',
    },
    MaterialSymbol {
        name: "tamper_detection_off",
        codepoint: '\u{e82e}',
    },
    MaterialSymbol {
        name: "tamper_detection_on",
        codepoint: '\u{f8c8}',
    },
    MaterialSymbol {
        name: "tap_and_play",
        codepoint: '\u{f2cc}',
    },
    MaterialSymbol {
        name: "tapas",
        codepoint: '\u{f1e9}',
    },
    MaterialSymbol {
        name: "target",
        codepoint: '\u{e719}',
    },
    MaterialSymbol {
        name: "target_check",
        codepoint: '\u{ffeb3}',
    },
    MaterialSymbol {
        name: "task",
        codepoint: '\u{f075}',
    },
    MaterialSymbol {
        name: "task_alt",
        codepoint: '\u{e2e6}',
    },
    MaterialSymbol {
        name: "tatami_seat",
        codepoint: '\u{ef33}',
    },
    MaterialSymbol {
        name: "taunt",
        codepoint: '\u{f69f}',
    },
    MaterialSymbol {
        name: "taxi_alert",
        codepoint: '\u{ef74}',
    },
    MaterialSymbol {
        name: "team_dashboard",
        codepoint: '\u{e013}',
    },
    MaterialSymbol {
        name: "temp_preferences_custom",
        codepoint: '\u{f8c9}',
    },
    MaterialSymbol {
        name: "temp_preferences_eco",
        codepoint: '\u{f8ca}',
    },
    MaterialSymbol {
        name: "temple_buddhist",
        codepoint: '\u{eab3}',
    },
    MaterialSymbol {
        name: "temple_hindu",
        codepoint: '\u{eaaf}',
    },
    MaterialSymbol {
        name: "tenancy",
        codepoint: '\u{f0e3}',
    },
    MaterialSymbol {
        name: "terminal",
        codepoint: '\u{eb8e}',
    },
    MaterialSymbol {
        name: "terminal_2",
        codepoint: '\u{fff8e}',
    },
    MaterialSymbol {
        name: "terminal_add",
        codepoint: '\u{ffed3}',
    },
    MaterialSymbol {
        name: "terrain",
        codepoint: '\u{e564}',
    },
    MaterialSymbol {
        name: "text_ad",
        codepoint: '\u{e728}',
    },
    MaterialSymbol {
        name: "text_ad_off",
        codepoint: '\u{fff92}',
    },
    MaterialSymbol {
        name: "text_compare",
        codepoint: '\u{f3c5}',
    },
    MaterialSymbol {
        name: "text_decrease",
        codepoint: '\u{eadd}',
    },
    MaterialSymbol {
        name: "text_fields",
        codepoint: '\u{e262}',
    },
    MaterialSymbol {
        name: "text_fields_alt",
        codepoint: '\u{e9f1}',
    },
    MaterialSymbol {
        name: "text_format",
        codepoint: '\u{e165}',
    },
    MaterialSymbol {
        name: "text_increase",
        codepoint: '\u{eae2}',
    },
    MaterialSymbol {
        name: "text_rotate_up",
        codepoint: '\u{e93a}',
    },
    MaterialSymbol {
        name: "text_rotate_vertical",
        codepoint: '\u{e93b}',
    },
    MaterialSymbol {
        name: "text_rotation_angledown",
        codepoint: '\u{e93c}',
    },
    MaterialSymbol {
        name: "text_rotation_angleup",
        codepoint: '\u{e93d}',
    },
    MaterialSymbol {
        name: "text_rotation_down",
        codepoint: '\u{e93e}',
    },
    MaterialSymbol {
        name: "text_rotation_none",
        codepoint: '\u{e93f}',
    },
    MaterialSymbol {
        name: "text_select_end",
        codepoint: '\u{f73e}',
    },
    MaterialSymbol {
        name: "text_select_jump_to_beginning",
        codepoint: '\u{f73d}',
    },
    MaterialSymbol {
        name: "text_select_jump_to_end",
        codepoint: '\u{f73c}',
    },
    MaterialSymbol {
        name: "text_select_move_back_character",
        codepoint: '\u{f73b}',
    },
    MaterialSymbol {
        name: "text_select_move_back_word",
        codepoint: '\u{f73a}',
    },
    MaterialSymbol {
        name: "text_select_move_down",
        codepoint: '\u{f739}',
    },
    MaterialSymbol {
        name: "text_select_move_forward_character",
        codepoint: '\u{f738}',
    },
    MaterialSymbol {
        name: "text_select_move_forward_word",
        codepoint: '\u{f737}',
    },
    MaterialSymbol {
        name: "text_select_move_up",
        codepoint: '\u{f736}',
    },
    MaterialSymbol {
        name: "text_select_start",
        codepoint: '\u{f735}',
    },
    MaterialSymbol {
        name: "text_snippet",
        codepoint: '\u{f1c6}',
    },
    MaterialSymbol {
        name: "text_to_speech",
        codepoint: '\u{f1bc}',
    },
    MaterialSymbol {
        name: "text_up",
        codepoint: '\u{f49e}',
    },
    MaterialSymbol {
        name: "textsms",
        codepoint: '\u{e625}',
    },
    MaterialSymbol {
        name: "texture",
        codepoint: '\u{e421}',
    },
    MaterialSymbol {
        name: "texture_add",
        codepoint: '\u{f57c}',
    },
    MaterialSymbol {
        name: "texture_minus",
        codepoint: '\u{f57b}',
    },
    MaterialSymbol {
        name: "theater_comedy",
        codepoint: '\u{ea66}',
    },
    MaterialSymbol {
        name: "theaters",
        codepoint: '\u{e8da}',
    },
    MaterialSymbol {
        name: "thermometer",
        codepoint: '\u{e846}',
    },
    MaterialSymbol {
        name: "thermometer_add",
        codepoint: '\u{f582}',
    },
    MaterialSymbol {
        name: "thermometer_alert",
        codepoint: '\u{ffffb}',
    },
    MaterialSymbol {
        name: "thermometer_gain",
        codepoint: '\u{f6d8}',
    },
    MaterialSymbol {
        name: "thermometer_loss",
        codepoint: '\u{f6d7}',
    },
    MaterialSymbol {
        name: "thermometer_minus",
        codepoint: '\u{f581}',
    },
    MaterialSymbol {
        name: "thermostat",
        codepoint: '\u{f076}',
    },
    MaterialSymbol {
        name: "thermostat_arrow_down",
        codepoint: '\u{f37a}',
    },
    MaterialSymbol {
        name: "thermostat_arrow_up",
        codepoint: '\u{f379}',
    },
    MaterialSymbol {
        name: "thermostat_auto",
        codepoint: '\u{f077}',
    },
    MaterialSymbol {
        name: "thermostat_carbon",
        codepoint: '\u{f178}',
    },
    MaterialSymbol {
        name: "things_to_do",
        codepoint: '\u{eb2a}',
    },
    MaterialSymbol {
        name: "thread_unread",
        codepoint: '\u{f4f9}',
    },
    MaterialSymbol {
        name: "threat_intelligence",
        codepoint: '\u{eaed}',
    },
    MaterialSymbol {
        name: "thumb_down",
        codepoint: '\u{f578}',
    },
    MaterialSymbol {
        name: "thumb_down_alt",
        codepoint: '\u{f578}',
    },
    MaterialSymbol {
        name: "thumb_down_filled",
        codepoint: '\u{f578}',
    },
    MaterialSymbol {
        name: "thumb_down_off",
        codepoint: '\u{f578}',
    },
    MaterialSymbol {
        name: "thumb_down_off_alt",
        codepoint: '\u{f578}',
    },
    MaterialSymbol {
        name: "thumb_up",
        codepoint: '\u{f577}',
    },
    MaterialSymbol {
        name: "thumb_up_alt",
        codepoint: '\u{f577}',
    },
    MaterialSymbol {
        name: "thumb_up_filled",
        codepoint: '\u{f577}',
    },
    MaterialSymbol {
        name: "thumb_up_off",
        codepoint: '\u{f577}',
    },
    MaterialSymbol {
        name: "thumb_up_off_alt",
        codepoint: '\u{f577}',
    },
    MaterialSymbol {
        name: "thumbnail_bar",
        codepoint: '\u{f734}',
    },
    MaterialSymbol {
        name: "thumbs_up_double",
        codepoint: '\u{eefc}',
    },
    MaterialSymbol {
        name: "thumbs_up_down",
        codepoint: '\u{e8dd}',
    },
    MaterialSymbol {
        name: "thunderstorm",
        codepoint: '\u{ebdb}',
    },
    MaterialSymbol {
        name: "tibia",
        codepoint: '\u{f89b}',
    },
    MaterialSymbol {
        name: "tibia_alt",
        codepoint: '\u{f89c}',
    },
    MaterialSymbol {
        name: "tile_large",
        codepoint: '\u{f3c3}',
    },
    MaterialSymbol {
        name: "tile_medium",
        codepoint: '\u{f3c2}',
    },
    MaterialSymbol {
        name: "tile_small",
        codepoint: '\u{f3c1}',
    },
    MaterialSymbol {
        name: "tilt_arrow_down",
        codepoint: '\u{fff26}',
    },
    MaterialSymbol {
        name: "tilt_arrow_up",
        codepoint: '\u{fff25}',
    },
    MaterialSymbol {
        name: "time_auto",
        codepoint: '\u{f0e4}',
    },
    MaterialSymbol {
        name: "time_to_leave",
        codepoint: '\u{eff7}',
    },
    MaterialSymbol {
        name: "timelapse",
        codepoint: '\u{e422}',
    },
    MaterialSymbol {
        name: "timeline",
        codepoint: '\u{e922}',
    },
    MaterialSymbol {
        name: "timer",
        codepoint: '\u{e425}',
    },
    MaterialSymbol {
        name: "timer_1",
        codepoint: '\u{f2af}',
    },
    MaterialSymbol {
        name: "timer_10",
        codepoint: '\u{e423}',
    },
    MaterialSymbol {
        name: "timer_10_alt_1",
        codepoint: '\u{efbf}',
    },
    MaterialSymbol {
        name: "timer_10_select",
        codepoint: '\u{f07a}',
    },
    MaterialSymbol {
        name: "timer_2",
        codepoint: '\u{f2ae}',
    },
    MaterialSymbol {
        name: "timer_3",
        codepoint: '\u{e424}',
    },
    MaterialSymbol {
        name: "timer_3_alt_1",
        codepoint: '\u{efc0}',
    },
    MaterialSymbol {
        name: "timer_3_select",
        codepoint: '\u{f07b}',
    },
    MaterialSymbol {
        name: "timer_5",
        codepoint: '\u{f4b1}',
    },
    MaterialSymbol {
        name: "timer_5_shutter",
        codepoint: '\u{f4b2}',
    },
    MaterialSymbol {
        name: "timer_arrow_down",
        codepoint: '\u{f378}',
    },
    MaterialSymbol {
        name: "timer_arrow_up",
        codepoint: '\u{f377}',
    },
    MaterialSymbol {
        name: "timer_off",
        codepoint: '\u{e426}',
    },
    MaterialSymbol {
        name: "timer_pause",
        codepoint: '\u{f4bb}',
    },
    MaterialSymbol {
        name: "timer_play",
        codepoint: '\u{f4ba}',
    },
    MaterialSymbol {
        name: "tips_and_updates",
        codepoint: '\u{e79a}',
    },
    MaterialSymbol {
        name: "tire_repair",
        codepoint: '\u{ebc8}',
    },
    MaterialSymbol {
        name: "title",
        codepoint: '\u{e264}',
    },
    MaterialSymbol {
        name: "titlecase",
        codepoint: '\u{f489}',
    },
    MaterialSymbol {
        name: "toast",
        codepoint: '\u{efc1}',
    },
    MaterialSymbol {
        name: "toc",
        codepoint: '\u{e8de}',
    },
    MaterialSymbol {
        name: "today",
        codepoint: '\u{e8df}',
    },
    MaterialSymbol {
        name: "toggle_off",
        codepoint: '\u{e9f5}',
    },
    MaterialSymbol {
        name: "toggle_on",
        codepoint: '\u{e9f6}',
    },
    MaterialSymbol {
        name: "token",
        codepoint: '\u{ea25}',
    },
    MaterialSymbol {
        name: "toll",
        codepoint: '\u{e8e0}',
    },
    MaterialSymbol {
        name: "tonality",
        codepoint: '\u{e427}',
    },
    MaterialSymbol {
        name: "tonality_2",
        codepoint: '\u{f2b4}',
    },
    MaterialSymbol {
        name: "toolbar",
        codepoint: '\u{e9f7}',
    },
    MaterialSymbol {
        name: "tools_flat_head",
        codepoint: '\u{f8cb}',
    },
    MaterialSymbol {
        name: "tools_installation_kit",
        codepoint: '\u{e2ab}',
    },
    MaterialSymbol {
        name: "tools_ladder",
        codepoint: '\u{e2cb}',
    },
    MaterialSymbol {
        name: "tools_level",
        codepoint: '\u{e77b}',
    },
    MaterialSymbol {
        name: "tools_phillips",
        codepoint: '\u{f8cc}',
    },
    MaterialSymbol {
        name: "tools_pliers_wire_stripper",
        codepoint: '\u{e2aa}',
    },
    MaterialSymbol {
        name: "tools_power_drill",
        codepoint: '\u{e1e9}',
    },
    MaterialSymbol {
        name: "tools_wrench",
        codepoint: '\u{f8cd}',
    },
    MaterialSymbol {
        name: "tooltip",
        codepoint: '\u{e9f8}',
    },
    MaterialSymbol {
        name: "tooltip_2",
        codepoint: '\u{f3ed}',
    },
    MaterialSymbol {
        name: "top_panel_close",
        codepoint: '\u{f733}',
    },
    MaterialSymbol {
        name: "top_panel_open",
        codepoint: '\u{f732}',
    },
    MaterialSymbol {
        name: "topic",
        codepoint: '\u{f1c8}',
    },
    MaterialSymbol {
        name: "tornado",
        codepoint: '\u{e199}',
    },
    MaterialSymbol {
        name: "total_dissolved_solids",
        codepoint: '\u{f877}',
    },
    MaterialSymbol {
        name: "touch_app",
        codepoint: '\u{e913}',
    },
    MaterialSymbol {
        name: "touch_double",
        codepoint: '\u{f38b}',
    },
    MaterialSymbol {
        name: "touch_double_2",
        codepoint: '\u{fff35}',
    },
    MaterialSymbol {
        name: "touch_long",
        codepoint: '\u{f38a}',
    },
    MaterialSymbol {
        name: "touch_triple",
        codepoint: '\u{f389}',
    },
    MaterialSymbol {
        name: "touchpad_mouse",
        codepoint: '\u{f687}',
    },
    MaterialSymbol {
        name: "touchpad_mouse_off",
        codepoint: '\u{f4e6}',
    },
    MaterialSymbol {
        name: "tour",
        codepoint: '\u{ef75}',
    },
    MaterialSymbol {
        name: "toys",
        codepoint: '\u{e332}',
    },
    MaterialSymbol {
        name: "toys_and_games",
        codepoint: '\u{efc2}',
    },
    MaterialSymbol {
        name: "toys_fan",
        codepoint: '\u{f887}',
    },
    MaterialSymbol {
        name: "track_changes",
        codepoint: '\u{e8e1}',
    },
    MaterialSymbol {
        name: "trackpad_input",
        codepoint: '\u{f4c7}',
    },
    MaterialSymbol {
        name: "trackpad_input_2",
        codepoint: '\u{f409}',
    },
    MaterialSymbol {
        name: "trackpad_input_3",
        codepoint: '\u{f408}',
    },
    MaterialSymbol {
        name: "traffic",
        codepoint: '\u{e565}',
    },
    MaterialSymbol {
        name: "traffic_jam",
        codepoint: '\u{f46f}',
    },
    MaterialSymbol {
        name: "trail_length",
        codepoint: '\u{eb5e}',
    },
    MaterialSymbol {
        name: "trail_length_medium",
        codepoint: '\u{eb63}',
    },
    MaterialSymbol {
        name: "trail_length_short",
        codepoint: '\u{eb6d}',
    },
    MaterialSymbol {
        name: "train",
        codepoint: '\u{e570}',
    },
    MaterialSymbol {
        name: "tram",
        codepoint: '\u{e571}',
    },
    MaterialSymbol {
        name: "transcribe",
        codepoint: '\u{f8ec}',
    },
    MaterialSymbol {
        name: "transfer_within_a_station",
        codepoint: '\u{e572}',
    },
    MaterialSymbol {
        name: "transform",
        codepoint: '\u{e428}',
    },
    MaterialSymbol {
        name: "transgender",
        codepoint: '\u{e58d}',
    },
    MaterialSymbol {
        name: "transit_enterexit",
        codepoint: '\u{e579}',
    },
    MaterialSymbol {
        name: "transit_ticket",
        codepoint: '\u{f3f1}',
    },
    MaterialSymbol {
        name: "transition_chop",
        codepoint: '\u{f50e}',
    },
    MaterialSymbol {
        name: "transition_dissolve",
        codepoint: '\u{f50d}',
    },
    MaterialSymbol {
        name: "transition_fade",
        codepoint: '\u{f50c}',
    },
    MaterialSymbol {
        name: "transition_push",
        codepoint: '\u{f50b}',
    },
    MaterialSymbol {
        name: "transition_slide",
        codepoint: '\u{f50a}',
    },
    MaterialSymbol {
        name: "translate",
        codepoint: '\u{e8e2}',
    },
    MaterialSymbol {
        name: "translate_indic",
        codepoint: '\u{f263}',
    },
    MaterialSymbol {
        name: "transportation",
        codepoint: '\u{e21d}',
    },
    MaterialSymbol {
        name: "travel",
        codepoint: '\u{ef93}',
    },
    MaterialSymbol {
        name: "travel_explore",
        codepoint: '\u{e2db}',
    },
    MaterialSymbol {
        name: "travel_luggage_and_bags",
        codepoint: '\u{efc3}',
    },
    MaterialSymbol {
        name: "trending_down",
        codepoint: '\u{e8e3}',
    },
    MaterialSymbol {
        name: "trending_flat",
        codepoint: '\u{e8e4}',
    },
    MaterialSymbol {
        name: "trending_up",
        codepoint: '\u{e8e5}',
    },
    MaterialSymbol {
        name: "triangle_circle",
        codepoint: '\u{eec6}',
    },
    MaterialSymbol {
        name: "trip",
        codepoint: '\u{e6fb}',
    },
    MaterialSymbol {
        name: "trip_origin",
        codepoint: '\u{e57b}',
    },
    MaterialSymbol {
        name: "trolley",
        codepoint: '\u{f86b}',
    },
    MaterialSymbol {
        name: "trolley_cable_car",
        codepoint: '\u{f46e}',
    },
    MaterialSymbol {
        name: "trophy",
        codepoint: '\u{ea23}',
    },
    MaterialSymbol {
        name: "troubleshoot",
        codepoint: '\u{e1d2}',
    },
    MaterialSymbol {
        name: "try",
        codepoint: '\u{f07c}',
    },
    MaterialSymbol {
        name: "tsunami",
        codepoint: '\u{ebd8}',
    },
    MaterialSymbol {
        name: "tsv",
        codepoint: '\u{e6d6}',
    },
    MaterialSymbol {
        name: "tty",
        codepoint: '\u{f1aa}',
    },
    MaterialSymbol {
        name: "tune",
        codepoint: '\u{e429}',
    },
    MaterialSymbol {
        name: "tungsten",
        codepoint: '\u{f07d}',
    },
    MaterialSymbol {
        name: "turn_left",
        codepoint: '\u{eba6}',
    },
    MaterialSymbol {
        name: "turn_right",
        codepoint: '\u{ebab}',
    },
    MaterialSymbol {
        name: "turn_sharp_left",
        codepoint: '\u{eba7}',
    },
    MaterialSymbol {
        name: "turn_sharp_right",
        codepoint: '\u{ebaa}',
    },
    MaterialSymbol {
        name: "turn_slight_left",
        codepoint: '\u{eba4}',
    },
    MaterialSymbol {
        name: "turn_slight_right",
        codepoint: '\u{eb9a}',
    },
    MaterialSymbol {
        name: "turned_in",
        codepoint: '\u{e8e7}',
    },
    MaterialSymbol {
        name: "turned_in_not",
        codepoint: '\u{e8e7}',
    },
    MaterialSymbol {
        name: "tv",
        codepoint: '\u{e63b}',
    },
    MaterialSymbol {
        name: "tv_displays",
        codepoint: '\u{f3ec}',
    },
    MaterialSymbol {
        name: "tv_gen",
        codepoint: '\u{e830}',
    },
    MaterialSymbol {
        name: "tv_guide",
        codepoint: '\u{e1dc}',
    },
    MaterialSymbol {
        name: "tv_next",
        codepoint: '\u{f3eb}',
    },
    MaterialSymbol {
        name: "tv_off",
        codepoint: '\u{e647}',
    },
    MaterialSymbol {
        name: "tv_options_edit_channels",
        codepoint: '\u{e1dd}',
    },
    MaterialSymbol {
        name: "tv_options_input_settings",
        codepoint: '\u{e1de}',
    },
    MaterialSymbol {
        name: "tv_remote",
        codepoint: '\u{f5d9}',
    },
    MaterialSymbol {
        name: "tv_signin",
        codepoint: '\u{e71b}',
    },
    MaterialSymbol {
        name: "tv_with_assistant",
        codepoint: '\u{e785}',
    },
    MaterialSymbol {
        name: "two_pager",
        codepoint: '\u{f51f}',
    },
    MaterialSymbol {
        name: "two_pager_store",
        codepoint: '\u{f3c4}',
    },
    MaterialSymbol {
        name: "two_wheeler",
        codepoint: '\u{e9f9}',
    },
    MaterialSymbol {
        name: "type_specimen",
        codepoint: '\u{f8f0}',
    },
    MaterialSymbol {
        name: "u_turn_left",
        codepoint: '\u{eba1}',
    },
    MaterialSymbol {
        name: "u_turn_right",
        codepoint: '\u{eba2}',
    },
    MaterialSymbol {
        name: "udon",
        codepoint: '\u{ef32}',
    },
    MaterialSymbol {
        name: "ulna_radius",
        codepoint: '\u{f89d}',
    },
    MaterialSymbol {
        name: "ulna_radius_alt",
        codepoint: '\u{f89e}',
    },
    MaterialSymbol {
        name: "umbrella",
        codepoint: '\u{f1ad}',
    },
    MaterialSymbol {
        name: "unarchive",
        codepoint: '\u{e169}',
    },
    MaterialSymbol {
        name: "undereye",
        codepoint: '\u{eeb1}',
    },
    MaterialSymbol {
        name: "undo",
        codepoint: '\u{e166}',
    },
    MaterialSymbol {
        name: "unfold_less",
        codepoint: '\u{e5d6}',
    },
    MaterialSymbol {
        name: "unfold_less_double",
        codepoint: '\u{f8cf}',
    },
    MaterialSymbol {
        name: "unfold_more",
        codepoint: '\u{e5d7}',
    },
    MaterialSymbol {
        name: "unfold_more_double",
        codepoint: '\u{f8d0}',
    },
    MaterialSymbol {
        name: "ungroup",
        codepoint: '\u{f731}',
    },
    MaterialSymbol {
        name: "universal_currency",
        codepoint: '\u{e9fa}',
    },
    MaterialSymbol {
        name: "universal_currency_alt",
        codepoint: '\u{e734}',
    },
    MaterialSymbol {
        name: "universal_local",
        codepoint: '\u{e9fb}',
    },
    MaterialSymbol {
        name: "unknown_2",
        codepoint: '\u{f49f}',
    },
    MaterialSymbol {
        name: "unknown_5",
        codepoint: '\u{e6a5}',
    },
    MaterialSymbol {
        name: "unknown_7",
        codepoint: '\u{f49e}',
    },
    MaterialSymbol {
        name: "unknown_document",
        codepoint: '\u{f804}',
    },
    MaterialSymbol {
        name: "unknown_med",
        codepoint: '\u{eabd}',
    },
    MaterialSymbol {
        name: "unlicense",
        codepoint: '\u{eb05}',
    },
    MaterialSymbol {
        name: "unpaved_road",
        codepoint: '\u{f46d}',
    },
    MaterialSymbol {
        name: "unpin",
        codepoint: '\u{e6f9}',
    },
    MaterialSymbol {
        name: "unpublished",
        codepoint: '\u{f236}',
    },
    MaterialSymbol {
        name: "unsubscribe",
        codepoint: '\u{e0eb}',
    },
    MaterialSymbol {
        name: "upcoming",
        codepoint: '\u{f07e}',
    },
    MaterialSymbol {
        name: "update",
        codepoint: '\u{e923}',
    },
    MaterialSymbol {
        name: "update_disabled",
        codepoint: '\u{e075}',
    },
    MaterialSymbol {
        name: "upgrade",
        codepoint: '\u{f0fb}',
    },
    MaterialSymbol {
        name: "upi_pay",
        codepoint: '\u{f3cf}',
    },
    MaterialSymbol {
        name: "upload",
        codepoint: '\u{f09b}',
    },
    MaterialSymbol {
        name: "upload_2",
        codepoint: '\u{f521}',
    },
    MaterialSymbol {
        name: "upload_file",
        codepoint: '\u{e9fc}',
    },
    MaterialSymbol {
        name: "uppercase",
        codepoint: '\u{f488}',
    },
    MaterialSymbol {
        name: "urology",
        codepoint: '\u{e137}',
    },
    MaterialSymbol {
        name: "usb",
        codepoint: '\u{e1e0}',
    },
    MaterialSymbol {
        name: "usb_off",
        codepoint: '\u{e4fa}',
    },
    MaterialSymbol {
        name: "user_attributes",
        codepoint: '\u{e708}',
    },
    MaterialSymbol {
        name: "vaccines",
        codepoint: '\u{e138}',
    },
    MaterialSymbol {
        name: "vacuum",
        codepoint: '\u{efc5}',
    },
    MaterialSymbol {
        name: "vacuum_2",
        codepoint: '\u{fff6d}',
    },
    MaterialSymbol {
        name: "vacuum_2_on",
        codepoint: '\u{fff6e}',
    },
    MaterialSymbol {
        name: "valve",
        codepoint: '\u{e224}',
    },
    MaterialSymbol {
        name: "vape_free",
        codepoint: '\u{ebc6}',
    },
    MaterialSymbol {
        name: "vaping_rooms",
        codepoint: '\u{ebcf}',
    },
    MaterialSymbol {
        name: "variable_add",
        codepoint: '\u{f51e}',
    },
    MaterialSymbol {
        name: "variable_insert",
        codepoint: '\u{f51d}',
    },
    MaterialSymbol {
        name: "variable_remove",
        codepoint: '\u{f51c}',
    },
    MaterialSymbol {
        name: "variables",
        codepoint: '\u{f851}',
    },
    MaterialSymbol {
        name: "ventilator",
        codepoint: '\u{e139}',
    },
    MaterialSymbol {
        name: "verified",
        codepoint: '\u{ef76}',
    },
    MaterialSymbol {
        name: "verified_off",
        codepoint: '\u{f30e}',
    },
    MaterialSymbol {
        name: "verified_user",
        codepoint: '\u{f013}',
    },
    MaterialSymbol {
        name: "vertical_align_bottom",
        codepoint: '\u{e258}',
    },
    MaterialSymbol {
        name: "vertical_align_center",
        codepoint: '\u{e259}',
    },
    MaterialSymbol {
        name: "vertical_align_top",
        codepoint: '\u{e25a}',
    },
    MaterialSymbol {
        name: "vertical_distribute",
        codepoint: '\u{e076}',
    },
    MaterialSymbol {
        name: "vertical_shades",
        codepoint: '\u{ec0e}',
    },
    MaterialSymbol {
        name: "vertical_shades_closed",
        codepoint: '\u{ec0d}',
    },
    MaterialSymbol {
        name: "vertical_split",
        codepoint: '\u{e949}',
    },
    MaterialSymbol {
        name: "vibration",
        codepoint: '\u{f2cb}',
    },
    MaterialSymbol {
        name: "video_call",
        codepoint: '\u{e070}',
    },
    MaterialSymbol {
        name: "video_camera_back",
        codepoint: '\u{f07f}',
    },
    MaterialSymbol {
        name: "video_camera_back_add",
        codepoint: '\u{f40c}',
    },
    MaterialSymbol {
        name: "video_camera_front",
        codepoint: '\u{f080}',
    },
    MaterialSymbol {
        name: "video_camera_front_off",
        codepoint: '\u{f83b}',
    },
    MaterialSymbol {
        name: "video_chat",
        codepoint: '\u{f8a0}',
    },
    MaterialSymbol {
        name: "video_file",
        codepoint: '\u{eb87}',
    },
    MaterialSymbol {
        name: "video_frame_copy",
        codepoint: '\u{fff0d}',
    },
    MaterialSymbol {
        name: "video_frame_save",
        codepoint: '\u{fff0c}',
    },
    MaterialSymbol {
        name: "video_label",
        codepoint: '\u{e071}',
    },
    MaterialSymbol {
        name: "video_library",
        codepoint: '\u{e04a}',
    },
    MaterialSymbol {
        name: "video_search",
        codepoint: '\u{efc6}',
    },
    MaterialSymbol {
        name: "video_settings",
        codepoint: '\u{ea75}',
    },
    MaterialSymbol {
        name: "video_stable",
        codepoint: '\u{f081}',
    },
    MaterialSymbol {
        name: "video_template",
        codepoint: '\u{fffd3}',
    },
    MaterialSymbol {
        name: "videocam",
        codepoint: '\u{e04b}',
    },
    MaterialSymbol {
        name: "videocam_alert",
        codepoint: '\u{f390}',
    },
    MaterialSymbol {
        name: "videocam_off",
        codepoint: '\u{e04c}',
    },
    MaterialSymbol {
        name: "videogame_asset",
        codepoint: '\u{e338}',
    },
    MaterialSymbol {
        name: "videogame_asset_off",
        codepoint: '\u{e500}',
    },
    MaterialSymbol {
        name: "view_agenda",
        codepoint: '\u{e8e9}',
    },
    MaterialSymbol {
        name: "view_apps",
        codepoint: '\u{f376}',
    },
    MaterialSymbol {
        name: "view_array",
        codepoint: '\u{e8ea}',
    },
    MaterialSymbol {
        name: "view_carousel",
        codepoint: '\u{e8eb}',
    },
    MaterialSymbol {
        name: "view_column",
        codepoint: '\u{e8ec}',
    },
    MaterialSymbol {
        name: "view_column_2",
        codepoint: '\u{f847}',
    },
    MaterialSymbol {
        name: "view_comfy",
        codepoint: '\u{e42a}',
    },
    MaterialSymbol {
        name: "view_comfy_alt",
        codepoint: '\u{eb73}',
    },
    MaterialSymbol {
        name: "view_compact",
        codepoint: '\u{e42b}',
    },
    MaterialSymbol {
        name: "view_compact_alt",
        codepoint: '\u{eb74}',
    },
    MaterialSymbol {
        name: "view_cozy",
        codepoint: '\u{eb75}',
    },
    MaterialSymbol {
        name: "view_day",
        codepoint: '\u{e8ed}',
    },
    MaterialSymbol {
        name: "view_headline",
        codepoint: '\u{e8ee}',
    },
    MaterialSymbol {
        name: "view_in_ar",
        codepoint: '\u{efc9}',
    },
    MaterialSymbol {
        name: "view_in_ar_new",
        codepoint: '\u{efc9}',
    },
    MaterialSymbol {
        name: "view_in_ar_off",
        codepoint: '\u{f61b}',
    },
    MaterialSymbol {
        name: "view_kanban",
        codepoint: '\u{eb7f}',
    },
    MaterialSymbol {
        name: "view_list",
        codepoint: '\u{e8ef}',
    },
    MaterialSymbol {
        name: "view_module",
        codepoint: '\u{e8f0}',
    },
    MaterialSymbol {
        name: "view_object_track",
        codepoint: '\u{f432}',
    },
    MaterialSymbol {
        name: "view_quilt",
        codepoint: '\u{e8f1}',
    },
    MaterialSymbol {
        name: "view_real_size",
        codepoint: '\u{f4c2}',
    },
    MaterialSymbol {
        name: "view_sidebar",
        codepoint: '\u{f114}',
    },
    MaterialSymbol {
        name: "view_stream",
        codepoint: '\u{e8f2}',
    },
    MaterialSymbol {
        name: "view_timeline",
        codepoint: '\u{eb85}',
    },
    MaterialSymbol {
        name: "view_week",
        codepoint: '\u{e8f3}',
    },
    MaterialSymbol {
        name: "vignette",
        codepoint: '\u{e435}',
    },
    MaterialSymbol {
        name: "vignette_2",
        codepoint: '\u{f2b3}',
    },
    MaterialSymbol {
        name: "villa",
        codepoint: '\u{e586}',
    },
    MaterialSymbol {
        name: "visibility",
        codepoint: '\u{e8f4}',
    },
    MaterialSymbol {
        name: "visibility_lock",
        codepoint: '\u{f653}',
    },
    MaterialSymbol {
        name: "visibility_off",
        codepoint: '\u{e8f5}',
    },
    MaterialSymbol {
        name: "vital_signs",
        codepoint: '\u{e650}',
    },
    MaterialSymbol {
        name: "vitals",
        codepoint: '\u{e13b}',
    },
    MaterialSymbol {
        name: "vo2_max",
        codepoint: '\u{f4aa}',
    },
    MaterialSymbol {
        name: "voice_chat",
        codepoint: '\u{e62e}',
    },
    MaterialSymbol {
        name: "voice_chat_off",
        codepoint: '\u{eebe}',
    },
    MaterialSymbol {
        name: "voice_over_off",
        codepoint: '\u{e94a}',
    },
    MaterialSymbol {
        name: "voice_selection",
        codepoint: '\u{f58a}',
    },
    MaterialSymbol {
        name: "voice_selection_off",
        codepoint: '\u{f42c}',
    },
    MaterialSymbol {
        name: "voicemail",
        codepoint: '\u{e0d9}',
    },
    MaterialSymbol {
        name: "voicemail_2",
        codepoint: '\u{f352}',
    },
    MaterialSymbol {
        name: "volcano",
        codepoint: '\u{ebda}',
    },
    MaterialSymbol {
        name: "volume_down",
        codepoint: '\u{e04d}',
    },
    MaterialSymbol {
        name: "volume_down_alt",
        codepoint: '\u{e79c}',
    },
    MaterialSymbol {
        name: "volume_mute",
        codepoint: '\u{e04e}',
    },
    MaterialSymbol {
        name: "volume_off",
        codepoint: '\u{e04f}',
    },
    MaterialSymbol {
        name: "volume_up",
        codepoint: '\u{e050}',
    },
    MaterialSymbol {
        name: "volunteer_activism",
        codepoint: '\u{ea70}',
    },
    MaterialSymbol {
        name: "voting_chip",
        codepoint: '\u{f852}',
    },
    MaterialSymbol {
        name: "vpn_key",
        codepoint: '\u{e0da}',
    },
    MaterialSymbol {
        name: "vpn_key_alert",
        codepoint: '\u{f6cc}',
    },
    MaterialSymbol {
        name: "vpn_key_off",
        codepoint: '\u{eb7a}',
    },
    MaterialSymbol {
        name: "vpn_lock",
        codepoint: '\u{e62f}',
    },
    MaterialSymbol {
        name: "vpn_lock_2",
        codepoint: '\u{f350}',
    },
    MaterialSymbol {
        name: "vr180_create2d",
        codepoint: '\u{efca}',
    },
    MaterialSymbol {
        name: "vr180_create2d_off",
        codepoint: '\u{f571}',
    },
    MaterialSymbol {
        name: "vrpano",
        codepoint: '\u{f082}',
    },
    MaterialSymbol {
        name: "walk_bike",
        codepoint: '\u{fff01}',
    },
    MaterialSymbol {
        name: "wall_art",
        codepoint: '\u{efcb}',
    },
    MaterialSymbol {
        name: "wall_lamp",
        codepoint: '\u{e2b4}',
    },
    MaterialSymbol {
        name: "wallet",
        codepoint: '\u{f8ff}',
    },
    MaterialSymbol {
        name: "wallpaper",
        codepoint: '\u{e1bc}',
    },
    MaterialSymbol {
        name: "wallpaper_slideshow",
        codepoint: '\u{f672}',
    },
    MaterialSymbol {
        name: "wand_shine",
        codepoint: '\u{f31f}',
    },
    MaterialSymbol {
        name: "wand_stars",
        codepoint: '\u{f31e}',
    },
    MaterialSymbol {
        name: "ward",
        codepoint: '\u{e13c}',
    },
    MaterialSymbol {
        name: "warehouse",
        codepoint: '\u{ebb8}',
    },
    MaterialSymbol {
        name: "warning",
        codepoint: '\u{f083}',
    },
    MaterialSymbol {
        name: "warning_amber",
        codepoint: '\u{f083}',
    },
    MaterialSymbol {
        name: "warning_off",
        codepoint: '\u{f7ad}',
    },
    MaterialSymbol {
        name: "wash",
        codepoint: '\u{f1b1}',
    },
    MaterialSymbol {
        name: "washoku",
        codepoint: '\u{f280}',
    },
    MaterialSymbol {
        name: "watch",
        codepoint: '\u{e334}',
    },
    MaterialSymbol {
        name: "watch_alert",
        codepoint: '\u{fffd1}',
    },
    MaterialSymbol {
        name: "watch_arrow",
        codepoint: '\u{f2ca}',
    },
    MaterialSymbol {
        name: "watch_arrow_down",
        codepoint: '\u{fffcf}',
    },
    MaterialSymbol {
        name: "watch_button",
        codepoint: '\u{fff20}',
    },
    MaterialSymbol {
        name: "watch_button_press",
        codepoint: '\u{f6aa}',
    },
    MaterialSymbol {
        name: "watch_check",
        codepoint: '\u{f468}',
    },
    MaterialSymbol {
        name: "watch_later",
        codepoint: '\u{efd6}',
    },
    MaterialSymbol {
        name: "watch_lock",
        codepoint: '\u{eee9}',
    },
    MaterialSymbol {
        name: "watch_off",
        codepoint: '\u{eae3}',
    },
    MaterialSymbol {
        name: "watch_screentime",
        codepoint: '\u{f6ae}',
    },
    MaterialSymbol {
        name: "watch_vibration",
        codepoint: '\u{f467}',
    },
    MaterialSymbol {
        name: "watch_wake",
        codepoint: '\u{f6a9}',
    },
    MaterialSymbol {
        name: "water",
        codepoint: '\u{f084}',
    },
    MaterialSymbol {
        name: "water_bottle",
        codepoint: '\u{f69d}',
    },
    MaterialSymbol {
        name: "water_bottle_large",
        codepoint: '\u{f69e}',
    },
    MaterialSymbol {
        name: "water_damage",
        codepoint: '\u{f203}',
    },
    MaterialSymbol {
        name: "water_do",
        codepoint: '\u{f870}',
    },
    MaterialSymbol {
        name: "water_drop",
        codepoint: '\u{e798}',
    },
    MaterialSymbol {
        name: "water_drops",
        codepoint: '\u{fffa5}',
    },
    MaterialSymbol {
        name: "water_ec",
        codepoint: '\u{f875}',
    },
    MaterialSymbol {
        name: "water_full",
        codepoint: '\u{f6d6}',
    },
    MaterialSymbol {
        name: "water_heater",
        codepoint: '\u{e284}',
    },
    MaterialSymbol {
        name: "water_lock",
        codepoint: '\u{f6ad}',
    },
    MaterialSymbol {
        name: "water_loss",
        codepoint: '\u{f6d5}',
    },
    MaterialSymbol {
        name: "water_lux",
        codepoint: '\u{f874}',
    },
    MaterialSymbol {
        name: "water_medium",
        codepoint: '\u{f6d4}',
    },
    MaterialSymbol {
        name: "water_orp",
        codepoint: '\u{f878}',
    },
    MaterialSymbol {
        name: "water_ph",
        codepoint: '\u{f87a}',
    },
    MaterialSymbol {
        name: "water_pump",
        codepoint: '\u{f5d8}',
    },
    MaterialSymbol {
        name: "water_voc",
        codepoint: '\u{f87b}',
    },
    MaterialSymbol {
        name: "waterfall_chart",
        codepoint: '\u{ea00}',
    },
    MaterialSymbol {
        name: "waves",
        codepoint: '\u{e176}',
    },
    MaterialSymbol {
        name: "waving_hand",
        codepoint: '\u{e766}',
    },
    MaterialSymbol {
        name: "wb_auto",
        codepoint: '\u{e42c}',
    },
    MaterialSymbol {
        name: "wb_cloudy",
        codepoint: '\u{f15c}',
    },
    MaterialSymbol {
        name: "wb_incandescent",
        codepoint: '\u{e42e}',
    },
    MaterialSymbol {
        name: "wb_iridescent",
        codepoint: '\u{f07d}',
    },
    MaterialSymbol {
        name: "wb_shade",
        codepoint: '\u{ea01}',
    },
    MaterialSymbol {
        name: "wb_sunny",
        codepoint: '\u{e430}',
    },
    MaterialSymbol {
        name: "wb_twilight",
        codepoint: '\u{e1c6}',
    },
    MaterialSymbol {
        name: "wb_twilight_2",
        codepoint: '\u{fff1f}',
    },
    MaterialSymbol {
        name: "wc",
        codepoint: '\u{e63d}',
    },
    MaterialSymbol {
        name: "weather_hail",
        codepoint: '\u{f67f}',
    },
    MaterialSymbol {
        name: "weather_mix",
        codepoint: '\u{f60b}',
    },
    MaterialSymbol {
        name: "weather_snowy",
        codepoint: '\u{e2cd}',
    },
    MaterialSymbol {
        name: "web",
        codepoint: '\u{e66a}',
    },
    MaterialSymbol {
        name: "web_asset",
        codepoint: '\u{e069}',
    },
    MaterialSymbol {
        name: "web_asset_off",
        codepoint: '\u{ef47}',
    },
    MaterialSymbol {
        name: "web_stories",
        codepoint: '\u{e595}',
    },
    MaterialSymbol {
        name: "web_traffic",
        codepoint: '\u{ea03}',
    },
    MaterialSymbol {
        name: "webhook",
        codepoint: '\u{eb92}',
    },
    MaterialSymbol {
        name: "weekend",
        codepoint: '\u{e16b}',
    },
    MaterialSymbol {
        name: "weight",
        codepoint: '\u{e13d}',
    },
    MaterialSymbol {
        name: "west",
        codepoint: '\u{f1e6}',
    },
    MaterialSymbol {
        name: "whatshot",
        codepoint: '\u{e80e}',
    },
    MaterialSymbol {
        name: "wheat",
        codepoint: '\u{fffa4}',
    },
    MaterialSymbol {
        name: "wheelchair_pickup",
        codepoint: '\u{f1ab}',
    },
    MaterialSymbol {
        name: "where_to_vote",
        codepoint: '\u{e177}',
    },
    MaterialSymbol {
        name: "widget_medium",
        codepoint: '\u{f3ba}',
    },
    MaterialSymbol {
        name: "widget_menu",
        codepoint: '\u{eeb7}',
    },
    MaterialSymbol {
        name: "widget_small",
        codepoint: '\u{f3b9}',
    },
    MaterialSymbol {
        name: "widget_width",
        codepoint: '\u{f3b8}',
    },
    MaterialSymbol {
        name: "widgets",
        codepoint: '\u{e1bd}',
    },
    MaterialSymbol {
        name: "width",
        codepoint: '\u{f730}',
    },
    MaterialSymbol {
        name: "width_full",
        codepoint: '\u{f8f5}',
    },
    MaterialSymbol {
        name: "width_normal",
        codepoint: '\u{f8f6}',
    },
    MaterialSymbol {
        name: "width_wide",
        codepoint: '\u{f8f7}',
    },
    MaterialSymbol {
        name: "wifi",
        codepoint: '\u{e63e}',
    },
    MaterialSymbol {
        name: "wifi_1_bar",
        codepoint: '\u{e4ca}',
    },
    MaterialSymbol {
        name: "wifi_2_bar",
        codepoint: '\u{e4d9}',
    },
    MaterialSymbol {
        name: "wifi_add",
        codepoint: '\u{f7a8}',
    },
    MaterialSymbol {
        name: "wifi_calling",
        codepoint: '\u{ef77}',
    },
    MaterialSymbol {
        name: "wifi_calling_1",
        codepoint: '\u{f0e7}',
    },
    MaterialSymbol {
        name: "wifi_calling_2",
        codepoint: '\u{f0f6}',
    },
    MaterialSymbol {
        name: "wifi_calling_3",
        codepoint: '\u{f0e7}',
    },
    MaterialSymbol {
        name: "wifi_calling_bar_1",
        codepoint: '\u{f44c}',
    },
    MaterialSymbol {
        name: "wifi_calling_bar_2",
        codepoint: '\u{f44b}',
    },
    MaterialSymbol {
        name: "wifi_calling_bar_3",
        codepoint: '\u{f44a}',
    },
    MaterialSymbol {
        name: "wifi_channel",
        codepoint: '\u{eb6a}',
    },
    MaterialSymbol {
        name: "wifi_device",
        codepoint: '\u{fff34}',
    },
    MaterialSymbol {
        name: "wifi_find",
        codepoint: '\u{eb31}',
    },
    MaterialSymbol {
        name: "wifi_home",
        codepoint: '\u{f671}',
    },
    MaterialSymbol {
        name: "wifi_lock",
        codepoint: '\u{e1e1}',
    },
    MaterialSymbol {
        name: "wifi_notification",
        codepoint: '\u{f670}',
    },
    MaterialSymbol {
        name: "wifi_off",
        codepoint: '\u{e648}',
    },
    MaterialSymbol {
        name: "wifi_password",
        codepoint: '\u{eb6b}',
    },
    MaterialSymbol {
        name: "wifi_protected_setup",
        codepoint: '\u{f0fc}',
    },
    MaterialSymbol {
        name: "wifi_proxy",
        codepoint: '\u{f7a7}',
    },
    MaterialSymbol {
        name: "wifi_tethering",
        codepoint: '\u{e1e2}',
    },
    MaterialSymbol {
        name: "wifi_tethering_error",
        codepoint: '\u{ead9}',
    },
    MaterialSymbol {
        name: "wifi_tethering_off",
        codepoint: '\u{f087}',
    },
    MaterialSymbol {
        name: "wind_power",
        codepoint: '\u{ec0c}',
    },
    MaterialSymbol {
        name: "window",
        codepoint: '\u{f088}',
    },
    MaterialSymbol {
        name: "window_closed",
        codepoint: '\u{e77e}',
    },
    MaterialSymbol {
        name: "window_open",
        codepoint: '\u{e78c}',
    },
    MaterialSymbol {
        name: "window_sensor",
        codepoint: '\u{e2bb}',
    },
    MaterialSymbol {
        name: "windshield_defrost_auto",
        codepoint: '\u{f248}',
    },
    MaterialSymbol {
        name: "windshield_defrost_front",
        codepoint: '\u{f32a}',
    },
    MaterialSymbol {
        name: "windshield_defrost_rear",
        codepoint: '\u{f329}',
    },
    MaterialSymbol {
        name: "windshield_heat_front",
        codepoint: '\u{f328}',
    },
    MaterialSymbol {
        name: "wine_bar",
        codepoint: '\u{f1e8}',
    },
    MaterialSymbol {
        name: "woman",
        codepoint: '\u{e13e}',
    },
    MaterialSymbol {
        name: "woman_2",
        codepoint: '\u{f8e7}',
    },
    MaterialSymbol {
        name: "work",
        codepoint: '\u{e943}',
    },
    MaterialSymbol {
        name: "work_alert",
        codepoint: '\u{f5f7}',
    },
    MaterialSymbol {
        name: "work_history",
        codepoint: '\u{ec09}',
    },
    MaterialSymbol {
        name: "work_off",
        codepoint: '\u{e942}',
    },
    MaterialSymbol {
        name: "work_outline",
        codepoint: '\u{e943}',
    },
    MaterialSymbol {
        name: "work_update",
        codepoint: '\u{f5f8}',
    },
    MaterialSymbol {
        name: "workflow",
        codepoint: '\u{ea04}',
    },
    MaterialSymbol {
        name: "workspace_premium",
        codepoint: '\u{e7af}',
    },
    MaterialSymbol {
        name: "workspaces",
        codepoint: '\u{ea0f}',
    },
    MaterialSymbol {
        name: "workspaces_outline",
        codepoint: '\u{ea0f}',
    },
    MaterialSymbol {
        name: "wounds_injuries",
        codepoint: '\u{e13f}',
    },
    MaterialSymbol {
        name: "wrap_text",
        codepoint: '\u{e25b}',
    },
    MaterialSymbol {
        name: "wrist",
        codepoint: '\u{f69c}',
    },
    MaterialSymbol {
        name: "wrong_location",
        codepoint: '\u{ef78}',
    },
    MaterialSymbol {
        name: "wysiwyg",
        codepoint: '\u{f1c3}',
    },
    MaterialSymbol {
        name: "x_circle",
        codepoint: '\u{e349}',
    },
    MaterialSymbol {
        name: "y_circle",
        codepoint: '\u{eec5}',
    },
    MaterialSymbol {
        name: "yakitori",
        codepoint: '\u{ef31}',
    },
    MaterialSymbol {
        name: "yard",
        codepoint: '\u{f089}',
    },
    MaterialSymbol {
        name: "yoshoku",
        codepoint: '\u{f27f}',
    },
    MaterialSymbol {
        name: "your_trips",
        codepoint: '\u{eb2b}',
    },
    MaterialSymbol {
        name: "youtube_activity",
        codepoint: '\u{f85a}',
    },
    MaterialSymbol {
        name: "youtube_searched_for",
        codepoint: '\u{e8fa}',
    },
    MaterialSymbol {
        name: "zone_person_alert",
        codepoint: '\u{e781}',
    },
    MaterialSymbol {
        name: "zone_person_idle",
        codepoint: '\u{e77a}',
    },
    MaterialSymbol {
        name: "zone_person_urgent",
        codepoint: '\u{e788}',
    },
    MaterialSymbol {
        name: "zoom_in",
        codepoint: '\u{e8ff}',
    },
    MaterialSymbol {
        name: "zoom_in_map",
        codepoint: '\u{eb2d}',
    },
    MaterialSymbol {
        name: "zoom_out",
        codepoint: '\u{e900}',
    },
    MaterialSymbol {
        name: "zoom_out_map",
        codepoint: '\u{e56b}',
    },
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

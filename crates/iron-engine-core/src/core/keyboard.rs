//! # Focus and keyboard
//!
//! Reusable keyboard pieces, with no allocation on the hot path and no
//! timers:
//!
//! * [`KeyCode`]: enum over the virtual key codes (VK) the hosts deliver in
//!   `DomEventKind::KeyDown::key_code` (`from_vk`/`vk`);
//! * [`KeyChord`]: key + modifiers, `parse("Ctrl+Shift+P")` and `display`
//!   per platform;
//! * [`ShortcutRegistry`]: action per chord, global or per-widget scope, with
//!   conflict detection;
//! * [`RovingFocus`]: active index of a composite (vertical, horizontal or
//!   grid), with wrap and skipping of disabled items;
//! * [`TypeAhead`]: type-to-search with lazy expiry driven by the caller's
//!   clock;
//! * [`FocusTrap`] and [`FocusRestore`]: modal focus scope and focus return,
//!   reusable outside `Md3Modal`.
//!
//! ```
//! use iron_engine_core::core::keyboard::{KeyChord, KeyCode, KeyPlatform, RovingFocus};
//!
//! let chord = KeyChord::parse("Ctrl+Shift+P")?;
//! assert_eq!(chord.key, KeyCode::P);
//! assert_eq!(chord.display(KeyPlatform::Other), "Ctrl+Shift+P");
//! assert_eq!(chord.display(KeyPlatform::Mac), "⇧⌘P");
//!
//! let mut roving = RovingFocus::vertical(3);
//! assert_eq!(roving.handle_key(KeyCode::ArrowDown, |_| false), Some(1));
//! assert_eq!(roving.handle_key(KeyCode::End, |_| false), Some(2));
//! # Ok::<(), iron_engine_core::core::keyboard::KeyChordError>(())
//! ```

use crate::core::interaction::KeyboardFocusScope;
use crate::core::widget::{Widget, WidgetId};
use crate::js::events::{DomEvent, DomEventKind};
use crate::time::Instant;
use std::time::Duration;

/// The one key table. Each row is
/// `Variant = vk, "official name", [accepted aliases], types_text;`
///
/// * `vk` is the virtual key code the hosts deliver (rows stay in VK order);
/// * the official name is what [`KeyChord`] shows and what recorders write;
/// * the aliases are other names [`KeyCode::from_name`] accepts (lowercase);
///   old names stay here so scripts in production keep working;
/// * `types_text` says whether a `KeyDown` of the key, without Ctrl or Alt,
///   types text: [`vk_types_text`] reads it from here.
macro_rules! key_codes {
    ($($name:ident = $vk:literal, $label:literal, [$($alias:literal),*], $types_text:literal;)*) => {
        /// Virtual key code delivered by the hosts (`KeyDown::key_code`).
        ///
        /// Covers every VK used by the library and the hosts: editing,
        /// navigation, letters, digits, F1..F12, modifiers, the numeric
        /// keypad, the punctuation keys (186 to 223 and 226), the browser
        /// Back and Forward keys (166 and 167; the desktop host also sends
        /// them for the side mouse buttons) and `Process` (229,
        /// input method).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum KeyCode {
            $(#[doc = $label] $name,)*
        }

        /// The virtual key code of every key of the table, as constants for
        /// patterns (`key_code: vk::Enter | vk::Space`) and comparisons
        /// (`key_code == vk::Tab`); expressions can also use
        /// [`KeyCode::vk`]. Generated from the same rows as [`KeyCode`], so
        /// no source file needs a bare key number.
        #[allow(non_upper_case_globals)]
        pub mod vk {
            $(#[doc = $label] pub const $name: u32 = $vk;)*
        }

        impl KeyCode {
            /// All known codes, in VK order.
            pub const ALL: &'static [KeyCode] = &[$(KeyCode::$name,)*];

            /// Virtual key code (VK) of the key.
            pub const fn vk(self) -> u32 {
                match self {
                    $(KeyCode::$name => $vk,)*
                }
            }

            /// Key for a VK; `None` for codes the library does not use.
            pub const fn from_vk(vk: u32) -> Option<Self> {
                match vk {
                    $($vk => Some(KeyCode::$name),)*
                    _ => None,
                }
            }

            /// Official name used by [`KeyChord::parse`], in display and by
            /// the recorders.
            pub const fn name(self) -> &'static str {
                match self {
                    $(KeyCode::$name => $label,)*
                }
            }

            /// Other names [`KeyCode::from_name`] accepts, in lowercase.
            pub const fn aliases(self) -> &'static [&'static str] {
                match self {
                    $(KeyCode::$name => &[$($alias),*],)*
                }
            }

            /// Whether a `KeyDown` of the key, without Ctrl or Alt, types
            /// text. A text field keeps these keys from the app's
            /// shortcuts: the text input that follows inserts them.
            pub const fn types_text(self) -> bool {
                match self {
                    $(KeyCode::$name => $types_text,)*
                }
            }
        }
    };
}

key_codes! {
    Backspace = 8, "Backspace", [], false;
    Tab = 9, "Tab", [], false;
    Enter = 13, "Enter", ["return"], false;
    Shift = 16, "Shift", [], false;
    Control = 17, "Ctrl", ["control"], false;
    Alt = 18, "Alt", [], false;
    CapsLock = 20, "CapsLock", [], false;
    Escape = 27, "Escape", ["esc"], false;
    Space = 32, "Space", ["spacebar"], true;
    PageUp = 33, "PageUp", [], false;
    PageDown = 34, "PageDown", [], false;
    End = 35, "End", [], false;
    Home = 36, "Home", [], false;
    ArrowLeft = 37, "Left", ["arrowleft"], false;
    ArrowUp = 38, "Up", ["arrowup"], false;
    ArrowRight = 39, "Right", ["arrowright"], false;
    ArrowDown = 40, "Down", ["arrowdown"], false;
    Execute = 43, "Execute", [], false;
    Insert = 45, "Insert", [], false;
    Delete = 46, "Delete", ["del"], false;
    Digit0 = 48, "0", [], true;
    Digit1 = 49, "1", [], true;
    Digit2 = 50, "2", [], true;
    Digit3 = 51, "3", [], true;
    Digit4 = 52, "4", [], true;
    Digit5 = 53, "5", [], true;
    Digit6 = 54, "6", [], true;
    Digit7 = 55, "7", [], true;
    Digit8 = 56, "8", [], true;
    Digit9 = 57, "9", [], true;
    FirefoxEqual = 61, "FirefoxEqual", [], false;
    A = 65, "A", [], true;
    B = 66, "B", [], true;
    C = 67, "C", [], true;
    D = 68, "D", [], true;
    E = 69, "E", [], true;
    F = 70, "F", [], true;
    G = 71, "G", [], true;
    H = 72, "H", [], true;
    I = 73, "I", [], true;
    J = 74, "J", [], true;
    K = 75, "K", [], true;
    L = 76, "L", [], true;
    M = 77, "M", [], true;
    N = 78, "N", [], true;
    O = 79, "O", [], true;
    P = 80, "P", [], true;
    Q = 81, "Q", [], true;
    R = 82, "R", [], true;
    S = 83, "S", [], true;
    T = 84, "T", [], true;
    U = 85, "U", [], true;
    V = 86, "V", [], true;
    W = 87, "W", [], true;
    X = 88, "X", [], true;
    Y = 89, "Y", [], true;
    Z = 90, "Z", [], true;
    MetaLeft = 91, "MetaLeft", [], false;
    MetaRight = 92, "MetaRight", [], false;
    ContextMenu = 93, "ContextMenu", [], false;
    Numpad0 = 96, "Numpad0", [], true;
    Numpad1 = 97, "Numpad1", [], true;
    Numpad2 = 98, "Numpad2", [], true;
    Numpad3 = 99, "Numpad3", [], true;
    Numpad4 = 100, "Numpad4", [], true;
    Numpad5 = 101, "Numpad5", [], true;
    Numpad6 = 102, "Numpad6", [], true;
    Numpad7 = 103, "Numpad7", [], true;
    Numpad8 = 104, "Numpad8", [], true;
    Numpad9 = 105, "Numpad9", [], true;
    NumpadMultiply = 106, "NumpadMultiply", [], true;
    NumpadAdd = 107, "NumpadAdd", [], true;
    NumpadSubtract = 109, "NumpadSubtract", [], true;
    NumpadDecimal = 110, "NumpadDecimal", [], true;
    NumpadDivide = 111, "NumpadDivide", [], true;
    F1 = 112, "F1", [], false;
    F2 = 113, "F2", [], false;
    F3 = 114, "F3", [], false;
    F4 = 115, "F4", [], false;
    F5 = 116, "F5", [], false;
    F6 = 117, "F6", [], false;
    F7 = 118, "F7", [], false;
    F8 = 119, "F8", [], false;
    F9 = 120, "F9", [], false;
    F10 = 121, "F10", [], false;
    F11 = 122, "F11", [], false;
    F12 = 123, "F12", [], false;
    NumLock = 144, "NumLock", [], false;
    BrowserBack = 166, "BrowserBack", [], false;
    BrowserForward = 167, "BrowserForward", [], false;
    Semicolon = 186, "Semicolon", [";"], true;
    Equal = 187, "Equal", ["="], true;
    Comma = 188, "Comma", [","], true;
    Minus = 189, "Minus", ["-"], true;
    Period = 190, "Period", ["."], true;
    Slash = 191, "Slash", ["/"], true;
    Backquote = 192, "Backquote", ["`"], true;
    BracketLeft = 219, "BracketLeft", ["["], true;
    Backslash = 220, "Backslash", ["\\"], true;
    BracketRight = 221, "BracketRight", ["]"], true;
    Quote = 222, "Quote", ["'"], true;
    Oem8 = 223, "Oem8", [], true;
    IntlBackslash = 226, "IntlBackslash", [], true;
    Process = 229, "Process", [], false;
}

impl KeyCode {
    /// Key by name (case-insensitive): the official names and the aliases
    /// of the table (`Esc`, `Return`, `ArrowUp`, `Del`, `Ctrl`...).
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        let alias = Self::ALL
            .iter()
            .copied()
            .find(|k| k.aliases().contains(&lower.as_str()));
        alias.or_else(|| {
            Self::ALL
                .iter()
                .copied()
                .find(|k| k.name().eq_ignore_ascii_case(&lower))
        })
    }

    /// Key of a `KeyDown`.
    pub fn from_event(event: &DomEvent) -> Option<Self> {
        match event.kind {
            DomEventKind::KeyDown { key_code, .. } => Self::from_vk(key_code),
            _ => None,
        }
    }

    /// Typeable letter or digit of the key (for type-to-search).
    pub fn printable(self) -> Option<char> {
        let vk = self.vk();
        let digit = Self::Digit0.vk()..=Self::Digit9.vk();
        let letter = Self::A.vk()..=Self::Z.vk();
        if digit.contains(&vk) || letter.contains(&vk) {
            char::from_u32(vk).map(|c| c.to_ascii_lowercase())
        } else {
            None
        }
    }

    /// Modifiers alone do not form a chord.
    pub fn is_modifier(self) -> bool {
        matches!(self, Self::Shift | Self::Control | Self::Alt)
    }

    /// Whether automation scripts may press the key by name, and the MCP
    /// recorder writes it: the editing and navigation keys, letters, digits,
    /// F1 to F12 and the punctuation keys. Not the modifiers, the lock keys,
    /// the keypad, the browser keys or `Process`.
    pub fn is_scriptable(self) -> bool {
        matches!(
            self,
            Self::Enter
                | Self::Tab
                | Self::Escape
                | Self::Backspace
                | Self::Delete
                | Self::Space
                | Self::ArrowLeft
                | Self::ArrowUp
                | Self::ArrowRight
                | Self::ArrowDown
                | Self::Home
                | Self::End
                | Self::PageUp
                | Self::PageDown
        ) || self.is_function_key()
            || self.printable().is_some()
            || self.is_punctuation()
    }

    /// F1 to F12.
    pub fn is_function_key(self) -> bool {
        (Self::F1.vk()..=Self::F12.vk()).contains(&self.vk())
    }

    /// The punctuation keys of the US layout (`;` to `'`).
    pub fn is_punctuation(self) -> bool {
        matches!(
            self,
            Self::Semicolon
                | Self::Equal
                | Self::Comma
                | Self::Minus
                | Self::Period
                | Self::Slash
                | Self::Backquote
                | Self::BracketLeft
                | Self::Backslash
                | Self::BracketRight
                | Self::Quote
        )
    }
}

/// Whether a `KeyDown` of virtual key `vk`, without Ctrl or Alt,
/// types text. Read from the key table ([`KeyCode::types_text`]): Space, the
/// digits and letters, the numeric keypad (digits and operators, but not its
/// separator) and the punctuation keys (including the extra key of ISO
/// keyboards). A key the table does not know does not type.
pub const fn vk_types_text(vk: u32) -> bool {
    match KeyCode::from_vk(vk) {
        Some(key) => key.types_text(),
        None => false,
    }
}

/// Display platform for chords.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyPlatform {
    /// macOS: symbols `⌃⌥⇧⌘`; the action modifier is Cmd.
    Mac,
    /// Windows, Linux and web: `Ctrl+Alt+Shift+X`.
    #[default]
    Other,
}

iron_thread_store::thread_store! {
    static PLATFORM: std::cell::Cell<KeyPlatform> = const { std::cell::Cell::new(KeyPlatform::Other) };
}

/// Keyboard platform of the UI thread: decides the text-editing map
/// (Cmd, Option and Ctrl in macOS style) and how menus and palettes show
/// shortcuts. The native host sets it at startup; the default is [`KeyPlatform::Other`].
pub fn set_key_platform(platform: KeyPlatform) {
    PLATFORM.with(|p| p.set(platform));
}

/// Keyboard platform set by [`set_key_platform`] on this thread.
pub fn key_platform() -> KeyPlatform {
    PLATFORM.with(std::cell::Cell::get)
}

/// Why a key chord such as `Ctrl+Shift+K` could not be read: the one
/// error of every chord reader of the library ([`KeyChord::parse`], the
/// command palette, the MCP `press_keys` tool).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyChordError {
    /// No key besides modifiers.
    MissingKey,
    /// More than one non-modifier key.
    TwoKeys,
    /// Unrecognized name, as written.
    UnknownKey(String),
    /// A real key that automation may not press
    /// ([`KeyChord::parse_scriptable`]; see [`KeyCode::is_scriptable`]).
    NotScriptable(KeyCode),
}

impl std::fmt::Display for KeyChordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingKey => write!(f, "chord without a key"),
            Self::TwoKeys => write!(f, "chord with two keys"),
            Self::UnknownKey(k) => write!(f, "unknown key: {k}"),
            Self::NotScriptable(k) => write!(f, "key {} cannot be pressed by a script", k.name()),
        }
    }
}

impl std::error::Error for KeyChordError {}

/// Key with modifiers. `ctrl` is the platform's action modifier
/// (Cmd on macOS), as in `DomEventKind::KeyDown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    /// Main key of the chord.
    pub key: KeyCode,
    /// Whether Ctrl is required.
    pub ctrl: bool,
    /// Whether Shift is required.
    pub shift: bool,
    /// Whether Alt is required.
    pub alt: bool,
}

impl KeyChord {
    /// Creates a chord with only the key, and no modifiers.
    pub const fn new(key: KeyCode) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
            alt: false,
        }
    }
    /// Adds Ctrl to the chord.
    pub const fn ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }
    /// Adds Shift to the chord.
    pub const fn shift(mut self) -> Self {
        self.shift = true;
        self
    }
    /// Adds Alt to the chord.
    pub const fn alt(mut self) -> Self {
        self.alt = true;
        self
    }

    /// `"Ctrl+Shift+P"`, `"Alt+F4"`, `"Cmd+K"` (Cmd is a synonym of Ctrl).
    /// Names are case-insensitive; a zero-padded function key (`F01`) is
    /// `F1`. Exactly one key: `Ctrl+A+B` is [`KeyChordError::TwoKeys`].
    pub fn parse(text: &str) -> Result<Self, KeyChordError> {
        let (mut ctrl, mut shift, mut alt) = (false, false, false);
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "meta" | "super" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" | "opt" => alt = true,
                "" => return Err(KeyChordError::UnknownKey(text.to_owned())),
                _ => {
                    if key.is_some() {
                        return Err(KeyChordError::TwoKeys);
                    }
                    key = Some(
                        chord_key(part)
                            .ok_or_else(|| KeyChordError::UnknownKey(part.to_owned()))?,
                    );
                }
            }
        }
        let key = key.ok_or(KeyChordError::MissingKey)?;
        Ok(Self {
            key,
            ctrl,
            shift,
            alt,
        })
    }

    /// [`parse`](Self::parse), refusing a key automation may not press
    /// ([`KeyCode::is_scriptable`]) with [`KeyChordError::NotScriptable`]:
    /// the reader of the MCP `press_keys` tool.
    pub fn parse_scriptable(text: &str) -> Result<Self, KeyChordError> {
        let chord = Self::parse(text)?;
        if chord.key.is_scriptable() {
            Ok(chord)
        } else {
            Err(KeyChordError::NotScriptable(chord.key))
        }
    }

    /// Chord of a `KeyDown`.
    pub fn from_event(event: &DomEvent) -> Option<Self> {
        match event.kind {
            DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                alt,
            } => Some(Self {
                key: KeyCode::from_vk(key_code)?,
                ctrl,
                shift,
                alt,
            }),
            _ => None,
        }
    }

    /// The event is exactly this chord.
    pub fn matches(&self, event: &DomEvent) -> bool {
        Self::from_event(event) == Some(*self)
    }

    /// Text for menus and hints: `Ctrl+Shift+P`, or `⌘⇧P` on macOS.
    pub fn display(&self, platform: KeyPlatform) -> String {
        let mut out = String::new();
        match platform {
            KeyPlatform::Mac => {
                if self.alt {
                    out.push('⌥');
                }
                if self.shift {
                    out.push('⇧');
                }
                if self.ctrl {
                    out.push('⌘');
                }
                out.push_str(self.key.name());
            }
            KeyPlatform::Other => {
                for (on, name) in [
                    (self.ctrl, "Ctrl+"),
                    (self.alt, "Alt+"),
                    (self.shift, "Shift+"),
                ] {
                    if on {
                        out.push_str(name);
                    }
                }
                out.push_str(self.key.name());
            }
        }
        out
    }
}

impl std::fmt::Display for KeyChord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display(KeyPlatform::Other))
    }
}

/// The key of one chord part: a name [`KeyCode::from_name`] knows, or a
/// zero-padded function key (`F01` to `F09`, as automation scripts write it).
fn chord_key(part: &str) -> Option<KeyCode> {
    KeyCode::from_name(part).or_else(|| {
        let digit = part.strip_prefix(['f', 'F'])?.strip_prefix('0')?;
        if digit.len() != 1 || !digit.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        KeyCode::from_name(&format!("F{digit}")).filter(|k| k.is_function_key())
    })
}

impl std::str::FromStr for KeyChord {
    type Err = KeyChordError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Where a shortcut applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    /// Anywhere in the window.
    Global,
    /// Only with the widget (or a descendant) on the focus path.
    Widget(WidgetId),
}

/// A registered shortcut.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut<A> {
    /// Chord that triggers the action.
    pub chord: KeyChord,
    /// Scope in which the shortcut is active.
    pub scope: ShortcutScope,
    /// Action triggered by the shortcut.
    pub action: A,
}

/// Attempt to register a chord already used in the same scope.
#[derive(Debug, Clone, PartialEq)]
pub struct ShortcutConflict<A> {
    /// Chord that is contested.
    pub chord: KeyChord,
    /// Scope of the conflict.
    pub scope: ShortcutScope,
    /// Action that already holds the chord.
    pub existing: A,
}

impl<A: std::fmt::Debug> std::fmt::Display for ShortcutConflict<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is already bound to {:?} in {:?}",
            self.chord, self.existing, self.scope
        )
    }
}

/// Shortcut table: action per chord, global or per-widget scope.
/// The innermost scope on the focus path wins over the global one.
#[derive(Debug, Clone)]
pub struct ShortcutRegistry<A> {
    entries: Vec<Shortcut<A>>,
}

impl<A> Default for ShortcutRegistry<A> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<A: Clone> ShortcutRegistry<A> {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `chord` in `scope`; refuses a chord already used in the same scope.
    pub fn register(
        &mut self,
        chord: KeyChord,
        scope: ShortcutScope,
        action: A,
    ) -> Result<(), ShortcutConflict<A>> {
        if let Some(existing) = self
            .entries
            .iter()
            .find(|s| s.chord == chord && s.scope == scope)
        {
            return Err(ShortcutConflict {
                chord,
                scope,
                existing: existing.action.clone(),
            });
        }
        self.entries.push(Shortcut {
            chord,
            scope,
            action,
        });
        Ok(())
    }

    /// Removes the shortcut for `chord` in `scope`; returns the removed action.
    pub fn unregister(&mut self, chord: KeyChord, scope: ShortcutScope) -> Option<A> {
        let index = self
            .entries
            .iter()
            .position(|s| s.chord == chord && s.scope == scope)?;
        Some(self.entries.remove(index).action)
    }

    /// Pairs of shortcuts with the same chord in different scopes (a widget
    /// shadows the global one): useful for warning the user.
    pub fn shadowed(&self) -> Vec<(&Shortcut<A>, &Shortcut<A>)> {
        let mut out = Vec::new();
        for (i, a) in self.entries.iter().enumerate() {
            for b in self.entries.get(i + 1..).unwrap_or_default() {
                if a.chord == b.chord {
                    out.push((a, b));
                }
            }
        }
        out
    }

    /// Action for the event: searches from the innermost widget of `focus_path`
    /// (root → focus) outward and ends at the global scope.
    pub fn resolve(&self, event: &DomEvent, focus_path: &[WidgetId]) -> Option<&A> {
        let chord = KeyChord::from_event(event)?;
        focus_path
            .iter()
            .rev()
            .map(|id| ShortcutScope::Widget(*id))
            .chain(std::iter::once(ShortcutScope::Global))
            .find_map(|scope| {
                self.entries
                    .iter()
                    .find(|s| s.chord == chord && s.scope == scope)
                    .map(|s| &s.action)
            })
    }

    /// Iterates over the registered shortcuts.
    pub fn iter(&self) -> impl Iterator<Item = &Shortcut<A>> {
        self.entries.iter()
    }

    /// Number of registered shortcuts.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no shortcut is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Axis of the arrow keys of a [`RovingFocus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RovingOrientation {
    /// Up/Down move.
    Vertical,
    /// Left/Right move.
    Horizontal,
    /// Left/Right move one, Up/Down move one row of `columns`.
    Grid {
        /// Number of columns in the grid.
        columns: usize,
    },
}

/// Active index of a composite with a single Tab stop (APG "roving tabindex"
/// or `aria-activedescendant`). Home/End go to the first and last
/// enabled item; with `wrap` the arrows wrap around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RovingFocus {
    /// Number of items.
    pub count: usize,
    /// Index of the active item.
    pub index: usize,
    /// Orientation of the arrow keys.
    pub orientation: RovingOrientation,
    /// Whether the arrow keys wrap around the ends.
    pub wrap: bool,
}

impl RovingFocus {
    /// Creates a roving focus over `count` items, starting at the first one, with wrap enabled.
    pub fn new(count: usize, orientation: RovingOrientation) -> Self {
        Self {
            count,
            index: 0,
            orientation,
            wrap: true,
        }
    }
    /// Vertical composite: Up and Down move the focus.
    pub fn vertical(count: usize) -> Self {
        Self::new(count, RovingOrientation::Vertical)
    }
    /// Horizontal composite: Left and Right move the focus.
    pub fn horizontal(count: usize) -> Self {
        Self::new(count, RovingOrientation::Horizontal)
    }
    /// Grid with `columns` columns: arrows move by cell.
    pub fn grid(count: usize, columns: usize) -> Self {
        Self::new(
            count,
            RovingOrientation::Grid {
                columns: columns.max(1),
            },
        )
    }
    /// Sets whether the arrow keys wrap around the ends.
    pub fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }
    /// Sets the active index.
    pub fn with_index(mut self, index: usize) -> Self {
        self.index = index.min(self.count.saturating_sub(1));
        self
    }

    /// Step of `delta` items skipping disabled ones; `None` if no
    /// candidate exists (without wrap, at the edge).
    pub fn step(&self, delta: isize, disabled: impl Fn(usize) -> bool) -> Option<usize> {
        let n = self.count as isize;
        if n == 0 || delta == 0 {
            return None;
        }
        let mut i = self.index.min(self.count - 1) as isize;
        for _ in 0..self.count {
            i += delta;
            if self.wrap {
                i = i.rem_euclid(n);
            } else if !(0..n).contains(&i) {
                return None;
            }
            if !disabled(i as usize) {
                return Some(i as usize);
            }
        }
        None
    }

    /// First enabled item.
    pub fn first(&self, disabled: impl Fn(usize) -> bool) -> Option<usize> {
        (0..self.count).find(|i| !disabled(*i))
    }

    /// Last enabled item.
    pub fn last(&self, disabled: impl Fn(usize) -> bool) -> Option<usize> {
        (0..self.count).rev().find(|i| !disabled(*i))
    }

    /// Handles the key. Returns the new index (which may be the same) when the
    /// key belongs to the composite's navigation; `None` leaves the key to the
    /// caller. The internal index is updated.
    pub fn handle_key(&mut self, key: KeyCode, disabled: impl Fn(usize) -> bool) -> Option<usize> {
        use KeyCode as K;
        let (prev, next, up, down) = match self.orientation {
            RovingOrientation::Vertical => (K::ArrowUp, K::ArrowDown, None, None),
            RovingOrientation::Horizontal => (K::ArrowLeft, K::ArrowRight, None, None),
            RovingOrientation::Grid { columns } => (
                K::ArrowLeft,
                K::ArrowRight,
                Some((K::ArrowUp, -(columns as isize))),
                Some((K::ArrowDown, columns as isize)),
            ),
        };
        if self.count == 0 {
            return None;
        }
        let target = if key == next {
            self.step(1, &disabled)
        } else if key == prev {
            self.step(-1, &disabled)
        } else if let Some((_, d)) = up.filter(|(k, _)| *k == key) {
            self.step(d, &disabled)
        } else if let Some((_, d)) = down.filter(|(k, _)| *k == key) {
            self.step(d, &disabled)
        } else if key == K::Home {
            self.first(&disabled)
        } else if key == K::End {
            self.last(&disabled)
        } else {
            return None;
        };
        if let Some(t) = target {
            self.index = t;
        }
        Some(self.index)
    }
}

/// Type-to-search (APG "type-ahead"): accumulates characters while
/// keys arrive less than `timeout` apart. Expiry is lazy,
/// measured at the instant passed by the caller: no timer and no tick.
#[derive(Debug, Clone)]
pub struct TypeAhead {
    buffer: String,
    last: Option<Instant>,
    /// Maximum interval between keystrokes that still extends the search.
    pub timeout: Duration,
}

impl Default for TypeAhead {
    fn default() -> Self {
        Self::new(Duration::from_millis(500))
    }
}

impl TypeAhead {
    /// Creates a type-ahead search with the given timeout.
    pub fn new(timeout: Duration) -> Self {
        Self {
            buffer: String::new(),
            last: None,
            timeout,
        }
    }

    /// Accumulated text (may be expired until the next key).
    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// Clears the typed text.
    pub fn clear(&mut self) {
        self.buffer.clear();
        self.last = None;
    }

    /// Appends `c` at instant `now`; a buffer older than `timeout`
    /// starts over. Returns the search text.
    pub fn push(&mut self, c: char, now: Instant) -> &str {
        let expired = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > self.timeout);
        if expired {
            self.buffer.clear();
        }
        self.last = Some(now);
        for lower in c.to_lowercase() {
            self.buffer.push(lower);
        }
        &self.buffer
    }

    /// Next item whose label starts with the buffer, starting from `current`.
    /// A buffer of a single repeated character ("bbb") cycles through the
    /// items with that initial, starting after `current`; a longer prefix
    /// starts at `current` itself.
    pub fn find<'a>(
        &self,
        count: usize,
        current: usize,
        label: impl Fn(usize) -> &'a str,
        disabled: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        self.find_map(count, current, |i| (!disabled(i)).then(|| label(i)))
    }

    /// Like [`TypeAhead::find`], but the label is read on demand and may be
    /// owned text (`String`, `Cow`); `label(i)` returns `None` for items
    /// that do not take focus. Same prefix, wrap and repeat rules.
    pub fn find_map<S: AsRef<str>>(
        &self,
        count: usize,
        current: usize,
        label: impl Fn(usize) -> Option<S>,
    ) -> Option<usize> {
        let first = self.buffer.chars().next()?;
        // A single character counts as "repeated": it starts after `current`.
        let repeated = self.buffer.chars().all(|c| c == first);
        let query_len = if repeated {
            first.len_utf8()
        } else {
            self.buffer.len()
        };
        let query = &self.buffer[..query_len];
        let start = if repeated { current + 1 } else { current };
        (0..count)
            .map(|k| (start + k) % count.max(1))
            .find(|&i| label(i).is_some_and(|text| starts_with_ignore_case(text.as_ref(), query)))
    }
}

fn starts_with_ignore_case(text: &str, lower_prefix: &str) -> bool {
    let mut text = text.chars().flat_map(char::to_lowercase);
    lower_prefix.chars().all(|p| text.next() == Some(p))
}

/// Reusable modal focus scope: Tab cycles only among the members and the
/// semantic tree hides the background (see `InteractionManager`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusTrap {
    /// Widget that owns the trap.
    pub owner: WidgetId,
}

impl FocusTrap {
    /// Creates a focus trap owned by `owner`.
    pub fn new(owner: WidgetId) -> Self {
        Self { owner }
    }

    /// Scope with all the semantic widgets of `content` (including itself).
    /// A nested scope declared by the content wins.
    pub fn scope(&self, content: &dyn Widget) -> KeyboardFocusScope {
        if let Some(inner) = content.keyboard_focus_scope() {
            return inner;
        }
        let mut members = Vec::new();
        visit_focus_members(content, &mut |id| members.push(id));
        KeyboardFocusScope {
            owner: self.owner,
            members,
        }
    }
}

/// Visits every id a focus trap around `content` holds: the semantic
/// widgets of `content` (itself included) and, with each one, the parts
/// that focus without being widgets ([`Widget::visit_focus_parts`], such as
/// a range slider's thumbs). [`FocusTrap::scope`] reads this walk.
pub fn visit_focus_members(content: &dyn Widget, visit: &mut dyn FnMut(WidgetId)) {
    crate::core::widget::walk_semantic(content, &mut |w| {
        visit(w.id());
        w.visit_focus_parts(&mut *visit);
    });
}

/// Ids of the focusable hit boxes in `pushed` that belong to no widget
/// under `owner` (itself included, reached through its children or its
/// semantic children) and to no part one of them declares in
/// [`Widget::visit_focus_parts`]. A widget that pushes focusable hit boxes
/// under ids of its own must declare them, or a focus trap around it (a
/// modal dialog) never holds them and Tab cannot reach them. Empty when
/// every box is known. Walks `owner` only when a focusable box carries an
/// id other than its own.
pub fn unknown_focus_parts(
    owner: &dyn Widget,
    pushed: &[crate::core::interaction::WidgetHitBox],
) -> Vec<WidgetId> {
    unknown_focus_parts_with(owner, pushed, &[])
}

/// [`unknown_focus_parts`], with `also_known` ids accepted as well.
fn unknown_focus_parts_with(
    owner: &dyn Widget,
    pushed: &[crate::core::interaction::WidgetHitBox],
    also_known: &[WidgetId],
) -> Vec<WidgetId> {
    fn known_ids(w: &dyn Widget, known: &mut std::collections::HashSet<WidgetId>) {
        if !known.insert(w.id()) {
            return;
        }
        w.visit_focus_parts(&mut |part| {
            known.insert(part);
        });
        for child in w.children() {
            known_ids(child.as_ref(), known);
        }
        w.visit_semantic_children(&mut |child| {
            known_ids(child, known);
            std::ops::ControlFlow::Continue(())
        });
    }
    let own = owner.id();
    let mut foreign: Vec<WidgetId> = pushed
        .iter()
        .filter(|hit| hit.is_focusable && hit.id != own && !also_known.contains(&hit.id))
        .map(|hit| hit.id)
        .collect();
    if foreign.is_empty() {
        return foreign;
    }
    let mut known = std::collections::HashSet::new();
    known_ids(owner, &mut known);
    foreign.retain(|id| !known.contains(id));
    foreign.sort_by_key(|id| id.0);
    foreign.dedup();
    foreign
}

#[cfg(debug_assertions)]
iron_thread_store::thread_store! {
    /// Ids (and declared focus parts) of the widgets an embedded layout
    /// ([`crate::core::subtree`]) walked for hit boxes while an overlay
    /// collect is checked: the content a widget lays out on its own (a
    /// sheet's panel, a dialog's body) is a widget even where the semantic
    /// tree hides it. Emptied when the outermost collect ends.
    static COLLECTED: std::cell::RefCell<Vec<WidgetId>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// How many overlay collects are being checked (nested ones included).
    static CHECKING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Notes a widget an embedded layout walks for its hit boxes, while an
/// overlay collect is checked (debug builds; see
/// [`begin_focus_parts_check`]).
#[cfg(debug_assertions)]
pub(crate) fn note_collected_widget(w: &dyn Widget) {
    if CHECKING.with(std::cell::Cell::get) == 0 {
        return;
    }
    COLLECTED.with(|c| {
        let mut c = c.borrow_mut();
        c.push(w.id());
        w.visit_focus_parts(&mut |part| c.push(part));
    });
}

/// One overlay collect being checked (debug builds). Made by
/// [`begin_focus_parts_check`]; [`FocusPartsCheck::finish`] runs the check.
/// Dropping it, by `finish` or by a panic a failure boundary catches in the
/// middle of the collect, always ends the check: the depth goes back down
/// and the walked list is emptied with the outermost check, so a caught
/// panic cannot leave the list growing every frame.
#[cfg(debug_assertions)]
pub(crate) struct FocusPartsCheck {
    mark: usize,
}

#[cfg(debug_assertions)]
impl Drop for FocusPartsCheck {
    fn drop(&mut self) {
        let depth = CHECKING.with(|c| {
            c.set(c.get().saturating_sub(1));
            c.get()
        });
        if depth == 0 {
            COLLECTED.with(|c| c.borrow_mut().clear());
        }
    }
}

/// Starts checking the overlay collect of a widget; the walked widgets are
/// read from this point by [`FocusPartsCheck::finish`].
#[cfg(debug_assertions)]
pub(crate) fn begin_focus_parts_check() -> FocusPartsCheck {
    CHECKING.with(|c| c.set(c.get() + 1));
    FocusPartsCheck {
        mark: COLLECTED.with(|c| c.borrow().len()),
    }
}

#[cfg(debug_assertions)]
impl FocusPartsCheck {
    /// Debug builds check, for each widget whose overlay hit boxes the frame
    /// collects, that every focusable box it pushed belongs to a widget
    /// (under it, or walked by its collect since the check began) or to a
    /// declared focus part (see [`unknown_focus_parts`]). It runs in every
    /// test that draws a frame, so a widget with virtual focusable parts and
    /// no `visit_focus_parts` fails its own tests instead of losing Tab in a
    /// modal.
    pub(crate) fn finish(
        self,
        owner: &dyn Widget,
        pushed: &[crate::core::interaction::WidgetHitBox],
    ) {
        let unknown = COLLECTED.with(|c| {
            let c = c.borrow();
            unknown_focus_parts_with(owner, pushed, c.get(self.mark..).unwrap_or_default())
        });
        drop(self);
        debug_assert!(
            unknown.is_empty(),
            "{} {:?} pushed focusable hit boxes {:?} that belong to no widget: \
             declare them in `Widget::visit_focus_parts` (or forward it from a wrapper)",
            owner.widget_type_name(),
            owner.id(),
            unknown
        );
    }
}

#[cfg(all(test, debug_assertions))]
mod focus_parts_check_tests {
    use super::*;

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "catches a panic; wasm32 aborts")]
    fn a_panic_inside_a_checked_collect_still_ends_the_check() {
        let caught = std::panic::catch_unwind(|| {
            let _outer = begin_focus_parts_check();
            let _inner = begin_focus_parts_check();
            COLLECTED.with(|c| c.borrow_mut().push(WidgetId::next()));
            std::panic::resume_unwind(Box::new("a widget failed while collecting its overlay"));
        });
        assert!(caught.is_err());
        assert_eq!(CHECKING.with(std::cell::Cell::get), 0);
        assert!(COLLECTED.with(|c| c.borrow().is_empty()));
    }
}

/// Remembers who had focus before a popup or dialog so it can be given back
/// on close.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FocusRestore {
    saved: Option<WidgetId>,
}

impl FocusRestore {
    /// Creates a restorer with no saved focus.
    pub fn new() -> Self {
        Self::default()
    }

    /// Saves the current focus; a second call does not overwrite the first
    /// saved focus (nested opens return to the original focus).
    pub fn save(&mut self, focused: Option<WidgetId>) {
        if self.saved.is_none() {
            self.saved = focused;
        }
    }

    /// Focus saved by `save`, if any.
    pub fn saved(&self) -> Option<WidgetId> {
        self.saved
    }

    /// Focus to give back, if the widget still exists (`alive`); clears the state.
    pub fn take(&mut self, alive: impl Fn(WidgetId) -> bool) -> Option<WidgetId> {
        self.saved.take().filter(|id| alive(*id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::engine::LayoutBoxes;

    #[test]
    fn every_vk_round_trips_and_names_parse_back() {
        for key in KeyCode::ALL {
            assert_eq!(KeyCode::from_vk(key.vk()), Some(*key));
            assert_eq!(KeyCode::from_name(key.name()), Some(*key), "{key:?}");
        }
        assert_eq!(KeyCode::from_vk(0), None);
        assert_eq!(KeyCode::from_name("esc"), Some(KeyCode::Escape));
    }

    /// The rule `vk_types_text` had before the table,
    /// kept here as the reference the table must reproduce for every code.
    fn types_text_before_the_table(vk: u32) -> bool {
        matches!(vk, 32 | 48..=57 | 65..=90 | 96..=107 | 109..=111 | 186..=192 | 219..=223 | 226)
    }

    #[test]
    fn the_table_types_text_for_exactly_the_codes_the_old_rule_did() {
        for vk in 0..=1000 {
            assert_eq!(
                vk_types_text(vk),
                types_text_before_the_table(vk),
                "vk {vk}"
            );
        }
    }

    #[test]
    fn the_table_has_unique_codes_and_names_and_every_alias_resolves() {
        for (i, a) in KeyCode::ALL.iter().enumerate() {
            for b in &KeyCode::ALL[i + 1..] {
                assert_ne!(a.vk(), b.vk(), "{a:?} and {b:?} share a code");
                assert!(!a.name().eq_ignore_ascii_case(b.name()), "{a:?} and {b:?}");
            }
            for alias in a.aliases() {
                assert_eq!(KeyCode::from_name(alias), Some(*a), "alias {alias:?}");
                assert_eq!(
                    *alias,
                    alias.to_ascii_lowercase(),
                    "alias {alias:?} is lowercase"
                );
            }
        }
        assert!(
            KeyCode::ALL.windows(2).all(|w| w[0].vk() < w[1].vk()),
            "VK order"
        );
    }

    #[test]
    fn old_names_keep_working_next_to_the_official_ones() {
        for (old, official) in [
            ("ArrowLeft", "Left"),
            ("ArrowUp", "Up"),
            ("ArrowRight", "Right"),
            ("ArrowDown", "Down"),
            ("Esc", "Escape"),
            ("Return", "Enter"),
            ("Del", "Delete"),
            ("Control", "Ctrl"),
            ("Spacebar", "Space"),
        ] {
            let by_old = KeyCode::from_name(old);
            assert!(by_old.is_some(), "{old}");
            assert_eq!(by_old, KeyCode::from_name(official), "{old}");
            assert_eq!(by_old.map(KeyCode::name), Some(official), "{old}");
        }
        assert_eq!(
            KeyCode::from_name(" "),
            None,
            "a blank is no key, as before"
        );
    }

    #[test]
    fn the_punctuation_keys_parse_by_name_and_by_character() {
        for (vk, name, character) in [
            (186, "Semicolon", ";"),
            (187, "Equal", "="),
            (188, "Comma", ","),
            (189, "Minus", "-"),
            (190, "Period", "."),
            (191, "Slash", "/"),
            (192, "Backquote", "`"),
            (219, "BracketLeft", "["),
            (220, "Backslash", "\\"),
            (221, "BracketRight", "]"),
            (222, "Quote", "'"),
        ] {
            let key = KeyCode::from_vk(vk);
            assert_eq!(key.map(KeyCode::name), Some(name));
            assert_eq!(KeyCode::from_name(character), key, "{character}");
            assert!(key.is_some_and(KeyCode::is_punctuation));
        }
        assert_eq!(KeyChord::parse("Ctrl+,").map(|c| c.key), Ok(KeyCode::Comma));
    }

    #[test]
    fn chords_parse_display_and_reject_garbage() -> Result<(), KeyChordError> {
        let c = KeyChord::parse("shift+ctrl+p")?;
        assert_eq!(c, KeyChord::new(KeyCode::P).ctrl().shift());
        assert_eq!(c.display(KeyPlatform::Other), "Ctrl+Shift+P");
        assert_eq!(KeyChord::parse("Alt+F4")?.display(KeyPlatform::Mac), "⌥F4");
        assert_eq!(KeyChord::parse("Ctrl"), Err(KeyChordError::MissingKey));
        assert_eq!(KeyChord::parse("A+B"), Err(KeyChordError::TwoKeys));
        assert_eq!(KeyChord::parse("Ctrl+A+B"), Err(KeyChordError::TwoKeys));
        assert!(matches!(
            KeyChord::parse("Ctrl+Nada"),
            Err(KeyChordError::UnknownKey(_))
        ));
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: 80,
            shift: true,
            ctrl: true,
            alt: false,
        });
        assert!(c.matches(&event));
        assert!(!KeyChord::new(KeyCode::P).matches(&event));
        Ok(())
    }

    /// Audit 84, finding 1: the MCP server had its own chord reader and
    /// error, which took `Ctrl+A+B` as `Ctrl+B`. It now reads through
    /// [`KeyChord::parse_scriptable`], so what it needs lives here.
    #[test]
    fn scriptable_chords_and_padded_function_keys() -> Result<(), KeyChordError> {
        assert_eq!(KeyChord::parse("F01")?, KeyChord::parse("F1")?);
        assert_eq!(
            KeyChord::parse("Alt+f04")?,
            KeyChord::new(KeyCode::F4).alt()
        );
        for bad in ["F00", "F013", "F0", "F0a"] {
            assert!(
                matches!(KeyChord::parse(bad), Err(KeyChordError::UnknownKey(_))),
                "{bad}"
            );
        }
        assert_eq!(
            KeyChord::parse_scriptable("Ctrl+Shift+Z")?,
            KeyChord::new(KeyCode::Z).ctrl().shift()
        );
        assert_eq!(
            KeyChord::parse_scriptable("CapsLock"),
            Err(KeyChordError::NotScriptable(KeyCode::CapsLock))
        );
        assert_eq!(
            KeyChord::parse_scriptable("Ctrl+A+B"),
            Err(KeyChordError::TwoKeys)
        );
        assert_eq!(
            KeyChordError::NotScriptable(KeyCode::NumLock).to_string(),
            "key NumLock cannot be pressed by a script"
        );
        Ok(())
    }

    #[test]
    fn registry_detects_conflicts_and_prefers_the_innermost_scope() {
        let save = KeyChord::new(KeyCode::S).ctrl();
        let (outer, inner) = (WidgetId::next(), WidgetId::next());
        let mut r = ShortcutRegistry::new();
        assert!(r.register(save, ShortcutScope::Global, "global").is_ok());
        assert!(r
            .register(save, ShortcutScope::Widget(inner), "inner")
            .is_ok());
        let conflict = r.register(save, ShortcutScope::Global, "outra");
        assert_eq!(conflict.map_err(|c| c.existing), Err("global"));
        assert_eq!(r.shadowed().len(), 1);
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: 83,
            shift: false,
            ctrl: true,
            alt: false,
        });
        assert_eq!(r.resolve(&event, &[outer, inner]), Some(&"inner"));
        assert_eq!(r.resolve(&event, &[outer]), Some(&"global"));
        assert_eq!(r.unregister(save, ShortcutScope::Global), Some("global"));
        assert_eq!(r.resolve(&event, &[outer]), None);
    }

    #[test]
    fn roving_focus_wraps_skips_disabled_and_handles_grids() {
        let disabled = |i: usize| i == 1;
        let mut v = RovingFocus::vertical(4);
        assert_eq!(v.handle_key(KeyCode::ArrowDown, disabled), Some(2));
        assert_eq!(v.handle_key(KeyCode::ArrowDown, disabled), Some(3));
        assert_eq!(v.handle_key(KeyCode::ArrowDown, disabled), Some(0));
        assert_eq!(v.handle_key(KeyCode::ArrowUp, disabled), Some(3));
        assert_eq!(v.handle_key(KeyCode::Home, |i| i == 0), Some(1));
        assert_eq!(v.handle_key(KeyCode::End, |i| i == 3), Some(2));
        assert_eq!(v.handle_key(KeyCode::ArrowLeft, disabled), None);
        let mut h = RovingFocus::horizontal(3).with_wrap(false);
        assert_eq!(h.handle_key(KeyCode::ArrowLeft, |_| false), Some(0));
        assert_eq!(h.handle_key(KeyCode::ArrowRight, |_| false), Some(1));
        let mut g = RovingFocus::grid(9, 3).with_index(4);
        assert_eq!(g.handle_key(KeyCode::ArrowDown, |_| false), Some(7));
        assert_eq!(g.handle_key(KeyCode::ArrowUp, |_| false), Some(4));
        assert_eq!(g.handle_key(KeyCode::ArrowRight, |_| false), Some(5));
        let mut empty = RovingFocus::vertical(0);
        assert_eq!(empty.handle_key(KeyCode::ArrowDown, |_| false), None);
    }

    #[test]
    fn type_ahead_accumulates_cycles_and_expires_lazily() {
        let labels = ["Banana", "Abacate", "Amora", "Acerola", "Bergamota"];
        let label = |i: usize| labels[i];
        let t0 = Instant::now();
        let at = |ms: u64| t0.checked_add(Duration::from_millis(ms)).unwrap_or(t0);
        let mut t = TypeAhead::default();
        t.push('a', at(0));
        assert_eq!(t.find(5, 0, label, |_| false), Some(1));
        t.push('a', at(100));
        assert_eq!(t.find(5, 1, label, |_| false), Some(2));
        t.push('m', at(200));
        assert_eq!(t.buffer(), "aam");
        t.clear();
        t.push('a', at(300));
        t.push('m', at(400));
        assert_eq!(t.find(5, 0, label, |_| false), Some(2));
        // After 600 ms, the buffer starts over.
        assert_eq!(t.push('b', at(1000)), "b");
        assert_eq!(t.find(5, 0, label, |_| false), Some(4));
        assert_eq!(t.find(5, 0, label, |i| i == 4), Some(0));
    }

    #[test]
    fn focus_restore_keeps_the_origin_and_drops_dead_widgets() {
        let (a, b) = (WidgetId::next(), WidgetId::next());
        let mut r = FocusRestore::new();
        r.save(Some(a));
        r.save(Some(b));
        assert_eq!(r.take(|_| true), Some(a));
        assert_eq!(r.take(|_| true), None);
        r.save(Some(b));
        assert_eq!(r.take(|_| false), None);
    }

    /// A widget whose parts take the focus under ids of their own (one hit
    /// box each, focusable), declared in `visit_focus_parts` or not.
    #[derive(Debug)]
    struct Parted {
        id: WidgetId,
        parts: Vec<WidgetId>,
        declared: bool,
        focusable: bool,
    }

    impl Parted {
        #[cfg_attr(feature = "inspector", track_caller)]
        fn new(declared: bool) -> Self {
            Self {
                id: WidgetId::next(),
                parts: vec![WidgetId::next(), WidgetId::next()],
                declared,
                focusable: true,
            }
        }
        fn boxes(&self) -> Vec<crate::core::interaction::WidgetHitBox> {
            let mut hits = Vec::new();
            self.collect_overlay_hit_boxes(
                LayoutRect::new(0.0, 0.0, 100.0, 20.0),
                LayoutRect::new(0.0, 0.0, 800.0, 600.0),
                &mut hits,
                &mut LayoutBoxes::default(),
            );
            hits
        }
    }

    use crate::layout::engine::LayoutRect;

    impl Widget for Parted {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(
            &mut self,
            engine: &mut crate::layout::engine::LayoutEngine,
            _: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            engine.fallback_leaf_node()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn is_hit_testable(&self) -> bool {
            false
        }
        fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
            if self.declared {
                for id in &self.parts {
                    visit(*id);
                }
            }
        }
        fn collect_overlay_hit_boxes(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            hits: &mut Vec<crate::core::interaction::WidgetHitBox>,
            _: &mut LayoutBoxes,
        ) {
            for id in &self.parts {
                hits.push(crate::core::interaction::WidgetHitBox {
                    geometry: None,
                    id: *id,
                    rect,
                    clip,
                    z_layer: 0,
                    is_focusable: self.focusable,
                });
            }
        }
    }

    #[test]
    fn undeclared_focusable_parts_are_reported_and_declared_ones_are_not() {
        let forgot = Parted::new(false);
        assert_eq!(unknown_focus_parts(&forgot, &forgot.boxes()), forgot.parts);
        let declared = Parted::new(true);
        assert!(unknown_focus_parts(&declared, &declared.boxes()).is_empty());
        // Parts that do not take the focus need no declaration.
        let inert = Parted {
            focusable: false,
            ..Parted::new(false)
        };
        assert!(unknown_focus_parts(&inert, &inert.boxes()).is_empty());
        // The trap holds what the check accepts.
        let scope = FocusTrap::new(WidgetId::next()).scope(&declared);
        for part in &declared.parts {
            assert!(scope.members.contains(part));
        }
        // A semantic child's parts are known to the parent that forwards
        // their boxes (a wrapper painting its child's overlay).
        let parent = crate::core::widget::FlexContainer::row().with_child(Parted::new(true));
        let child = parent.children().first().map(|c| c.as_ref());
        let boxes = child
            .and_then(|c| c.as_any().downcast_ref::<Parted>())
            .map(Parted::boxes)
            .unwrap_or_default();
        assert_eq!(boxes.len(), 2);
        assert!(unknown_focus_parts(&parent, &boxes).is_empty());
    }

    /// The frame itself checks: a widget that forgets `visit_focus_parts`
    /// fails the first test that draws it (debug builds).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "belong to no widget")]
    fn a_frame_with_undeclared_focus_parts_fails_in_debug() {
        let mut root: Box<dyn Widget> =
            Box::new(crate::core::widget::FlexContainer::col().with_child(Parted::new(false)));
        let _ = draw(&mut root);
    }

    #[test]
    fn a_frame_with_declared_focus_parts_draws() {
        let mut root: Box<dyn Widget> =
            Box::new(crate::core::widget::FlexContainer::col().with_child(Parted::new(true)));
        let hits = draw(&mut root);
        assert_eq!(hits.iter().filter(|h| h.is_focusable).count(), 2);
    }

    /// One frame of `root` in an 800 x 600 window; its hit boxes.
    fn draw(root: &mut Box<dyn Widget>) -> Vec<crate::core::interaction::WidgetHitBox> {
        let mut engine = crate::layout::engine::LayoutEngine::new();
        let (mut main, mut text, mut overlay, mut overlay_text) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
        crate::core::widget::render_widget_tree(
            root,
            &mut engine,
            &crate::css::values::CssContext::new(800.0, 600.0),
            &crate::core::theme::ThemeManager::default(),
            800.0,
            600.0,
            &mut crate::core::widget::RenderOutput::new(
                &mut main,
                &mut text,
                &mut overlay,
                &mut overlay_text,
                &mut hits,
                &mut boxes,
            ),
        );
        hits
    }
}

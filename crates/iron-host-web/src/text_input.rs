//! Pure translation rules of the browser text input bridge.
//!
//! The bridge (`ime_bridge`, wasm32 only) owns a hidden `<input>`; this module
//! decides, from plain data, what each DOM event means for the engine. It has
//! no dependency on the DOM, so every rule is unit-tested on the desktop.
//!
//! The engine already receives text from two sources: key presses (winit's
//! `KeyboardInput` with the layout's character, which is how accents from a
//! physical keyboard work) and the input method (`Ime::Preedit` /
//! `Ime::Commit`). The bridge keeps both paths and makes sure a character
//! reaches the engine exactly once:
//!
//! * a key the layout turns into text is forwarded as a key event and its
//!   default is prevented, so the `<input>` never inserts it;
//! * everything produced by an input method (composition, soft keyboard,
//!   dictation, emoji picker) is not forwarded as keys; it arrives through
//!   `compositionupdate/end` or `beforeinput` and goes to the engine as
//!   preedit/commit.

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::text_input::{
    AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
};

/// What a `keydown` / `keyup` looks like, reduced to the facts the rules need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyInfo<'a> {
    /// `KeyboardEvent.key`.
    pub key: &'a str,
    /// `KeyboardEvent.isComposing`.
    pub composing: bool,
    /// Legacy `keyCode` (229 means "an input method has the key").
    pub key_code: u32,
    /// `ctrlKey`.
    pub ctrl: bool,
    /// `metaKey` (Command on macOS).
    pub meta: bool,
    /// `altKey` (Option on macOS).
    pub alt: bool,
    /// `getModifierState("AltGraph")`.
    pub alt_graph: bool,
    /// `shiftKey`.
    pub shift: bool,
    /// The engine has a widget to move focus to on Tab.
    pub tab_next: bool,
    /// The engine has a widget to move focus to on Shift+Tab.
    pub tab_prev: bool,
}

/// `true` when a Tab press must reach the browser instead of the engine: the
/// engine has no target in that direction, and swallowing the key would trap
/// keyboard focus in the page (WCAG 2.1.2).
pub fn tab_leaves_page(k: &KeyInfo<'_>) -> bool {
    k.key == "Tab"
        && !(k.ctrl || k.meta || k.alt)
        && !(if k.shift { k.tab_prev } else { k.tab_next })
}

/// What the bridge does with a key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDisposition {
    /// An input method owns the key; its text arrives through composition or
    /// `beforeinput` events. Nothing is forwarded.
    Ignore,
    /// Re-dispatch the key on the engine canvas. `prevent` stops the browser's
    /// own action (inserting the character, scrolling, moving focus).
    Forward {
        /// Whether the browser's default action is cancelled.
        prevent: bool,
    },
    /// Ctrl/Cmd+V: hold the key until the `paste` event has delivered the
    /// clipboard text, then forward it (the engine reads the clipboard when
    /// the key arrives).
    AwaitPaste,
}

/// `true` when `key` is a character (what the layout produced) rather than a
/// named key such as `Enter` or `ArrowLeft`. Named keys are ASCII words of two
/// or more letters; characters are one code point or non-ASCII.
pub fn is_text_key(key: &str) -> bool {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (None, _) => false,
        (Some(c), None) => !c.is_control(),
        (Some(_), Some(_)) => !key.is_ascii(),
    }
}

/// `true` for `F1`..`F24`.
pub fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

/// Decides what to do with a `keydown`.
pub fn classify_keydown(k: &KeyInfo<'_>) -> KeyDisposition {
    // The input method owns the key. Chrome reports `Process` / keyCode 229 /
    // `isComposing`; Android keyboards report `Unidentified`; dead keys are
    // completed through composition events.
    if k.composing
        || k.key_code == vk::Process
        || matches!(k.key, "Process" | "Dead" | "Unidentified" | "Compose")
    {
        return KeyDisposition::Ignore;
    }
    if tab_leaves_page(k) {
        return KeyDisposition::Forward { prevent: false };
    }
    let text = is_text_key(k.key);
    // AltGr (Ctrl+Alt on Windows) and Option on macOS type characters.
    if text && (k.alt_graph || (k.ctrl && k.alt)) {
        return KeyDisposition::Forward { prevent: true };
    }
    // Command / Control shortcuts: the engine sees them, the browser keeps its
    // default (copy, cut and paste events depend on it). Paste waits.
    if k.ctrl || k.meta {
        if k.key.eq_ignore_ascii_case("v") && !k.alt {
            return KeyDisposition::AwaitPaste;
        }
        return KeyDisposition::Forward { prevent: false };
    }
    if text {
        return KeyDisposition::Forward { prevent: true };
    }
    // Function keys and Alt+navigation (back/forward) stay with the browser.
    if is_function_key(k.key) || k.alt {
        return KeyDisposition::Forward { prevent: false };
    }
    KeyDisposition::Forward { prevent: true }
}

/// Decides what to do with a `keyup`. Mirrors [`classify_keydown`] except that
/// `AwaitPaste` never applies (the engine reacts to the press).
pub fn classify_keyup(k: &KeyInfo<'_>) -> KeyDisposition {
    match classify_keydown(k) {
        KeyDisposition::AwaitPaste => KeyDisposition::Forward { prevent: false },
        other => other,
    }
}

/// A key the engine should see in place of an `input` event (soft keyboards
/// report Backspace and Enter only as `beforeinput`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntheticKey {
    /// `KeyboardEvent.key` (for tests and logs).
    pub key: &'static str,
    /// The legacy key code the engine understands (`KeyDown::key_code`).
    pub key_code: u32,
    /// Control held (word-wise deletion).
    pub ctrl: bool,
}

/// Meaning of a `beforeinput` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    /// Leave it alone (a composition is running; the composition events own it).
    None,
    /// Cancel the browser's edit and send nothing (the engine got it another way).
    Cancel,
    /// Cancel the edit and commit this text, like `Ime::Commit`.
    Commit(String),
    /// Cancel the edit and press (and release) this key.
    Key(SyntheticKey),
}

const BACKSPACE: SyntheticKey = SyntheticKey {
    key: "Backspace",
    key_code: vk::Backspace,
    ctrl: false,
};
const DELETE: SyntheticKey = SyntheticKey {
    key: "Delete",
    key_code: vk::Delete,
    ctrl: false,
};
const ENTER: SyntheticKey = SyntheticKey {
    key: "Enter",
    key_code: vk::Enter,
    ctrl: false,
};

/// Translates `beforeinput` (`inputType`, `data`). The `<input>` is always
/// empty, so edits never apply to it; each is turned into engine input.
pub fn translate_beforeinput(input_type: &str, data: Option<&str>, composing: bool) -> InputAction {
    if composing || input_type == "insertCompositionText" {
        return InputAction::None;
    }
    match input_type {
        "insertText" | "insertReplacementText" | "insertFromYank" => match data {
            Some(text) if !text.is_empty() => InputAction::Commit(text.to_owned()),
            _ => InputAction::Cancel,
        },
        "insertLineBreak" | "insertParagraph" => InputAction::Key(ENTER),
        "deleteContentBackward" | "deleteBackward" => InputAction::Key(BACKSPACE),
        "deleteContentForward" | "deleteForward" => InputAction::Key(DELETE),
        "deleteWordBackward" => InputAction::Key(SyntheticKey {
            ctrl: true,
            ..BACKSPACE
        }),
        "deleteWordForward" => InputAction::Key(SyntheticKey {
            ctrl: true,
            ..DELETE
        }),
        // Paste has its own event; undo/redo and the rest belong to the engine.
        _ => InputAction::Cancel,
    }
}

/// Phase of a composition event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositionPhase {
    /// `compositionstart`.
    Start,
    /// `compositionupdate`.
    Update,
    /// `compositionend`.
    End,
}

/// What the engine receives for a composition event, in this order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImeEvents {
    /// `Ime::Preedit(text, cursor)`; `None` for no event.
    pub preedit: Option<(String, Option<(usize, usize)>)>,
    /// `Ime::Commit(text)`; `None` for no event.
    pub commit: Option<String>,
}

/// Translates a composition event the way winit reports an input method on
/// the desktop: updates are `Preedit(text, cursor at the end)`, the end is an
/// empty preedit followed by `Commit(text)` (nothing is committed when the
/// composition was cancelled). The cursor is a byte offset, as in winit.
pub fn translate_composition(phase: CompositionPhase, data: &str) -> ImeEvents {
    match phase {
        CompositionPhase::Start => ImeEvents::default(),
        CompositionPhase::Update => ImeEvents {
            preedit: Some((
                data.to_owned(),
                (!data.is_empty()).then_some((data.len(), data.len())),
            )),
            commit: None,
        },
        CompositionPhase::End => ImeEvents {
            preedit: Some((String::new(), None)),
            commit: (!data.is_empty()).then(|| data.to_owned()),
        },
    }
}

/// What a `paste` event means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteOutcome {
    /// Ctrl/Cmd+V was held back: store `text` as the clipboard, then forward
    /// the held key so the engine pastes it.
    StoreAndReplayKey(String),
    /// Paste without a key (context menu, mobile): commit `text` as typed.
    Commit(String),
    /// Nothing to paste.
    Ignore,
}

/// Decides the outcome of a `paste` event.
pub fn translate_paste(key_held: bool, text: Option<&str>) -> PasteOutcome {
    match (key_held, text) {
        (true, text) => PasteOutcome::StoreAndReplayKey(text.unwrap_or_default().to_owned()),
        (false, Some(text)) if !text.is_empty() => PasteOutcome::Commit(text.to_owned()),
        (false, _) => PasteOutcome::Ignore,
    }
}

/// What `copy` / `cut` write to the system clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardWrite {
    /// Put this text on the clipboard (from the engine's copy, done on the
    /// key press that caused this event).
    Write(String),
    /// Leave the system clipboard untouched.
    Skip,
}

/// Decides the clipboard write for a `copy`/`cut` event. `pending` is the text
/// the engine copied during the key press, if any. A password field never
/// writes, whatever the engine holds.
pub fn translate_copy(password: bool, pending: Option<String>) -> ClipboardWrite {
    match pending {
        Some(text) if !password && !text.is_empty() => ClipboardWrite::Write(text),
        _ => ClipboardWrite::Skip,
    }
}

/// CSS-pixel rectangle of the hidden input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Left, in CSS pixels of the page.
    pub left: f64,
    /// Top, in CSS pixels of the page.
    pub top: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

/// Places the input over the caret so the input method's candidate window
/// opens next to it. `canvas_left/top` are the canvas origin in the page
/// (`getBoundingClientRect`), `caret_*` the engine's caret in logical pixels.
pub fn placement(
    canvas_left: f64,
    canvas_top: f64,
    caret_x: f32,
    caret_y: f32,
    caret_w: f32,
    caret_h: f32,
) -> Placement {
    let finite = |v: f32| if v.is_finite() { f64::from(v) } else { 0.0 };
    Placement {
        left: canvas_left + finite(caret_x),
        top: canvas_top + finite(caret_y),
        width: finite(caret_w).max(1.0),
        height: finite(caret_h).max(1.0),
    }
}

/// Attributes of the hidden input for the focused field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputAttributes {
    /// `type`: `text` or `password`, the two types that keep the text
    /// selection and composition APIs the bridge relies on.
    pub input_type: &'static str,
    /// `inputmode`: the on-screen keyboard; `None` removes the attribute
    /// (the browser's default text keyboard).
    pub input_mode: Option<&'static str>,
    /// `autocomplete`.
    pub autocomplete: &'static str,
    /// `enterkeyhint`.
    pub enter_key_hint: &'static str,
    /// `autocapitalize`.
    pub autocapitalize: &'static str,
    /// `autocorrect` (`on` or `off`).
    pub autocorrect: &'static str,
    /// `spellcheck`.
    pub spellcheck: bool,
}

/// `inputmode` of a keyboard kind; `None` for the default text keyboard.
pub fn input_mode(keyboard: KeyboardKind) -> Option<&'static str> {
    match keyboard {
        KeyboardKind::Text | KeyboardKind::Password => None,
        KeyboardKind::Number => Some("numeric"),
        KeyboardKind::Decimal => Some("decimal"),
        KeyboardKind::Phone => Some("tel"),
        KeyboardKind::Email => Some("email"),
        KeyboardKind::Url => Some("url"),
        KeyboardKind::Search => Some("search"),
    }
}

/// The `autocomplete` token of an autofill hint (HTML autofill field names).
pub fn autocomplete_token(hint: AutofillHint) -> &'static str {
    match hint {
        AutofillHint::Username => "username",
        AutofillHint::Password => "current-password",
        AutofillHint::NewPassword => "new-password",
        AutofillHint::OneTimeCode => "one-time-code",
        AutofillHint::Email => "email",
        AutofillHint::Name => "name",
        AutofillHint::GivenName => "given-name",
        AutofillHint::FamilyName => "family-name",
        AutofillHint::Phone => "tel",
        AutofillHint::StreetAddress => "street-address",
        AutofillHint::City => "address-level2",
        AutofillHint::Region => "address-level1",
        AutofillHint::PostalCode => "postal-code",
        AutofillHint::Country => "country-name",
        AutofillHint::Organization => "organization",
        AutofillHint::CreditCardNumber => "cc-number",
        AutofillHint::CreditCardExpiry => "cc-exp",
        AutofillHint::CreditCardSecurityCode => "cc-csc",
        AutofillHint::CreditCardName => "cc-name",
        AutofillHint::Birthday => "bday",
        AutofillHint::Url => "url",
    }
}

/// `enterkeyhint` of an Enter action. The platform's choice and a line break
/// are both `enter`, the value the input has always had.
pub fn enter_key_hint(action: EnterAction) -> &'static str {
    match action {
        EnterAction::Default | EnterAction::NewLine => "enter",
        EnterAction::Done => "done",
        EnterAction::Go => "go",
        EnterAction::Next => "next",
        EnterAction::Previous => "previous",
        EnterAction::Search => "search",
        EnterAction::Send => "send",
    }
}

/// `autocapitalize` of a capitalization mode.
pub fn autocapitalize(capitalization: Capitalization) -> &'static str {
    match capitalization {
        Capitalization::None => "off",
        Capitalization::Words => "words",
        Capitalization::Sentences => "sentences",
        Capitalization::Characters => "characters",
    }
}

/// Attributes of the hidden input for a field's text input traits.
///
/// The default traits give the attributes the input is created with
/// (`type=text`, no `inputmode`, `autocomplete=off`, `enterkeyhint=enter`,
/// nothing capitalized, corrected or spell-checked).
///
/// A secret field uses `type=password` so the browser and password managers
/// treat it as one (no suggestions, no input-method history), never
/// capitalizes or corrects, and with no autofill hint says `new-password` so
/// no saved credential is offered into it. The keyboard still follows the
/// traits (`inputmode=numeric` for a PIN).
pub fn attributes(traits: &TextInputTraits) -> InputAttributes {
    let secret = traits.is_secret();
    let assisted = traits.allows_autocorrect();
    InputAttributes {
        input_type: if secret { "password" } else { "text" },
        input_mode: input_mode(traits.keyboard),
        autocomplete: match traits.autofill {
            Some(hint) => autocomplete_token(hint),
            None if secret => "new-password",
            None => "off",
        },
        enter_key_hint: enter_key_hint(traits.resolved_enter()),
        autocapitalize: if secret {
            "off"
        } else {
            autocapitalize(traits.capitalization)
        },
        autocorrect: if assisted { "on" } else { "off" },
        spellcheck: assisted,
    }
}

/// Where DOM focus came from when the canvas gained it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasFocusSource {
    /// The hidden text input (a click on the canvas while typing).
    HiddenInput,
    /// Another element of ours (the accessibility mirror).
    OtherOwned,
    /// Outside the engine (another page element, the window coming back).
    Outside,
}

/// Whether the hidden input must take the keyboard back when the canvas gains
/// DOM focus. A click on the canvas moves DOM focus off the input; while a
/// text widget keeps engine focus nothing else gives it back, because the
/// engine reports only changes of its text focus (the same field with the
/// same caret, for example after a dialog closes, reports nothing) and keys
/// typed on the canvas never become text commits. When the click does move
/// engine focus away, the next frame disables the bridge and returns focus
/// to the canvas. Focus moved by the accessibility mirror stays where it is.
pub fn reclaim_on_canvas_focus(enabled: bool, source: CanvasFocusSource) -> bool {
    enabled && source != CanvasFocusSource::OtherOwned
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click on the canvas while a field is focused used to leave DOM focus
    /// on the canvas (the focus came from our own input): typed keys reached
    /// no text commit until the caret moved.
    #[test]
    fn canvas_focus_from_the_hidden_input_gives_the_keyboard_back() {
        use CanvasFocusSource::*;
        assert!(reclaim_on_canvas_focus(true, HiddenInput));
        assert!(reclaim_on_canvas_focus(true, Outside));
        assert!(!reclaim_on_canvas_focus(true, OtherOwned));
        for source in [HiddenInput, OtherOwned, Outside] {
            assert!(!reclaim_on_canvas_focus(false, source), "{source:?}");
        }
    }

    fn key(key: &str) -> KeyInfo<'_> {
        KeyInfo {
            key,
            ..KeyInfo::default()
        }
    }

    #[test]
    fn text_and_named_keys_are_told_apart() {
        for text in ["a", "A", " ", "é", "你", "ß", "1"] {
            assert!(is_text_key(text), "{text:?}");
        }
        for named in ["Enter", "Backspace", "ArrowLeft", "Dead", "F5", "Shift", ""] {
            assert!(!is_text_key(named), "{named:?}");
        }
        assert!(is_function_key("F5") && is_function_key("F12") && !is_function_key("F0"));
        assert!(!is_function_key("Fn") && !is_function_key("F25"));
    }

    #[test]
    fn typed_characters_are_forwarded_once_and_prevented() {
        assert_eq!(
            classify_keydown(&key("a")),
            KeyDisposition::Forward { prevent: true }
        );
        assert_eq!(
            classify_keydown(&key("é")),
            KeyDisposition::Forward { prevent: true }
        );
        // AltGr+Q on a German layout types "@".
        assert_eq!(
            classify_keydown(&KeyInfo {
                key: "@",
                ctrl: true,
                alt: true,
                ..KeyInfo::default()
            }),
            KeyDisposition::Forward { prevent: true }
        );
        assert_eq!(
            classify_keydown(&KeyInfo {
                key: "å",
                alt: true,
                alt_graph: true,
                ..KeyInfo::default()
            }),
            KeyDisposition::Forward { prevent: true }
        );
    }

    #[test]
    fn input_method_keys_are_never_forwarded() {
        for k in [
            KeyInfo {
                key: "a",
                composing: true,
                ..KeyInfo::default()
            },
            KeyInfo {
                key: "a",
                key_code: 229,
                ..KeyInfo::default()
            },
            key("Process"),
            key("Dead"),
            key("Unidentified"),
        ] {
            assert_eq!(classify_keydown(&k), KeyDisposition::Ignore, "{k:?}");
        }
    }

    #[test]
    fn navigation_keys_pass_through_to_the_engine() {
        for named in [
            "ArrowLeft",
            "ArrowRight",
            "Backspace",
            "Delete",
            "Home",
            "End",
            "Enter",
            "Escape",
            "Shift",
        ] {
            assert_eq!(
                classify_keydown(&key(named)),
                KeyDisposition::Forward { prevent: true },
                "{named}"
            );
        }
    }

    #[test]
    fn tab_is_the_engines_only_when_it_has_somewhere_to_go() {
        let tab = |shift, tab_next, tab_prev| KeyInfo {
            key: "Tab",
            shift,
            tab_next,
            tab_prev,
            ..KeyInfo::default()
        };
        let owned = KeyDisposition::Forward { prevent: true };
        let released = KeyDisposition::Forward { prevent: false };
        // Engine has targets: it keeps Tab and Shift+Tab.
        assert_eq!(classify_keydown(&tab(false, true, true)), owned);
        assert_eq!(classify_keydown(&tab(true, true, true)), owned);
        // No target: the key leaves to the browser (no keyboard trap).
        assert_eq!(classify_keydown(&tab(false, false, false)), released);
        assert_eq!(classify_keydown(&tab(true, false, false)), released);
        assert_eq!(classify_keyup(&tab(false, false, false)), released);
        // Each direction is judged on its own flag.
        assert_eq!(classify_keydown(&tab(false, true, false)), owned);
        assert_eq!(classify_keydown(&tab(true, true, false)), released);
        // Ctrl+Tab stays a shortcut, never reinterpreted.
        let ctrl_tab = KeyInfo {
            ctrl: true,
            ..tab(false, false, false)
        };
        assert!(!tab_leaves_page(&ctrl_tab));
    }

    #[test]
    fn shortcuts_keep_the_browser_default_and_paste_waits() {
        let ctrl = |k| KeyInfo {
            key: k,
            ctrl: true,
            ..KeyInfo::default()
        };
        let cmd = |k| KeyInfo {
            key: k,
            meta: true,
            ..KeyInfo::default()
        };
        assert_eq!(
            classify_keydown(&ctrl("c")),
            KeyDisposition::Forward { prevent: false }
        );
        assert_eq!(
            classify_keydown(&ctrl("x")),
            KeyDisposition::Forward { prevent: false }
        );
        assert_eq!(classify_keydown(&ctrl("v")), KeyDisposition::AwaitPaste);
        assert_eq!(classify_keydown(&ctrl("V")), KeyDisposition::AwaitPaste);
        assert_eq!(classify_keydown(&cmd("v")), KeyDisposition::AwaitPaste);
        assert_eq!(
            classify_keydown(&cmd("a")),
            KeyDisposition::Forward { prevent: false }
        );
        // The release of V does not wait for anything.
        assert_eq!(
            classify_keyup(&ctrl("v")),
            KeyDisposition::Forward { prevent: false }
        );
    }

    #[test]
    fn function_keys_and_alt_navigation_stay_with_the_browser() {
        assert_eq!(
            classify_keydown(&key("F5")),
            KeyDisposition::Forward { prevent: false }
        );
        assert_eq!(
            classify_keydown(&KeyInfo {
                key: "ArrowLeft",
                alt: true,
                ..KeyInfo::default()
            }),
            KeyDisposition::Forward { prevent: false }
        );
    }

    #[test]
    fn soft_keyboard_text_is_committed_not_typed_twice() {
        assert_eq!(
            translate_beforeinput("insertText", Some("olá"), false),
            InputAction::Commit("olá".into())
        );
        assert_eq!(
            translate_beforeinput("insertReplacementText", Some("hello"), false),
            InputAction::Commit("hello".into())
        );
        assert_eq!(
            translate_beforeinput("insertText", None, false),
            InputAction::Cancel
        );
        assert_eq!(
            translate_beforeinput("insertText", Some(""), false),
            InputAction::Cancel
        );
        // During a composition the composition events own the text.
        assert_eq!(
            translate_beforeinput("insertCompositionText", Some("ni"), true),
            InputAction::None
        );
        assert_eq!(
            translate_beforeinput("insertText", Some("x"), true),
            InputAction::None
        );
    }

    #[test]
    fn soft_keyboard_editing_becomes_key_presses() {
        let key = |input_type: &str| match translate_beforeinput(input_type, None, false) {
            InputAction::Key(k) => Some((k.key, k.key_code, k.ctrl)),
            _ => None,
        };
        assert_eq!(key("deleteContentBackward"), Some(("Backspace", 8, false)));
        assert_eq!(key("deleteContentForward"), Some(("Delete", 46, false)));
        assert_eq!(key("deleteWordBackward"), Some(("Backspace", 8, true)));
        assert_eq!(key("insertLineBreak"), Some(("Enter", 13, false)));
        assert_eq!(
            translate_beforeinput("insertFromPaste", Some("x"), false),
            InputAction::Cancel
        );
        assert_eq!(
            translate_beforeinput("historyUndo", None, false),
            InputAction::Cancel
        );
    }

    #[test]
    fn composition_matches_what_winit_reports_on_the_desktop() {
        assert_eq!(
            translate_composition(CompositionPhase::Start, ""),
            ImeEvents::default()
        );
        let update = translate_composition(CompositionPhase::Update, "ni");
        assert_eq!(update.preedit, Some(("ni".into(), Some((2, 2)))));
        assert_eq!(update.commit, None);
        // Byte offsets, not characters.
        let update = translate_composition(CompositionPhase::Update, "你");
        assert_eq!(update.preedit, Some(("你".into(), Some((3, 3)))));
        let end = translate_composition(CompositionPhase::End, "你");
        assert_eq!(end.preedit, Some((String::new(), None)));
        assert_eq!(end.commit, Some("你".into()));
        // A cancelled composition commits nothing.
        let cancelled = translate_composition(CompositionPhase::End, "");
        assert_eq!(cancelled.commit, None);
        assert_eq!(cancelled.preedit, Some((String::new(), None)));
    }

    #[test]
    fn paste_waits_for_the_clipboard_before_the_key_reaches_the_engine() {
        assert_eq!(
            translate_paste(true, Some("colado")),
            PasteOutcome::StoreAndReplayKey("colado".into())
        );
        assert_eq!(
            translate_paste(true, None),
            PasteOutcome::StoreAndReplayKey(String::new())
        );
        assert_eq!(
            translate_paste(false, Some("menu")),
            PasteOutcome::Commit("menu".into())
        );
        assert_eq!(translate_paste(false, Some("")), PasteOutcome::Ignore);
        assert_eq!(translate_paste(false, None), PasteOutcome::Ignore);
    }

    #[test]
    fn passwords_never_reach_the_system_clipboard() {
        assert_eq!(
            translate_copy(false, Some("abc".into())),
            ClipboardWrite::Write("abc".into())
        );
        assert_eq!(
            translate_copy(true, Some("segredo".into())),
            ClipboardWrite::Skip
        );
        assert_eq!(translate_copy(false, None), ClipboardWrite::Skip);
        assert_eq!(
            translate_copy(false, Some(String::new())),
            ClipboardWrite::Skip
        );
    }

    #[test]
    fn the_input_sits_on_the_caret() {
        let p = placement(10.0, 20.0, 100.0, 50.0, 0.0, 18.0);
        assert_eq!(
            p,
            Placement {
                left: 110.0,
                top: 70.0,
                width: 1.0,
                height: 18.0
            }
        );
        let broken = placement(0.0, 0.0, f32::NAN, f32::INFINITY, -3.0, f32::NAN);
        assert_eq!(broken.left, 0.0);
        assert_eq!(broken.width, 1.0);
        assert_eq!(broken.height, 1.0);
    }

    #[test]
    fn password_fields_are_password_inputs() {
        let normal = attributes(&TextInputTraits::new());
        let secret = attributes(&TextInputTraits::password());
        assert_eq!(normal.input_type, "text");
        assert_eq!(secret.input_type, "password");
        assert_eq!(secret.autocomplete, "new-password");
        assert!(!secret.spellcheck);
    }

    /// The default traits must leave the hidden input exactly as
    /// `TextBridge::new` creates it.
    #[test]
    fn default_traits_keep_the_attributes_the_input_is_created_with() {
        assert_eq!(
            attributes(&TextInputTraits::default()),
            InputAttributes {
                input_type: "text",
                input_mode: None,
                autocomplete: "off",
                enter_key_hint: "enter",
                autocapitalize: "off",
                autocorrect: "off",
                spellcheck: false,
            }
        );
    }

    #[test]
    fn each_keyboard_maps_to_its_inputmode() {
        let table = [
            (KeyboardKind::Text, None),
            (KeyboardKind::Number, Some("numeric")),
            (KeyboardKind::Decimal, Some("decimal")),
            (KeyboardKind::Phone, Some("tel")),
            (KeyboardKind::Email, Some("email")),
            (KeyboardKind::Url, Some("url")),
            (KeyboardKind::Search, Some("search")),
            (KeyboardKind::Password, None),
        ];
        assert_eq!(table.len(), KeyboardKind::ALL.len());
        for (keyboard, mode) in table {
            let attrs = attributes(&TextInputTraits::new().with_keyboard(keyboard));
            assert_eq!(attrs.input_mode, mode, "{keyboard:?}");
            assert_eq!(
                attrs.input_type,
                if keyboard == KeyboardKind::Password {
                    "password"
                } else {
                    "text"
                },
                "{keyboard:?}: only text and password keep the selection APIs"
            );
        }
    }

    #[test]
    fn autofill_hints_map_to_distinct_html_tokens() {
        let tokens: std::collections::HashSet<_> = AutofillHint::ALL
            .iter()
            .map(|hint| autocomplete_token(*hint))
            .collect();
        assert_eq!(tokens.len(), AutofillHint::ALL.len());
        assert!(!tokens.contains("off") && !tokens.contains("on"));
        for (hint, token) in [
            (AutofillHint::Username, "username"),
            (AutofillHint::Password, "current-password"),
            (AutofillHint::NewPassword, "new-password"),
            (AutofillHint::OneTimeCode, "one-time-code"),
            (AutofillHint::Email, "email"),
            (AutofillHint::GivenName, "given-name"),
            (AutofillHint::FamilyName, "family-name"),
            (AutofillHint::Phone, "tel"),
            (AutofillHint::StreetAddress, "street-address"),
            (AutofillHint::PostalCode, "postal-code"),
            (AutofillHint::CreditCardNumber, "cc-number"),
        ] {
            assert_eq!(
                attributes(&TextInputTraits::new().with_autofill(hint)).autocomplete,
                token,
                "{hint:?}"
            );
        }
    }

    #[test]
    fn a_secret_field_with_a_hint_lets_the_password_manager_fill_it() {
        let login = attributes(&TextInputTraits::password().with_autofill(AutofillHint::Password));
        assert_eq!(login.input_type, "password");
        assert_eq!(login.autocomplete, "current-password");
        // A numeric PIN: hidden, with the digits keyboard.
        let pin = attributes(
            &TextInputTraits::new()
                .with_keyboard(KeyboardKind::Number)
                .with_secret(true),
        );
        assert_eq!(pin.input_type, "password");
        assert_eq!(pin.input_mode, Some("numeric"));
        assert_eq!(pin.autocomplete, "new-password");
    }

    #[test]
    fn enter_actions_map_to_enterkeyhint() {
        let table = [
            (EnterAction::Default, "enter"),
            (EnterAction::Done, "done"),
            (EnterAction::Go, "go"),
            (EnterAction::Next, "next"),
            (EnterAction::Previous, "previous"),
            (EnterAction::Search, "search"),
            (EnterAction::Send, "send"),
            (EnterAction::NewLine, "enter"),
        ];
        assert_eq!(table.len(), EnterAction::ALL.len());
        for (action, hint) in table {
            assert_eq!(enter_key_hint(action), hint, "{action:?}");
            assert_eq!(
                attributes(&TextInputTraits::new().with_enter(action)).enter_key_hint,
                hint
            );
        }
        // A search field with no explicit action offers to search.
        assert_eq!(
            attributes(&TextInputTraits::new().with_keyboard(KeyboardKind::Search)).enter_key_hint,
            "search"
        );
    }

    #[test]
    fn capitalization_and_correction_follow_the_traits_but_never_a_secret() {
        let table = [
            (Capitalization::None, "off"),
            (Capitalization::Words, "words"),
            (Capitalization::Sentences, "sentences"),
            (Capitalization::Characters, "characters"),
        ];
        assert_eq!(table.len(), Capitalization::ALL.len());
        for (capitalization, value) in table {
            assert_eq!(
                attributes(&TextInputTraits::new().with_capitalization(capitalization))
                    .autocapitalize,
                value
            );
        }
        let prose = attributes(&TextInputTraits::prose());
        assert_eq!(prose.autocorrect, "on");
        assert!(prose.spellcheck);
        assert_eq!(prose.autocapitalize, "sentences");
        assert_eq!(prose.enter_key_hint, "enter");
        let secret = attributes(&TextInputTraits::prose().with_secret(true));
        assert_eq!(secret.autocorrect, "off");
        assert!(!secret.spellcheck);
        assert_eq!(secret.autocapitalize, "off");
        let code = attributes(
            &TextInputTraits::new()
                .with_autocorrect(true)
                .with_autofill(AutofillHint::OneTimeCode),
        );
        assert_eq!(
            code.autocorrect, "off",
            "a sensitive hint is never corrected"
        );
    }
}

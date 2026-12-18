//! Key chords (`Ctrl+Shift+K`) and the text a key types.
//! Split out of `server.rs`.

use super::*;
use iron_engine_core::core::keyboard::{KeyChord, KeyChordError, KeyCode};

/// Key code and modifiers of a chord such as `Shift+Tab`, `Ctrl+Shift+Z`,
/// `Alt+F4` or `ArrowDown`, for `press_keys`.
///
/// The library has one chord reader, [`KeyChord::parse`], and one error,
/// [`KeyChordError`]; this only adds the scriptable-key rule
/// ([`KeyChord::parse_scriptable`]) and converts the result, so a chord the
/// agent sends is read exactly as the command palette reads it.
pub(crate) fn key_chord(chord: &str) -> Result<(u32, KeyModifiers), KeyChordError> {
    let chord = KeyChord::parse_scriptable(chord)?;
    Ok((
        chord.key.vk(),
        KeyModifiers {
            shift: chord.shift,
            ctrl: chord.ctrl,
            alt: chord.alt,
        },
    ))
}

/// The text a key types without Ctrl or Alt (letters, digits, space).
pub(crate) fn typed_text(code: u32, mods: KeyModifiers) -> Option<String> {
    if mods.ctrl || mods.alt {
        return None;
    }
    let key = KeyCode::from_vk(code)?;
    let c = char::from_u32(code)?;
    match key.printable() {
        Some(printable) if printable.is_alphabetic() && mods.shift => Some(c.to_string()),
        Some(printable) if printable.is_alphabetic() => Some(c.to_ascii_lowercase().to_string()),
        Some(_) => Some(c.to_string()),
        None if key == KeyCode::Space => Some(c.to_string()),
        None => None,
    }
}

#[cfg(test)]
mod chord_tests {
    use super::{key_chord, KeyChord, KeyChordError, KeyModifiers};

    #[test]
    fn a_zero_padded_function_key_is_still_accepted() {
        let plain = key_chord("F1").map(|(code, _)| code);
        assert_eq!(plain, Ok(112));
        assert_eq!(key_chord("F01").map(|(code, _)| code), plain);
        assert_eq!(key_chord("Alt+F04").map(|(code, _)| code), Ok(115));
        assert!(key_chord("F00").is_err());
        assert!(key_chord("F013").is_err());
    }

    /// Audit 84, finding 1: the server's own reader took `Ctrl+A+B` as
    /// `Ctrl+B` and had its own `KeyChordError`. It is now the core reader:
    /// the same answer, the same error, for every chord.
    #[test]
    fn press_keys_reads_chords_exactly_as_the_core_reader() {
        for text in [
            "Ctrl+A+B",
            "A+B",
            "Ctrl+Shift",
            "Ctrl+",
            "",
            "Ctrl+Nope",
            "Shift+Tab",
            "ctrl+shift+z",
            "Cmd+K",
            "Alt+F4",
            "F01",
            "ArrowDown",
            "Ctrl+,",
            "CapsLock",
            "Numpad0",
        ] {
            let core = KeyChord::parse_scriptable(text).map(|c| {
                (
                    c.key.vk(),
                    KeyModifiers {
                        shift: c.shift,
                        ctrl: c.ctrl,
                        alt: c.alt,
                    },
                )
            });
            assert_eq!(key_chord(text), core, "{text}");
        }
        assert_eq!(key_chord("Ctrl+A+B"), Err(KeyChordError::TwoKeys));
        assert_eq!(key_chord("Ctrl+Shift"), Err(KeyChordError::MissingKey));
        assert_eq!(
            key_chord("Ctrl+Nope"),
            Err(KeyChordError::UnknownKey("Nope".into()))
        );
        assert!(matches!(
            key_chord("CapsLock"),
            Err(KeyChordError::NotScriptable(_))
        ));
    }
}

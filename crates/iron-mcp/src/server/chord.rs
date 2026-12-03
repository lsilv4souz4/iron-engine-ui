//! Key chords (`Ctrl+Shift+K`) and the text a key types.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

use super::*;
use iron_engine_core::core::keyboard::KeyCode;

/// Key code and Ctrl of a chord such as `Ctrl+S`, `Enter`, `ArrowDown`.
/// Shift and Alt are refused here; [`parse_key_chord`] takes them.
pub fn parse_chord(chord: &str) -> Result<(u32, bool), String> {
    let (code, mods) = parse_key_chord(chord)?;
    if mods.shift || mods.alt {
        return Err("Shift and Alt need parse_key_chord".to_owned());
    }
    Ok((code, mods.ctrl))
}

/// Key code and modifiers of a chord such as `Shift+Tab`, `Ctrl+Shift+Z`,
/// `Alt+F4` or `ArrowDown`.
pub fn parse_key_chord(chord: &str) -> Result<(u32, KeyModifiers), String> {
    let mut mods = KeyModifiers::default();
    let mut key = None;
    for part in chord.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "meta" => mods.ctrl = true,
            "shift" => mods.shift = true,
            "alt" | "option" => mods.alt = true,
            other => key = Some(other.to_owned()),
        }
    }
    let key = key.ok_or("no key in chord")?;
    // The key table names every key, the official name and the old
    // ones (`Left` and `ArrowLeft`); only the keys a script may press count.
    // The parser always took a zero-padded function key (`F01`); callers in
    // production may still send it.
    let unpadded = key
        .strip_prefix('f')
        .and_then(|digits| digits.strip_prefix('0'))
        .filter(|digit| digit.len() == 1 && digit.bytes().all(|b| b.is_ascii_digit()))
        .map(|digit| format!("f{digit}"));
    let code = KeyCode::from_name(unpadded.as_deref().unwrap_or(&key))
        .filter(|k| k.is_scriptable())
        .map(KeyCode::vk)
        .ok_or_else(|| format!("unknown key {key}"))?;
    Ok((code, mods))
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
mod padded_function_key_tests {
    use super::parse_key_chord;

    #[test]
    fn a_zero_padded_function_key_is_still_accepted() {
        let plain = parse_key_chord("F1").map(|(code, _)| code);
        assert_eq!(plain, Ok(112));
        assert_eq!(parse_key_chord("F01").map(|(code, _)| code), plain);
        assert_eq!(parse_key_chord("Alt+F04").map(|(code, _)| code), Ok(115));
        assert!(parse_key_chord("F00").is_err());
        assert!(parse_key_chord("F013").is_err());
    }
}

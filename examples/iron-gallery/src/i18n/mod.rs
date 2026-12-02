//! Language of the gallery's own texts.
//!
//! The gallery is written in English. Each visible text goes through [`tr`](crate::i18n::tr),
//! which returns the Brazilian Portuguese translation while that language is
//! on (settings popover or `--locale=pt-BR`). Texts built with `format!` pick
//! their template with [`is_pt`](crate::i18n::is_pt). The built-in texts of the components follow
//! the locale of the context (`AppContext::set_locale_tag`), set at the same
//! time.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

mod pt_br;

static PORTUGUESE: AtomicBool = AtomicBool::new(false);

/// Switches the gallery's texts to Brazilian Portuguese (`true`) or English.
/// Pages built after the call use the new language.
pub fn set_portuguese(on: bool) {
    PORTUGUESE.store(on, Ordering::Relaxed);
}

/// Whether the gallery's texts are in Brazilian Portuguese.
pub fn is_pt() -> bool {
    PORTUGUESE.load(Ordering::Relaxed)
}

/// `en` in the current language: itself in English, its translation in
/// Portuguese (or itself when the table has none).
pub fn tr(en: &'static str) -> &'static str {
    translate(en, is_pt())
}

/// `en` in Portuguese (`pt`) or English, without reading the global switch.
fn translate(en: &'static str, pt: bool) -> &'static str {
    if !pt {
        return en;
    }
    table().get(en).copied().unwrap_or(en)
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| {
        pt_br::TABLES
            .iter()
            .flat_map(|t| t.iter().copied())
            .collect()
    })
}

/// Every (English, Portuguese) pair, for the tests and the script tools.
pub fn pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    pt_br::TABLES.iter().flat_map(|t| t.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tests never flip the global switch: other tests of the crate run
    // at the same time and expect English.
    #[test]
    fn english_is_the_default_and_portuguese_translates() {
        assert!(!is_pt());
        for (en, pt) in pairs() {
            assert_eq!(translate(en, false), en);
            assert_eq!(translate(en, true), pt);
        }
    }

    #[test]
    fn every_english_text_has_one_translation() {
        let mut seen: HashMap<&str, &str> = HashMap::new();
        for (en, pt) in pairs() {
            if let Some(other) = seen.insert(en, pt) {
                assert_eq!(other, pt, "two translations for {en:?}");
            }
        }
    }
}

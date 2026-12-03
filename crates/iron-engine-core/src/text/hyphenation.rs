//! Automatic hyphenation (CSS `hyphens: auto`) with Liang-style patterns.
//!
//! The patterns are the project's own, embedded and small: Portuguese
//! (`hyphenation/pt.pat`, syllable rules) and English (`hyphenation/en.pat`, a
//! conservative set of double consonants and common suffixes). A pattern such
//! as `1ba` or `b2r` gives every gap between letters a value; the highest
//! value of all matching patterns wins and odd values allow a break (Liang's
//! algorithm, as in TeX). On top of the patterns a break needs at least
//! [`LEFT_MIN`] letters before it, [`RIGHT_MIN`] after it and a vowel on both
//! sides, so a pattern can never leave a fragment without a syllable.
//!
//! The patterns are parsed once per process into a hash map; hyphenating a
//! word allocates its lowercase letters and the gap values.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Letters a word keeps before a hyphenation break.
pub const LEFT_MIN: usize = 2;
/// Letters a word keeps after a hyphenation break.
pub const RIGHT_MIN: usize = 3;

/// Language of the automatic hyphenation patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HyphenationLanguage {
    /// English (en, en-US, en-GB): double consonants and common suffixes.
    English,
    /// Portuguese (pt-BR, pt-PT): syllable rules.
    Portuguese,
}

impl HyphenationLanguage {
    /// Language for a BCP 47 tag (`"pt-BR"`, `"en"`, `"en_US"`); `None` when
    /// there are no patterns for it.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("pt") {
            Some(Self::Portuguese)
        } else if primary.eq_ignore_ascii_case("en") {
            Some(Self::English)
        } else {
            None
        }
    }
    fn source(self) -> &'static str {
        match self {
            Self::English => include_str!("hyphenation/en.pat"),
            Self::Portuguese => include_str!("hyphenation/pt.pat"),
        }
    }
    fn vowels(self) -> &'static str {
        match self {
            Self::English => "aeiouy",
            Self::Portuguese => "aeiouáàâãéêíóôõúü",
        }
    }
    fn patterns(self) -> &'static Patterns {
        static EN: OnceLock<Patterns> = OnceLock::new();
        static PT: OnceLock<Patterns> = OnceLock::new();
        let cell = match self {
            Self::English => &EN,
            Self::Portuguese => &PT,
        };
        cell.get_or_init(|| Patterns::parse(self.source()))
    }
}

/// CSS `hyphens`: where words may break with a hyphen at the end of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Hyphens {
    /// No hyphenation; soft hyphens (U+00AD) are not break opportunities.
    None,
    #[default]
    /// Only at soft hyphens (U+00AD), which then show a hyphen (the default).
    Manual,
    /// Soft hyphens, plus the points the patterns of the language find in
    /// words without a soft hyphen.
    Auto(HyphenationLanguage),
}

/// Parsed patterns: letters of the pattern -> gap values (one more than letters).
struct Patterns {
    map: HashMap<Vec<char>, Vec<u8>>,
    longest: usize,
}

impl Patterns {
    fn parse(source: &str) -> Self {
        let mut map = HashMap::new();
        let mut longest = 0;
        for token in source
            .lines()
            .filter(|line| !line.starts_with('%'))
            .flat_map(str::split_whitespace)
        {
            let mut letters = Vec::new();
            let mut values = vec![0u8];
            for ch in token.chars() {
                if let Some(digit) = ch.to_digit(10) {
                    if let Some(last) = values.last_mut() {
                        *last = digit as u8;
                    }
                } else {
                    letters.push(ch);
                    values.push(0);
                }
            }
            longest = longest.max(letters.len());
            // `1vr` and `v2r` share their letters: keep the highest values.
            let slot: &mut Vec<u8> = map.entry(letters).or_insert_with(|| vec![0; values.len()]);
            for (kept, value) in slot.iter_mut().zip(&values) {
                *kept = (*kept).max(*value);
            }
        }
        Self { map, longest }
    }
}

/// Byte offsets inside `word` where it may break with a hyphen, in order.
///
/// `word` is one word (letters only, as the line breaker passes it); words
/// with a soft hyphen, with fewer than `LEFT_MIN + RIGHT_MIN` letters or
/// written in capitals only (acronyms) give no points.
pub fn hyphenation_points(word: &str, language: HyphenationLanguage) -> Vec<usize> {
    let mut out = Vec::new();
    hyphenation_points_into(word, language, &mut out);
    out
}

/// [`hyphenation_points`] appending to `out` (offsets relative to `word`).
pub(crate) fn hyphenation_points_into(
    word: &str,
    language: HyphenationLanguage,
    out: &mut Vec<usize>,
) {
    let count = word.chars().count();
    if count < LEFT_MIN + RIGHT_MIN
        || word.contains('\u{ad}')
        || !word.chars().any(char::is_lowercase)
    {
        return;
    }
    let patterns = language.patterns();
    // ".word." in lowercase (one char each: the patterns are in NFC lowercase).
    let mut letters = Vec::with_capacity(count + 2);
    letters.push('.');
    letters.extend(word.chars().map(|c| c.to_lowercase().next().unwrap_or(c)));
    letters.push('.');
    let mut values = vec![0u8; letters.len() + 1];
    for start in 0..letters.len() {
        let end = (start + patterns.longest).min(letters.len());
        for stop in start + 1..=end {
            let Some(found) = letters.get(start..stop).and_then(|k| patterns.map.get(k)) else {
                continue;
            };
            for (i, value) in found.iter().enumerate() {
                if let Some(slot) = values.get_mut(start + i) {
                    *slot = (*slot).max(*value);
                }
            }
        }
    }
    let vowels = language.vowels();
    let is_vowel = |c: &char| vowels.contains(*c);
    let lower = letters.get(1..letters.len() - 1).unwrap_or_default();
    let offsets: Vec<usize> = word.char_indices().map(|(i, _)| i).collect();
    // Gap `g` (1-based in `values` after the leading '.') sits before letter `g`.
    for gap in LEFT_MIN..=count.saturating_sub(RIGHT_MIN) {
        if values.get(gap + 1).is_none_or(|v| v % 2 == 0) {
            continue;
        }
        let (left, right) = lower.split_at(gap.min(lower.len()));
        if left.iter().any(is_vowel) && right.iter().any(is_vowel) {
            if let Some(offset) = offsets.get(gap) {
                out.push(*offset);
            }
        }
    }
}

/// Adds to `out` the hyphenation points (byte offsets in `paragraph`) of every
/// run of letters of `paragraph`.
pub(crate) fn paragraph_points(
    paragraph: &str,
    language: HyphenationLanguage,
    out: &mut Vec<usize>,
) {
    let mut start = None;
    let flush = |from: usize, to: usize, out: &mut Vec<usize>| {
        let Some(word) = paragraph.get(from..to) else {
            return;
        };
        let before = out.len();
        hyphenation_points_into(word, language, out);
        for point in out.iter_mut().skip(before) {
            *point += from;
        }
    };
    for (i, ch) in paragraph.char_indices() {
        if ch.is_alphabetic() || ch == '\u{ad}' {
            start.get_or_insert(i);
        } else if let Some(from) = start.take() {
            flush(from, i, out);
        }
    }
    if let Some(from) = start {
        flush(from, paragraph.len(), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(word: &str, language: HyphenationLanguage) -> String {
        let points = hyphenation_points(word, language);
        let mut out = String::new();
        let mut last = 0;
        for p in points {
            out.push_str(&word[last..p]);
            out.push('-');
            last = p;
        }
        out.push_str(&word[last..]);
        out
    }

    #[test]
    fn portuguese_syllables() {
        let pt = HyphenationLanguage::Portuguese;
        for (word, expected) in [
            ("palavra", "pa-la-vra"),
            ("carruagem", "car-rua-gem"),
            ("filhote", "fi-lhote"),
            ("instrução", "ins-tru-ção"),
            ("transporte", "trans-porte"),
            ("hifenização", "hi-fe-ni-za-ção"),
            ("computador", "com-pu-ta-dor"),
            ("excelente", "ex-ce-lente"),
            ("Brasil", "Bra-sil"),
            ("quero", "quero"),
            ("água", "água"),
        ] {
            assert_eq!(split(word, pt), expected, "{word}");
        }
    }

    #[test]
    fn english_is_conservative_and_correct() {
        let en = HyphenationLanguage::English;
        for (word, expected) in [
            ("letter", "let-ter"),
            ("running", "run-ning"),
            ("information", "informa-tion"),
            ("development", "develop-ment"),
            ("carelessness", "care-less-ness"),
            ("beautiful", "beauti-ful"),
            ("question", "ques-tion"),
            ("small", "small"),
            ("plants", "plants"),
            ("NASA", "NASA"),
        ] {
            assert_eq!(split(word, en), expected, "{word}");
        }
    }

    #[test]
    fn soft_hyphen_words_and_short_words_are_left_alone() {
        let pt = HyphenationLanguage::Portuguese;
        assert!(hyphenation_points("pala\u{ad}vra", pt).is_empty());
        assert!(hyphenation_points("casa", pt).is_empty());
        assert_eq!(
            HyphenationLanguage::from_tag("pt-BR"),
            Some(HyphenationLanguage::Portuguese)
        );
        assert_eq!(
            HyphenationLanguage::from_tag("en_US"),
            Some(HyphenationLanguage::English)
        );
        assert_eq!(HyphenationLanguage::from_tag("de"), None);
    }

    #[test]
    fn paragraph_points_are_offsets_of_the_paragraph() {
        let text = "uma palavra";
        let mut out = Vec::new();
        paragraph_points(text, HyphenationLanguage::Portuguese, &mut out);
        assert_eq!(out, vec![6, 8]);
    }
}

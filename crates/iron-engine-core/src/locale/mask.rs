//! Input masks: `(99) 99999-9999`, `999.999.999-99`, `aaa-9*99`.
//!
//! Tokens: `9` ASCII digit, `a` letter, `*` letter or digit. Any other
//! character is a literal; `\` makes the next character literal (`\9`). Parts
//! between `[` and `]` are optional sections: the mask uses the smallest number of sections
//! (left to right) that fits the whole input, so
//! `(99) 9999[9]-9999` formats 10 digits as a landline and 11 as a mobile number.
//!
//! Literals are entered lazily: they only appear when a character comes
//! after them (or when the mask is complete), so the partial input
//! "123" of a CPF shows "123" and not "123.". A literal typed by the user
//! at the right position is accepted; characters that do not fit the next slot are
//! discarded (pasting "123.456.789-01" or "123 456 789 01" gives the same value).

use std::fmt;

/// Syntax error in the mask pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaskError {
    /// `[` without `]`.
    UnclosedSection,
    /// `]` without `[`.
    UnexpectedClose,
    /// `[` inside another section.
    NestedSection,
    /// `\` at the end of the pattern.
    TrailingEscape,
}

impl fmt::Display for MaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MaskError::UnclosedSection => "optional section without `]`",
            MaskError::UnexpectedClose => "`]` without an open section",
            MaskError::NestedSection => "nested optional sections",
            MaskError::TrailingEscape => "`\\` at the end of the pattern",
        })
    }
}

impl std::error::Error for MaskError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Digit,
    Letter,
    Any,
}

impl Slot {
    fn accepts(self, c: char) -> bool {
        match self {
            Slot::Digit => c.is_ascii_digit(),
            Slot::Letter => c.is_alphabetic(),
            Slot::Any => c.is_alphanumeric(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Slot(Slot),
    Literal(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Item {
    token: Token,
    /// Index of the optional section that contains the item.
    section: Option<usize>,
}

/// Compiled mask. `Default` is the empty mask (accepts nothing).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mask {
    items: Vec<Item>,
    sections: usize,
}

/// Result of [`Mask::apply`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MaskedText {
    /// Displayed text, with the literals.
    pub display: String,
    /// Only the typed characters that filled mask slots.
    pub raw: String,
    /// `caret_map[r]` is the caret position (in characters of `display`)
    /// after `r` characters of `raw`; it has `raw.chars().count() + 1`
    /// entries.
    pub caret_map: Vec<usize>,
    /// All required slots of the chosen variant are filled.
    pub complete: bool,
    /// Positions in `display` of all slots of the chosen variant,
    /// filled or not.
    slot_positions: Vec<usize>,
}

impl MaskedText {
    /// Caret position in `display` for a caret in `raw` (clamped to the end).
    pub fn display_caret(&self, raw_caret: usize) -> usize {
        self.caret_map
            .get(raw_caret.min(self.caret_map.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0)
    }

    /// How many characters of `raw` come before the position `display_caret`.
    pub fn raw_caret(&self, display_caret: usize) -> usize {
        self.caret_map
            .iter()
            .skip(1)
            .take_while(|&&position| position <= display_caret)
            .count()
    }

    /// First slot position in `display` at or after `position` (skips
    /// literals when advancing the caret).
    pub fn next_slot(&self, position: usize) -> Option<usize> {
        self.slot_positions.iter().copied().find(|&p| p >= position)
    }

    /// Last slot position before `position` (Backspace over a
    /// literal deletes the previous typed character).
    pub fn prev_slot(&self, position: usize) -> Option<usize> {
        self.slot_positions
            .iter()
            .rev()
            .copied()
            .find(|&p| p < position)
    }
}

impl Mask {
    /// Compiles a pattern (see the module).
    pub fn new(pattern: &str) -> Result<Mask, MaskError> {
        let mut items = Vec::new();
        let mut sections = 0;
        let mut open: Option<usize> = None;
        let mut chars = pattern.chars();
        while let Some(c) = chars.next() {
            let token = match c {
                '[' if open.is_some() => return Err(MaskError::NestedSection),
                '[' => {
                    open = Some(sections);
                    sections += 1;
                    continue;
                }
                ']' if open.is_none() => return Err(MaskError::UnexpectedClose),
                ']' => {
                    open = None;
                    continue;
                }
                '\\' => Token::Literal(chars.next().ok_or(MaskError::TrailingEscape)?),
                '9' => Token::Slot(Slot::Digit),
                'a' => Token::Slot(Slot::Letter),
                '*' => Token::Slot(Slot::Any),
                other => Token::Literal(other),
            };
            items.push(Item {
                token,
                section: open,
            });
        }
        if open.is_some() {
            return Err(MaskError::UnclosedSection);
        }
        Ok(Mask { items, sections })
    }

    /// Formats `input` (free text, pasted or already masked).
    pub fn apply(&self, input: &str) -> MaskedText {
        let mut last = MaskedText::default();
        for included in 0..=self.sections {
            let (result, leftover) = self.run(input, included);
            if !leftover {
                return result;
            }
            last = result;
        }
        last
    }

    /// Only the characters that fill slots (the "raw" value of a text).
    pub fn strip(&self, text: &str) -> String {
        self.apply(text).raw
    }

    /// Shortcut for `self.apply(input).next_slot(position)`.
    pub fn next_slot(&self, input: &str, position: usize) -> Option<usize> {
        self.apply(input).next_slot(position)
    }

    /// Applies the variant with the first `included` optional sections.
    /// Also returns whether usable input was left over after the end.
    fn run(&self, input: &str, included: usize) -> (MaskedText, bool) {
        let active: Vec<Token> = self
            .items
            .iter()
            .filter(|item| item.section.is_none_or(|s| s < included))
            .map(|item| item.token)
            .collect();
        let slot_positions = active
            .iter()
            .enumerate()
            .filter(|(_, token)| matches!(token, Token::Slot(_)))
            .map(|(index, _)| index)
            .collect();
        let mut out = MaskedText {
            slot_positions,
            ..MaskedText::default()
        };
        let mut shown = 0usize;
        let mut p = 0usize;
        let mut leftover = false;
        let emit = |out: &mut MaskedText, shown: &mut usize, from: usize, to: usize| {
            for token in active.get(from..to).unwrap_or_default() {
                if let Token::Literal(c) = token {
                    out.display.push(*c);
                    *shown += 1;
                }
            }
        };
        'input: for c in input.chars() {
            if p >= active.len() {
                if c.is_alphanumeric() {
                    leftover = true;
                    break;
                }
                continue;
            }
            // The user typed one of the pending literals.
            let mut q = p;
            while let Some(Token::Literal(literal)) = active.get(q) {
                if *literal == c {
                    emit(&mut out, &mut shown, p, q + 1);
                    p = q + 1;
                    continue 'input;
                }
                q += 1;
            }
            match active.get(q) {
                Some(Token::Slot(slot)) if slot.accepts(c) => {
                    emit(&mut out, &mut shown, p, q);
                    if out.caret_map.is_empty() {
                        out.caret_map.push(shown);
                    }
                    out.display.push(c);
                    out.raw.push(c);
                    shown += 1;
                    out.caret_map.push(shown);
                    p = q + 1;
                }
                None if c.is_alphanumeric() => {
                    leftover = true;
                    break;
                }
                _ => {}
            }
        }
        out.complete = !active
            .get(p.min(active.len())..)
            .unwrap_or_default()
            .iter()
            .any(|token| matches!(token, Token::Slot(_)));
        if out.complete {
            emit(&mut out, &mut shown, p.min(active.len()), active.len());
        }
        if out.caret_map.is_empty() {
            out.caret_map.push(shown);
        }
        (out, leftover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(pattern: &str) -> Mask {
        match Mask::new(pattern) {
            Ok(mask) => mask,
            Err(error) => {
                assert_eq!(Err::<(), _>(error), Ok(()), "{pattern}");
                Mask::default()
            }
        }
    }

    #[test]
    fn cpf_full_partial_and_dirty_input() {
        let cpf = mask("999.999.999-99");
        let cases: &[(&str, &str, &str, bool)] = &[
            ("", "", "", false),
            ("1", "1", "1", false),
            ("123", "123", "123", false),
            ("1234", "123.4", "1234", false),
            ("123.", "123.", "123", false),
            ("12345678901", "123.456.789-01", "12345678901", true),
            ("123.456.789-01", "123.456.789-01", "12345678901", true),
            ("123 456 789 01", "123.456.789-01", "12345678901", true),
            ("12a3", "123", "123", false),
            ("123456789012", "123.456.789-01", "12345678901", true),
        ];
        for &(input, display, raw, complete) in cases {
            let out = cpf.apply(input);
            assert_eq!(out.display, display, "{input:?}");
            assert_eq!(out.raw, raw, "{input:?}");
            assert_eq!(out.complete, complete, "{input:?}");
            assert_eq!(out.caret_map.len(), raw.chars().count() + 1);
            assert_eq!(cpf.strip(&out.display), raw);
        }
    }

    #[test]
    fn caret_mapping_skips_literals() {
        let cpf = mask("999.999.999-99");
        let out = cpf.apply("1234");
        assert_eq!(out.caret_map, vec![0, 1, 2, 3, 5]);
        assert_eq!(out.display_caret(3), 3);
        assert_eq!(out.display_caret(4), 5);
        assert_eq!(out.display_caret(99), 5);
        assert_eq!(out.raw_caret(0), 0);
        assert_eq!(out.raw_caret(3), 3);
        assert_eq!(out.raw_caret(4), 3);
        assert_eq!(out.raw_caret(5), 4);
        assert_eq!(out.next_slot(3), Some(4));
        assert_eq!(out.next_slot(4), Some(4));
        assert_eq!(out.prev_slot(4), Some(2));
        assert_eq!(out.next_slot(14), None);
        assert_eq!(out.prev_slot(0), None);
        assert_eq!(cpf.next_slot("1234", 7), Some(8));
    }

    #[test]
    fn phone_with_optional_ninth_digit() {
        let phone = mask("(99) 9999[9]-9999");
        let cases: &[(&str, &str, bool)] = &[
            ("", "", false),
            ("(", "(", false),
            ("11", "(11", false),
            ("112", "(11) 2", false),
            ("1123456789", "(11) 2345-6789", true),
            ("11923456789", "(11) 92345-6789", true),
            ("(11) 92345-6789", "(11) 92345-6789", true),
            ("119234567890", "(11) 92345-6789", true),
        ];
        for &(input, display, complete) in cases {
            let out = phone.apply(input);
            assert_eq!(out.display, display, "{input:?}");
            assert_eq!(out.complete, complete, "{input:?}");
        }
        let out = phone.apply("112");
        assert_eq!(out.caret_map, vec![1, 2, 3, 6]);
        assert_eq!(phone.apply("(").caret_map, vec![1]);
        // In the 11-digit variant the hyphen moves one position.
        assert_eq!(phone.apply("11923456789").next_slot(10), Some(11));
        assert_eq!(phone.apply("1123456789").next_slot(9), Some(10));
    }

    #[test]
    fn optional_suffix_and_trailing_literals() {
        let zip = mask("99999[-999]");
        assert_eq!(zip.apply("12345").display, "12345");
        assert!(zip.apply("12345").complete);
        assert_eq!(zip.apply("123456").display, "12345-6");
        assert!(!zip.apply("123456").complete);
        assert_eq!(zip.apply("12345678").display, "12345-678");
        assert!(zip.apply("12345678").complete);

        let pct = mask("99%");
        assert_eq!(pct.apply("1").display, "1");
        assert_eq!(pct.apply("12").display, "12%");
        assert_eq!(pct.apply("12").caret_map, vec![0, 1, 2]);
    }

    #[test]
    fn letters_any_and_escapes() {
        let plate = mask("aaa-9*99");
        let out = plate.apply("abc1d23");
        assert_eq!(out.display, "abc-1d23");
        assert!(out.complete);
        assert_eq!(plate.apply("ab1").display, "ab");
        assert_eq!(plate.apply("ÁBC1").display, "ÁBC-1");

        let escaped = mask("\\9\\a-99");
        assert_eq!(escaped.apply("12").display, "9a-12");
        assert_eq!(escaped.apply("12").raw, "12");
    }

    #[test]
    fn pattern_errors() {
        assert_eq!(Mask::new("99[9"), Err(MaskError::UnclosedSection));
        assert_eq!(Mask::new("99]"), Err(MaskError::UnexpectedClose));
        assert_eq!(Mask::new("[[9]]"), Err(MaskError::NestedSection));
        assert_eq!(Mask::new("9\\"), Err(MaskError::TrailingEscape));
        assert!(!MaskError::NestedSection.to_string().is_empty());
        let empty = Mask::default().apply("123");
        assert_eq!(empty.display, "");
        assert!(empty.complete);
    }
}

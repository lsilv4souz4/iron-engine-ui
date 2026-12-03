//! In-house line breaking: a compact subset of UAX #14 without
//! third-party dependencies.
//!
//! Break opportunities:
//! - after a run of breaking spaces (the spaces hang at the end of the line and
//!   do not count toward its width);
//! - after ZERO WIDTH SPACE, after hyphens/dashes followed by a letter, and
//!   after SOFT HYPHEN;
//! - before and after ideographs, kana, Hangul syllables and emoji, except
//!   before closing punctuation / small kana and after opening punctuation;
//! - never at NO-BREAK SPACE, NARROW NBSP, FIGURE SPACE, WORD JOINER or BOM.
//!
//! A single word wider than the line is split at grapheme boundaries (UAX #29),
//! never inside a grapheme. Mandatory breaks are `\n`, `\r\n` and `\r`.
//! The algorithm is a single pass over graphemes with the advances of one
//! shaped paragraph: O(n) in the paragraph length.

use std::ops::Range;

pub(crate) fn is_break_space(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' | '\u{205f}' | '\u{3000}'
    )
}

fn is_glue(ch: char) -> bool {
    matches!(
        ch,
        '\u{00a0}' | '\u{202f}' | '\u{2007}' | '\u{2060}' | '\u{feff}' | '\u{2011}'
    )
}

fn is_hyphen(ch: char) -> bool {
    matches!(ch, '-' | '\u{2010}' | '\u{2012}' | '\u{2013}')
}

/// Ideographic-like characters: a break is allowed on either side (class ID).
pub(crate) fn is_ideographic(ch: char) -> bool {
    matches!(ch as u32,
        0x2E80..=0x2FFF
        | 0x3040..=0x30FF
        | 0x3100..=0x31BF
        | 0x31F0..=0x31FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9F
        | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF
        | 0x1F900..=0x1FAFF
        | 0x20000..=0x3FFFD)
}

/// No break before these (closing punctuation, small kana, prolonged sound mark).
fn no_break_before(ch: char) -> bool {
    matches!(
        ch,
        ',' | '.'
            | ':'
            | ';'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '%'
            | '\u{2019}'
            | '\u{201d}'
            | '\u{3001}'
            | '\u{3002}'
            | '\u{ff0c}'
            | '\u{ff0e}'
            | '\u{ff1a}'
            | '\u{ff1b}'
            | '\u{ff1f}'
            | '\u{ff01}'
            | '\u{ff09}'
            | '\u{300d}'
            | '\u{300f}'
            | '\u{3011}'
            | '\u{3009}'
            | '\u{300b}'
            | '\u{3015}'
            | '\u{3017}'
            | '\u{3019}'
            | '\u{301b}'
            | '\u{30fc}'
            | '\u{3005}'
            | '\u{303b}'
            | '\u{309d}'
            | '\u{309e}'
            | '\u{30fd}'
            | '\u{30fe}'
            | '\u{30fb}'
            | '\u{3041}'
            | '\u{3043}'
            | '\u{3045}'
            | '\u{3047}'
            | '\u{3049}'
            | '\u{3063}'
            | '\u{3083}'
            | '\u{3085}'
            | '\u{3087}'
            | '\u{308e}'
            | '\u{30a1}'
            | '\u{30a3}'
            | '\u{30a5}'
            | '\u{30a7}'
            | '\u{30a9}'
            | '\u{30c3}'
            | '\u{30e3}'
            | '\u{30e5}'
            | '\u{30e7}'
            | '\u{30ee}'
            | '\u{30f5}'
            | '\u{30f6}'
    )
}

/// No break after these (opening punctuation).
fn no_break_after(ch: char) -> bool {
    matches!(
        ch,
        '(' | '['
            | '{'
            | '\u{2018}'
            | '\u{201c}'
            | '\u{ff08}'
            | '\u{300c}'
            | '\u{300e}'
            | '\u{3010}'
            | '\u{3008}'
            | '\u{300a}'
            | '\u{3014}'
            | '\u{3016}'
            | '\u{3018}'
            | '\u{301a}'
    )
}

/// Is a line break allowed between grapheme `prev` and grapheme `next`?
pub(crate) fn can_break_between(prev: &str, next: &str) -> bool {
    let (Some(a), Some(b)) = (prev.chars().last(), next.chars().next()) else {
        return false;
    };
    if is_glue(a) || is_glue(b) || is_break_space(b) {
        return false;
    }
    if is_break_space(a) || a == '\u{200b}' || a == '\u{00ad}' {
        return true;
    }
    if is_hyphen(a) {
        return b.is_alphabetic();
    }
    if (is_ideographic(a) || is_ideographic(b)) && !no_break_before(b) && !no_break_after(a) {
        return true;
    }
    false
}

/// Breaks one paragraph (no mandatory breaks inside) into byte ranges relative to
/// `paragraph`, given the logical advance of each extended grapheme.
#[cfg(test)]
pub(crate) fn break_paragraph(
    paragraph: &str,
    widths: &[f32],
    max_width: f32,
    out: &mut Vec<Range<usize>>,
    base: usize,
) {
    use unicode_segmentation::UnicodeSegmentation;
    let boundaries: Vec<usize> = paragraph
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain(std::iter::once(paragraph.len()))
        .collect();
    break_at_boundaries(paragraph, &boundaries, widths, max_width, out, base);
}

/// [`break_paragraph`] over grapheme `boundaries` already known (the shaped
/// text keeps them, plus the end): no second segmentation on every reflow
///. Same lines as [`break_paragraph`].
///
/// The width a line restarts with after a break is the sum of the advances
/// since the opportunity, added again from zero in the order [`widest_unit`]
/// adds them (not the line's width minus what came before, which may differ
/// in the last bit), so a width equal to the widest unit never reads as too
/// narrow by a rounding. The sum runs once per line, over the part of the
/// last word already scanned.
pub(crate) fn break_at_boundaries(
    paragraph: &str,
    boundaries: &[usize],
    widths: &[f32],
    max_width: f32,
    out: &mut Vec<Range<usize>>,
    base: usize,
) {
    let max_width = max_width.max(1.0);
    let mut line_start = 0usize;
    let mut line_width = 0.0f32;
    // Last opportunity in the current line: (byte offset, index of the
    // grapheme after it).
    let mut opportunity: Option<(usize, usize)> = None;
    let mut prev: Option<&str> = None;
    for (index, pair) in boundaries.windows(2).enumerate() {
        let (offset, end) = match pair {
            [offset, end] => (*offset, *end),
            _ => continue,
        };
        let Some(grapheme) = paragraph.get(offset..end) else {
            continue;
        };
        let width = widths.get(index).copied().unwrap_or(0.0);
        if let Some(p) = prev {
            if offset > line_start && can_break_between(p, grapheme) {
                opportunity = Some((offset, index));
            }
        }
        prev = Some(grapheme);
        if grapheme.chars().all(is_break_space) {
            // Spaces hang: they never push the line over the width.
            line_width += width;
            continue;
        }
        if offset > line_start && line_width + width > max_width {
            if let Some((at, first)) = opportunity.take().filter(|(at, _)| *at > line_start) {
                out.push(base + line_start..base + at);
                line_start = at;
                line_width = advance(widths, first, index);
            }
            if offset > line_start && line_width + width > max_width {
                // The word alone is wider than the line: split at graphemes.
                out.push(base + line_start..base + offset);
                line_start = offset;
                line_width = 0.0;
            }
            opportunity = None;
        }
        line_width += width;
    }
    out.push(base + line_start..base + paragraph.len());
}

/// The advances of graphemes `from..to`, added from zero in order.
fn advance(widths: &[f32], from: usize, to: usize) -> f32 {
    widths
        .get(from..to)
        .unwrap_or_default()
        .iter()
        .fold(0.0f32, |sum, width| sum + width)
}

/// Hyphenation of [`break_hyphenated`]: automatic points (sorted byte offsets
/// in the paragraph), the width of the hyphen a line broken there shows, and
/// whether soft hyphens (U+00AD) are break opportunities.
pub(crate) struct HyphenRules<'a> {
    pub(crate) points: &'a [usize],
    pub(crate) hyphen_width: f32,
    pub(crate) soft: bool,
}

/// What a boundary between two graphemes offers a line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opportunity {
    /// The line cannot end here.
    No,
    /// The line may end here as it is.
    Plain,
    /// The line may end here and then shows a hyphen, which must fit.
    Hyphen,
}

impl HyphenRules<'_> {
    /// The opportunity between `prev` and `next`; `point` tells that an
    /// automatic hyphenation point sits there. The one rule
    /// [`break_hyphenated`] and [`widest_unit`] read.
    fn opportunity(&self, prev: &str, next: &str, point: bool) -> Opportunity {
        if prev == "\u{ad}" {
            if self.soft {
                Opportunity::Hyphen
            } else {
                Opportunity::No
            }
        } else if can_break_between(prev, next) {
            Opportunity::Plain
        } else if point {
            Opportunity::Hyphen
        } else {
            Opportunity::No
        }
    }
}

/// [`break_at_boundaries`] with hyphenation: the regular opportunities, minus
/// soft hyphens when `rules.soft` is off, plus the automatic points. A line
/// may end at a soft hyphen or a point only if it fits with its hyphen; such
/// lines are flagged. A later opportunity always replaces an earlier one, so
/// a hyphen is used only when the next word part does not fit.
///
/// A hyphen that did not fit where the line stood is tried again when the
/// line then breaks before it: the scan goes back to the break, and
/// the piece that starts the new line gets its hyphen if it fits there.
/// Without that, "a bb\u{ad}cccc" at the width of "cccc" was split inside
/// "cccc", though "bb-" and "cccc" both fit.
pub(crate) fn break_hyphenated(
    paragraph: &str,
    boundaries: &[usize],
    widths: &[f32],
    max_width: f32,
    rules: &HyphenRules<'_>,
    out: &mut Vec<crate::text::layout::WrappedLine>,
    base: usize,
) {
    use crate::text::layout::WrappedLine;
    let max_width = max_width.max(1.0);
    let grapheme_at = |index: usize| -> Option<(usize, &str)> {
        let offset = *boundaries.get(index)?;
        let end = *boundaries.get(index + 1)?;
        Some((offset, paragraph.get(offset..end)?))
    };
    let count = boundaries.len().saturating_sub(1);
    let mut line_start = 0usize;
    let mut line_width = 0.0f32;
    // Last opportunity in the current line: (index of the grapheme after it,
    // its byte offset, hyphen).
    let mut opportunity: Option<(usize, usize, bool)> = None;
    // A hyphen after `opportunity` did not fit where the line stood.
    let mut refused = false;
    let mut prev: Option<&str> = None;
    let mut next_point = 0usize;
    let mut index = 0usize;
    while index < count {
        let Some((offset, grapheme)) = grapheme_at(index) else {
            index += 1;
            continue;
        };
        let width = widths.get(index).copied().unwrap_or(0.0);
        while rules.points.get(next_point).is_some_and(|p| *p < offset) {
            next_point += 1;
        }
        if let Some(p) = prev {
            if offset > line_start {
                let point = rules.points.get(next_point) == Some(&offset);
                match rules.opportunity(p, grapheme, point) {
                    Opportunity::No => {}
                    Opportunity::Plain => {
                        opportunity = Some((index, offset, false));
                        refused = false;
                    }
                    Opportunity::Hyphen => {
                        if line_width + rules.hyphen_width <= max_width {
                            opportunity = Some((index, offset, true));
                            refused = false;
                        } else {
                            refused = true;
                        }
                    }
                }
            }
        }
        prev = Some(grapheme);
        if grapheme.chars().all(is_break_space) {
            line_width += width;
            index += 1;
            continue;
        }
        if offset > line_start && line_width + width > max_width {
            if let Some((start, at, hyphen)) = opportunity.take() {
                out.push(WrappedLine {
                    range: base + line_start..base + at,
                    hyphen,
                });
                line_start = at;
                if refused {
                    // Scan the new line from its start: the hyphen that did
                    // not fit behind the previous line may fit now.
                    refused = false;
                    line_width = 0.0;
                    index = start;
                    prev = start
                        .checked_sub(1)
                        .and_then(grapheme_at)
                        .map(|(_, grapheme)| grapheme);
                    while next_point > 0
                        && rules.points.get(next_point - 1).is_some_and(|p| *p >= at)
                    {
                        next_point -= 1;
                    }
                    continue;
                }
                line_width = advance(widths, start, index);
            }
            if offset > line_start && line_width + width > max_width {
                out.push(WrappedLine {
                    range: base + line_start..base + offset,
                    hyphen: false,
                });
                line_start = offset;
                line_width = 0.0;
            }
            opportunity = None;
            refused = false;
        }
        line_width += width;
        index += 1;
    }
    out.push(WrappedLine {
        range: base + line_start..base + paragraph.len(),
        hyphen: false,
    });
}

/// The min-content width of one paragraph: the narrowest width at
/// which [`break_at_boundaries`] (`rules` absent) or [`break_hyphenated`]
/// (`rules` present) splits no word. It reads the opportunities they read
/// ([`can_break_between`], [`HyphenRules::opportunity`]) and adds the
/// advances in the order they add a line, so the breaker wrapping at exactly
/// this width agrees to the last bit.
///
/// A unit runs from one plain opportunity to the next. Spaces at its end
/// hang and do not count; a space inside it (before a no-break space, where
/// no break is allowed) does, as it does in the line. Without hyphenation
/// the answer is the widest unit.
///
/// A hyphenation break inside a unit (a soft hyphen, an automatic point)
/// cuts it in pieces, and a piece that ends at one counts the hyphen the
/// line shows. Such a break is taken only where it helps: when what follows
/// it up to the end of the unit is narrower than the hyphen (a soft hyphen
/// before a space, say), the unit is narrower with its last pieces together
/// and no hyphen.
///
/// `width_of(index)` is the advance of grapheme `index`.
pub(crate) fn widest_unit(
    paragraph: &str,
    boundaries: &[usize],
    width_of: impl Fn(usize) -> f32,
    rules: Option<&HyphenRules<'_>>,
) -> f32 {
    let grapheme_at = |index: usize| -> Option<(usize, &str)> {
        let offset = *boundaries.get(index)?;
        let end = *boundaries.get(index + 1)?;
        Some((offset, paragraph.get(offset..end)?))
    };
    // What graphemes `from..to` take at the start of a line, without the
    // spaces that hang at their end.
    let counted = |from: usize, to: usize| -> f32 {
        let (mut run, mut counted) = (0.0f32, 0.0f32);
        for index in from..to {
            let Some((_, grapheme)) = grapheme_at(index) else {
                continue;
            };
            run += width_of(index);
            if !grapheme.chars().all(is_break_space) {
                counted = run;
            }
        }
        counted
    };
    // The width of the unit `start..end` whose hyphenation breaks are
    // `hyphens` and whose last piece takes `last`.
    let unit_width = |hyphens: &[(usize, f32)], start: usize, end: usize, last: f32| -> f32 {
        let Some((_, pieces)) = hyphens.last() else {
            return last;
        };
        let mut best = pieces.max(last);
        // Leaving out the last breaks trades their hyphens for a longer
        // tail; it stops paying as soon as the tail is the widest part.
        for taken in (0..hyphens.len()).rev() {
            let (from, before) = match taken.checked_sub(1).and_then(|i| hyphens.get(i)) {
                Some((index, pieces)) => (*index, *pieces),
                None => (start, 0.0),
            };
            let tail = counted(from, end);
            best = best.min(before.max(tail));
            if tail >= before {
                break;
            }
        }
        best
    };
    let count = boundaries.len().saturating_sub(1);
    let mut widest = 0.0f32;
    // Advance since the piece began, and that advance up to the last
    // grapheme that is not a space.
    let mut run = 0.0f32;
    let mut piece = 0.0f32;
    // Hyphenation breaks of the current unit: the index of the grapheme
    // after each, and the widest piece, with its hyphen, up to it.
    let mut hyphens: Vec<(usize, f32)> = Vec::new();
    let mut unit_start = 0usize;
    let mut prev: Option<&str> = None;
    let mut next_point = 0usize;
    for index in 0..count {
        let Some((offset, grapheme)) = grapheme_at(index) else {
            continue;
        };
        if let Some(p) = prev {
            let (kind, hyphen_width) = match rules {
                None if can_break_between(p, grapheme) => (Opportunity::Plain, 0.0),
                None => (Opportunity::No, 0.0),
                Some(rules) => {
                    while rules.points.get(next_point).is_some_and(|p| *p < offset) {
                        next_point += 1;
                    }
                    let point = rules.points.get(next_point) == Some(&offset);
                    (rules.opportunity(p, grapheme, point), rules.hyphen_width)
                }
            };
            match kind {
                Opportunity::No => {}
                Opportunity::Plain => {
                    widest = widest.max(unit_width(&hyphens, unit_start, index, piece));
                    hyphens.clear();
                    unit_start = index;
                    run = 0.0;
                    piece = 0.0;
                }
                Opportunity::Hyphen => {
                    let before = hyphens.last().map_or(0.0, |(_, pieces)| *pieces);
                    hyphens.push((index, before.max(run + hyphen_width)));
                    run = 0.0;
                    piece = 0.0;
                }
            }
        }
        prev = Some(grapheme);
        run += width_of(index);
        if !grapheme.chars().all(is_break_space) {
            piece = run;
        }
    }
    widest.max(unit_width(&hyphens, unit_start, count, piece))
}

/// Splits on mandatory breaks; `\r` of a `\r\n` pair is not part of the line.
pub(crate) fn paragraphs(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0usize;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let rest = &text[start..];
        let (end, next) = match rest.find(['\n', '\r']) {
            Some(i) => {
                let crlf = rest[i..].starts_with("\r\n");
                (start + i, start + i + if crlf { 2 } else { 1 })
            }
            None => {
                done = true;
                (text.len(), text.len())
            }
        };
        let range = start..end;
        start = next;
        Some(range)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_segmentation::UnicodeSegmentation;

    #[test]
    fn known_boundaries_break_exactly_like_a_fresh_segmentation() {
        let texts = [
            "Lorem ipsum dolor sit amet, consectetur adipiscing elit",
            "{5e9}{5dc}{5d5}{5dd} world {5e2}{5d5}{5dc}{5dd} mixed RTL",
            "family {1f468}{200d}{1f469}{200d}{1f467} e{301}t{e9} na{ef}ve",
            "Supercalifragilisticexpialidocious-and-even-longer-word without spaces",
            "{65e5}{672c}{8a9e}{306e}{6587}{7ae0}{3067}{3059}{3002}",
        ];
        for text in texts {
            let boundaries: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .collect();
            let widths: Vec<f32> = (0..boundaries.len().saturating_sub(1))
                .map(|i| 5.0 + (i % 7) as f32)
                .collect();
            for max in [20.0, 47.0, 90.0, 400.0] {
                let (mut fresh, mut known) = (Vec::new(), Vec::new());
                break_paragraph(text, &widths, max, &mut fresh, 3);
                break_at_boundaries(text, &boundaries, &widths, max, &mut known, 3);
                assert_eq!(fresh, known, "{text:?} a {max}");
            }
        }
    }

    fn lines(text: &str, widths_per_grapheme: f32, max: f32) -> Vec<&str> {
        let widths = vec![widths_per_grapheme; text.graphemes(true).count()];
        let mut out = Vec::new();
        break_paragraph(text, &widths, max, &mut out, 0);
        out.into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn breaks_at_spaces_and_keeps_words_whole() {
        assert_eq!(
            lines("configuração de texto", 1.0, 14.0),
            vec!["configuração ", "de texto"]
        );
        assert_eq!(
            lines("um dois três", 1.0, 5.0),
            vec!["um ", "dois ", "três"]
        );
    }

    #[test]
    fn long_word_falls_back_to_graphemes() {
        assert_eq!(lines("abcdefgh", 1.0, 3.0), vec!["abc", "def", "gh"]);
        assert_eq!(
            lines("e\u{301}e\u{301}e\u{301}", 1.0, 2.0),
            vec!["e\u{301}e\u{301}", "e\u{301}"]
        );
    }

    #[test]
    fn hyphen_cjk_and_glue() {
        assert_eq!(
            lines("pré-requisito", 1.0, 6.0),
            vec!["pré-", "requis", "ito"]
        );
        assert_eq!(lines("日本語です。", 1.0, 5.0), vec!["日本語で", "す。"]);
        assert_eq!(lines("10\u{a0}km", 1.0, 3.0), vec!["10\u{a0}", "km"]);
        assert!(!can_break_between("a", "\u{a0}"));
        assert!(can_break_between(" ", "a"));
        assert!(!can_break_between("(", "日"));
    }

    fn hyphenated(text: &str, max: f32, soft: bool) -> Vec<(&str, bool)> {
        let boundaries: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let widths: Vec<f32> = text
            .graphemes(true)
            .map(|g| if g == "\u{ad}" { 0.0 } else { 1.0 })
            .collect();
        let rules = HyphenRules {
            points: &[],
            hyphen_width: if soft { 1.0 } else { 0.0 },
            soft,
        };
        let mut out = Vec::new();
        break_hyphenated(text, &boundaries, &widths, max, &rules, &mut out, 0);
        out.into_iter()
            .map(|line| (&text[line.range], line.hyphen))
            .collect()
    }

    fn unit(text: &str, rules: Option<&HyphenRules<'_>>) -> f32 {
        let boundaries: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let widths: Vec<f32> = text
            .graphemes(true)
            .map(|g| if g == "\u{ad}" { 0.0 } else { 1.0 })
            .collect();
        widest_unit(
            text,
            &boundaries,
            |i| widths.get(i).copied().unwrap_or(0.0),
            rules,
        )
    }

    /// "a bb" fills the line, so the hyphen after "bb" does not fit
    /// there; once the line breaks before "bb", it does. The scan used to
    /// carry on without it and split "cccc".
    #[test]
    fn a_hyphen_that_did_not_fit_is_tried_again_on_the_next_line() {
        assert_eq!(
            hyphenated("a bb\u{ad}cccc", 4.0, true),
            vec![("a ", false), ("bb\u{ad}", true), ("cccc", false)]
        );
        // Room for the hyphen where the line stands: nothing changes.
        assert_eq!(
            hyphenated("a bb\u{ad}cccc", 5.0, true),
            vec![("a bb\u{ad}", true), ("cccc", false)]
        );
        // Soft hyphens off: the word is whole and splits at graphemes.
        assert_eq!(
            hyphenated("a bb\u{ad}cccc", 4.0, false),
            vec![("a ", false), ("bb\u{ad}cc", false), ("cc", false)]
        );
    }

    /// The widest unit, by the opportunities of each breaker.
    #[test]
    fn the_widest_unit_follows_each_breaker() {
        // Plain: units end at opportunities; spaces at the end hang.
        assert_eq!(unit("um dois  tres", None), 4.0);
        assert_eq!(unit("10\u{a0}km", None), 5.0);
        assert_eq!(unit("pré-requisito", None), 9.0);
        assert_eq!(unit("日本語です。", None), 2.0);
        // A space before a no-break space is inside the unit and counts.
        assert_eq!(unit("ab \u{a0}cd e", None), 6.0);
        // Plain: a soft hyphen is an opportunity like any other.
        assert_eq!(unit("aaaa\u{ad}bb", None), 4.0);
        let rules = |soft: bool| HyphenRules {
            points: &[],
            hyphen_width: if soft { 1.0 } else { 0.0 },
            soft,
        };
        // Soft hyphens off: the word is whole.
        assert_eq!(unit("aaaa\u{ad}bb", Some(&rules(false))), 6.0);
        // On: the piece before it counts its hyphen.
        assert_eq!(unit("aaaa\u{ad}bb", Some(&rules(true))), 5.0);
        assert_eq!(unit("aa\u{ad}bbbb", Some(&rules(true))), 4.0);
        // A soft hyphen with nothing after it in the unit is not taken.
        assert_eq!(unit("aaaa\u{ad} bb", Some(&rules(true))), 4.0);
        assert_eq!(unit("aaaa\u{ad}", Some(&rules(true))), 4.0);
        // Automatic points: "abcdefgh" cut as abc-def-gh.
        let auto = HyphenRules {
            points: &[3, 6],
            hyphen_width: 1.0,
            soft: true,
        };
        assert_eq!(unit("abcdefgh", Some(&auto)), 4.0);
        // Points are byte offsets of the paragraph: here abc-defgh.
        assert_eq!(unit("xx abcdefgh", Some(&auto)), 5.0);
    }

    #[test]
    fn mandatory_breaks() {
        let text = "a\r\nb\rc\n\nd";
        let parts: Vec<&str> = paragraphs(text).map(|r| &text[r]).collect();
        assert_eq!(parts, vec!["a", "b", "c", "", "d"]);
        let parts: Vec<&str> = paragraphs("\n").map(|r| &"\n"[r]).collect();
        assert_eq!(parts, vec!["", ""]);
    }
}

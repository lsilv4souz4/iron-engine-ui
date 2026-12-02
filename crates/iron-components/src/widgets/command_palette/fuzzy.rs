//! Approximate (fuzzy) text matching for the palette search.

use super::*;

/// Lowercase without the common Latin accents (`Ç` → `c`, `ã` → `a`).
pub fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

pub(super) fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '_' | '-' | '/' | '\\' | ':' | '.' | ',' | '(' | ')' | '>'
        )
}

/// Text prepared once for repeated matching (folded chars, bonus per char,
/// byte offset of each char).
#[derive(Debug, Clone, Default)]
pub struct PreparedText {
    pub(super) folded: Vec<char>,
    pub(super) bonus: Vec<i32>,
    pub(super) bytes: Vec<usize>,
}

impl PreparedText {
    /// Prepares the text for repeated matching.
    pub fn new(text: &str) -> Self {
        let mut out = Self::default();
        let mut prev: Option<char> = None;
        for (byte, c) in text.char_indices() {
            let bonus = match prev {
                None => BONUS_FIRST,
                Some(p) if is_separator(p) => BONUS_BOUNDARY,
                Some(p) if p.is_lowercase() && c.is_uppercase() => BONUS_CAMEL,
                Some(p) if !p.is_numeric() && c.is_numeric() => BONUS_CAMEL,
                _ => 0,
            };
            out.folded.push(fold_char(c));
            out.bonus.push(bonus);
            out.bytes.push(byte);
            prev = Some(c);
        }
        out
    }

    /// Number of characters of the prepared text.
    pub fn len(&self) -> usize {
        self.folded.len()
    }

    /// Indicates whether the prepared text is empty.
    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }
}

/// A fuzzy match: higher scores rank first; `positions` are the byte
/// offsets of the matched characters in the text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FuzzyMatch {
    /// Match score.
    pub score: i32,
    /// Byte positions of the matched characters.
    pub positions: Vec<usize>,
}

/// Reusable buffers of the matcher (no allocation per candidate once grown).
#[derive(Debug, Default)]
pub struct FuzzyScratch {
    pub(super) score: Vec<i32>,
    pub(super) from: Vec<u32>,
}

/// Folds a query for [`fuzzy_match_prepared`] (whitespace removed).
pub fn fold_query(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(fold_char)
        .collect()
}

/// Scores `query` (already folded) against a prepared text. With
/// `positions`, the matched byte offsets are written there.
pub fn fuzzy_match_prepared(
    query: &[char],
    text: &PreparedText,
    scratch: &mut FuzzyScratch,
    positions: Option<&mut Vec<usize>>,
) -> Option<i32> {
    let (m, n) = (query.len(), text.len());
    if m == 0 {
        if let Some(p) = positions {
            p.clear();
        }
        return Some(0);
    }
    if m > n {
        return None;
    }
    // Quick reject: plain subsequence test.
    let mut qi = 0;
    for c in &text.folded {
        if query.get(qi) == Some(c) {
            qi += 1;
            if qi == m {
                break;
            }
        }
    }
    if qi < m {
        return None;
    }
    let cells = m * n;
    scratch.score.clear();
    scratch.score.resize(cells, NEG);
    scratch.from.clear();
    scratch.from.resize(cells, u32::MAX);
    for (j, &qc) in query.iter().enumerate() {
        let row = j * n;
        let prev_row = row.wrapping_sub(n);
        // Best predecessor at distance >= 2 (a gap), with its index.
        let mut gap_best = NEG;
        let mut gap_from = u32::MAX;
        for i in j..n {
            if j > 0 && i >= 2 {
                if gap_best > NEG {
                    gap_best -= PENALTY_GAP_EXTENSION;
                }
                let k = i - 2;
                let candidate = scratch.score.get(prev_row + k).copied().unwrap_or(NEG);
                if candidate > NEG && candidate - PENALTY_GAP_START > gap_best {
                    gap_best = candidate - PENALTY_GAP_START;
                    gap_from = k as u32;
                }
            }
            if text.folded.get(i) != Some(&qc) {
                continue;
            }
            let Some(&bonus) = text.bonus.get(i) else {
                continue;
            };
            let base = SCORE_MATCH + bonus;
            if j == 0 {
                let leading = (i as i32 * PENALTY_LEADING).min(MAX_LEADING_PENALTY);
                if let Some(slot) = scratch.score.get_mut(row + i) {
                    *slot = base - leading;
                }
                continue;
            }
            let adjacent = if i >= 1 {
                scratch.score.get(prev_row + i - 1).copied().unwrap_or(NEG)
            } else {
                NEG
            };
            let mut best = NEG;
            let mut from = u32::MAX;
            if adjacent > NEG {
                best = adjacent + base + BONUS_CONSECUTIVE;
                from = (i - 1) as u32;
            }
            if gap_best > NEG && gap_best + base > best {
                best = gap_best + base;
                from = gap_from;
            }
            if best > NEG {
                if let (Some(score), Some(src)) = (
                    scratch.score.get_mut(row + i),
                    scratch.from.get_mut(row + i),
                ) {
                    *score = best;
                    *src = from;
                }
            }
        }
    }
    let last = (m - 1) * n;
    let (end, score) = (0..n)
        .filter_map(|i| scratch.score.get(last + i).map(|&s| (i, s)))
        .filter(|(_, s)| *s > NEG)
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
    if let Some(out) = positions {
        out.clear();
        out.resize(m, 0);
        let mut i = end;
        for j in (0..m).rev() {
            if let (Some(slot), Some(&b)) = (out.get_mut(j), text.bytes.get(i)) {
                *slot = b;
            }
            let from = scratch.from.get(j * n + i).copied().unwrap_or(u32::MAX);
            if j > 0 {
                i = from as usize;
            }
        }
    }
    Some(score)
}

/// Fuzzy match of `query` in `text` (see the module).
///
/// ```
/// use iron_components::widgets::command_palette::fuzzy_match;
/// let m = fuzzy_match("ofi", "Open File").unwrap_or_default();
/// assert_eq!(m.positions, vec![0, 5, 6]);
/// assert!(fuzzy_match("xyz", "Open File").is_none());
/// ```
pub fn fuzzy_match(query: &str, text: &str) -> Option<FuzzyMatch> {
    let query = fold_query(query);
    let prepared = PreparedText::new(text);
    let mut positions = Vec::new();
    let score = fuzzy_match_prepared(
        &query,
        &prepared,
        &mut FuzzyScratch::default(),
        Some(&mut positions),
    )?;
    Some(FuzzyMatch { score, positions })
}

// ---------------------------------------------------------------- registry

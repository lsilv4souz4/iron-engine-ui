//! # "Did you mean?" suggestions
//!
//! Edit distance (optimal string alignment, case-insensitive) and the choice of
//! the closest known name for a mistyped input.

/// Lowercased characters, used so that comparisons ignore case.
fn fold(s: &str) -> Vec<char> {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// Optimal string alignment distance (Damerau-Levenshtein with adjacent
/// transpositions) between `a` and `b`, counted in characters and ignoring case.
///
/// Runs in O(n·m) time with three rolling rows.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a = fold(a);
    let b = fold(b);
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let width = b.len() + 1;
    // Rows i-2, i-1 and the one being built (i). Row 0 is `0..=len(b)`.
    let mut row_two_back: Vec<usize> = Vec::with_capacity(width);
    let mut row_prev: Vec<usize> = (0..width).collect();
    let mut row_cur: Vec<usize> = Vec::with_capacity(width);
    for (i, &ca) in a.iter().enumerate() {
        let row = i + 1;
        row_cur.clear();
        row_cur.push(row);
        for (j, &cb) in b.iter().enumerate() {
            let col = j + 1;
            let cost = usize::from(ca != cb);
            let mut best = (row_prev.get(col).copied().unwrap_or(0) + 1)
                .min(row_cur.last().copied().unwrap_or(0) + 1)
                .min(row_prev.get(col - 1).copied().unwrap_or(0) + cost);
            if i >= 1 && j >= 1 {
                if let (Some(&b_before), Some(&a_before)) = (b.get(j - 1), a.get(i - 1)) {
                    if ca == b_before && cb == a_before {
                        let swapped = row_two_back.get(col - 2).copied().unwrap_or(0) + 1;
                        best = best.min(swapped);
                    }
                }
            }
            row_cur.push(best);
        }
        std::mem::swap(&mut row_two_back, &mut row_prev);
        std::mem::swap(&mut row_prev, &mut row_cur);
    }
    row_prev.get(b.len()).copied().unwrap_or(0)
}

/// The candidate closest to `input` (ignoring case), if one lies within
/// `max(1, input.chars().count() / 3)` edits.
///
/// Ties go to the first candidate in iteration order. Returns `None` for an
/// empty `input` or when no candidate is close enough. An exact match
/// (ignoring case) is always the closest.
pub fn did_you_mean<'a>(
    input: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    if input.is_empty() {
        return None;
    }
    let limit = (input.chars().count() / 3).max(1);
    let mut best: Option<(&'a str, usize)> = None;
    for candidate in candidates {
        let distance = edit_distance(input, candidate);
        if distance > limit {
            continue;
        }
        let better = match best {
            Some((_, best_distance)) => distance < best_distance,
            None => true,
        };
        if better {
            best = Some((candidate, distance));
        }
    }
    best.map(|(candidate, _)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_basics() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("CLICK", "click"), 0);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("abc", ""), 3);
        assert_eq!(edit_distance("ca", "abc"), 3);
    }

    #[test]
    fn misspelled_tool_names_are_suggested() {
        assert_eq!(
            did_you_mean("clik", ["focus", "click", "scroll"]),
            Some("click")
        );
        assert_eq!(did_you_mean("scrol", ["click", "scroll"]), Some("scroll"));
    }

    #[test]
    fn transposition_costs_one_edit() {
        assert_eq!(edit_distance("tpye", "type"), 1);
        assert_eq!(did_you_mean("tpye", ["type", "text"]), Some("type"));
    }

    #[test]
    fn nothing_close_gives_none() {
        assert_eq!(did_you_mean("zzzzzz", ["click", "scroll"]), None);
        assert_eq!(did_you_mean("xyz", ["click", "scroll"]), None);
    }

    #[test]
    fn empty_input_gives_none() {
        assert_eq!(did_you_mean("", ["click", "scroll"]), None);
    }

    #[test]
    fn ties_pick_the_first_candidate() {
        assert_eq!(did_you_mean("abc", ["abe", "abd"]), Some("abe"));
        assert_eq!(did_you_mean("abc", ["abd", "abe"]), Some("abd"));
    }

    #[test]
    fn exact_match_ignores_case() {
        assert_eq!(did_you_mean("CLICK", ["scroll", "click"]), Some("click"));
    }
}

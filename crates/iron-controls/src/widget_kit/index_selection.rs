//! The indices of a multiple selection, one rule for every component that
//! has `set_selected_indices(&[usize])`: `Md3Select`, `Md3List`,
//! `Md3ButtonGroup` and `Md3SegmentedButton`.
//!
//! An app's setter checks every index first and refuses the whole call with
//! a [`SelectIndexError`] when one has no item, leaving the selection as it
//! was ([`select_flags`]). A value a bound signal brings is applied as far
//! as it goes: indices with no item are skipped ([`apply_flags`]), since a
//! signal shared with other widgets may run ahead of the items.
use iron_engine_core::locale::{fill, Locale, UiStrings};

/// The error of a selection setter given an index that has no item.
///
/// Returned by `set_selected_indices` (and `set_selected_index`) on
/// `Md3Select`, `Md3List`, `Md3ButtonGroup` and `Md3SegmentedButton`, and by
/// `Md3SegmentedButton::set_segment_selected`. The selection is left as it
/// was.
/// ```
/// use iron_controls::inputs::{Md3Select, SelectIndexError};
///
/// let mut s = Md3Select::new("City", ["Lisbon", "Porto"]);
/// assert_eq!(
///     s.set_selected_index(Some(5)),
///     Err(SelectIndexError { index: 5, len: 2 })
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelectIndexError {
    /// The first index with no item.
    pub index: usize,
    /// How many items the component has.
    pub len: usize,
}

impl SelectIndexError {
    /// The fault in the language of `locale` (`select_index_template`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        fill(
            UiStrings::of(locale).select_index_template,
            &[&self.index.to_string(), &self.len.to_string()],
        )
    }
}

impl std::fmt::Display for SelectIndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for SelectIndexError {}

/// Checks that every index has an item among `len`; the first one that has
/// none is the error.
pub fn check_indices(indices: &[usize], len: usize) -> Result<(), SelectIndexError> {
    match indices.iter().find(|i| **i >= len) {
        Some(&index) => Err(SelectIndexError { index, len }),
        None => Ok(()),
    }
}

/// An app's setter: checks every index against `flags.len()` and, when all
/// have an item, selects the first `limit` of them (clearing the rest).
/// One index with no item refuses the call and leaves `flags` unchanged.
pub fn select_flags(
    flags: &mut [bool],
    indices: &[usize],
    limit: usize,
) -> Result<(), SelectIndexError> {
    check_indices(indices, flags.len())?;
    apply_flags(flags, indices, limit);
    Ok(())
}

/// A bound value: clears `flags` and selects the first `limit` indices that
/// have an item, skipping the others.
pub fn apply_flags(flags: &mut [bool], indices: &[usize], limit: usize) {
    flags.iter_mut().for_each(|s| *s = false);
    let len = flags.len();
    for &i in indices.iter().filter(|i| **i < len).take(limit) {
        if let Some(slot) = flags.get_mut(i) {
            *slot = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_index_outside_refuses_the_whole_call() {
        let mut flags = vec![false, true, false];
        assert_eq!(
            select_flags(&mut flags, &[0, 7, 9], usize::MAX),
            Err(SelectIndexError { index: 7, len: 3 })
        );
        assert_eq!(flags, [false, true, false]);
    }

    #[test]
    fn a_valid_call_keeps_the_first_limit_indices() {
        let mut flags = vec![false; 4];
        assert_eq!(select_flags(&mut flags, &[2, 0, 3], 1), Ok(()));
        assert_eq!(flags, [false, false, true, false]);
    }

    #[test]
    fn a_bound_value_skips_indices_with_no_item() {
        let mut flags = vec![true; 3];
        apply_flags(&mut flags, &[9, 1], usize::MAX);
        assert_eq!(flags, [false, true, false]);
    }
}

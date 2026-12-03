//! Sort keys and the sorted permutation.

use super::*;

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    /// Ascending.
    Ascending,
    /// Descending.
    Descending,
}

/// A sort key (the first ones take priority).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    /// Id of the sorted column.
    pub column: String,
    /// Sort direction.
    pub direction: SortDirection,
}

// ------------------------------------------------------------ estado comum

/// Above this number of rows, the grid's sorting and grouping use
/// [`iron_engine_runtime::conductor::compute::par_sort_by`] when
/// [`Md3DataGrid::set_parallel_sort`] is on. Below it sorting
/// is always sequential.
pub const PARALLEL_SORT_THRESHOLD: usize = 20_000;

/// Minimum elements per chunk of the parallel sort.
pub(super) const PARALLEL_SORT_MIN_CHUNK: usize = 8_192;

/// Values of a column read once to sort or group, with the text
/// already lowercased: [`SortColumn::compare`] gives the same result as
/// [`CellValue::compare`] without redoing the lowercasing on every comparison.
/// `folded` is `None` for text that is already its own lowercase (ASCII
/// without capitals): the value itself is the key, with no copy.
#[derive(Debug, Default)]
pub(super) struct SortColumn {
    pub(super) values: Vec<CellValue>,
    folded: Vec<Option<String>>,
}

/// The lowercase key of `t`, or `None` when `t` already is it. ASCII takes
/// the byte path (same result as `char::to_lowercase` there).
fn fold(t: &str) -> Option<String> {
    if t.is_ascii() {
        t.bytes()
            .any(|b| b.is_ascii_uppercase())
            .then(|| t.to_ascii_lowercase())
    } else {
        Some(t.chars().flat_map(char::to_lowercase).collect())
    }
}

impl SortColumn {
    /// Reads column `column` of `rows` through the provider.
    pub(super) fn read(provider: &dyn RowProvider, rows: &[usize], column: &str) -> Self {
        let mut values = Vec::with_capacity(rows.len());
        provider.visit_cells(rows, column, &mut |v| values.push(v.clone()));
        Self::from_values(values)
    }

    pub(super) fn from_values(values: Vec<CellValue>) -> Self {
        let folded = values
            .iter()
            .map(|v| match v {
                CellValue::Text(t) => fold(t),
                _ => None,
            })
            .collect();
        Self { values, folded }
    }

    /// Value at position `i`.
    pub(super) fn get(&self, i: usize) -> Option<&CellValue> {
        self.values.get(i)
    }

    /// `values[a].compare(&values[b])`; `None` when out of bounds.
    pub(super) fn compare(&self, a: usize, b: usize) -> Option<Ordering> {
        let (x, y) = (self.values.get(a)?, self.values.get(b)?);
        Some(match (x, y, self.folded.get(a), self.folded.get(b)) {
            (CellValue::Text(ra), CellValue::Text(rb), Some(fa), Some(fb)) => {
                let fa = fa.as_deref().unwrap_or(ra);
                let fb = fb.as_deref().unwrap_or(rb);
                fa.cmp(fb).then_with(|| ra.cmp(rb))
            }
            _ => x.compare(y),
        })
    }

    /// Reorders by the permutation `idx`.
    pub(super) fn permuted(self, idx: &[usize]) -> Self {
        let mut values: Vec<Option<CellValue>> = self.values.into_iter().map(Some).collect();
        let mut folded: Vec<Option<String>> = self.folded;
        let mut out_v = Vec::with_capacity(idx.len());
        let mut out_f = Vec::with_capacity(idx.len());
        for &i in idx {
            if let Some(v) = values.get_mut(i).and_then(Option::take) {
                out_v.push(v);
                out_f.push(folded.get_mut(i).and_then(Option::take));
            }
        }
        Self {
            values: out_v,
            folded: out_f,
        }
    }
}

/// Sorts the permutation `idx` with `cmp` (stable). With `parallel` on and
/// above [`PARALLEL_SORT_THRESHOLD`], uses `par_sort_by`, which produces the
/// same order; if the comparator fails, reorders starting from `0..n`.
pub(super) fn sort_permutation<F>(idx: &mut Vec<usize>, parallel: bool, cmp: F)
where
    F: Fn(&usize, &usize) -> Ordering + Sync,
{
    if parallel && idx.len() > PARALLEL_SORT_THRESHOLD {
        let n = idx.len();
        if iron_engine_runtime::conductor::compute::par_sort_by(
            idx.as_mut_slice(),
            PARALLEL_SORT_MIN_CHUNK,
            &cmp,
        )
        .is_err()
        {
            let mut fresh: Vec<usize> = (0..n).collect();
            fresh.sort_by(&cmp);
            *idx = fresh;
        }
        return;
    }
    idx.sort_by(cmp);
}

//! The statistics of `compare_metrics`: what a few runs can tell, and what
//! they cannot. Always the same answer for the same runs.

/// Resamples of a range.
const RESAMPLES: usize = 1000;

/// Linear interpolation between the two nearest ranks of a sorted list.
pub(super) fn quantile(sorted: &[f64], q: f64) -> f64 {
    let at = q * sorted.len().saturating_sub(1) as f64;
    let low = sorted.get(at.floor() as usize).copied().unwrap_or(0.0);
    let high = sorted.get(at.ceil() as usize).copied().unwrap_or(low);
    low + (high - low) * at.fract()
}

pub(super) fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    values
}

pub(super) fn median(values: &[f64]) -> f64 {
    quantile(&sorted(values.to_vec()), 0.5)
}

/// How far a run strays from the median of its set before it stands out: the
/// third quartile of the distances plus three times their range, the rule the
/// Rust compiler's own benchmarks use.
pub(super) fn fence(values: &[f64], median: f64) -> f64 {
    let distances = sorted(values.iter().map(|v| (v - median).abs()).collect());
    let (q1, q3) = (quantile(&distances, 0.25), quantile(&distances, 0.75));
    q3 + 3.0 * (q3 - q1)
}

/// How far out of its set a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outlier {
    /// Past 1.5 times the range of the middle half.
    Mild,
    /// Past 3 times that range.
    Severe,
}

/// The values that stand out of the set, by position. A step smaller than
/// `floor` never does: runs all alike would make any other value severe.
pub(super) fn outliers(values: &[f64], floor: f64) -> Vec<(usize, Outlier)> {
    let order = sorted(values.to_vec());
    let (q1, q3) = (quantile(&order, 0.25), quantile(&order, 0.75));
    let range = q3 - q1;
    let out = |v: f64, times: f64| {
        let limit = (times * range).max(floor);
        v < q1 - limit || v > q3 + limit
    };
    values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            if out(*v, 3.0) {
                Some((i, Outlier::Severe))
            } else {
                out(*v, 1.5).then_some((i, Outlier::Mild))
            }
        })
        .collect()
}

/// Between which two values the change of the median lies, 95 times in 100.
pub(super) fn change_range(before: &[f64], after: &[f64]) -> (f64, f64) {
    // A fixed seed: the same runs give the same range.
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut pick = |values: &[f64]| -> f64 {
        let drawn = (0..values.len())
            .filter_map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                values.get((state % values.len() as u64) as usize).copied()
            })
            .collect();
        quantile(&sorted(drawn), 0.5)
    };
    let changes = sorted((0..RESAMPLES).map(|_| pick(after) - pick(before)).collect());
    (quantile(&changes, 0.025), quantile(&changes, 0.975))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_holds_the_change_and_repeats() {
        let before = [10.0, 10.2, 9.9, 10.1, 10.0, 10.1];
        let after = [12.0, 12.1, 11.9, 12.2, 12.0, 12.1];
        let (low, high) = change_range(&before, &after);
        assert!(low > 1.7 && low <= 2.0, "{low}");
        assert!((2.0..2.4).contains(&high), "{high}");
        assert_eq!(change_range(&before, &after), (low, high));
        // Sets that overlap: no change is one of the answers.
        let (low, high) = change_range(&[1.0, 5.0, 2.0, 4.0], &[2.0, 6.0, 1.0, 5.0]);
        assert!(low < 0.0 && high > 0.0, "{low} {high}");
    }

    #[test]
    fn a_run_far_from_the_others_stands_out() {
        let values = [10.0, 10.1, 9.9, 10.0, 10.2, 14.0, 10.6, 10.1, 9.9];
        assert_eq!(
            outliers(&values, 0.0),
            [(5, Outlier::Severe), (6, Outlier::Mild)]
        );
        // Under the smallest step that means anything, nothing does.
        assert_eq!(outliers(&values, 5.0), []);
        assert_eq!(outliers(&[1.0, 1.0, 1.0, 1.0, 1.1], 0.5), []);
    }
}

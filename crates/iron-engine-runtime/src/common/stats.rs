//! Percentiles and means over samples.
//!
//! Two methods, named for what they compute:
//! - [`nearest_rank`]: the smallest sample with at least `percent`% of the
//!   samples at or below it. Always a real sample. The usual choice for
//!   latency reports (p50, p95, p99).
//! - [`quantile_linear`]: linear interpolation between the closest ranks
//!   (Hyndman and Fan type 7, the NumPy and R default). The usual choice for
//!   statistics over repeated measurements.

/// Nearest-rank percentile of an ascending `sorted` slice. `percent` is
/// clamped to `0..=100`; 0 gives the minimum, 100 the maximum. `None` when the
/// slice is empty. Integer arithmetic, so the rank is exact for every length.
pub fn nearest_rank<T: Copy>(sorted: &[T], percent: u32) -> Option<T> {
    let percent = percent.min(100) as usize;
    let rank = (sorted.len() * percent).div_ceil(100).saturating_sub(1);
    sorted.get(rank).copied()
}

/// Quantile `q` (`0.0..=1.0`, clamped) of an ascending `sorted` slice by
/// linear interpolation between the two closest ranks. `None` when empty.
pub fn quantile_linear(sorted: &[f64], q: f64) -> Option<f64> {
    let last = sorted.len().checked_sub(1)?;
    let pos = last as f64 * q.clamp(0.0, 1.0);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let a = sorted.get(lo).copied()?;
    let b = sorted.get(hi).copied().unwrap_or(a);
    Some(a + (b - a) * (pos - lo as f64))
}

/// Arithmetic mean, `None` when empty.
pub fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::{mean, nearest_rank, quantile_linear};

    #[test]
    fn nearest_rank_matches_the_textbook_examples() {
        // Wikipedia, "Percentile", nearest-rank method.
        let v = [15, 20, 35, 40, 50];
        assert_eq!(nearest_rank(&v, 5), Some(15));
        assert_eq!(nearest_rank(&v, 30), Some(20));
        assert_eq!(nearest_rank(&v, 40), Some(20));
        assert_eq!(nearest_rank(&v, 50), Some(35));
        assert_eq!(nearest_rank(&v, 100), Some(50));
        assert_eq!(nearest_rank(&v, 0), Some(15));
        assert_eq!(nearest_rank(&v, 250), Some(50));
        assert_eq!(nearest_rank::<u8>(&[], 50), None);
    }

    #[test]
    fn nearest_rank_is_exact_where_float_ranks_drift() {
        // In f64, 0.07 * 100.0 is 7.000000000000001, so a float rank would
        // round up to the 8th value. The integer form gives the 7th.
        assert!((0.07_f64 * 100.0).ceil() > 7.0);
        let v: Vec<u32> = (1..=100).collect();
        for p in 1..=100 {
            assert_eq!(nearest_rank(&v, p), Some(p));
        }
    }

    #[test]
    fn linear_quantile_matches_numpy() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(quantile_linear(&v, 0.5), Some(2.5));
        assert_eq!(quantile_linear(&v, 0.25), Some(1.75));
        assert_eq!(quantile_linear(&v, 1.0), Some(4.0));
        assert_eq!(quantile_linear(&v, -1.0), Some(1.0));
        assert_eq!(quantile_linear(&[], 0.5), None);
    }

    #[test]
    fn mean_of_empty_is_none() {
        assert_eq!(mean(&[]), None);
        assert_eq!(mean(&[1.0, 2.0, 6.0]), Some(3.0));
    }
}

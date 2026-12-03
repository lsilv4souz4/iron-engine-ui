//! Summary of frame times.

/// Budget of a frame at 60 Hz, in ms.
pub const FRAME_BUDGET_MS: f32 = 1000.0 / 60.0;

/// Statistics of a series of frame times (ms).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameSummary {
    /// Frames measured.
    pub count: usize,
    /// Median.
    pub p50: f32,
    /// 95th percentile.
    pub p95: f32,
    /// Longest time.
    pub max: f32,
    /// Frames above the 60 Hz budget.
    pub over_budget: usize,
}

/// Percentile `p` (0..=1) of an ascending series; an empty one gives 0.
/// E11 (A6): the nearest rank of `iron_engine_runtime::common::stats`, the one rule
/// every report of the engine uses (it rounded a position before, and gave
/// another sample than the telemetry for the same frames).
pub fn percentile(sorted: &[f32], p: f32) -> f32 {
    let percent = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
    iron_engine_runtime::common::stats::nearest_rank(sorted, percent).unwrap_or(0.0)
}

impl FrameSummary {
    /// Summarizes the times; non-finite or negative values are ignored.
    pub fn from_ms(samples: &[f32]) -> Self {
        let mut sorted: Vec<f32> = samples
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .collect();
        sorted.sort_by(f32::total_cmp);
        Self {
            count: sorted.len(),
            p50: percentile(&sorted, 0.5),
            p95: percentile(&sorted, 0.95),
            max: sorted.last().copied().unwrap_or(0.0),
            over_budget: sorted.iter().filter(|v| **v > FRAME_BUDGET_MS).count(),
        }
    }

    /// One line for the panel.
    pub fn line(&self) -> String {
        if self.count == 0 {
            return "no frames measured".to_owned();
        }
        format!(
            "{} frames · p50 {:.1} ms · p95 {:.1} ms · max {:.1} ms · {} above 16.7 ms",
            self.count, self.p50, self.p95, self.max, self.over_budget
        )
    }
}

#[cfg(test)]
mod e11_tests {
    use super::percentile;

    /// The timeline and the telemetry give the same sample for the same
    /// series (p50 of 1..=10 was 6 here and 5 there).
    #[test]
    fn the_timeline_percentile_is_the_shared_nearest_rank() {
        let series: Vec<f32> = (1..=10).map(|v| v as f32).collect();
        for p in [0.0f32, 0.5, 0.9, 0.95, 0.99, 1.0] {
            let shared = iron_engine_runtime::common::stats::nearest_rank(
                &series,
                (p * 100.0).round() as u32,
            );
            assert_eq!(Some(percentile(&series, p)), shared, "p = {p}");
        }
        assert_eq!(percentile(&[], 0.5), 0.0);
    }
}

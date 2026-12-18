//! Timer precision: what each fire of a timer looked like and a fixed-size
//! accumulator of lateness per timer kind and requested period.
//!
//! The timer queues measure, for every fire, the conductor clock reading at
//! the deadline and right before the job runs. Nothing else changes and
//! nothing runs at rest:
//!
//! * [`current_fire`] tells a timer job, while it runs, how late it started
//!   (one thread-local write per fire, no allocation);
//! * an optional [`TimerObserver`] installed with
//!   [`MainConductor::set_timer_observer`](crate::conductor::MainConductor::set_timer_observer)
//!   or [`ConductorHandle::set_timer_observer`](crate::conductor::ConductorHandle::set_timer_observer)
//!   is called once per fire, after the job; without one the cost is one
//!   `Option` test;
//! * [`TimerStats`] folds fires into fixed histograms (no allocation), so a
//!   host can forward them into its telemetry and a page can show them.
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

/// What kind of timer fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimerKind {
    /// `run_after`: one job after a delay.
    Once,
    /// `interval`: a job every period.
    Interval,
    /// A [`sleep`](crate::conductor::timer::sleep) on the UI thread woken by the
    /// conductor's queue (for example the waits of `retry_with_backoff`).
    Sleep,
}

impl TimerKind {
    /// `once`, `interval` or `sleep`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Interval => "interval",
            Self::Sleep => "sleep",
        }
    }
}

/// One fire of a timer, in readings of the conductor's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerFire {
    /// What fired.
    pub kind: TimerKind,
    /// Requested delay (`Once`, `Sleep`) or period (`Interval`).
    pub period: Duration,
    /// Clock reading of the deadline this fire served.
    pub scheduled: Duration,
    /// Clock reading right before the job started.
    pub fired: Duration,
    /// Interval ticks this fire stands in for (missed and skipped, never
    /// replayed). Seen from [`current_fire`] (before the job): the ticks
    /// already missed when it started. Seen by a [`TimerObserver`] (after
    /// the job): every tick skipped up to the next one, including ticks that
    /// passed while the job ran. Always 0 for `Once` and `Sleep`.
    pub coalesced: u32,
}

impl TimerFire {
    /// How long after its deadline the job started (zero if early).
    pub fn lateness(&self) -> Duration {
        self.fired.saturating_sub(self.scheduled)
    }
    /// True when the job started before its deadline. The queues only pop
    /// due timers, so this is a regression check: it must never be true.
    pub fn is_early(&self) -> bool {
        self.fired < self.scheduled
    }
}

/// Called once per timer fire, after its job, on the thread that ran it.
pub type TimerObserver = Arc<dyn Fn(&TimerFire) + Send + Sync>;

iron_thread_store::thread_store! {
    static CURRENT_FIRE: Cell<Option<TimerFire>> = const { Cell::new(None) };
}

/// The fire whose job is running on this thread, if any. Call it from inside
/// a timer job (`MainHandle::run_after`, `interval`, `ConductorHandle`
/// timers) to learn how late it started; `None` elsewhere.
pub fn current_fire() -> Option<TimerFire> {
    CURRENT_FIRE.with(Cell::get)
}

/// Sets the current fire for the duration of a job; restores the previous
/// one when dropped (a timer job may drain a nested conductor).
pub(crate) struct FireScope(Option<TimerFire>);

impl FireScope {
    pub(crate) fn enter(fire: TimerFire) -> Self {
        Self(CURRENT_FIRE.with(|slot| slot.replace(Some(fire))))
    }
}

impl Drop for FireScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        CURRENT_FIRE.with(|slot| slot.set(previous));
    }
}

/// Upper bounds (µs) of the lateness histogram buckets; one more bucket
/// holds everything above the last bound.
pub const LATENESS_BUCKETS_US: [u64; 24] = [
    50, 100, 250, 500, 1_000, 1_500, 2_000, 3_000, 4_000, 5_000, 6_000, 8_000, 10_000, 12_000,
    16_000, 20_000, 25_000, 33_000, 50_000, 75_000, 100_000, 250_000, 500_000, 1_000_000,
];

/// Fixed histogram of lateness with exact count, sum, minimum and maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatenessHistogram {
    counts: [u64; LATENESS_BUCKETS_US.len() + 1],
    count: u64,
    sum_ns: u128,
    min: Duration,
    max: Duration,
}

impl Default for LatenessHistogram {
    fn default() -> Self {
        Self {
            counts: [0; LATENESS_BUCKETS_US.len() + 1],
            count: 0,
            sum_ns: 0,
            min: Duration::MAX,
            max: Duration::ZERO,
        }
    }
}

impl LatenessHistogram {
    /// Adds one sample.
    pub fn record(&mut self, lateness: Duration) {
        let us = u64::try_from(lateness.as_micros()).unwrap_or(u64::MAX);
        let bucket = LATENESS_BUCKETS_US
            .iter()
            .position(|bound| us <= *bound)
            .unwrap_or(LATENESS_BUCKETS_US.len());
        if let Some(slot) = self.counts.get_mut(bucket) {
            *slot += 1;
        }
        self.count += 1;
        self.sum_ns = self.sum_ns.saturating_add(lateness.as_nanos());
        self.min = self.min.min(lateness);
        self.max = self.max.max(lateness);
    }
    /// Samples recorded.
    pub fn count(&self) -> u64 {
        self.count
    }
    /// Smallest sample (`None` when empty).
    pub fn min(&self) -> Option<Duration> {
        (self.count > 0).then_some(self.min)
    }
    /// Largest sample (`None` when empty).
    pub fn max(&self) -> Option<Duration> {
        (self.count > 0).then_some(self.max)
    }
    /// Exact mean (`None` when empty).
    pub fn mean(&self) -> Option<Duration> {
        let mean = self.sum_ns.checked_div(u128::from(self.count))?;
        Some(Duration::from_nanos(
            u64::try_from(mean).unwrap_or(u64::MAX),
        ))
    }
    /// Samples per bucket (see [`LATENESS_BUCKETS_US`]).
    pub fn bucket_counts(&self) -> &[u64] {
        &self.counts
    }
    /// Estimated percentile `percent` (0 to 100): linear inside the bucket
    /// that holds the rank, clamped to the exact minimum and maximum. The
    /// error is at most the width of that bucket.
    pub fn percentile(&self, percent: f64) -> Option<Duration> {
        if self.count == 0 {
            return None;
        }
        let rank = (percent.clamp(0.0, 100.0) / 100.0 * self.count as f64).max(1.0);
        let mut before = 0u64;
        for (index, count) in self.counts.iter().enumerate() {
            if *count == 0 {
                continue;
            }
            if (before + count) as f64 >= rank {
                let lower = match index.checked_sub(1) {
                    Some(prev) => LATENESS_BUCKETS_US.get(prev).copied().unwrap_or(0),
                    None => 0,
                };
                let lower = Duration::from_micros(lower).max(self.min);
                let upper = LATENESS_BUCKETS_US
                    .get(index)
                    .map_or(self.max, |us| Duration::from_micros(*us))
                    .min(self.max);
                let fraction = ((rank - before as f64) / *count as f64).clamp(0.0, 1.0);
                let span = upper.saturating_sub(lower).as_secs_f64();
                let value = lower.as_secs_f64() + span * fraction;
                return Some(
                    Duration::try_from_secs_f64(value)
                        .unwrap_or(self.max)
                        .clamp(self.min, self.max),
                );
            }
            before += count;
        }
        Some(self.max)
    }
    /// Adds every sample of `other`.
    pub fn merge(&mut self, other: &Self) {
        for (mine, theirs) in self.counts.iter_mut().zip(other.counts.iter()) {
            *mine += theirs;
        }
        if other.count > 0 {
            self.min = self.min.min(other.min);
            self.max = self.max.max(other.max);
        }
        self.count += other.count;
        self.sum_ns = self.sum_ns.saturating_add(other.sum_ns);
    }
}

/// Fires of one (kind, requested period) pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerSlot {
    /// Kind of the timers in this slot.
    pub kind: TimerKind,
    /// Requested period or delay, rounded to the millisecond; `None` for the
    /// slot that gathers the pairs that found no free slot.
    pub period: Option<Duration>,
    /// Fires recorded.
    pub fires: u64,
    /// Interval ticks skipped (coalesced into later fires).
    pub coalesced: u64,
    /// Fires that started before their deadline (must stay 0).
    pub early: u64,
    /// Largest amount a fire started before its deadline.
    pub max_early: Duration,
    /// Lateness of every fire.
    pub lateness: LatenessHistogram,
}

impl TimerSlot {
    fn new(kind: TimerKind, period: Option<Duration>) -> Self {
        Self {
            kind,
            period,
            fires: 0,
            coalesced: 0,
            early: 0,
            max_early: Duration::ZERO,
            lateness: LatenessHistogram::default(),
        }
    }
    fn record(&mut self, fire: &TimerFire) {
        self.fires += 1;
        self.coalesced += u64::from(fire.coalesced);
        if fire.is_early() {
            self.early += 1;
            self.max_early = self.max_early.max(fire.scheduled - fire.fired);
        }
        self.lateness.record(fire.lateness());
    }
    /// Share of the ticks that were coalesced: `coalesced / (fires +
    /// coalesced)` (0 when nothing fired).
    pub fn coalesced_share(&self) -> f64 {
        let total = self.fires + self.coalesced;
        if total == 0 {
            0.0
        } else {
            self.coalesced as f64 / total as f64
        }
    }
}

/// Slots of a [`TimerStats`]; pairs beyond it share one overflow slot.
pub const TIMER_STATS_SLOTS: usize = 24;

/// Lateness of timer fires per kind and requested period, in fixed memory:
/// [`TIMER_STATS_SLOTS`] slots plus one overflow slot, each with a fixed
/// histogram. Recording never allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerStats {
    slots: [Option<TimerSlot>; TIMER_STATS_SLOTS],
    overflow: Option<TimerSlot>,
}

impl Default for TimerStats {
    fn default() -> Self {
        Self {
            slots: [None; TIMER_STATS_SLOTS],
            overflow: None,
        }
    }
}

/// Requested period rounded to the millisecond (the key of a slot).
fn period_key(period: Duration) -> Duration {
    let ms = (period.as_nanos() + 500_000) / 1_000_000;
    Duration::from_millis(u64::try_from(ms).unwrap_or(u64::MAX))
}

impl TimerStats {
    /// Empty statistics.
    pub fn new() -> Self {
        Self::default()
    }
    /// Folds one fire in.
    pub fn record(&mut self, fire: &TimerFire) {
        let key = period_key(fire.period);
        let mut free = None;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            match slot {
                Some(slot) if slot.kind == fire.kind && slot.period == Some(key) => {
                    slot.record(fire);
                    return;
                }
                None if free.is_none() => free = Some(index),
                _ => {}
            }
        }
        let slot = match free.and_then(|index| self.slots.get_mut(index)) {
            Some(slot) => slot.get_or_insert(TimerSlot::new(fire.kind, Some(key))),
            None => self.overflow.get_or_insert(TimerSlot::new(fire.kind, None)),
        };
        slot.record(fire);
    }
    /// Used slots, in order of first fire, then the overflow slot if used.
    pub fn slots(&self) -> impl Iterator<Item = &TimerSlot> {
        self.slots.iter().flatten().chain(self.overflow.iter())
    }
    /// The slot of `kind` with requested `period` (rounded to the ms).
    pub fn slot(&self, kind: TimerKind, period: Duration) -> Option<&TimerSlot> {
        let key = period_key(period);
        self.slots
            .iter()
            .flatten()
            .find(|s| s.kind == kind && s.period == Some(key))
    }
    /// Fires recorded in all slots.
    pub fn fires(&self) -> u64 {
        self.slots().map(|s| s.fires).sum()
    }
    /// Early fires in all slots (must stay 0).
    pub fn early(&self) -> u64 {
        self.slots().map(|s| s.early).sum()
    }
    /// True before the first fire.
    pub fn is_empty(&self) -> bool {
        self.fires() == 0
    }
    /// Forgets everything.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fire(kind: TimerKind, period_ms: u64, late_us: u64, coalesced: u32) -> TimerFire {
        let scheduled = Duration::from_secs(1);
        TimerFire {
            kind,
            period: Duration::from_millis(period_ms),
            scheduled,
            fired: scheduled + Duration::from_micros(late_us),
            coalesced,
        }
    }

    #[test]
    fn histogram_percentiles_stay_inside_the_bucket_and_the_extremes() {
        let mut h = LatenessHistogram::default();
        assert_eq!(h.percentile(50.0), None);
        assert_eq!(h.mean(), None);
        for us in [100, 200, 300, 400, 500, 600, 700, 800, 900, 10_000] {
            h.record(Duration::from_micros(us));
        }
        assert_eq!(h.count(), 10);
        assert_eq!(h.min(), Some(Duration::from_micros(100)));
        assert_eq!(h.max(), Some(Duration::from_millis(10)));
        assert_eq!(h.mean(), Some(Duration::from_micros(1_450)));
        let p50 = h.percentile(50.0).unwrap_or_default();
        assert!(p50 >= Duration::from_micros(250) && p50 <= Duration::from_micros(500));
        let p99 = h.percentile(99.0).unwrap_or_default();
        assert!(p99 > Duration::from_millis(8) && p99 <= Duration::from_millis(10));
        assert_eq!(h.percentile(100.0), Some(Duration::from_millis(10)));
        assert_eq!(h.percentile(0.0), Some(Duration::from_micros(100)));
        let mut merged = LatenessHistogram::default();
        merged.merge(&h);
        merged.merge(&LatenessHistogram::default());
        assert_eq!(merged, h);
        let mut huge = LatenessHistogram::default();
        huge.record(Duration::from_secs(5));
        assert_eq!(huge.percentile(95.0), Some(Duration::from_secs(5)));
    }

    #[test]
    fn stats_group_by_kind_and_rounded_period_and_count_coalesced_and_early() {
        let mut stats = TimerStats::new();
        assert!(stats.is_empty());
        stats.record(&fire(TimerKind::Interval, 16, 300, 0));
        stats.record(&fire(TimerKind::Interval, 16, 40_000, 2));
        stats.record(&TimerFire {
            period: Duration::from_micros(16_400),
            ..fire(TimerKind::Interval, 16, 100, 0)
        });
        stats.record(&fire(TimerKind::Once, 16, 100, 0));
        let early = TimerFire {
            fired: Duration::from_millis(999),
            ..fire(TimerKind::Once, 500, 0, 0)
        };
        assert!(early.is_early());
        assert_eq!(early.lateness(), Duration::ZERO);
        stats.record(&early);
        let interval = stats.slot(TimerKind::Interval, Duration::from_millis(16));
        let interval = interval
            .copied()
            .unwrap_or(TimerSlot::new(TimerKind::Once, None));
        assert_eq!((interval.fires, interval.coalesced), (3, 2));
        assert!((interval.coalesced_share() - 0.4).abs() < 1e-9);
        assert_eq!(stats.slots().count(), 3);
        assert_eq!(stats.early(), 1);
        let once = stats.slot(TimerKind::Once, Duration::from_millis(500));
        assert_eq!(once.map(|s| s.max_early), Some(Duration::from_millis(1)));
        assert_eq!(stats.fires(), 5);
        stats.clear();
        assert!(stats.is_empty());
    }

    #[test]
    fn pairs_beyond_the_fixed_slots_share_the_overflow_slot() {
        let mut stats = TimerStats::new();
        for ms in 0..(TIMER_STATS_SLOTS as u64 + 5) {
            stats.record(&fire(TimerKind::Sleep, ms + 1, 10, 0));
        }
        assert_eq!(stats.slots().count(), TIMER_STATS_SLOTS + 1);
        let overflow = stats.slots().last().copied();
        assert_eq!(overflow.map(|s| (s.period, s.fires)), Some((None, 5)));
        assert_eq!(stats.fires(), TIMER_STATS_SLOTS as u64 + 5);
    }

    #[test]
    fn current_fire_is_scoped_and_nests() {
        assert_eq!(current_fire(), None);
        let outer = fire(TimerKind::Once, 1, 0, 0);
        let inner = fire(TimerKind::Interval, 2, 5, 1);
        {
            let _outer = FireScope::enter(outer);
            {
                let _inner = FireScope::enter(inner);
                assert_eq!(current_fire(), Some(inner));
            }
            assert_eq!(current_fire(), Some(outer));
        }
        assert_eq!(current_fire(), None);
    }
}

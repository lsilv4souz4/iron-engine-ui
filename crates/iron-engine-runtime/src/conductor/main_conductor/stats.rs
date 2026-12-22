//! Budget and report of each drain (statistics).
use super::*;

/// Limits one drain so a flood of jobs cannot starve input (decision P-19).
///
/// The budget is spent from the top: urgent jobs, due timers, woken
/// listeners, normal jobs. When it ends before a lower source was reached,
/// that source still gets one turn ([`DrainReport::past_budget`]), so
/// sustained urgent work delays the rest but never stops it.
///
/// A drain always runs at least one job when any is queued, even with
/// `max_jobs == 0` or `max_time == Duration::ZERO`; otherwise a zero budget
/// would leave the queue stuck and re-wake the host forever.
///
/// `max_time` is checked against the clock after the first job and then
/// every [`CLOCK_CHECK_INTERVAL`] jobs, not after every job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a budget does nothing until passed to a drain"]
pub struct DrainBudget {
    /// Most jobs one drain runs (a drain always runs at least one).
    pub max_jobs: usize,
    /// Longest time one drain keeps starting new jobs.
    pub max_time: Duration,
}

impl Default for DrainBudget {
    /// 64 jobs or 2 ms, whichever comes first.
    fn default() -> Self {
        Self {
            max_jobs: 64,
            max_time: Duration::from_millis(2),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// What one drain did.
#[must_use = "a drain report says whether work is left (`remaining`) or a job panicked"]
pub struct DrainReport {
    /// Jobs that ran (due timers and listener runs included).
    pub ran: usize,
    /// Of those, the jobs run after the budget had ended on higher lanes:
    /// one turn for each of the timers, the listeners and the
    /// [`Priority::Normal`] lane the drain had not reached (0 to 3). Above
    /// zero drain after drain, the urgent work alone exceeds the budget and
    /// everything else advances one job per drain.
    pub past_budget: usize,
    /// Jobs and timers skipped because their scope was already cancelled.
    pub skipped_cancelled: usize,
    /// Jobs, due timers and woken listeners left for the next drain; the
    /// host should wake again if non-zero.
    pub remaining: usize,
    /// True when this call was nested inside another drain and did nothing.
    pub nested: bool,
    /// Earliest timer deadline (a clock reading) when the drain ended,
    /// cancelled timers already discarded; `None` when no timer is
    /// scheduled (and in a nested report). The host sleeps until it.
    ///
    /// Drain contract: a timer scheduled by a job during the drain does
    /// not wake the host, so after every drain the host must take its next
    /// deadline from here (or from [`MainConductor::next_deadline`]). Use
    /// [`MainConductor::timers_changed_since_drain`] to know whether a
    /// timer was scheduled or dropped afterwards, outside the drain.
    pub next_deadline: Option<Duration>,
}

//! What the deferred blocks of the UI thread are doing, for the inspector
//! and the MCP server: which state each one is in and since when, and how
//! long waiting, working and mounting took.
//!
//! A deferred block keeps an [`Entry`] and tells it its changes; nothing
//! here reads a clock (the block passes its own readings) and nothing is
//! kept for a block that was dropped. Components only report with their
//! `inspector` feature on.
//!
//! ```
//! use iron_engine_core::core::defer_stats::{self, DeferPhase, Entry};
//! use iron_engine_core::core::widget::WidgetId;
//! use std::time::Duration;
//!
//! let ms = Duration::from_millis;
//! let entry = Entry::new(WidgetId::next(), ms(0));
//! entry.set(DeferPhase::Loading, ms(40));
//! entry.mounted(Some(ms(40)), ms(90), ms(100));
//! let seen = defer_stats::snapshot();
//! assert_eq!(seen.count(DeferPhase::Ready), 1);
//! assert_eq!(seen.work.longest, ms(50));
//! drop(entry);
//! assert!(defer_stats::snapshot().blocks.is_empty());
//! ```

use std::cell::{Cell, RefCell};
use std::time::Duration;

use crate::core::widget::WidgetId;

/// Where a deferred block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferPhase {
    /// Nothing asked for its content yet.
    Waiting,
    /// Asked for; the content is not there yet.
    Loading,
    /// Mounted.
    Ready,
    /// Its background job failed.
    Failed,
}

impl DeferPhase {
    /// Every phase, in the order a block goes through them.
    pub const ALL: [Self; 4] = [Self::Waiting, Self::Loading, Self::Ready, Self::Failed];

    /// Stable name, used in metrics and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

/// One live deferred block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeferBlock {
    /// The block's widget (its origin tells where the app created it).
    pub widget: WidgetId,
    /// Where it is.
    pub phase: DeferPhase,
    /// The block's clock reading when it got there.
    pub since: Duration,
}

/// How long one kind of step took, over every block so far.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    /// How many were measured.
    pub count: u64,
    /// Their sum.
    pub total: Duration,
    /// The longest.
    pub longest: Duration,
}

impl Timing {
    fn add(&mut self, took: Duration) {
        self.count += 1;
        self.total = self.total.saturating_add(took);
        self.longest = self.longest.max(took);
    }

    /// The mean, when something was measured.
    pub fn mean(&self) -> Option<Duration> {
        let count = u32::try_from(self.count).ok().filter(|c| *c > 0)?;
        Some(self.total / count)
    }
}

/// The deferred blocks of this thread, now and so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeferSnapshot {
    /// The live blocks.
    pub blocks: Vec<DeferBlock>,
    /// Blocks mounted so far.
    pub mounts: u64,
    /// Background jobs that failed so far.
    pub failures: u64,
    /// Jobs sent again after a failure.
    pub retries: u64,
    /// From the creation of a block until something asked for its content.
    pub wait: Timing,
    /// From that until the content could be built (the background job).
    pub work: Timing,
    /// Building the content (the factory, on the UI thread).
    pub mount: Timing,
}

impl DeferSnapshot {
    /// How many live blocks are in `phase`.
    pub fn count(&self, phase: DeferPhase) -> usize {
        self.blocks.iter().filter(|b| b.phase == phase).count()
    }
}

struct Kept {
    key: u64,
    created: Duration,
    block: DeferBlock,
}

#[derive(Default)]
struct Stats {
    kept: Vec<Kept>,
    totals: DeferSnapshot,
}

iron_thread_store::thread_store! {
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static STATS: RefCell<Option<Stats>> = const { RefCell::new(None) };
}

fn with_stats<R>(f: impl FnOnce(&mut Stats) -> R) -> R {
    STATS.with(|stats| f(stats.borrow_mut().get_or_insert_with(Stats::default)))
}

/// The record of one deferred block; dropped with it.
#[derive(Debug)]
pub struct Entry {
    key: u64,
}

impl Entry {
    /// A block just created, at its clock reading `now`.
    pub fn new(widget: WidgetId, now: Duration) -> Self {
        let key = NEXT.with(|n| n.replace(n.get().wrapping_add(1)));
        with_stats(|stats| {
            stats.kept.push(Kept {
                key,
                created: now,
                block: DeferBlock {
                    widget,
                    phase: DeferPhase::Waiting,
                    since: now,
                },
            });
        });
        Self { key }
    }

    fn update(&self, f: impl FnOnce(&mut Stats, usize)) {
        with_stats(|stats| {
            if let Some(at) = stats.kept.iter().position(|k| k.key == self.key) {
                f(stats, at);
            }
        });
    }

    /// The block went to `phase` at `now`.
    pub fn set(&self, phase: DeferPhase, now: Duration) {
        self.update(|stats, at| {
            if let Some(kept) = stats.kept.get_mut(at) {
                if kept.block.phase != phase {
                    kept.block.phase = phase;
                    kept.block.since = now;
                }
            }
        });
    }

    /// The block mounted: asked for at `asked` (`None`: never asked, mounted
    /// directly), its factory ran from `started` to `ended`.
    pub fn mounted(&self, asked: Option<Duration>, started: Duration, ended: Duration) {
        self.update(|stats, at| {
            let Some(kept) = stats.kept.get_mut(at) else {
                return;
            };
            let asked = asked.unwrap_or(started).min(started);
            kept.block.phase = DeferPhase::Ready;
            kept.block.since = ended;
            let created = kept.created;
            stats.totals.mounts += 1;
            stats.totals.wait.add(asked.saturating_sub(created));
            stats.totals.work.add(started.saturating_sub(asked));
            stats.totals.mount.add(ended.saturating_sub(started));
        });
    }

    /// The block's background job failed.
    pub fn failed(&self) {
        with_stats(|stats| stats.totals.failures += 1);
    }

    /// The block's job was sent again.
    pub fn retried(&self) {
        with_stats(|stats| stats.totals.retries += 1);
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        // The thread's store may already be gone at the end of the thread.
        let _ = STATS.try_with(|stats| {
            if let Ok(mut stats) = stats.try_borrow_mut() {
                if let Some(stats) = stats.as_mut() {
                    stats.kept.retain(|k| k.key != self.key);
                }
            }
        });
    }
}

/// The deferred blocks of this thread.
pub fn snapshot() -> DeferSnapshot {
    with_stats(|stats| DeferSnapshot {
        blocks: stats.kept.iter().map(|k| k.block).collect(),
        ..stats.totals.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_block_is_counted_in_its_phase_and_forgotten_when_dropped() {
        let (a, b) = (
            Entry::new(WidgetId::next(), ms(0)),
            Entry::new(WidgetId::next(), ms(5)),
        );
        b.set(DeferPhase::Loading, ms(20));
        let seen = snapshot();
        assert_eq!(seen.count(DeferPhase::Waiting), 1);
        assert_eq!(seen.count(DeferPhase::Loading), 1);
        let loading = seen.blocks.iter().find(|b| b.phase == DeferPhase::Loading);
        assert_eq!(loading.map(|b| b.since), Some(ms(20)));
        drop(a);
        drop(b);
        assert!(snapshot().blocks.is_empty());
    }

    #[test]
    fn a_mount_splits_its_time_into_wait_work_and_mount() {
        let entry = Entry::new(WidgetId::next(), ms(100));
        entry.set(DeferPhase::Loading, ms(400));
        entry.failed();
        entry.retried();
        entry.mounted(Some(ms(400)), ms(650), ms(660));
        let seen = snapshot();
        assert_eq!(seen.count(DeferPhase::Ready), 1);
        assert_eq!(
            (seen.mounts, seen.failures, seen.retries),
            (1, 1, 1),
            "{seen:?}"
        );
        assert_eq!(seen.wait.longest, ms(300));
        assert_eq!(seen.work.longest, ms(250));
        assert_eq!(seen.mount.longest, ms(10));
        assert_eq!(seen.work.mean(), Some(ms(250)));
        // The totals outlive the block.
        drop(entry);
        assert_eq!(snapshot().mounts, 1);
    }
}

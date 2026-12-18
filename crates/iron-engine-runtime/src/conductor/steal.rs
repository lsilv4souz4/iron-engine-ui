//! Stealing helpers shared by the fork-join scopes and the worker pool:
//! a tiny xorshift64* generator (random victim, Blumofe-Leiserson) and
//! "steal half" (Tokio-style) on a `VecDeque`.
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

/// xorshift64* state. Never zero.
#[derive(Debug, Clone)]
pub(crate) struct XorShift(u64);

impl XorShift {
    /// Seeds from `seed` (mixed with splitmix64 so close seeds diverge).
    pub(crate) fn new(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Self(z.max(1))
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value in `0..bound` (`0` when `bound` is 0).
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        let bound = bound.max(1) as u64;
        usize::try_from(self.next_u64() % bound).unwrap_or(0)
    }
}

static SEEDS: AtomicU64 = AtomicU64::new(1);

iron_thread_store::thread_store! {
    static RNG: Cell<Option<XorShift>> = const { Cell::new(None) };
}

/// First victim offset of a steal pass for participant `me` among `count`:
/// random in `1..count`, from a per-thread generator seeded from `me` and a
/// process-wide counter. The pass then tries [`victim_at`] for
/// `n in 0..count - 1`, so every other participant is tried once.
pub(crate) fn start_offset(me: usize, count: usize) -> usize {
    if count <= 2 {
        return 1;
    }
    RNG.with(|cell| {
        let mut rng = cell.take().unwrap_or_else(|| {
            let n = SEEDS.fetch_add(1, Ordering::Relaxed);
            XorShift::new((me as u64).wrapping_shl(32) ^ n)
        });
        let offset = 1 + rng.below(count - 1);
        cell.set(Some(rng));
        offset
    })
}

/// The `n`-th victim of a pass: offsets rotate inside `1..count`.
pub(crate) fn victim_at(me: usize, count: usize, start: usize, n: usize) -> usize {
    let span = count.saturating_sub(1).max(1);
    let offset = 1 + (start.saturating_sub(1) + n) % span;
    (me + offset) % count.max(1)
}

/// Takes `ceil(k/2)` jobs from the front of `victim` (k = its length): the
/// oldest is returned to run now, the others (order kept) go to `extras`.
pub(crate) fn steal_half<T>(victim: &mut VecDeque<T>, extras: &mut Vec<T>) -> Option<T> {
    let take = victim.len().div_ceil(2);
    let first = victim.pop_front()?;
    extras.extend(victim.drain(..take.saturating_sub(1)));
    Some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steal_half_moves_ceil_k_over_2() {
        for k in 1usize..=9 {
            let mut victim: VecDeque<usize> = (0..k).collect();
            let mut extras = Vec::new();
            let first = steal_half(&mut victim, &mut extras);
            assert_eq!(first, Some(0));
            let taken = 1 + extras.len();
            assert_eq!(taken, k.div_ceil(2), "k={k}");
            assert_eq!(victim.len(), k - taken);
            // FIFO order kept: extras are 1.. in order, victim keeps the newest.
            assert!(extras.iter().copied().eq(1..taken));
            assert_eq!(victim.front().copied(), (k > taken).then_some(taken));
        }
        let mut empty: VecDeque<u8> = VecDeque::new();
        assert_eq!(steal_half(&mut empty, &mut Vec::new()), None);
    }

    #[test]
    fn victim_choice_is_not_always_next() {
        let mut rng = XorShift::new(42);
        let count = 8;
        let mut hits = [0usize; 8];
        for _ in 0..4_000 {
            if let Some(h) = hits.get_mut(1 + rng.below(count - 1)) {
                *h += 1;
            }
        }
        assert_eq!(hits.first().copied(), Some(0), "never offset 0");
        assert!(
            hits.get(1).copied() < Some(1_000),
            "offset 1 dominates: {hits:?}"
        );
        assert!(hits.iter().skip(1).all(|&h| h > 200), "spread: {hits:?}");
        // A full pass still visits every other participant exactly once.
        for start in 1..count {
            let mut seen: Vec<usize> = (0..count - 1)
                .map(|n| victim_at(3, count, start, n))
                .collect();
            seen.sort_unstable();
            let expected: Vec<usize> = (0..count).filter(|&v| v != 3).collect();
            assert_eq!(seen, expected);
        }
    }
}

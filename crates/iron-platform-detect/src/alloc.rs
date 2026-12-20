//! A global allocator that counts. Off unless the program declares it:
//!
//! ```
//! use iron_platform_detect::alloc::{self, CountingAllocator};
//!
//! #[global_allocator]
//! static ALLOCATOR: CountingAllocator = CountingAllocator;
//!
//! let before = alloc::stats().expect("declared above");
//! let list = vec![0u8; 1000];
//! let after = alloc::stats().expect("declared above");
//! assert!(after.allocated_bytes - before.allocated_bytes >= 1000);
//! # drop(list);
//! ```
//!
//! The counts are exact and the same on every machine, so they tell two
//! versions apart where times cannot. Each allocation costs a few atomic
//! additions: for tests and tuning builds, not for what is released.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

static COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);
static FREED_COUNT: AtomicU64 = AtomicU64::new(0);
static FREED: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

/// Heap use of the whole process since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocStats {
    /// Allocations made; growing or shrinking one counts as another.
    pub allocations: u64,
    /// Bytes asked for, freed or not.
    pub allocated_bytes: u64,
    /// Allocations still alive.
    pub live_allocations: u64,
    /// Bytes still alive.
    pub live_bytes: u64,
    /// The most bytes alive at once.
    pub peak_bytes: u64,
}

/// The counts; `None` when [`CountingAllocator`] is not the program's.
pub fn stats() -> Option<AllocStats> {
    if COUNT.load(Relaxed) == 0 {
        // Nothing counted yet: is nobody counting, or did nothing allocate?
        drop(std::hint::black_box(Box::new(0u8)));
    }
    // Freed first: a block freed in between is then never counted twice.
    let (freed_count, freed) = (FREED_COUNT.load(Relaxed), FREED.load(Relaxed));
    let (allocations, allocated_bytes) = (COUNT.load(Relaxed), ALLOCATED.load(Relaxed));
    (allocations > 0).then(|| AllocStats {
        allocations,
        allocated_bytes,
        live_allocations: allocations.saturating_sub(freed_count),
        live_bytes: allocated_bytes.saturating_sub(freed),
        peak_bytes: PEAK.load(Relaxed),
    })
}

fn took(bytes: usize) {
    COUNT.fetch_add(1, Relaxed);
    let total = ALLOCATED.fetch_add(bytes as u64, Relaxed) + bytes as u64;
    PEAK.fetch_max(total.saturating_sub(FREED.load(Relaxed)), Relaxed);
}

fn gave(bytes: usize) {
    FREED_COUNT.fetch_add(1, Relaxed);
    FREED.fetch_add(bytes as u64, Relaxed);
}

/// The system's allocator, counting (see the [module](self)).
#[derive(Clone, Copy, Debug, Default)]
pub struct CountingAllocator;

// SAFETY: every method forwards its arguments unchanged to `System`, which
// upholds the contract of `GlobalAlloc`; the counters are atomics, so counting
// never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let block = System.alloc(layout);
        if !block.is_null() {
            took(layout.size());
        }
        block
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let block = System.alloc_zeroed(layout);
        if !block.is_null() {
            took(layout.size());
        }
        block
    }
    unsafe fn realloc(&self, old: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let block = System.realloc(old, layout, size);
        if !block.is_null() {
            gave(layout.size());
            took(size);
        }
        block
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        System.dealloc(block, layout);
        gave(layout.size());
    }
}

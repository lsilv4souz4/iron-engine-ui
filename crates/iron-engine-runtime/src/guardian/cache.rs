//! The inventory of caches: what each one holds, its limit, how well it
//! works, and how to make it give memory back.
//!
//! A cache describes itself once, in a `static`, with plain functions. They
//! run on the thread that asks: a cache kept per thread answers for the UI
//! thread, a process-wide one for the process. Registering costs one lock on
//! the first use of the cache and nothing after it.

use super::Pressure;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// What a cache holds now and how it has worked so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheUsage {
    /// Bytes held (an estimate of the payload).
    pub bytes: u64,
    /// Limit in bytes, when the cache has one.
    pub budget_bytes: Option<u64>,
    /// Entries held.
    pub entries: u64,
    /// Lookups answered by the cache, when it counts them.
    pub hits: Option<u64>,
    /// Lookups that had to do the work, when it counts them.
    pub misses: Option<u64>,
    /// Entries dropped to stay inside the limits, when it counts them.
    pub evictions: Option<u64>,
}

impl CacheUsage {
    /// Share of lookups the cache answered (0 to 1); `None` before the first.
    pub fn hit_ratio(&self) -> Option<f64> {
        let (hits, misses) = (self.hits?, self.misses?);
        let total = hits.saturating_add(misses);
        (total > 0).then(|| hits as f64 / total as f64)
    }
}

/// A cache of the library or of the app, as the guardian sees it.
///
/// ```
/// use iron_engine_runtime::guardian::{self, Cache, CacheUsage, Pressure};
/// use std::sync::Mutex;
///
/// static THUMBNAILS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// static CACHE: Cache = Cache::new(
///     "app.thumbnails",
///     || CacheUsage {
///         bytes: THUMBNAILS.lock().map_or(0, |t| t.len() as u64),
///         ..CacheUsage::default()
///     },
///     |_| THUMBNAILS.lock().map_or(0, |mut t| std::mem::take(&mut *t).len()),
/// );
///
/// if let Ok(mut thumbnails) = THUMBNAILS.lock() {
///     thumbnails.resize(1000, 0);
/// }
/// guardian::register_cache(&CACHE);
/// assert_eq!(guardian::memory_pressure(Pressure::Moderate), 1000);
/// ```
#[derive(Debug)]
pub struct Cache {
    name: &'static str,
    usage: fn() -> CacheUsage,
    purge: fn(Pressure) -> usize,
    reclaimed: AtomicU64,
}

impl Cache {
    /// A cache called `name` (`area.what`, such as `text.layout`). `purge`
    /// returns the bytes it freed: on [`Pressure::Moderate`] what nothing on
    /// screen uses, on [`Pressure::Critical`] everything it can build again.
    pub const fn new(
        name: &'static str,
        usage: fn() -> CacheUsage,
        purge: fn(Pressure) -> usize,
    ) -> Self {
        Self {
            name,
            usage,
            purge,
            reclaimed: AtomicU64::new(0),
        }
    }

    /// Its name.
    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// One line of the inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheReport {
    /// Name of the cache.
    pub name: &'static str,
    /// What it holds now.
    pub usage: CacheUsage,
    /// Bytes it gave back under memory pressure so far.
    pub reclaimed_bytes: u64,
}

static CACHES: Mutex<Vec<&'static Cache>> = Mutex::new(Vec::new());

/// Adds `cache` to the inventory; a cache already there changes nothing.
pub fn register_cache(cache: &'static Cache) {
    let mut caches = CACHES.lock().unwrap_or_else(PoisonError::into_inner);
    if !caches.iter().any(|known| std::ptr::eq(*known, cache)) {
        caches.push(cache);
    }
}

fn registered() -> Vec<&'static Cache> {
    // A copy: a cache may register another one while it answers.
    CACHES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Every registered cache and what it holds, by name.
pub fn caches() -> Vec<CacheReport> {
    let mut list: Vec<CacheReport> = registered()
        .into_iter()
        .map(|cache| CacheReport {
            name: cache.name,
            usage: (cache.usage)(),
            reclaimed_bytes: cache.reclaimed.load(Ordering::Relaxed),
        })
        .collect();
    list.sort_by_key(|c| c.name);
    list
}

/// Asks every cache to give memory back; returns the bytes freed. One that
/// panics does not stop the others.
pub(super) fn purge(level: Pressure) -> usize {
    let mut total = 0usize;
    for cache in registered() {
        if let Ok(freed) = catch_unwind(AssertUnwindSafe(|| (cache.purge)(level))) {
            cache.reclaimed.fetch_add(freed as u64, Ordering::Relaxed);
            total = total.saturating_add(freed);
        }
    }
    total
}

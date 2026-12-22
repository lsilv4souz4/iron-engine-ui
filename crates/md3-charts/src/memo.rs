//! A per-revision cache inside data that the UI thread and a worker
//! of the compute executor both read (a [`crate::PlotSpec`] is `Sync`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use iron_engine_core::layout::engine::LayoutRect;

/// A value behind a mutex that is `Clone` (the copy starts with the same
/// content) and never poisons.
#[derive(Debug, Default)]
pub(crate) struct Memo<T>(Mutex<T>);

impl<T> Memo<T> {
    pub(crate) fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T: Clone> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self::new(self.lock().clone())
    }
}

/// The layout of a kind, kept for one plot size. The layout is
/// computed in plot-local coordinates (origin at 0, 0) and the callers add
/// the plot's origin, so the raster (local rectangle) and the hit test,
/// anchors and labels (screen rectangle) share one entry: a memo keyed by
/// the whole rectangle recomputed the layout twice per frame during the
/// `Draw` entry and again after every raster.
#[derive(Debug)]
pub(crate) struct SizeMemo<T> {
    slot: Memo<Option<([u32; 4], Arc<T>)>>,
    builds: AtomicU64,
}

impl<T> Default for SizeMemo<T> {
    fn default() -> Self {
        Self {
            slot: Memo::new(None),
            builds: AtomicU64::new(0),
        }
    }
}

impl<T> Clone for SizeMemo<T> {
    fn clone(&self) -> Self {
        Self {
            slot: Memo::new(self.slot.lock().clone()),
            builds: AtomicU64::new(0),
        }
    }
}

impl<T> SizeMemo<T> {
    /// The layout for a `width × height` plot, built by `build` when the
    /// size changed (`build` receives no origin: it lays out at 0, 0).
    pub(crate) fn get(&self, width: f32, height: f32, build: impl FnOnce() -> T) -> Arc<T> {
        self.get_with(width, height, [0.0, 0.0], build)
    }

    /// Like [`Self::get`], also keyed by two sizes the layout depends on
    /// besides the plot's (the theme's), so another theme builds again.
    pub(crate) fn get_with(
        &self,
        width: f32,
        height: f32,
        extra: [f32; 2],
        build: impl FnOnce() -> T,
    ) -> Arc<T> {
        let key = [
            width.to_bits(),
            height.to_bits(),
            extra[0].to_bits(),
            extra[1].to_bits(),
        ];
        if let Some((k, v)) = self.slot.lock().as_ref() {
            if *k == key {
                return Arc::clone(v);
            }
        }
        // Built outside the lock: a worker may draw while the UI thread hits.
        let v = Arc::new(build());
        self.builds.fetch_add(1, Ordering::Relaxed);
        *self.slot.lock() = Some((key, Arc::clone(&v)));
        v
    }

    /// How many layouts were built (tests).
    #[cfg(test)]
    pub(crate) fn builds(&self) -> u64 {
        self.builds.load(Ordering::Relaxed)
    }
}

/// `rect` laid out at the origin, moved to `plot`'s origin.
pub(crate) fn at(plot: LayoutRect, rect: LayoutRect) -> LayoutRect {
    LayoutRect::new(rect.x + plot.x, rect.y + plot.y, rect.width, rect.height)
}

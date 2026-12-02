//! Contract for system preferences: light/dark, accent color,
//! reduced motion, high contrast, transparency and text scale.
//! Absent values are `None` (unknown), never "false".

use crate::{NativeWindowHandle, PlatformResult};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Color scheme preferred by the user.
pub enum ColorScheme {
    /// Light theme.
    Light,
    /// Dark theme.
    Dark,
}

/// Point-in-time reading of the preferences. Call it when activating the window or on receiving
/// the notice from [`SystemPreferencesProvider::subscribe`], not every frame.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SystemPreferences {
    /// Color scheme; `None` when the system does not report it.
    pub color_scheme: Option<ColorScheme>,
    /// User accent color, 8-bit sRGB `[r, g, b]`.
    pub accent: Option<[u8; 3]>,
    /// `true` when the user asked for less animation.
    pub reduced_motion: Option<bool>,
    /// High contrast on; `None` when the system does not report it.
    pub high_contrast: Option<bool>,
    /// Transparency effects on; `None` when the system does not report it.
    pub transparency: Option<bool>,
    /// Text scale factor chosen by the user (`1.0` = 100%).
    pub text_scale: Option<f32>,
}

/// Notice of a preferences change; it does not do the reading, it only wakes the host.
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Live subscription to changes. Dropping the value cancels the subscription, on the
/// same UI thread that created it.
pub trait PreferencesSubscription: std::fmt::Debug {}

/// Reading of the system's visual preferences.
pub trait SystemPreferencesProvider: Send + Sync {
    /// Reads the current preferences. It may block: on Linux it asks D-Bus and
    /// runs `gsettings`, so call it from a worker when that can take long.
    fn read(&self) -> PlatformResult<SystemPreferences>;

    /// Notifies through `wake` when the preferences change. The callback must only
    /// schedule work; the reading ([`Self::read`]) comes later.
    fn subscribe(
        &self,
        window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>>;

    /// Whether the device is a television driven by a remote
    /// control (Android `UI_MODE_TYPE_TELEVISION`). The host turns
    /// geometric arrow-key navigation on by default there. `None` where the
    /// platform does not say, which the host reads as "not a TV": the
    /// default here, kept by Windows, macOS, Linux, iOS and the web (tvOS is
    /// not a target yet).
    fn is_television(&self) -> Option<bool> {
        None
    }
}

/// Process-wide list of [`WakeFn`]s for platforms whose preference changes
/// arrive as one global "something changed" notice (Android configuration
/// changes, iOS trait changes). Keep one in a `static`:
///
/// ```
/// use iron_platform::WakeRegistry;
/// static REGISTRY: WakeRegistry = WakeRegistry::new();
/// let _subscription = REGISTRY.subscribe(std::sync::Arc::new(|| {}));
/// REGISTRY.notify(); // wakes every live subscription
/// ```
#[derive(Default)]
pub struct WakeRegistry {
    subscribers: std::sync::Mutex<Vec<(u64, WakeFn)>>,
    next_id: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for WakeRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WakeRegistry")
            .field("subscriptions", &self.len())
            .finish()
    }
}

impl WakeRegistry {
    /// An empty registry, usable in a `static`.
    pub const fn new() -> Self {
        Self {
            subscribers: std::sync::Mutex::new(Vec::new()),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(u64, WakeFn)>> {
        self.subscribers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Adds `wake`; dropping the returned subscription removes it.
    pub fn subscribe(&'static self, wake: WakeFn) -> Box<dyn PreferencesSubscription> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.lock().push((id, wake));
        Box::new(RegistrySubscription { registry: self, id })
    }

    /// Calls every live [`WakeFn`]. The list is copied first, so a callback
    /// may subscribe or cancel without deadlocking.
    pub fn notify(&self) {
        let wakes: Vec<WakeFn> = self.lock().iter().map(|(_, wake)| wake.clone()).collect();
        for wake in wakes {
            wake();
        }
    }

    /// Number of live subscriptions.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// `true` when nobody is subscribed.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

struct RegistrySubscription {
    registry: &'static WakeRegistry,
    id: u64,
}

impl std::fmt::Debug for RegistrySubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistrySubscription")
            .field("id", &self.id)
            .finish()
    }
}

impl PreferencesSubscription for RegistrySubscription {}

impl Drop for RegistrySubscription {
    fn drop(&mut self) {
        self.registry.lock().retain(|(id, _)| *id != self.id);
    }
}

#[cfg(test)]
mod registry_tests {
    use super::WakeRegistry;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn notify_wakes_live_subscriptions_and_drop_cancels() {
        static REGISTRY: WakeRegistry = WakeRegistry::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let first = REGISTRY.subscribe(Arc::new(move || {
            h.fetch_add(1, Ordering::Relaxed);
        }));
        let h = hits.clone();
        let second = REGISTRY.subscribe(Arc::new(move || {
            h.fetch_add(10, Ordering::Relaxed);
        }));
        REGISTRY.notify();
        assert_eq!(hits.load(Ordering::Relaxed), 11);
        drop(first);
        REGISTRY.notify();
        assert_eq!(hits.load(Ordering::Relaxed), 21);
        drop(second);
        assert!(REGISTRY.is_empty());
    }

    #[test]
    fn a_callback_may_subscribe_during_notify() {
        static REGISTRY: WakeRegistry = WakeRegistry::new();
        // Subscribing and cancelling inside the callback must not deadlock.
        let _outer = REGISTRY.subscribe(Arc::new(|| {
            let inner = REGISTRY.subscribe(Arc::new(|| {}));
            drop(inner);
        }));
        REGISTRY.notify();
        assert_eq!(REGISTRY.len(), 1);
    }
}

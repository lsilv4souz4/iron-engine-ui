//! A hook for the moment the app has been idle (no input, no
//! animation) for a while, and for the input that ends it. The app releases
//! its own caches there (decoders, thumbnails off screen); the host releases
//! what it rebuilds on demand (effect scratch textures, the persistent frame
//! of partial repaint). Driven by one loop deadline, never by polling: with no
//! hook set it costs nothing.
use super::*;
use std::time::Duration;

/// How long without input or animation makes an idle moment for the widgets
/// that wait for one.
pub(crate) const IDLE_QUIET: Duration = Duration::from_millis(50);

/// What [`WinitApp::with_on_idle`] and [`WinitApp::with_on_wake`] keep.
#[derive(Default)]
pub(crate) struct IdleHook {
    after: Duration,
    on_idle: Option<Box<dyn FnMut(Duration)>>,
    on_wake: Option<Box<dyn FnMut()>>,
    last_activity: Option<crate::HostInstant>,
    idle: bool,
    /// Item 7: ask the OS to take back idle pages after the release.
    trim_working_set: bool,
}

/// The system's notice of low memory, where it comes through
/// [`ProcessMetrics::watch_low_memory`](crate::platform::ProcessMetrics::watch_low_memory)
/// and not through the event loop.
#[derive(Debug, Default)]
pub(crate) struct LowMemory {
    /// Left by the system's thread, taken by the loop.
    pub(crate) notice: Arc<std::sync::atomic::AtomicBool>,
    watching: bool,
}

impl std::fmt::Debug for IdleHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdleHook")
            .field("after", &self.after)
            .field("idle", &self.idle)
            .finish_non_exhaustive()
    }
}

impl WinitApp {
    /// Calls `on_idle` once after `after` without input or animation
    /// (10 s is a good default), with the time idle. The host first releases
    /// what it rebuilds on demand (effect scratch textures, the persistent
    /// frame of [`with_flat_damage`](Self::with_flat_damage)); the next
    /// frame recreates them. See [`with_on_wake`](Self::with_on_wake).
    pub fn with_on_idle(
        mut self,
        after: Duration,
        on_idle: impl FnMut(Duration) + 'static,
    ) -> Self {
        self.idle_hook.after = after;
        self.idle_hook.on_idle = Some(Box::new(on_idle));
        self
    }

    /// Called on the first input after [`with_on_idle`](Self::with_on_idle) fired.
    pub fn with_on_wake(mut self, on_wake: impl FnMut() + 'static) -> Self {
        self.idle_hook.on_wake = Some(Box::new(on_wake));
        self
    }

    /// Windows only, off by default: after the idle release, ask the
    /// OS to take back the idle pages of the process
    /// (`SetProcessWorkingSetSizeEx(-1, -1)`). Only the Task Manager number
    /// changes; the pages come back on demand. Needs
    /// [`with_on_idle`](Self::with_on_idle) (any callback) to set the time.
    pub fn with_trim_working_set_on_idle(mut self, trim: bool) -> Self {
        self.idle_hook.trim_working_set = trim;
        self
    }

    /// The idle hook fired and no input came since.
    pub fn is_idle(&self) -> bool {
        self.idle_hook.idle
    }

    /// The host loop calls this after each iteration (`animating`:
    /// the iteration animated). Fires the idle hook when due and returns
    /// when to look again (`None`: no hook, already idle, or animating).
    pub fn poll_idle(
        &mut self,
        now: crate::HostInstant,
        animating: bool,
    ) -> Option<crate::HostInstant> {
        // Without `with_on_idle` there is no idle time: `on_wake` alone never fires.
        self.idle_hook.on_idle.as_ref()?;
        if animating {
            self.note_activity(now);
            return None;
        }
        if self.idle_hook.idle {
            return None;
        }
        let since = *self.idle_hook.last_activity.get_or_insert(now);
        let due = since + self.idle_hook.after;
        if now < due {
            return Some(due);
        }
        self.idle_hook.idle = true;
        self.release_idle_memory();
        if self.idle_hook.trim_working_set {
            // Unsupported elsewhere: nothing to do there.
            let _ = crate::platform::shared().process.trim_working_set();
        }
        if let Some(on_idle) = &mut self.idle_hook.on_idle {
            on_idle(now.saturating_duration_since(since));
        }
        None
    }

    /// Tells the widgets that wait for it
    /// ([`iron_engine_core::core::idle`]) that the app is idle: no animation,
    /// no frame scheduled and no input for `IDLE_QUIET`. The host loop
    /// calls this after each iteration; returns when to look again (`None`:
    /// nobody waits, told now, or an animation will come back here).
    pub fn poll_idle_signal(
        &mut self,
        now: crate::HostInstant,
        animating: bool,
        frame_scheduled: bool,
    ) -> Option<crate::HostInstant> {
        use iron_engine_core::core::idle;
        idle::host_reports_idle();
        if animating {
            self.idle_hook.last_activity = Some(now);
            return None;
        }
        if frame_scheduled {
            return None;
        }
        if !idle::has_waiters() {
            return None;
        }
        if let Some(last) = self.idle_hook.last_activity {
            let due = last + IDLE_QUIET;
            if now < due {
                return Some(due);
            }
        }
        idle::note_idle();
        None
    }

    /// Input (or an animation) happened at `now`.
    pub(crate) fn note_activity(&mut self, now: crate::HostInstant) {
        self.idle_hook.last_activity = Some(now);
        if std::mem::take(&mut self.idle_hook.idle) {
            if let Some(on_wake) = &mut self.idle_hook.on_wake {
                on_wake();
            }
        }
    }

    /// Asks once to be told when the system runs out of memory.
    pub(crate) fn watch_low_memory(&mut self, services: &crate::platform::PlatformServices) {
        if std::mem::replace(&mut self.low_memory.watching, true) {
            return;
        }
        let (notice, wake) = (self.low_memory.notice.clone(), self.main_handle.clone());
        // Unsupported where the event loop tells (Android, iOS) or nobody does.
        let _ = services.process.watch_low_memory(Arc::new(move || {
            if !notice.swap(true, std::sync::atomic::Ordering::AcqRel) {
                wake.wake();
            }
        }));
    }

    /// The system is short of memory: every cache of the inventory, the
    /// deferred cleanups and the GPU scratch go; frames rebuild what they need.
    /// The only path, whoever brings the notice.
    pub(crate) fn release_for_low_memory(&mut self) {
        iron_engine_runtime::guardian::memory_pressure(
            iron_engine_runtime::guardian::Pressure::Critical,
        );
        self.release_gpu_scratch(true);
    }

    /// What the host rebuilds on demand, released when idle.
    fn release_idle_memory(&mut self) {
        self.surface.release_scratch(true);
        self.surface.invalidate_kept_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_runtime::guardian;

    #[test]
    fn a_shortage_of_memory_reaches_the_loop_and_cleans_once() {
        let (services, device) = iron_platform::mock::MockPlatform::services();
        let mut app = WinitApp::new("Low memory", 100, 100);
        assert!(!device.run_out_of_memory(), "nobody asked yet");
        app.watch_low_memory(&services);
        let before = guardian::report().purges_total;
        assert!(device.run_out_of_memory());
        assert!(device.run_out_of_memory());
        assert_eq!(
            guardian::report().purges_total,
            before,
            "the system's thread only leaves a mark"
        );
        // A drain may take the wake; the mark stays.
        app.drain_pending_tasks();
        app.service_notices(&services);
        app.service_notices(&services);
        assert_eq!(guardian::report().purges_total, before + 1);
        // The same path for the event loop's warning and for automation.
        app.simulate_memory_warning();
        assert_eq!(guardian::report().purges_total, before + 2);
    }
}

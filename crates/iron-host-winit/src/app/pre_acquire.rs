//! Screen image taken right after presenting, while the frames carry on.
//!
//! With vsync, taking the screen image (`get_current_texture`) waits until one
//! becomes free. In the middle of the frame, this wait comes after the scene has already
//! read the input, which ages during it, and the events that arrive during the
//! wait only enter the following frame, which waits again. By taking the image
//! right after presenting, the wait happens earlier: the events that arrive during it
//! are handled right afterwards and go straight into the next frame.
use super::*;

/// Two frames closer together than this count as a sequence (animation,
/// drag, scroll): only then is it worth taking the image ahead of time.
const CONTINUOUS: std::time::Duration = std::time::Duration::from_millis(50);

iron_thread_store::thread_store! {
    /// Last presentation of the main window.
    static LAST_PRESENT: std::cell::Cell<Option<crate::HostInstant>> =
        const { std::cell::Cell::new(None) };
}

/// On by default; `IRON_PRE_ACQUIRE=0` turns it off (to compare measurements).
/// On the web, never: the canvas image is destroyed at the end of the task that
/// took it, and the following frame (another task) would submit it already destroyed, a
/// WebGPU validation error that discards the GPU.
#[cfg(target_arch = "wasm32")]
fn enabled() -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("IRON_PRE_ACQUIRE").is_none_or(|v| v != "0"))
}

impl WinitApp {
    /// After presenting: if the frames come in sequence, already takes the next
    /// screen image. A still screen does not get here twice in a row.
    pub(super) fn pre_acquire_next(&mut self) {
        let now = crate::HostInstant::now();
        let previous = LAST_PRESENT.with(|last| last.replace(Some(now)));
        if !enabled() || self.pre_acquired.is_some() {
            return;
        }
        let continuous = previous
            .and_then(|p| now.checked_duration_since(p))
            .is_some_and(|gap| gap < CONTINUOUS);
        if !continuous {
            return;
        }
        // The same gate as the frame (backoff after a failed
        // acquisition, nothing while the view is out of its window).
        if !self.acquire_gate.may_acquire(now) || super::acquire_gate::main_view_hidden() {
            return;
        }
        let Some(surface) = &self.surface else {
            return;
        };
        let (acquired, wait) = super::telemetry::timed(|| surface.get_current_texture());
        if let Some(t) = &self.telemetry {
            t.frame_wait(iron_engine_core::core::telemetry::FrameWait::Acquire, wait);
        }
        super::acquire_gate::log_slow_acquire("pre-acquire", wait, &acquired);
        if let Some(outcome) = super::acquire_gate::outcome_of(&acquired) {
            self.acquire_gate.note(outcome, crate::HostInstant::now());
            // Nothing was skipped: no retry of its own, only the block.
            self.acquire_gate.forget_retry();
        }
        if let wgpu::CurrentSurfaceTexture::Success(t)
        | wgpu::CurrentSurfaceTexture::Suboptimal(t) = acquired
        {
            self.pre_acquired = Some(t);
        }
    }
}

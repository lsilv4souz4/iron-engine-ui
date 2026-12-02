//! Taking the screen image without holding the main thread.
//!
//! On iOS, `get_current_texture` is Metal's `nextDrawable`, which blocks the
//! main thread for up to a second when the layer is out of its window (a
//! full-screen modal such as the photo picker took the screen) or not yet
//! composited after the app becomes active again. It then answers `Timeout`.
//! Before this gate the host tried again on the very next frame and blocked
//! again; a main thread that never answers is what XCTest reports as
//! `kAXErrorServerNotFound` while the process stays alive.
//!
//! The gate:
//! * skips the acquisition while the view is out of its window (asked of the
//!   platform, `NativeWindowQueries::view_in_window`; where the platform does
//!   not know, the view counts as in its window);
//! * after a failed acquisition (timeout, occluded, validation) does not try
//!   again before a backoff (100 ms, doubling up to 1 s);
//! * keeps one retry deadline for the loop (`about_to_wait`), so a skipped
//!   frame is drawn later without polling: with no skipped frame there is no
//!   deadline, and the host at rest stays at `ControlFlow::Wait`.
//!
//! Slow acquisitions (over [`SLOW_ACQUIRE`]) are logged once each, next to the
//! `FrameWait::Acquire` telemetry they already feed.
use std::time::Duration;

/// First wait after a failed acquisition; it doubles on each further failure.
const FIRST_BACKOFF: Duration = Duration::from_millis(100);
/// Longest wait between two attempts.
const MAX_BACKOFF: Duration = Duration::from_secs(1);
/// An acquisition that took longer than this is logged.
pub(crate) const SLOW_ACQUIRE: Duration = Duration::from_millis(100);

/// What one attempt to take the screen image found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AcquireOutcome {
    /// An image came back (success or suboptimal).
    Acquired,
    /// No image: timeout, occluded or validation error.
    Failed,
    /// Not attempted: the view is out of its window.
    Hidden,
}

/// Backoff state of the main window's acquisition.
#[derive(Debug, Default)]
pub(crate) struct AcquireGate {
    failures: u32,
    /// No acquisition before this instant (set by a failed one only).
    blocked_until: Option<crate::HostInstant>,
    /// A frame was skipped: redraw at this instant.
    retry_at: Option<crate::HostInstant>,
    /// The last check found the view out of its window.
    hidden: bool,
}

fn backoff(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    FIRST_BACKOFF
        .saturating_mul(1u32 << doublings)
        .min(MAX_BACKOFF)
}

impl AcquireGate {
    /// `false` while a failed acquisition's backoff runs: the frame is
    /// skipped and drawn at [`deadline`](Self::deadline).
    pub(crate) fn may_acquire(&self, now: crate::HostInstant) -> bool {
        self.blocked_until.is_none_or(|until| now >= until)
    }

    /// Records an attempt. A success clears everything; a failure blocks the
    /// next attempts for the backoff; a hidden view only schedules a retry
    /// (any other redraw may still try, the check is cheap).
    pub(crate) fn note(&mut self, outcome: AcquireOutcome, now: crate::HostInstant) {
        match outcome {
            AcquireOutcome::Acquired => self.reset(),
            AcquireOutcome::Failed => {
                self.failures = self.failures.saturating_add(1);
                let at = now + backoff(self.failures);
                self.blocked_until = Some(at);
                self.retry_at = Some(at);
            }
            AcquireOutcome::Hidden => {
                self.failures = self.failures.saturating_add(1);
                self.retry_at = Some(now + backoff(self.failures));
                self.hidden = true;
            }
        }
    }

    /// `true` once, on the first check that finds the view back in its
    /// window after it was out: the screen came back without a resume.
    pub(crate) fn take_shown(&mut self) -> bool {
        std::mem::take(&mut self.hidden)
    }

    /// A frame was skipped while blocked: make sure it is retried.
    pub(crate) fn note_skipped(&mut self) {
        if self.retry_at.is_none() {
            self.retry_at = self.blocked_until;
        }
    }

    /// Keeps the block but drops the retry: a failed pre-acquisition skipped
    /// no frame (the last one was presented), so nothing must be redrawn.
    pub(crate) fn forget_retry(&mut self) {
        self.retry_at = None;
    }

    /// The surface was recreated or reconfigured (resume, resize): the next
    /// frame tries at once.
    pub(crate) fn reset(&mut self) {
        // `hidden` stays until `take_shown` reads it.
        *self = Self {
            hidden: self.hidden,
            ..Self::default()
        };
    }

    /// When the loop must wake to redraw a skipped frame; `None` at rest.
    pub(crate) fn deadline(&self) -> Option<crate::HostInstant> {
        self.retry_at
    }

    /// `true` once, when the retry deadline has passed: the caller requests
    /// a redraw.
    pub(crate) fn take_due(&mut self, now: crate::HostInstant) -> bool {
        if self.retry_at.is_some_and(|at| now >= at) {
            self.retry_at = None;
            return true;
        }
        false
    }
}

/// The earlier of two optional deadlines.
pub(crate) fn earliest(
    a: Option<crate::HostInstant>,
    b: Option<crate::HostInstant>,
) -> Option<crate::HostInstant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Outcome of a `get_current_texture` status for the gate.
pub(crate) fn outcome_of(acquired: &wgpu::CurrentSurfaceTexture) -> Option<AcquireOutcome> {
    match acquired {
        wgpu::CurrentSurfaceTexture::Success(_) | wgpu::CurrentSurfaceTexture::Suboptimal(_) => {
            Some(AcquireOutcome::Acquired)
        }
        wgpu::CurrentSurfaceTexture::Timeout
        | wgpu::CurrentSurfaceTexture::Occluded
        | wgpu::CurrentSurfaceTexture::Validation => Some(AcquireOutcome::Failed),
        // Outdated and Lost reconfigure the surface and redraw at once.
        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => None,
    }
}

/// Short name of a status for the log.
pub(crate) fn status_name(acquired: &wgpu::CurrentSurfaceTexture) -> &'static str {
    match acquired {
        wgpu::CurrentSurfaceTexture::Success(_) => "success",
        wgpu::CurrentSurfaceTexture::Suboptimal(_) => "suboptimal",
        wgpu::CurrentSurfaceTexture::Timeout => "timeout",
        wgpu::CurrentSurfaceTexture::Occluded => "occluded",
        wgpu::CurrentSurfaceTexture::Outdated => "outdated",
        wgpu::CurrentSurfaceTexture::Lost => "lost",
        wgpu::CurrentSurfaceTexture::Validation => "validation",
    }
}

/// `true` when the platform says the main view is out of its window. Where it
/// cannot tell (`Unsupported`, error), the view counts as in its window.
pub(crate) fn main_view_hidden() -> bool {
    // Only iOS answers; elsewhere the per-frame call would only build an
    // `Unsupported` error.
    crate::platform::is_ios()
        && matches!(
            crate::platform::shared().window.view_in_window(0),
            Ok(false)
        )
}

/// Logs a slow acquisition (over [`SLOW_ACQUIRE`]) with where it came from
/// and what it returned.
pub(crate) fn log_slow_acquire(site: &str, wait: Duration, acquired: &wgpu::CurrentSurfaceTexture) {
    if wait > SLOW_ACQUIRE {
        crate::log::log_warn!(
            "[iron-engine-ui] acquire_wait {} ms ({site}, {})",
            wait.as_millis(),
            status_name(acquired)
        );
    }
}

impl super::WinitApp {
    /// The main window's retry deadline for `about_to_wait`; when it has
    /// passed, requests the skipped frame.
    pub(super) fn service_acquire_retry(
        &mut self,
        now: crate::HostInstant,
    ) -> Option<crate::HostInstant> {
        if self.acquire_gate.take_due(now) {
            if let Some(win) = &self.window {
                super::scene::request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        // Every secondary window has its own gate.
        let mut deadline = self.acquire_gate.deadline();
        for secondary in self.secondary_windows.values_mut() {
            if secondary.acquire_gate.take_due(now) {
                super::scene::request_redraw(secondary.window.as_ref(), &self.diagnostics);
            }
            deadline = earliest(deadline, secondary.acquire_gate.deadline());
        }
        deadline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeout_blocks_the_next_attempts_with_a_growing_backoff_capped_at_one_second() {
        let t0 = crate::HostInstant::now();
        let mut gate = AcquireGate::default();
        assert!(gate.may_acquire(t0));
        assert_eq!(gate.deadline(), None, "at rest: no deadline");

        gate.note(AcquireOutcome::Failed, t0);
        assert!(
            !gate.may_acquire(t0),
            "no new nextDrawable right after a timeout"
        );
        assert!(!gate.may_acquire(t0 + Duration::from_millis(99)));
        assert!(gate.may_acquire(t0 + Duration::from_millis(100)));
        assert_eq!(gate.deadline(), Some(t0 + Duration::from_millis(100)));

        let mut now = t0;
        for expected in [200, 400, 800, 1000, 1000] {
            gate.note(AcquireOutcome::Failed, now);
            assert_eq!(gate.deadline(), Some(now + Duration::from_millis(expected)));
            now += Duration::from_millis(expected);
        }

        gate.note(AcquireOutcome::Acquired, now);
        assert!(gate.may_acquire(now));
        assert_eq!(gate.deadline(), None, "a success clears the retry");
        gate.note(AcquireOutcome::Failed, now);
        assert_eq!(
            gate.deadline(),
            Some(now + FIRST_BACKOFF),
            "and the backoff starts over"
        );
    }

    #[test]
    fn a_hidden_view_schedules_a_retry_without_blocking_other_redraws() {
        let t0 = crate::HostInstant::now();
        let mut gate = AcquireGate::default();
        gate.note(AcquireOutcome::Hidden, t0);
        assert!(
            gate.may_acquire(t0),
            "a redraw for another reason checks again"
        );
        assert_eq!(gate.deadline(), Some(t0 + FIRST_BACKOFF));
        assert!(!gate.take_due(t0));
        assert!(gate.take_due(t0 + FIRST_BACKOFF), "due once");
        assert!(!gate.take_due(t0 + FIRST_BACKOFF));
        assert_eq!(gate.deadline(), None, "nothing more until another skip");
        assert!(gate.take_shown(), "back in the window: the screen changed");
        assert!(!gate.take_shown(), "once");
    }

    #[test]
    fn a_frame_skipped_while_blocked_is_retried_and_reset_tries_at_once() {
        let t0 = crate::HostInstant::now();
        let mut gate = AcquireGate::default();
        gate.note(AcquireOutcome::Failed, t0);
        // A redraw arrives during the backoff: skipped, retried at its end.
        assert!(!gate.may_acquire(t0 + Duration::from_millis(10)));
        gate.note_skipped();
        assert_eq!(gate.deadline(), Some(t0 + FIRST_BACKOFF));
        // The surface came back (resume, resize): try at once.
        gate.reset();
        assert!(gate.may_acquire(t0));
        assert_eq!(gate.deadline(), None);
    }
}

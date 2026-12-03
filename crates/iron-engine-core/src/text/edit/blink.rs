//! Blinking caret: half-period timing, timeout and caret state.

use super::*;

// ----------------------------------------------------------------------------
// Caret piscante
// ----------------------------------------------------------------------------

/// Half period of the blinking caret.
pub const BLINK_HALF_PERIOD: Duration = Duration::from_millis(530);
/// After this long without typing or moving, the caret stops blinking (stays lit) and the
/// widget goes back to zero frames at rest.
pub const BLINK_TIMEOUT: Duration = Duration::from_secs(5);

/// Caret blinking driven by the conductor's timer.
///
/// The widget calls [`CaretBlink::restart`] on every edit or movement while focused,
/// [`CaretBlink::stop`] when it loses focus and [`CaretBlink::tick`] in its own `tick`.
/// Each half period schedules **one** `MainHandle::run_after` that only calls the
/// widget's `wake`; without a host (standalone widget tests), without a `wake`, or with
/// reduced motion nothing is scheduled and the caret stays lit.
#[derive(Default)]
pub struct CaretBlink {
    visible: bool,
    since: Duration,
    due: Option<Duration>,
    timer: Option<crate::core::conductor::TaskHandle>,
    reduced_motion: bool,
}

impl std::fmt::Debug for CaretBlink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaretBlink")
            .field("visible", &self.visible)
            .field("armed", &self.due.is_some())
            .finish()
    }
}

impl Clone for CaretBlink {
    /// The clone does not inherit the timer (the clone is not mounted yet).
    fn clone(&self) -> Self {
        Self {
            visible: true,
            since: self.since,
            due: None,
            timer: None,
            reduced_motion: self.reduced_motion,
        }
    }
}

impl PartialEq for CaretBlink {
    fn eq(&self, other: &Self) -> bool {
        self.visible() == other.visible()
    }
}

impl CaretBlink {
    /// Creates the blinking-cursor state, initially visible.
    pub fn new() -> Self {
        Self {
            visible: true,
            ..Default::default()
        }
    }

    /// The caret should be painted now.
    pub fn visible(&self) -> bool {
        self.visible || self.due.is_none()
    }

    /// A timer is pending (the widget is not idle).
    pub fn armed(&self) -> bool {
        self.due.is_some()
    }

    /// Reduced motion: the caret does not blink.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.stop();
        }
    }

    /// Lights the caret and restarts the count (edit, movement, focus).
    pub fn restart(&mut self, wake: Option<&Arc<dyn Fn() + Send + Sync>>) {
        let now = crate::core::conductor::Clock::current().now();
        self.visible = true;
        self.since = now;
        self.schedule(now, wake);
    }

    /// Unfocused: clears the timer; the caret stays lit for the next focus.
    pub fn stop(&mut self) {
        self.visible = true;
        self.due = None;
        self.timer = None;
    }

    fn schedule(&mut self, now: Duration, wake: Option<&Arc<dyn Fn() + Send + Sync>>) {
        self.due = None;
        self.timer = None;
        if self.reduced_motion || now.saturating_sub(self.since) >= BLINK_TIMEOUT {
            self.visible = true;
            return;
        }
        let (Some(handle), Some(wake)) = (crate::core::conductor::current_main_handle(), wake)
        else {
            return;
        };
        let wake = wake.clone();
        if let Ok(timer) = handle.run_after(BLINK_HALF_PERIOD, move |_| wake()) {
            self.due = Some(now + BLINK_HALF_PERIOD);
            self.timer = Some(timer);
        }
    }

    /// Called from the widget's `tick`: toggles the caret when the deadline has passed and
    /// schedules the next one. Returns `true` when the visibility changed.
    pub fn tick(&mut self, wake: Option<&Arc<dyn Fn() + Send + Sync>>) -> bool {
        let Some(due) = self.due else {
            return false;
        };
        let now = crate::core::conductor::Clock::current().now();
        if now < due {
            return false;
        }
        let was = self.visible;
        self.visible = !self.visible;
        self.schedule(now, wake);
        if self.due.is_none() {
            self.visible = true;
        }
        was != self.visible()
    }
}

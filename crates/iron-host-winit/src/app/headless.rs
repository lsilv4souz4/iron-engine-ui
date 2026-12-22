//! Windowless mode, for tests and automation on a machine where no one looks
//! at the screen: a build server, a remote session that was disconnected, a
//! locked screen, several instances side by side.
//!
//! The app runs as usual (layout, input, timers, the MCP), but its windows
//! are never shown, and every frame is drawn into a texture of the window's
//! size that is never presented. A capture (`capture_screenshot`,
//! `capture_compare`) reads that texture, so it sees what the window would
//! show, whatever the system does with windows on the screen.
//!
//! The system sends no paint to a hidden window, so the event loop serves
//! the host's own redraw requests, at most [`FRAME_INTERVAL`] apart.
//!
//! On by [`WinitApp::with_headless`], or by `IRON_HEADLESS=1` in the
//! environment (which wins, as `IRON_GRAPHICS_API` does); `iron test
//! --headless` sets it for the app it launches. One mode for the process:
//! every window of the app follows it.

use super::*;
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use winit::application::ApplicationHandler;

/// The environment variable that turns the mode on (`1`, `true`, `yes`,
/// `on`) or off (`0`, `false`, `no`, `off`) whatever the app chose.
pub const HEADLESS_VARIABLE: &str = "IRON_HEADLESS";

/// The longest a frame waits for the one before it: a display of 60 Hz,
/// which a hidden window does not have.
pub(crate) const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

const UNSET: u8 = 0;
const OFF: u8 = 1;
const ON: u8 = 2;

/// What the app chose with [`WinitApp::with_headless`].
static CHOSEN: AtomicU8 = AtomicU8::new(UNSET);

iron_thread_store::thread_store! {
    /// When the event loop last served the redraws of the windows.
    static LAST_FRAME: Cell<Option<crate::HostInstant>> = const { Cell::new(None) };
}

/// `Some` when `value` names a choice.
fn named(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// The choice of the environment, read once.
fn environment() -> Option<bool> {
    static READ: OnceLock<Option<bool>> = OnceLock::new();
    *READ.get_or_init(|| {
        std::env::var(HEADLESS_VARIABLE)
            .ok()
            .and_then(|value| named(&value))
    })
}

/// The mode: what the environment names, else what the app chose, else off.
fn choose(environment: Option<bool>, chosen: u8) -> bool {
    environment.unwrap_or(chosen == ON)
}

/// The app runs without showing its windows (see the module).
pub fn is_headless() -> bool {
    choose(environment(), CHOSEN.load(Ordering::Relaxed))
}

/// Whether `window` counts as shown: always, without windows on the screen.
pub(crate) fn shown(window: &Window) -> Option<bool> {
    if is_headless() {
        Some(true)
    } else {
        window.is_visible()
    }
}

/// When the next frame may be drawn, after one drawn at `last`.
fn next_frame(last: Option<crate::HostInstant>, now: crate::HostInstant) -> crate::HostInstant {
    last.map_or(now, |last| (last + FRAME_INTERVAL).max(now))
}

impl WinitApp {
    /// Runs the app without showing its windows: each frame is drawn into a
    /// texture that captures read, never presented (see
    /// [`is_headless`]). For tests and automation
    /// that must work where no one looks at the screen. `IRON_HEADLESS` in
    /// the environment wins over this choice. One mode for the process.
    pub fn with_headless(self, on: bool) -> Self {
        CHOSEN.store(if on { ON } else { OFF }, Ordering::Relaxed);
        self
    }

    /// Draws the frames the host asked for, as the system would have asked
    /// a window on the screen; nothing outside windowless mode, or before
    /// the interval since the last ones.
    pub(super) fn serve_headless_frames(&mut self, event_loop: &ActiveEventLoop) {
        if !is_headless() {
            return;
        }
        let pending = super::scene::pending_host_redraws();
        if pending.is_empty() {
            return;
        }
        let now = crate::HostInstant::now();
        if next_frame(LAST_FRAME.with(Cell::get), now) > now {
            return;
        }
        LAST_FRAME.with(|last| last.set(Some(now)));
        for id in pending {
            self.window_event(event_loop, id, WindowEvent::RedrawRequested);
        }
    }

    /// When the event loop must wake to draw the frames asked for since.
    pub(super) fn headless_deadline(&self, now: crate::HostInstant) -> Option<crate::HostInstant> {
        if !is_headless() || super::scene::pending_host_redraws().is_empty() {
            return None;
        }
        Some(next_frame(LAST_FRAME.with(Cell::get), now))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_wins_over_the_app() {
        assert!(!choose(None, UNSET));
        assert!(choose(None, ON));
        assert!(!choose(None, OFF));
        assert!(choose(Some(true), OFF));
        assert!(!choose(Some(false), ON));
    }

    #[test]
    fn the_variable_names_a_choice_or_nothing() {
        for on in ["1", "true", " YES ", "on"] {
            assert_eq!(named(on), Some(true), "{on}");
        }
        for off in ["0", "false", "No", "off"] {
            assert_eq!(named(off), Some(false), "{off}");
        }
        assert_eq!(named(""), None);
        assert_eq!(named("maybe"), None);
    }

    #[test]
    fn frames_are_drawn_at_most_one_interval_apart() {
        let now = crate::HostInstant::now();
        assert_eq!(next_frame(None, now), now);
        assert_eq!(next_frame(Some(now), now), now + FRAME_INTERVAL);
        let later = now + FRAME_INTERVAL * 3;
        assert_eq!(next_frame(Some(now), later), later);
    }
}

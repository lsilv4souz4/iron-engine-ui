//! The host lifecycle next to the native one.
//!
//! On iOS winit maps `willResignActive` to `Suspended` and `didBecomeActive`
//! to `Resumed`. The device trail of the ticket shows a `Suspended` on the
//! picker's return with no `Resumed` after it while the process stayed in
//! the foreground. Until a `Resumed`, the host keeps the state of a
//! suspended app: no surface, no hit boxes, no accessibility publication.
//!
//! Two things here:
//! * every lifecycle transition is logged with what the system says about
//!   the app and its scene (`NativeWindowQueries::app_activity`), so a
//!   device trail tells a missing notice from an app that never became
//!   active again;
//! * when the host is suspended and the system says the app and its scene
//!   are active, the host resumes itself (same path as `Resumed`: surface,
//!   hit boxes on the next frame, full accessibility tree and
//!   ScreenChanged). The check runs in `about_to_wait` only while suspended,
//!   on wakes that happen anyway (input, a posted message, a timer); it never
//!   adds a wake. Foreground-inactive (banner, alert, Control Center) and
//!   background do not count.
use iron_platform::AppActivity;

/// What the system says now about the app and the main window's scene.
/// `None` where the platform does not tell (everything but iOS).
pub(crate) fn native_activity() -> Option<AppActivity> {
    if !crate::platform::is_ios() {
        return None;
    }
    crate::platform::shared().window.app_activity(0).ok()
}

impl super::WinitApp {
    /// Logs a lifecycle transition with the native and host states.
    pub(super) fn log_lifecycle(&self, what: &str, activity: Option<AppActivity>) {
        let (application, scene) = match activity {
            Some(a) => (format!("{:?}", a.application), format!("{:?}", a.scene)),
            None => ("unknown".to_owned(), "unknown".to_owned()),
        };
        crate::log::log_info!(
            "[iron-engine-ui] lifecycle: {what} (app {application}, scene {scene}; host suspended={}, surface={}, phase={:?})",
            self.lifecycle.is_suspended(),
            self.surface.is_some(),
            self.lifecycle_phase,
        );
    }

    /// Resumes the host when it is suspended but `activity` says the app is
    /// on screen and receiving events: the `Resumed` that should have come.
    /// Returns `true` when it resumed.
    pub(crate) fn resync_lifecycle(&mut self, activity: Option<AppActivity>) -> bool {
        if !self.lifecycle.is_suspended() || !activity.is_some_and(|a| a.is_foreground_active()) {
            return false;
        }
        self.log_lifecycle(
            "resumed by the host (active without winit Resumed)",
            activity,
        );
        self.note_phase(iron_engine_runtime::guardian::AppPhase::Foreground);
        self.resume_native_windows();
        true
    }
}

//! Feedback (haptics and interface sounds): drains the requests components
//! post with [`request_feedback`](iron_engine_core::core::feedback::request_feedback)
//! and hands each to the platform's [`Feedback`](crate::platform::Feedback)
//! service, as the app's [`FeedbackSettings`] allow. Costs one thread-local
//! read per frame while nobody asks.

use super::*;
use iron_engine_core::core::feedback::{
    feedback_settings, set_feedback_settings, take_feedback_requests, FeedbackKind, FeedbackLog,
    FeedbackOutcome, FeedbackSettings,
};

/// The platform's name for an interface event. The two enums say the same
/// thing on each side of the platform boundary (`iron-engine-core` does not
/// know `iron-platform`); the match is exhaustive, so a kind added to one
/// side does not compile until it has a counterpart.
pub(crate) fn platform_feedback_kind(kind: FeedbackKind) -> crate::platform::FeedbackKind {
    use crate::platform::FeedbackKind as Native;
    match kind {
        FeedbackKind::Tap => Native::Tap,
        FeedbackKind::Selection => Native::Selection,
        FeedbackKind::Toggle => Native::Toggle,
        FeedbackKind::LongPress => Native::LongPress,
        FeedbackKind::Success => Native::Success,
        FeedbackKind::Warning => Native::Warning,
        FeedbackKind::Error => Native::Error,
        FeedbackKind::DragStart => Native::DragStart,
        FeedbackKind::Drop => Native::Drop,
        FeedbackKind::Limit => Native::Limit,
    }
}

/// One channel of a request: skipped when the app turned it off or the
/// platform has none, else what the platform answered.
fn channel_outcome(
    on: bool,
    supported: bool,
    channel: &str,
    kind: FeedbackKind,
    play: impl FnOnce() -> crate::platform::PlatformResult<()>,
) -> FeedbackOutcome {
    if !on {
        return FeedbackOutcome::Disabled;
    }
    if !supported {
        return FeedbackOutcome::Unsupported;
    }
    match play() {
        Ok(()) => FeedbackOutcome::Performed,
        Err(error) if error.is_unsupported() => FeedbackOutcome::Unsupported,
        Err(error) => {
            log_warn!(
                "[iron-engine-ui] {channel} feedback `{}` failed: {error}",
                kind.name()
            );
            FeedbackOutcome::Failed
        }
    }
}

impl WinitApp {
    /// The app's feedback switch from the start: everything, or haptics and
    /// interface sounds separately (the default is haptics on, sounds off).
    /// The settings belong to the UI thread, where the app is built; change
    /// them later with [`set_feedback_settings`](Self::set_feedback_settings)
    /// or, from a widget, with
    /// [`iron_engine_core::core::feedback::set_feedback_settings`].
    pub fn with_feedback(self, settings: FeedbackSettings) -> Self {
        set_feedback_settings(settings);
        self
    }

    /// Replaces the app's feedback settings at run time (a preferences
    /// screen). Takes effect on the next request. Returns whether anything
    /// changed.
    pub fn set_feedback_settings(&mut self, settings: FeedbackSettings) -> bool {
        set_feedback_settings(settings)
    }

    /// The app's feedback settings.
    pub fn feedback_settings(&self) -> FeedbackSettings {
        feedback_settings()
    }

    /// The last feedback requests the host handled and what became of each
    /// (performed, turned off by the app, unsupported by the platform or
    /// failed), oldest first.
    pub fn feedback_log(&self) -> &FeedbackLog {
        &self.feedback_log
    }

    /// Forgets the handled requests kept in [`feedback_log`](Self::feedback_log).
    pub fn clear_feedback_log(&mut self) {
        self.feedback_log.clear();
    }

    /// Keyboard focus of the main window's text widget as last handed to the
    /// platform: the field, its caret and its text input traits. `None`
    /// while no text widget has focus (or before the first frame).
    pub fn text_input_state(&self) -> Option<crate::web_bridge::ImeState> {
        self.ime_area.flatten()
    }

    /// Handles the feedback requests posted since the last frame now, instead
    /// of on the next frame (automation reads the log right after acting).
    pub fn handle_feedback_requests(&mut self) {
        self.drain_feedback();
    }

    /// Hands the feedback requests posted since the last drain to the
    /// platform of this system.
    pub(super) fn drain_feedback(&mut self) {
        if iron_engine_core::core::feedback::pending_feedback_requests() == 0 {
            return;
        }
        let platform = crate::platform::shared().feedback.clone();
        self.drain_feedback_with(platform.as_ref());
    }

    /// Hands the pending feedback requests to `platform`. A kind asked
    /// several times since the last drain is rendered once: a burst of
    /// identical ticks in one frame is one event to the user.
    pub(crate) fn drain_feedback_with(&mut self, platform: &dyn crate::platform::Feedback) {
        let requests = take_feedback_requests();
        if requests.is_empty() {
            return;
        }
        let settings = feedback_settings();
        for (index, kind) in requests.iter().copied().enumerate() {
            if requests
                .get(..index)
                .is_some_and(|seen| seen.contains(&kind))
            {
                continue;
            }
            let native = platform_feedback_kind(kind);
            let haptic = channel_outcome(
                settings.haptics_on(),
                platform.supports_haptics(),
                "haptic",
                kind,
                || platform.haptic(native),
            );
            let sound = channel_outcome(
                settings.sounds_on(),
                platform.supports_sounds(),
                "sound",
                kind,
                || platform.sound(native),
            );
            self.feedback_log.push(kind, haptic, sound);
            if let Some(telemetry) = &self.telemetry {
                telemetry.feedback(kind);
            }
        }
    }
}

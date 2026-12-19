//! # Feedback: haptics and interface sounds
//!
//! A component only says *what happened* ([`FeedbackKind`]); the host decides
//! how the platform renders it (a haptic tick on a phone, the alert sound on
//! a desktop, nothing where there is no actuator). Neither side depends on a
//! platform API:
//!
//! * [`request_feedback`] posts a kind to a per-thread queue (the UI
//!   thread's), in the same spirit as
//!   [`announce`](crate::core::accessibility::announce) and
//!   [`request_window`](crate::core::window_control::request_window). The
//!   native host drains it every frame with [`take_feedback_requests`] and
//!   calls the platform's feedback service. With no host (headless tests)
//!   the requests stay queued and the test reads them with
//!   [`take_feedback_requests`].
//! * [`feedback_settings`] / [`set_feedback_settings`] are the app's switch:
//!   everything, or haptics and sounds separately, at any time on the UI
//!   thread. The host reads them when it drains; the platform still obeys the
//!   user's system settings.
//! * [`FeedbackLog`] is what the host keeps of the last requests and what
//!   became of each, for telemetry and automation.
//!
//! Everything here is per thread and costs nothing while nobody asks: the
//! queue allocates on the first request only.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

/// What happened in the interface, in the interface's own terms. A component
/// picks the kind that describes the event; it never asks for a vibration
/// length or a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackKind {
    /// A control was activated (button, link, list item).
    Tap,
    /// The selection moved to another value (picker wheel, slider step,
    /// segmented button, tab).
    Selection,
    /// A two-state control changed (switch, checkbox, toggle button).
    Toggle,
    /// A long press was recognized.
    LongPress,
    /// A task finished well.
    Success,
    /// Something needs attention.
    Warning,
    /// A task failed or an input was refused.
    Error,
    /// A drag picked something up.
    DragStart,
    /// A drag let go over a target that took it.
    Drop,
    /// A value or a scroll reached its limit.
    Limit,
}

impl FeedbackKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::Tap,
        Self::Selection,
        Self::Toggle,
        Self::LongPress,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::DragStart,
        Self::Drop,
        Self::Limit,
    ];

    /// Stable lowercase name, used by telemetry and automation.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tap => "tap",
            Self::Selection => "selection",
            Self::Toggle => "toggle",
            Self::LongPress => "long_press",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::DragStart => "drag_start",
            Self::Drop => "drop",
            Self::Limit => "limit",
        }
    }
}

/// Requests kept between two frames; the oldest are dropped.
pub const FEEDBACK_CAPACITY: usize = 8;

iron_thread_store::thread_store! {
    static REQUESTS: RefCell<VecDeque<FeedbackKind>> = const { RefCell::new(VecDeque::new()) };
    static SETTINGS: Cell<FeedbackSettings> = const { Cell::new(FeedbackSettings::new()) };
}

/// Tells the host that `kind` happened, on this thread's UI. The host renders
/// it on its next frame, when the app's [`FeedbackSettings`] and the platform
/// allow; with no host it stays queued for tests to read. Never blocks and
/// never fails: a platform with no actuator simply renders nothing.
pub fn request_feedback(kind: FeedbackKind) {
    REQUESTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        while queue.len() >= FEEDBACK_CAPACITY {
            queue.pop_front();
        }
        queue.push_back(kind);
    });
}

/// Requests pending on this thread.
pub fn pending_feedback_requests() -> usize {
    REQUESTS.with(|queue| queue.borrow().len())
}

/// Takes out the pending requests, oldest first. With none it does not allocate.
pub fn take_feedback_requests() -> Vec<FeedbackKind> {
    REQUESTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        if queue.is_empty() {
            Vec::new()
        } else {
            queue.drain(..).collect()
        }
    })
}

/// The app's switch for feedback. The platform's own settings (touch
/// feedback, touch sounds, alert volume) still apply on top: these can only
/// turn feedback off, never force it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FeedbackSettings {
    /// Master switch: `false` renders nothing, whatever the other two say.
    pub enabled: bool,
    /// Haptics (vibration, taptic ticks).
    pub haptics: bool,
    /// Interface sounds of the system.
    pub sounds: bool,
}

impl FeedbackSettings {
    /// The default: haptics on, interface sounds off (a sound is opt-in).
    pub const fn new() -> Self {
        Self {
            enabled: true,
            haptics: true,
            sounds: false,
        }
    }

    /// Nothing is rendered.
    pub const fn off() -> Self {
        Self {
            enabled: false,
            haptics: false,
            sounds: false,
        }
    }

    /// Haptics and interface sounds.
    pub const fn all() -> Self {
        Self {
            enabled: true,
            haptics: true,
            sounds: true,
        }
    }

    /// Sets the master switch.
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Turns haptics on or off.
    pub const fn with_haptics(mut self, haptics: bool) -> Self {
        self.haptics = haptics;
        self
    }

    /// Turns interface sounds on or off.
    pub const fn with_sounds(mut self, sounds: bool) -> Self {
        self.sounds = sounds;
        self
    }

    /// Whether haptics are rendered: the master switch and the channel.
    pub const fn haptics_on(&self) -> bool {
        self.enabled && self.haptics
    }

    /// Whether sounds are rendered: the master switch and the channel.
    pub const fn sounds_on(&self) -> bool {
        self.enabled && self.sounds
    }
}

impl Default for FeedbackSettings {
    fn default() -> Self {
        Self::new()
    }
}

/// The feedback settings of this thread's UI.
pub fn feedback_settings() -> FeedbackSettings {
    SETTINGS.with(Cell::get)
}

/// Replaces the feedback settings of this thread's UI (an app preference
/// screen calls this). Takes effect on the host's next drain. Returns whether
/// anything changed.
pub fn set_feedback_settings(settings: FeedbackSettings) -> bool {
    SETTINGS.with(|cell| cell.replace(settings) != settings)
}

/// What became of one channel (haptic or sound) of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackOutcome {
    /// Handed to the platform, which accepted it. The device may still stay
    /// still (no actuator, or the user turned it off in the system).
    Performed,
    /// The app's [`FeedbackSettings`] turned the channel off.
    Disabled,
    /// The platform has nothing for this channel or this kind.
    Unsupported,
    /// The platform tried and failed.
    Failed,
}

impl FeedbackOutcome {
    /// Stable lowercase name, used by telemetry and automation.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Performed => "performed",
            Self::Disabled => "disabled",
            Self::Unsupported => "unsupported",
            Self::Failed => "failed",
        }
    }
}

/// One request as the host handled it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FeedbackRecord {
    /// Position of the request in the run, from 1; never reused.
    pub seq: u64,
    /// What happened in the interface.
    pub kind: FeedbackKind,
    /// What became of the haptic.
    pub haptic: FeedbackOutcome,
    /// What became of the sound.
    pub sound: FeedbackOutcome,
}

/// Records kept by a [`FeedbackLog`]; the oldest are dropped.
pub const FEEDBACK_LOG_CAPACITY: usize = 32;

/// The last requests the host handled, oldest first. Bounded
/// ([`FEEDBACK_LOG_CAPACITY`]) and empty until the first request, so a host
/// keeps one for the whole run.
#[derive(Debug, Clone, Default)]
pub struct FeedbackLog {
    records: VecDeque<FeedbackRecord>,
    total: u64,
}

impl FeedbackLog {
    /// An empty log.
    pub const fn new() -> Self {
        Self {
            records: VecDeque::new(),
            total: 0,
        }
    }

    /// Adds a handled request and returns its record.
    pub fn push(
        &mut self,
        kind: FeedbackKind,
        haptic: FeedbackOutcome,
        sound: FeedbackOutcome,
    ) -> FeedbackRecord {
        self.total += 1;
        let record = FeedbackRecord {
            seq: self.total,
            kind,
            haptic,
            sound,
        };
        while self.records.len() >= FEEDBACK_LOG_CAPACITY {
            self.records.pop_front();
        }
        self.records.push_back(record);
        record
    }

    /// Requests handled in the run, including the ones no longer kept.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// The records kept, oldest first.
    pub fn records(&self) -> impl ExactSizeIterator<Item = &FeedbackRecord> {
        self.records.iter()
    }

    /// The records after `seq` (pass the last one seen; 0 for all kept).
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &FeedbackRecord> {
        self.records.iter().filter(move |record| record.seq > seq)
    }

    /// The newest record.
    pub fn last(&self) -> Option<&FeedbackRecord> {
        self.records.back()
    }

    /// Forgets the records kept; the numbering goes on.
    pub fn clear(&mut self) {
        self.records.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_wait_in_order_for_whoever_drains() {
        assert!(take_feedback_requests().is_empty());
        request_feedback(FeedbackKind::Tap);
        request_feedback(FeedbackKind::Success);
        assert_eq!(pending_feedback_requests(), 2);
        assert_eq!(
            take_feedback_requests(),
            vec![FeedbackKind::Tap, FeedbackKind::Success]
        );
        assert_eq!(pending_feedback_requests(), 0);
        assert!(take_feedback_requests().is_empty(), "drained once");
    }

    #[test]
    fn the_queue_is_bounded_and_drops_the_oldest() {
        let _ = take_feedback_requests();
        for _ in 0..FEEDBACK_CAPACITY {
            request_feedback(FeedbackKind::Tap);
        }
        request_feedback(FeedbackKind::Error);
        request_feedback(FeedbackKind::Drop);
        let taken = take_feedback_requests();
        assert_eq!(taken.len(), FEEDBACK_CAPACITY);
        assert_eq!(taken.first(), Some(&FeedbackKind::Tap));
        assert_eq!(
            taken.get(FEEDBACK_CAPACITY - 2..),
            Some(&[FeedbackKind::Error, FeedbackKind::Drop][..])
        );
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs threads; wasm32 tests have none"
    )]
    fn nothing_is_allocated_until_the_first_request() {
        // A fresh thread: its queue was never touched.
        let capacity = std::thread::spawn(|| {
            let empty = take_feedback_requests().capacity();
            let queue = REQUESTS.with(|queue| queue.borrow().capacity());
            (empty, queue)
        })
        .join();
        assert_eq!(capacity.ok(), Some((0, 0)));
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs threads; wasm32 tests have none"
    )]
    fn each_thread_has_its_own_queue_and_settings() {
        let _ = take_feedback_requests();
        request_feedback(FeedbackKind::Toggle);
        set_feedback_settings(FeedbackSettings::off());
        let other = std::thread::spawn(|| (pending_feedback_requests(), feedback_settings()))
            .join()
            .ok();
        assert_eq!(other, Some((0, FeedbackSettings::new())));
        assert_eq!(take_feedback_requests(), vec![FeedbackKind::Toggle]);
        set_feedback_settings(FeedbackSettings::new());
    }

    #[test]
    fn settings_default_to_haptics_only_and_report_changes() {
        let defaults = FeedbackSettings::default();
        assert!(defaults.haptics_on() && !defaults.sounds_on());
        assert!(FeedbackSettings::all().sounds_on());
        let muted = FeedbackSettings::all().with_enabled(false);
        assert!(!muted.haptics_on() && !muted.sounds_on(), "master switch");
        assert!(!FeedbackSettings::new().with_haptics(false).haptics_on());
        assert!(FeedbackSettings::new().with_sounds(true).sounds_on());

        set_feedback_settings(FeedbackSettings::new());
        assert!(
            !set_feedback_settings(FeedbackSettings::new()),
            "same value"
        );
        assert!(set_feedback_settings(FeedbackSettings::off()));
        assert_eq!(feedback_settings(), FeedbackSettings::off());
        assert!(set_feedback_settings(FeedbackSettings::new()));
    }

    #[test]
    fn kind_and_outcome_names_are_unique() {
        let kinds: std::collections::HashSet<_> =
            FeedbackKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(kinds.len(), FeedbackKind::ALL.len());
        let outcomes = [
            FeedbackOutcome::Performed,
            FeedbackOutcome::Disabled,
            FeedbackOutcome::Unsupported,
            FeedbackOutcome::Failed,
        ];
        let names: std::collections::HashSet<_> = outcomes.iter().map(|o| o.name()).collect();
        assert_eq!(names.len(), outcomes.len());
    }

    #[test]
    fn the_log_numbers_every_request_and_keeps_the_newest() {
        let mut log = FeedbackLog::new();
        assert_eq!(log.records.capacity(), 0, "empty until the first request");
        assert!(log.last().is_none());
        let first = log.push(
            FeedbackKind::Tap,
            FeedbackOutcome::Performed,
            FeedbackOutcome::Disabled,
        );
        assert_eq!(first.seq, 1);
        for _ in 0..FEEDBACK_LOG_CAPACITY {
            log.push(
                FeedbackKind::Selection,
                FeedbackOutcome::Unsupported,
                FeedbackOutcome::Unsupported,
            );
        }
        assert_eq!(log.total(), FEEDBACK_LOG_CAPACITY as u64 + 1);
        assert_eq!(log.records().len(), FEEDBACK_LOG_CAPACITY);
        assert_eq!(
            log.records().next().map(|r| r.seq),
            Some(2),
            "oldest dropped"
        );
        assert_eq!(log.since(log.total() - 2).count(), 2);
        assert_eq!(log.last().map(|r| r.kind), Some(FeedbackKind::Selection));
        log.clear();
        assert_eq!(log.records().len(), 0);
        let next = log.push(
            FeedbackKind::Error,
            FeedbackOutcome::Failed,
            FeedbackOutcome::Performed,
        );
        assert_eq!(
            next.seq,
            FEEDBACK_LOG_CAPACITY as u64 + 2,
            "numbering goes on"
        );
    }
}

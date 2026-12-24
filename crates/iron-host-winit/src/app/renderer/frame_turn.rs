//! Whose turn it is: a window draws when the display takes its next frame.
//!
//! On Windows each swapchain has a signal for that. Waiting for it inside the
//! frame held the event loop for up to a refresh per window: a window asked
//! to hide in the middle of an animation took that long to leave, and with
//! several windows one could take every turn. A window whose signal has not
//! come is put aside instead, the event loop waits for the signal together
//! with the messages, and the frame is drawn when it comes.
use crate::app::acquire_gate::{log_slow_acquire, AcquireGate, AcquireOutcome};
use std::time::Duration;

/// How long a window waits for its signal before the wait counts as a failed
/// acquisition (display off, session disconnected).
pub(super) const FRAME_WAIT: Duration = Duration::from_secs(1);

/// Frames further apart than this do not tell the pace of the display.
const SLOWEST_PACE: Duration = Duration::from_millis(100);

/// The turn of one window.
#[derive(Debug, Default)]
pub(crate) struct FrameTurn {
    /// The signal came and no frame used it yet.
    taken: bool,
    /// A frame was put aside at this instant.
    since: Option<crate::HostInstant>,
    /// The turn of a frame put aside came: it must be asked for again.
    owed: bool,
    /// When the last turn came, unless no frame used it.
    came: Option<crate::HostInstant>,
    /// Time between the turns of a window that animates.
    pace: Duration,
    /// No frame before this: the last one was not drawn, so the display will
    /// not say when the next one is due.
    rest: Option<crate::HostInstant>,
}

/// What a look at a window put aside found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnState {
    /// Nothing was put aside.
    Idle,
    /// The event loop waits for `signal`, until `until` at most.
    Waiting {
        signal: isize,
        until: crate::HostInstant,
    },
    /// The event loop waits until then: the frame before was not drawn.
    Resting(crate::HostInstant),
    /// The frame put aside can be drawn now.
    Came,
    /// The signal did not come in [`FRAME_WAIT`].
    Late,
}

impl FrameTurn {
    /// The frame may be drawn now; otherwise it is put aside.
    pub(super) fn ask(&mut self, signal: Option<isize>, now: crate::HostInstant) -> bool {
        if self.rests(now) {
            self.since.get_or_insert(now);
            return false;
        }
        if !self.taken && signal.is_some_and(came) {
            self.take(now);
        }
        let turn = self.taken || signal.is_none();
        if turn {
            self.forget();
        } else {
            self.since.get_or_insert(now);
        }
        turn
    }

    /// The turn came: the event loop took the signal.
    pub(super) fn note_came(&mut self, now: crate::HostInstant) {
        self.take(now);
        self.owed |= self.since.take().is_some();
    }

    fn take(&mut self, now: crate::HostInstant) {
        if self.taken {
            return;
        }
        self.taken = true;
        let before = self.came.replace(now);
        // Only a frame that waited shows how often the display takes one.
        if let (Some(before), Some(_)) = (before, self.since) {
            let between = now.saturating_duration_since(before);
            if between < SLOWEST_PACE {
                self.pace = match self.pace.is_zero() {
                    true => between,
                    false => (self.pace * 3 + between) / 4,
                };
            }
        }
    }

    /// The window already shows its frame. The turn stays for the next one,
    /// which comes when the display would have taken it: an animation out of
    /// view must not make the loop run faster than one in view.
    pub(super) fn keep(&mut self, now: crate::HostInstant) {
        self.came = None;
        self.rest = Some(now + self.pace - self.pace / 16);
    }

    fn rests(&mut self, now: crate::HostInstant) -> bool {
        self.rest = self.rest.filter(|until| now < *until);
        self.rest.is_some()
    }

    pub(super) fn look(&mut self, signal: Option<isize>, now: crate::HostInstant) -> TurnState {
        if let Some(since) = self.since {
            if let (true, Some(until)) = (self.rests(now), self.rest) {
                return TurnState::Resting(until);
            }
            let until = since + FRAME_WAIT;
            match signal {
                Some(signal) if !self.taken && !came(signal) => {
                    if now < until {
                        return TurnState::Waiting { signal, until };
                    }
                    self.since = None;
                    return TurnState::Late;
                }
                _ => self.note_came(now),
            }
        }
        if std::mem::take(&mut self.owed) {
            TurnState::Came
        } else {
            TurnState::Idle
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.since.is_some()
    }

    pub(super) fn is_taken(&self) -> bool {
        self.taken
    }

    /// A frame uses the turn; `false` when it did not come yet.
    pub(super) fn spend(&mut self) -> bool {
        self.forget();
        std::mem::take(&mut self.taken)
    }

    /// The frame put aside is no longer wanted; a turn that came stays.
    pub(super) fn forget(&mut self) {
        self.since = None;
        self.owed = false;
    }
}

/// Waits for `signal` inside the frame, records it in `gate` and logs it when
/// it was slow. For the frames the event loop does not serve.
pub(super) fn wait_turn(signal: isize, gate: &mut AcquireGate, site: &str) -> (bool, Duration) {
    let (ready, wait) =
        crate::app::telemetry::timed(|| iron_gpu_d3d11::wait_signal(signal, FRAME_WAIT));
    let (status, outcome) = match ready {
        true => ("success", AcquireOutcome::Acquired),
        false => ("timeout", AcquireOutcome::Failed),
    };
    log_slow_acquire(site, wait, status);
    gate.note(outcome, crate::HostInstant::now());
    (ready, wait)
}

fn came(signal: isize) -> bool {
    iron_gpu_d3d11::wait_signal(signal, Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only where windows signal their turn is there one to wait for.
    const SIGNALS: bool = iron_gpu_d3d11::AVAILABLE;

    #[test]
    fn a_window_without_a_signal_always_has_the_turn() {
        let now = crate::HostInstant::now();
        let mut turn = FrameTurn::default();
        assert!(turn.ask(None, now) && !turn.is_waiting());
        assert!(!turn.spend(), "nothing to keep for a later swapchain");
        assert_eq!(turn.look(None, now), TurnState::Idle);
    }

    /// The handle 0 is never signaled.
    #[test]
    fn a_frame_put_aside_comes_back_once() {
        if !SIGNALS {
            eprintln!(
                "SKIPPED (no frame signals): windows do not signal their turn on this system"
            );
            return;
        }
        let now = crate::HostInstant::now();
        let until = now + FRAME_WAIT;
        let mut turn = FrameTurn::default();
        assert!(!turn.ask(Some(0), now) && turn.is_waiting());
        let waiting = TurnState::Waiting { signal: 0, until };
        assert_eq!(turn.look(Some(0), now), waiting);
        turn.note_came(now);
        assert!(!turn.is_waiting() && turn.is_taken());
        assert_eq!(turn.look(Some(0), now), TurnState::Came);
        assert_eq!(turn.look(Some(0), now), TurnState::Idle);
        assert!(turn.ask(Some(0), now), "the turn that came is still there");
        assert!(turn.spend() && !turn.ask(Some(0), now));
    }

    /// A frame that is not drawn lets the next one wait for as long as the
    /// display took for the others, with the turn still there.
    #[test]
    fn after_a_frame_not_drawn_the_pace_stays() {
        if !SIGNALS {
            eprintln!(
                "SKIPPED (no frame signals): windows do not signal their turn on this system"
            );
            return;
        }
        let mut now = crate::HostInstant::now();
        let refresh = Duration::from_millis(16);
        let mut turn = FrameTurn::default();
        for _ in 0..5 {
            turn.ask(Some(0), now);
            now += refresh;
            turn.note_came(now);
            assert!(turn.ask(Some(0), now) && turn.spend());
        }
        turn.ask(Some(0), now);
        now += refresh;
        turn.note_came(now);
        assert!(turn.ask(Some(0), now));
        turn.keep(now);
        assert!(!turn.ask(Some(0), now + refresh / 2) && turn.is_waiting());
        let until = now + refresh * 15 / 16;
        let look = turn.look(Some(0), now + refresh / 2);
        assert_eq!(look, TurnState::Resting(until));
        assert_eq!(turn.look(Some(0), until), TurnState::Came);
        assert!(turn.ask(Some(0), until) && turn.spend());
    }

    /// A redraw between the signal and the look draws the frame itself.
    #[test]
    fn a_frame_drawn_meanwhile_is_not_asked_for_again() {
        if !SIGNALS {
            eprintln!(
                "SKIPPED (no frame signals): windows do not signal their turn on this system"
            );
            return;
        }
        let now = crate::HostInstant::now();
        let mut turn = FrameTurn::default();
        turn.ask(Some(0), now);
        turn.note_came(now);
        assert!(turn.ask(Some(0), now) && turn.spend());
        assert_eq!(turn.look(Some(0), now), TurnState::Idle);
    }

    #[test]
    fn a_signal_that_never_comes_is_reported_once() {
        if !SIGNALS {
            eprintln!(
                "SKIPPED (no frame signals): windows do not signal their turn on this system"
            );
            return;
        }
        let now = crate::HostInstant::now();
        let mut turn = FrameTurn::default();
        turn.ask(Some(0), now);
        assert_eq!(turn.look(Some(0), now + FRAME_WAIT), TurnState::Late);
        assert_eq!(turn.look(Some(0), now + FRAME_WAIT), TurnState::Idle);
    }
}

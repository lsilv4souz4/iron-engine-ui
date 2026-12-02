//! One-finger vertical pan that scrolls (touch screens have no mouse wheel).
//!
//! `TouchGestureRouter` turns a single contact into pointer events, which is right for taps and
//! drags (sliders, the timeline playhead) but leaves scroll containers unreachable on a phone.
//! A contact that moves mostly vertically past a small slop is offered to the widget under it as
//! wheel events; if no widget scrolls, the gesture stays a pointer drag and nothing changes.

/// Distance (logical px) the finger must travel before it counts as a pan, not a tap.
pub(super) const SLOP: f32 = 10.0;
/// How much more vertical than horizontal the movement must be (keeps horizontal drags,
/// like moving a slider or the playhead, as pointer drags).
const VERTICAL_BIAS: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// Finger down, not yet moved far enough to decide.
    Pending,
    /// A widget accepted the wheel: the gesture scrolls.
    Scrolling,
    /// Nothing scrolls under the finger: the gesture stays a pointer drag.
    Declined,
}

/// What the host should do with a touch-move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step {
    /// Let the pointer router handle it.
    Pass,
    /// Offer a wheel of this vertical delta to the widget under the finger; call
    /// [`TouchPan::accept`] or [`TouchPan::decline`] with the answer.
    Probe(f32),
    /// Dispatch a wheel of this vertical delta (the gesture is scrolling).
    Scroll(f32),
}

/// A finger that rested this long before lifting does not fling.
const FLING_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);
/// Weight of the newest sample in the smoothed release speed.
const VELOCITY_WEIGHT: f32 = 0.6;

#[derive(Debug, Clone, Copy)]
pub(super) struct TouchPan {
    id: u64,
    start: [f32; 2],
    last: [f32; 2],
    state: State,
    /// Smoothed vertical finger speed (dp/s) and the time of the
    /// last sample, for the fling on release.
    velocity: f32,
    sampled: Option<crate::HostInstant>,
}

impl TouchPan {
    pub(super) fn begin(id: u64, pos: [f32; 2]) -> Self {
        Self {
            id,
            start: pos,
            last: pos,
            state: State::Pending,
            velocity: 0.0,
            sampled: None,
        }
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn is_scrolling(&self) -> bool {
        self.state == State::Scrolling
    }

    pub(super) fn moved(&mut self, pos: [f32; 2]) -> Step {
        match self.state {
            State::Pending => {
                let (dx, dy) = (pos[0] - self.start[0], pos[1] - self.start[1]);
                if dy.abs() > SLOP && dy.abs() > dx.abs() * VERTICAL_BIAS {
                    Step::Probe(dy)
                } else {
                    Step::Pass
                }
            }
            State::Scrolling => {
                let dy = pos[1] - self.last[1];
                self.last = pos;
                Step::Scroll(dy)
            }
            State::Declined => Step::Pass,
        }
    }

    pub(super) fn accept(&mut self, pos: [f32; 2]) {
        self.state = State::Scrolling;
        self.last = pos;
    }

    pub(super) fn decline(&mut self) {
        self.state = State::Declined;
    }

    /// Records a scrolled move of `dy` at `now` for the release speed.
    pub(super) fn track(&mut self, dy: f32, now: crate::HostInstant) {
        if let Some(last) = self.sampled {
            let dt = now.saturating_duration_since(last).as_secs_f32();
            if dt > 0.0 {
                let speed = dy / dt;
                self.velocity = if dt > 0.1 {
                    speed
                } else {
                    VELOCITY_WEIGHT * speed + (1.0 - VELOCITY_WEIGHT) * self.velocity
                };
            }
        }
        self.sampled = Some(now);
    }

    /// The finger's vertical speed (dp/s) when it lifts at `now`;
    /// 0 when it had come to rest first.
    pub(super) fn release_velocity(&self, now: crate::HostInstant) -> f32 {
        match self.sampled {
            Some(last) if now.saturating_duration_since(last) <= FLING_PAUSE => self.velocity,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_movement_is_still_a_tap() {
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        assert_eq!(pan.moved([103.0, 106.0]), Step::Pass);
    }

    #[test]
    fn a_vertical_drag_past_the_slop_is_offered_to_the_widget_under_it() {
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        assert_eq!(pan.moved([102.0, 130.0]), Step::Probe(30.0));
    }

    #[test]
    fn a_horizontal_drag_stays_a_pointer_drag() {
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        assert_eq!(pan.moved([160.0, 118.0]), Step::Pass);
    }

    #[test]
    fn after_the_widget_accepts_each_move_scrolls_by_its_own_delta() {
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        assert_eq!(pan.moved([100.0, 130.0]), Step::Probe(30.0));
        pan.accept([100.0, 130.0]);
        assert!(pan.is_scrolling());
        assert_eq!(pan.moved([100.0, 150.0]), Step::Scroll(20.0));
        assert_eq!(pan.moved([100.0, 140.0]), Step::Scroll(-10.0));
    }

    #[test]
    fn the_release_speed_follows_the_last_moves_and_a_pause_cancels_it() {
        use std::time::Duration;
        let t0 = crate::HostInstant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        pan.accept([100.0, 130.0]);
        pan.track(30.0, ms(0));
        for i in 1..=5 {
            // 16 dp every 16 ms: 1000 dp/s.
            pan.track(16.0, ms(16 * i));
        }
        let v = pan.release_velocity(ms(80));
        assert!((v - 1000.0).abs() < 50.0, "{v}");
        assert_eq!(pan.release_velocity(ms(300)), 0.0, "rested before lifting");
    }

    #[test]
    fn when_nothing_scrolls_the_drag_is_left_to_the_pointer_router() {
        let mut pan = TouchPan::begin(1, [100.0, 100.0]);
        assert_eq!(pan.moved([100.0, 130.0]), Step::Probe(30.0));
        pan.decline();
        assert!(!pan.is_scrolling());
        assert_eq!(pan.moved([100.0, 200.0]), Step::Pass);
    }
}

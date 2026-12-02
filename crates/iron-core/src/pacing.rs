//! Deadline policy without polling. Refresh is a capability hint, not an FPS promise.
use crate::time::{Duration, Instant};

/// Native milli-Hz to a bounded timer interval; unknown displays use 60 Hz.
pub fn refresh_interval(millihertz: Option<u32>) -> Duration {
    let hz = millihertz
        .filter(|v| (10_000..=1_000_000).contains(v))
        .unwrap_or(60_000);
    Duration::from_secs_f64(1000.0 / hz as f64)
}

/// Delay until the next animation step; an idle host needs no timer at all.
/// Hosts that own a native clock (winit's `WaitUntil`) add it to their own `now`.
pub fn next_animation_delay(animating: bool, interval: Duration) -> Option<Duration> {
    animating.then(|| interval.clamp(Duration::from_millis(1), Duration::from_millis(100)))
}

/// Schedule one future animation step; an idle host needs no timer at all.
pub fn next_animation_deadline(
    now: Instant,
    animating: bool,
    interval: Duration,
) -> Option<Instant> {
    next_animation_delay(animating, interval).map(|delay| now + delay)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_has_no_wakeup_and_refresh_matches_capability() {
        let now = Instant::now();
        assert_eq!(
            next_animation_deadline(now, false, refresh_interval(None)),
            None
        );
        for hz in [60_000, 120_000, 144_000, 240_000] {
            let dt = refresh_interval(Some(hz));
            assert!((dt.as_secs_f64() - 1000.0 / hz as f64).abs() < 1e-8);
            assert!(next_animation_deadline(now, true, dt).is_some_and(|next| next > now));
        }
        assert_eq!(refresh_interval(Some(0)), refresh_interval(None));
    }
}

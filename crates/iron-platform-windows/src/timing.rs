//! Two clocks of the system an app cannot keep by itself: when an input
//! message was generated, and when the compositor last refreshed the screen.

use iron_platform::RefreshTiming;
use std::time::Duration;
use windows_sys::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::WindowsAndMessaging::GetMessageTime;

/// A message older than this is not the one being handled: the thread is
/// outside a message, or the tick count wrapped.
const STALE: Duration = Duration::from_secs(60);

/// How long ago the system generated the message the calling thread is
/// handling. The system stamps messages with its tick count, so the answer
/// moves in steps of the system timer (1 to 16 ms).
pub fn input_event_age() -> Option<Duration> {
    // SAFETY: both read a counter of the calling thread or of the system.
    let (generated, now) = unsafe { (GetMessageTime(), GetTickCount()) };
    let age = Duration::from_millis(u64::from(now.wrapping_sub(generated.cast_unsigned())));
    (age < STALE).then_some(age)
}

/// The compositor's refresh clock: time since its last refresh and the
/// period between two.
pub fn refresh_timing() -> Option<RefreshTiming> {
    let mut info = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        // SAFETY: plain numbers; all zeroes is a valid value.
        ..unsafe { std::mem::zeroed() }
    };
    let (mut now, mut per_second) = (0_i64, 0_i64);
    // SAFETY: `info` has its size set and the two counters are local.
    let known = unsafe {
        DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) >= 0
            && QueryPerformanceCounter(&mut now) != 0
            && QueryPerformanceFrequency(&mut per_second) != 0
    };
    // The structure is packed: copy the fields out before using them.
    let (refreshed, period) = (info.qpcVBlank, info.qpcRefreshPeriod);
    let (now, per_second) = (u64::try_from(now).ok()?, u64::try_from(per_second).ok()?);
    if !known || per_second == 0 || period == 0 {
        return None;
    }
    // The compositor gives the refresh it is working for, which is often the
    // next one: either way the refreshes are a whole number of periods apart.
    let since = match now.checked_sub(refreshed) {
        Some(since) => since % period,
        None => (period - (refreshed - now) % period) % period,
    };
    let time = |ticks: u64| Duration::from_secs_f64(ticks as f64 / per_second as f64);
    Some(RefreshTiming {
        since_refresh: time(since),
        interval: time(period),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message that waited in the thread's queue tells for how long: the
    /// time a busy UI thread kept an input event waiting.
    #[test]
    fn a_message_that_waited_tells_for_how_long() {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            PeekMessageW, PostThreadMessageW, MSG, PM_REMOVE, WM_APP,
        };
        // SAFETY: a message posted to this thread's own queue and taken back
        // from it; `message` is local.
        let taken = unsafe {
            let mut message: MSG = std::mem::zeroed();
            // The first peek creates the thread's queue.
            PeekMessageW(
                &mut message,
                std::ptr::null_mut(),
                WM_APP,
                WM_APP,
                PM_REMOVE,
            );
            assert!(PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0) != 0);
            std::thread::sleep(Duration::from_millis(120));
            PeekMessageW(
                &mut message,
                std::ptr::null_mut(),
                WM_APP,
                WM_APP,
                PM_REMOVE,
            ) != 0
        };
        assert!(taken);
        let age = input_event_age();
        assert!(
            age.is_some_and(|age| (90..2000).contains(&age.as_millis())),
            "{age:?}"
        );
    }

    /// A desktop session has a compositor: its period is a plausible refresh
    /// rate and the last refresh is recent. Without a session there is no
    /// answer, and that is not a failure.
    #[test]
    fn the_compositor_clock_is_plausible() {
        let Some(timing) = refresh_timing() else {
            eprintln!("SKIPPED (no compositor): the session gives no refresh timing");
            return;
        };
        let hz = 1.0 / timing.interval.as_secs_f64();
        assert!((20.0..=1000.0).contains(&hz), "{hz} Hz");
        assert!(timing.until_next() <= timing.interval);
        assert!(timing.since_refresh < timing.interval);
        // The clock answers every time, not only when the compositor's last
        // refresh is behind.
        for _ in 0..200 {
            assert!(refresh_timing().is_some());
            std::thread::sleep(Duration::from_micros(300));
        }
    }
}

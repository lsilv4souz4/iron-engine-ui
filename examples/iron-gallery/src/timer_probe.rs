//! Timer precision probe: `--timer-probe=N` on the desktop, `?timer-probe=N`
//! in the browser.
//!
//! After a 2 s warm-up (window creation and GPU start are not measured) the
//! probe runs, for N seconds and with nothing else happening in the window,
//! intervals of 16, 100 and 1000 ms and two chains of one-shot timers (each
//! fire schedules the next) of 50 and 500 ms. Every job reads
//! `timer::current_fire()` and folds it into a `TimerStats`; nothing is
//! drawn. At the end the timers are dropped; the desktop host exits.
//!
//! The probe passes when at least one timer fired and none fired before its
//! deadline. The same fires also reach the run telemetry (`timers` section)
//! through the host's timer observer.
use iron_engine_ui::core::conductor::timer::{current_fire, TimerStats};
use iron_engine_ui::core::conductor::{MailboxError, MainContext, MainHandle, TaskHandle};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Time before the timers start.
pub const WARM_UP: Duration = Duration::from_secs(2);
/// Interval periods measured.
pub const PROBE_INTERVALS_MS: [u64; 3] = [16, 100, 1_000];
/// Delays of the one-shot chains measured.
pub const PROBE_ONE_SHOTS_MS: [u64; 2] = [50, 500];

#[derive(Debug, Default)]
struct ProbeState {
    stats: TimerStats,
    intervals: Vec<TaskHandle>,
    chains: [Option<TaskHandle>; PROBE_ONE_SHOTS_MS.len()],
    running: bool,
    started_at: Option<Duration>,
    ended_at: Option<Duration>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One probe run. Cloning shares the run.
#[derive(Debug, Clone)]
pub struct TimerProbe {
    /// Requested duration in seconds.
    pub seconds: u64,
    state: Arc<Mutex<ProbeState>>,
}

/// The measurement, once the probe ended.
#[derive(Debug, Clone)]
pub struct TimerProbeResult {
    /// Requested duration in seconds.
    pub seconds: u64,
    /// Measured duration of the run.
    pub measured: Duration,
    /// Timer statistics for the run.
    pub stats: TimerStats,
}

impl TimerProbe {
    /// Parses the duration in whole seconds from a command-line argument.
    pub fn from_arg(seconds: &str) -> Result<Self, String> {
        let seconds: u64 = seconds
            .parse()
            .map_err(|_| format!("--timer-probe espera segundos inteiros, recebeu {seconds:?}"))?;
        if !(1..=3600).contains(&seconds) {
            return Err("--timer-probe accepts 1 to 3600 seconds".into());
        }
        Ok(Self {
            seconds,
            state: Arc::default(),
        })
    }

    /// Schedules the run on the UI conductor of `main`: the timers start
    /// after [`WARM_UP`] and stop `seconds` later; with `exit_at_end` the
    /// host is asked to exit then.
    pub fn start(&self, main: &MainHandle, exit_at_end: bool) -> Result<(), MailboxError> {
        let state = self.state.clone();
        let seconds = self.seconds;
        main.run_after(WARM_UP, move |ctx: &mut dyn MainContext| {
            begin(ctx, state, seconds, exit_at_end);
        })?
        .detach();
        Ok(())
    }

    /// True once the timers stopped.
    pub fn is_done(&self) -> bool {
        lock(&self.state).ended_at.is_some()
    }

    /// The measurement (`None` until the probe ended).
    pub fn result(&self) -> Option<TimerProbeResult> {
        let state = lock(&self.state);
        let (start, end) = (state.started_at?, state.ended_at?);
        Some(TimerProbeResult {
            seconds: self.seconds,
            measured: end.saturating_sub(start),
            stats: state.stats,
        })
    }
}

fn record(state: &Mutex<ProbeState>) {
    if let Some(fire) = current_fire() {
        let mut state = lock(state);
        if state.running {
            state.stats.record(&fire);
        }
    }
}

fn begin(ctx: &mut dyn MainContext, state: Arc<Mutex<ProbeState>>, seconds: u64, exit: bool) {
    let main = ctx.main_handle();
    let mut intervals = Vec::new();
    for period in PROBE_INTERVALS_MS {
        let tick = state.clone();
        if let Ok(handle) = main.interval(Duration::from_millis(period), move |_| record(&tick)) {
            intervals.push(handle);
        }
    }
    {
        let mut guard = lock(&state);
        guard.running = true;
        guard.started_at = Some(main.now());
        guard.intervals = intervals;
    }
    for (index, delay) in PROBE_ONE_SHOTS_MS.into_iter().enumerate() {
        arm_chain(&main, state.clone(), index, Duration::from_millis(delay));
    }
    let stop = state.clone();
    if let Ok(handle) = main.run_after(Duration::from_secs(seconds), move |ctx| {
        let now = ctx.main_handle().now();
        let (intervals, chains) = {
            let mut state = lock(&stop);
            state.running = false;
            state.ended_at = Some(now);
            (
                std::mem::take(&mut state.intervals),
                std::mem::take(&mut state.chains),
            )
        };
        // Dropping the handles takes the timers out of the queue.
        drop((intervals, chains));
        if exit {
            ctx.request_exit();
        }
    }) {
        handle.detach();
    }
}

/// One-shot timer whose job records the fire and schedules the next one.
fn arm_chain(main: &MainHandle, state: Arc<Mutex<ProbeState>>, index: usize, delay: Duration) {
    let job_state = state.clone();
    let scheduled = main.run_after(delay, move |ctx: &mut dyn MainContext| {
        record(&job_state);
        if lock(&job_state).running {
            arm_chain(&ctx.main_handle(), job_state, index, delay);
        }
    });
    if let Ok(handle) = scheduled {
        let mut state = lock(&state);
        if state.running {
            if let Some(slot) = state.chains.get_mut(index) {
                // The previous handle belongs to the timer that just fired.
                *slot = Some(handle);
            }
        }
    }
}

fn ms(duration: Option<Duration>) -> Option<f64> {
    duration.map(|d| d.as_secs_f64() * 1000.0)
}

fn num(value: Option<f64>) -> String {
    value.map_or("null".to_owned(), |v| format!("{v:.3}"))
}

impl TimerProbeResult {
    /// At least one fire, none early.
    pub fn passed(&self) -> bool {
        self.stats.fires() > 0 && self.stats.early() == 0
    }

    /// Summary as a JSON object; `extra` fields (already JSON values) are
    /// appended, for example the environment.
    pub fn to_json(&self, extra: &[(&str, String)]) -> String {
        let mut out = String::from("{\n  \"probe\": \"timer\",\n");
        for (key, value) in extra {
            out.push_str(&format!("  \"{key}\": {value},\n"));
        }
        out.push_str(&format!(
            "  \"seconds\": {},\n  \"warm_up_s\": {},\n  \"measured_s\": {:.3},\n  \"fires\": {},\n  \"early\": {},\n  \"passed\": {},\n  \"timers\": [",
            self.seconds,
            WARM_UP.as_secs(),
            self.measured.as_secs_f64(),
            self.stats.fires(),
            self.stats.early(),
            self.passed(),
        ));
        for (index, slot) in self.stats.slots().enumerate() {
            let l = &slot.lateness;
            out.push_str(if index == 0 { "\n" } else { ",\n" });
            out.push_str(&format!(
                "    {{ \"kind\": \"{}\", \"period_ms\": {}, \"fires\": {}, \"coalesced\": {}, \"early\": {}, \"lateness_ms\": {{ \"mean\": {}, \"p50\": {}, \"p95\": {}, \"p99\": {}, \"max\": {}, \"min\": {} }} }}",
                slot.kind.as_str(),
                slot.period.map_or("null".to_owned(), |p| p.as_millis().to_string()),
                slot.fires,
                slot.coalesced,
                slot.early,
                num(ms(l.mean())),
                num(ms(l.percentile(50.0))),
                num(ms(l.percentile(95.0))),
                num(ms(l.percentile(99.0))),
                num(ms(l.max())),
                num(ms(l.min())),
            ));
        }
        out.push_str("\n  ]\n}\n");
        out
    }

    /// Fixed-width table for the terminal or the browser console.
    pub fn table(&self) -> String {
        let mut out = format!(
            "Timer probe: {:.1} s measured, {} fires, {} early\n{:<9} {:>8} {:>8} {:>10} {:>9} {:>9} {:>9} {:>9} {:>8}\n",
            self.measured.as_secs_f64(),
            self.stats.fires(),
            self.stats.early(),
            "kind",
            "period",
            "fires",
            "coalesced",
            "mean ms",
            "p50 ms",
            "p95 ms",
            "max ms",
            "early",
        );
        let cell = |v: Option<Duration>| ms(v).map_or("—".to_owned(), |v| format!("{v:.3}"));
        for slot in self.stats.slots() {
            let l = &slot.lateness;
            out.push_str(&format!(
                "{:<9} {:>8} {:>8} {:>10} {:>9} {:>9} {:>9} {:>9} {:>8}\n",
                slot.kind.as_str(),
                slot.period
                    .map_or("other".to_owned(), |p| format!("{} ms", p.as_millis())),
                slot.fires,
                slot.coalesced,
                cell(l.mean()),
                cell(l.percentile(50.0)),
                cell(l.percentile(95.0)),
                cell(l.max()),
                slot.early,
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};

    #[test]
    fn the_probe_measures_every_timer_for_its_window_then_drops_them() -> Result<(), MailboxError> {
        let rt = TestRuntime::new();
        let mut host = HeadlessHost::new();
        let probe = TimerProbe::from_arg("3").map_err(|_| MailboxError::Closed)?;
        assert!(TimerProbe::from_arg("0").is_err() && TimerProbe::from_arg("x").is_err());
        probe.start(&host.handle(), true)?;
        assert!(probe.result().is_none());
        // 1 ms steps: every deadline is met exactly on the virtual clock.
        let step = Duration::from_millis(1);
        for _ in 0..(WARM_UP + Duration::from_secs(4)).as_millis() {
            rt.advance(step);
            let _report = host.drain();
        }
        assert!(probe.is_done());
        assert_eq!(
            host.time_until_next_timer(),
            None,
            "every probe timer left the queue"
        );
        let result = probe.result().ok_or(MailboxError::Closed)?;
        assert!(result.passed());
        assert_eq!(result.measured, Duration::from_secs(3));
        let interval = |ms| {
            result
                .stats
                .slot(
                    iron_engine_ui::core::conductor::timer::TimerKind::Interval,
                    Duration::from_millis(ms),
                )
                .map(|s| (s.fires, s.coalesced, s.lateness.max()))
        };
        // A tick due with the stop job may run before or after it.
        assert!(matches!(
            interval(100),
            Some((29..=30, 0, Some(Duration::ZERO)))
        ));
        assert!(matches!(
            interval(1_000),
            Some((2..=3, 0, Some(Duration::ZERO)))
        ));
        // 3000 / 16 = 187.5 ticks: 187 inside the window.
        assert_eq!(interval(16).map(|s| s.0), Some(187));
        let once = result.stats.slot(
            iron_engine_ui::core::conductor::timer::TimerKind::Once,
            Duration::from_millis(500),
        );
        assert!(matches!(once.map(|s| s.fires), Some(5..=6)));
        let json = result.to_json(&[("environment", "\"test\"".to_owned())]);
        assert!(json.contains("\"environment\": \"test\""));
        assert!(json.contains("\"passed\": true"));
        assert!(result.table().contains("interval"));
        Ok(())
    }
}

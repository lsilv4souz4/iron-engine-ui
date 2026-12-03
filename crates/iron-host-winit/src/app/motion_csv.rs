//! `IRON_MOTION_CSV=<file>`: records the trace of the animation motion
//! ([`iron_engine_core::core::motion_trace`]) of the main window, one line per spring
//! step, to analyze the pace of the motion outside the app.
//!
//! Columns: `frame,ms,interval_ms,dt_ms,track,value,target,velocity,settled`
//! `ms` is the time since the first frame, `interval_ms` the real time since the
//! previous tick and `dt_ms` the time the spring received.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::Instant;

pub(super) struct MotionCsv {
    out: BufWriter<File>,
    start: Instant,
    last: Option<Instant>,
    frame: u64,
}

impl MotionCsv {
    /// Turns the trace on when the variable exists and the file opens.
    pub(super) fn from_env() -> Option<Self> {
        let path = std::env::var_os("IRON_MOTION_CSV")?;
        let mut out = BufWriter::new(File::create(path).ok()?);
        writeln!(
            out,
            "frame,ms,interval_ms,dt_ms,track,value,target,velocity,settled"
        )
        .ok()?;
        iron_engine_core::core::motion_trace::set_enabled(true);
        Some(Self {
            out,
            start: Instant::now(),
            last: None,
            frame: 0,
        })
    }

    /// Records the steps of the tick that just ran.
    pub(super) fn frame(&mut self) {
        let samples = iron_engine_core::core::motion_trace::take();
        let now = Instant::now();
        let interval = self
            .last
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64() * 1000.0);
        self.last = Some(now);
        self.frame += 1;
        if samples.is_empty() {
            return;
        }
        let ms = now.duration_since(self.start).as_secs_f64() * 1000.0;
        for s in samples {
            let _ = writeln!(
                self.out,
                "{},{ms:.3},{interval:.3},{:.3},{:x},{:.6},{:.6},{:.6},{}",
                self.frame,
                f64::from(s.dt) * 1000.0,
                s.track,
                s.value,
                s.target,
                s.velocity,
                u8::from(s.settled)
            );
        }
        let _ = self.out.flush();
    }
}

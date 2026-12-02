//! `--latency-probe=SECONDS`: latency from input to presentation.
//!
//! After a warm-up, a thread moves the system cursor in a zigzag sweep over
//! the content, at 250 Hz (an ordinary mouse), for the requested time. The
//! window receives real `CursorMoved` events. For each pointer event that
//! produced a frame, the diagnostics already keep the receive time, the frame
//! start and the submit; the frame keeps the `present` call. The report gives
//! p50/p95/p99 of receive → start, → submit and → `present`, and the wait for
//! the screen texture. It is not the physical instant on the screen (there is
//! no measuring hardware), but the part the engine controls.
//! Report in `target/latency-probe.json`.
use iron_engine_ui::core::conductor::MainHandle;
use iron_engine_ui::core::diagnostics::{InputClass, UiDiagnostics};
use iron_engine_ui::time::Instant;
use iron_engine_ui::window::post_cursor_move;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WARM_UP: Duration = Duration::from_secs(3);
/// Interval between moves: 250 Hz.
const STEP: Duration = Duration::from_millis(4);

/// Probe parameters.
#[derive(Debug, Clone, Copy)]
pub struct LatencyProbe {
    seconds: u64,
    /// `--latency-probe-busy`: also asks for a frame at every step, like a
    /// video playing; the GPU queue stays full during the interaction.
    pub busy: bool,
}

/// Result, read after the window closes.
#[derive(Debug)]
pub struct LatencyReport {
    diagnostics: UiDiagnostics,
    moves: Arc<Mutex<Option<Vec<Instant>>>>,
}

impl LatencyProbe {
    /// `SECONDS` of sweep (1 to 600).
    pub fn from_arg(seconds: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let seconds: u64 = seconds.parse()?;
        if !(1..=600).contains(&seconds) {
            return Err("--latency-probe accepts 1 to 600 seconds".into());
        }
        Ok(Self {
            seconds,
            busy: false,
        })
    }

    /// Starts the sweep on its own thread; closes the window when it ends.
    pub fn start(self, diagnostics: UiDiagnostics, main: MainHandle) -> LatencyReport {
        let moves = Arc::new(Mutex::new(None));
        let slot = moves.clone();
        iron_engine_ui::core::conductor::spawn_dedicated("iron-gallery-latency-probe", move || {
            std::thread::sleep(WARM_UP);
            let start = std::time::Instant::now();
            let total = Duration::from_secs(self.seconds);
            let mut sent = Vec::new();
            let mut i = 0u64;
            while start.elapsed() < total {
                // Zigzag: 200 steps per line, lines 40 dp apart.
                let col = (i % 200) as f64;
                let row = ((i / 200) % 12) as f64;
                let x = if (i / 200).is_multiple_of(2) {
                    col
                } else {
                    199.0 - col
                };
                let at = Instant::now();
                if post_cursor_move(&main, 120.0 + x * 4.0, 160.0 + row * 40.0) {
                    sent.push(at);
                }
                if self.busy {
                    let _ = main.post(|ctx| ctx.request_redraw());
                }
                i += 1;
                std::thread::sleep(STEP);
            }
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(sent);
            }
            let _ = main.post(|ctx| ctx.request_exit());
        })
        .ok();
        LatencyReport { diagnostics, moves }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn stats(values: &mut [f64]) -> String {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| {
        let rank = ((p / 100.0) * (values.len().saturating_sub(1)) as f64).round() as usize;
        values.get(rank).copied().unwrap_or(0.0)
    };
    format!(
        "{{\"n\": {}, \"p50\": {:.2}, \"p95\": {:.2}, \"p99\": {:.2}}}",
        values.len(),
        at(50.0),
        at(95.0),
        at(99.0)
    )
}

impl LatencyReport {
    /// Prints the report and writes `target/latency-probe.json`.
    pub fn finish(self) -> Result<(), Box<dyn std::error::Error>> {
        let moves = self
            .moves
            .lock()
            .ok()
            .and_then(|mut m| m.take())
            .ok_or("the window was closed before the latency probe ended")?;
        let frames = self.diagnostics.frame_snapshot();
        let waits = self.diagnostics.acquire_wait_snapshot();
        let inputs = self.diagnostics.snapshot();
        let (mut to_start, mut to_submit, mut to_present) = (Vec::new(), Vec::new(), Vec::new());
        // Since sending: the most recent move sent before the receive time.
        // It includes the time the event waited for the loop, which the
        // receive time hides when the loop is stuck waiting for the screen.
        let mut sent_to_present = Vec::new();
        for input in inputs.iter().filter(|i| i.class == InputClass::Pointer) {
            let Some(started) = input.frame_started else {
                continue;
            };
            to_start.push(ms(started.saturating_duration_since(input.received)));
            if let Some(s) = input.submitted {
                to_submit.push(ms(s.saturating_duration_since(input.received)));
            }
            let present = frames
                .iter()
                .find(|f| f.window == input.rendered_window && f.started == started)
                .and_then(|f| f.present_called);
            if let Some(p) = present {
                to_present.push(ms(p.saturating_duration_since(input.received)));
                let i = moves.partition_point(|s| *s <= input.received);
                if let Some(sent) = i.checked_sub(1).and_then(|i| moves.get(i)) {
                    sent_to_present.push(ms(p.saturating_duration_since(*sent)));
                }
            }
        }
        let mut wait: Vec<f64> = waits.iter().map(|w| ms(w.waited)).collect();
        let json = format!(
            "{{\n  \"moves_sent\": {},\n  \"pointer_events_stored\": {},\n  \"frames\": {},\n  \"dropped_samples\": {},\n  \"receive_to_frame_start_ms\": {},\n  \"receive_to_submit_ms\": {},\n  \"receive_to_present_ms\": {},\n  \"sent_to_present_ms\": {},\n  \"acquire_wait_ms\": {}\n}}\n",
            moves.len(),
            inputs.len(),
            frames.len(),
            self.diagnostics.dropped_samples(),
            stats(&mut to_start),
            stats(&mut to_submit),
            stats(&mut to_present),
            stats(&mut sent_to_present),
            stats(&mut wait),
        );
        print!("{json}");
        let dir = std::env::current_dir()?.join("target");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("latency-probe.json"), &json)?;
        println!("Report written to target/latency-probe.json");
        if to_present.is_empty() {
            return Err("no pointer motion reached a presented frame".into());
        }
        Ok(())
    }
}

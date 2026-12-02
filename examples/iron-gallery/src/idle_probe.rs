//! `--idle-probe=N`: measures engine work while the gallery sits still.
//!
//! After a 5 s warm-up the probe snapshots the diagnostics counters and the
//! process CPU time, waits N seconds, snapshots again and closes the app. The
//! deltas are printed and written to `target/idle-probe.json`. Moving the mouse
//! over the window during the interval measures the "mouse over static content"
//! scenario; leaving it still measures the pure idle case.
//! The probe measures engine CPU work and submits, not GPU or display activity.
use iron_engine_ui::core::conductor::MainHandle;
use iron_engine_ui::core::diagnostics::{process_cpu_time, FrameCounters, UiDiagnostics};
use iron_engine_ui::window::post_cursor_move;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WARM_UP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct IdleProbe {
    pub seconds: u64,
    pub page: Option<String>,
    /// `--idle-probe-mouse`: sweep the real cursor over an empty corner of the
    /// window during the interval (about 50 moves per second).
    pub mouse: bool,
    /// When the probe was created, at argument parsing: the reference of
    /// `first_frame_ms` (process start plus a few milliseconds).
    pub created: Instant,
}

#[derive(Debug, Clone)]
struct Measurement {
    elapsed: Duration,
    counters: FrameCounters,
    /// Totals during the warm-up. Zero frames means the window never drew
    /// (for example a locked session or an occluded window), so the idle
    /// numbers prove nothing and the report is marked invalid.
    warm_up: FrameCounters,
    cpu: Option<Duration>,
    /// Cursor moves posted to the window during the interval (0 without `--idle-probe-mouse`).
    posted_moves: u64,
    /// From probe creation to the first frame the window started.
    first_frame: Option<Duration>,
}

#[derive(Debug)]
pub struct ProbeReport {
    probe: IdleProbe,
    result: Arc<Mutex<Option<Measurement>>>,
}

impl IdleProbe {
    pub fn from_arg(seconds: &str) -> Result<Self, String> {
        let seconds: u64 = seconds
            .parse()
            .map_err(|_| format!("--idle-probe espera segundos inteiros, recebeu {seconds:?}"))?;
        if !(1..=3600).contains(&seconds) {
            return Err("--idle-probe accepts 1 to 3600 seconds".into());
        }
        Ok(Self {
            seconds,
            page: None,
            mouse: false,
            created: Instant::now(),
        })
    }

    pub fn start(&self, diagnostics: UiDiagnostics, main: MainHandle) -> ProbeReport {
        let result = Arc::new(Mutex::new(None));
        let slot = result.clone();
        let interval = Duration::from_secs(self.seconds);
        let mouse = self.mouse;
        let created = self.created;
        iron_engine_ui::core::conductor::spawn_dedicated("iron-gallery-idle-probe", move || {
            // Watch the warm-up for the first frame (real start-up
            // time); the idle interval below is unchanged.
            let mut first_frame = None;
            let warm_end = Instant::now() + WARM_UP;
            while Instant::now() < warm_end {
                if first_frame.is_none() && diagnostics.frame_counters().frames > 0 {
                    first_frame = Some(created.elapsed());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let start = Instant::now();
            let counters = diagnostics.frame_counters();
            let cpu = process_cpu_time();
            let mut moves = 0u64;
            if mouse {
                // A slow figure eight in the bottom-right corner of the
                // 1280 x 800 window: background, no button or field there.
                let mut step = 0.0f64;
                while start.elapsed() < interval {
                    let x = 1150.0 + 90.0 * step.sin();
                    let y = 745.0 + 30.0 * (step * 2.0).sin();
                    if post_cursor_move(&main, x, y) {
                        moves += 1;
                    }
                    step += 0.05;
                    std::thread::sleep(Duration::from_millis(20));
                }
            } else {
                std::thread::sleep(interval);
            }
            let measurement = Measurement {
                posted_moves: moves,
                first_frame,
                elapsed: start.elapsed(),
                counters: diagnostics.frame_counters().since(counters),
                warm_up: counters,
                cpu: process_cpu_time()
                    .zip(cpu)
                    .map(|(end, begin)| end.saturating_sub(begin)),
            };
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(measurement);
            }
            let _ = main.post(|ctx| ctx.request_exit());
        })
        .ok();
        ProbeReport {
            probe: self.clone(),
            result,
        }
    }
}

impl ProbeReport {
    pub fn finish(self) -> Result<(), Box<dyn std::error::Error>> {
        let measurement = self
            .result
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .ok_or("the window was closed before the measurement ended")?;
        let work = measurement.counters.work;
        let seconds = measurement.elapsed.as_secs_f64();
        let cpu_ms = measurement.cpu.map(|cpu| cpu.as_secs_f64() * 1000.0);
        let cpu_percent = measurement
            .cpu
            .map(|cpu| 100.0 * cpu.as_secs_f64() / seconds.max(f64::EPSILON));
        let json = format!(
            "{{\n  \"page\": {},\n  \"valid\": {},\n  \"warm_up_frames\": {},\n  \"warm_up_layout_calls\": {},\n  \"interval_s\": {:.3},\n  \"warm_up_s\": {},\n  \"redraw_requests\": {},\n  \"frames\": {},\n  \"submits\": {},\n  \"layout_calls\": {},\n  \"layout_solves\": {},\n  \"active_ticks\": {},\n  \"accessibility_rebuilds\": {},\n  \"text_bytes_emitted\": {},\n  \"mouse\": {},\n  \"posted_moves\": {},\n  \"layout_reused\": {},\n  \"scene_builds\": {},\n  \"host_ticks\": {},\n  \"widget_ticks\": {},\n  \"widget_ticks_skipped\": {},\n  \"pointer_moves\": {},\n  \"pointer_dispatches\": {},\n  \"capture_queries\": {},\n  \"process_cpu_ms\": {},\n  \"process_cpu_percent_of_one_core\": {},
  \"first_frame_ms\": {}
}}
",
            self.probe
                .page
                .as_deref()
                .map_or("null".to_owned(), |p| format!("\"{p}\"")),
            measurement.warm_up.frames > 0,
            measurement.warm_up.frames,
            measurement.warm_up.work.layout_calls,
            seconds,
            WARM_UP.as_secs(),
            measurement.counters.redraw_requests,
            measurement.counters.frames,
            measurement.counters.submits,
            work.layout_calls,
            work.layout_solves,
            work.active_ticks,
            work.accessibility_rebuilds,
            work.text_bytes_emitted,
            self.probe.mouse,
            measurement.posted_moves,
            work.layout_reused,
            work.scene_builds,
            work.host_ticks,
            work.widget_ticks,
            work.widget_ticks_skipped,
            work.pointer_moves,
            work.pointer_dispatches,
            work.capture_queries,
            cpu_ms.map_or("null".to_owned(), |v| format!("{v:.1}")),
            cpu_percent.map_or("null".to_owned(), |v| format!("{v:.3}")),
            measurement
                .first_frame
                .map_or("null".to_owned(), |d| format!("{:.1}", d.as_secs_f64() * 1000.0)),
        );
        print!("{json}");
        let dir = std::env::current_dir()?.join("target");
        std::fs::create_dir_all(&dir)?;
        let name = match &self.probe.page {
            // A route URL (`/help/x`) names the file too.
            Some(page) => format!(
                "idle-probe-{}{}.json",
                page.trim_start_matches('/')
                    .replace(['/', '?', '&', '=', ':', '\\'], "_"),
                if self.probe.mouse { "-mouse" } else { "" }
            ),
            None => format!(
                "idle-probe{}.json",
                if self.probe.mouse { "-mouse" } else { "" }
            ),
        };
        std::fs::write(dir.join(&name), json)?;
        println!("Report written to target/{name}");
        // With no frame during the warm-up the measurement is worthless and
        // almost always means the GPU did not initialize (empty window). Fail
        // with a non-zero exit code so this works as a smoke test.
        if measurement.warm_up.frames == 0 {
            return Err("the gallery drew no frame: the GPU did not initialize or the session has no screen".into());
        }
        Ok(())
    }
}

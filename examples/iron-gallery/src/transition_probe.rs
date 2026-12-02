//! `--transition-probe`: measures frames while the gallery navigates.
//!
//! After a warm-up, a script (pages, page tabs, drawer) runs one step every
//! [`STEP`]; each step is posted to the main thread like a click. For every
//! step the probe keeps the frames drawn until the next step and reports
//! per-frame CPU time (frame start to submit, minus the blocking surface
//! acquisition: vsync or GPU back-pressure, not CPU work), present
//! intervals, frames over 16.7 ms, plus the work counters (layout passes,
//! nodes laid out, widgets repainted) divided by the frames. `=all` visits
//! every catalog page once instead of the fixed script. The report goes to
//! `target/transition-probe.json`. CPU and present calls, not GPU time.
use iron_engine_ui::core::conductor::MainHandle;
use iron_engine_ui::core::diagnostics::{AcquireWait, FrameCounters, FrameTiming, UiDiagnostics};
use iron_engine_ui::time::Instant;
use iron_gallery_lib::ProbeDriver;
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WARM_UP: Duration = Duration::from_secs(4);
/// Time per step: longer than every transition of the gallery.
const STEP: Duration = Duration::from_millis(900);
/// Frame budget at 60 Hz.
const BUDGET: Duration = Duration::from_micros(16_700);

thread_local! {
    static DRIVER: Cell<Option<ProbeDriver>> = const { Cell::new(None) };
}

/// Installs the driver the posted steps use (main thread, before `run`).
pub fn install(driver: ProbeDriver) {
    DRIVER.with(|d| d.set(Some(driver)));
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Page(&'static str),
    Tab(usize),
    Drawer(bool),
}
impl Action {
    fn label(self) -> String {
        match self {
            Action::Page(id) => format!("page:{id}"),
            Action::Tab(i) => format!("tab:{i}"),
            Action::Drawer(open) => format!("drawer:{open}"),
        }
    }
    fn run(self) {
        DRIVER.with(|d| {
            if let Some(driver) = d.get() {
                match self {
                    Action::Page(id) => {
                        let _ = driver.navigate(id);
                    }
                    Action::Tab(i) => driver.tab(i),
                    Action::Drawer(open) => driver.drawer(open),
                }
            }
        });
    }
}

const SCRIPT: &[Action] = &[
    Action::Page("buttons"),
    Action::Page("inputs"),
    Action::Tab(1),
    Action::Tab(2),
    Action::Tab(3),
    Action::Tab(4),
    Action::Tab(0),
    Action::Page("data_r9"),
    Action::Tab(2),
    Action::Tab(0),
    Action::Page("charts_r9"),
    Action::Page("menus_r9"),
    Action::Page("markdown"),
    Action::Page("canvas"),
    Action::Drawer(false),
    Action::Drawer(true),
    Action::Page("tabs"),
    Action::Tab(1),
    Action::Tab(0),
    Action::Page("home"),
    Action::Page("modal"),
    Action::Page("lists"),
    Action::Page("home"),
];

#[derive(Debug)]
struct Step {
    label: String,
    posted: Instant,
    end: Instant,
    counters: FrameCounters,
}

#[derive(Debug, Clone)]
pub struct TransitionProbe;

/// The script of `--transition-probe=all`: every catalog page once (first
/// visit, Example tab), then home.
fn all_pages_script() -> Vec<Action> {
    let mut script: Vec<Action> = ProbeDriver::page_ids()
        .into_iter()
        .map(Action::Page)
        .collect();
    script.push(Action::Page("home"));
    script
}

#[derive(Debug)]
pub struct TransitionReport {
    diagnostics: UiDiagnostics,
    steps: Arc<Mutex<Option<Vec<Step>>>>,
}

impl TransitionProbe {
    /// Runs the fixed script, or every page once when `all` is set.
    pub fn start(diagnostics: UiDiagnostics, main: MainHandle, all: bool) -> TransitionReport {
        let script = if all {
            all_pages_script()
        } else {
            SCRIPT.to_vec()
        };
        let steps = Arc::new(Mutex::new(None));
        let slot = steps.clone();
        let d = diagnostics.clone();
        iron_engine_ui::core::conductor::spawn_dedicated(
            "iron-gallery-transition-probe",
            move || {
                std::thread::sleep(WARM_UP);
                let mut out = Vec::new();
                for action in script {
                    let before = d.frame_counters();
                    let posted = Instant::now();
                    let _ = main.post(move |ctx| {
                        action.run();
                        ctx.request_redraw();
                    });
                    std::thread::sleep(STEP);
                    out.push(Step {
                        label: action.label(),
                        posted,
                        end: Instant::now(),
                        counters: d.frame_counters().since(before),
                    });
                }
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(out);
                }
                let _ = main.post(|ctx| ctx.request_exit());
            },
        )
        .ok();
        TransitionReport { diagnostics, steps }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted.get(rank).copied().unwrap_or(0.0)
}

fn stats(values: &mut [f64]) -> String {
    values.sort_by(f64::total_cmp);
    format!(
        "{{\"n\": {}, \"p50\": {:.2}, \"p95\": {:.2}, \"p99\": {:.2}, \"max\": {:.2}}}",
        values.len(),
        percentile(values, 50.0),
        percentile(values, 95.0),
        percentile(values, 99.0),
        values.last().copied().unwrap_or(0.0)
    )
}

/// How long `frame` blocked acquiring its surface (vsync, frame latency).
fn waited(frame: &FrameTiming, waits: &[AcquireWait]) -> Duration {
    waits
        .iter()
        .find(|w| w.window == frame.window && w.frame_started == frame.started)
        .map_or(Duration::ZERO, |w| w.waited)
}

/// `"scene+encode/wait"` of a frame: start to scene built, then to submit
/// without the surface wait, and the wait.
fn split(frame: &FrameTiming, waits: &[AcquireWait]) -> Option<String> {
    let built = frame.scene_built?;
    let submitted = frame.submitted?;
    let wait = waited(frame, waits);
    Some(format!(
        "\"{:.2}+{:.2}/w{:.2}\"",
        ms(built.saturating_duration_since(frame.started)),
        ms(submitted
            .saturating_duration_since(built)
            .saturating_sub(wait)),
        ms(wait)
    ))
}

/// CPU work of a frame: start to submit, minus the surface wait.
fn cpu(frame: &FrameTiming, waits: &[AcquireWait]) -> Option<f64> {
    frame.submitted.map(|s| {
        ms(s.saturating_duration_since(frame.started)
            .saturating_sub(waited(frame, waits)))
    })
}

impl TransitionReport {
    pub fn finish(self) -> Result<(), Box<dyn std::error::Error>> {
        let steps = self
            .steps
            .lock()
            .ok()
            .and_then(|mut s| s.take())
            .ok_or("the window was closed before the transition probe ended")?;
        let frames = self.diagnostics.frame_snapshot();
        let waits = self.diagnostics.acquire_wait_snapshot();
        let mut all_cpu = Vec::new();
        let mut first_cpu = Vec::new();
        let mut later_cpu = Vec::new();
        let mut intervals = Vec::new();
        let mut over_budget = 0usize;
        let mut rows = Vec::new();
        let mut total_frames = 0u64;
        let mut total = FrameCounters::default();
        for step in &steps {
            let in_step: Vec<&FrameTiming> = frames
                .iter()
                .filter(|f| f.started >= step.posted && f.started < step.end)
                .collect();
            let cpus: Vec<f64> = in_step.iter().filter_map(|f| cpu(f, &waits)).collect();
            let presents: Vec<Instant> = in_step.iter().filter_map(|f| f.present_called).collect();
            let step_intervals: Vec<f64> = presents
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some(ms(b.saturating_duration_since(*a))),
                    _ => None,
                })
                .collect();
            let first = cpus.first().copied().unwrap_or(0.0);
            let step_max = cpus.iter().copied().fold(0.0, f64::max);
            // Time from the step to its last frame: how long it animated.
            let active_ms = in_step.last().map_or(0.0, |f| {
                ms(f.started.saturating_duration_since(step.posted))
            });
            let slow = cpus.iter().filter(|c| **c > ms(BUDGET)).count();
            over_budget += slow;
            if let Some((head, tail)) = cpus.split_first() {
                first_cpu.push(*head);
                later_cpu.extend_from_slice(tail);
            }
            all_cpu.extend_from_slice(&cpus);
            intervals.extend_from_slice(&step_intervals);
            let n = step.counters.frames.max(1);
            let w = step.counters.work;
            total_frames += step.counters.frames;
            total.work.layout_calls += w.layout_calls;
            total.work.layout.nodes_laid_out += w.layout.nodes_laid_out;
            total.work.paint.widgets_rendered += w.paint.widgets_rendered;
            total.work.scene_builds += w.scene_builds;
            rows.push(format!(
                "    {{\"step\": \"{}\", \"frames\": {}, \"active_ms\": {:.1}, \"first_cpu_ms\": {:.2}, \"max_cpu_ms\": {:.2}, \"over_16_7\": {}, \"max_present_gap_ms\": {:.2}, \"layout_calls\": {}, \"nodes_laid_out_per_frame\": {}, \"widgets_rendered_per_frame\": {}, \"frame_cpu_ms\": [{}]}}",
                step.label,
                step.counters.frames,
                active_ms,
                first,
                step_max,
                slow,
                step_intervals.iter().copied().fold(0.0, f64::max),
                w.layout_calls,
                w.layout.nodes_laid_out / n,
                w.paint.widgets_rendered / n,
                in_step
                    .iter()
                    .filter_map(|f| split(f, &waits))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
            println!(
                "{:<18} frames {:>4}  active {:>4.0} ms  1st {:>6.2} ms  max {:>6.2} ms  >16.7 {:>2}  layouts {:>4}  nodes/frame {:>5}  widgets/frame {:>5}",
                step.label,
                step.counters.frames,
                active_ms,
                first,
                step_max,
                slow,
                w.layout_calls,
                w.layout.nodes_laid_out / n,
                w.paint.widgets_rendered / n,
            );
        }
        let n = total_frames.max(1);
        let json = format!(
            "{{\n  \"frames\": {},\n  \"frames_over_16_7ms\": {},\n  \"cpu_ms\": {},\n  \"first_frame_cpu_ms\": {},\n  \"later_frame_cpu_ms\": {},\n  \"present_interval_ms\": {},\n  \"layout_calls_per_frame\": {:.3},\n  \"nodes_laid_out_per_frame\": {},\n  \"widgets_rendered_per_frame\": {},\n  \"steps\": [\n{}\n  ]\n}}\n",
            total_frames,
            over_budget,
            stats(&mut all_cpu),
            stats(&mut first_cpu),
            stats(&mut later_cpu),
            stats(&mut intervals),
            total.work.layout_calls as f64 / n as f64,
            total.work.layout.nodes_laid_out / n,
            total.work.paint.widgets_rendered / n,
            rows.join(",\n"),
        );
        print!("{json}");
        let dir = std::env::current_dir()?.join("target");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("transition-probe.json"), json)?;
        println!("Report written to target/transition-probe.json");
        if total_frames == 0 {
            return Err("the gallery drew no frame during the probe".into());
        }
        Ok(())
    }
}

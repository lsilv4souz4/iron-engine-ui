//! Load probe: `--load-probe=N` on the desktop, `?load-probe=N` in the
//! browser.
//!
//! After a 2 s warm-up, for N seconds:
//!
//! * a producer keeps the compute executor saturated with CPU-bound jobs
//!   (a damped-spring curve sampled for about [`KERNEL_TARGET`] each); every
//!   result goes back to the UI thread as a `Normal` post that marks the
//!   window dirty, like a progress bar would;
//! * an injector posts a synthetic input action every [`INPUT_PERIOD`] on
//!   the `Urgent` lane (`Normal` with `--load-probe-normal` /
//!   `&load-lane=normal`), which also asks for a redraw;
//! * the UI thread records, for both kinds of post, the time from the post
//!   to the job running (exact samples, no histogram).
//!
//! Then (desktop only) the same total work runs through four paths with the
//! UI idle: the compute pool, one I/O sequence (the single `iron-io` thread
//! used by the runtime), the I/O pool and a thread per job (the old
//! `spawn_blocking` model). On the desktop the producer and the injector are threads; in
//! the browser there are no threads, so both are UI timers and every
//! compute job runs inline inside the producer's tick (reported as
//! `"threads": false`).
use iron_engine_ui::core::conductor::{
    compute_threads, executor_stats, spawn_with_main, ExecutorStats, ExecutorsStats, MailboxError,
    MainContext, MainHandle, Priority, Reply, TaskHandle, Traits,
};
use iron_engine_ui::core::diagnostics::process_cpu_time;
#[cfg(not(target_arch = "wasm32"))]
use iron_engine_ui::core::diagnostics::UiDiagnostics;
use iron_engine_ui::time::Instant;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Time before the load starts (window creation and GPU start).
pub const WARM_UP: Duration = Duration::from_secs(2);
/// Period of the synthetic input.
pub const INPUT_PERIOD: Duration = Duration::from_millis(50);
/// Target duration of one compute job.
pub const KERNEL_TARGET: Duration = Duration::from_millis(3);
/// Browser only: compute jobs run inline per producer tick (16 ms).
pub const INLINE_JOBS_PER_TICK: usize = 3;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Samples a damped spring `x'' = -k x - c v` with semi-implicit Euler for
/// `steps` steps (stiffness varies, the state resets every 512 steps so the
/// numbers never become subnormal). Pure CPU work, no allocation.
pub fn spring_kernel(steps: u64) -> f64 {
    let dt = 1.0 / 240.0;
    let (mut x, mut v, mut sum) = (1.0_f64, 0.0_f64, 0.0_f64);
    for step in 0..steps {
        if step % 512 == 0 {
            x = 1.0;
            v = 0.0;
        }
        let k = 120.0 + (step % 64) as f64;
        let a = -k * x - 14.0 * v;
        v += a * dt;
        x += v * dt;
        sum += x.abs();
    }
    sum
}

/// Steps of one compute job: fixed, so runs (and both input lanes) do the
/// same work; about [`KERNEL_TARGET`] in a release build on a
/// typical development machine. [`calibrate`] reports what it costs where the probe runs.
pub const KERNEL_STEPS: u64 = 1_000_000;

/// [`KERNEL_STEPS`] and the best of three timed runs of them here.
pub fn calibrate() -> (u64, Duration) {
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        std::hint::black_box(spring_kernel(std::hint::black_box(KERNEL_STEPS)));
        best = best.min(start.elapsed());
    }
    (KERNEL_STEPS, best)
}

/// One path of the throughput comparison.
#[derive(Debug, Clone)]
pub struct Throughput {
    /// Name of the measured path.
    pub path: &'static str,
    /// Jobs submitted.
    pub jobs: u64,
    /// Jobs completed.
    pub done: u64,
    /// Wall-clock time of the run.
    pub wall: Duration,
}

impl Throughput {
    /// Completed jobs per second.
    pub fn jobs_per_second(&self) -> f64 {
        self.done as f64 / self.wall.as_secs_f64().max(f64::EPSILON)
    }
}

/// Frame timings inside the window.
#[derive(Debug, Clone, Default)]
pub struct FrameSummary {
    /// Frames rendered.
    pub frames: u64,
    /// Time between consecutive frames.
    pub interval: Vec<Duration>,
    /// CPU time spent per frame.
    pub cpu: Vec<Duration>,
}

#[derive(Debug, Default)]
struct State {
    running: bool,
    started: Option<Instant>,
    input_posted: u64,
    input_rejected: u64,
    input: Vec<Duration>,
    normal: Vec<Duration>,
    jobs_submitted: u64,
    jobs_rejected: u64,
    posts_rejected: u64,
    checksum: f64,
    steps: u64,
    calibrated: Duration,
    measured: Option<Duration>,
    cpu: Option<Duration>,
    frames: Option<FrameSummary>,
    executors: Option<ExecutorsStats>,
    throughput: Vec<Throughput>,
    timers: Vec<TaskHandle>,
    done: bool,
}

/// One probe run. Cloning shares the run.
#[derive(Debug, Clone)]
pub struct LoadProbe {
    /// Requested duration in seconds.
    pub seconds: u64,
    /// Lane of the synthetic input.
    pub lane: Priority,
    /// UI-thread work each compute result costs when it arrives.
    pub ui_cost: Duration,
    state: Arc<Mutex<State>>,
}

/// The measurement, once the probe ended.
#[derive(Debug, Clone)]
pub struct LoadProbeResult {
    /// Requested duration in seconds.
    pub seconds: u64,
    /// Lane of the synthetic input.
    pub lane: Priority,
    /// UI-thread work each compute result costs when it arrives.
    pub ui_cost: Duration,
    /// Whether the work ran on worker threads.
    pub threads: bool,
    /// Measured duration of the run.
    pub measured: Duration,
    /// Number of compute steps.
    pub steps: u64,
    /// Calibrated duration of the compute work.
    pub calibrated: Duration,
    /// Synthetic input events posted.
    pub input_posted: u64,
    /// Synthetic input events rejected.
    pub input_rejected: u64,
    /// Latency samples of the input events.
    pub input: Vec<Duration>,
    /// Latency samples of normal-priority work.
    pub normal: Vec<Duration>,
    /// Background jobs submitted.
    pub jobs_submitted: u64,
    /// Background jobs rejected.
    pub jobs_rejected: u64,
    /// UI posts rejected.
    pub posts_rejected: u64,
    /// CPU time of the run, if measured.
    pub cpu: Option<Duration>,
    /// Frame timings, if measured.
    pub frames: Option<FrameSummary>,
    /// Executor statistics, if available.
    pub executors: Option<ExecutorsStats>,
    /// Throughput of each measured path.
    pub throughput: Vec<Throughput>,
}

impl LoadProbe {
    /// Parses a duration in seconds, accepting 1 to 3600.
    pub fn from_arg(seconds: &str) -> Result<Self, String> {
        let seconds: u64 = seconds
            .parse()
            .map_err(|_| format!("--load-probe espera segundos inteiros, recebeu {seconds:?}"))?;
        if !(1..=3600).contains(&seconds) {
            return Err("--load-probe accepts 1 to 3600 seconds".into());
        }
        Ok(Self {
            seconds,
            lane: Priority::Urgent,
            ui_cost: Duration::ZERO,
            state: Arc::default(),
        })
    }

    /// Each compute result spends `cost` of UI-thread work when it is
    /// handled (a chart update, say), so the normal lane can back up.
    pub fn with_ui_cost(mut self, cost: Duration) -> Self {
        self.ui_cost = cost;
        self
    }

    /// Routes the synthetic input through `lane`.
    pub fn with_lane(mut self, lane: Priority) -> Self {
        self.lane = lane;
        self
    }

    /// True once the probe ended.
    pub fn is_done(&self) -> bool {
        lock(&self.state).done
    }

    /// Desktop: producer and injector threads; the host is asked to exit at
    /// the end.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start(
        &self,
        main: MainHandle,
        diagnostics: Option<UiDiagnostics>,
    ) -> std::io::Result<()> {
        let probe = self.clone();
        iron_engine_ui::core::conductor::spawn_dedicated("iron-gallery-load-probe", move || {
            probe.run_threads(main, diagnostics)
        })?;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn run_threads(&self, main: MainHandle, diagnostics: Option<UiDiagnostics>) {
        std::thread::sleep(WARM_UP);
        let (steps, calibrated) = calibrate();
        let window = Duration::from_secs(self.seconds);
        let start = Instant::now();
        let cpu = process_cpu_time();
        {
            let mut state = lock(&self.state);
            state.running = true;
            state.started = Some(start);
            state.steps = steps;
            state.calibrated = calibrated;
        }
        let injector = {
            let probe = self.clone();
            let main = main.clone();
            iron_engine_ui::core::conductor::spawn_dedicated("iron-gallery-load-input", move || {
                let mut next = start;
                while start.elapsed() < window {
                    probe.post_input(&main);
                    next += INPUT_PERIOD;
                    std::thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            })
            .ok()
        };
        // Producer: keeps twice the pool size in flight, so the pool never
        // runs dry and the queue stays short.
        let in_flight_max = 2 * compute_threads();
        let mut in_flight: std::collections::VecDeque<Reply<Result<(), MailboxError>>> =
            std::collections::VecDeque::new();
        while start.elapsed() < window {
            if in_flight.len() < in_flight_max {
                match self.submit_job(&main, steps) {
                    Some(reply) => in_flight.push_back(reply),
                    None => {
                        if let Some(oldest) = in_flight.pop_front() {
                            self.settle(oldest);
                        }
                    }
                }
            } else if let Some(oldest) = in_flight.pop_front() {
                self.settle(oldest);
            }
        }
        if let Some(injector) = injector {
            let _ = injector.join();
        }
        for reply in in_flight {
            self.settle(reply);
        }
        let measured = start.elapsed();
        let cpu = process_cpu_time()
            .zip(cpu)
            .map(|(end, begin)| end.saturating_sub(begin));
        // Every post above is queued; a normal-lane barrier waits for them.
        if let Ok(barrier) = main.ask(|_| ()) {
            let _ = barrier.recv_timeout(Duration::from_secs(10));
        }
        {
            let mut state = lock(&self.state);
            state.running = false;
            state.measured = Some(measured);
            state.cpu = cpu;
            state.executors = Some(executor_stats());
            state.frames = diagnostics.map(|d| frame_summary(&d, start));
        }
        let throughput = throughput(steps);
        let mut state = lock(&self.state);
        state.throughput = throughput;
        state.done = true;
        drop(state);
        let _ = main.post(|ctx| ctx.request_exit());
    }

    /// Browser (and any host without threads): producer and injector are
    /// UI timers; compute jobs run inline. The page keeps running.
    pub fn start_inline(&self, main: &MainHandle) -> Result<(), MailboxError> {
        let probe = self.clone();
        main.run_after(WARM_UP, move |ctx: &mut dyn MainContext| {
            probe.begin_inline(ctx);
        })?
        .detach();
        Ok(())
    }

    fn begin_inline(&self, ctx: &mut dyn MainContext) {
        let main = ctx.main_handle();
        let (steps, calibrated) = calibrate();
        let start = Instant::now();
        let cpu = process_cpu_time();
        let mut timers = Vec::new();
        let producer = self.clone();
        let producer_main = main.clone();
        if let Ok(handle) = main.interval(Duration::from_millis(16), move |_| {
            for _ in 0..INLINE_JOBS_PER_TICK {
                let _ = producer.submit_job(&producer_main, steps);
            }
        }) {
            timers.push(handle);
        }
        let injector = self.clone();
        let injector_main = main.clone();
        if let Ok(handle) = main.interval(INPUT_PERIOD, move |_| {
            injector.post_input(&injector_main);
        }) {
            timers.push(handle);
        }
        {
            let mut state = lock(&self.state);
            state.running = true;
            state.started = Some(start);
            state.steps = steps;
            state.calibrated = calibrated;
            state.timers = timers;
        }
        let stop = self.clone();
        if let Ok(handle) = main.run_after(Duration::from_secs(self.seconds), move |_| {
            let timers = {
                let mut state = lock(&stop.state);
                state.running = false;
                state.measured = Some(start.elapsed());
                state.cpu = process_cpu_time()
                    .zip(cpu)
                    .map(|(end, begin)| end.saturating_sub(begin));
                state.executors = Some(executor_stats());
                state.done = true;
                std::mem::take(&mut state.timers)
            };
            drop(timers);
        }) {
            handle.detach();
        }
    }

    /// One synthetic input action: records post → run on the UI thread and
    /// asks for a redraw, as a real input would.
    fn post_input(&self, main: &MainHandle) {
        let state = self.state.clone();
        let posted = Instant::now();
        let accepted = main
            .post_with(self.lane, move |ctx: &mut dyn MainContext| {
                let latency = posted.elapsed();
                let mut state = lock(&state);
                if state.running {
                    state.input.push(latency);
                }
                drop(state);
                ctx.request_redraw();
            })
            .is_ok();
        let mut state = lock(&self.state);
        state.input_posted += 1;
        state.input_rejected += u64::from(!accepted);
    }

    /// One compute job whose result goes back as a normal-lane post.
    fn submit_job(&self, main: &MainHandle, steps: u64) -> Option<Reply<Result<(), MailboxError>>> {
        let state = self.state.clone();
        let ui_cost = self.ui_cost;
        let submitted = spawn_with_main(
            Traits::compute(),
            main,
            move || (spring_kernel(steps), Instant::now()),
            move |ctx: &mut dyn MainContext, (value, posted): (f64, Instant)| {
                let latency = posted.elapsed();
                let mut state = lock(&state);
                if state.running {
                    state.normal.push(latency);
                    state.checksum += value;
                }
                drop(state);
                // Simulated UI work for this result (busy, on purpose).
                let work = Instant::now();
                while work.elapsed() < ui_cost {
                    std::hint::spin_loop();
                }
                ctx.request_redraw();
            },
        );
        let mut state = lock(&self.state);
        match submitted {
            Ok(reply) => {
                state.jobs_submitted += 1;
                Some(reply)
            }
            Err(_) => {
                state.jobs_rejected += 1;
                None
            }
        }
    }

    /// Waits for one compute job's post; counts a post the normal lane
    /// refused (its result is lost, as with any full lane).
    #[cfg(not(target_arch = "wasm32"))]
    fn settle(&self, reply: Reply<Result<(), MailboxError>>) {
        if let Ok(Err(_)) = reply.recv_timeout(Duration::from_secs(5)) {
            lock(&self.state).posts_rejected += 1;
        }
    }

    /// The measurement (`None` until the probe ended).
    pub fn result(&self) -> Option<LoadProbeResult> {
        let state = lock(&self.state);
        if !state.done {
            return None;
        }
        Some(LoadProbeResult {
            seconds: self.seconds,
            lane: self.lane,
            threads: cfg!(not(target_arch = "wasm32")),
            measured: state.measured?,
            steps: state.steps,
            calibrated: state.calibrated,
            input_posted: state.input_posted,
            input_rejected: state.input_rejected,
            input: state.input.clone(),
            normal: state.normal.clone(),
            jobs_submitted: state.jobs_submitted,
            jobs_rejected: state.jobs_rejected,
            posts_rejected: state.posts_rejected,
            ui_cost: self.ui_cost,
            cpu: state.cpu,
            frames: state.frames.clone(),
            executors: state.executors,
            throughput: state.throughput.clone(),
        })
    }
}

/// Frames that started inside the window: interval between frame starts
/// and time from frame start to queue submit (includes the swapchain
/// acquire wait, so it is not pure CPU).
#[cfg(not(target_arch = "wasm32"))]
fn frame_summary(diagnostics: &UiDiagnostics, since: Instant) -> FrameSummary {
    let frames: Vec<_> = diagnostics
        .frame_snapshot()
        .into_iter()
        .filter(|f| f.started >= since)
        .collect();
    let interval = frames
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] => Some(b.started.saturating_duration_since(a.started)),
            _ => None,
        })
        .collect();
    let cpu = frames
        .iter()
        .filter_map(|f| f.submitted.map(|s| s.saturating_duration_since(f.started)))
        .collect();
    FrameSummary {
        frames: frames.len() as u64,
        interval,
        cpu,
    }
}

/// The same total work through four paths, the UI idle.
#[cfg(not(target_arch = "wasm32"))]
fn throughput(steps: u64) -> Vec<Throughput> {
    use iron_engine_ui::core::conductor::{spawn_blocking_thread, spawn_with};
    let jobs = 32 * compute_threads() as u64;
    let run = |path: &'static str, submit: &dyn Fn() -> Option<Reply<f64>>| {
        let start = Instant::now();
        let replies: Vec<_> = (0..jobs).filter_map(|_| submit()).collect();
        let done = replies
            .into_iter()
            .filter_map(|reply| reply.recv_timeout(Duration::from_secs(120)).ok())
            .count() as u64;
        Throughput {
            path,
            jobs,
            done,
            wall: start.elapsed(),
        }
    };
    let kernel = move || spring_kernel(steps);
    vec![
        run("compute_pool", &|| {
            spawn_with(Traits::compute(), kernel, || {}).ok()
        }),
        run("io_one_sequence", &|| {
            spawn_with(Traits::io().serial("load-probe"), kernel, || {}).ok()
        }),
        run("io_pool", &|| spawn_with(Traits::io(), kernel, || {}).ok()),
        run("thread_per_job", &|| {
            spawn_blocking_thread("iron-load-probe-job", kernel, || {}).ok()
        }),
    ]
}

fn percentile(samples: &[Duration], percent: u32) -> Option<Duration> {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    iron_engine_runtime::common::stats::nearest_rank(&sorted, percent)
}

fn ms(value: Option<Duration>) -> String {
    value.map_or("null".to_owned(), |d| {
        format!("{:.3}", d.as_secs_f64() * 1000.0)
    })
}

fn mean(samples: &[Duration]) -> Option<Duration> {
    let total: Duration = samples.iter().sum();
    u32::try_from(samples.len())
        .ok()
        .filter(|n| *n > 0)
        .map(|n| total / n)
}

fn summary(samples: &[Duration]) -> String {
    format!(
        "{{ \"count\": {}, \"mean\": {}, \"p50\": {}, \"p95\": {}, \"p99\": {}, \"max\": {} }}",
        samples.len(),
        ms(mean(samples)),
        ms(percentile(samples, 50)),
        ms(percentile(samples, 95)),
        ms(percentile(samples, 99)),
        ms(samples.iter().max().copied()),
    )
}

/// One executor's counters as a JSON object.
pub fn executor_json(stats: &ExecutorStats) -> String {
    format!(
        "{{ \"kind\": \"{}\", \"max_threads\": {}, \"threads\": {}, \"queued\": {}, \"running\": {}, \"submitted\": {}, \"completed\": {}, \"panicked\": {}, \"cancelled\": {}, \"rejected\": {}, \"max_queue_depth\": {}, \"queue_wait_ms\": {{ \"count\": {}, \"p50\": {}, \"p95\": {}, \"max\": {} }} }}",
        stats.kind.as_str(),
        stats.max_threads,
        stats.threads,
        stats.queued,
        stats.running,
        stats.submitted,
        stats.completed,
        stats.panicked,
        stats.cancelled,
        stats.rejected,
        stats.max_queue_depth,
        stats.queue_wait.count(),
        ms(stats.queue_wait_p50()),
        ms(stats.queue_wait_p95()),
        ms(stats.queue_wait.max()),
    )
}

fn lane_name(lane: Priority) -> &'static str {
    match lane {
        Priority::Urgent => "urgent",
        Priority::Normal => "normal",
    }
}

impl LoadProbeResult {
    /// At least one synthetic input and one compute result were handled.
    pub fn passed(&self) -> bool {
        !self.input.is_empty() && !self.normal.is_empty()
    }

    /// Compute jobs whose result reached the UI inside the window.
    pub fn jobs_done(&self) -> u64 {
        self.normal.len() as u64
    }

    /// Summary as JSON; `extra` fields (already JSON values) come first.
    pub fn to_json(&self, extra: &[(&str, String)]) -> String {
        let mut out = String::from("{\n  \"probe\": \"load\",\n");
        for (key, value) in extra {
            out.push_str(&format!("  \"{key}\": {value},\n"));
        }
        let seconds = self.measured.as_secs_f64().max(f64::EPSILON);
        let cpu_ms = self.cpu.map(|cpu| cpu.as_secs_f64() * 1000.0);
        out.push_str(&format!(
            "  \"threads\": {},\n  \"input_lane\": \"{}\",\n  \"seconds\": {},\n  \"warm_up_s\": {},\n  \"measured_s\": {:.3},\n  \"compute_threads\": {},\n  \"kernel\": {{ \"steps\": {}, \"target_ms\": {:.3}, \"calibrated_ms\": {:.3} }},\n",
            self.threads,
            lane_name(self.lane),
            self.seconds,
            WARM_UP.as_secs(),
            self.measured.as_secs_f64(),
            compute_threads(),
            self.steps,
            KERNEL_TARGET.as_secs_f64() * 1000.0,
            self.calibrated.as_secs_f64() * 1000.0,
        ));
        out.push_str(&format!(
            "  \"input\": {{ \"period_ms\": {}, \"posted\": {}, \"rejected\": {}, \"latency_ms\": {} }},\n",
            INPUT_PERIOD.as_millis(),
            self.input_posted,
            self.input_rejected,
            summary(&self.input),
        ));
        out.push_str(&format!(
            "  \"normal_lane\": {{ \"ui_cost_us\": {}, \"posts_rejected\": {}, \"latency_ms\": {} }},\n  \"compute_jobs\": {{ \"submitted\": {}, \"rejected\": {}, \"done\": {}, \"per_s\": {:.1} }},\n",
            self.ui_cost.as_micros(),
            self.posts_rejected,
            summary(&self.normal),
            self.jobs_submitted,
            self.jobs_rejected,
            self.jobs_done(),
            self.jobs_done() as f64 / seconds,
        ));
        match &self.frames {
            Some(frames) => out.push_str(&format!(
                "  \"frames\": {{ \"count\": {}, \"interval_ms\": {}, \"start_to_submit_ms\": {} }},\n",
                frames.frames,
                summary(&frames.interval),
                summary(&frames.cpu),
            )),
            None => out.push_str("  \"frames\": null,\n"),
        }
        out.push_str(&format!(
            "  \"process_cpu_ms\": {},\n  \"process_cpu_percent_of_one_core\": {},\n",
            cpu_ms.map_or("null".to_owned(), |v| format!("{v:.1}")),
            cpu_ms.map_or("null".to_owned(), |v| format!("{:.1}", v / 10.0 / seconds)),
        ));
        match &self.executors {
            Some(stats) => out.push_str(&format!(
                "  \"executors\": {{\n    \"compute\": {},\n    \"io\": {}\n  }},\n",
                executor_json(&stats.compute),
                executor_json(&stats.io),
            )),
            None => out.push_str("  \"executors\": null,\n"),
        }
        out.push_str("  \"throughput\": [");
        for (index, row) in self.throughput.iter().enumerate() {
            out.push_str(if index == 0 { "\n" } else { ",\n" });
            out.push_str(&format!(
                "    {{ \"path\": \"{}\", \"jobs\": {}, \"done\": {}, \"wall_ms\": {:.1}, \"jobs_per_s\": {:.1} }}",
                row.path,
                row.jobs,
                row.done,
                row.wall.as_secs_f64() * 1000.0,
                row.jobs_per_second(),
            ));
        }
        out.push_str(if self.throughput.is_empty() {
            "],\n"
        } else {
            "\n  ],\n"
        });
        out.push_str(&format!("  \"passed\": {}\n}}\n", self.passed()));
        out
    }

    /// Short report for the terminal or the browser console.
    pub fn table(&self) -> String {
        let cell = |v: Option<Duration>| ms(v).replace("null", "—");
        let mut out = format!(
            "Load probe ({} threads, input lane {}): {:.1} s, {} compute jobs ({:.0}/s), kernel {:.2} ms, UI cost per result {} µs, {} posts rejected\n{:<22} {:>7} {:>9} {:>9} {:>9}\n",
            if self.threads { "with" } else { "without" },
            lane_name(self.lane),
            self.measured.as_secs_f64(),
            self.jobs_done(),
            self.jobs_done() as f64 / self.measured.as_secs_f64().max(f64::EPSILON),
            self.calibrated.as_secs_f64() * 1000.0,
            self.ui_cost.as_micros(),
            self.posts_rejected,
            "latency",
            "n",
            "p50 ms",
            "p95 ms",
            "max ms",
        );
        let mut row = |name: &str, samples: &[Duration]| {
            out.push_str(&format!(
                "{:<22} {:>7} {:>9} {:>9} {:>9}\n",
                name,
                samples.len(),
                cell(percentile(samples, 50)),
                cell(percentile(samples, 95)),
                cell(samples.iter().max().copied()),
            ));
        };
        row("synthetic input", &self.input);
        row("normal lane", &self.normal);
        if let Some(frames) = &self.frames {
            row("frame interval", &frames.interval);
            row("frame start→submit", &frames.cpu);
        }
        for t in &self.throughput {
            out.push_str(&format!(
                "throughput {:<16} {:>5} jobs in {:>8.1} ms = {:>8.1} jobs/s\n",
                t.path,
                t.done,
                t.wall.as_secs_f64() * 1000.0,
                t.jobs_per_second(),
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_is_deterministic_and_calibrates_to_its_target() {
        assert_eq!(spring_kernel(10_000), spring_kernel(10_000));
        assert!(spring_kernel(1_000) > 0.0);
        let (steps, _) = calibrate();
        assert!(steps >= 1_000);
        assert!(LoadProbe::from_arg("0").is_err() && LoadProbe::from_arg("x").is_err());
    }

    #[test]
    fn the_report_has_exact_percentiles_and_valid_shape() -> Result<(), String> {
        let probe = LoadProbe::from_arg("5")?.with_lane(Priority::Normal);
        assert!(probe.result().is_none());
        let samples: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(percentile(&samples, 50), Some(Duration::from_millis(50)));
        assert_eq!(percentile(&samples, 95), Some(Duration::from_millis(95)));
        assert_eq!(percentile(&[], 95), None);
        let result = LoadProbeResult {
            seconds: 5,
            lane: Priority::Normal,
            threads: true,
            measured: Duration::from_secs(5),
            steps: 1_000,
            calibrated: Duration::from_millis(3),
            input_posted: 100,
            input_rejected: 0,
            input: samples.clone(),
            normal: samples,
            jobs_submitted: 100,
            jobs_rejected: 0,
            posts_rejected: 0,
            ui_cost: Duration::ZERO,
            cpu: None,
            frames: None,
            executors: Some(executor_stats()),
            throughput: vec![Throughput {
                path: "compute_pool",
                jobs: 10,
                done: 10,
                wall: Duration::from_millis(100),
            }],
        };
        assert!(result.passed());
        let json = result.to_json(&[("environment", "\"test\"".to_owned())]);
        assert!(json.contains("\"input_lane\": \"normal\""));
        assert!(json.contains("\"p95\": 95.000"));
        assert!(json.contains("\"jobs_per_s\": 100.0"));
        assert!(json.contains("\"compute\": { \"kind\": \"compute\""));
        assert!(result.table().contains("synthetic input"));
        Ok(())
    }
}

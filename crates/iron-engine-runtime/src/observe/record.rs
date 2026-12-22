//! Write side of the [`Observer`]: the entry points that feed samples,
//! frames, actions, queues, jobs, timers, spans, issues and logs, with the
//! health checks each one runs.

use super::*;

/// Actions kept by stage for [`Observer::input_latencies`].
const INPUTS_KEPT: usize = 64;
/// Action kinds with their own latency; the hosts have four.
const KINDS_KEPT: usize = 16;

/// The stages of one action. `frames` are the last frames, to tell an event
/// the system generated while one of them was being built.
fn by_stage(a: &ActionRecord, latency_ms: f64, frames: &[Option<(f64, f64)>]) -> InputLatency {
    let span = |from: f64, to: f64| {
        let ms = to - from;
        (ms.is_finite() && ms >= 0.0).then_some(ms)
    };
    let cpu = |ms: f64| if ms.is_finite() { ms.max(0.0) } else { 0.0 };
    let in_frame = a.frame_start_ms.is_some();
    let (layout, paint) = (cpu(a.cpu_layout_ms), cpu(a.cpu_paint_ms));
    let stages_ms = [
        a.system_ms.and_then(|at| span(at, a.received_ms)),
        span(a.received_ms, a.handled_ms),
        a.frame_start_ms
            .map(|start| span(a.handled_ms, start).unwrap_or(0.0)),
        in_frame.then_some(layout),
        in_frame.then_some(paint),
        a.frame_start_ms
            .zip(a.frame_submitted_ms)
            .and_then(|(start, end)| span(start, end))
            .map(|frame| (frame - layout - paint).max(0.0)),
        a.frame_submitted_ms
            .zip(a.presented_ms)
            .and_then(|(from, to)| span(from, to)),
    ];
    let mid_frame = a.system_ms.is_some_and(|at| {
        frames
            .iter()
            .flatten()
            .any(|(start, end)| *end <= a.received_ms && (*start..=*end).contains(&at))
    });
    InputLatency {
        kind: a.kind,
        received_ms: a.received_ms,
        stages_ms,
        latency_ms,
        present_source: if a.presented_ms.is_some() {
            a.present_source
        } else {
            PresentSource::Submit
        },
        actions_in_frame: a.actions_in_frame.max(1),
        mid_frame,
    }
}

impl State {
    /// Adds one action to the stage and kind histograms and the counters.
    fn note_input(&mut self, window: usize, input: &InputLatency) {
        for ((recent, histogram), ms) in self
            .stage_ms
            .iter_mut()
            .zip(&mut self.stage_hist)
            .zip(input.stages_ms)
        {
            if let Some(ms) = ms {
                histogram.add(ms);
                push_cap(recent, window, ms);
            }
        }
        let at = match self.kinds.iter().position(|k| k.name == input.kind) {
            Some(at) => Some(at),
            None if self.kinds.len() < KINDS_KEPT => {
                self.kinds.push(metrics::DurationState {
                    name: input.kind,
                    histogram: metrics::TimeHistogram::default(),
                    recent: VecDeque::new(),
                });
                Some(self.kinds.len() - 1)
            }
            None => None,
        };
        if let Some(kind) = at.and_then(|at| self.kinds.get_mut(at)) {
            kind.histogram.add(input.latency_ms);
            push_cap(&mut kind.recent, window, input.latency_ms);
        }
        self.shared_frame += u64::from(input.actions_in_frame.saturating_sub(1));
        self.mid_frame += u64::from(input.mid_frame);
    }
}

impl Observer {
    // ---- system load ----

    /// Feeds process metrics. `cpu_time_ms` is cumulative CPU time of the process.
    /// CPU percent is the CPU-time delta over the wall delta, reported both as
    /// percent of one core and (divided by logical cores) of the whole machine.
    pub fn sample_process(
        &self,
        now_ms: f64,
        cpu_time_ms: Option<f64>,
        rss_bytes: Option<u64>,
        threads: Option<u32>,
    ) {
        self.record(|o, s, out| {
            if rss_bytes.is_some() {
                s.rss = rss_bytes;
            }
            if threads.is_some() {
                s.threads = threads;
            }
            let Some(cpu) = cpu_time_ms else { return };
            if let Some((t0, c0)) = s.last_cpu {
                let wall = now_ms - t0;
                if wall > 0.0 {
                    let one = ((cpu - c0) / wall * 100.0).max(0.0);
                    let machine = one / f64::from(o.0.cores);
                    s.cpu_one = Some(one);
                    s.cpu_machine = Some(machine);
                    if machine >= 90.0 {
                        s.cpu_sat_run += 1;
                    } else {
                        s.cpu_sat_run = 0;
                    }
                    if s.cpu_sat_run >= 3 {
                        s.raise(
                            out,
                            "cpu_saturation",
                            Severity::Warn,
                            Area::Cpu,
                            now_ms,
                            || format!("process uses {machine:.0}% of all cores"),
                        );
                    }
                    o.trace(
                        s,
                        TraceEvent::Counter {
                            name: CounterName::Fixed("cpu_percent"),
                            at_ms: now_ms,
                            value: machine,
                        },
                    );
                }
            }
            s.last_cpu = Some((now_ms, cpu));
        });
    }

    /// Feeds the split of the GPU memory reported to [`Self::sample_gpu`].
    pub fn sample_gpu_memory_parts(&self, parts: GpuMemoryParts) {
        self.record(|_, s, _| s.gpu_parts = Some(parts));
    }

    /// Feeds GPU metrics. `gpu_busy_percent` is an ESTIMATE: the sum of
    /// `gpu_frame_ms` (time-on-GPU from timestamp queries) of the samples after
    /// the first in the window divided by the wall time of the window. It is
    /// not vendor utilisation.
    pub fn sample_gpu(
        &self,
        now_ms: f64,
        gpu_frame_ms: Option<f64>,
        gpu_memory_bytes: Option<u64>,
        gpu_budget_bytes: Option<u64>,
    ) {
        self.record(|o, s, out| {
            let hist = o.hist();
            if let Some(ms) = gpu_frame_ms {
                push_cap(&mut s.gpu_samples, hist, (now_ms, ms));
                push_cap(&mut s.gpu_ms, hist, ms);
                s.gpu_hist.add(ms);
                if let Some(busy) = gpu_busy(&s.gpu_samples) {
                    o.trace(
                        s,
                        TraceEvent::Counter {
                            name: CounterName::Fixed("gpu_percent"),
                            at_ms: now_ms,
                            value: busy,
                        },
                    );
                }
            }
            if gpu_budget_bytes.is_some() {
                s.gpu_budget = gpu_budget_bytes;
            }
            if let Some(mem) = gpu_memory_bytes {
                s.gpu_mem = Some(mem);
                let need = o.0.cfg.thresholds.gpu_memory_growth_frames.max(2);
                push_cap(&mut s.gpu_mem_hist, need, mem);
                if s.gpu_mem_hist.len() == need {
                    let first = s.gpu_mem_hist.front().copied().unwrap_or(0);
                    let mono = s
                        .gpu_mem_hist
                        .iter()
                        .zip(s.gpu_mem_hist.iter().skip(1))
                        .all(|(a, b)| b >= a);
                    if mono && first > 0 && (mem as f64) > (first as f64) * 1.1 {
                        s.raise(
                            out,
                            "gpu_memory_growth",
                            Severity::Warn,
                            Area::Memory,
                            now_ms,
                            || {
                                format!(
                                    "GPU memory grew from {first} to {mem} bytes over {need} samples"
                                )
                            },
                        );
                    }
                }
                if let Some(budget) = s.gpu_budget {
                    if budget > 0 && (mem as f64) > (budget as f64) * 0.9 {
                        s.raise(
                            out,
                            "gpu_over_budget",
                            Severity::Error,
                            Area::Gpu,
                            now_ms,
                            || format!("GPU memory {mem} exceeds 90% of budget {budget}"),
                        );
                    }
                }
            }
        });
    }

    // ---- frames and actions ----

    /// The layout time of one frame by part, in ms, in the order of
    /// [`LAYOUT_PARTS`]. A frame that laid nothing out
    /// is not one of them.
    pub fn layout_parts(&self, parts: [f64; super::LAYOUT_PARTS.len()]) {
        if parts.iter().all(|ms| *ms <= 0.0) {
            return;
        }
        self.record(|o, s, _| {
            let hists = s.layout_part_hists.iter_mut();
            for ((ms, hist), recent) in parts.into_iter().zip(hists).zip(&mut s.layout_parts_ms) {
                hist.add(ms);
                push_cap(recent, o.hist(), ms);
            }
        });
    }

    /// Records one frame; raises `jank` and `frame_pacing`.
    pub fn frame(&self, f: FrameRecord) {
        self.record(|o, s, out| {
            let dur = f.end_ms - f.start_ms;
            if !dur.is_finite() || dur < 0.0 {
                return;
            }
            s.frames += 1;
            push_cap(&mut s.frame_ms, o.hist(), dur);
            s.frame_hist.add(dur);
            let phase = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
            push_cap(&mut s.layout_ms, o.hist(), phase(f.cpu_layout_ms));
            push_cap(&mut s.paint_ms, o.hist(), phase(f.cpu_paint_ms));
            push_cap(&mut s.tick_ms, o.hist(), phase(f.cpu_tick_ms));
            s.layout_hist.add(phase(f.cpu_layout_ms));
            s.paint_hist.add(phase(f.cpu_paint_ms));
            s.tick_hist.add(phase(f.cpu_tick_ms));
            let budget = o.0.cfg.frame_budget_ms;
            if dur > o.0.cfg.thresholds.jank_factor * budget {
                s.jank += 1;
                s.raise(out, "jank", Severity::Warn, Area::Frame, f.end_ms, || {
                    format!(
                        "frame took {dur:.1} ms (budget {budget:.1} ms, cause {})",
                        f.cause
                    )
                });
            }
            // Pacing is the rhythm of a continuous run (an animation, a
            // video): a frame that starts within a few budgets of the last
            // one's end. The first frame after the app was idle builds what
            // the run then reuses and costs more; counting it made an idle
            // app look uneven (730 warnings in 20 min on Android).
            let continuous = s
                .last_frame_end
                .is_some_and(|end| f.start_ms - end <= IDLE_GAP_BUDGETS * budget);
            s.last_frame_end = Some(f.end_ms);
            let [newest, _] = s.last_frames;
            s.last_frames = [Some((f.start_ms, f.end_ms)), newest];
            if continuous {
                push_cap(&mut s.pace_ms, o.hist(), dur);
            }
            if continuous && s.pace_ms.len() >= 30 {
                if let Some((p50, p99)) = s.uneven_pace() {
                    s.raise(
                        out,
                        "frame_pacing",
                        Severity::Warn,
                        Area::Frame,
                        f.end_ms,
                        || format!("uneven pacing: p99 {p99:.1} ms vs p50 {p50:.1} ms"),
                    );
                }
            }
            o.trace(
                s,
                TraceEvent::Slice {
                    cat: "frame",
                    name: if f.cause.is_empty() { "frame" } else { f.cause },
                    thread: 0,
                    start_ms: f.start_ms,
                    end_ms: f.end_ms,
                },
            );
        });
    }

    /// Records one user action; latency is received to presented, else to submitted.
    pub fn action(&self, a: ActionRecord) {
        self.record(|o, s, out| {
            s.actions += 1;
            if let Some(prev) = s.last_received {
                let gap = a.received_ms - prev;
                if gap >= 0.0 {
                    push_cap(&mut s.between_ms, o.hist(), gap);
                }
            }
            s.last_received = Some(a.received_ms);
            let end = a.presented_ms.or(a.frame_submitted_ms);
            if let Some(end) = end {
                let lat = end - a.received_ms;
                if lat >= 0.0 {
                    push_cap(&mut s.action_ms, o.hist(), lat);
                    s.action_hist.add(lat);
                    let input = by_stage(&a, lat, &s.last_frames);
                    s.note_input(o.hist(), &input);
                    if lat > o.0.cfg.thresholds.input_latency_ms {
                        s.raise(
                            out,
                            "input_latency",
                            Severity::Warn,
                            Area::Input,
                            end,
                            || match input.slowest() {
                                Some((stage, ms)) => format!(
                                    "{} took {lat:.1} ms to reach the screen, {ms:.1} ms of it in {}",
                                    a.kind,
                                    stage.as_str()
                                ),
                                None => format!("{} took {lat:.1} ms to reach the screen", a.kind),
                            },
                        );
                    }
                    push_cap(&mut s.inputs, INPUTS_KEPT, input);
                }
            }
            o.trace(
                s,
                TraceEvent::Slice {
                    cat: "input",
                    name: a.kind,
                    thread: 0,
                    start_ms: a.received_ms,
                    end_ms: end.unwrap_or(a.handled_ms).max(a.received_ms),
                },
            );
        });
    }

    // ---- conductor pipeline ----

    /// Feeds a queue sample; raises `queue_stall`, `queue_saturated`,
    /// `queue_drops` and `worker_panic`.
    pub fn queue(&self, q: QueueSample) {
        self.record(|o, s, out| {
            let stall_ms = o.0.cfg.thresholds.queue_stall_ms;
            let Some(i) = s.queue_index(q.name) else {
                return;
            };
            let (stall, saturated, drops, panicked);
            {
                let Some(st) = s.queues.get_mut(i) else {
                    return;
                };
                st.first.get_or_insert((q.now_ms, q.completed_total));
                if st.last_completed != Some(q.completed_total) || q.depth == 0 {
                    st.last_progress = q.now_ms;
                }
                st.last_completed = Some(q.completed_total);
                st.last_now = q.now_ms;
                st.stalled = q.depth > 0 && q.now_ms - st.last_progress > stall_ms;
                stall = st.stalled.then_some(q.now_ms - st.last_progress);
                saturated = q
                    .capacity
                    .is_some_and(|cap| cap > 0 && q.depth * 10 >= cap * 9);
                drops = (q.dropped_total > st.dropped).then(|| q.dropped_total - st.dropped);
                panicked = q.panicked_total > st.panicked;
                st.depth = q.depth;
                st.max_depth = st.max_depth.max(q.depth);
                st.capacity = q.capacity;
                st.completed = q.completed_total;
                st.dropped = q.dropped_total;
                st.panicked = q.panicked_total;
                st.active = q.active_workers;
                st.max_workers = q.max_workers;
                st.wait_p95 = q.wait_p95_ms;
            }
            if let Some(idle_ms) = stall {
                s.raise(
                    out,
                    "queue_stall",
                    Severity::Error,
                    Area::Queue,
                    q.now_ms,
                    || {
                        format!(
                            "queue {} has {} pending and no completion for {idle_ms:.0} ms",
                            q.name, q.depth
                        )
                    },
                );
            }
            if saturated {
                s.raise(
                    out,
                    "queue_saturated",
                    Severity::Warn,
                    Area::Queue,
                    q.now_ms,
                    || {
                        format!(
                            "queue {} is at {}/{}",
                            q.name,
                            q.depth,
                            q.capacity.unwrap_or(0)
                        )
                    },
                );
            }
            if let Some(n) = drops {
                s.raise(
                    out,
                    "queue_drops",
                    Severity::Warn,
                    Area::Queue,
                    q.now_ms,
                    || format!("queue {} dropped {n} items", q.name),
                );
            }
            if panicked {
                s.raise(
                    out,
                    "worker_panic",
                    Severity::Error,
                    Area::Failure,
                    q.now_ms,
                    || format!("a job on queue {} panicked", q.name),
                );
            }
            o.trace(
                s,
                TraceEvent::Counter {
                    name: CounterName::Queue(q.name),
                    at_ms: q.now_ms,
                    value: q.depth as f64,
                },
            );
        });
    }

    /// Records one job run on `queue`: run time, wait time and a trace slice.
    /// A job longer than `long_task_ms` on `"main"` raises `long_task`.
    pub fn job(
        &self,
        name: &'static str,
        queue: &'static str,
        thread: u64,
        start_ms: f64,
        end_ms: f64,
        waited_ms: f64,
    ) {
        self.record(|o, s, out| {
            let dur = end_ms - start_ms;
            if !dur.is_finite() || dur < 0.0 {
                return;
            }
            let hist = o.hist();
            if let Some(qs) = s.queue_index(queue).and_then(|i| s.queues.get_mut(i)) {
                push_cap(&mut qs.jobs, hist, dur);
                if waited_ms.is_finite() && waited_ms >= 0.0 {
                    push_cap(&mut qs.waits, hist, waited_ms);
                }
            }
            if queue == "main" {
                o.long_task(s, out, name, dur, end_ms);
            }
            o.trace(
                s,
                TraceEvent::Slice {
                    cat: queue,
                    name,
                    thread,
                    start_ms,
                    end_ms,
                },
            );
        });
    }

    fn long_task(&self, s: &mut State, out: &mut Vec<Issue>, what: &str, dur: f64, at_ms: f64) {
        let limit = self.0.cfg.thresholds.long_task_ms;
        if dur > limit {
            s.raise(
                out,
                "long_task",
                Severity::Warn,
                Area::Conductor,
                at_ms,
                || format!("{what} blocked the main queue for {dur:.1} ms (limit {limit:.0} ms)"),
            );
        }
    }

    /// Records one conductor drain pass on the main queue.
    pub fn drain(&self, now_ms: f64, ran: u32, remaining: u32, duration_ms: f64) {
        self.record(|o, s, out| {
            s.drains.count += 1;
            s.drains.ran_total += u64::from(ran);
            if duration_ms.is_finite() {
                s.drains.max_duration_ms = s.drains.max_duration_ms.max(duration_ms);
            }
            s.drains.longest_remaining = s.drains.longest_remaining.max(remaining);
            o.long_task(s, out, "drain", duration_ms, now_ms);
            o.trace(
                s,
                TraceEvent::Slice {
                    cat: "conductor",
                    name: "drain",
                    thread: 0,
                    start_ms: now_ms - duration_ms.max(0.0),
                    end_ms: now_ms,
                },
            );
        });
    }

    /// Records how late a timer fired; raises `timer_late`.
    pub fn timer(&self, kind: &'static str, late_ms: f64) {
        self.record(|o, s, out| {
            if !late_ms.is_finite() {
                return;
            }
            push_cap(&mut s.timers, o.hist(), late_ms);
            s.timer_hist.add(late_ms);
            if late_ms > o.0.cfg.thresholds.timer_late_ms {
                let at = s.last_cpu.map_or(0.0, |c| c.0);
                s.raise(out, "timer_late", Severity::Warn, Area::Timer, at, || {
                    format!("{kind} timer fired {late_ms:.1} ms late")
                });
            }
        });
    }

    // ---- spans / trace ----

    /// Records a span. A span with `cat == "main"` longer than `long_task_ms` raises `long_task`.
    pub fn span(
        &self,
        cat: &'static str,
        name: &'static str,
        thread: u64,
        start_ms: f64,
        end_ms: f64,
    ) {
        self.record(|o, s, out| {
            let dur = end_ms - start_ms;
            if cat == "main" && dur.is_finite() {
                o.long_task(s, out, name, dur, end_ms);
            }
            o.trace(
                s,
                TraceEvent::Slice {
                    cat,
                    name,
                    thread,
                    start_ms,
                    end_ms,
                },
            );
        });
    }

    /// Records an instant marker.
    pub fn instant(&self, cat: &'static str, name: &'static str, thread: u64, at_ms: f64) {
        self.record(|o, s, _| {
            o.trace(
                s,
                TraceEvent::Instant {
                    cat,
                    name,
                    thread,
                    at_ms,
                },
            );
        });
    }

    // ---- issues and logs ----

    /// Reports an issue directly (no rate limit).
    pub fn issue(&self, i: Issue) {
        self.record(|_, s, out| s.raise_unlimited(out, i));
    }

    /// Like [`Observer::issue`], but at most once per code per second of fed
    /// time: for sources that can fire in bursts (mailbox overflow).
    pub fn issue_limited(&self, i: Issue) {
        self.record(|_, s, out| s.raise(out, i.code, i.severity, i.area, i.at_ms, || i.message));
    }

    /// Appends to the log ring (512 entries); `Error` and above also become issues.
    pub fn log(&self, at_ms: f64, severity: Severity, target: &'static str, message: String) {
        self.record(|_, s, out| {
            if severity >= Severity::Error {
                s.raise_unlimited(
                    out,
                    Issue {
                        at_ms,
                        severity,
                        area: Area::Log,
                        code: target,
                        message: message.clone(),
                    },
                );
            }
            push_cap(
                &mut s.logs,
                LOG_CAPACITY,
                LogEntry {
                    at_ms,
                    severity,
                    target,
                    message,
                },
            );
        });
    }

    /// Subscribes to issues. The callback runs with no internal lock held, on
    /// the thread that recorded the issue.
    pub fn on_issue(&self, f: impl Fn(&Issue) + Send + Sync + 'static) -> SubscriptionId {
        let id = self.0.next_sub.fetch_add(1, Ordering::Relaxed);
        let mut subs = lock(&self.0.subs);
        let mut next: Vec<(u64, Callback)> = subs.iter().cloned().collect();
        next.push((id, Arc::new(f)));
        *subs = Arc::new(next);
        SubscriptionId(id)
    }

    /// Removes a subscription; returns whether it existed.
    pub fn unsubscribe(&self, id: SubscriptionId) -> bool {
        let mut subs = lock(&self.0.subs);
        if !subs.iter().any(|(i, _)| *i == id.0) {
            return false;
        }
        *subs = Arc::new(subs.iter().filter(|(i, _)| *i != id.0).cloned().collect());
        true
    }
}

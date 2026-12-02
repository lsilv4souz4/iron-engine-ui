//! Read side of the [`Observer`]: one consistent [`Snapshot`] of what was
//! recorded, with the percentiles and the overall health.

use super::*;

impl Observer {
    /// Builds a consistent snapshot (works while disabled; shows what was recorded).
    pub fn snapshot(&self) -> Snapshot {
        let s = lock(&self.0.state);
        let cfg = &self.0.cfg;
        let frame_p = percentiles(s.frame_ms.iter());
        let fps = if s.frame_ms.is_empty() {
            None
        } else {
            let mean = s.frame_ms.iter().sum::<f64>() / s.frame_ms.len() as f64;
            (mean > 0.0).then(|| 1000.0 / mean)
        };
        let action_p = percentiles(s.action_ms.iter());
        let queues: Vec<QueueHealth> = s
            .queues
            .iter()
            .map(|q| {
                let throughput = q.first.and_then(|(t0, c0)| {
                    let wall = q.last_now - t0;
                    (wall > 0.0).then(|| (q.completed.saturating_sub(c0)) as f64 / wall * 1000.0)
                });
                let saturated = q.capacity.is_some_and(|c| c > 0 && q.depth * 10 >= c * 9);
                let status = if q.stalled || q.panicked > 0 {
                    Health::Bad
                } else if saturated || q.dropped > 0 {
                    Health::Warn
                } else {
                    Health::Ok
                };
                QueueHealth {
                    name: q.name,
                    depth: q.depth,
                    max_depth: q.max_depth,
                    capacity: q.capacity,
                    throughput_per_s: throughput,
                    dropped: q.dropped,
                    panicked: q.panicked,
                    wait_p95_ms: q.wait_p95.or_else(|| percentiles(q.waits.iter()).p95),
                    job_ms: percentiles(q.jobs.iter()),
                    stalled: q.stalled,
                    status,
                }
            })
            .collect();
        let pooled = s.queues.iter().filter(|q| !q.name.starts_with("mailbox:"));
        let (busy, max_w) = pooled.fold((0u32, 0u32), |(b, m), q| {
            (b.saturating_add(q.active), m.saturating_add(q.max_workers))
        });
        let mut health = queues.iter().map(|q| q.status).max().unwrap_or(Health::Ok);
        if let Some(p95) = frame_p.p95 {
            if p95 > cfg.frame_budget_ms * cfg.thresholds.jank_factor {
                health = health.max(Health::Bad);
            } else if p95 > cfg.frame_budget_ms {
                health = health.max(Health::Warn);
            }
        }
        if action_p
            .p95
            .is_some_and(|p| p > cfg.thresholds.input_latency_ms)
        {
            health = health.max(Health::Warn);
        }
        if s.cpu_sat_run >= 3 {
            health = health.max(Health::Warn);
        }
        if let (Some(m), Some(b)) = (s.gpu_mem, s.gpu_budget) {
            if b > 0 && (m as f64) > (b as f64) * 0.9 {
                health = health.max(Health::Bad);
            }
        }
        let gpu_p = percentiles(s.gpu_ms.iter());
        Snapshot {
            cpu_percent_process: s.cpu_machine,
            cpu_percent_of_one_core: s.cpu_one,
            logical_cores: self.0.cores,
            cores_in_use_estimate: s.cpu_one.map(|v| v / 100.0),
            busy_workers: busy,
            max_workers: max_w,
            rss_bytes: s.rss,
            threads: s.threads,
            gpu_busy_percent: gpu_busy(&s.gpu_samples),
            gpu_frame_ms_p50: gpu_p.p50,
            gpu_memory_bytes: s.gpu_mem,
            gpu_budget_bytes: s.gpu_budget,
            gpu_memory_parts: s.gpu_parts,
            fps,
            frame_ms: frame_p,
            frame_history: s.frame_ms.iter().copied().collect(),
            layout_ms: percentiles(s.layout_ms.iter()),
            paint_ms: percentiles(s.paint_ms.iter()),
            tick_ms: percentiles(s.tick_ms.iter()),
            jank_frames: s.jank,
            frames: s.frames,
            action_latency_ms: action_p,
            actions: s.actions,
            time_between_actions_ms: percentiles(s.between_ms.iter()),
            queues,
            drains: s.drains.clone(),
            timers_late_ms: percentiles(s.timers.iter()),
            issues: s.issues.iter().cloned().collect(),
            issue_counts: Severity::ALL
                .iter()
                .map(|sev| (*sev, s.counts.get(sev.index()).copied().unwrap_or(0)))
                .collect(),
            logs: s.logs.iter().cloned().collect(),
            health,
        }
    }
}

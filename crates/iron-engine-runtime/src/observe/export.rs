//! Exports of the [`Observer`]: the snapshot as JSON and the trace ring as
//! Chrome Trace Event JSON (Perfetto).

use super::*;
use crate::common::json::escape_into;
use std::fmt::Write as _;

const SCHEMA: &str = "iron-observe/1";

impl Observer {
    /// Serialises the snapshot as JSON with schema `"iron-observe/1"`.
    pub fn to_json(&self) -> String {
        let s = self.snapshot();
        let mut o = String::with_capacity(2048);
        o.push_str("{\"schema\":");
        escape_into(&mut o, SCHEMA);
        o.push_str(",\"enabled\":");
        o.push_str(if self.is_enabled() { "true" } else { "false" });
        o.push_str(",\"health\":");
        escape_into(&mut o, s.health.as_str());
        o.push_str(",\"system\":{");
        field_opt(&mut o, "cpu_percent_process", s.cpu_percent_process, true);
        field_opt(
            &mut o,
            "cpu_percent_of_one_core",
            s.cpu_percent_of_one_core,
            false,
        );
        o.push_str(&format!(",\"logical_cores\":{}", s.logical_cores));
        field_opt(
            &mut o,
            "cores_in_use_estimate",
            s.cores_in_use_estimate,
            false,
        );
        o.push_str(&format!(
            ",\"busy_workers\":{},\"max_workers\":{}",
            s.busy_workers, s.max_workers
        ));
        field_opt(&mut o, "rss_bytes", s.rss_bytes.map(|v| v as f64), false);
        field_opt(&mut o, "threads", s.threads.map(f64::from), false);
        field_opt(&mut o, "gpu_busy_percent", s.gpu_busy_percent, false);
        field_opt(&mut o, "gpu_frame_ms_p50", s.gpu_frame_ms_p50, false);
        field_opt(
            &mut o,
            "gpu_memory_bytes",
            s.gpu_memory_bytes.map(|v| v as f64),
            false,
        );
        field_opt(
            &mut o,
            "gpu_budget_bytes",
            s.gpu_budget_bytes.map(|v| v as f64),
            false,
        );
        match s.gpu_memory_parts {
            Some(p) => o.push_str(&format!(
                ",\"gpu_memory_parts\":{{\"app_textures\":{},\"offscreen_targets\":{},\"glyph_atlas\":{},\"buffers\":{}}}",
                p.app_textures, p.offscreen_targets, p.glyph_atlas, p.buffers
            )),
            None => o.push_str(",\"gpu_memory_parts\":null"),
        }
        o.push_str("},\"frames\":{");
        field_opt(&mut o, "fps", s.fps, true);
        o.push_str(&format!(
            ",\"count\":{},\"jank\":{}",
            s.frames, s.jank_frames
        ));
        o.push_str(",\"ms\":");
        pct_json(&mut o, &s.frame_ms);
        o.push_str(",\"layout_ms\":");
        pct_json(&mut o, &s.layout_ms);
        o.push_str(",\"paint_ms\":");
        pct_json(&mut o, &s.paint_ms);
        o.push_str(",\"tick_ms\":");
        pct_json(&mut o, &s.tick_ms);
        o.push_str(",\"history\":[");
        for (i, v) in s.frame_history.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            num(&mut o, *v);
        }
        o.push_str("]},\"actions\":{");
        o.push_str(&format!("\"count\":{},\"latency_ms\":", s.actions));
        pct_json(&mut o, &s.action_latency_ms);
        o.push_str(",\"between_ms\":");
        pct_json(&mut o, &s.time_between_actions_ms);
        o.push_str("},\"queues\":[");
        for (i, q) in s.queues.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"name\":");
            escape_into(&mut o, q.name);
            o.push_str(&format!(
                ",\"depth\":{},\"max_depth\":{}",
                q.depth, q.max_depth
            ));
            field_opt(&mut o, "capacity", q.capacity.map(|v| v as f64), false);
            field_opt(&mut o, "throughput_per_s", q.throughput_per_s, false);
            o.push_str(&format!(
                ",\"dropped\":{},\"panicked\":{}",
                q.dropped, q.panicked
            ));
            field_opt(&mut o, "wait_p95_ms", q.wait_p95_ms, false);
            o.push_str(",\"job_ms\":");
            pct_json(&mut o, &q.job_ms);
            o.push_str(&format!(",\"stalled\":{},\"status\":", q.stalled));
            escape_into(&mut o, q.status.as_str());
            o.push('}');
        }
        o.push_str(&format!(
            "],\"drains\":{{\"count\":{},\"ran_total\":{},\"max_duration_ms\":",
            s.drains.count, s.drains.ran_total
        ));
        num(&mut o, s.drains.max_duration_ms);
        o.push_str(&format!(
            ",\"longest_remaining\":{}}}",
            s.drains.longest_remaining
        ));
        o.push_str(",\"timers_late_ms\":");
        pct_json(&mut o, &s.timers_late_ms);
        o.push_str(",\"issue_counts\":{");
        for (i, (sev, n)) in s.issue_counts.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            escape_into(&mut o, sev.as_str());
            o.push_str(&format!(":{n}"));
        }
        o.push_str("},\"issues\":[");
        for (i, it) in s.issues.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"at_ms\":");
            num(&mut o, it.at_ms);
            o.push_str(",\"severity\":");
            escape_into(&mut o, it.severity.as_str());
            o.push_str(",\"area\":");
            escape_into(&mut o, it.area.as_str());
            o.push_str(",\"code\":");
            escape_into(&mut o, it.code);
            o.push_str(",\"message\":");
            escape_into(&mut o, &it.message);
            o.push('}');
        }
        o.push_str("],\"logs\":[");
        for (i, l) in s.logs.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"at_ms\":");
            num(&mut o, l.at_ms);
            o.push_str(",\"severity\":");
            escape_into(&mut o, l.severity.as_str());
            o.push_str(",\"target\":");
            escape_into(&mut o, l.target);
            o.push_str(",\"message\":");
            escape_into(&mut o, &l.message);
            o.push('}');
        }
        o.push_str("]}");
        o
    }

    /// Exports the trace ring as Chrome Trace Event JSON (loads in ui.perfetto.dev).
    /// Timestamps and durations are microseconds. Requires tracing to be on while recording.
    pub fn to_chrome_trace(&self) -> String {
        let events: Vec<TraceEvent> = lock(&self.0.state).trace.iter().cloned().collect();
        let mut threads: Vec<u64> = vec![0];
        let mut o = String::with_capacity(256 + events.len() * 96);
        o.push_str("{\"traceEvents\":[");
        o.push_str("{\"name\":\"process_name\",\"ph\":\"M\",\"pid\":1,\"tid\":0,\"args\":{\"name\":\"iron-engine-ui\"}}");
        // Written in place: no temporary `String` per number or per event.
        let mut body = String::with_capacity(events.len() * 96);
        for ev in &events {
            body.push(',');
            match ev {
                TraceEvent::Slice {
                    cat,
                    name,
                    thread,
                    start_ms,
                    end_ms,
                } => {
                    if !threads.contains(thread) {
                        threads.push(*thread);
                    }
                    body.push_str("{\"name\":");
                    escape_into(&mut body, name);
                    body.push_str(",\"cat\":");
                    escape_into(&mut body, cat);
                    body.push_str(",\"ph\":\"X\",\"ts\":");
                    num(&mut body, start_ms * 1000.0);
                    body.push_str(",\"dur\":");
                    num(&mut body, ((end_ms - start_ms) * 1000.0).max(0.0));
                    let _ = write!(body, ",\"pid\":1,\"tid\":{thread}}}");
                }
                TraceEvent::Instant {
                    cat,
                    name,
                    thread,
                    at_ms,
                } => {
                    if !threads.contains(thread) {
                        threads.push(*thread);
                    }
                    body.push_str("{\"name\":");
                    escape_into(&mut body, name);
                    body.push_str(",\"cat\":");
                    escape_into(&mut body, cat);
                    body.push_str(",\"ph\":\"i\",\"s\":\"t\",\"ts\":");
                    num(&mut body, at_ms * 1000.0);
                    let _ = write!(body, ",\"pid\":1,\"tid\":{thread}}}");
                }
                TraceEvent::Counter { name, at_ms, value } => {
                    body.push_str("{\"name\":");
                    match name {
                        CounterName::Fixed(n) => escape_into(&mut body, n),
                        CounterName::Queue(n) => escape_into(&mut body, &format!("queue:{n}")),
                    }
                    body.push_str(",\"ph\":\"C\",\"ts\":");
                    num(&mut body, at_ms * 1000.0);
                    body.push_str(",\"pid\":1,\"tid\":0,\"args\":{\"value\":");
                    num(&mut body, *value);
                    body.push_str("}}");
                }
            }
        }
        for t in &threads {
            let label = if *t == 0 {
                "main".to_string()
            } else {
                format!("thread {t}")
            };
            o.push_str(&format!(
                ",{{\"name\":\"thread_name\",\"ph\":\"M\",\"pid\":1,\"tid\":{t},\"args\":{{\"name\":"
            ));
            escape_into(&mut o, &label);
            o.push_str("}}");
        }
        o.push_str(&body);
        o.push_str("],\"displayTimeUnit\":\"ms\"}");
        o
    }
}

fn num(o: &mut String, v: f64) {
    if v.is_finite() {
        let _ = write!(o, "{v}");
    } else {
        o.push_str("null");
    }
}

fn opt(o: &mut String, v: Option<f64>) {
    match v {
        Some(v) => num(o, v),
        None => o.push_str("null"),
    }
}

fn field_opt(o: &mut String, key: &str, v: Option<f64>, first: bool) {
    if !first {
        o.push(',');
    }
    escape_into(o, key);
    o.push(':');
    opt(o, v);
}

fn pct_json(o: &mut String, p: &Percentiles) {
    o.push_str(&format!("{{\"count\":{}", p.count));
    field_opt(o, "p50", p.p50, false);
    field_opt(o, "p95", p.p95, false);
    field_opt(o, "p99", p.p99, false);
    field_opt(o, "max", p.max, false);
    o.push('}');
}

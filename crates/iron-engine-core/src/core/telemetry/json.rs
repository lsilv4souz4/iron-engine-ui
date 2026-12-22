//! Hand-written serializer of the `iron-telemetry/1` document (no
//! third-party dependency).
use super::gpu::{self, GpuDeviceEventKind, WORK_FIELDS};
use super::planning::{self, page_dwell};
use super::{FrameCause, InputKind, Milestone, Samples, Store, FRAME_BUCKETS_MS, TELEMETRY_SCHEMA};
use crate::time::Instant;

#[cfg(test)]
pub(crate) use iron_engine_runtime::common::json::format_number;
pub(crate) use iron_engine_runtime::common::json::JsonWriter;

fn samples(w: &mut JsonWriter, key: &str, samples: &Samples) {
    let p = samples.percentiles(&[50, 95, 99]);
    w.key(key);
    w.begin_object();
    w.field_int("count", samples.count);
    w.field_opt_num("mean", samples.mean());
    w.field_opt_num("p50", p.first().copied().flatten());
    w.field_opt_num("p95", p.get(1).copied().flatten());
    w.field_opt_num("p99", p.get(2).copied().flatten());
    w.field_opt_num("max", (samples.count > 0).then_some(samples.max));
    w.end_object();
}

fn causes(w: &mut JsonWriter, key: &str, counts: &[u64; 7]) {
    w.key(key);
    w.begin_object();
    for cause in FrameCause::ALL {
        w.field_int(
            cause.as_str(),
            counts.get(cause as usize).copied().unwrap_or(0),
        );
    }
    w.end_object();
}

fn ms(duration: crate::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// The `timers` section: precision of the UI timers.
fn timers(w: &mut JsonWriter, s: &Store, now: Instant) {
    use iron_engine_runtime::conductor::timer::LATENESS_BUCKETS_US;
    let opt_ms = |d: Option<crate::time::Duration>| d.map(ms);
    let web = s.runtime == "web";
    w.key("timers");
    w.begin_object();
    w.field_str("environment", &s.runtime);
    w.field_opt_str("browser", s.browser.as_deref());
    w.field_opt_str("wake_source", s.timer_wake_source);
    let hidden = s.page_hidden
        + s.hidden_since.map_or(crate::time::Duration::ZERO, |since| {
            now.saturating_duration_since(since)
        });
    w.field_opt_num("page_hidden_ms", web.then(|| ms(hidden)));
    w.key("page_visible");
    match s.page_visible {
        Some(visible) => w.boolean(visible),
        None => w.null(),
    }
    w.field_int("fires", s.timers.fires());
    w.field_int("early", s.timers.early());
    w.field_int("coalesced", s.timers.slots().map(|t| t.coalesced).sum());
    w.key("lateness_buckets_us");
    w.begin_array();
    for bound in LATENESS_BUCKETS_US {
        w.integer(bound);
    }
    w.end_array();
    w.key("by_timer");
    w.begin_array();
    for slot in s.timers.slots() {
        let l = &slot.lateness;
        w.begin_object();
        w.field_str("kind", slot.kind.as_str());
        w.key("period_ms");
        match slot.period {
            Some(period) => w.number(ms(period)),
            None => w.null(),
        }
        w.field_int("fires", slot.fires);
        w.field_int("coalesced", slot.coalesced);
        w.field_num("coalesced_share", slot.coalesced_share());
        w.field_int("early", slot.early);
        w.field_num("max_early_ms", ms(slot.max_early));
        w.key("lateness_ms");
        w.begin_object();
        w.field_int("count", l.count());
        w.field_opt_num("mean", opt_ms(l.mean()));
        w.field_opt_num("p50", opt_ms(l.percentile(50.0)));
        w.field_opt_num("p95", opt_ms(l.percentile(95.0)));
        w.field_opt_num("p99", opt_ms(l.percentile(99.0)));
        w.field_opt_num("max", opt_ms(l.max()));
        w.field_opt_num("min", opt_ms(l.min()));
        w.end_object();
        w.key("histogram");
        w.begin_array();
        for count in l.bucket_counts() {
            w.integer(*count);
        }
        w.end_array();
        w.end_object();
    }
    w.end_array();
    w.end_object();
}

/// The `executors` section: counters of the process-wide
/// background executors at the time of the snapshot (reading them starts
/// no thread). Also the real-time I/O lane and the threads of their
/// own (`dedicated`: dialogs, servers, watchers, with the names of the live
/// ones), so every thread the engine makes shows here.
fn executors(w: &mut JsonWriter) {
    let stats = iron_engine_runtime::conductor::executor_stats();
    let opt_ms = |d: Option<crate::time::Duration>| d.map(ms);
    w.key("executors");
    w.begin_object();
    for (key, e) in [
        (stats.compute.kind.as_str(), stats.compute),
        (stats.io.kind.as_str(), stats.io),
        ("realtime_io", stats.realtime_io),
    ] {
        w.key(key);
        w.begin_object();
        w.field_int("max_threads", e.max_threads as u64);
        w.field_int("threads", e.threads as u64);
        w.field_int("queued", e.queued as u64);
        w.field_int("running", e.running as u64);
        w.field_int("submitted", e.submitted);
        w.field_int("completed", e.completed);
        w.field_int("panicked", e.panicked);
        w.field_int("cancelled", e.cancelled);
        w.field_int("rejected", e.rejected);
        w.field_int("max_queue_depth", e.max_queue_depth as u64);
        w.key("queue_wait_ms");
        w.begin_object();
        w.field_int("count", e.queue_wait.count());
        w.field_opt_num("p50", opt_ms(e.queue_wait_p50()));
        w.field_opt_num("p95", opt_ms(e.queue_wait_p95()));
        w.field_opt_num("max", opt_ms(e.queue_wait.max()));
        w.end_object();
        w.end_object();
    }
    let d = stats.dedicated;
    w.key("dedicated");
    w.begin_object();
    w.field_int("started", d.started);
    w.field_int("running", d.running as u64);
    w.field_int("max_running", d.max_running as u64);
    w.field_int("finished", d.finished);
    w.field_int("panicked", d.panicked);
    w.field_int("refused", d.refused);
    w.key("names");
    w.begin_array();
    // Engine thread names (`iron-file-dialog`...), never user text; capped.
    for name in iron_engine_runtime::conductor::dedicated_names()
        .iter()
        .take(32)
    {
        w.string(name);
    }
    w.end_array();
    w.end_object();
    w.end_object();
}

/// `repaint_reasons`: why frames could not reuse the previous one
/// whole (layout, theme, resize, widget_marks, textures, structure).
fn repaint_reasons(w: &mut JsonWriter, r: crate::core::paint_cache::RepaintReasons) {
    w.key("repaint_reasons");
    w.begin_object();
    for (name, count) in r.named() {
        w.field_int(name, count);
    }
    w.end_object();
}

/// The `images` section: image widgets alive by what their last
/// visible paint showed. `waiting` above zero on a screen at rest, with no
/// decode running, is an image stuck on its placeholder.
fn images(w: &mut JsonWriter) {
    let i = crate::image::image_widgets();
    w.key("images");
    w.begin_object();
    w.field_int("waiting", i.waiting);
    w.field_int("failed", i.failed);
    w.field_int("shown", i.shown);
    w.end_object();
}

/// The `caches` section: the text layout caches (thread-local to the
/// UI thread, where the document is rendered) and, with the image codecs, the
/// process-wide image decode cache, each with its byte budget.
fn caches(w: &mut JsonWriter) {
    let t = crate::text::layout::TextLayout::cache_stats();
    w.key("caches");
    w.begin_object();
    w.key("text");
    w.begin_object();
    w.field_int("hits", t.hits);
    w.field_int("misses", t.misses);
    w.field_int("wrap_hits", t.wrap_hits);
    w.field_int("wrap_misses", t.wrap_misses);
    w.field_int("entries", t.entries as u64);
    w.field_int("wrap_entries", t.wrap_entries as u64);
    w.field_int("evictions", t.evictions);
    w.field_int("retained_bytes", t.retained_bytes as u64);
    w.field_int("peak_retained_bytes", t.peak_retained_bytes as u64);
    w.field_int("budget_bytes", t.budget_bytes as u64);
    w.end_object();
    #[cfg(feature = "image-png")]
    {
        let d = crate::image::decode_cache_stats();
        w.key("image_decode");
        w.begin_object();
        w.field_int("decodes", d.decodes);
        w.field_int("hits", d.hits);
        w.field_int("entries", d.entries as u64);
        w.field_int("bytes", d.bytes as u64);
        w.field_int("budget_bytes", crate::image::DECODE_CACHE_BYTES as u64);
        w.end_object();
    }
    // Background decodes of the image widgets (compute executor).
    let (run, cancelled) = crate::image::decode_job_stats();
    w.key("image_decode_jobs");
    w.begin_object();
    w.field_int("run", run);
    w.field_int("cancelled", cancelled);
    w.end_object();
    w.end_object();
}

/// Per-page GPU work: a subset of the counters plus GPU time and
/// upload samples.
fn page_gpu(w: &mut JsonWriter, r: &gpu::PageRender) {
    w.key("gpu");
    w.begin_object();
    w.field_int("frames", r.frames);
    samples(w, "gpu_ms", &r.gpu_ms);
    samples(w, "upload_bytes", &r.upload);
    samples(w, "upload_bytes_light", &r.upload_light);
    for index in [
        gpu::W_PASSES,
        gpu::W_PRIMITIVE_BATCHES,
        gpu::W_TEXT_BATCHES,
        gpu::W_PRIMITIVE_INSTANCES,
        gpu::W_GLYPH_INSTANCES,
        gpu::W_ATLAS_UPLOADS,
        gpu::W_ATLAS_RESETS,
        gpu::W_ATLAS_DROPPED,
        gpu::W_MATERIALS,
        gpu::W_BLUR_HITS,
        gpu::W_BLUR_MISSES,
        gpu::W_SCENES_REUSED,
        gpu::W_PARTIAL,
    ] {
        if let (Some(name), Some(value)) = (WORK_FIELDS.get(index), r.work.get(index)) {
            w.field_int(name, *value);
        }
    }
    w.end_object();
}

fn bytes_or_null(w: &mut JsonWriter, key: &str, value: Option<u64>) {
    w.key(key);
    match value {
        Some(v) => w.integer(v),
        None => w.null(),
    }
}

/// The `gpu` section: GPU time, renderer work, memory and budget,
/// pipelines, surface and device events. `max_events` (compact export)
/// also bounds the slow-frame list, the memory series and the pipeline list.
fn gpu_section(w: &mut JsonWriter, s: &Store, max_events: Option<usize>) {
    let r = &s.render;
    w.key("gpu");
    w.begin_object();

    // Timing coverage.
    w.key("timing");
    w.begin_object();
    match &r.timing {
        Some((supported, source, reason)) => {
            w.field_bool("supported", *supported);
            w.field_opt_str("source", supported.then_some(source.as_str()));
            w.field_opt_str("reason", reason.as_deref());
        }
        None => {
            w.key("supported");
            w.null();
            w.field_opt_str("source", None);
            w.field_opt_str("reason", Some("GPU not initialized"));
        }
    }
    w.field_int("frames_rendered", r.frames);
    w.field_int("frames_measured", r.frames_measured);
    w.field_int("frames_with_gpu_time", r.frames_with_gpu);
    w.field_opt_num(
        "coverage",
        (r.frames > 0).then(|| r.frames_with_gpu as f64 / r.frames as f64),
    );
    w.field_int("pending", r.pending.len() as u64);
    w.field_int("missing", r.gpu_missing);
    w.field_int("unattributed", r.gpu_unattributed);
    samples(w, "gpu_ms", &s.gpu_ms);
    samples(w, "gpu_ms_flat", &r.gpu_by_path[0]);
    samples(w, "gpu_ms_ordered", &r.gpu_by_path[1]);
    w.key("profiler");
    w.begin_object();
    w.field_int("encoded", r.profiler.encoded);
    w.field_int("capacity_dropped", r.profiler.capacity_dropped);
    w.field_int("readback_errors", r.profiler.readback_errors);
    w.field_int("invalid_timestamps", r.profiler.invalid_timestamps);
    w.field_int("history_dropped", r.profiler.history_dropped);
    w.end_object();
    w.end_object();

    // Renderer work.
    w.key("work");
    w.begin_object();
    w.field_int("frames", r.frames);
    w.field_int("frames_flat", r.frames_by_path[0]);
    w.field_int("frames_ordered", r.frames_by_path[1]);
    w.key("totals");
    w.begin_object();
    for (name, value) in WORK_FIELDS.iter().zip(r.totals) {
        w.field_int(name, value);
    }
    w.end_object();
    w.key("per_frame_mean");
    w.begin_object();
    for index in [
        gpu::W_PASSES,
        gpu::W_PRIMITIVE_BATCHES,
        gpu::W_TEXT_BATCHES,
        gpu::W_PRIMITIVE_INSTANCES,
        gpu::W_GLYPH_INSTANCES,
        gpu::W_UPLOAD,
    ] {
        if let (Some(name), Some(total)) = (WORK_FIELDS.get(index), r.totals.get(index)) {
            w.field_opt_num(
                name,
                (r.frames > 0).then(|| *total as f64 / r.frames as f64),
            );
        }
    }
    w.end_object();
    samples(w, "upload_bytes", &r.upload);
    w.field_int("max_blur_pool_bytes", r.max_blur_pool_bytes);
    w.end_object();

    // Frames slow on the GPU.
    w.field_num("slow_threshold_ms", gpu::SLOW_GPU_MS);
    w.key("slow_frames");
    w.begin_array();
    let skip = max_events.map_or(0, |m| r.slow.len().saturating_sub(m));
    for slow in r.slow.iter().skip(skip) {
        let f = &slow.frame;
        w.begin_object();
        w.field_num("t_ms", ms(f.at));
        w.field_int("frame", f.frame);
        w.field_opt_str("page", page_name(s, f.page));
        w.field_str("path", f.path.as_str());
        w.field_str("cause", f.cause.as_str());
        w.field_num("gpu_ms", slow.gpu_ms);
        w.field_int("draw_passes", f.passes);
        w.field_int("batches", f.batches);
        w.field_int("instances", f.instances);
        w.field_int("upload_bytes", f.upload_bytes);
        w.end_object();
    }
    w.end_array();
    w.field_int("slow_dropped", r.slow_dropped + skip as u64);

    // Memory and budget.
    w.key("memory");
    w.begin_object();
    w.field_bool("tracking", r.memory_tracking);
    w.field_int("samples", r.memory_samples);
    w.field_int("series_stride", r.memory_stride);
    w.field_int("peak_live_bytes", r.peak_live);
    w.field_int("peak_retained_bytes", r.peak_retained);
    let last = r.last_memory.unwrap_or_default();
    w.field_int("last_live_bytes", last.live_bytes);
    w.field_int("last_retained_bytes", last.retained_bytes);
    w.field_int("peak_texture_bytes", r.peak_texture);
    w.field_int("last_texture_bytes", last.texture_bytes);
    // What holds the memory: last and peak bytes of each holder.
    w.key("by_holder");
    w.begin_array();
    for (index, name) in crate::scene::GPU_MEMORY_KIND_NAMES.iter().enumerate() {
        let now = last.by_kind.get(index).copied().unwrap_or_default();
        let peak = r.peak_by_kind.get(index).copied().unwrap_or_default();
        if now == 0 && peak == 0 {
            continue;
        }
        w.begin_object();
        w.field_str("holder", name);
        w.field_int("last_bytes", now);
        w.field_int("peak_bytes", peak);
        w.end_object();
    }
    w.end_array();
    w.key("os");
    w.begin_object();
    w.field_opt_str(
        "status",
        r.last_memory.map(|m| m.os_status).filter(|v| !v.is_empty()),
    );
    w.field_opt_str("note", r.memory_note.as_deref());
    bytes_or_null(w, "last_usage_bytes", last.os_usage_bytes);
    bytes_or_null(w, "budget_bytes", last.os_budget_bytes);
    bytes_or_null(w, "peak_usage_bytes", r.peak_os_usage);
    w.field_opt_num("peak_usage_share", r.peak_os_share.map(|(share, _)| share));
    bytes_or_null(
        w,
        "budget_at_peak_bytes",
        r.peak_os_share.map(|(_, budget)| budget),
    );
    w.field_int("over_budget_frames", r.over_budget_frames);
    w.end_object();
    w.field_opt_str("budget_state", r.budget_state);
    w.key("transitions");
    w.begin_array();
    for (at, from, to) in &r.transitions {
        w.begin_object();
        w.field_num("t_ms", ms(*at));
        w.field_str("from", from);
        w.field_str("to", to);
        w.end_object();
    }
    w.end_array();
    w.field_int("transitions_dropped", r.transitions_dropped);
    let growth = gpu::retained_growth(&r.series);
    w.key("retained_growth");
    match growth {
        Some((first, last)) => {
            w.begin_object();
            w.field_int("first_quarter_min_bytes", first);
            w.field_int("last_quarter_min_bytes", last);
            w.end_object();
        }
        None => w.null(),
    }
    // [t_ms, live, retained, pending, os_usage|null]; compact keeps 32.
    w.key("series");
    w.begin_array();
    let keep = if max_events.is_some() { 32 } else { usize::MAX };
    let step = r.series.len().div_ceil(keep).max(1);
    for point in r.series.iter().step_by(step) {
        w.begin_array();
        w.number(ms(point.at));
        w.integer(point.live);
        w.integer(point.retained);
        w.integer(point.pending);
        match point.os_usage {
            Some(v) => w.integer(v),
            None => w.null(),
        }
        w.end_array();
    }
    w.end_array();
    w.end_object();

    // Pipeline creation.
    w.key("pipelines");
    w.begin_object();
    w.field_int("count", r.pipelines_total);
    w.field_num("total_ms", r.pipelines_total_ms);
    w.field_opt_num("max_ms", r.pipelines_max.as_ref().map(|(_, m)| *m));
    w.field_opt_str(
        "max_name",
        r.pipelines_max.as_ref().map(|(n, _)| n.as_str()),
    );
    w.key("items");
    w.begin_array();
    let keep = max_events.map_or(r.pipelines.len(), |m| m.min(16));
    for p in r.pipelines.iter().take(keep) {
        w.begin_object();
        w.field_num("t_ms", ms(p.at));
        w.field_str("name", &p.name);
        w.field_str("context", p.context);
        w.field_num("shader_ms", p.shader_ms);
        w.field_num("pipeline_ms", p.pipeline_ms);
        w.field_num("total_ms", p.shader_ms + p.pipeline_ms);
        w.end_object();
    }
    w.end_array();
    w.field_int("dropped", r.pipelines_total.saturating_sub(keep as u64));
    // The cache kept between runs: `stored` null on a device without one.
    w.key("cache");
    w.begin_object();
    w.field_opt_str("stored", r.pipeline_cache_stored.map(|(state, _)| state));
    w.field_int(
        "stored_bytes",
        r.pipeline_cache_stored.map_or(0, |(_, bytes)| bytes),
    );
    w.field_int("saves", r.pipeline_cache_saves);
    w.field_int("saved_bytes", r.pipeline_cache_saved_bytes);
    w.field_num("collect_max_ms", r.pipeline_cache_collect_max_ms);
    w.end_object();
    w.end_object();

    // Surface.
    w.key("surface");
    w.begin_object();
    match &r.surface {
        Some(surface) => {
            w.field_str("format", &surface.format);
            w.field_str("present_mode", &surface.present_mode);
            w.field_str("alpha_mode", &surface.alpha_mode);
            w.field_int(
                "desired_maximum_frame_latency",
                u64::from(surface.desired_maximum_frame_latency),
            );
            w.field_int(
                "max_frames_in_flight",
                u64::from(surface.max_frames_in_flight),
            );
            w.key("present_modes_available");
            w.begin_array();
            for mode in &surface.present_modes_available {
                w.string(mode);
            }
            w.end_array();
        }
        None => {
            w.field_opt_str("format", None);
        }
    }
    w.key("reconfigures");
    w.begin_object();
    w.field_int("total", r.reconfigures_total());
    w.key("by_reason");
    w.begin_object();
    for (reason, count) in &r.reconfigures {
        w.field_int(reason, *count);
    }
    w.end_object();
    w.field_int("max_per_second", r.reconfigure_max_per_second);
    w.key("recent");
    w.begin_array();
    let skip = max_events.map_or(0, |m| r.reconfigure_recent.len().saturating_sub(m.min(16)));
    for (at, reason) in r.reconfigure_recent.iter().skip(skip) {
        w.begin_object();
        w.field_num("t_ms", ms(*at));
        w.field_str("reason", reason);
        w.end_object();
    }
    w.end_array();
    w.end_object();
    w.end_object();

    // Device events and recovery generations.
    w.key("device");
    w.begin_object();
    w.key("events");
    w.begin_object();
    for kind in GpuDeviceEventKind::ALL {
        w.field_int(kind.as_str(), r.device_count(kind));
    }
    w.end_object();
    w.key("recent");
    w.begin_array();
    for event in &r.device_events {
        w.begin_object();
        w.field_num("t_ms", ms(event.at));
        w.field_str("kind", event.kind.as_str());
        w.field_int("generation", event.generation);
        w.field_str("message", &event.message);
        w.end_object();
    }
    w.end_array();
    w.field_int("dropped", r.device_events_dropped);
    w.key("generations");
    w.begin_array();
    for (at, generation) in &r.generations {
        w.begin_object();
        w.field_num("t_ms", ms(*at));
        w.field_int("generation", *generation);
        w.end_object();
    }
    w.end_array();
    w.end_object();

    w.end_object();
}

fn page_name(s: &Store, page: Option<usize>) -> Option<&str> {
    page.and_then(|p| s.pages.get(p)).map(|p| p.id.as_str())
}

/// Serializes the store. `max_events` keeps only the newest raw events and
/// slow frames (the totals still count everything).
pub(crate) fn render(s: &Store, pretty: bool, max_events: Option<usize>) -> String {
    render_with(
        s,
        pretty,
        max_events,
        super::evidence::EVIDENCE_CONTEXT_EVENTS,
    )
}

/// Compact document of at most `max_bytes` when possible. Trims,
/// in order: raw events (`max_events`, a quarter of it, none), then the
/// evidence context windows (5, none). The evidence click records are never
/// trimmed, so the result can still exceed `max_bytes`.
pub(crate) fn render_within(s: &Store, max_events: Option<usize>, max_bytes: usize) -> String {
    use super::evidence::EVIDENCE_CONTEXT_EVENTS;
    let first = max_events.unwrap_or(s.events.len());
    let attempts = [
        (first, EVIDENCE_CONTEXT_EVENTS),
        (first / 4, EVIDENCE_CONTEXT_EVENTS),
        (0, EVIDENCE_CONTEXT_EVENTS),
        (0, 5),
    ];
    for (events, context) in attempts {
        let text = render_with(s, false, Some(events), context);
        if text.len() <= max_bytes {
            return text;
        }
    }
    render_with(s, false, Some(0), 0)
}

/// [`render`] keeping only the newest `context_limit` context events of each
/// evidence entry.
fn render_with(s: &Store, pretty: bool, max_events: Option<usize>, context_limit: usize) -> String {
    let now = Instant::now();
    let end = s.finished.as_ref().map_or(now, |(at, _)| *at);
    let mut w = JsonWriter::new(pretty);
    w.begin_object();
    w.field_str("schema", TELEMETRY_SCHEMA);

    // Session.
    w.key("session");
    w.begin_object();
    w.field_str("id", &s.session_id);
    w.field_str("app", &s.app);
    w.field_str("version", &s.version);
    w.field_opt_str("git_commit", s.git_commit.as_deref());
    w.field_str("runtime", &s.runtime);
    w.field_str("platform", &s.platform);
    w.field_int("started_unix_ms", s.started_unix_ms);
    // When the measurements were last reset, and how many times.
    w.field_num("measured_since_ms", ms(s.measured_since));
    w.field_int("resets", s.resets);
    w.field_num("duration_ms", ms(end.saturating_duration_since(s.started)));
    w.field_opt_str("ended_reason", s.finished.as_ref().map(|(_, r)| r.as_str()));
    w.key("window");
    w.begin_object();
    w.field_int("width_px", u64::from(s.window[0]));
    w.field_int("height_px", u64::from(s.window[1]));
    w.field_num("scale_factor", f64::from(s.scale_factor));
    w.field_int("resizes", s.resizes);
    w.end_object();
    w.key("ui");
    w.begin_object();
    w.field_num("text_scale", f64::from(s.text_scale));
    w.field_str("density", &s.density);
    w.key("dark");
    match s.dark {
        Some(dark) => w.boolean(dark),
        None => w.null(),
    }
    w.end_object();
    w.key("gpu");
    match &s.gpu {
        Some(gpu) => {
            w.begin_object();
            w.field_str("adapter", &gpu.adapter);
            w.field_int("vendor_id", u64::from(gpu.vendor_id));
            w.field_int("device_id", u64::from(gpu.device_id));
            w.field_str("backend", &gpu.backend);
            w.field_str("device_type", &gpu.device_type);
            w.field_str("driver", &gpu.driver);
            w.field_str("class", &gpu.class);
            // Short adapter limits and the features in use.
            w.key("limits");
            w.begin_object();
            for (name, value) in &gpu.limits {
                w.field_int(name, *value);
            }
            w.end_object();
            w.key("adapter_features");
            w.begin_array();
            for feature in &gpu.adapter_features {
                w.string(feature);
            }
            w.end_array();
            w.key("features");
            w.begin_array();
            for feature in &gpu.features {
                w.string(feature);
            }
            w.end_array();
            w.key("refuses");
            w.begin_array();
            for refusal in &gpu.refuses {
                w.string(refusal);
            }
            w.end_array();
            w.end_object();
        }
        None => w.null(),
    }
    w.end_object();

    // Startup milestones.
    w.key("lifecycle_ms");
    w.begin_object();
    for milestone in Milestone::ALL {
        w.field_opt_num(
            milestone.as_str(),
            s.milestones
                .get(milestone.index())
                .copied()
                .flatten()
                .map(ms),
        );
    }
    w.end_object();

    // Totals.
    let slow_total: u64 = s.slow_by_cause.iter().sum();
    let kept_events = max_events.map_or(s.events.len(), |m| m.min(s.events.len()));
    w.key("totals");
    w.begin_object();
    w.field_int("events_recorded", s.next_seq.saturating_sub(1));
    w.field_int("events_stored", s.events.len() as u64);
    w.field_int("events_dropped", s.dropped);
    w.field_int("events_exported", kept_events as u64);
    w.field_int("event_capacity", s.capacity as u64);
    w.field_int("frames", s.frames);
    w.field_int("frames_aborted", s.frames_aborted);
    w.field_int("slow_frames", slow_total);
    w.field_int("pointer_moves", s.pointer_moves);
    w.field_num("pointer_distance_dp", s.pointer_distance);
    w.field_int("hover_spans", s.hover_spans);
    w.field_int("issues", s.issue_counts.iter().map(|c| c.3).sum());
    w.field_int(
        "navigations",
        s.navigation.len() as u64 + s.navigation_dropped,
    );
    w.end_object();

    // Frames.
    w.key("frames");
    w.begin_object();
    samples(&mut w, "cpu_ms", &s.cpu);
    samples(&mut w, "reactive_ms", &s.reactive);
    samples(&mut w, "gpu_ms", &s.gpu_ms);
    w.key("histogram_ms");
    w.begin_object();
    w.key("upper_bounds");
    w.begin_array();
    for bound in FRAME_BUCKETS_MS {
        w.number(bound);
    }
    w.end_array();
    w.key("counts");
    w.begin_array();
    for count in s.frame_histogram {
        w.integer(count);
    }
    w.end_array();
    w.end_object();
    causes(&mut w, "by_cause", &s.frames_by_cause);
    causes(&mut w, "slow_by_cause", &s.slow_by_cause);
    w.field_num("slow_threshold_ms", super::SLOW_FRAME_MS);
    w.key("slow");
    w.begin_array();
    let skip_slow = max_events.map_or(0, |m| s.slow.len().saturating_sub(m));
    for frame in s.slow.iter().skip(skip_slow) {
        w.begin_object();
        w.field_num("t_ms", ms(frame.at));
        w.field_opt_str("page", page_name(s, frame.page));
        w.field_num("cpu_ms", frame.cpu_ms);
        w.field_num("interval_ms", frame.interval_ms);
        w.field_str("cause", frame.cause.as_str());
        w.field_int("layout_solves", frame.layout_solves);
        w.field_int("nodes_laid_out", frame.nodes_laid_out);
        w.field_int("nodes_painted", frame.nodes_painted);
        w.field_int("widgets_repainted", frame.widgets_repainted);
        w.field_int("widgets_reused", frame.widgets_reused);
        w.field_int("widgets_culled", frame.widgets_culled);
        w.field_int("text_bytes", frame.text_bytes);
        // Renderer work and GPU time of the same frame.
        w.field_int("frame", frame.frame);
        w.field_opt_str("path", frame.render.map(|r| r.path.as_str()));
        if let Some(render) = frame.render {
            w.field_int("draw_passes", render.passes);
            w.field_int("batches", render.batches);
            w.field_int("instances", render.instances);
            w.field_int("upload_bytes", render.upload_bytes);
        }
        w.field_opt_num("gpu_ms", frame.gpu_ms);
        w.end_object();
    }
    w.end_array();
    w.field_int("slow_dropped", s.slow_dropped + skip_slow as u64);
    // Rules version 3: `cpu_ms` excludes the swapchain waits below.
    samples(&mut w, "frame_interval_ms", &s.interval);
    samples(&mut w, "acquire_wait_ms", &s.acquire_wait);
    samples(&mut w, "present_wait_ms", &s.present_wait);
    w.field_int("frames_unchanged", s.frames_unchanged);
    w.end_object();

    // Paint work of the measured frames, process-wide.
    w.key("paint");
    w.begin_object();
    w.field_int("widgets_culled", s.paint_culled);
    w.field_int("widgets_repainted", s.paint_repainted);
    w.field_int("widgets_reused", s.paint_reused);
    repaint_reasons(&mut w, s.paint_repaint);
    w.end_object();

    samples(&mut w, "latency_ms", &s.latency);
    samples(&mut w, "latency_until_frame_ms", &s.latency_until_frame);
    samples(&mut w, "latency_in_frame_ms", &s.latency_in_frame);

    timers(&mut w, s, now);
    executors(&mut w);
    caches(&mut w);
    images(&mut w);

    gpu_section(&mut w, s, max_events);

    // Usability.
    let sum = |f: fn(&super::PageStats) -> u64| s.pages.iter().map(f).sum::<u64>();
    let pointer = sum(|p| p.pointer_events);
    let keyboard = sum(|p| p.keyboard_events);
    let input = (pointer + keyboard) as f64;
    let visited: Vec<&str> = s
        .pages
        .iter()
        .filter(|p| p.visits > 0 && p.id != "_")
        .map(|p| p.id.as_str())
        .collect();
    let never: Vec<&str> = s
        .known_pages
        .iter()
        .map(String::as_str)
        .filter(|k| !visited.contains(k))
        .collect();
    w.key("usability");
    w.begin_object();
    w.field_int("pointer_events", pointer);
    w.field_int("keyboard_events", keyboard);
    w.field_opt_num(
        "pointer_share",
        (input > 0.0).then(|| pointer as f64 / input),
    );
    w.field_opt_num(
        "keyboard_share",
        (input > 0.0).then(|| keyboard as f64 / input),
    );
    w.field_int("clicks", sum(|p| p.clicks));
    w.field_int("dead_clicks", sum(|p| p.dead_clicks));
    w.field_int("rage_clicks", sum(|p| p.rage_clicks));
    w.field_int("disabled_clicks", sum(|p| p.disabled_clicks));
    w.field_int("hover_without_click", sum(|p| p.hover_without_click));
    w.field_int("tab_presses", sum(|p| p.tab_presses));
    w.field_int("focus_changes", sum(|p| p.focus_changes));
    w.field_int("assistive_actions", sum(|p| p.assistive_actions));
    w.field_num(
        "scroll_distance_dp",
        s.pages.iter().map(|p| p.scroll_distance).sum(),
    );
    w.field_int("pages_known", s.known_pages.len() as u64);
    w.field_int("pages_visited", visited.len() as u64);
    w.key("pages_never_visited");
    w.begin_array();
    for page in &never {
        w.string(page);
    }
    w.end_array();
    w.end_object();

    // Pages.
    w.key("pages");
    w.begin_array();
    for (index, page) in s.pages.iter().enumerate() {
        let dwell = page_dwell(s, index, end);
        let solves_per_frame =
            (page.layout_frames > 0).then(|| page.layout_solves as f64 / page.layout_frames as f64);
        w.begin_object();
        w.field_str("id", &page.id);
        w.field_int("visits", page.visits);
        w.field_num("dwell_ms", ms(dwell));
        w.field_int("frames", page.frames);
        causes(&mut w, "frames_by_cause", &page.frames_by_cause);
        w.field_int("slow_frames", page.slow_frames);
        w.field_int("rest_frames", page.rest_frames);
        w.field_int("rest_frames_visible", page.rest_frames_visible);
        w.field_int("rest_frames_idle", page.rest_frames_idle);
        w.key("rest_owners");
        w.begin_array();
        for (owner, idle, visible) in &page.rest_owners {
            w.begin_object();
            w.field_str("owner", owner);
            w.field_int("idle", *idle);
            w.field_int("visible", *visible);
            w.end_object();
        }
        w.end_array();
        w.field_int("rest_owners_dropped", page.rest_owners_dropped);
        // Filled while a recording of component times is on.
        let mut slow: Vec<&super::samples::SlowComponent> = page.slow_components.iter().collect();
        slow.sort_by_key(|component| std::cmp::Reverse(component.own));
        w.key("slow_components");
        w.begin_array();
        for component in slow {
            w.begin_object();
            w.field_str("component", component.component);
            w.field_str("at", &component.at);
            w.field_str("phase", component.phase);
            w.field_int("frames", component.frames);
            w.field_num("own_ms", ms(component.own));
            w.field_num("slowest_ms", ms(component.slowest));
            w.end_object();
        }
        w.end_array();
        w.field_int("slow_components_dropped", page.slow_components_dropped);
        w.field_int(
            "hover_frames_without_paint",
            page.hover_frames_without_paint,
        );
        samples(&mut w, "cpu_ms", &page.cpu);
        samples(&mut w, "reactive_ms", &page.reactive);
        samples(&mut w, "latency_ms", &page.latency);
        w.key("layout");
        w.begin_object();
        w.field_int("frames_with_layout", page.layout_frames);
        w.field_int("solves", page.layout_solves);
        w.field_opt_num("solves_per_layout_frame", solves_per_frame);
        w.field_int("max_solves_in_frame", page.max_solves);
        w.field_int("nodes_laid_out", page.nodes_laid_out);
        w.field_int("nodes_painted", page.nodes_painted);
        w.end_object();
        w.key("paint");
        w.begin_object();
        w.field_int("widgets_repainted", page.widgets_repainted);
        w.field_int("widgets_reused", page.widgets_reused);
        w.field_int("widgets_culled", page.widgets_culled);
        repaint_reasons(&mut w, page.repaint);
        w.field_int("text_bytes", page.text_bytes);
        w.end_object();
        page_gpu(&mut w, &page.render);
        w.key("input");
        w.begin_object();
        w.field_int("pointer_events", page.pointer_events);
        w.field_int("keyboard_events", page.keyboard_events);
        w.field_int("clicks", page.clicks);
        w.field_int("dead_clicks", page.dead_clicks);
        w.field_int("rage_clicks", page.rage_clicks);
        w.field_int("disabled_clicks", page.disabled_clicks);
        w.field_int("hover_without_click", page.hover_without_click);
        w.field_int("wheel_events", page.wheel_events);
        w.field_num("scroll_distance_dp", page.scroll_distance);
        w.field_int("tab_presses", page.tab_presses);
        w.field_int("focus_changes", page.focus_changes);
        w.field_int("distinct_focus_targets", page.focus_targets.len() as u64);
        w.field_int("assistive_actions", page.assistive_actions);
        w.end_object();
        w.end_object();
    }
    w.end_array();

    // Navigation path.
    w.key("navigation");
    w.begin_array();
    for (at, page) in &s.navigation {
        w.begin_object();
        w.field_num("t_ms", ms(*at));
        w.field_opt_str("page", page_name(s, Some(*page)));
        w.end_object();
    }
    w.end_array();

    // Warnings and errors.
    w.key("issues");
    w.begin_object();
    w.key("counts");
    w.begin_array();
    for (code, severity, area, count) in &s.issue_counts {
        w.begin_object();
        w.field_str("code", code);
        w.field_str("severity", severity.as_str());
        w.field_str("area", area.as_str());
        w.field_int("count", *count);
        w.end_object();
    }
    w.end_array();
    w.key("recent");
    w.begin_array();
    for issue in &s.issues {
        w.begin_object();
        w.field_num("t_ms", ms(issue.at));
        w.field_str("severity", issue.severity.as_str());
        w.field_str("area", issue.area.as_str());
        w.field_str("code", issue.code);
        w.field_str("message", &issue.message);
        w.field_opt_str("page", page_name(s, issue.page));
        w.end_object();
    }
    w.end_array();
    w.field_int("dropped", s.issues_dropped);
    w.end_object();

    // Raw events (newest `max_events` when limited).
    w.key("events");
    w.begin_array();
    for item in s.events.iter().skip(s.events.len() - kept_events) {
        event(&mut w, s, item);
    }
    w.end_array();

    // Full records of dead clicks and rage bursts (never trimmed).
    super::evidence::write(&mut w, s, context_limit);

    // Derived improvement plan.
    w.key("planning");
    w.begin_object();
    w.field_int("rules_version", planning::RULES_VERSION);
    w.key("findings");
    w.begin_array();
    for finding in planning::findings(s, now) {
        w.begin_object();
        w.field_str("id", &finding.id);
        w.field_str("severity", finding.severity.as_str());
        w.field_str("area", finding.area.as_str());
        w.field_opt_str("page", finding.page.as_deref());
        w.field_str("metric", &finding.metric);
        w.field_num("value", finding.value);
        w.field_num("threshold", finding.threshold);
        w.field_str("suggestion", &finding.suggestion);
        w.end_object();
    }
    w.end_array();
    w.end_object();

    w.end_object();
    w.finish()
}

/// One raw event object (also used inline by the `evidence` section).
pub(crate) fn event(w: &mut JsonWriter, s: &Store, event: &super::TelemetryEvent) {
    w.begin_object();
    w.field_int("seq", event.seq);
    w.field_num("t_ms", ms(event.at));
    w.field_str("kind", event.kind.as_str());
    match event.kind {
        InputKind::PointerDown { button } | InputKind::PointerUp { button } => {
            w.field_int("button", u64::from(button));
        }
        InputKind::Key(category) => w.field_str("key_category", category.as_str()),
        InputKind::ImeCommit { chars } => w.field_int("chars", u64::from(chars)),
        InputKind::FocusChange { by_keyboard } => w.field_bool("by_keyboard", by_keyboard),
        InputKind::Feedback { kind } => w.field_str("feedback", kind.name()),
        InputKind::Wheel | InputKind::AccessibilityAction | InputKind::Hover => {}
    }
    w.field_opt_str("page", page_name(s, event.page));
    w.key("target");
    match &event.target {
        Some(target) => {
            w.begin_object();
            w.field_int("id", target.id);
            w.field_str("type", target.type_name);
            let role = target.role.map(|r| r.short());
            w.field_opt_str("role", role);
            w.field_opt_str("label", target.label.as_deref());
            w.field_bool("disabled", target.disabled);
            w.field_bool("focusable", target.focusable);
            // Added after the old fields. `tag` is the test tag of the
            // node (null when none); `path` is the selector that finds the node.
            w.field_opt_str("tag", target.tag.as_deref());
            w.field_opt_str("path", target.path.as_deref());
            w.end_object();
        }
        None => w.null(),
    }
    w.field_bool("handled", event.handled);
    w.field_bool("frame", event.frame);
    w.field_opt_num("latency_ms", event.latency_ms.map(f64::from));
    if let Some(value) = event.value_ms {
        w.field_num("dwell_ms", f64::from(value));
    }
    if event.kind == InputKind::Wheel {
        w.field_num("distance_dp", f64::from(event.distance_dp));
    }
    if event.dead_click {
        w.field_bool("dead_click", true);
    }
    if event.rage_click {
        w.field_bool("rage_click", true);
    }
    if event.disabled_click {
        w.field_bool("disabled_click", true);
    }
    w.end_object();
}

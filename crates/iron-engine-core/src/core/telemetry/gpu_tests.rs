//! GPU and wgpu-level aggregates and the rules of version 4.
use super::tests::validator;
use super::*;

fn stats(passes: usize, instances: usize, upload: u64) -> crate::scene::CompositionStats {
    crate::scene::CompositionStats {
        draw_passes: passes,
        primitive_batches: 1,
        text_batches: 1,
        primitive_instances: instances,
        glyph_instances: instances,
        primitive_upload_bytes: upload,
        ..Default::default()
    }
}

/// One frame of `path` with renderer counters and an optional GPU tag.
fn gpu_frame(
    t: &TelemetryRecorder,
    path: RenderPath,
    s: &crate::scene::CompositionStats,
    tag: Option<u64>,
    cpu_ms: u64,
) {
    let start = Instant::now();
    t.frame_begin_at(None, start);
    t.frame_render(path, s, tag);
    t.frame_end_at(None, start + Duration::from_millis(cpu_ms));
}

/// One flat frame that starts `after` from now.
fn gpu_frame_after(t: &TelemetryRecorder, s: &crate::scene::CompositionStats, after: Duration) {
    let start = Instant::now() + after;
    t.frame_begin_at(None, start);
    t.frame_render(RenderPath::Flat, s, None);
    t.frame_end_at(None, start + Duration::from_millis(1));
}

fn finding(t: &TelemetryRecorder, id: &str) -> Option<Finding> {
    t.findings().into_iter().find(|f| f.id == id)
}

#[test]
fn renderer_work_is_aggregated_per_frame_page_and_path() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("a");
    gpu_frame(&t, RenderPath::Flat, &stats(4, 10, 1_000), None, 1);
    gpu_frame(&t, RenderPath::Ordered, &stats(2, 5, 500), None, 1);
    // A frame without renderer counters (headless scene build) adds nothing.
    t.frame_begin(None);
    t.frame_end(None);
    let (totals, frames, by_path, page) = t
        .with(|s| {
            (
                s.render.totals,
                s.render.frames,
                s.render.frames_by_path,
                (s.pages[0].render.frames, s.pages[0].render.upload.count),
            )
        })
        .unwrap_or(([0; 37], 0, [0, 0], (0, 0)));
    assert_eq!(frames, 2);
    assert_eq!(by_path, [1, 1]);
    assert_eq!(page, (2, 2));
    assert_eq!(totals[gpu::W_PASSES], 6);
    assert_eq!(totals[gpu::W_PRIMITIVE_INSTANCES], 15);
    assert_eq!(totals[gpu::W_UPLOAD], 1_500);
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"frames_flat\": 1"));
    assert!(json.contains("\"draw_passes\": 6"));
    assert!(json.contains("\"upload_bytes_light\": {"));
    assert!(json.contains("\"supported\": null"));
}

#[test]
fn late_gpu_results_are_attributed_to_the_frame_that_encoded_them() {
    let t = TelemetryRecorder::new("test", "0");
    t.set_gpu_timing(true, "timestamp_query", None);
    t.record_navigation("a");
    // Frame 1 on page a: slow on the CPU too (20 ms), tag 10.
    gpu_frame(&t, RenderPath::Ordered, &stats(3, 8, 64), Some(10), 20);
    t.record_navigation("b");
    // Frames 2 and 3 on page b, tags 11 and 12; frame 4 not measured.
    gpu_frame(&t, RenderPath::Flat, &stats(2, 4, 32), Some(11), 1);
    gpu_frame(&t, RenderPath::Flat, &stats(2, 4, 32), Some(12), 1);
    gpu_frame(&t, RenderPath::Flat, &stats(2, 4, 32), None, 1);
    // Results arrive frames later and out of order; one tag is unknown.
    t.gpu_timings([(12, 1.5), (10, 20.0), (99, 3.0), (11, 2.5)]);
    let (a, b, slow_gpu, unattributed, with_gpu) = t
        .with(|s| {
            (
                (s.pages[0].render.gpu_ms.count, s.pages[0].render.gpu_ms.max),
                (s.pages[1].render.gpu_ms.count, s.pages[1].render.gpu_ms.max),
                s.render
                    .slow
                    .iter()
                    .map(|f| (f.frame.frame, f.frame.page, f.gpu_ms))
                    .collect::<Vec<_>>(),
                s.render.gpu_unattributed,
                s.render.frames_with_gpu,
            )
        })
        .unwrap_or_default();
    assert_eq!(a, (1, 20.0));
    assert_eq!(b, (2, 2.5));
    assert_eq!(slow_gpu, vec![(1, Some(0), 20.0)]);
    assert_eq!(unattributed, 1);
    assert_eq!(with_gpu, 3);
    // The CPU-slow frame got its GPU time and its renderer work.
    let slow = t.with(|s| {
        s.slow
            .front()
            .map(|f| (f.frame, f.gpu_ms, f.render.map(|r| r.passes)))
    });
    assert_eq!(slow.flatten(), Some((1, Some(20.0), Some(3))));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"frames_with_gpu_time\": 3"));
    assert!(json.contains("\"coverage\": 0.75"));
    assert!(json.contains("\"unattributed\": 1"));
    assert!(json.contains("\"gpu_ms\": 20"));
    // A second result for a tag already attributed is unattributed.
    t.gpu_timings([(10, 4.0)]);
    assert_eq!(t.with(|s| s.render.gpu_unattributed), Some(2));
    assert_eq!(t.gpu_coverage(), (4, 3));
}

#[test]
fn frames_whose_gpu_result_never_arrives_are_bounded_and_counted() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("a");
    for tag in 0..(gpu::PENDING_GPU_CAPACITY as u64 + 6) {
        gpu_frame(&t, RenderPath::Flat, &stats(1, 1, 1), Some(tag), 1);
    }
    let (pending, missing) = t
        .with(|s| (s.render.pending.len(), s.render.gpu_missing))
        .unwrap_or_default();
    assert_eq!(pending, gpu::PENDING_GPU_CAPACITY);
    assert_eq!(missing, 6);
    // The evicted frames' results are no longer attributable.
    t.gpu_timings([(0, 1.0), (69, 1.0)]);
    assert_eq!(
        t.with(|s| (s.render.gpu_unattributed, s.render.frames_with_gpu)),
        Some((1, 1))
    );
}

#[test]
fn gpu_time_p95_rule_warns_at_half_a_frame_and_is_critical_at_a_frame() {
    let t = TelemetryRecorder::new("test", "0");
    t.set_gpu_timing(true, "timestamp_query", None);
    for (index, (page, ms)) in [("leve", 2.0), ("medio", 10.0), ("pesado", 20.0)]
        .into_iter()
        .enumerate()
    {
        t.record_navigation(page);
        for i in 0..10u64 {
            let tag = i + 100 * index as u64;
            gpu_frame(&t, RenderPath::Ordered, &stats(1, 1, 1), Some(tag), 1);
            t.gpu_timings([(tag, ms)]);
        }
    }
    assert!(finding(&t, "perf.gpu_time_p95:leve").is_none());
    let warn = finding(&t, "perf.gpu_time_p95:medio");
    assert_eq!(
        warn.map(|f| (f.severity, f.threshold)),
        Some((Severity::Warn, 8.0))
    );
    let critical = finding(&t, "perf.gpu_time_p95:pesado");
    assert_eq!(
        critical.map(|f| (f.severity, f.threshold)),
        Some((Severity::Critical, 16.0))
    );
    // GPU-slow frames are listed one by one with their work.
    assert_eq!(t.with(|s| s.render.slow.len()), Some(10));
    // Nine samples are not judged.
    let few = TelemetryRecorder::new("test", "0");
    few.record_navigation("p");
    for tag in 0..9 {
        gpu_frame(&few, RenderPath::Flat, &stats(1, 1, 1), Some(tag), 1);
        few.gpu_timings([(tag, 30.0)]);
    }
    assert!(finding(&few, "perf.gpu_time_p95:p").is_none());
}

#[test]
fn upload_rule_looks_only_at_input_and_rest_frames() {
    let mib = 1024 * 1024;
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let later = Duration::from_millis(1_100);
    // Startup and theme frames may upload a lot: not judged.
    gpu_frame(&t, RenderPath::Flat, &stats(1, 1, 8 * mib), None, 1);
    for _ in 0..5 {
        t.note_cause(FrameCause::Theme);
        gpu_frame_after(&t, &stats(1, 1, 8 * mib), later);
    }
    // Nor is what a page sends while it opens, even with the pointer over it.
    for _ in 0..6 {
        t.pointer_moved([1.0, 1.0], true);
        gpu_frame(&t, RenderPath::Flat, &stats(1, 1, 8 * mib), None, 1);
    }
    assert!(finding(&t, "perf.upload_bytes_p95:p").is_none());
    // Five hover frames of 2 MiB: warn (above 1 MiB, below 4 MiB).
    for _ in 0..5 {
        t.pointer_moved([1.0, 1.0], true);
        gpu_frame_after(&t, &stats(1, 1, 2 * mib), later);
    }
    let warn = finding(&t, "perf.upload_bytes_p95:p");
    assert_eq!(warn.map(|f| f.severity), Some(Severity::Warn));
    for _ in 0..20 {
        t.pointer_moved([1.0, 1.0], true);
        gpu_frame_after(&t, &stats(1, 1, 5 * mib), later);
    }
    let critical = finding(&t, "perf.upload_bytes_p95:p");
    assert_eq!(critical.map(|f| f.severity), Some(Severity::Critical));
}

#[test]
fn vector_geometry_sent_again_counts_as_an_upload() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("chart");
    gpu_frame(&t, RenderPath::Flat, &stats(1, 1, 0), None, 1);
    let vectors = crate::scene::CompositionStats {
        vector_upload_bytes: 2 * 1024 * 1024,
        ..Default::default()
    };
    for _ in 0..5 {
        t.pointer_moved([1.0, 1.0], true);
        gpu_frame_after(&t, &vectors, Duration::from_millis(1_100));
    }
    let warn = finding(&t, "perf.upload_bytes_p95:chart");
    assert_eq!(warn.map(|f| f.severity), Some(Severity::Warn));
}

#[test]
fn atlas_resets_and_dropped_glyphs_are_per_frame_deltas_per_atlas() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let atlas = |resets, dropped| crate::scene::CompositionStats {
        glyph_atlas_resets: resets,
        glyph_atlas_dropped: dropped,
        ..Default::default()
    };
    // The flat atlas starts at zero and stays clean.
    gpu_frame(&t, RenderPath::Flat, &atlas(0, 0), None, 1);
    gpu_frame(&t, RenderPath::Flat, &atlas(0, 0), None, 1);
    assert!(finding(&t, "perf.glyph_atlas_resets").is_none());
    // The ordered atlas reports cumulative counters: 2 resets, then 3.
    gpu_frame(&t, RenderPath::Ordered, &atlas(2, 0), None, 1);
    gpu_frame(&t, RenderPath::Ordered, &atlas(3, 0), None, 1);
    // Back on the flat path: its own baseline, no new reset.
    gpu_frame(&t, RenderPath::Flat, &atlas(0, 0), None, 1);
    let resets = finding(&t, "perf.glyph_atlas_resets");
    assert_eq!(
        resets.map(|f| (f.severity, f.value)),
        Some((Severity::Warn, 3.0))
    );
    assert!(finding(&t, "perf.glyph_atlas_dropped").is_none());
    gpu_frame(&t, RenderPath::Ordered, &atlas(3, 7), None, 1);
    let dropped = finding(&t, "perf.glyph_atlas_dropped");
    assert_eq!(
        dropped.map(|f| (f.severity, f.value)),
        Some((Severity::Critical, 7.0))
    );
}

#[test]
fn blur_pool_miss_rate_needs_enough_lookups() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let blur = |hits, misses| crate::scene::CompositionStats {
        blur_pool_hits: hits,
        blur_pool_misses: misses,
        ..Default::default()
    };
    gpu_frame(&t, RenderPath::Ordered, &blur(1, 9), None, 1);
    assert!(finding(&t, "perf.blur_pool_miss_rate").is_none());
    gpu_frame(&t, RenderPath::Ordered, &blur(2, 8), None, 1);
    let rate = finding(&t, "perf.blur_pool_miss_rate");
    assert_eq!(
        rate.map(|f| (f.severity, f.value)),
        Some((Severity::Warn, 0.85))
    );
    let fine = TelemetryRecorder::new("test", "0");
    fine.record_navigation("p");
    gpu_frame(&fine, RenderPath::Ordered, &blur(30, 10), None, 1);
    assert!(finding(&fine, "perf.blur_pool_miss_rate").is_none());
}

fn memory(retained: u64) -> TelemetryGpuMemory {
    TelemetryGpuMemory {
        tracking: true,
        live_bytes: retained + 1024,
        retained_bytes: retained,
        os_status: "disabled",
        ..Default::default()
    }
}

fn memory_frame(t: &TelemetryRecorder, m: TelemetryGpuMemory) {
    t.frame_begin(None);
    t.frame_gpu_memory(m);
    t.frame_end(None);
}

#[test]
fn retained_memory_that_only_grows_is_a_leak_suspicion_and_a_step_is_not() {
    let mib = 1024 * 1024;
    // A step: the effect executor appears once and stays.
    let step = TelemetryRecorder::new("test", "0");
    for i in 0..64u64 {
        memory_frame(&step, memory(if i < 10 { 20 * mib } else { 60 * mib }));
    }
    assert!(finding(&step, "stability.gpu_memory_growth").is_none());
    // Growth without release: 1 MiB more every frame, with small dips.
    let leak = TelemetryRecorder::new("test", "0");
    for i in 0..64u64 {
        let dip = if i % 4 == 3 { mib / 2 } else { 0 };
        memory_frame(&leak, memory(20 * mib + i * mib - dip));
    }
    let growth = finding(&leak, "stability.gpu_memory_growth");
    assert_eq!(growth.as_ref().map(|f| f.severity), Some(Severity::Warn));
    assert!(growth.map(|f| f.value).unwrap_or(0.0) >= 8.0 * mib as f64);
    let json = leak.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"first_quarter_min_bytes\""));
    // Too few points are not judged.
    let short = TelemetryRecorder::new("test", "0");
    for i in 0..20u64 {
        memory_frame(&short, memory(20 * mib + i * 4 * mib));
    }
    assert!(finding(&short, "stability.gpu_memory_growth").is_none());
}

#[test]
fn memory_series_stays_bounded_and_covers_the_whole_run() {
    let t = TelemetryRecorder::new("test", "0");
    for i in 0..5_000u64 {
        memory_frame(&t, memory(i));
    }
    let (len, stride, first, peak) = t
        .with(|s| {
            (
                s.render.series.len(),
                s.render.memory_stride,
                s.render.series.first().map(|p| p.retained),
                s.render.peak_retained,
            )
        })
        .unwrap_or_default();
    assert!(len <= gpu::MEMORY_POINTS, "{len}");
    assert!(len >= gpu::MEMORY_POINTS / 2, "{len}");
    assert!(stride >= 16, "{stride}");
    assert_eq!(first, Some(0));
    assert_eq!(peak, 4_999);
    let compact = t.to_json_compact(Some(10));
    assert!(validator::validate(&compact).is_ok());
    let series = compact.split("\"series\":[").nth(1).unwrap_or_default();
    let points = series
        .split("]]")
        .next()
        .unwrap_or_default()
        .matches('[')
        .count()
        + 1;
    assert!(points <= 33, "{points}");
}

#[test]
fn os_budget_pressure_and_overrun_are_judged_and_transitions_recorded() {
    let mib = 1024 * 1024;
    let os = |usage: u64, pressure| TelemetryGpuMemory {
        tracking: true,
        os_status: "available",
        os_usage_bytes: Some(usage * mib),
        os_budget_bytes: Some(1000 * mib),
        under_pressure: pressure,
        ..Default::default()
    };
    let t = TelemetryRecorder::new("test", "0");
    memory_frame(
        &t,
        TelemetryGpuMemory {
            os_status: "pending",
            ..Default::default()
        },
    );
    memory_frame(&t, os(300, false));
    memory_frame(&t, os(300, false));
    assert!(finding(&t, "stability.gpu_memory_budget").is_none());
    memory_frame(&t, os(850, false));
    let warn = finding(&t, "stability.gpu_memory_budget");
    assert_eq!(
        warn.map(|f| (f.severity, f.value)),
        Some((Severity::Warn, 0.85))
    );
    memory_frame(&t, os(1100, true));
    memory_frame(&t, os(400, false));
    let over = finding(&t, "stability.gpu_memory_budget");
    assert_eq!(over.map(|f| f.severity), Some(Severity::Critical));
    let transitions = t
        .with(|s| {
            s.render
                .transitions
                .iter()
                .map(|(_, from, to)| (*from, *to))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    assert_eq!(
        transitions,
        vec![
            ("none", "pending"),
            ("pending", "within"),
            ("within", "pressure"),
            ("pressure", "over"),
            ("over", "within"),
        ]
    );
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"over_budget_frames\": 1"));
    assert!(json.contains("\"budget_state\": \"within\""));
    // Web: no OS numbers, the note says why; no budget finding.
    let web = TelemetryRecorder::new("test", "0");
    web.set_gpu_memory_note(Some("the browser does not expose GPU memory counters"));
    memory_frame(&web, memory(1));
    assert!(finding(&web, "stability.gpu_memory_budget").is_none());
    assert!(web.to_json().contains("\"note\": \"the browser"));
}

#[test]
fn slow_pipelines_and_slow_totals_are_reported() {
    let t = TelemetryRecorder::new("test", "0");
    t.pipeline_created("sdf", "startup", 5.0, 20.0);
    t.pipeline_created("text", "startup", 4.0, 30.0);
    assert!(finding(&t, "perf.pipeline_creation_slow").is_none());
    assert!(finding(&t, "perf.pipeline_creation_total").is_none());
    t.pipeline_created("material", "ordered", 40.0, 80.0);
    let slow = finding(&t, "perf.pipeline_creation_slow");
    assert_eq!(
        slow.map(|f| (f.severity, f.metric, f.value)),
        Some((Severity::Warn, "pipeline_ms:material".to_owned(), 120.0))
    );
    for _ in 0..5 {
        t.pipeline_created("composite", "ordered", 0.0, 80.0);
    }
    let total = finding(&t, "perf.pipeline_creation_total");
    assert_eq!(total.map(|f| f.value), Some(579.0));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"max_name\": \"material\""));
}

#[test]
fn reconfigure_storms_and_device_events_are_flagged() {
    let t = TelemetryRecorder::new("test", "0");
    t.set_surface(TelemetrySurface {
        format: "Bgra8UnormSrgb".into(),
        present_mode: "AutoVsync".into(),
        alpha_mode: "Opaque".into(),
        desired_maximum_frame_latency: 2,
        max_frames_in_flight: 2,
        present_modes_available: vec!["Fifo".into(), "Mailbox".into()],
    });
    for _ in 0..20 {
        t.surface_reconfigured("resize");
    }
    assert!(finding(&t, "stability.surface_reconfigure_storm").is_none());
    for _ in 0..20 {
        t.surface_reconfigured("resize");
    }
    let storm = finding(&t, "stability.surface_reconfigure_storm");
    assert_eq!(
        storm.map(|f| f.metric),
        Some("surface_reconfigures_per_second".to_owned())
    );
    let lost = TelemetryRecorder::new("test", "0");
    for _ in 0..10 {
        lost.surface_reconfigured("outdated");
    }
    assert!(finding(&lost, "stability.surface_reconfigure_storm").is_some());
    assert!(finding(&t, "stability.gpu_device_lost").is_none());
    t.gpu_device_event(GpuDeviceEventKind::Validation, 1, "Validation Error: x");
    t.gpu_device_event(GpuDeviceEventKind::Lost, 1, "lost");
    t.gpu_generation_ready(2);
    assert_eq!(
        finding(&t, "stability.gpu_device_lost").map(|f| f.severity),
        Some(Severity::Critical)
    );
    assert_eq!(
        finding(&t, "stability.gpu_errors").map(|f| (f.severity, f.value)),
        Some((Severity::Critical, 1.0))
    );
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"present_mode\": \"AutoVsync\""));
    assert!(json.contains("\"resize\": 40"));
    assert!(json.contains("\"validation\": 1"));
    assert!(json.contains("\"generation\": 2"));
}

#[test]
fn unsupported_gpu_timing_is_an_info_finding() {
    let t = TelemetryRecorder::new("test", "0");
    assert!(finding(&t, "perf.gpu_timing_unavailable").is_none());
    t.set_gpu_timing(false, "", Some("adapter without TIMESTAMP_QUERY"));
    let info = finding(&t, "perf.gpu_timing_unavailable");
    assert_eq!(info.as_ref().map(|f| f.severity), Some(Severity::Info));
    assert!(info
        .map(|f| f.suggestion)
        .unwrap_or_default()
        .contains("TIMESTAMP_QUERY"));
    let json = t.to_json();
    assert!(json.contains("\"supported\": false"));
    assert!(json.contains("\"source\": null"));
    // Supported but almost never measured: also info.
    let low = TelemetryRecorder::new("test", "0");
    low.set_gpu_timing(true, "timestamp_query", None);
    for _ in 0..30 {
        gpu_frame(&low, RenderPath::Flat, &stats(1, 1, 1), None, 1);
    }
    let coverage = finding(&low, "perf.gpu_timing_unavailable");
    assert_eq!(
        coverage.map(|f| f.metric),
        Some("gpu_timing_coverage".to_owned())
    );
}

#[test]
fn session_gpu_lists_limits_and_features() {
    let t = TelemetryRecorder::new("test", "0");
    t.set_gpu(TelemetryGpu {
        adapter: "Test".into(),
        limits: vec![("max_texture_dimension_2d".into(), 8192)],
        adapter_features: vec!["TIMESTAMP_QUERY".into()],
        features: vec!["TIMESTAMP_QUERY".into()],
        refuses: vec!["vector_layers".into()],
        ..Default::default()
    });
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"max_texture_dimension_2d\": 8192"));
    let refuses = json.split("\"refuses\": [").nth(1).unwrap_or_default();
    assert!(
        refuses
            .split(']')
            .next()
            .unwrap_or_default()
            .contains("\"vector_layers\""),
        "{json}"
    );
    let session = json.split("\"lifecycle_ms\"").next().unwrap_or_default();
    let features = session.split("\"features\": [").nth(1).unwrap_or_default();
    assert!(
        features.trim_start().starts_with("\"TIMESTAMP_QUERY\""),
        "{session}"
    );
}

#[test]
fn gpu_records_need_a_frame_or_an_event_and_nothing_happens_at_rest() {
    let t = TelemetryRecorder::new("test", "0");
    // Outside an open frame the per-frame reports are ignored.
    t.frame_render(RenderPath::Flat, &stats(1, 1, 1), Some(1));
    t.frame_gpu_memory(memory(1));
    t.gpu_timings(std::iter::empty());
    assert_eq!(t.record_count(), 0);
    assert_eq!(t.gpu_coverage(), (0, 0));
    let before = t.to_json();
    assert_eq!(t.record_count(), 0);
    assert!(before.contains("\"frames_rendered\": 0"));
}

#[test]
fn gpu_memory_is_split_by_what_holds_it_with_its_peak() {
    let mib = 1024 * 1024;
    let held = |images: u64, atlas: u64| {
        let mut by_kind = [0; crate::scene::GPU_MEMORY_KINDS];
        by_kind[1] = atlas * mib;
        by_kind[6] = images * mib;
        TelemetryGpuMemory {
            tracking: true,
            live_bytes: (images + atlas) * mib,
            texture_bytes: images * mib,
            by_kind,
            os_status: "disabled",
            ..Default::default()
        }
    };
    let t = TelemetryRecorder::new("test", "0");
    memory_frame(&t, held(40, 4));
    memory_frame(&t, held(10, 4));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    let compact: String = json.split_whitespace().collect();
    assert!(
        compact.contains(&format!(
            "{{\"holder\":\"image_textures\",\"last_bytes\":{},\"peak_bytes\":{}}}",
            10 * mib,
            40 * mib
        )),
        "{json}"
    );
    assert!(compact.contains("\"holder\":\"glyph_atlas\""), "{json}");
    assert!(!compact.contains("\"holder\":\"vertex_buffers\""), "{json}");
}

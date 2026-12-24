use super::*;
use crate::HostInstant as Instant;
use iron_components::widgets::{Md3MotionView, Md3Text, MotionController, MotionKind};
use iron_engine_core::core::graph::Signal;
use std::time::Duration;

fn animated() -> (Md3MotionView, MotionController) {
    let motion = MotionController::default();
    (
        Md3MotionView::new(MotionKind::Spring, motion.clone()),
        motion,
    )
}

/// Frame pacing: an animation advances once per display refresh, however
/// often the loop comes back (redraws that do not block on vsync, input
/// events). 100 ms of visits every millisecond at 60 Hz are about 6 ticks.
/// The second tick of an animation is paced too: a visit right after the
/// first tick (woken from rest) advances nothing, so the first two drawn
/// steps are a refresh apart instead of a millisecond (motion trace).
#[test]
fn second_tick_after_rest_waits_for_the_refresh() {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Paced start", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let mut now = Instant::now();
    app.step_frame_with_now(now);
    now += Duration::from_millis(500);
    app.step_frame_with_now(now);
    motion.set_target(1.0);
    now += Duration::from_millis(1);
    let before = diagnostics.frame_counters();
    let (_, animating) = app.step_frame_with_now(now);
    assert!(animating, "the spring starts");
    for _ in 0..10 {
        now += Duration::from_millis(1);
        assert!(
            app.step_frame_with_now(now).1,
            "a skipped visit keeps it alive"
        );
    }
    let ticks = diagnostics.frame_counters().since(before).work.active_ticks;
    assert_eq!(
        ticks, 1,
        "visits within one refresh after the start do not tick"
    );
    now += Duration::from_millis(7);
    let (dt, _) = app.step_frame_with_now(now);
    assert!(dt > 0.01, "the next tick comes a refresh later: dt {dt}");
}

/// A job that runs while an animation is going (a wake, a signal write)
/// does not buy an extra tick a millisecond after the last one.
#[test]
fn jobs_while_animating_wait_for_the_refresh() {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Paced jobs", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let mut now = Instant::now();
    app.step_frame_with_now(now);
    motion.set_target(1.0);
    now += Duration::from_millis(16);
    assert!(app.step_frame_with_now(now).1, "the spring starts");
    now += Duration::from_millis(16);
    assert!(app.step_frame_with_now(now).1);
    let before = diagnostics.frame_counters();
    for _ in 0..5 {
        let _ = app.main_handle().post(|_| {});
        now += Duration::from_millis(1);
        assert!(app.step_frame_with_now(now).1, "still animating");
    }
    let ticks = diagnostics.frame_counters().since(before).work.active_ticks;
    assert_eq!(ticks, 0, "jobs within one refresh do not tick");
}

#[test]
fn animation_ticks_once_per_refresh_when_the_loop_spins() {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Paced", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let mut now = Instant::now();
    motion.set_target(1.0);
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    now += Duration::from_millis(16);
    assert!(app.step_frame_with_now(now).1, "spring must animate");
    let before = diagnostics.frame_counters();
    let mut deadlines = 0;
    for _ in 0..100 {
        now += Duration::from_millis(1);
        let (_, animating) = app.step_frame_with_now(now);
        assert!(animating, "a skipped visit keeps the animation alive");
        if let Some(deadline) = app.animation_deadline(now, animating, None) {
            assert!(deadline >= now);
            assert!(deadline <= now + Duration::from_millis(17));
            deadlines += 1;
        }
    }
    let ticks = diagnostics.frame_counters().since(before).work.active_ticks;
    assert!((5..=7).contains(&ticks), "{ticks} ticks in 100 ms at 60 Hz");
    assert_eq!(deadlines, 100, "every visit schedules the next step");
}

#[test]
fn denied_frame_neither_ticks_nor_schedules_a_timer_until_admitted(
) -> Result<(), Box<dyn std::error::Error>> {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Deferred", 800, 600)
        .with_gpu_frame_policy(iron_gpu_wgpu::GpuFramePolicy {
            max_frames_in_flight: 1,
            ..Default::default()
        })?
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let main = WindowId::from(7);
    app.main_window_id = Some(main);
    let mut now = Instant::now();
    motion.set_target(1.0);
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    now += Duration::from_millis(16);
    assert!(app.step_frame_with_now(now).1, "spring must animate");
    // Another window holds the only frame; the main window is denied.
    let held = app.gpu_governor.try_acquire(99, 0, 0).ok_or("permit")?;
    assert!(app.gpu_governor.try_acquire(main.into(), 0, 0).is_none());
    let before = diagnostics.frame_counters();
    for _ in 0..50 {
        now += Duration::from_millis(1);
        let (_, animating) = app.step_frame_with_now(now);
        assert!(animating, "the animation stays alive while deferred");
        // Wait, not WaitUntil: nothing but the governor wakes the loop.
        assert_eq!(app.animation_deadline(now, animating, None), None);
    }
    let deferred = diagnostics.frame_counters().since(before);
    assert_eq!(deferred.work.active_ticks, 0, "no tick while denied");
    assert_eq!(deferred.work.wake_binds, 0);
    // Release, then the RedrawRequested retry is admitted.
    drop(held);
    let permit = app
        .gpu_governor
        .try_acquire(main.into(), 0, 0)
        .ok_or("admit")?;
    now += Duration::from_millis(16);
    let (_, animating) = app.step_frame_with_now(now);
    assert!(animating);
    assert!(app.animation_deadline(now, animating, None).is_some());
    assert_eq!(
        diagnostics.frame_counters().since(before).work.active_ticks,
        1
    );
    drop(permit);
    Ok(())
}

/// The frame drawn when the turn comes pays the visit skipped meanwhile.
/// Without it, a window that asked for frames all the time went back to the
/// queue before the loop ticked, and its animation hardly advanced.
#[test]
fn the_frame_of_a_turn_pays_the_visit_it_owes() -> Result<(), Box<dyn std::error::Error>> {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Owed", 800, 600)
        .with_gpu_frame_policy(iron_gpu_wgpu::GpuFramePolicy {
            max_frames_in_flight: 1,
            ..Default::default()
        })?
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let main = WindowId::from(7);
    app.main_window_id = Some(main);
    let mut now = Instant::now();
    motion.set_target(1.0);
    for _ in 0..2 {
        now += Duration::from_millis(16);
        assert!(app.step_frame_with_now(now).1);
    }
    let ticks = |since| diagnostics.frame_counters().since(since).work.active_ticks;
    // A frame on time was ticked by the loop: nothing is owed.
    let before = diagnostics.frame_counters();
    app.tick_before_paint(now);
    assert_eq!(ticks(before), 0);
    // Each frame waits, the loop skips the visit, and the turn comes.
    for _ in 0..5 {
        let held = app.gpu_governor.try_acquire(99, 0, 0).ok_or("permit")?;
        assert!(app.gpu_governor.try_acquire(main.into(), 0, 0).is_none());
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
        drop(held);
        let permit = app.gpu_governor.try_acquire(main.into(), 0, 0);
        now += Duration::from_millis(1);
        app.tick_before_paint(now);
        drop(permit.ok_or("admit")?);
    }
    assert_eq!(ticks(before), 5, "one visit for each frame");
    Ok(())
}

#[test]
fn a_waiter_without_frames_in_flight_is_not_deferred() -> Result<(), Box<dyn std::error::Error>> {
    let (view, motion) = animated();
    let mut app = WinitApp::new("Stale", 800, 600)
        .with_gpu_frame_policy(iron_gpu_wgpu::GpuFramePolicy {
            max_frames_in_flight: 1,
            ..Default::default()
        })?
        .with_root(view);
    let main = WindowId::from(3);
    app.main_window_id = Some(main);
    // Denied while another frame was in flight, which then completed:
    // with nothing in flight no release would ever wake the window.
    let held = app.gpu_governor.try_acquire(1, 0, 0).ok_or("permit")?;
    assert!(app.gpu_governor.try_acquire(main.into(), 0, 0).is_none());
    drop(held);
    assert!(app.gpu_governor.is_waiting(main.into()));
    assert!(!app.frame_deferred(Some(main)));
    motion.set_target(1.0);
    let now = Instant::now() + Duration::from_millis(16);
    app.step_frame_with_now(now);
    assert!(app.step_frame_with_now(now + Duration::from_millis(16)).1);
    Ok(())
}

#[test]
fn wake_notifier_is_bound_once_and_again_only_after_structural_change() {
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("Wake", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(Md3Text::new("static"));
    let start = diagnostics.frame_counters();
    let mut now = Instant::now();
    for _ in 0..200 {
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
    }
    assert_eq!(diagnostics.frame_counters().since(start).work.wake_binds, 1);
    app.set_root(Md3Text::new("replaced"));
    for _ in 0..10 {
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
    }
    assert_eq!(diagnostics.frame_counters().since(start).work.wake_binds, 2);
    // An external change may restructure any tree: one rebind.
    let _ = app
        .main_handle()
        .post(host_job(|app: &mut WinitApp| app.after_external_change()));
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    assert_eq!(diagnostics.frame_counters().since(start).work.wake_binds, 3);
}

#[test]
fn widget_wake_redraws_only_its_window_and_keeps_bindings() {
    let diagnostics = UiDiagnostics::new(64);
    let signal = Signal::new(String::from("one"));
    let mut app = WinitApp::new("Targeted", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(Md3Text::from_signal(signal));
    let mut now = Instant::now();
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    let binds = diagnostics.frame_counters().work.wake_binds;
    app.redraw_log.clear();
    signal.set("two".into());
    assert_eq!(app.drain_pending_tasks(), 1);
    assert_eq!(app.redraw_log, vec![(false, None)], "main window only");
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    assert_eq!(diagnostics.frame_counters().work.wake_binds, binds);
    // A host job that reports an external change redraws every window.
    app.redraw_log.clear();
    let _ = app
        .main_handle()
        .post(host_job(|app: &mut WinitApp| app.after_external_change()));
    app.drain_pending_tasks();
    assert_eq!(app.redraw_log, vec![(true, None)]);
}

#[test]
fn widget_wake_is_not_lost_when_the_mailbox_is_full() {
    let signal = Signal::new(String::from("one"));
    let mut app = WinitApp::new("Full mailbox", 800, 600).with_root(Md3Text::from_signal(signal));
    app.step_frame_with_now(Instant::now());
    app.drain_pending_tasks();
    app.redraw_log.clear();
    let handle = app.main_handle();
    let mut filled = 0usize;
    while handle.post(|_| {}).is_ok() {
        filled += 1;
        assert!(filled < 1_000_000, "mailbox never filled");
    }
    signal.set("two".into());
    app.drain_pending_tasks();
    assert!(
        app.redraw_log.contains(&(false, None)),
        "the owed redraw of the widget's window must be applied: {:?}",
        app.redraw_log
    );
}

#[test]
fn job_posting_a_job_requests_exactly_one_redraw() {
    let signal = Signal::new(String::from("one"));
    let mut app = WinitApp::new("Job posts job", 800, 600).with_root(Md3Text::from_signal(signal));
    app.step_frame_with_now(Instant::now());
    app.redraw_log.clear();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = wakes.clone();
    app.set_main_wake_notifier(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let remote = signal.remote(&app.main_handle());
    let _ = app.main_handle().post(move |ctx| {
        ctx.request_redraw();
        let _ = ctx.main_handle().post(move |ctx| {
            ctx.request_redraw();
            // A signal written by a job wakes its widget: a third job.
            let _ = remote.set("two".into());
        });
    });
    assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(app.drain_pending_tasks() >= 3);
    assert_eq!(app.redraw_log, vec![(true, None)], "one redraw request");
    assert_eq!(signal.get(), "two");
    assert_eq!(app.drain_pending_tasks(), 0);
    assert_eq!(app.redraw_log.len(), 1);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn remote_signal_redraws_only_the_window_of_its_widget() {
    let signal = Signal::new(0.0_f32);
    let text = Signal::new(String::new());
    let mut app = WinitApp::new("Remote", 800, 600).with_root(Md3Text::from_signal(text));
    let _sub = signal.subscribe_disposable(move || {
        text.set_if_changed(format!("{:.0}%", signal.get() * 100.));
    });
    app.step_frame_with_now(Instant::now());
    app.redraw_log.clear();
    let remote = signal.remote(&app.main_handle());
    let _ = std::thread::spawn(move || {
        for i in 0..=10 {
            let _ = remote.set(i as f32 / 10.0);
        }
    })
    .join();
    // One write job for eleven writes and one widget wake. The writer
    // carries only the signal key, so dropping it posts no clean-up job.
    assert_eq!(app.drain_pending_tasks(), 2);
    assert_eq!(text.get(), "100%");
    assert_eq!(app.redraw_log, vec![(false, None)]);
    // New-style jobs that change nothing visible do not redraw.
    app.redraw_log.clear();
    let _ = app.main_handle().post(|_| {});
    assert_eq!(app.drain_pending_tasks(), 1);
    assert!(app.redraw_log.is_empty());
}

#[test]
fn nested_drain_from_a_host_job_is_guarded() {
    let mut app = WinitApp::new("Nested", 800, 600);
    let nested = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
    let seen = nested.clone();
    let handle = app.main_handle();
    let _ = handle.post(host_job(move |app: &mut WinitApp| {
        seen.store(
            app.drain_pending_tasks(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }));
    let _ = handle.post(host_job(|app: &mut WinitApp| app.request_exit()));
    assert_eq!(app.drain_pending_tasks(), 2);
    assert_eq!(nested.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(app.exit_requested());
}

#[test]
fn main_context_exposes_windows_theme_and_exit() {
    let mut app = WinitApp::new("Context", 800, 600);
    let reply = app.main_handle().ask(|ctx| {
        let metrics = ctx
            .theme()
            .ui_metrics()
            .with_density(iron_engine_core::core::metrics::UiDensity::Compact);
        let changed = ctx.set_ui_metrics(metrics);
        ctx.request_exit();
        (ctx.window_ids().len(), changed, ctx.exit_requested())
    });
    app.drain_pending_tasks();
    assert_eq!(
        reply.map(|r| r.try_take()),
        Ok(Some(Ok((0, true, true)))),
        "no native window in a headless host"
    );
    assert_eq!(app.redraw_log, vec![(true, None)]);
}

#[cfg(feature = "wgpu")]
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn ordinary_scenes_keep_the_ordered_executor_alive() -> Result<(), String> {
    use super::renderer::{render_ordered_scene, uses_ordered_executor};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
    else {
        eprintln!("SKIPPED (no GPU adapter): there is no executor to keep");
        return Ok(());
    };
    let (device, queue) =
        iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| e.to_string())?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("host output"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let memory = iron_gpu_wgpu::GpuMemoryTracker::default();
    let effect = vec![iron_gpu_wgpu::PaintCommand::ScopedPaint {
        matrix: iron_gpu_wgpu::Affine2::translation(1.0, 0.0),
        clips: vec![],
        primitives: vec![GpuPrimitiveInstance {
            bounds: [4.0, 4.0, 20.0, 20.0],
            bg_color: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        }],
        text: vec![],
    }];
    let ordinary = vec![iron_gpu_wgpu::PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [4.0, 4.0, 20.0, 20.0],
            bg_color: [0.0, 1.0, 0.0, 1.0],
            ..Default::default()
        }],
        text: vec![],
    }];
    let mut renderer = None;
    let frame = |renderer: &mut Option<iron_gpu_wgpu::OrderedRenderer>,
                 commands: &[iron_gpu_wgpu::PaintCommand],
                 all: bool| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let ordered = render_ordered_scene(
            renderer,
            format,
            false,
            all,
            Default::default(),
            &memory,
            iron_gpu_wgpu::OrderedFrame {
                device: &device,
                queue: &queue,
                encoder: &mut encoder,
                output: &view,
                size: [64, 64],
                scale: 1.0,
                clear: wgpu::Color::BLACK,
                commands,
            },
        );
        queue.submit([encoder.finish()]);
        ordered
    };
    assert!(frame(&mut renderer, &effect, false));
    assert!(renderer.is_some());
    // It used to drop the executor, its atlas and its cache.
    assert!(!frame(&mut renderer, &ordinary, false));
    assert!(renderer.is_some(), "executor retained for ordinary scenes");
    // Opt-in: ordinary scenes use the retained executor and its cache.
    assert!(frame(&mut renderer, &ordinary, true));
    assert!(frame(&mut renderer, &ordinary, true));
    let stats = renderer
        .as_ref()
        .map(iron_gpu_wgpu::OrderedRenderer::last_frame_stats)
        .ok_or("renderer")?;
    assert!(stats.scene_reused, "{stats:?}");
    assert!(!uses_ordered_executor(&ordinary, false));
    assert!(uses_ordered_executor(&effect, false));
    assert!(!uses_ordered_executor(&[], true));
    Ok(())
}

/// The second step of a spring waits for the next refresh too: a visit 1 ms
/// after the first active tick (the redraw it asked for) does not tick again
/// (IRON_MOTION_CSV showed a 1 ms step drawing an extra frame).
#[test]
fn second_step_of_an_animation_waits_for_the_refresh() {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated();
    let mut app = WinitApp::new("Second step", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let mut now = Instant::now();
    app.step_frame_with_now(now);
    motion.set_target(1.0);
    now += Duration::from_millis(500);
    assert!(app.step_frame_with_now(now).1, "first step animates");
    let before = diagnostics.frame_counters();
    now += Duration::from_millis(1);
    let (dt, animating) = app.step_frame_with_now(now);
    assert!(animating);
    assert_eq!(dt, 0.0, "skipped visit");
    assert_eq!(
        diagnostics.frame_counters().since(before).work.active_ticks,
        0
    );
    now += Duration::from_millis(16);
    let (dt, _) = app.step_frame_with_now(now);
    assert!(dt > 0.015, "the next step gets a whole refresh: {dt}");
}

//! E3: orbit controls and the `Md3Scene3D` widget (draws only on change).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_core::core::theme::ThemeManager;
use iron_core::core::widget::{EventResponse, Widget};
use iron_core::js::events::{DomEvent, DomEventKind, GesturePhase};
use iron_core::layout::engine::LayoutRect;
use iron_core::scene::paint::PaintCommand;
use iron_gpu_wgpu::GpuContext;
use iron_scene3d::{
    Aabb, Camera, GpuJob, GpuSource, Light, Material, Md3Scene3D, Mesh, Node, OrbitControls,
    Projection, Scene, SceneHandle, Vec3,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const EPS: f32 = 1e-3;

#[test]
fn orbit_reproduces_the_starting_camera() {
    let cam = Camera::perspective(Vec3::new(3.0, 2.0, 4.0), Vec3::new(0.5, 0.0, 0.0), 45.0);
    let orbit = OrbitControls::from_camera(&cam);
    assert!(orbit.eye().abs_diff_eq(cam.eye, EPS), "{:?}", orbit.eye());
    assert_eq!(orbit.camera(&cam).target, cam.target);
}

#[test]
fn drag_right_turns_and_vertical_drag_is_clamped() {
    let mut o = OrbitControls::default();
    let start = o.eye();
    o.rotate(100.0, 0.0);
    assert!(
        (o.eye().distance(o.target) - o.distance).abs() < EPS,
        "keeps the distance"
    );
    assert!(!o.eye().abs_diff_eq(start, EPS));
    // Dragging far down never flips over the top.
    o.rotate(0.0, 1e6);
    assert!(o.pitch < std::f32::consts::FRAC_PI_2);
    assert!(o.eye().y > o.target.y);
    o.rotate(0.0, -1e6);
    assert!(o.pitch > -std::f32::consts::FRAC_PI_2);
}

#[test]
fn zoom_is_clamped_and_pan_moves_the_target_sideways() {
    let mut o = OrbitControls {
        pitch: 0.0,
        yaw: 0.0,
        ..OrbitControls::default()
    };
    o.zoom(1e9);
    assert_eq!(o.distance, o.min_distance);
    o.zoom(1e-9);
    assert_eq!(o.distance, o.max_distance);
    o.distance = 5.0;
    let proj = Projection::default();
    // The camera on +Z looks at -Z: dragging right slides the target to -X.
    o.pan(50.0, 0.0, 500.0, &proj);
    assert!(o.target.x < 0.0 && o.target.y.abs() < EPS && o.target.z.abs() < EPS);
    let before = o.target;
    o.pan(0.0, 50.0, 500.0, &proj);
    assert!(o.target.y > before.y, "dragging down raises the target");
}

#[test]
fn frame_fits_every_corner_on_screen() {
    let bounds = Aabb::new(Vec3::new(-3.0, 0.0, -1.0), Vec3::new(5.0, 2.0, 1.0));
    let base = Camera::default();
    let mut o = OrbitControls::from_camera(&base);
    let fov = match base.projection {
        Projection::Perspective { fov_y, .. } => fov_y,
        _ => panic!(),
    };
    o.frame(&bounds, fov);
    let vp = o.camera(&base).view_projection(1.0);
    for c in bounds.corners() {
        let p = vp.transform_point3(c);
        assert!(
            p.x.abs() <= 1.0 && p.y.abs() <= 1.0,
            "corner {c:?} at {p:?}"
        );
    }
}

fn scene() -> SceneHandle {
    let mut s = Scene::new();
    let m = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let mat = s.add_material(Material::default());
    s.add(Node::new("box").with_mesh(m, mat));
    s.add(Node::new("sun").with_light(Light::directional(2.0)));
    SceneHandle::new(s)
}

/// A source that counts the jobs and keeps them (as if they were queued on
/// a host that has a GPU), never running them.
fn counting_source() -> (GpuSource, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Vec<GpuJob>>> = Arc::new(Mutex::new(Vec::new()));
    let c = count.clone();
    let source: GpuSource = Arc::new(move |job: GpuJob| {
        c.fetch_add(1, Ordering::Relaxed);
        kept.lock().unwrap().push(job);
    });
    (source, count)
}

fn paint(view: &Md3Scene3D) -> Vec<PaintCommand> {
    let rect = LayoutRect::new(0.0, 0.0, 160.0, 120.0);
    let mut out = Vec::new();
    view.ordered_paint(
        rect,
        rect,
        &ThemeManager::default(),
        &[],
        &[],
        false,
        &mut out,
    );
    out
}

fn ev(kind: DomEventKind) -> DomEvent {
    DomEvent::new(kind)
}

#[test]
fn view_asks_for_a_draw_only_when_something_changed() {
    let (source, jobs) = counting_source();
    let handle = scene();
    let camera = Camera::perspective(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO, 45.0);
    let mut view = Md3Scene3D::new(handle.clone(), camera, source).with_size(160.0, 120.0);
    let rect = LayoutRect::new(0.0, 0.0, 160.0, 120.0);
    paint(&view);
    assert_eq!(jobs.load(Ordering::Relaxed), 1);
    // Painted again with nothing changed: no new GPU work.
    for _ in 0..10 {
        paint(&view);
    }
    assert_eq!(jobs.load(Ordering::Relaxed), 1);
    // Dragging turns the camera: one more draw.
    assert_eq!(
        view.handle_event(
            &ev(DomEventKind::PointerDown {
                x: 10.0,
                y: 10.0,
                button: 0
            }),
            rect
        ),
        EventResponse::Consumed
    );
    view.handle_event(&ev(DomEventKind::PointerMove { x: 40.0, y: 10.0 }), rect);
    view.handle_event(
        &ev(DomEventKind::PointerUp {
            x: 40.0,
            y: 10.0,
            button: 0,
        }),
        rect,
    );
    paint(&view);
    assert_eq!(jobs.load(Ordering::Relaxed), 2);
    // Moving the pointer without a button changes nothing.
    assert_eq!(
        view.handle_event(&ev(DomEventKind::PointerMove { x: 80.0, y: 80.0 }), rect),
        EventResponse::Ignored
    );
    paint(&view);
    assert_eq!(jobs.load(Ordering::Relaxed), 2);
    // Wheel zoom, then a pinch.
    view.handle_event(
        &ev(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -120.0,
        }),
        rect,
    );
    paint(&view);
    view.handle_event(
        &ev(DomEventKind::Pinch {
            scale: 1.2,
            x: 0.0,
            y: 0.0,
            phase: GesturePhase::Moved,
        }),
        rect,
    );
    paint(&view);
    assert_eq!(jobs.load(Ordering::Relaxed), 4);
    // An edit of the shared scene draws once; an edit that changes nothing does not.
    handle.edit(|s| s.set_ambient([0.2; 3]));
    paint(&view);
    handle.edit(|s| s.len());
    paint(&view);
    assert_eq!(jobs.load(Ordering::Relaxed), 5);
    assert_eq!(view.requested_draws(), 5);
}

#[test]
fn a_dropped_job_is_asked_again_on_the_next_paint_only() {
    // A host without a GPU at that moment drops the job unrun.
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    let source: GpuSource = Arc::new(move |job: GpuJob| {
        c.fetch_add(1, Ordering::Relaxed);
        drop(job);
    });
    let woke = Arc::new(AtomicUsize::new(0));
    let w = woke.clone();
    let mut view = Md3Scene3D::new(scene(), Camera::default(), source);
    view.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    paint(&view);
    paint(&view);
    assert_eq!(
        count.load(Ordering::Relaxed),
        2,
        "asked again on the next paint"
    );
    assert_eq!(
        woke.load(Ordering::Relaxed),
        0,
        "but never wakes the UI by itself"
    );
}

#[test]
fn keyboard_turns_zooms_and_frames() {
    let (source, _) = counting_source();
    let camera = Camera::perspective(Vec3::new(0.0, 0.0, 40.0), Vec3::new(9.0, 0.0, 0.0), 45.0);
    let mut view = Md3Scene3D::new(scene(), camera, source);
    let rect = LayoutRect::new(0.0, 0.0, 160.0, 120.0);
    let key = |code| {
        ev(DomEventKind::KeyDown {
            key_code: code,
            shift: false,
            ctrl: false,
            alt: false,
        })
    };
    let yaw = view.orbit().yaw;
    assert_eq!(view.handle_event(&key(37), rect), EventResponse::Consumed); // left
    assert!(view.orbit().yaw != yaw);
    let d = view.orbit().distance;
    view.handle_event(&key(187), rect); // +
    assert!(view.orbit().distance < d);
    view.handle_event(&key(36), rect); // Home: frame the 1x1x1 box at the origin
    assert!(view.orbit().target.abs_diff_eq(Vec3::ZERO, EPS));
    assert!(view.orbit().distance < 5.0);
    assert_eq!(view.handle_event(&key(65), rect), EventResponse::Ignored); // A
}

#[test]
fn still_view_is_not_interactive() {
    let (source, _) = counting_source();
    let mut view = Md3Scene3D::new(scene(), Camera::default(), source).with_interactive(false);
    let rect = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
    assert!(!view.is_focusable());
    assert_eq!(
        view.handle_event(
            &ev(DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: 50.0
            }),
            rect
        ),
        EventResponse::Ignored
    );
}

#[iron_wasm_test::gpu_test]
async fn real_gpu_draw_reaches_the_texture_and_is_painted() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    let gpu = GpuContext {
        device,
        queue,
        adapter_info: adapter.get_info(),
        surface_format: wgpu::TextureFormat::Bgra8UnormSrgb,
    };
    // Jobs are queued and run "on the next turn", as a host does.
    let queue_of_jobs: Arc<Mutex<Vec<GpuJob>>> = Arc::new(Mutex::new(Vec::new()));
    let q = queue_of_jobs.clone();
    let source: GpuSource = Arc::new(move |job| q.lock().unwrap().push(job));
    let run = |gpu: &GpuContext| {
        let jobs: Vec<GpuJob> = std::mem::take(&mut *queue_of_jobs.lock().unwrap());
        let n = jobs.len();
        for job in jobs {
            job(gpu);
        }
        n
    };
    let woke = Arc::new(AtomicUsize::new(0));
    let w = woke.clone();
    let mut view = Md3Scene3D::new(scene(), Camera::default(), source).with_size(160.0, 120.0);
    view.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    // First paint: placeholder only, one job queued.
    assert!(
        !paint(&view)
            .iter()
            .any(|c| matches!(c, PaintCommand::ExternalTexture { .. }))
    );
    assert_eq!(run(&gpu), 1);
    assert!(woke.load(Ordering::Relaxed) >= 1, "the draw wakes the UI");
    // Next paint shows the texture, and asks for nothing more.
    let painted = paint(&view);
    assert!(
        painted
            .iter()
            .any(|c| matches!(c, PaintCommand::ExternalTexture { .. }))
    );
    assert_eq!(run(&gpu), 0);
    let generation = view.texture().and_then(|t| t.generation()).unwrap();
    for _ in 0..5 {
        paint(&view);
        run(&gpu);
    }
    assert_eq!(
        view.texture().and_then(|t| t.generation()),
        Some(generation)
    );
    assert_eq!(iron_scene3d::widget::live_view_count(), 1);
    // Dropping the view releases its texture; the next job prunes its GPU state.
    drop(view);
    let other = Md3Scene3D::new(scene(), Camera::default(), {
        let q = queue_of_jobs.clone();
        Arc::new(move |job| q.lock().unwrap().push(job))
    });
    paint(&other);
    run(&gpu);
    assert_eq!(iron_scene3d::widget::live_view_count(), 1);
}

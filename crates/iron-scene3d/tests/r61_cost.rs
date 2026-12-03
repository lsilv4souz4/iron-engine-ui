//! Cost measurements for picking, skinned picking, node chains, moved nodes
//! and idle views.
//!
//! These tests only measure. Each prints its numbers (median of 10 timed
//! runs after one warm-up, plus min and max) and asserts only that the
//! scenario was built as intended. The one guard is the idle view: it must
//! ask for no draw. Run with `--release --nocapture`.
// `std::time::Instant` panics on wasm32-unknown-unknown; these are native measurements.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::paint::PaintCommand;
use iron_scene3d::{
    Camera, GpuJob, GpuSource, Light, LinearRgba, Mat4, Material, Md3Scene3D, Mesh, Node, NodeId,
    Ray, RenderSettings, RenderStats, RenderTarget, Scene, SceneHandle, SceneRenderer, Skin,
    SkinVertex, Transform, Vec3, Vertex,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Timed runs per measurement (one warm-up run before them is not counted).
const RUNS: usize = 10;

static GPU: Mutex<()> = Mutex::new(());

/// Runs `f` once to warm up, then `RUNS` times; returns the times in ms, sorted.
fn samples<F: FnMut()>(mut f: F) -> Vec<f64> {
    f();
    let mut out: Vec<f64> = (0..RUNS)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out
}

/// Median of sorted samples (mean of the two middle ones for an even count).
fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

/// Prints one measurement line and returns its median in ms.
fn report(label: &str, sorted: &[f64]) -> f64 {
    let m = median(sorted);
    println!(
        "  {label}: median {m:.3} ms (min {:.3}, max {:.3}, {} runs)",
        sorted[0],
        sorted[sorted.len() - 1],
        sorted.len()
    );
    m
}

/// A cone of 1,000 triangles: a fan from a tip over a ring of 1,000 points.
fn cone_1000() -> Mesh {
    let ring = 1000u32;
    let normal = [0.0, 0.0, 1.0];
    let mut vertices = vec![Vertex {
        position: [0.0, 0.0, 0.3],
        normal,
        uv: [0.0, 0.0],
    }];
    for i in 0..ring {
        let a = std::f32::consts::TAU * i as f32 / ring as f32;
        vertices.push(Vertex {
            position: [0.5 * a.cos(), 0.5 * a.sin(), 0.0],
            normal,
            uv: [0.0, 0.0],
        });
    }
    let mut indices = Vec::with_capacity(3000);
    for i in 0..ring {
        indices.extend([0, 1 + i, 1 + (i + 1) % ring]);
    }
    Mesh::new(vertices, indices).expect("cone")
}

/// `n` copies of the cone on a square grid, 1.5 apart, centred on the origin.
/// Each copy is its own node (what a scene with many copies looks like).
fn copies(n: u32) -> Scene {
    let mut s = Scene::new();
    let mesh = s.add_mesh(cone_1000());
    let mat = s.add_material(Material::color(LinearRgba::WHITE));
    let side = (n as f32).sqrt().ceil() as u32;
    let half = side as f32 * 0.75;
    for i in 0..n {
        let x = (i % side) as f32 * 1.5 - half;
        let y = (i / side) as f32 * 1.5 - half;
        s.add(
            Node::new("copy")
                .with_mesh(mesh, mat)
                .with_translation(Vec3::new(x, y, 0.0)),
        );
    }
    s
}

/// Pick over 1,000 and 4,000 copies of a 1,000-triangle mesh.
/// The "row" ray crosses the copies of the middle row (their boxes, then
/// their triangles); the "miss" ray crosses no box (only the per-copy work).
#[test]
fn r61_c4_pick_cost_by_copy_count() {
    for n in [1000u32, 4000] {
        let scene = copies(n);
        let row = Ray::new(Vec3::new(-1000.0, 0.0, 0.1), Vec3::X).unwrap();
        let miss = Ray::new(Vec3::new(-1000.0, 1000.0, 0.1), Vec3::X).unwrap();
        let hit = scene
            .raycast(&row)
            .expect("the row ray must cross the copies");
        assert!(scene.raycast(&miss).is_none(), "the miss ray must miss");
        println!(
            "pick copies={n} triangles_per_copy=1000 total_triangles={}",
            u64::from(n) * 1000
        );
        let s_row = samples(|| {
            std::hint::black_box(scene.raycast(&row));
        });
        let s_miss = samples(|| {
            std::hint::black_box(scene.raycast(&miss));
        });
        report("pick, row ray (crosses a row of copies)", &s_row);
        report("pick, miss ray (crosses no copy box)", &s_miss);
        println!("  first hit: distance {:.3}", hit.distance);
    }
}

/// A flat grid of about `vertex_target` vertices, all skinned to one joint
/// (weight 1). Returns the scene, the real vertex count, a ray through the
/// middle of the mesh and a ray that misses its box.
fn skinned_grid(vertex_target: u32) -> (Scene, usize, Ray, Ray) {
    let k = (vertex_target as f32).sqrt().ceil() as u32;
    let step = 0.01f32;
    let half = (k - 1) as f32 * step * 0.5;
    let mut vertices = Vec::with_capacity((k * k) as usize);
    for j in 0..k {
        for i in 0..k {
            vertices.push(Vertex {
                position: [i as f32 * step - half, j as f32 * step - half, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
            });
        }
    }
    let mut indices = Vec::with_capacity(((k - 1) * (k - 1) * 6) as usize);
    for j in 0..k - 1 {
        for i in 0..k - 1 {
            let a = j * k + i;
            let (b, c) = (a + 1, a + k);
            let d = c + 1;
            indices.extend([a, b, d, a, d, c]);
        }
    }
    let count = vertices.len();
    let skin = vec![
        SkinVertex {
            joints: [0, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        count
    ];
    let mesh = Mesh::new(vertices, indices)
        .expect("grid")
        .with_skin(skin)
        .expect("skin");
    let mut s = Scene::new();
    let mesh_id = s.add_mesh(mesh);
    let mat = s.add_material(Material::color(LinearRgba::WHITE));
    let joint = s.add(Node::new("joint"));
    let skin_id = s.add_skin(Skin {
        joints: vec![joint],
        inverse_bind: vec![Mat4::IDENTITY],
    });
    s.add(
        Node::new("skinned")
            .with_mesh(mesh_id, mat)
            .with_skin(skin_id),
    );
    let through = Ray::new(Vec3::new(0.0, 0.0, 10.0), -Vec3::Z).unwrap();
    let beside = Ray::new(Vec3::new(50.0, 0.0, 10.0), -Vec3::Z).unwrap();
    (s, count, through, beside)
}

/// Pick on a skinned mesh of 25 thousand and 100 thousand vertices.
/// The "through" ray crosses the joint-moved box, so the whole pose is
/// blended; the "beside" ray misses that box and should skip the blend.
#[test]
fn r61_c5_skinned_pick_cost_by_vertex_count() {
    for target in [25_000u32, 100_000] {
        let (scene, count, through, beside) = skinned_grid(target);
        let hit = scene
            .raycast(&through)
            .expect("the through ray must hit the mesh");
        assert!(scene.raycast(&beside).is_none(), "the beside ray must miss");
        println!("skinned pick vertices={count}");
        let s_through = samples(|| {
            std::hint::black_box(scene.raycast(&through));
        });
        let s_beside = samples(|| {
            std::hint::black_box(scene.raycast(&beside));
        });
        report("pick, through ray (full pose blend)", &s_through);
        report("pick, beside ray (box miss)", &s_beside);
        println!("  hit distance {:.3}", hit.distance);
    }
}

/// A chain of `n` nodes, each the child of the one before; returns the
/// deepest one (the highlighted node in the measurement).
fn chain(n: u32) -> (Scene, NodeId) {
    let mut s = Scene::new();
    let mesh = s.add_mesh(Mesh::cuboid(Vec3::new(0.1, 0.1, 0.1)));
    let mat = s.add_material(Material::color(LinearRgba::WHITE));
    let mut parent = s.add(Node::new("n0").with_mesh(mesh, mat));
    for _ in 1..n {
        parent = s
            .add_child(
                parent,
                Node::new("link")
                    .with_mesh(mesh, mat)
                    .with_translation(Vec3::new(0.01, 0.0, 0.0)),
            )
            .expect("chain link");
    }
    (s, parent)
}

async fn device() -> Result<(wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await?;
    let (device, queue) = adapter.request_device(&Default::default()).await?;
    Ok((device, queue))
}

/// One frame, waited for on the GPU, so the time covers the whole frame.
fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut SceneRenderer,
    scene: &Scene,
    camera: &Camera,
    target: &RenderTarget,
    settings: &RenderSettings,
) -> RenderStats {
    let stats = renderer
        .render(device, queue, scene, camera, target, settings)
        .expect("frame");
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    stats
}

/// Frame time for a chain of 500 and 2,000 nodes, with and without the
/// highlight on the deepest node (the highlight asks "is this node below
/// the highlighted one" for every node: a walk up to the root each time).
#[iron_wasm_test::gpu_test(GPU)]
async fn r61_c6_highlight_chain_frame_cost() -> Result<(), Box<dyn std::error::Error>> {
    let (device, queue) = device().await?;
    let target = RenderTarget::new(&device, 64, 64, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let camera = Camera::perspective(Vec3::new(0.0, 0.0, 30.0), Vec3::ZERO, 45.0);
    for n in [500u32, 2000] {
        let (scene, leaf) = chain(n);
        let plain = RenderSettings::default();
        let lit = RenderSettings {
            highlight: Some(leaf),
            ..RenderSettings::default()
        };
        println!("chain chain_nodes={n}");
        let s_plain = samples(|| {
            frame(
                &device,
                &queue,
                &mut renderer,
                &scene,
                &camera,
                &target,
                &plain,
            );
        });
        let s_lit = samples(|| {
            frame(
                &device,
                &queue,
                &mut renderer,
                &scene,
                &camera,
                &target,
                &lit,
            );
        });
        report("frame, no highlight", &s_plain);
        report("frame, highlight on deepest node", &s_lit);
        let stats = frame(
            &device,
            &queue,
            &mut renderer,
            &scene,
            &camera,
            &target,
            &lit,
        );
        println!("  draws {} instances {}", stats.draws, stats.instances);
    }
    Ok(())
}

/// Runs per size for the scale rule below. The median is compared.
const SCALE_RUNS: usize = 5;
/// Largest allowed ratio of the frame time for `4 * n` nodes over the time
/// for `n` nodes, with the highlight on the deepest node.
const MAX_SCALE_RATIO: f64 = 6.0;
/// Whole measurements tried before the rule is declared broken.
const SCALE_ATTEMPTS: usize = 3;

/// Median in ms of `runs` calls to `f`, after one warm-up call.
fn median_ms(runs: usize, mut f: impl FnMut()) -> f64 {
    f();
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[runs / 2]
}

/// The highlight must not make a frame grow faster than the nodes.
/// Rule: a frame with the highlight on a chain of 2,000 nodes takes at most
/// 6 times as long as one on a chain of 500 nodes (4 times the nodes). A
/// linear cost gives a ratio near 4; the per-node walk to the root gives a
/// ratio near 16 on the highlight part. The best of a few whole measurements
/// is kept, so machine noise cannot fail a linear frame.
#[iron_wasm_test::gpu_test(GPU)]
async fn r61_c6_highlight_frame_scales_linearly() -> Result<(), Box<dyn std::error::Error>> {
    let (device, queue) = device().await?;
    let target = RenderTarget::new(&device, 64, 64, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let camera = Camera::perspective(Vec3::new(0.0, 0.0, 30.0), Vec3::ZERO, 45.0);
    let n = 500u32;
    let (small, small_leaf) = chain(n);
    let (large, large_leaf) = chain(4 * n);
    let small_lit = RenderSettings {
        highlight: Some(small_leaf),
        ..RenderSettings::default()
    };
    let large_lit = RenderSettings {
        highlight: Some(large_leaf),
        ..RenderSettings::default()
    };
    let mut ratio = f64::INFINITY;
    for attempt in 1..=SCALE_ATTEMPTS {
        let t_small = median_ms(SCALE_RUNS, || {
            frame(
                &device,
                &queue,
                &mut renderer,
                &small,
                &camera,
                &target,
                &small_lit,
            );
        });
        let t_large = median_ms(SCALE_RUNS, || {
            frame(
                &device,
                &queue,
                &mut renderer,
                &large,
                &camera,
                &target,
                &large_lit,
            );
        });
        let measured = if t_small > 0.0 {
            t_large / t_small
        } else {
            f64::INFINITY
        };
        println!(
            "chain scale (attempt {attempt}): n={n} {t_small:.3} ms; 4n={} {t_large:.3} ms; ratio {measured:.2} (max {MAX_SCALE_RATIO})",
            4 * n
        );
        ratio = ratio.min(measured);
        if ratio <= MAX_SCALE_RATIO {
            break;
        }
    }
    assert!(
        ratio <= MAX_SCALE_RATIO,
        "a highlighted frame grew {ratio:.2} times for 4 times the nodes (max {MAX_SCALE_RATIO})"
    );
    Ok(())
}

/// One node moved in a scene of 2,500 and 10,000 copies, then one frame.
/// The renderer's stats count items sent (draws, instances, lights); they do
/// not count bytes, so the bytes sent per frame are not measured here.
#[iron_wasm_test::gpu_test(GPU)]
async fn r61_c7_one_moved_node_frame_cost() -> Result<(), Box<dyn std::error::Error>> {
    let (device, queue) = device().await?;
    let target = RenderTarget::new(&device, 64, 64, 1);
    let settings = RenderSettings::default();
    for n in [2500u32, 10_000] {
        let mut scene = Scene::new();
        let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
        let mat = scene.add_material(Material::color(LinearRgba::WHITE));
        scene.add(Node::new("sun").with_light(Light::directional(2.0)));
        let side = (n as f32).sqrt().ceil() as u32;
        let half = side as f32 * 0.75;
        let mut mover = None;
        for i in 0..n {
            let x = (i % side) as f32 * 1.5 - half;
            let y = (i / side) as f32 * 1.5 - half;
            let id = scene.add(
                Node::new("copy")
                    .with_mesh(mesh, mat)
                    .with_translation(Vec3::new(x, y, 0.0)),
            );
            mover.get_or_insert(id);
        }
        let mover = mover.expect("at least one copy");
        let camera = Camera::perspective(Vec3::new(0.0, 0.0, half * 3.0), Vec3::ZERO, 60.0);
        let mut renderer = SceneRenderer::new(&device, 1);
        // Warm-up frame: uploads the mesh once, as a running app would.
        frame(
            &device,
            &queue,
            &mut renderer,
            &scene,
            &camera,
            &target,
            &settings,
        );
        let mut times = Vec::with_capacity(RUNS);
        let mut last = RenderStats::default();
        for k in 0..=RUNS {
            scene.set_transform(
                mover,
                Transform::from_translation(Vec3::new(k as f32 * 0.01, 0.0, 0.0)),
            );
            let t = Instant::now();
            last = frame(
                &device,
                &queue,
                &mut renderer,
                &scene,
                &camera,
                &target,
                &settings,
            );
            if k > 0 {
                times.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        println!("moved node copies={n} (one node moved before each frame)");
        report("frame after moving one node", &times);
        println!(
            "  items sent in that frame: draws {} instances {} lights {} triangles {} uploads {} (bytes: not counted)",
            last.draws, last.instances, last.lights, last.triangles, last.uploads
        );
        assert!(last.draws > 0, "the frame drew something");
    }
    Ok(())
}

/// A source that counts the draw requests and keeps them, never running
/// them (a host with a GPU would run them on its next turn).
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

fn view_scene() -> SceneHandle {
    let mut s = Scene::new();
    let m = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let mat = s.add_material(Material::default());
    s.add(Node::new("box").with_mesh(m, mat));
    s.add(Node::new("sun").with_light(Light::directional(2.0)));
    SceneHandle::new(s)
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

/// A view with a still scene, painted 10 times in a row with nothing
/// changed. Counts the draw requests (the renderer runs only when a job
/// runs). Guard: after the first paint, the 10 paints ask for no draw.
#[test]
fn r61_c32_idle_view_draw_requests_over_ten_paints() {
    let (source, jobs) = counting_source();
    let camera = Camera::perspective(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO, 45.0);
    let view = Md3Scene3D::new(view_scene(), camera, source).with_size(160.0, 120.0);
    paint(&view);
    let first = jobs.load(Ordering::Relaxed);
    let t = Instant::now();
    for _ in 0..10 {
        paint(&view);
    }
    let ten_ms = t.elapsed().as_secs_f64() * 1e3;
    let extra = jobs.load(Ordering::Relaxed) - first;
    println!("idle view, still scene, view painted 10 times with no change:");
    println!("  draw requests on the first paint: {first}");
    println!("  extra draw requests in the next 10 paints: {extra}");
    println!("  time of the 10 paints: {ten_ms:.3} ms (CPU only, no GPU job run)");
    assert_eq!(extra, 0, "an idle view asks for no draw");
}

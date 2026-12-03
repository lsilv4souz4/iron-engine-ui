//! Animation clips with checked key times, and a camera with NaN fields in
//! the draw keys. Each test builds its own scene and its own data. The
//! one-revision-per-frame test is in e7_animation.rs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::paint::PaintCommand;
use iron_scene3d::animation::AnimationError;
use iron_scene3d::{
    AnimationClip, Camera, GpuJob, GpuSource, Interpolation, Material, Md3Scene3D, Mesh, Node,
    Projection, RenderSettings, RenderTarget, Scene, SceneHandle, SceneRenderer, Track,
    TrackValues, Vec3,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// One GPU test at a time on native (drivers dislike parallel devices).
static GPU: Mutex<()> = Mutex::new(());

/// A track on `node` whose keyframe times are `times` (one value per time).
fn track(node: iron_scene3d::NodeId, times: Vec<f32>) -> Track {
    let values = (0..times.len())
        .map(|i| Vec3::new(i as f32, 0.0, 0.0))
        .collect();
    Track {
        node,
        times,
        values: TrackValues::Translation(values),
        interpolation: Interpolation::Linear,
    }
}

fn one_box() -> SceneHandle {
    let mut s = Scene::new();
    let m = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let mat = s.add_material(Material::default());
    s.add(Node::new("box").with_mesh(m, mat));
    SceneHandle::new(s)
}

/// A source that counts the jobs and keeps them, never running them.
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

/// A camera with a NaN field set through the public fields (no constructor
/// checks them).
fn camera_with_nan_fov() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: f32::NAN,
            near: 0.05,
            far: 500.0,
        },
        ..Camera::default()
    }
}

// Animation clips with checked key times.

#[test]
fn a_clip_with_times_out_of_order_or_equal_is_refused() {
    let mut scene = Scene::new();
    let n = scene.add(Node::new("n"));
    let backwards = AnimationClip::new("bad", vec![track(n, vec![0.0, 2.0, 1.0])]);
    assert_eq!(
        backwards.err(),
        Some(AnimationError::TimesNotIncreasing),
        "times [0, 2, 1] are out of order"
    );
    let equal = AnimationClip::new("bad", vec![track(n, vec![1.0, 1.0])]);
    assert_eq!(equal.err(), Some(AnimationError::TimesNotIncreasing));
    let nan = AnimationClip::new("bad", vec![track(n, vec![0.0, f32::NAN])]);
    assert_eq!(nan.err(), Some(AnimationError::NonFiniteTime));
    let good = AnimationClip::new("ok", vec![track(n, vec![0.0, 1.0])]);
    assert!(good.is_ok(), "increasing times are accepted");
}

/// A `.glb` with a JSON chunk and a BIN chunk.
fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut j = json.as_bytes().to_vec();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut b = bin.to_vec();
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    let total = 12 + 8 + j.len() + 8 + b.len();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(j.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&j);
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&b);
    out
}

#[test]
fn a_gltf_track_with_times_out_of_order_is_a_warning() {
    // Times [0, 2, 1] (out of order) and three translations.
    let mut bin = Vec::new();
    for t in [0.0f32, 2.0, 1.0] {
        bin.extend_from_slice(&t.to_le_bytes());
    }
    for x in [0.0f32, 1.0, 2.0] {
        for c in [x, 0.0, 0.0] {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"a"}],
        "buffers":[{"byteLength":48}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":12},
                       {"buffer":0,"byteOffset":12,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"SCALAR"},
                     {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}],
        "animations":[{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}],
                       "samplers":[{"input":0,"output":1,"interpolation":"LINEAR"}]}]}"#;
    let mut scene = Scene::new();
    let report = iron_scene3d::gltf::load_glb_with_warnings(&mut scene, &glb(json, &bin)).unwrap();
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.kind == iron_scene3d::gltf::GltfWarningKind::AnimationTrack),
        "the track is dropped with a warning, got {:?}",
        report.warnings
    );
}

// A camera with NaN fields.

#[test]
fn a_view_with_a_nan_fov_does_not_ask_for_a_draw_on_every_paint() {
    let (source, jobs) = counting_source();
    let view = Md3Scene3D::new(one_box(), camera_with_nan_fov(), source).with_size(160.0, 120.0);
    for _ in 0..10 {
        paint(&view);
    }
    assert_eq!(
        jobs.load(Ordering::Relaxed),
        1,
        "the same NaN camera is the same view: one draw, not one per paint"
    );
}

#[test]
fn a_view_with_a_nan_up_vector_does_not_ask_for_a_draw_on_every_paint() {
    let (source, jobs) = counting_source();
    let camera = Camera {
        up: Vec3::new(f32::NAN, 0.0, 0.0),
        ..Camera::default()
    };
    let view = Md3Scene3D::new(one_box(), camera, source).with_size(160.0, 120.0);
    for _ in 0..10 {
        paint(&view);
    }
    assert_eq!(jobs.load(Ordering::Relaxed), 1);
}

#[iron_wasm_test::gpu_test(GPU)]
async fn a_renderer_does_not_redraw_a_nan_camera_when_nothing_changed() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("a GPU adapter (these tests prove pixels, they cannot be skipped)");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    let handle = one_box();
    let scene = handle.lock();
    let target = RenderTarget::new(&device, 64, 64, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings::default();
    let camera = camera_with_nan_fov();
    let first = renderer
        .render_if_changed(&device, &queue, &scene, &camera, &target, &settings)
        .expect("first frame");
    assert!(first.is_some(), "the first frame draws");
    let second = renderer
        .render_if_changed(&device, &queue, &scene, &camera, &target, &settings)
        .expect("second frame");
    assert!(
        second.is_none(),
        "the same scene and the same NaN camera: nothing to draw"
    );
}

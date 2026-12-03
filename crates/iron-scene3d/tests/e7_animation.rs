//! Keyframe clips, the clip player, skinning, and glTF animations.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    load_glb, AnimationClip, Camera, ClipPlayer, GpuJob, Interpolation, Light, Mat4, Material,
    Md3Scene3D, Mesh, Node, Quat, RenderSettings, RenderTarget, Scene, SceneHandle, SceneRenderer,
    Skin, SkinVertex, Track, TrackSample, TrackValues, Transform, Vec3, Vertex,
};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

const EPS: f32 = 1e-4;

fn translation_track(
    node: iron_scene3d::NodeId,
    interpolation: Interpolation,
    values: Vec<Vec3>,
) -> Track {
    let times = if interpolation == Interpolation::CubicSpline {
        vec![0.0, 2.0]
    } else {
        vec![0.0, 1.0, 2.0][..values.len()].to_vec()
    };
    Track {
        node,
        times,
        values: TrackValues::Translation(values),
        interpolation,
    }
}

fn one_node() -> (Scene, iron_scene3d::NodeId) {
    let mut s = Scene::new();
    let n = s.add(Node::new("n"));
    (s, n)
}

#[test]
fn linear_step_and_cubic_sampling() {
    let (_, n) = one_node();
    let v = |x: f32| Vec3::new(x, 0.0, 0.0);
    let lin = translation_track(n, Interpolation::Linear, vec![v(0.0), v(10.0), v(10.0)]);
    let at = |t: &Track, time| match t.sample(time).unwrap() {
        TrackSample::Translation(p) => p.x,
        other => panic!("{other:?}"),
    };
    assert!((at(&lin, 0.5) - 5.0).abs() < EPS);
    assert!(
        (at(&lin, -3.0) - 0.0).abs() < EPS,
        "clamped before the start"
    );
    assert!((at(&lin, 9.0) - 10.0).abs() < EPS, "clamped after the end");
    let step = translation_track(n, Interpolation::Step, vec![v(0.0), v(10.0), v(20.0)]);
    assert!((at(&step, 0.99) - 0.0).abs() < EPS);
    assert!((at(&step, 1.0) - 10.0).abs() < EPS);
    // Cubic spline with flat tangents: the smooth "ease" between two keys.
    let cubic = translation_track(
        n,
        Interpolation::CubicSpline,
        vec![v(0.0), v(0.0), v(0.0), v(0.0), v(10.0), v(0.0)],
    );
    assert!(
        (at(&cubic, 1.0) - 5.0).abs() < EPS,
        "symmetric at the middle"
    );
    assert!(at(&cubic, 0.5) < 2.5, "slow start: {}", at(&cubic, 0.5));
    // Rotations interpolate along the sphere.
    let rot = Track {
        node: n,
        times: vec![0.0, 1.0],
        values: TrackValues::Rotation(vec![
            Quat::IDENTITY,
            Quat::from_axis_angle(Vec3::Y, FRAC_PI_2),
        ]),
        interpolation: Interpolation::Linear,
    };
    let TrackSample::Rotation(q) = rot.sample(0.5).unwrap() else {
        panic!()
    };
    assert!(q.dot(Quat::from_axis_angle(Vec3::Y, FRAC_PI_2 / 2.0)).abs() > 1.0 - EPS);
    // Values that do not match the times are refused.
    let bad = translation_track(n, Interpolation::Linear, vec![v(0.0)]);
    assert!(Track {
        times: vec![0.0, 1.0],
        ..bad
    }
    .sample(0.5)
    .is_none());
}

fn slide_clip(n: iron_scene3d::NodeId) -> AnimationClip {
    AnimationClip::new(
        "slide",
        vec![translation_track(
            n,
            Interpolation::Linear,
            vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)],
        )],
    )
    .unwrap()
}

fn x_of(handle: &SceneHandle, n: iron_scene3d::NodeId) -> f32 {
    handle.lock().node(n).unwrap().transform().translation.x
}

#[test]
fn the_player_runs_wraps_stops_and_pauses() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    assert_eq!(player.clip_names(), ["slide"]);
    // Stopped: nothing to do.
    assert!(!player.advance(&handle, 0.1, false));
    assert!(player.play("slide", false));
    assert!(player.advance(&handle, 0.25, false));
    assert!((x_of(&handle, n) - 2.5).abs() < EPS);
    // Past the end of a one-shot clip: the last pose, and it stops.
    assert!(!player.advance(&handle, 5.0, false));
    assert!((x_of(&handle, n) - 10.0).abs() < EPS);
    assert!(!player.is_playing());
    let rev = handle.lock().revision();
    assert!(!player.advance(&handle, 0.1, false));
    assert_eq!(
        handle.lock().revision(),
        rev,
        "a stopped player writes nothing"
    );
    // Repeating wraps around.
    player.play_index(0, true);
    player.advance(&handle, 1.25, false);
    assert!(
        (x_of(&handle, n) - 2.5).abs() < 1e-3,
        "{}",
        x_of(&handle, n)
    );
    // Paused: the pose holds and no frame is asked for.
    player.pause();
    assert!(!player.advance(&handle, 0.5, false));
    assert!((x_of(&handle, n) - 2.5).abs() < 1e-3);
    player.resume();
    player.set_speed(2.0);
    assert!(player.advance(&handle, 0.25, false));
    assert!((x_of(&handle, n) - 7.5).abs() < 1e-3);
}

#[test]
fn reduced_motion_jumps_to_a_still_pose() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    player.play("slide", false);
    assert!(
        !player.advance(&handle, 0.016, true),
        "no frames are asked for"
    );
    assert!(
        (x_of(&handle, n) - 10.0).abs() < EPS,
        "a one-shot clip shows its end"
    );
    player.play("slide", true);
    assert!(!player.advance(&handle, 0.016, true));
    assert!(
        x_of(&handle, n).abs() < EPS,
        "a repeating clip stays on its first pose"
    );
}

#[test]
fn the_view_ticks_only_while_a_clip_runs() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    let mut view = Md3Scene3D::new(handle.clone(), Camera::default(), Arc::new(|_: GpuJob| {}))
        .with_player(player.clone());
    let woke = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = woke.clone();
    view.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    assert!(!view.tick(0.016), "idle before play");
    player.play("slide", false);
    assert!(
        woke.load(std::sync::atomic::Ordering::Relaxed) >= 1,
        "play wakes the view"
    );
    assert!(view.tick(0.5));
    assert!(view.tick(0.4));
    assert!(!view.tick(0.5), "the clip ended: the view goes idle");
    assert!((x_of(&handle, n) - 10.0).abs() < EPS);
    assert!(!view.tick(0.016));
    let rect = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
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
}

#[test]
fn seeking_past_the_end_of_a_repeating_clip_keeps_a_finite_pose() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    player.play("slide", true);
    player.seek(f32::INFINITY);
    assert!(
        player.advance(&handle, 0.1, false),
        "a repeating clip still runs"
    );
    let time = player.time().unwrap();
    assert!(time.is_finite(), "the time stays finite, got {time}");
    assert!(
        (0.0..=1.0).contains(&time),
        "the time stays in the clip: {time}"
    );
    assert!(x_of(&handle, n).is_finite(), "the pose stays finite");
}

#[test]
fn seeking_past_the_end_of_a_one_shot_clip_stops_it_on_its_last_pose() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    player.play("slide", false);
    player.seek(f32::INFINITY);
    assert!(!player.advance(&handle, 0.1, false));
    assert!(!player.is_playing());
    assert!((x_of(&handle, n) - 10.0).abs() < EPS);
}

#[test]
fn play_keeps_the_speed_set_before_it() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    player.set_speed(2.0);
    player.play("slide", false);
    assert!(player.advance(&handle, 0.25, false));
    assert!(
        (x_of(&handle, n) - 5.0).abs() < 1e-3,
        "double speed for 0.25 s of a 1 s clip over 10 units: {}",
        x_of(&handle, n)
    );
}

#[test]
fn a_frame_with_an_unchanged_pose_writes_no_revision() {
    let (scene, n) = one_node();
    let handle = SceneHandle::new(scene);
    let player = ClipPlayer::new(vec![slide_clip(n)]);
    player.play("slide", true);
    player.advance(&handle, 0.25, false);
    let rev = handle.lock().revision();
    assert!(player.advance(&handle, 0.0, false), "still running");
    assert_eq!(
        handle.lock().revision(),
        rev,
        "the same pose is not a new revision"
    );
}

#[test]
fn a_frame_of_a_clip_is_one_revision_not_one_per_track() {
    let mut scene = Scene::new();
    let nodes: Vec<_> = (0..3)
        .map(|i| scene.add(Node::new(format!("n{i}"))))
        .collect();
    let handle = SceneHandle::new(scene);
    let tracks = nodes
        .iter()
        .map(|&n| translation_track(n, Interpolation::Linear, vec![Vec3::ZERO, Vec3::X]))
        .collect();
    let player = ClipPlayer::new(vec![AnimationClip::new("three", tracks).unwrap()]);
    player.play("three", false);
    let rev = handle.lock().revision();
    player.advance(&handle, 0.5, false);
    assert_eq!(
        handle.lock().revision() - rev,
        1,
        "three tracks, one frame, one revision"
    );
}

/// A bar made of two boxes: the lower one (y -1..0) on joint 0, the upper
/// one (y 0..1) on joint 1, which pivots at the origin.
fn arm() -> (Scene, iron_scene3d::NodeId) {
    let mut s = Scene::new();
    let half = Mesh::cuboid(Vec3::new(0.4, 1.0, 0.4));
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut skin = Vec::new();
    for (dy, joint) in [(-0.5f32, 0u16), (0.5, 1)] {
        let base = vertices.len() as u32;
        for v in half.vertices() {
            let mut v = *v;
            v.position[1] += dy;
            vertices.push(v);
            skin.push(SkinVertex {
                joints: [joint, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
        }
        indices.extend(half.indices().iter().map(|i| i + base));
    }
    let mesh = s.add_mesh(
        Mesh::new(vertices, indices)
            .unwrap()
            .with_skin(skin)
            .unwrap(),
    );
    let root = s.add(Node::new("root"));
    let bone = s.add_child(root, Node::new("bone")).unwrap();
    let skin = s.add_skin(Skin {
        joints: vec![root, bone],
        inverse_bind: vec![Mat4::IDENTITY; 2],
    });
    let m = s.add_material(Material::default());
    // The node's own transform is ignored for skinned meshes.
    s.add(
        Node::new("arm")
            .with_mesh(mesh, m)
            .with_skin(skin)
            .with_translation(Vec3::new(50.0, 0.0, 0.0)),
    );
    s.add(Node::new("sun").with_light(Light::directional(3.0)));
    s.set_ambient([0.3; 3]);
    (s, bone)
}

#[iron_wasm_test::gpu_test]
async fn skinning_bends_the_mesh_on_the_gpu() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    const SIZE: u32 = 64;
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 3.0);
    let vp = camera.view_projection(1.0);
    let covered = async |scene: &Scene, p: Vec3| {
        let target = RenderTarget::new(&device, SIZE, SIZE, 1);
        let mut r = SceneRenderer::new(&device, 1);
        r.render(
            &device,
            &queue,
            scene,
            &camera,
            &target,
            &RenderSettings::default(),
        )
        .unwrap();
        let img = read_texture_rgba_async(
            &device,
            &queue,
            target.color_texture(),
            [0, 0, SIZE, SIZE],
            true,
        )
        .await
        .unwrap();
        let n = vp.transform_point3(p);
        let (x, y) = (
            ((n.x * 0.5 + 0.5) * SIZE as f32) as u32,
            ((0.5 - n.y * 0.5) * SIZE as f32) as u32,
        );
        img.data[((y * SIZE + x) * 4 + 3) as usize] > 0
    };
    let (mut scene, bone) = arm();
    let up = Vec3::new(0.0, 0.7, 0.0);
    let right = Vec3::new(0.7, 0.0, 0.0);
    assert!(
        covered(&scene, up).await && !covered(&scene, right).await,
        "straight up first"
    );
    // Bend the bone: -90 degrees around Z turns +Y into +X.
    scene.set_transform(
        bone,
        Transform::IDENTITY.with_rotation(Quat::from_axis_angle(Vec3::Z, -FRAC_PI_2)),
    );
    assert!(
        !covered(&scene, up).await && covered(&scene, right).await,
        "the upper half now points right"
    );
    // The lower half did not move.
    assert!(covered(&scene, Vec3::new(0.0, -0.7, 0.0)).await);
}

// ---------------------------------------------------------------- glTF

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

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
fn gltf_animations_and_skins_load() {
    // One triangle on two joints, a rotation clip on the second joint.
    let pos = f32s(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    let joints: Vec<u8> = [0u16, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let weights = f32s(&[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.]);
    let ibm = f32s(&[
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0.,
        0., 0., 0., 1., 0., 0., -1., 0., 1.,
    ]);
    let times = f32s(&[0.0, 1.0]);
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let rots = f32s(&[0., 0., 0., 1., 0., 0., h, h]);
    let mut bin = Vec::new();
    let mut views = Vec::new();
    for part in [&pos, &joints, &weights, &ibm, &times, &rots] {
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            bin.len(),
            part.len()
        ));
        bin.extend_from_slice(part);
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],
        "nodes":[{{"name":"skinned","mesh":0,"skin":0}},{{"name":"root","children":[2]}},{{"name":"bone","translation":[0,1,0]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}}}]}}],
        "skins":[{{"joints":[1,2],"inverseBindMatrices":3}}],
        "animations":[{{"name":"wave","channels":[{{"sampler":0,"target":{{"node":2,"path":"rotation"}}}}],
          "samplers":[{{"input":4,"output":5,"interpolation":"LINEAR"}}]}}],
        "accessors":[
          {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
          {{"bufferView":1,"componentType":5123,"count":3,"type":"VEC4"}},
          {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"}},
          {{"bufferView":3,"componentType":5126,"count":2,"type":"MAT4"}},
          {{"bufferView":4,"componentType":5126,"count":2,"type":"SCALAR"}},
          {{"bufferView":5,"componentType":5126,"count":2,"type":"VEC4"}}],
        "bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        views.join(","),
        bin.len()
    );
    let mut scene = Scene::new();
    let import = load_glb(&mut scene, &glb(&json, &bin)).unwrap();
    assert_eq!(import.animations.len(), 1);
    let clip = &import.animations[0];
    assert_eq!(clip.name(), "wave");
    assert!((clip.duration() - 1.0).abs() < EPS);
    let skinned = scene.find_by_name("skinned").unwrap();
    let skin_id = scene.node(skinned).unwrap().skin().unwrap();
    let mesh = scene
        .mesh(scene.node(skinned).unwrap().mesh().unwrap())
        .unwrap();
    assert_eq!(mesh.skin().unwrap()[2].joints[0], 1);
    // In the bind pose every joint matrix is the identity.
    for m in scene.joint_matrices(skin_id).unwrap() {
        assert!(m.abs_diff_eq(&Mat4::IDENTITY, 1e-4), "{m:?}");
    }
    // Playing the clip to its end turns the bone 90 degrees around Z.
    clip.apply(&mut scene, 1.0);
    let bone = scene.find_by_name("bone").unwrap();
    let q = scene.node(bone).unwrap().transform().rotation;
    assert!(q.dot(Quat::from_axis_angle(Vec3::Z, FRAC_PI_2)).abs() > 1.0 - 1e-4);
    // The vertex on the bone (0, 1, 0) stays at the pivot; (1, 0, 0) on the root stays put.
    let mats = scene.joint_matrices(skin_id).unwrap();
    assert!(mats[1]
        .transform_point3(Vec3::new(0.0, 1.0, 0.0))
        .abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-4));
    assert!(mats[1]
        .transform_point3(Vec3::new(0.0, 2.0, 0.0))
        .abs_diff_eq(Vec3::new(-1.0, 1.0, 0.0), 1e-4));
}

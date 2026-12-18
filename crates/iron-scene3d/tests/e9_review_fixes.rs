//! Fixes in the 3D crate (alpha, wakes, GPU memory, hostile glTF, skinned
//! picking, joint indices, non-finite input, masked shadows). Each test
//! failed before its fix.

#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::paint::PaintCommand;
use iron_gpu_wgpu::{read_texture_rgba_async, GpuContext};
use iron_scene3d::{
    load_glb, load_gltf, Aabb, AlphaMode, Camera, ClipPlayer, GltfError, GpuJob, GpuSource, Image,
    Light, LinearRgba, Mat4, Material, Md3Scene3D, Mesh, Node, OrbitControls, Quat, Ray,
    RenderSettings, RenderTarget, Scene, SceneHandle, SceneRenderer, Skin, SkinVertex, TextureRef,
    Transform, Vec3,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// One GPU test at a time (drivers dislike parallel device creation).
static GPU: Mutex<()> = Mutex::new(());

async fn gpu() -> Result<GpuContext, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await?;
    let (device, queue) = adapter.request_device(&Default::default()).await?;
    Ok(GpuContext {
        device,
        queue,
        adapter_info: adapter.get_info(),
        surface_format: wgpu::TextureFormat::Bgra8UnormSrgb,
    })
}

/// Draws `scene` and reads the pixels back (RGBA8, `size` x `size`).
async fn shot(
    gpu: &GpuContext,
    scene: &Scene,
    camera: &Camera,
    size: u32,
) -> Result<Vec<u8>, String> {
    let target = RenderTarget::new(&gpu.device, size, size, 1);
    let mut renderer = SceneRenderer::new(&gpu.device, 1);
    renderer
        .render(
            &gpu.device,
            &gpu.queue,
            scene,
            camera,
            &target,
            &RenderSettings::default(),
        )
        .unwrap();
    Ok(read_texture_rgba_async(
        &gpu.device,
        &gpu.queue,
        target.color_texture(),
        [0, 0, size, size],
        true,
    )
    .await
    .map_err(|e| e.to_string())?
    .data)
}

fn pixel(data: &[u8], size: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let i = ((y * size + x) * 4) as usize;
    data.get(i..i + 4)?.try_into().ok()
}

// ------------------------------------------------- 1. opaque ignores alpha

#[iron_wasm_test::gpu_test(GPU)]
async fn an_opaque_material_is_solid_whatever_its_texture_alpha() -> TestResult {
    let gpu = gpu().await?;
    let mut scene = Scene::new();
    // A texture whose alpha is 0 everywhere, on an OPAQUE material.
    let image = scene.add_image(Image::new(1, 1, vec![255, 255, 255, 0])?);
    let material = scene.add_material(
        Material::color(LinearRgba::WHITE).with_base_color_texture(TextureRef::new(image)),
    );
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    scene.add(Node::new("box").with_mesh(mesh, material));
    scene.add(Node::new("sun").with_light(Light::directional(2.0)));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let px = shot(&gpu, &scene, &camera, 32).await?;
    let [r, g, b, a] = pixel(&px, 32, 16, 16).ok_or("pixel")?;
    assert_eq!(a, 255, "opaque surface, alpha {a}");
    assert!(r > 40 && g > 40 && b > 40, "lit white: {r} {g} {b}");
    Ok(())
}

// ----------------------------------------------------- 2. wakes per view

fn small_scene() -> SceneHandle {
    let mut s = Scene::new();
    let m = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let mat = s.add_material(Material::default());
    s.add(Node::new("box").with_mesh(m, mat));
    SceneHandle::new(s)
}

#[test]
fn registering_the_wake_again_replaces_it_and_drop_removes_it() -> TestResult {
    let handle = small_scene();
    let node = handle.lock().find_by_name("box").ok_or("box")?;
    let player = ClipPlayer::new(vec![iron_scene3d::AnimationClip::new(
        "slide",
        vec![iron_scene3d::Track {
            node,
            times: vec![0.0, 1.0],
            values: iron_scene3d::TrackValues::Translation(vec![Vec3::ZERO, Vec3::X]),
            interpolation: iron_scene3d::Interpolation::Linear,
        }],
    )
    .unwrap()]);
    let source: GpuSource = Arc::new(|_: GpuJob| {});
    let mut view =
        Md3Scene3D::new(handle.clone(), Camera::default(), source).with_player(player.clone());
    let woke = Arc::new(AtomicUsize::new(0));
    // The host registers again after every structural change.
    for _ in 0..5 {
        let w = woke.clone();
        view.set_wakeup_notifier(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));
    }
    handle.edit(|s| s.set_ambient([0.2; 3]));
    assert_eq!(woke.load(Ordering::Relaxed), 1, "one wake per scene edit");
    player.play("slide", false);
    assert_eq!(woke.load(Ordering::Relaxed), 2, "one wake per play");
    drop(view);
    handle.edit(|s| s.set_ambient([0.4; 3]));
    player.play("slide", false);
    assert_eq!(
        woke.load(Ordering::Relaxed),
        2,
        "a dropped view is not woken"
    );
    Ok(())
}

// ------------------------------------------ 3. dropped view frees the GPU

#[iron_wasm_test::gpu_test(GPU)]
async fn dropping_the_only_view_frees_its_gpu_state() -> TestResult {
    let gpu = gpu().await?;
    let jobs: Arc<Mutex<Vec<GpuJob>>> = Arc::new(Mutex::new(Vec::new()));
    let q = jobs.clone();
    let source: GpuSource =
        Arc::new(move |job| q.lock().unwrap_or_else(|p| p.into_inner()).push(job));
    let view = Md3Scene3D::new(small_scene(), Camera::default(), source).with_size(64.0, 48.0);
    let rect = LayoutRect::new(0.0, 0.0, 64.0, 48.0);
    let mut out: Vec<PaintCommand> = Vec::new();
    view.ordered_paint(
        rect,
        rect,
        &ThemeManager::default(),
        &[],
        &[],
        false,
        &mut out,
    );
    let queued: Vec<GpuJob> = std::mem::take(&mut *jobs.lock().unwrap_or_else(|p| p.into_inner()));
    assert_eq!(queued.len(), 1);
    for job in queued {
        job(&gpu);
    }
    assert_eq!(iron_scene3d::widget::live_view_count(), 1);
    drop(view);
    assert_eq!(
        iron_scene3d::widget::live_view_count(),
        0,
        "closing the only view gives its GPU memory back at once"
    );
    Ok(())
}

// ------------------------------------------------ 4. glTF decode budget

#[test]
fn a_hostile_gltf_stops_at_the_decode_budget() {
    // Three accessors with no buffer view, 192 MiB of zeros each, as
    // keyframe times: under the per-accessor cap, over the file budget.
    let big = r#"{"componentType":5126,"count":50331648,"type":"SCALAR"}"#;
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"n"}}],
        "animations":[{{"channels":[
          {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
          {{"sampler":1,"target":{{"node":0,"path":"translation"}}}},
          {{"sampler":2,"target":{{"node":0,"path":"translation"}}}}],
          "samplers":[{{"input":0,"output":3}},{{"input":1,"output":3}},{{"input":2,"output":3}}]}}],
        "accessors":[{big},{big},{big},{{"componentType":5126,"count":1,"type":"VEC3"}}]}}"#
    );
    let mut scene = Scene::new();
    let result = load_gltf(&mut scene, json.as_bytes(), &mut |_| None);
    assert_eq!(result.err(), Some(GltfError::TooLarge));
}

// ------------------------------------------ 5. skinned picking and bounds

#[test]
fn a_skinned_mesh_is_picked_and_framed_where_it_is_drawn() -> TestResult {
    let mut s = Scene::new();
    let weights = vec![
        SkinVertex {
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        24
    ];
    let mesh = s.add_mesh(Mesh::cuboid(Vec3::ONE).with_skin(weights)?);
    let joint = s.add(Node::new("joint").with_translation(Vec3::new(5.0, 0.0, 0.0)));
    let skin = s.add_skin(Skin {
        joints: vec![joint],
        inverse_bind: vec![Mat4::IDENTITY],
    });
    let m = s.add_material(Material::default());
    // The node's own transform is ignored when drawn skinned: the box is
    // drawn around the joint, at x = 5.
    let id = s.add(
        Node::new("skinned")
            .with_mesh(mesh, m)
            .with_skin(skin)
            .with_translation(Vec3::new(50.0, 0.0, 0.0)),
    );
    let at_joint = Ray::new(Vec3::new(5.0, 0.0, 10.0), -Vec3::Z).ok_or("ray")?;
    let hit = s.raycast(&at_joint).ok_or("the drawn box is hit")?;
    assert_eq!(hit.node, id);
    assert!((hit.distance - 9.5).abs() < 1e-3, "{}", hit.distance);
    let at_node = Ray::new(Vec3::new(50.0, 0.0, 10.0), -Vec3::Z).ok_or("ray")?;
    assert!(
        s.raycast(&at_node).is_none(),
        "nothing is drawn at the node"
    );
    let b = s.bounds().ok_or("bounds")?;
    assert!(
        b.center().abs_diff_eq(Vec3::new(5.0, 0.0, 0.0), 1e-4),
        "{b:?}"
    );
    let wb = s.world_bounds(id).ok_or("world bounds")?;
    assert!(
        wb.center().abs_diff_eq(Vec3::new(5.0, 0.0, 0.0), 1e-4),
        "{wb:?}"
    );
    // The pose follows the joint.
    s.set_transform(
        joint,
        Transform::from_translation(Vec3::new(-3.0, 0.0, 0.0)),
    );
    let moved = Ray::new(Vec3::new(-3.0, 0.0, 10.0), -Vec3::Z).ok_or("ray")?;
    assert_eq!(s.raycast(&moved).map(|h| h.node), Some(id));
    Ok(())
}

// --------------------------------------------- glTF with a skin (6 and 7)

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

/// One triangle on a two-joint skin, with a rotation clip.
fn skinned_glb(
    joints: [u16; 12],
    weights: [f32; 12],
    ibm: [f32; 32],
    times: [f32; 2],
    rots: [f32; 8],
) -> Vec<u8> {
    let pos = f32s(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    let joints: Vec<u8> = joints.iter().flat_map(|v| v.to_le_bytes()).collect();
    let parts = [
        pos,
        joints,
        f32s(&weights),
        f32s(&ibm),
        f32s(&times),
        f32s(&rots),
    ];
    let mut bin = Vec::new();
    let mut views = Vec::new();
    for part in &parts {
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
    glb(&json, &bin)
}

const JOINTS: [u16; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
const WEIGHTS: [f32; 12] = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];
const IBM: [f32; 32] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., //
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -1., 0., 1.,
];
const TIMES: [f32; 2] = [0.0, 1.0];
const ROTS: [f32; 8] = [0., 0., 0., 1., 0., 0., 0.707_106_77, 0.707_106_77];

#[test]
fn the_skin_fixture_loads() -> TestResult {
    let mut scene = Scene::new();
    load_glb(&mut scene, &skinned_glb(JOINTS, WEIGHTS, IBM, TIMES, ROTS))?;
    Ok(())
}

#[test]
fn a_joint_index_past_the_skin_is_refused() -> TestResult {
    // Vertex 2 on joint 3 with full weight: the skin has 2 joints.
    let mut joints = JOINTS;
    if let Some(j) = joints.get_mut(8) {
        *j = 3;
    }
    let mut scene = Scene::new();
    let result = load_glb(&mut scene, &skinned_glb(joints, WEIGHTS, IBM, TIMES, ROTS));
    assert!(matches!(result, Err(GltfError::Invalid(_))), "{result:?}");
    // Past the end but with weight 0: it moves nothing, so it loads, on joint 0.
    let mut joints = JOINTS;
    if let Some(j) = joints.get_mut(9) {
        *j = 7;
    }
    let mut scene = Scene::new();
    load_glb(&mut scene, &skinned_glb(joints, WEIGHTS, IBM, TIMES, ROTS))?;
    let node = scene.find_by_name("skinned").ok_or("node")?;
    let mesh = scene
        .node(node)
        .and_then(Node::mesh)
        .and_then(|m| scene.mesh(m))
        .ok_or("mesh")?;
    assert_eq!(mesh.max_joint(), 1);
    Ok(())
}

// ------------------------------------------------- 7. non-finite numbers

#[test]
fn non_finite_animation_and_bind_values_are_refused() {
    let load = |bytes: Vec<u8>| load_glb(&mut Scene::new(), &bytes);
    let mut ibm = IBM;
    if let Some(v) = ibm.get_mut(20) {
        *v = f32::NAN;
    }
    assert!(
        load(skinned_glb(JOINTS, WEIGHTS, ibm, TIMES, ROTS)).is_err(),
        "NaN inverse bind"
    );
    assert!(
        load(skinned_glb(JOINTS, WEIGHTS, IBM, [0.0, f32::NAN], ROTS)).is_err(),
        "NaN time"
    );
    assert!(
        load(skinned_glb(
            JOINTS,
            WEIGHTS,
            IBM,
            [0.0, f32::INFINITY],
            ROTS
        ))
        .is_err(),
        "infinite time"
    );
    let mut rots = ROTS;
    if let Some(v) = rots.get_mut(6) {
        *v = f32::NAN;
    }
    assert!(
        load(skinned_glb(JOINTS, WEIGHTS, IBM, TIMES, rots)).is_err(),
        "NaN rotation"
    );
}

#[test]
fn framing_a_non_finite_box_leaves_the_orbit_as_it_was() {
    let mut o = OrbitControls::default();
    let before = o;
    for bad in [
        Aabb {
            min: Vec3::new(f32::NAN, 0.0, 0.0),
            max: Vec3::ONE,
        },
        Aabb {
            min: Vec3::ZERO,
            max: Vec3::new(1.0, f32::INFINITY, 1.0),
        },
    ] {
        o.frame(&bad, 0.8);
        assert!(o.target.is_finite() && o.distance.is_finite(), "{o:?}");
        assert_eq!(o, before);
    }
}

// ------------------------------------------------- 8. masked shadows

/// The rotation that aims a node's -Z along `dir`.
fn aim(dir: Vec3) -> Result<Quat, &'static str> {
    let view = Mat4::look_at_rh(Vec3::ZERO, dir, Vec3::Y).ok_or("aim")?;
    Ok(view.inverse().ok_or("aim")?.to_trs().1)
}

#[iron_wasm_test::gpu_test(GPU)]
async fn a_fully_cut_out_mask_casts_no_shadow() -> TestResult {
    let gpu = gpu().await?;
    const SIZE: u32 = 96;
    let scene = |caster: Material| -> Result<Scene, &'static str> {
        let mut s = Scene::new();
        s.set_ambient([0.05; 3]);
        let floor = s.add_mesh(Mesh::plane(8.0));
        let cube = s.add_mesh(Mesh::cuboid(Vec3::ONE));
        let white = s
            .add_material(Material::color(LinearRgba::new(0.8, 0.8, 0.8, 1.0)).with_roughness(1.0));
        let caster = s.add_material(caster);
        s.add(Node::new("floor").with_mesh(floor, white));
        s.add(
            Node::new("cube")
                .with_mesh(cube, caster)
                .with_translation(Vec3::new(0.0, 1.5, 0.0)),
        );
        s.add(
            Node::new("sun")
                .with_transform(Transform::IDENTITY.with_rotation(aim(Vec3::new(0.5, -1.0, 0.0))?))
                .with_light(Light::directional(2.5).with_shadows(true)),
        );
        Ok(s)
    };
    let camera = Camera::orthographic(Vec3::new(0.0, 10.0, 0.01), Vec3::ZERO, 6.0);
    let vp = camera.view_projection(1.0);
    let at = |p: Vec3| {
        let n = vp.transform_point3(p);
        (
            ((n.x * 0.5 + 0.5) * SIZE as f32) as u32,
            ((0.5 - n.y * 0.5) * SIZE as f32) as u32,
        )
    };
    let luma = |d: &[u8], (x, y): (u32, u32)| {
        pixel(d, SIZE, x, y).map_or(0, |[r, g, b, _]| u32::from(r) + u32::from(g) + u32::from(b))
    };
    let in_shadow = at(Vec3::new(1.0, 0.0, 0.0));
    let open_floor = at(Vec3::new(-2.5, 0.0, 2.0));
    // Control: a solid cube darkens the spot.
    let solid = shot(&gpu, &scene(Material::default())?, &camera, SIZE).await?;
    assert!(luma(&solid, in_shadow) * 3 < luma(&solid, open_floor));
    // Alpha 0.2 under a 0.5 cutoff: the whole cube is cut away, so the
    // light reaches the floor.
    let cut = Material::color(LinearRgba::new(1.0, 1.0, 1.0, 0.2))
        .with_alpha_mode(AlphaMode::Mask { cutoff: 0.5 });
    let masked = shot(&gpu, &scene(cut)?, &camera, SIZE).await?;
    let (spot, lit) = (luma(&masked, in_shadow), luma(&masked, open_floor));
    assert!(
        spot.abs_diff(lit) < 10,
        "no shadow under a cut-out: {spot} vs {lit}"
    );
    Ok(())
}

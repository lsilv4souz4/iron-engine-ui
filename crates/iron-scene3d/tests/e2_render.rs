//! E2: PBR drawing on the GPU, proven by reading the pixels back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    AlphaMode, Camera, Light, LinearRgba, Material, Mesh, Node, Quat, RenderSettings, RenderTarget,
    Scene, SceneRenderer, Transform, Vec3,
};
use std::sync::Mutex;

const SIZE: u32 = 64;

/// One GPU test at a time on native (drivers dislike parallel device
/// creation); `gpu_test` holds it.
static GPU: Mutex<()> = Mutex::new(());

async fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("a GPU adapter (these tests prove pixels, they cannot be skipped)");
    adapter
        .request_device(&Default::default())
        .await
        .expect("device")
}

struct Image {
    px: Vec<u8>,
    w: u32,
}

impl Image {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }
    fn luma(&self, x: u32, y: u32) -> u32 {
        let [r, g, b, _] = self.at(x, y);
        u32::from(r) + u32::from(g) + u32::from(b)
    }
}

async fn draw(scene: &Scene, camera: &Camera, samples: u32) -> Image {
    let (device, queue) = device().await;
    let target = RenderTarget::new(&device, SIZE, SIZE, samples);
    let mut renderer = SceneRenderer::new(&device, samples);
    let stats = renderer
        .render(
            &device,
            &queue,
            scene,
            camera,
            &target,
            &RenderSettings::default(),
        )
        .unwrap();
    assert!(stats.draws > 0, "nothing drawn: {stats:?}");
    let img = read_texture_rgba_async(
        &device,
        &queue,
        target.color_texture(),
        [0, 0, SIZE, SIZE],
        true,
    )
    .await
    .unwrap();
    Image {
        px: img.data,
        w: SIZE,
    }
}

/// A red sphere lit from the camera's upper right.
fn sphere_scene() -> (Scene, Camera) {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::sphere(1.0, 48, 24));
    let red = scene.add_material(Material::color(LinearRgba::hex(0xD03020)).with_roughness(0.6));
    scene.add(Node::new("ball").with_mesh(mesh, red));
    // The sun at the camera side, pointing at the origin (its -Z).
    let aim = Quat::from_axis_angle(Vec3::Y, 0.4) * Quat::from_axis_angle(Vec3::X, -0.4);
    scene.add(
        Node::new("sun")
            .with_transform(Transform::IDENTITY.with_rotation(aim))
            .with_light(Light::directional(3.0)),
    );
    let camera = Camera::perspective(Vec3::new(0.0, 0.0, 3.2), Vec3::ZERO, 45.0);
    (scene, camera)
}

#[iron_wasm_test::gpu_test(GPU)]
async fn lit_sphere_is_red_bright_in_the_middle_and_transparent_around() {
    let (scene, camera) = sphere_scene();
    let img = draw(&scene, &camera, 1).await;
    let c = SIZE / 2;
    let [r, g, b, a] = img.at(c, c);
    assert_eq!(a, 255, "center is solid");
    assert!(
        r > 120 && r > g * 2 && r > b * 2,
        "center is red: {r} {g} {b}"
    );
    // Near the silhouette the surface turns away from the light: darker.
    let edge_x = (0..c).rev().find(|x| img.at(*x, c)[3] == 0).unwrap_or(0) + 2;
    assert!(
        img.luma(c, c) > img.luma(edge_x, c),
        "lit center brighter than the left rim"
    );
    // The corners stay transparent (premultiplied clear).
    assert_eq!(img.at(0, 0)[3], 0);
    assert_eq!(img.at(SIZE - 1, SIZE - 1)[3], 0);
}

#[iron_wasm_test::gpu_test(GPU)]
async fn without_lights_only_ambient_and_emissive_show() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::splat(1.2)));
    let dark = scene.add_material(Material::color(LinearRgba::WHITE));
    let glow =
        scene.add_material(Material::color(LinearRgba::BLACK).with_emissive([0.0, 0.8, 0.0]));
    scene.add(
        Node::new("dark")
            .with_mesh(mesh, dark)
            .with_translation(Vec3::new(-0.8, 0.0, 0.0)),
    );
    scene.add(
        Node::new("glow")
            .with_mesh(mesh, glow)
            .with_translation(Vec3::new(0.8, 0.0, 0.0)),
    );
    scene.set_ambient([0.0; 3]);
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let img = draw(&scene, &camera, 1).await;
    let left = img.at(SIZE / 4, SIZE / 2);
    let right = img.at(SIZE * 3 / 4, SIZE / 2);
    assert_eq!(left[3], 255);
    assert!(
        left[0] < 8 && left[1] < 8 && left[2] < 8,
        "no light, no ambient: black {left:?}"
    );
    assert!(
        right[1] > 150 && right[0] < 20,
        "emissive green shows without lights {right:?}"
    );
}

#[iron_wasm_test::gpu_test(GPU)]
async fn nearer_box_hides_the_sphere_behind_it() {
    let (mut scene, camera) = sphere_scene();
    let cube = scene.add_mesh(Mesh::cuboid(Vec3::splat(0.5)));
    let blue = scene.add_material(Material::color(LinearRgba::hex(0x2040E0)));
    // Added after the sphere but nearer: depth test must keep it in front.
    scene.add(
        Node::new("front")
            .with_mesh(cube, blue)
            .with_translation(Vec3::new(0.0, 0.0, 1.5)),
    );
    let img = draw(&scene, &camera, 4).await;
    let [r, _, b, a] = img.at(SIZE / 2, SIZE / 2);
    assert_eq!(a, 255);
    assert!(b > r, "the blue box is in front: r {r} b {b}");
}

#[iron_wasm_test::gpu_test(GPU)]
async fn half_transparent_glass_lets_the_sphere_through() {
    let (mut scene, camera) = sphere_scene();
    let pane = scene.add_mesh(Mesh::cuboid(Vec3::new(3.0, 3.0, 0.05)));
    let glass = scene.add_material(
        Material::color(LinearRgba::new(0.0, 0.0, 1.0, 0.5)).with_alpha_mode(AlphaMode::Blend),
    );
    scene.add(
        Node::new("glass")
            .with_mesh(pane, glass)
            .with_translation(Vec3::new(0.0, 0.0, 1.6)),
    );
    let img = draw(&scene, &camera, 1).await;
    let [r, _, b, a] = img.at(SIZE / 2, SIZE / 2);
    assert_eq!(a, 255);
    assert!(
        r > 30 && b > 30,
        "red sphere mixed with blue glass: r {r} b {b}"
    );
    // Outside the sphere the glass alone is half transparent.
    let corner = img.at(2, 2);
    assert!((100..=160).contains(&corner[3]), "glass alpha {corner:?}");
}

#[iron_wasm_test::gpu_test(GPU)]
async fn second_render_of_an_unchanged_scene_does_nothing() {
    let (device, queue) = device().await;
    let (mut scene, camera) = sphere_scene();
    let target = RenderTarget::new(&device, SIZE, SIZE, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings::default();
    let first = renderer
        .render_if_changed(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap()
        .unwrap();
    assert_eq!(first.uploads, 1);
    // Same inputs: no work at all.
    assert!(renderer
        .render_if_changed(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap()
        .is_none());
    // Moving the camera draws again, without re-uploading the mesh.
    let moved = Camera {
        eye: Vec3::new(0.5, 0.0, 3.2),
        ..camera
    };
    let again = renderer
        .render_if_changed(&device, &queue, &scene, &moved, &target, &settings)
        .unwrap()
        .unwrap();
    assert_eq!(again.uploads, 0);
    // A scene change draws again too.
    let ball = scene.find_by_name("ball").unwrap();
    scene.set_transform(ball, Transform::from_translation(Vec3::X * 0.1));
    assert!(renderer
        .render_if_changed(&device, &queue, &scene, &moved, &target, &settings)
        .unwrap()
        .is_some());
    assert_eq!(renderer.gpu_mesh_count(), 1);
}

#[test]
fn shapes_wind_counter_clockwise_from_outside() {
    for (name, mesh) in [
        ("cuboid", Mesh::cuboid(Vec3::new(1.0, 2.0, 3.0))),
        ("sphere", Mesh::sphere(1.0, 16, 8)),
        ("plane", Mesh::plane(2.0)),
    ] {
        let v = mesh.vertices();
        for t in mesh.indices().as_chunks::<3>().0 {
            let p = |i: u32| Vec3::from_array(v[i as usize].position);
            let n = Vec3::from_array(v[t[0] as usize].normal)
                + Vec3::from_array(v[t[1] as usize].normal)
                + Vec3::from_array(v[t[2] as usize].normal);
            let face = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
            if face.length() < 1e-9 {
                continue; // degenerate sliver at a sphere pole
            }
            assert!(face.dot(n) > 0.0, "{name}: triangle {t:?} winds clockwise");
        }
    }
}

#[test]
fn raycast_uses_the_mesh_triangles() {
    let mut scene = Scene::new();
    let ball = scene.add_mesh(Mesh::sphere(1.0, 32, 16));
    let m = scene.add_material(Material::default());
    let id = scene.add(Node::new("ball").with_mesh(ball, m));
    // Through a corner of the bounding box but outside the sphere: a miss.
    let corner = iron_scene3d::Ray::new(Vec3::new(0.9, 0.9, 5.0), -Vec3::Z).unwrap();
    assert!(scene.raycast(&corner).is_none());
    let center = iron_scene3d::Ray::new(Vec3::new(0.0, 0.0, 5.0), -Vec3::Z).unwrap();
    let hit = scene.raycast(&center).unwrap();
    assert_eq!(hit.node, id);
    assert!((hit.distance - 4.0).abs() < 0.01, "{}", hit.distance);
}

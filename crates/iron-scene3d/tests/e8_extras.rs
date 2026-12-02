//! Instancing, the sky environment (simple IBL) and FXAA.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`. (This file has only `gpu_test`s, so the macro
// import is unused here.)
#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    Camera, Environment, LinearRgba, Material, Mesh, Node, Ray, RenderSettings, RenderStats,
    RenderTarget, Scene, SceneRenderer, ToneMapping, Transform, Vec3,
};

const SIZE: u32 = 64;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

async fn gpu() -> Gpu {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    Gpu { device, queue }
}

async fn shot(
    g: &Gpu,
    scene: &Scene,
    camera: &Camera,
    samples: u32,
    settings: &RenderSettings,
) -> (RenderStats, Vec<u8>) {
    let target = RenderTarget::new(&g.device, SIZE, SIZE, samples);
    let mut r = SceneRenderer::new(&g.device, samples);
    let stats = r
        .render(&g.device, &g.queue, scene, camera, &target, settings)
        .unwrap();
    let img = read_texture_rgba_async(
        &g.device,
        &g.queue,
        target.color_texture(),
        [0, 0, SIZE, SIZE],
        true,
    )
    .await
    .unwrap();
    (stats, img.data)
}

fn px(d: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [d[i], d[i + 1], d[i + 2], d[i + 3]]
}

#[iron_wasm_test::gpu_test]
async fn instances_draw_many_copies_in_one_call_and_can_be_clicked() {
    let g = gpu().await;
    let mut scene = Scene::new();
    scene.set_ambient([1.0; 3]);
    let cube = scene.add_mesh(Mesh::cuboid(Vec3::splat(0.6)));
    let m = scene.add_material(Material::color(LinearRgba::WHITE));
    let row = scene.add(
        Node::new("row").with_mesh(cube, m).with_instances(
            [-2.0f32, 0.0, 2.0]
                .iter()
                .map(|x| Transform::from_translation(Vec3::new(*x, 0.0, 0.0)))
                .collect(),
        ),
    );
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 6.0);
    let (stats, img) = shot(&g, &scene, &camera, 1, &RenderSettings::default()).await;
    assert_eq!(stats.draws, 1, "one draw call");
    assert_eq!(stats.instances, 3);
    assert_eq!(stats.triangles, 36);
    // x = -2, 0, 2 map to pixels 32 +- 21.3; gaps at +-1 are empty.
    for x in [11, 32, 53] {
        assert_eq!(px(&img, x, 32)[3], 255, "a copy at pixel {x}");
    }
    for x in [21, 43] {
        assert_eq!(px(&img, x, 32)[3], 0, "a gap at pixel {x}");
    }
    // A click on the right copy says which instance it was.
    let hit = scene
        .raycast(&Ray::new(Vec3::new(2.0, 0.0, 10.0), -Vec3::Z).unwrap())
        .unwrap();
    assert_eq!((hit.node, hit.instance), (row, Some(2)));
    assert!(scene
        .raycast(&Ray::new(Vec3::new(1.0, 0.0, 10.0), -Vec3::Z).unwrap())
        .is_none());
}

#[iron_wasm_test::gpu_test]
async fn the_sky_lights_smooth_metal() {
    let g = gpu().await;
    let make = |env: Option<Environment>| {
        let mut scene = Scene::new();
        scene.set_ambient([0.0; 3]);
        scene.set_environment(env);
        let ball = scene.add_mesh(Mesh::sphere(1.0, 32, 16));
        let chrome = scene.add_material(Material::metal(LinearRgba::new(0.9, 0.9, 0.9, 1.0), 0.05));
        scene.add(Node::new("ball").with_mesh(ball, chrome));
        scene
    };
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 2.5);
    let settings = RenderSettings {
        tone_mapping: ToneMapping::None,
        ..RenderSettings::default()
    };
    let dark = shot(&g, &make(None), &camera, 1, &settings).await.1;
    let sky = Environment::sky([0.2, 0.4, 1.0], [0.9, 0.9, 0.9], [0.4, 0.25, 0.1]);
    let lit = shot(&g, &make(Some(sky)), &camera, 1, &settings).await.1;
    // Without lights or sky, smooth metal reflects nothing: black.
    let c = px(&dark, 32, 32);
    assert!(c[0] < 5 && c[1] < 5 && c[2] < 5, "{c:?}");
    // With the sky, the top of the ball mirrors the blue zenith and the
    // bottom the brown ground.
    let top = px(&lit, 32, 10);
    let bottom = px(&lit, 32, 54);
    assert!(
        top[2] > top[0] + 30,
        "the top looks up into the blue: {top:?}"
    );
    assert!(
        bottom[0] > bottom[2] + 20,
        "the bottom sees the ground: {bottom:?}"
    );
}

#[iron_wasm_test::gpu_test]
async fn fxaa_softens_jagged_edges_and_leaves_flat_areas_alone() {
    let g = gpu().await;
    let mut scene = Scene::new();
    scene.set_ambient([1.0; 3]);
    let plane = scene.add_mesh(Mesh::plane(2.0));
    let m = scene.add_material(Material::color(LinearRgba::WHITE).with_double_sided(true));
    // A square turned 30 degrees: slanted, stair-stepped edges.
    scene.add(Node::new("square").with_mesh(plane, m).with_transform(
        Transform::IDENTITY.with_rotation(
            iron_scene3d::Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2)
                * iron_scene3d::Quat::from_axis_angle(Vec3::Y, 0.52),
        ),
    ));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let base = RenderSettings {
        clear: [0.0, 0.0, 0.0, 1.0],
        tone_mapping: ToneMapping::None,
        ..RenderSettings::default()
    };
    let hard = shot(&g, &scene, &camera, 1, &base).await.1;
    let soft = shot(
        &g,
        &scene,
        &camera,
        1,
        &RenderSettings { fxaa: true, ..base },
    )
    .await
    .1;
    let partial = |d: &[u8]| {
        d.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (25..230).contains(&p[1]))
            .count()
    };
    let (before, after) = (partial(&hard), partial(&soft));
    assert!(
        before < 10,
        "without anti-aliasing the edge is hard: {before}"
    );
    assert!(
        after > before + 40,
        "FXAA blends the edge: {after} vs {before}"
    );
    // The middle of the square and the empty corner do not change.
    assert_eq!(px(&hard, 32, 32), px(&soft, 32, 32));
    assert_eq!(px(&hard, 1, 1), px(&soft, 1, 1));
}

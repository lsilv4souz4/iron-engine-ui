//! The renderer says so when it cannot draw, and a view with a stopped
//! player is idle. Each test failed before its fix.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::widget::{EventResponse, Widget};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_scene3d::render::SceneRenderError;
use iron_scene3d::{
    Camera, Image, Light, LinearRgba, Material, Md3Scene3D, Mesh, Node, RenderSettings,
    RenderTarget, Scene, SceneRenderer, TextureRef, Vec3,
};
use std::sync::Mutex;

static GPU: Mutex<()> = Mutex::new(());

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn device(
    max_buffer: Option<u64>,
) -> Result<(wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await?;
    let mut limits = wgpu::Limits::default().using_resolution(adapter.limits());
    if let Some(max) = max_buffer {
        limits.max_buffer_size = max;
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        })
        .await?;
    Ok((device, queue))
}

fn box_scene() -> (Scene, Camera) {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    let material = scene.add_material(Material::color(LinearRgba::WHITE));
    scene.add(Node::new("box").with_mesh(mesh, material));
    scene.add(Node::new("sun").with_light(Light::directional(2.0)));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    (scene, camera)
}

// A 4-sample target and a 1-sample renderer cannot draw; the frame must
// not be remembered as done.
#[iron_wasm_test::gpu_test(GPU)]
async fn a_target_the_renderer_cannot_draw_is_not_marked_as_drawn() -> TestResult {
    let (device, queue) = device(None).await?;
    let (scene, camera) = box_scene();
    let target = RenderTarget::new(&device, 16, 16, 4);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings::default();
    let result = renderer.render(&device, &queue, &scene, &camera, &target, &settings);
    assert_eq!(
        result.unwrap_err(),
        SceneRenderError::SampleCountMismatch {
            target: 4,
            renderer: 1
        }
    );
    assert!(
        renderer.needs_render(&scene, &camera, &target, &settings),
        "nothing was drawn, so the view still needs a frame"
    );
    Ok(())
}

// Lights past the limit are counted.
#[iron_wasm_test::gpu_test(GPU)]
async fn lights_over_the_limit_are_counted() -> TestResult {
    let (device, queue) = device(None).await?;
    let (mut scene, camera) = box_scene();
    for i in 0..19 {
        scene.add(Node::new(format!("lamp{i}")).with_light(Light::point(1.0)));
    }
    let target = RenderTarget::new(&device, 16, 16, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let stats = renderer
        .render(
            &device,
            &queue,
            &scene,
            &camera,
            &target,
            &RenderSettings::default(),
        )
        .unwrap();
    assert_eq!(stats.lights, 16);
    assert_eq!(stats.lights_dropped, 4, "20 lights, 16 kept");
    Ok(())
}

// A mesh larger than the device's buffer limit.
#[iron_wasm_test::gpu_test(GPU)]
async fn a_mesh_over_the_buffer_limit_is_an_error_not_a_gpu_validation_failure() -> TestResult {
    let (device, queue) = device(Some(4096)).await?;
    // WebGPU raises a limit asked below its default back to the default, so
    // the browser device may allow far more than 4096 bytes: then there is
    // no over-limit mesh to test.
    if device.limits().max_buffer_size != 4096 {
        eprintln!("SKIPPED (buffer limit raised): the device allows more than 4096 bytes");
        return Ok(());
    }
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::sphere(1.0, 48, 24));
    let material = scene.add_material(Material::color(LinearRgba::WHITE));
    scene.add(Node::new("ball").with_mesh(mesh, material));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let target = RenderTarget::new(&device, 16, 16, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = renderer.render(
        &device,
        &queue,
        &scene,
        &camera,
        &target,
        &RenderSettings::default(),
    );
    let error = scope.pop().await;
    assert!(
        matches!(
            result,
            Err(SceneRenderError::MeshTooLarge { limit: 4096, .. })
        ),
        "{result:?}"
    );
    assert!(error.is_none(), "the GPU saw an invalid buffer: {error:?}");
    Ok(())
}

// An image id the scene does not have.
#[iron_wasm_test::gpu_test(GPU)]
async fn a_texture_whose_image_is_missing_is_counted() -> TestResult {
    let (device, queue) = device(None).await?;
    let mut other = Scene::new();
    let foreign = other.add_image(Image::new(2, 2, vec![200; 16])?);
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    let material = scene.add_material(
        Material::color(LinearRgba::WHITE).with_base_color_texture(TextureRef::new(foreign)),
    );
    scene.add(Node::new("box").with_mesh(mesh, material));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let target = RenderTarget::new(&device, 16, 16, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let stats = renderer
        .render(
            &device,
            &queue,
            &scene,
            &camera,
            &target,
            &RenderSettings::default(),
        )
        .unwrap();
    assert_eq!(stats.missing_images, 1);
    Ok(())
}

// Holding an arrow key keeps the yaw in one turn.
#[test]
fn holding_an_arrow_key_keeps_the_yaw_within_one_turn() {
    let (scene, camera) = box_scene();
    let mut view = Md3Scene3D::new(
        iron_scene3d::SceneHandle::new(scene),
        camera,
        std::sync::Arc::new(|_: iron_scene3d::GpuJob| {}),
    );
    let rect = LayoutRect::new(0.0, 0.0, 160.0, 120.0);
    for _ in 0..500 {
        let key = DomEvent::new(DomEventKind::KeyDown {
            key_code: 39, // right
            shift: false,
            ctrl: false,
            alt: false,
        });
        assert_eq!(view.handle_event(&key, rect), EventResponse::Consumed);
    }
    let yaw = view.orbit().yaw;
    assert!(
        (0.0..std::f32::consts::TAU).contains(&yaw),
        "yaw grew without bound: {yaw}"
    );
}

// A view whose player is stopped (or paused, or finished) is idle.
#[test]
fn a_view_with_a_stopped_player_is_idle_and_wakes_on_play() {
    use iron_scene3d::{AnimationClip, ClipPlayer, Interpolation, Track, TrackValues};
    let mut scene = Scene::new();
    let node = scene.add(Node::new("n"));
    let handle = iron_scene3d::SceneHandle::new(scene);
    let clip = AnimationClip::new(
        "slide",
        vec![Track {
            node,
            times: vec![0.0, 1.0],
            values: TrackValues::Translation(vec![Vec3::ZERO, Vec3::X]),
            interpolation: Interpolation::Linear,
        }],
    )
    .unwrap();
    let player = ClipPlayer::new(vec![clip]);
    let mut view = Md3Scene3D::new(
        handle,
        Camera::default(),
        std::sync::Arc::new(|_: iron_scene3d::GpuJob| {}),
    )
    .with_player(player.clone());
    view.set_wakeup_notifier(std::sync::Arc::new(|| {}));
    // Let the first-frame marks settle.
    while view.tick(0.016) {}
    view.dirty_flags().unwrap().settle_tick();
    assert!(view.tick_idle(), "stopped player: the view costs nothing");
    player.play("slide", false);
    assert!(!view.tick_idle(), "a playing clip needs ticks");
    assert!(view.tick(0.5));
    player.pause();
    assert!(view.tick_idle(), "paused: idle again");
    player.resume();
    assert!(!view.tick_idle());
    assert!(!view.tick(5.0), "the clip ended");
    view.dirty_flags().unwrap().settle_tick(); // what the scheduler does
    assert!(view.tick_idle(), "finished: idle");
    player.seek(0.5);
    assert!(!view.tick_idle(), "a seek has a pose to write");
    assert!(!view.tick(0.0));
    view.dirty_flags().unwrap().settle_tick();
    assert!(view.tick_idle());
}

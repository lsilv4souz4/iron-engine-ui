//! E6: directional light shadows, proven on read-back pixels.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`. (This file has only a `gpu_test`, so the macro
// import is unused here.)
#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    Camera, Light, LinearRgba, Mat4, Material, Mesh, Node, Quat, RenderSettings, RenderTarget,
    Scene, SceneRenderer, Transform, Vec3,
};

const SIZE: u32 = 96;

/// The rotation that aims a node's -Z along `dir`.
fn aim(dir: Vec3) -> Quat {
    let view = Mat4::look_at_rh(Vec3::ZERO, dir, Vec3::Y).unwrap();
    view.inverse().unwrap().to_trs().1
}

/// A floor and a cube floating 1.5 above it; the sun comes down slanted
/// towards +X, so the shadow falls beside the cube.
fn scene(shadows: bool) -> Scene {
    let mut s = Scene::new();
    s.set_ambient([0.05; 3]);
    let floor = s.add_mesh(Mesh::plane(8.0));
    let cube = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let white =
        s.add_material(Material::color(LinearRgba::new(0.8, 0.8, 0.8, 1.0)).with_roughness(1.0));
    s.add(Node::new("floor").with_mesh(floor, white));
    s.add(
        Node::new("cube")
            .with_mesh(cube, white)
            .with_translation(Vec3::new(0.0, 1.5, 0.0)),
    );
    s.add(
        Node::new("sun")
            .with_transform(Transform::IDENTITY.with_rotation(aim(Vec3::new(0.5, -1.0, 0.0))))
            .with_light(Light::directional(2.5).with_shadows(shadows)),
    );
    s
}

#[iron_wasm_test::gpu_test]
async fn the_cube_casts_a_shadow_on_the_floor() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    let camera = Camera::orthographic(Vec3::new(0.0, 10.0, 0.01), Vec3::ZERO, 6.0);
    let vp = camera.view_projection(1.0);
    // The pixel showing a world point.
    let pixel = |p: Vec3| {
        let n = vp.transform_point3(p);
        (
            ((n.x * 0.5 + 0.5) * SIZE as f32) as u32,
            ((0.5 - n.y * 0.5) * SIZE as f32) as u32,
        )
    };
    let shot = async |shadows: bool| {
        let target = RenderTarget::new(&device, SIZE, SIZE, 1);
        let mut renderer = SceneRenderer::new(&device, 1);
        let stats = renderer
            .render(
                &device,
                &queue,
                &scene(shadows),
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
        (stats, img.data)
    };
    let luma = |d: &[u8], (x, y): (u32, u32)| {
        let i = ((y * SIZE + x) * 4) as usize;
        u32::from(d[i]) + u32::from(d[i + 1]) + u32::from(d[i + 2])
    };
    // The cube's centre (0, 1.5, 0) projects along (0.5, -1, 0) to x = 0.75
    // on the floor; the cube itself hides x < 0.5 from above.
    let in_shadow = pixel(Vec3::new(1.0, 0.0, 0.0));
    let open_floor = pixel(Vec3::new(-2.5, 0.0, 2.0));
    let (stats_on, on) = shot(true).await;
    let (stats_off, off) = shot(false).await;
    assert_eq!(
        stats_on.shadow_casters, 2,
        "floor and cube go into the shadow map"
    );
    assert_eq!(stats_off.shadow_casters, 0);
    let (shade, lit) = (luma(&on, in_shadow), luma(&on, open_floor));
    assert!(
        shade * 3 < lit,
        "the shadow is dark: {shade} vs lit floor {lit}"
    );
    // Without shadows that spot is as bright as the rest of the floor.
    let (spot_off, lit_off) = (luma(&off, in_shadow), luma(&off, open_floor));
    assert!(spot_off.abs_diff(lit_off) < 10, "{spot_off} vs {lit_off}");
    // No acne: the open floor is lit the same with and without shadows.
    assert!(lit.abs_diff(lit_off) < 10, "{lit} vs {lit_off}");
}

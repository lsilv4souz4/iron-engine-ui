//! Lower-severity fixes in the 3D crate (device texture limits, hidden
//! nodes keep their GPU data, lazy shadow map, second texture coordinate
//! set). Each test failed before its fix.

#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`. (This file has only `gpu_test`s, so the macro
// import is unused here.)
#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    Camera, Image, Light, LinearRgba, Material, Mesh, Node, RenderSettings, RenderTarget, Scene,
    SceneRenderer, TextureRef, Vec3,
};
use std::sync::Mutex;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// One GPU test at a time (drivers dislike parallel device creation).
static GPU: Mutex<()> = Mutex::new(());

/// A device whose 2D textures are limited to `max_2d` texels per side
/// (`None`: the adapter's limits).
async fn device(
    max_2d: Option<u32>,
) -> Result<(wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await?;
    let mut limits = wgpu::Limits::default().using_resolution(adapter.limits());
    if let Some(max) = max_2d {
        limits.max_texture_dimension_2d = max;
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        })
        .await?;
    Ok((device, queue))
}

/// Runs `f`, failing with the first validation error it caused.
async fn validated<T>(device: &wgpu::Device, f: impl FnOnce() -> T) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out = f();
    match scope.pop().await {
        Some(e) => Err(format!("validation error: {e}")),
        None => Ok(out),
    }
}

fn pixel(data: &[u8], width: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let i = ((y * width + x) * 4) as usize;
    data.get(i..i + 4)?.try_into().ok()
}

// ---------------------------------------------- 9. device texture limits

#[iron_wasm_test::gpu_test(GPU)]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "WebGPU raises a requested max_texture_dimension_2d of 2048 to the 8192 default, so the device never has the small limit this test needs (4000x1000 stays unscaled)"
)]
async fn a_target_larger_than_the_device_allows_is_scaled_down_keeping_aspect() -> TestResult {
    let (device, _queue) = device(Some(2048)).await?;
    let target = validated(&device, || RenderTarget::new(&device, 4000, 1000, 4)).await?;
    assert_eq!(
        target.size(),
        [2048, 512],
        "clamped to the limit, same aspect"
    );
    Ok(())
}

#[iron_wasm_test::gpu_test(GPU)]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the browser device keeps the 8192 default limit, so the 4096 px image fits and the downscale path never runs: passing there would prove nothing"
)]
async fn an_image_larger_than_the_device_allows_is_downscaled_not_blank() -> TestResult {
    let (device, queue) = device(Some(2048)).await?;
    let mut scene = Scene::new();
    // 4096 x 8, solid green: past the 2048 limit on one side.
    let (w, h) = (4096, 8);
    let green = [0u8, 255, 0, 255].repeat((w * h) as usize);
    let image = scene.add_image(Image::new(w, h, green)?);
    let material = scene.add_material(
        Material::color(LinearRgba::WHITE)
            .with_metallic(0.0)
            .with_base_color_texture(TextureRef::new(image)),
    );
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    scene.add(Node::new("box").with_mesh(mesh, material));
    scene.set_ambient([1.0; 3]);
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let size = 32;
    let target = RenderTarget::new(&device, size, size, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    validated(&device, || {
        renderer
            .render(
                &device,
                &queue,
                &scene,
                &camera,
                &target,
                &RenderSettings::default(),
            )
            .unwrap()
    })
    .await?;
    let px = read_texture_rgba_async(
        &device,
        &queue,
        target.color_texture(),
        [0, 0, size, size],
        true,
    )
    .await?
    .data;
    let [r, g, b, a] = pixel(&px, size, 16, 16).ok_or("pixel")?;
    assert_eq!(a, 255);
    assert!(g > 100 && r < 40 && b < 40, "green texture: {r} {g} {b}");
    Ok(())
}

// ------------------------------------- 10. hidden nodes keep GPU data

#[iron_wasm_test::gpu_test(GPU)]
async fn hiding_a_node_keeps_its_mesh_and_images_and_removing_it_frees_them() -> TestResult {
    let (device, queue) = device(None).await?;
    let mut scene = Scene::new();
    let image = scene.add_image(Image::new(2, 2, vec![200; 16])?);
    let material = scene.add_material(
        Material::color(LinearRgba::WHITE).with_base_color_texture(TextureRef::new(image)),
    );
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    let node = scene.add(Node::new("box").with_mesh(mesh, material));
    scene.add(Node::new("sun").with_light(Light::directional(2.0)));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let target = RenderTarget::new(&device, 16, 16, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings::default();
    let first = renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert_eq!(first.uploads, 2, "mesh and image");

    scene.update(node, |n| n.set_visible(false));
    let hidden = renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert_eq!(hidden.draws, 0);
    assert_eq!(renderer.gpu_mesh_count(), 1, "hidden mesh kept");
    assert_eq!(renderer.gpu_image_count(), 1, "hidden image kept");

    scene.update(node, |n| n.set_visible(true));
    let shown = renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert_eq!(shown.draws, 1);
    assert_eq!(shown.uploads, 0, "shown again without re-uploading");

    assert!(scene.remove(node));
    renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert_eq!(renderer.gpu_mesh_count(), 0, "removed mesh freed");
    assert_eq!(renderer.gpu_image_count(), 0, "removed image freed");
    Ok(())
}

// ------------------------------------------------- 11. lazy shadow map

#[iron_wasm_test::gpu_test(GPU)]
async fn the_shadow_map_is_made_on_the_first_frame_with_a_shadow_light() -> TestResult {
    let (device, queue) = device(None).await?;
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(Mesh::cuboid(Vec3::ONE));
    let material = scene.add_material(Material::default());
    scene.add(Node::new("box").with_mesh(mesh, material));
    scene.add(Node::new("sun").with_light(Light::directional(2.0)));
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let target = RenderTarget::new(&device, 16, 16, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings::default();
    assert_eq!(renderer.gpu_shadow_map_size(), None, "nothing up front");
    let plain = validated(&device, || {
        renderer
            .render(&device, &queue, &scene, &camera, &target, &settings)
            .unwrap()
    })
    .await?;
    assert_eq!(plain.shadow_casters, 0);
    assert_eq!(
        renderer.gpu_shadow_map_size(),
        None,
        "no shadow-casting light, no shadow map"
    );
    let sun = scene.find_by_name("sun").ok_or("sun")?;
    scene.update(sun, |n| {
        n.set_light(Some(Light::directional(2.0).with_shadows(true)))
    });
    let shadowed = validated(&device, || {
        renderer
            .render(&device, &queue, &scene, &camera, &target, &settings)
            .unwrap()
    })
    .await?;
    assert_eq!(shadowed.shadow_casters, 1);
    assert_eq!(renderer.gpu_shadow_map_size(), Some(2048));
    Ok(())
}

// ------------------------------------ 12. second texture coordinate set

/// A GLB: a plane facing +Z whose `TEXCOORD_0` is (0.1, 0.5) everywhere
/// and `TEXCOORD_1` (0.9, 0.5), with a black | white occlusion texture
/// read through set 1 and an emissive texture naming an unknown set 2.
fn two_uv_glb() -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() };
    let pos = f32s(&[-1., -1., 0., 1., -1., 0., 1., 1., 0., -1., 1., 0.]);
    let nrm = f32s(&[0., 0., 1., 0., 0., 1., 0., 0., 1., 0., 0., 1.]);
    let uv0 = f32s(&[0.1, 0.5].repeat(4));
    let uv1 = f32s(&[0.9, 0.5].repeat(4));
    let idx: Vec<u8> = [0u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let png = iron_engine_core::image::encode_png_rgba(2, 1, &[0, 0, 0, 255, 255, 255, 255, 255])?;
    let mut bin = Vec::new();
    let mut views = Vec::new();
    for part in [&pos, &nrm, &uv0, &uv1, &idx, &png] {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            bin.len(),
            part.len()
        ));
        bin.extend_from_slice(part);
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut json = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"name": "board", "mesh": 0}}],
  "meshes": [{{"primitives": [{{"attributes":
    {{"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_1": 3}}, "indices": 4, "material": 0}}]}}],
  "materials": [{{
    "pbrMetallicRoughness": {{"metallicFactor": 0}},
    "occlusionTexture": {{"index": 0, "texCoord": 1}},
    "emissiveTexture": {{"index": 0, "texCoord": 2}}}}],
  "textures": [{{"source": 0, "sampler": 0}}],
  "samplers": [{{"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071}}],
  "images": [{{"bufferView": 5, "mimeType": "image/png"}}],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1,-1,0], "max": [1,1,0]}},
    {{"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"}},
    {{"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"}},
    {{"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC2"}},
    {{"bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR"}}
  ],
  "bufferViews": [{}],
  "buffers": [{{"byteLength": {}}}]
}}"#,
        views.join(","),
        bin.len()
    )
    .into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut out = Vec::new();
    let total = u32::try_from(12 + 8 + json.len() + 8 + bin.len())?;
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&u32::try_from(json.len())?.to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&u32::try_from(bin.len())?.to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

#[iron_wasm_test::gpu_test(GPU)]
async fn an_occlusion_texture_on_texcoord_1_reads_the_second_set() -> TestResult {
    let mut scene = Scene::new();
    let import = iron_scene3d::load_glb(&mut scene, &two_uv_glb()?)?;
    assert_eq!(import.unsupported_tex_coords, 1, "the emissive's set 2");
    let mesh = scene
        .mesh(*import.meshes.first().ok_or("mesh")?)
        .ok_or("mesh")?;
    assert_eq!(mesh.uv1().and_then(|uv| uv.first()), Some(&[0.9, 0.5]));
    let material = scene
        .material(*import.materials.first().ok_or("material")?)
        .ok_or("material")?;
    assert_eq!(material.occlusion_texture.map(|t| t.tex_coord), Some(1));
    assert_eq!(material.emissive_texture.map(|t| t.tex_coord), Some(0));
    // Only ambient light, scaled by the occlusion: white through set 1
    // (u 0.9), black if set 0 (u 0.1) were read.
    scene.set_ambient([1.0; 3]);
    let (device, queue) = device(None).await?;
    let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 3.0);
    let size = 16;
    let target = RenderTarget::new(&device, size, size, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    validated(&device, || {
        renderer
            .render(
                &device,
                &queue,
                &scene,
                &camera,
                &target,
                &RenderSettings::default(),
            )
            .unwrap()
    })
    .await?;
    let px = read_texture_rgba_async(
        &device,
        &queue,
        target.color_texture(),
        [0, 0, size, size],
        true,
    )
    .await?
    .data;
    let [r, g, b, a] = pixel(&px, size, 8, 8).ok_or("pixel")?;
    assert_eq!(a, 255);
    // (The emissive factor is 0: its texture adds nothing.)
    assert!(r > 150 && g > 150 && b > 150, "unoccluded: {r} {g} {b}");
    Ok(())
}

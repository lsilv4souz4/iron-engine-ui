//! E4: glTF 2.0 loading (GLB, .gltf + .bin, data URIs), textures on the GPU.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::gltf::{parse_json, JsonValue};
use iron_scene3d::{
    load_glb, load_gltf, Camera, GltfError, LightKind, Mat4, Quat, Ray, RenderSettings,
    RenderTarget, Scene, SceneRenderer, ToneMapping, Vec3,
};
use std::sync::Mutex;

static GPU: Mutex<()> = Mutex::new(());

/// Little-endian bytes of floats and shorts.
fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}
fn u16s(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// A 2x1 PNG: red on the left, blue on the right.
fn red_blue_png() -> Vec<u8> {
    iron_engine_core::image::encode_png_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap()
}

/// A unit plane facing +Z (x and y from -1 to 1), its BIN data and the JSON
/// that describes it. `image_view` puts the PNG in the BIN; otherwise the
/// image comes from `image_uri`.
fn plane_parts(image_uri: Option<&str>) -> (String, Vec<u8>) {
    let pos = f32s(&[-1., -1., 0., 1., -1., 0., 1., 1., 0., -1., 1., 0.]);
    let nrm = f32s(&[0., 0., 1., 0., 0., 1., 0., 0., 1., 0., 0., 1.]);
    let uv = f32s(&[0., 1., 1., 1., 1., 0., 0., 0.]);
    let idx = u16s(&[0, 1, 2, 0, 2, 3]);
    let png = red_blue_png();
    let mut bin = Vec::new();
    let mut views = Vec::new();
    for part in [&pos, &nrm, &uv, &idx, &png] {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push((bin.len(), part.len()));
        bin.extend_from_slice(part);
    }
    let view = |i: usize| {
        format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            views[i].0, views[i].1
        )
    };
    let image = match image_uri {
        Some(uri) => format!(r#"{{"uri":"{uri}"}}"#),
        None => r#"{"bufferView":4,"mimeType":"image/png"}"#.to_string(),
    };
    let json = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "extensionsUsed": ["KHR_lights_punctual"],
  "extensions": {{"KHR_lights_punctual": {{"lights": [
      {{"type": "spot", "intensity": 5, "color": [1, 0.5, 0.25], "spot": {{"outerConeAngle": 0.5}}}}
  ]}}}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 3]}}],
  "nodes": [
    {{"name": "root", "translation": [10, 0, 0], "children": [1]}},
    {{"name": "board", "mesh": 0, "children": [2],
      "matrix": [2,0,0,0, 0,2,0,0, 0,0,2,0, 0,1,0,1]}},
    {{"name": "tip", "translation": [0, 0, 1], "rotation": [0, 0.7071068, 0, 0.7071068]}},
    {{"name": "lamp", "extensions": {{"KHR_lights_punctual": {{"light": 0}}}}}},
    {{"name": "not in the scene"}}
  ],
  "meshes": [{{"primitives": [
    {{"attributes": {{"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}}, "indices": 3, "material": 0}},
    {{"attributes": {{"POSITION": 0}}, "mode": 1}}
  ]}}],
  "materials": [{{"name": "painted",
    "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}, "metallicFactor": 0, "roughnessFactor": 0.8}},
    "doubleSided": true}}],
  "textures": [{{"source": 0, "sampler": 0}}],
  "samplers": [{{"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071}}],
  "images": [{image}],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1,-1,0], "max": [1,1,0]}},
    {{"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"}},
    {{"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"}},
    {{"bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR"}}
  ],
  "bufferViews": [{v0}, {v1}, {v2}, {v3}, {v4}],
  "buffers": [{{"byteLength": {len}BUFFER_URI}}]
}}"#,
        v0 = view(0),
        v1 = view(1),
        v2 = view(2),
        v3 = view(3),
        v4 = view(4),
        len = bin.len(),
    );
    (json, bin)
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
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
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

fn sample_glb() -> Vec<u8> {
    let (json, bin) = plane_parts(None);
    glb(&json.replace("BUFFER_URI", ""), &bin)
}

#[test]
fn glb_builds_the_node_tree_with_meshes_materials_and_lights() {
    let mut scene = Scene::new();
    let import = load_glb(&mut scene, &sample_glb()).unwrap();
    assert_eq!(import.roots.len(), 2);
    assert_eq!(
        import.skipped_primitives, 1,
        "the line primitive is skipped"
    );
    assert_eq!(import.meshes.len(), 1);
    assert_eq!(import.images.len(), 1);
    assert_eq!(import.lights, 1);
    assert!(
        import.nodes[4].is_none(),
        "a node outside the scene is not loaded"
    );
    // root (translate 10) > board (matrix: scale 2, translate y 1) > tip (z 1).
    let tip = scene.find_by_name("tip").unwrap();
    let world = scene.world_matrix(tip).unwrap();
    assert!(
        world
            .translation()
            .abs_diff_eq(Vec3::new(10.0, 1.0, 2.0), 1e-4),
        "{:?}",
        world.translation()
    );
    // The material came through, with its texture and nearest sampler.
    let board = scene.find_by_name("board").unwrap();
    let mat = scene
        .material(scene.node(board).unwrap().material().unwrap())
        .unwrap();
    assert_eq!(mat.metallic, 0.0);
    assert!((mat.roughness - 0.8).abs() < 1e-6);
    assert!(mat.double_sided);
    let tex = mat.base_color_texture.unwrap();
    assert_eq!(tex.sampler.mag, iron_scene3d::Filter::Nearest);
    assert_eq!(tex.sampler.wrap_u, iron_scene3d::Wrap::ClampToEdge);
    let img = scene.image(tex.image).unwrap();
    assert_eq!((img.width(), img.height()), (2, 1));
    // The spot light.
    let lamp = scene.find_by_name("lamp").unwrap();
    let light = scene.node(lamp).unwrap().light().unwrap();
    assert!(
        matches!(light.kind, LightKind::Spot { outer_angle, .. } if (outer_angle - 0.5).abs() < 1e-6)
    );
    assert_eq!(light.color, [1.0, 0.5, 0.25]);
    // Clicking the board hits its triangles in world space (scaled by 2).
    let ray = Ray::new(Vec3::new(11.0, 2.0, 10.0), -Vec3::Z).unwrap();
    let hit = scene.raycast(&ray).unwrap();
    assert_eq!(hit.node, board);
    assert!((hit.distance - 10.0).abs() < 1e-3);
}

#[test]
fn gltf_with_external_bin_and_image_uses_the_resolver() {
    let (json, bin) = plane_parts(Some("textures/red%20blue.png"));
    let json = json.replace("BUFFER_URI", r#","uri":"plane.bin""#);
    let png = red_blue_png();
    let mut asked = Vec::new();
    let mut scene = Scene::new();
    let import = load_gltf(&mut scene, json.as_bytes(), &mut |uri| {
        asked.push(uri.to_string());
        match uri {
            "plane.bin" => Some(bin.clone()),
            "textures/red%20blue.png" => Some(png.clone()),
            _ => None,
        }
    })
    .unwrap();
    assert_eq!(asked, ["plane.bin", "textures/red%20blue.png"]);
    assert_eq!(import.images.len(), 1);
    // Without the resolver the missing file is named.
    let err = load_gltf(&mut Scene::new(), json.as_bytes(), &mut |_| None).unwrap_err();
    assert_eq!(err, GltfError::MissingResource("plane.bin".into()));
}

#[test]
fn gltf_with_data_uris_needs_no_files() {
    let (json, bin) = plane_parts(Some("IMAGE"));
    let png_uri = format!(
        "data:image/png;base64,{}",
        iron_engine_runtime::common::base64::encode(&red_blue_png())
    );
    let bin_uri = format!(
        r#","uri":"data:application/octet-stream;base64,{}""#,
        iron_engine_runtime::common::base64::encode(&bin)
    );
    let json = json
        .replace("BUFFER_URI", &bin_uri)
        .replace("IMAGE", &png_uri);
    let mut scene = Scene::new();
    let import = load_gltf(&mut scene, json.as_bytes(), &mut |_| None).unwrap();
    assert_eq!(import.meshes.len(), 1);
}

#[test]
fn malformed_files_error_and_never_panic() {
    let good = sample_glb();
    assert!(load_glb(&mut Scene::new(), b"glTF\x01\0\0\0").is_err());
    assert!(matches!(
        load_glb(&mut Scene::new(), b"{"),
        Err(GltfError::Json(_))
    ));
    assert!(matches!(
        load_glb(&mut Scene::new(), br#"{"asset":{"version":"1.0"}}"#),
        Err(GltfError::Unsupported(_))
    ));
    let cyclic = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"children":[1]},{"children":[0]}]}"#;
    assert!(matches!(
        load_glb(&mut Scene::new(), cyclic.as_bytes()),
        Err(GltfError::Invalid(_))
    ));
    let (json, bin) = plane_parts(None);
    let past_end = json.replace(
        r#""count": 4, "type": "VEC3", "min""#,
        r#""count": 400, "type": "VEC3", "min""#,
    );
    assert_eq!(
        load_glb(
            &mut Scene::new(),
            &glb(&past_end.replace("BUFFER_URI", ""), &bin)
        ),
        Err(GltfError::Invalid("accessor range"))
    );
    // Every truncation and many single-byte corruptions.
    for len in (0..good.len()).step_by(7) {
        let _ = load_glb(&mut Scene::new(), &good[..len]);
    }
    let mut seed = 0x1234_5678_u32;
    for _ in 0..3000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let mut bad = good.clone();
        let at = seed as usize % bad.len();
        bad[at] = (seed >> 8) as u8;
        let _ = load_glb(&mut Scene::new(), &bad);
    }
}

#[test]
fn json_reader_handles_escapes_and_limits_depth() {
    let v = parse_json(r#"{"a":"xé😀\n","b":[1,-2.5e3,true,null]}"#).unwrap();
    assert_eq!(v.get("a").and_then(JsonValue::as_str), Some("xé😀\n"));
    let b = v.get("b").and_then(JsonValue::as_array).unwrap_or(&[]);
    assert_eq!(b.len(), 4);
    assert_eq!(b.get(1).and_then(JsonValue::as_f64), Some(-2500.0));
    let deep = "[".repeat(1000) + &"]".repeat(1000);
    assert!(parse_json(&deep).is_err());
    assert!(parse_json(r#"{"a":1,}"#).is_err());
}

#[test]
fn matrix_decomposition_round_trips() {
    let t = Vec3::new(1.0, -2.0, 3.0);
    let r = Quat::from_yaw_pitch_roll(0.4, -0.3, 1.2);
    let s = Vec3::new(2.0, 0.5, 1.5);
    let (t2, r2, s2) = Mat4::from_trs(t, r, s).to_trs();
    assert!(t2.abs_diff_eq(t, 1e-4) && s2.abs_diff_eq(s, 1e-4));
    assert!(r2.dot(r).abs() > 1.0 - 1e-4);
}

#[iron_wasm_test::gpu_test(GPU)]
async fn texture_reaches_the_pixels() {
    let mut scene = Scene::new();
    load_glb(&mut scene, &sample_glb()).unwrap();
    // Flat white light from all around shows the base color as it is.
    scene.set_ambient([1.0; 3]);
    let board = scene.find_by_name("board").unwrap();
    let center = scene.world_bounds(board).unwrap().center();
    let camera = Camera::orthographic(center + Vec3::new(0.0, 0.0, 5.0), center, 4.0);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    let size = 32;
    let target = RenderTarget::new(&device, size, size, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let settings = RenderSettings {
        tone_mapping: ToneMapping::None,
        ..RenderSettings::default()
    };
    let stats = renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert!(stats.uploads >= 2, "mesh and image uploaded: {stats:?}");
    assert_eq!(renderer.gpu_image_count(), 1);
    let img = read_texture_rgba_async(
        &device,
        &queue,
        target.color_texture(),
        [0, 0, size, size],
        true,
    )
    .await
    .unwrap();
    let px = |x: u32, y: u32| {
        let i = ((y * size + x) * 4) as usize;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    };
    let left = px(size / 4, size / 2);
    let right = px(size * 3 / 4, size / 2);
    assert!(left[0] > 200 && left[2] < 40, "left half red: {left:?}");
    assert!(
        right[2] > 200 && right[0] < 40,
        "right half blue: {right:?}"
    );
    // Drawing again uploads nothing new.
    let again = renderer
        .render(&device, &queue, &scene, &camera, &target, &settings)
        .unwrap();
    assert_eq!(again.uploads, 0);
}

#[iron_wasm_test::gpu_test(GPU)]
async fn normal_map_tilts_the_lighting_the_right_way() {
    use iron_scene3d::{Image, Light, Material, Mesh, Node, TextureRef, Transform};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    // A floor facing +Y, lit by a sun skimming along -X: edge-on, dark.
    // A normal map leaning towards +u (= +X on this plane) turns it to the sun.
    let brightness = async |tilt: Option<[u8; 4]>, sun_yaw: f32| {
        let mut scene = Scene::new();
        scene.set_ambient([0.0; 3]);
        let plane = scene.add_mesh(Mesh::plane(2.0));
        let mut mat = Material::default().with_roughness(1.0);
        if let Some(px) = tilt {
            let img = scene.add_image(Image::new(1, 1, px.to_vec()).unwrap());
            mat = mat.with_normal_texture(TextureRef::new(img));
        }
        let m = scene.add_material(mat);
        scene.add(Node::new("floor").with_mesh(plane, m));
        let aim = Quat::from_axis_angle(Vec3::Y, sun_yaw);
        scene.add(
            Node::new("sun")
                .with_transform(Transform::IDENTITY.with_rotation(aim))
                .with_light(Light::directional(3.0)),
        );
        let camera = Camera::orthographic(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, 1.0);
        let target = RenderTarget::new(&device, 8, 8, 1);
        let mut renderer = SceneRenderer::new(&device, 1);
        renderer
            .render(
                &device,
                &queue,
                &scene,
                &camera,
                &target,
                &RenderSettings::default(),
            )
            .unwrap();
        let img =
            read_texture_rgba_async(&device, &queue, target.color_texture(), [4, 4, 1, 1], true)
                .await
                .unwrap();
        u32::from(img.data[0]) + u32::from(img.data[1]) + u32::from(img.data[2])
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    // Sun travelling along -X (light comes from +X = +u on this plane).
    let flat = brightness(None, FRAC_PI_2).await;
    let toward = brightness(Some([230, 128, 180, 255]), FRAC_PI_2).await;
    let away = brightness(Some([26, 128, 180, 255]), FRAC_PI_2).await;
    assert!(
        flat < 20,
        "edge-on light leaves the flat floor dark: {flat}"
    );
    assert!(
        toward > flat + 60,
        "tilted to the sun is lit: {toward} vs {flat}"
    );
    assert!(away < 20, "tilted away stays dark: {away}");
    // Green: tangent-space +Y is image up, -v, which is -Z on this plane.
    // A sun travelling along +Z (yaw PI) comes from -Z.
    let up = brightness(Some([128, 230, 180, 255]), PI).await;
    let down = brightness(Some([128, 26, 180, 255]), PI).await;
    assert!(up > down + 60, "green leans to image up: {up} vs {down}");
}

//! The glTF reader on hostile files: checked arithmetic, the node ceilings
//! and the scale of the skin passes.
//! No GPU is used. The scale rule is the one of `iron-text`'s
//! `scale_searches.rs`: 4 times the input in at most 6 times the work
//! (median of 5 runs, best of 3 whole measurements).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use iron_scene3d::gltf::{MAX_NODES, MAX_NODE_DEPTH};
use iron_scene3d::{load_glb, GltfError, Scene};
use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

const RUNS: usize = 5;
const MAX_RATIO: f64 = 6.0;
const ATTEMPTS: usize = 3;
static TIMING_LOCK: Mutex<()> = Mutex::new(());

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

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// A triangle: 36 bytes of positions, then `tail` (index data).
fn triangle_bin(tail: &[u8]) -> Vec<u8> {
    let mut bin = f32s(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    bin.extend_from_slice(tail);
    bin
}

fn load(bytes: &[u8]) -> Result<iron_scene3d::GltfImport, GltfError> {
    load_glb(&mut Scene::new(), bytes)
}

/// An index accessor on a view with a huge `byteStride`.
#[test]
fn g1_huge_stride_is_an_error_not_a_panic() {
    let json = r#"{"asset":{"version":"2.0"},
      "buffers":[{"byteLength":52}],
      "bufferViews":[{"buffer":0,"byteLength":36},
        {"buffer":0,"byteOffset":36,"byteLength":16,"byteStride":1.8446744073709552e19}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
        {"bufferView":1,"componentType":5125,"byteOffset":8,"count":2,"type":"SCALAR"}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
      "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#;
    let bytes = glb(json, &triangle_bin(&[0u8; 16]));
    assert!(matches!(load(&bytes), Err(GltfError::Invalid(_))));
}

/// A stride outside 4..=252 or not a multiple of 4 is invalid; 0 means
/// tightly packed and stays valid.
#[test]
fn g1_stride_out_of_range_is_an_error() {
    for stride in ["0", "2", "3", "6", "256", "1000"] {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},
          "buffers":[{{"byteLength":36}}],
          "bufferViews":[{{"buffer":0,"byteLength":36,"byteStride":{stride}}}],
          "accessors":[{{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}}],
          "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
          "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#
        );
        let r = load(&glb(&json, &triangle_bin(&[])));
        assert_eq!(r.is_ok(), stride == "0", "stride {stride}: {r:?}");
    }
}

/// Index components other than 5121, 5123 and 5125 are an error.
#[test]
fn g9_float_and_signed_indices_are_an_error() {
    for ty in [5126, 5120, 5122] {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},
          "buffers":[{{"byteLength":48}}],
          "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":12}}],
          "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
            {{"bufferView":1,"componentType":{ty},"count":3,"type":"SCALAR"}}],
          "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
          "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#
        );
        let r = load(&glb(&json, &triangle_bin(&[0u8; 12])));
        assert!(matches!(r, Err(GltfError::Invalid(_))), "type {ty}: {r:?}");
    }
}

/// A chunk length near `u32::MAX` is an error (on 32-bit targets the
/// sum `at + 8 + len` is the one that could overflow).
#[test]
fn g7_huge_chunk_length_is_an_error() {
    let mut bytes = b"glTF".to_vec();
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
    bytes.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    bytes.extend_from_slice(b"{}");
    assert!(matches!(load(&bytes), Err(GltfError::Glb(_))));
}

/// A glTF with one mesh of `prims` primitives (a triangle each) used by
/// `users` nodes.
fn shared_mesh_json(prims: usize, users: usize) -> String {
    let prim = r#"{"attributes":{"POSITION":0}}"#;
    let prims = vec![prim; prims].join(",");
    let nodes = vec![r#"{"mesh":0}"#; users].join(",");
    format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":36}}],
      "bufferViews":[{{"buffer":0,"byteLength":36}}],
      "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
      "meshes":[{{"primitives":[{prims}]}}],"nodes":[{nodes}]}}"#
    )
}

/// A small file that would create more nodes than the ceiling.
#[test]
fn g2_nodes_made_from_shared_meshes_are_capped() {
    let side = (MAX_NODES as f64).sqrt() as usize + 100;
    let bytes = glb(&shared_mesh_json(side, side), &triangle_bin(&[]));
    assert!(bytes.len() < 1_000_000, "{} bytes", bytes.len());
    let r = load(&bytes);
    assert!(
        matches!(r, Err(GltfError::TooManyNodes)),
        "{:?}",
        r.map(|i| i.nodes.len())
    );
}

/// A file under the ceiling still loads.
#[test]
fn g2_small_shared_mesh_loads() {
    let bytes = glb(&shared_mesh_json(3, 4), &triangle_bin(&[]));
    let mut scene = Scene::new();
    let import = load_glb(&mut scene, &bytes).unwrap();
    assert_eq!(import.nodes.len(), 4);
    assert_eq!(scene.len(), 4 + 4 * 3);
}

/// A chain of nodes past the depth ceiling is an error.
#[test]
fn g8_deep_chain_is_capped() {
    let chain = |depth: usize| {
        let nodes: Vec<String> = (0..depth)
            .map(|i| {
                if i + 1 < depth {
                    format!(r#"{{"children":[{}]}}"#, i + 1)
                } else {
                    "{}".to_string()
                }
            })
            .collect();
        glb(
            &format!(
                r#"{{"asset":{{"version":"2.0"}},"nodes":[{}],"scenes":[{{"nodes":[0]}}]}}"#,
                nodes.join(",")
            ),
            &[],
        )
    };
    assert!(load(&chain(MAX_NODE_DEPTH)).is_ok());
    let r = load(&chain(100_000));
    assert!(
        matches!(r, Err(GltfError::TooDeep)),
        "{:?}",
        r.map(|i| i.nodes.len())
    );
}

fn median_seconds(input: &[u8]) -> f64 {
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(load(black_box(input)).is_ok());
            start.elapsed().as_secs_f64()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times.get(RUNS / 2).copied().unwrap_or_default()
}

fn assert_scales(finding: &str, n: usize, build: impl Fn(usize) -> Vec<u8>) {
    let _timing = TIMING_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let small = build(n);
    let large = build(4 * n);
    let r = load(&small);
    assert!(r.is_ok(), "{finding}: the small input must load: {r:?}");
    let r = load(&large);
    assert!(r.is_ok(), "{finding}: the large input must load: {r:?}");
    let mut ratio = f64::INFINITY;
    for attempt in 1..=ATTEMPTS {
        let t_small = median_seconds(&small);
        let t_large = median_seconds(&large);
        let measured = if t_small > 0.0 {
            t_large / t_small
        } else {
            f64::INFINITY
        };
        eprintln!(
            "{finding} (attempt {attempt}): n = {n} {:.1} ms; 4n {:.1} ms; ratio {measured:.2} (max {MAX_RATIO})",
            t_small * 1000.0,
            t_large * 1000.0
        );
        ratio = ratio.min(measured);
        if ratio <= MAX_RATIO {
            break;
        }
    }
    assert!(
        ratio <= MAX_RATIO,
        "{finding}: work grew {ratio:.2} times for 4 times the input"
    );
}

/// First part: a skinned node with `k` children.
#[test]
fn g3_skinned_node_with_many_children_scales_linearly() {
    assert_scales("children of a skinned node", 4_000, |k| {
        let children: Vec<String> = (1..=k).map(|i| i.to_string()).collect();
        let mut nodes = vec![format!(
            r#"{{"skin":0,"children":[{}]}}"#,
            children.join(",")
        )];
        nodes.extend(std::iter::repeat_n("{}".to_string(), k));
        glb(
            &format!(
                r#"{{"asset":{{"version":"2.0"}},"skins":[{{"joints":[1]}}],
              "nodes":[{}],"scenes":[{{"nodes":[0]}}]}}"#,
                nodes.join(",")
            ),
            &[],
        )
    });
}

/// Second part: `k` skinned nodes using one skinned mesh of `3k`
/// vertices.
#[test]
fn g3_skinned_nodes_sharing_a_big_mesh_scale_linearly() {
    assert_scales("max_joint per skinned node", 1_500, |k| {
        let v = k * 3;
        let mut bin = Vec::new();
        for i in 0..v {
            bin.extend(f32s(&[i as f32, 0., 0.]));
        }
        let joints_at = bin.len();
        bin.extend(std::iter::repeat_n(0u8, v * 4));
        let weights_at = bin.len();
        for _ in 0..v {
            bin.extend(f32s(&[1., 0., 0., 0.]));
        }
        let mut nodes = vec!["{}".to_string()];
        nodes.extend(std::iter::repeat_n(r#"{"mesh":0,"skin":0}"#.to_string(), k));
        glb(
            &format!(
                r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{len}}}],
              "bufferViews":[{{"buffer":0,"byteLength":{pos}}},
                {{"buffer":0,"byteOffset":{joints_at},"byteLength":{jl}}},
                {{"buffer":0,"byteOffset":{weights_at},"byteLength":{wl}}}],
              "accessors":[{{"bufferView":0,"componentType":5126,"count":{v},"type":"VEC3"}},
                {{"bufferView":1,"componentType":5121,"count":{v},"type":"VEC4"}},
                {{"bufferView":2,"componentType":5126,"count":{v},"type":"VEC4"}}],
              "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}}}]}}],
              "skins":[{{"joints":[0]}}],"nodes":[{nodes}]}}"#,
                len = bin.len(),
                pos = v * 12,
                jl = v * 4,
                wl = v * 16,
                nodes = nodes.join(",")
            ),
            &bin,
        )
    });
}

// ---------------------------------------------------------------------
// Warnings, the safe resolver, and reserving after validation.

use iron_scene3d::gltf::{
    load_glb_with_warnings, safe_relative_path, FileResolver, GltfWarningKind, UriRefusal,
};

/// A triangle (36 bytes of positions) with `extra` JSON members spliced in
/// at the top level, and `prim_attrs` added to the primitive's attributes.
fn tri_json(extra: &str, prim_attrs: &str) -> String {
    format!(
        r#"{{"asset":{{"version":"2.0"}},
      "buffers":[{{"byteLength":36}}],
      "bufferViews":[{{"buffer":0,"byteLength":36}}],
      "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
        {{"bufferView":0,"componentType":5126,"count":2,"type":"VEC3"}}],
      "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0{prim_attrs}}}}}]}}],
      "nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]{extra}}}"#
    )
}

fn warnings_of(json: &str) -> Vec<(GltfWarningKind, String)> {
    let r = load_glb_with_warnings(&mut Scene::new(), &glb(json, &triangle_bin(&[])))
        .expect("the file loads");
    r.warnings.into_iter().map(|w| (w.kind, w.what)).collect()
}

fn has(w: &[(GltfWarningKind, String)], kind: GltfWarningKind) -> bool {
    w.iter().any(|(k, _)| *k == kind)
}

/// A texture index past the list is warned, with the slot named.
#[test]
fn g6_texture_index_out_of_range_is_warned() {
    let json = tri_json(
        r#","materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":7}}}]"#,
        "",
    );
    let w = warnings_of(&json);
    assert!(has(&w, GltfWarningKind::TextureIndex), "{w:?}");
    assert!(w.iter().any(|(_, s)| s.contains("materials[0]")), "{w:?}");
}

/// Normals with another count than the positions are warned.
#[test]
fn g6_normal_count_mismatch_is_warned() {
    let w = warnings_of(&tri_json("", r#","NORMAL":1"#));
    assert!(has(&w, GltfWarningKind::AttributeCount), "{w:?}");
    assert!(w.iter().any(|(_, s)| s.contains("NORMAL")), "{w:?}");
}

/// Coordinates with another count than the positions are warned.
#[test]
fn g6_texcoord_count_mismatch_is_warned() {
    let json = tri_json("", r#","TEXCOORD_0":1"#)
        .replace(r#""count":2,"type":"VEC3""#, r#""count":2,"type":"VEC2""#);
    let w = warnings_of(&json);
    assert!(has(&w, GltfWarningKind::AttributeCount), "{w:?}");
}

/// A default scene past the list is warned.
#[test]
fn g6_scene_index_out_of_range_is_warned() {
    let w = warnings_of(&tri_json(r#","scene":5"#, ""));
    assert!(has(&w, GltfWarningKind::SceneIndex), "{w:?}");
}

/// An animation track whose values do not match its times is warned.
#[test]
fn g6_invalid_animation_track_is_warned() {
    let json = r#"{"asset":{"version":"2.0"},
      "buffers":[{"byteLength":36}],
      "bufferViews":[{"buffer":0,"byteLength":36}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
        {"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR"}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
      "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],
      "animations":[{"samplers":[{"input":1,"output":0}],
        "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]}"#;
    let r = load_glb_with_warnings(&mut Scene::new(), &glb(json, &triangle_bin(&[]))).unwrap();
    assert!(
        r.warnings
            .iter()
            .any(|w| w.kind == GltfWarningKind::AnimationTrack),
        "{:?}",
        r.warnings
    );
    assert!(r.import.animations[0].tracks().is_empty());
}

/// An extension that is used and not supported is warned by name.
#[test]
fn g6_unsupported_extension_is_warned() {
    let w = warnings_of(&tri_json(
        r#","extensionsUsed":["KHR_lights_punctual","KHR_texture_transform"]"#,
        "",
    ));
    let ext: Vec<_> = w
        .iter()
        .filter(|(k, _)| *k == GltfWarningKind::UnsupportedExtension)
        .collect();
    assert_eq!(ext.len(), 1, "{w:?}");
    assert_eq!(ext[0].1, "KHR_texture_transform");
}

/// A clean file has no warnings, and the codes are stable strings.
#[test]
fn g6_clean_file_has_no_warnings_and_codes_are_stable() {
    assert!(warnings_of(&tri_json("", "")).is_empty());
    assert_eq!(GltfWarningKind::TextureIndex.code(), "texture-index");
    assert_eq!(GltfWarningKind::AttributeCount.code(), "attribute-count");
    assert_eq!(GltfWarningKind::SceneIndex.code(), "scene-index");
    assert_eq!(GltfWarningKind::AnimationTrack.code(), "animation-track");
    assert_eq!(
        GltfWarningKind::UnsupportedExtension.code(),
        "extension-unsupported"
    );
}

/// What is an error stays an error.
#[test]
fn g6_errors_stay_errors() {
    let json = tri_json("", "").replace(r#""mesh":0"#, r#""mesh":9"#);
    assert!(load_glb_with_warnings(&mut Scene::new(), &glb(&json, &triangle_bin(&[]))).is_err());
}

/// Every refusal of the safe resolver, each with its own reason.
#[test]
fn g4_each_unsafe_uri_is_refused() {
    let cases: &[(&str, UriRefusal)] = &[
        ("../x.bin", UriRefusal::ParentDir),
        ("a/../../x.bin", UriRefusal::ParentDir),
        ("a/..", UriRefusal::ParentDir),
        ("%2e%2e/x.bin", UriRefusal::ParentDir),
        ("%2E%2E%2Fx.bin", UriRefusal::ParentDir),
        ("a%2f..%2fx.bin", UriRefusal::ParentDir),
        ("/etc/passwd", UriRefusal::Absolute),
        ("%2Fetc/passwd", UriRefusal::Absolute),
        ("//host/share/x.bin", UriRefusal::Absolute),
        ("C:/x.bin", UriRefusal::Scheme),
        ("C:\\x.bin", UriRefusal::Backslash),
        ("c%3A/x.bin", UriRefusal::Scheme),
        ("file:///x.bin", UriRefusal::Scheme),
        ("http://h/x.bin", UriRefusal::Scheme),
        (
            "data:application/octet-stream;base64,AAAA",
            UriRefusal::DataUri,
        ),
        ("a\\b.bin", UriRefusal::Backslash),
        ("a%5Cb.bin", UriRefusal::Backslash),
        ("..%5Cx.bin", UriRefusal::Backslash),
        ("a%00.bin", UriRefusal::Control),
        ("a%0A.bin", UriRefusal::Control),
        ("a%2", UriRefusal::BadEscape),
        ("a%zz", UriRefusal::BadEscape),
        ("a%ff.bin", UriRefusal::BadEscape),
        ("", UriRefusal::Empty),
        ("CON", UriRefusal::Reserved),
        ("dir/nul.txt", UriRefusal::Reserved),
        ("name.", UriRefusal::Reserved),
        ("a?b.bin", UriRefusal::Reserved),
    ];
    for (uri, why) in cases {
        assert_eq!(safe_relative_path(uri), Err(*why), "{uri:?}");
    }
}

/// The plain relative names an app really gets are accepted, and `%20`
/// is decoded once.
#[test]
fn g4_plain_relative_paths_are_accepted() {
    use std::path::PathBuf;
    assert_eq!(safe_relative_path("x.bin"), Ok(PathBuf::from("x.bin")));
    assert_eq!(
        safe_relative_path("tex/a%20b.png"),
        Ok(PathBuf::from("tex").join("a b.png"))
    );
    assert_eq!(
        safe_relative_path("./tex//a.png"),
        Ok(PathBuf::from("tex").join("a.png"))
    );
    // Decoded once: `%252e` is the text `%2e`, not `.`.
    assert_eq!(
        safe_relative_path("%252e%252e/x"),
        Ok(PathBuf::from("%2e%2e").join("x"))
    );
}

/// The resolver reads inside the base folder only.
#[test]
fn g4_file_resolver_reads_only_inside_the_base() {
    let root = std::env::temp_dir().join(format!("iron_t11_{}", std::process::id()));
    let base = root.join("base");
    std::fs::create_dir_all(base.join("sub")).unwrap();
    std::fs::write(base.join("sub").join("ok.bin"), b"inside").unwrap();
    std::fs::write(root.join("secret.bin"), b"outside").unwrap();
    let mut r = FileResolver::new(&base);
    assert_eq!(r.resolve("sub/ok.bin").as_deref(), Some(&b"inside"[..]));
    assert_eq!(r.resolve("../secret.bin"), None);
    assert_eq!(r.resolve("%2e%2e/secret.bin"), None);
    assert_eq!(r.resolve("sub/missing.bin"), None);
    assert_eq!(r.refused().len(), 2, "{:?}", r.refused());
    // Plugged into the loader as the `resolve` closure.
    let json = r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":36,"uri":"../secret.bin"}]}"#;
    let err = iron_scene3d::load_gltf(&mut Scene::new(), json.as_bytes(), &mut |u| r.resolve(u));
    assert!(matches!(err, Err(GltfError::MissingResource(_))), "{err:?}");
    std::fs::remove_dir_all(&root).ok();
}

/// An index accessor whose count is far past its buffer fails on the
/// range check, before anything is reserved (a 256 MiB `Vec` otherwise).
#[test]
fn g5_huge_index_count_with_a_small_buffer_is_an_error() {
    let json = r#"{"asset":{"version":"2.0"},
      "buffers":[{"byteLength":48}],
      "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
        {"bufferView":1,"componentType":5125,"count":67000000,"type":"SCALAR"}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
      "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#;
    let start = Instant::now();
    let r = load(&glb(json, &triangle_bin(&[0u8; 12])));
    assert!(matches!(r, Err(GltfError::Invalid("index range"))), "{r:?}");
    assert!(start.elapsed().as_secs_f64() < 1.0);
}

/// The same for a float accessor.
#[test]
fn g5_huge_float_count_with_a_small_buffer_is_an_error() {
    let json = r#"{"asset":{"version":"2.0"},
      "buffers":[{"byteLength":36}],
      "bufferViews":[{"buffer":0,"byteLength":36}],
      "accessors":[{"bufferView":0,"componentType":5126,"count":20000000,"type":"VEC3"}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
      "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#;
    let r = load(&glb(json, &triangle_bin(&[])));
    assert!(
        matches!(r, Err(GltfError::Invalid("accessor range"))),
        "{r:?}"
    );
}

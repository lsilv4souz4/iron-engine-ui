//! # iron-scene3d
//!
//! 3D for Iron Engine UI apps: what an app needs from Three.js, in Rust,
//! on the same wgpu device the UI renders with.
//!
//! * [`math`]: [`Vec3`], [`Quat`], [`Mat4`], [`Aabb`] (right-handed, +Y up,
//!   column-major, depth 0..1 like wgpu and glTF).
//! * [`scene`]: the node tree ([`Scene`], [`Node`], [`Transform`]) with
//!   meshes, materials and lights, and a [`revision`](Scene::revision)
//!   counter, so nothing is drawn at rest.
//! * [`mesh`]: triangle [`Mesh`]es and ready-made shapes (cuboid, sphere,
//!   plane).
//! * [`material`]: the glTF PBR [`Material`] (metallic-roughness).
//! * [`texture`]: [`Image`]s and the [`TextureRef`]s materials sample.
//! * [`light`]: directional, point and spot [`Light`]s.
//! * [`camera`]: perspective and orthographic [`Camera`]s and the ray under
//!   a pixel.
//! * [`ray`]: [`Ray`] against boxes and triangles, for clicks.
//! * [`render`]: [`SceneRenderer`] draws into a [`RenderTarget`] whose
//!   texture the UI shows with zero copies (`TextureHandle::from_wgpu`).
//! * [`gltf`]: [`load_gltf`] and [`load_glb`] (the Three.js `GLTFLoader`).
//! * [`animation`]: keyframe [`AnimationClip`]s (glTF tracks: linear, step,
//!   cubic spline) and [`player`]: the [`ClipPlayer`] that plays them.
//! * [`orbit`]: [`OrbitControls`] (turn, zoom, pan, frame all).
//! * [`widget`]: [`Md3Scene3D`], the 3D view widget, and [`SceneHandle`].
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (texture handles, PNG and JPEG decoding), `iron-gpu-wgpu` (zero-copy registration); third-party: wgpu 30 and bytemuck.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod animation;
pub mod camera;
mod fxaa;
pub mod gltf;
mod gpu_material;
pub mod light;
pub mod material;
pub mod math;
pub mod mesh;
pub mod orbit;
pub mod player;
pub mod ray;
pub mod render;
pub mod scene;
mod shadow;
pub mod texture;
pub mod widget;

pub use animation::{
    AnimationClip, AnimationError, Interpolation, Track, TrackSample, TrackValues,
};
pub use camera::{Camera, Projection};
pub use gltf::{
    load_glb, load_glb_with_warnings, load_gltf, load_gltf_under, load_gltf_under_with_warnings,
    load_gltf_with_warnings, safe_relative_path, FileResolver, GltfError, GltfImport, GltfReport,
    GltfWarning, GltfWarningKind, UriRefusal,
};
pub use light::{Light, LightKind};
pub use material::{AlphaMode, LinearRgba, Material};
pub use math::{Aabb, Mat4, Quat, Vec3, Vec4};
pub use mesh::{Mesh, MeshError, SkinVertex, Vertex};
pub use orbit::OrbitControls;
pub use player::ClipPlayer;
pub use ray::{Ray, TriangleHit};
pub use render::{
    RenderSettings, RenderStats, RenderTarget, SceneRenderError, SceneRenderer, ToneMapping,
    COLOR_FORMAT, MAX_LIGHTS,
};
pub use scene::{
    Environment, MaterialId, MeshId, Node, NodeId, RaycastHit, Scene, Skin, SkinId, Transform,
};
pub use texture::{Filter, Image, ImageId, Sampler, TextureRef, Wrap};
pub use widget::{GpuJob, GpuSource, Md3Scene3D, PickEvent, PickKind, SceneHandle};

//! 3D scenes (crate `iron-scene3d`) wired to this crate's window host.
//!
//! Everything from `iron-scene3d` is re-exported here; `host_gpu` is the
//! `GpuSource` that makes an `Md3Scene3D` draw on the window's GPU. It needs
//! wgpu, which the app asks for (on Windows the host may open Direct3D 11):
//!
//! ```ignore
//! use iron_engine_ui::scene3d::*;
//!
//! let app = WinitApp::new("App", 1280, 800).with_graphics_api(GraphicsApi::Wgpu);
//! let scene = SceneHandle::new(my_scene);
//! let view = Md3Scene3D::new(scene.clone(), camera, host_gpu()).with_size(480.0, 320.0);
//! // Later, from a button: one redraw.
//! scene.edit(|s| s.set_ambient([0.2; 3]));
//! ```

// Explicit list: the same names `iron_scene3d::*` exposed.
pub use iron_scene3d::{
    animation, camera, gltf, light, load_glb, load_glb_with_warnings, load_gltf, load_gltf_under,
    load_gltf_under_with_warnings, load_gltf_with_warnings, material, math, mesh, orbit, player,
    ray, render, safe_relative_path, scene, texture, widget, Aabb, AlphaMode, AnimationClip,
    AnimationError, Camera, ClipPlayer, Environment, FileResolver, Filter, GltfError, GltfImport,
    GltfReport, GltfWarning, GltfWarningKind, GpuJob, GpuSource, Image, ImageId, Interpolation,
    Light, LightKind, LinearRgba, Mat4, Material, MaterialId, Md3Scene3D, Mesh, MeshError, MeshId,
    Node, NodeId, OrbitControls, PickEvent, PickKind, Projection, Quat, Ray, RaycastHit,
    RenderSettings, RenderStats, RenderTarget, Sampler, Scene, SceneHandle, SceneRenderer, Skin,
    SkinId, SkinVertex, TextureRef, ToneMapping, Track, TrackSample, TrackValues, Transform,
    TriangleHit, UriRefusal, Vec3, Vec4, Vertex, Wrap, COLOR_FORMAT, MAX_LIGHTS,
};
use std::sync::Arc;

/// Runs [`GpuJob`]s on the window host's GPU, on the UI thread, on the
/// next turn of its loop. Without a running host or before the GPU exists
/// the job is dropped, and the view asks again on its next paint. With
/// Direct3D 11 every job is dropped, with a warning in the log: ask for
/// `GraphicsApi::Wgpu` with `WinitApp::with_graphics_api`.
pub fn host_gpu() -> GpuSource {
    Arc::new(|job: GpuJob| {
        let Some(main) = crate::core::conductor::current_main_handle() else {
            return;
        };
        let _ = main.post(crate::window::app::host_job(move |app| {
            if let Some(gpu) = app.gpu_context() {
                job(&gpu);
            }
        }));
    })
}

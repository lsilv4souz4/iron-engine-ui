# iron-scene3d

3D scenes for Iron Engine UI apps: the parts of Three.js that apps need, in Rust, rendered on the same wgpu device as the UI.

On Windows the window opens with Direct3D 11 by default, which draws no 3D: an app that shows `Md3Scene3D` adds `.with_graphics_api(GraphicsApi::Wgpu)` to its `WinitApp`.

| Module | What it has |
| --- | --- |
| `math` | `Vec3`, `Vec4`, `Quat`, column-major `Mat4`, `Aabb` (right-handed, +Y up, depth 0..1) |
| `scene` | `Scene` arena of `Node`s with parent/child `Transform`s, world matrices, bounds, `raycast`, and a `revision` counter |
| `camera` | Perspective and orthographic `Camera`, the ray under a pixel |
| `ray` | `Ray` against boxes and triangles (Möller–Trumbore) |
| `mesh` | `Mesh` (checked triangles), `cuboid`, `sphere`, `plane` |
| `material` | glTF metallic-roughness `Material`, `LinearRgba`, `AlphaMode` |
| `light` | Directional, point and spot `Light` (KHR_lights_punctual units); `with_shadows` on the sun: 2048² shadow map (made on the first frame that needs it) fitted to the scene, 3x3 PCF |
| `render` | `SceneRenderer` and `RenderTarget`: one forward PBR pass, depth, 4x MSAA, PBR Neutral tone mapping, zero-copy texture for the UI, `render_if_changed` |
| `texture` | `Image`, `TextureRef`, `Sampler` (wrap and filter); mipmaps averaged in linear light |
| `gltf` | `load_glb`, `load_gltf` (+ resolver for external files): nodes, meshes, PBR materials with five textures on `TEXCOORD_0` or `TEXCOORD_1`, PNG/JPEG images, `KHR_lights_punctual`; own JSON reader |
| `animation`, `player` | `AnimationClip` / `Track` (linear, step, cubic spline), `ClipPlayer` (play, pause, speed, repeat; reduced motion shows a still pose); skinning with `Skin` and `SkinVertex` on the GPU |
| `scene` | `Node::with_instances` (one draw call, pick by instance), `Environment` gradient sky (diffuse + split-sum specular) |
| `render` | `RenderSettings::fxaa` post-process |
| `orbit` | `OrbitControls`: turn, zoom, pan, frame a box (no inertia) |
| `widget` | `Md3Scene3D` view widget (orbit, `on_pick` clicks and hover with highlight), `SceneHandle`, `GpuSource`; the facade's `iron_engine_ui::scene3d::host_gpu()` wires it to the window |

**Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (with `image-png`: PNG and JPEG), `iron-gpu-wgpu`; third-party: wgpu 30 and bytemuck (both already in the workspace).


## Loading glTF files safely

A glTF file is input from outside. The loader checks every index, range and count, caps the memory a file can decode into (`DECODE_BUDGET`) and the nodes it can create (`MAX_NODES`, `MAX_NODE_DEPTH`), and returns a `GltfError` instead of panicking.

**Warnings.** What the loader reads and ignores is not silent: `load_gltf_with_warnings`, `load_glb_with_warnings` and `load_gltf_under_with_warnings` return a `GltfReport` with the `import` and a list of `GltfWarning`s. Each has a `kind` with a stable `code()` (`texture-index`, `texcoord-set`, `attribute-count`, `scene-index`, `animation-track`, `animation-channel`, `extension-unsupported`) and `what`, the part of the file affected (for example `materials[2].baseColorTexture`). At most `MAX_WARNINGS` (256) are kept; `dropped_warnings` counts the rest. The plain `load_*` functions are unchanged and drop the warnings. An index that points outside its list for a mesh, material, node or accessor stays an error; an extension in `extensionsRequired` that is not supported stays an error.

**External files (the resolver policy).** The loader never opens a file itself: for a `.gltf` with a `.bin` or textures next to it, the app passes a `resolve` function. Use `gltf::FileResolver::new(base_folder)` as that function instead of writing one. It:

- percent-decodes the URI once (`a%20b.png` is `a b.png`), then refuses it if it is empty, has a bad `%` escape, a control character (NUL included), or a backslash;
- refuses any `:` (so `file:`, `http:` and drive letters such as `C:`) and any `data:` URI (the loader decodes `data:` URIs itself, before it asks to resolve);
- refuses a leading `/` (absolute path, `//host/share`) and any `..` segment, written in any way (`%2e%2e`, `%2f..%2f`);
- refuses names Windows treats specially (`CON`, `NUL`, `COM1`, a trailing dot or space, `<>"|?*`), so the answer is the same on every platform;
- after that text check, resolves the real path (following symbolic links) and reads the file only if it is still inside the base folder.

A refused URI gives `None`, so the load fails with `GltfError::MissingResource`; `FileResolver::refused()` lists the URIs refused and why (`UriRefusal`). `gltf::safe_relative_path(uri)` is the text check alone, for apps that read files another way (assets bundled in the app, a virtual file system). A `resolve` function written by hand must apply the same rules: the loader passes the URI from the file as it is.

Memory: counts are checked against the buffer before anything is reserved for them. An accessor without a `bufferView` (all zeros, allowed by glTF) has no buffer to check against, so it is limited only by the decode budget (512 MiB) and the 64M-value accessor limit.

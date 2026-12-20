# iron-gpu-d3d11

**Depends on:** `iron-engine-core` (paint commands, glyph atlas and quads).

The Direct3D 11 renderer of Iron Engine UI. It draws the same paint commands
as `iron-gpu-wgpu`, on Windows only, with about a third of the memory. The
host uses it on Windows unless the app declares something only wgpu does, and
`WinitApp::with_graphics_api` fixes one of the two. Only the chosen
renderer is loaded: `d3d11.dll` is opened by `Gpu::new`, not linked.

What it does not draw: 3D, textures that live in a wgpu device, vector scenes
with canvas layers (charts are rasterized on the CPU instead) and WGSL effects
written by the app. On other systems `Gpu::new` returns `Error::Unsupported`.

The shaders are the WGSL of `iron-gpu-wgpu`, translated by naga and compiled to
the bytecode in `shaders/`. After changing that WGSL:

```text
cargo run -p iron-gpu-d3d11 --example build_shaders
```

`tests/shaders.rs` fails while the bytecode is out of date. `tests/parity.rs`
and `tests/gallery.rs` compare the two renderers pixel by pixel.

# iron-gpu-d3d11

**Depends on:** `iron-engine-core` (paint commands, glyph atlas and quads).

The Direct3D 11 renderer of Iron Engine UI. It draws the same paint commands
as `iron-gpu-wgpu`, on Windows only. The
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

## The debug layer

`Gpu::with_debug_layer` opens the device with the debug layer of Direct3D 11,
which checks every call, and `Gpu::take_debug_messages` gives what it found. It
is for tests and for looking into a defect; `Gpu::new` never asks for it.
Windows brings the layer with its optional feature "Graphics Tools".

`tests/debug_layer.rs` draws with this renderer and with the wgpu one on
Direct3D 12, and fails on any warning or error. The other tests do the same with

```sh
IRON_GRAPHICS_DEBUG=1 cargo test -p iron-gpu-d3d11 -- --test-threads=1
```

# iron-gpu-wgpu

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-core` (scene and text input), `iron-platform` (GPU memory budget contracts), `iron-platform-detect` (current platform services), `md3-icons` (symbol font styles).

wgpu renderer of Iron Engine UI. It receives the neutral scene of
`iron-engine-core` (`PaintCommand`, `GpuPrimitiveInstance`, `MaterialStyle`) and
draws it on the GPU.

What lives here:

- `pipeline` and `text_pipeline`: SDF primitives and text with a glyph atlas;
- `material` and `ordered`: material compositor (blur, group opacity) and
  the ordered scene renderer with transforms and clips;
- `admission`, `memory`, `memory_probe`, `os_budget`, `gpu_profile`,
  `profiler`: frames in flight, memory accounting and the system budget;
- `damage` and `upload` (internal): dirty regions and the upload ring.

Boundary: it depends on `iron-engine-core`, `md3-design`, `iron-platform` (contracts),
`iron-platform-detect`, `md3-icons`, `wgpu` and `bytemuck`. It does not depend on
winit or on the widgets. The window and the event loop live in `iron-host-winit`;
whoever uses the engine normally imports everything through `iron_engine_ui::render`,
which re-exports this crate at the same paths as before.

No `#![warn(missing_docs)]`: the inherited public surface still has many
undocumented items.

## YUV video (`video_yuv`)

8-bit YUV 4:2:0 frames (NV12 and I420, the formats MediaCodec delivers) converted to RGB on the GPU: the planes are uploaded as the decoder delivers them (1.5 bytes per pixel) and a draw pass applies the color matrix (`Matrix::Bt601`/`Bt709`, limited or full range) and scales to the target. `yuv_to_rgb` is the CPU reference used by the tests. It was previously the `iron-video-yuv` crate; the facade still exposes `iron_engine_ui::video_yuv`.

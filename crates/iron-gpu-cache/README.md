# iron-gpu-cache

**Depends on:** no other workspace crate. **Works with:** wgpu 30 (the device
comes from your app, so the versions must be the same).

Compiled render pipelines kept between runs, so the first frame
does not compile them again. Vulkan only (Android, Linux, Windows with the
`vulkan` feature): wgpu 30 has no pipeline cache to fill on DX12 or Metal
(Metal keeps its own in the driver; on DX12 the shaders are compiled again
each run, which the host answers another way: it compiles ahead, off the UI
thread, the shaders of the renderers the app needed in earlier runs, with
`iron_gpu_wgpu::warm_shaders`).

`stored_state` says what the stored bytes are for an adapter (`Missing`,
`Refused`, `Valid(bytes)`), which the host reports in the run telemetry and
in `read_metrics` (`iron.gpu.pipeline_cache.*`), and `checksum` lets the
host skip a write of the bytes already stored. The host saves the cache
after the first frame and again whenever more pipelines were compiled (an
effect on first use), so a window that simply closes keeps them.

The bytes go to disk through the platform storage of the host; this crate
only wraps them in a header (format version, wgpu version, adapter key,
length and checksum) and hands them to `Device::create_pipeline_cache`, the
one `unsafe` call. Any mismatch drops the data and starts an empty cache.

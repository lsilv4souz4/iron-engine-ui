# iron-video

**Depends on:** `iron-gpu-wgpu` (YUV to RGB color matrices, `video_yuv`), `iron-engine-runtime` (the conductor creates the thread that frees the objects of a busy GPU, where Vulkan exists).

Video frames from the Android decoder (`AHardwareBuffer`) shown without any copy. The buffer is imported into Vulkan and converted to RGB on the GPU through a YCbCr sampler, into a `wgpu::Texture`.

- The device must be opened with `request_device` (the host does it).
- Off Vulkan, or without the sampler, `VideoFrames::new` answers `Unsupported`: keep `iron_gpu_wgpu::video_yuv`.
- On Windows the Vulkan path is built with the feature `vulkan`, off by default; Linux and Android always have it.
- `convert_nv12` runs the same pass from NV12 planes in memory (desktop and tests).
- All `unsafe` code is in `src/vulkan.rs`.

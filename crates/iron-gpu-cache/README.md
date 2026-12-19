# iron-gpu-cache

**Depends on:** no other workspace crate.

Compiled render pipelines kept between runs, so the first frame
does not compile them again. Vulkan only (Android, Linux, Windows with the
`vulkan` feature): DX12 and Metal keep their own cache in the driver.

The bytes go to disk through the platform storage of the host; this crate
only wraps them in a header (format version, wgpu version, adapter key,
length and checksum) and hands them to `Device::create_pipeline_cache`, the
one `unsafe` call. Any mismatch drops the data and starts an empty cache.

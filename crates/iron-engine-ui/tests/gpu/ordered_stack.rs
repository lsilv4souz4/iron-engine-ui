//! The ordered executor is created lazily on the UI thread, deep inside a
//! frame, the first time a scene needs it (an image, a material...). Building
//! it compiles every material/primitive/text pipeline; in a debug build the
//! shader translation needs far more stack than the frame has left (the
//! gallery's `--page=media_r9` aborted with `'main' has overflowed its
//! stack`). The renderer must build its pipelines on a stack of its own, so a
//! caller with little stack left can still create it.

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{GpuMemoryTracker, OrderedRenderer};

/// Stack left on the UI thread when the gallery first needs the executor is
/// well under 1 MiB; 256 KiB keeps the test meaningful in release too.
const SMALL_STACK: usize = 256 * 1024;

#[test]
fn ordered_renderer_builds_from_a_thread_with_little_stack(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, _queue) = block_on(adapter.request_device(&Default::default()))?;
    let built = std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            OrderedRenderer::new_with_memory(
                &device,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                [640, 480],
                256 * 1024 * 1024,
                GpuMemoryTracker::default(),
            )
            .map(|r| r.is_direct())
        })?
        .join()
        .map_err(|_| "thread panicked")??;
    assert!(!built, "the composed executor was built");
    Ok(())
}

//! What a device can do belongs to that device: opening or closing another
//! device does not change the answer for the first one (own test binary: the
//! `set_enabled` switch is process-wide).

use iron_video::{request_device, set_enabled, VideoError, VideoFrames};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn each_device_keeps_its_own_capability() -> Res<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        match iron_runtime::conductor::block_on(instance.request_adapter(&Default::default())) {
            Ok(adapter) => adapter,
            Err(e) => {
                if std::env::var_os("IRON_ALLOW_NO_VULKAN").is_some() {
                    eprintln!("SKIPPED (no Vulkan): no Vulkan adapter: {e}");
                    return Ok(());
                }
                return Err(format!("no Vulkan adapter: {e}").into());
            }
        };
    set_enabled(true);
    let (with_sampler, queue_a) =
        iron_runtime::conductor::block_on(request_device(&adapter, &Default::default()))?;
    // Another device opened later through `request_device` with the switch
    // off, and one opened by wgpu directly: neither has the sampler.
    set_enabled(false);
    let (plain, queue_b) =
        iron_runtime::conductor::block_on(request_device(&adapter, &Default::default()))?;
    let (direct, queue_c) =
        iron_runtime::conductor::block_on(adapter.request_device(&Default::default()))?;

    assert!(
        VideoFrames::new(&with_sampler, &queue_a).is_ok(),
        "the first device lost its sampler when another one was opened"
    );
    assert_eq!(
        VideoFrames::new(&plain, &queue_b).err(),
        Some(VideoError::Unsupported)
    );
    assert_eq!(
        VideoFrames::new(&direct, &queue_c).err(),
        Some(VideoError::Unsupported),
        "a device wgpu opened alone was taken for the last one with the sampler"
    );
    Ok(())
}

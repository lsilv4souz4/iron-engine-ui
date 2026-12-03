//! Without `set_enabled(true)` the device opens as before and the frames
//! answer "not available" (own test binary: the switch is process-wide).

/// A missing Vulkan device is a failure. Only `IRON_ALLOW_NO_VULKAN=1` lets
/// the test be skipped, and then the skip is printed with its reason.
fn missing(reason: String) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("IRON_ALLOW_NO_VULKAN").is_some() {
        eprintln!("SKIPPED (no Vulkan): {reason}");
        Ok(())
    } else {
        Err(reason.into())
    }
}

#[test]
fn off_by_default_the_device_opens_as_before() -> Result<(), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = match iron_engine_runtime::conductor::block_on(
        instance.request_adapter(&Default::default()),
    ) {
        Ok(adapter) => adapter,
        Err(e) => return missing(format!("no Vulkan adapter: {e}")),
    };
    let (device, queue) = match iron_engine_runtime::conductor::block_on(
        iron_video::request_device(&adapter, &Default::default()),
    ) {
        Ok(pair) => pair,
        Err(e) => return missing(format!("the Vulkan device did not open: {e}")),
    };
    assert_eq!(
        iron_video::VideoFrames::new(&device, &queue).err(),
        Some(iron_video::VideoError::Unsupported)
    );
    assert!(!iron_video::zero_copy_available(&device));
    Ok(())
}

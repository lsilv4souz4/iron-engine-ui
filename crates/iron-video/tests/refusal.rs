//! A device that the sampler path cannot open keeps the reason, and the
//! reason is reported (own test binary: the switch and the reason are
//! process-wide).

/// A missing adapter is a failure. Only `IRON_ALLOW_NO_VULKAN=1` lets the
/// test be skipped, and then the skip is printed with its reason.
fn missing(reason: String) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("IRON_ALLOW_NO_VULKAN").is_some() {
        eprintln!("SKIPPED (no DX12 adapter): {reason}");
        Ok(())
    } else {
        Err(reason.into())
    }
}

#[test]
fn a_non_vulkan_adapter_is_refused_and_the_reason_is_reported(
) -> Result<(), Box<dyn std::error::Error>> {
    iron_video::set_enabled(true);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = match iron_engine_runtime::conductor::block_on(
        instance.request_adapter(&Default::default()),
    ) {
        Ok(adapter) => adapter,
        Err(e) => return missing(format!("no DX12 adapter: {e}")),
    };
    // The device still opens, as an ordinary one (the fallback).
    iron_engine_runtime::conductor::block_on(iron_video::request_device(
        &adapter,
        &Default::default(),
    ))?;
    let reason =
        iron_video::device_refusal().ok_or("the refusal was not kept: device_refusal() is None")?;
    assert!(reason.contains("Vulkan"), "unexpected reason: {reason}");
    Ok(())
}

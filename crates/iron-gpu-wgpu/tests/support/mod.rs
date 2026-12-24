//! The device of the GPU tests.

/// Opens the default device. A missing one is a failure, so a machine
/// without a GPU cannot pass these tests without running them. Only
/// `IRON_ALLOW_NO_GPU=1` lets them be skipped: then the answer is `None` and
/// the skip is printed with its reason (run with `--nocapture`).
pub fn gpu() -> Result<Option<(wgpu::Device, wgpu::Queue)>, Box<dyn std::error::Error>> {
    let reason = match open() {
        Ok(opened) => return Ok(Some(opened)),
        Err(reason) => reason,
    };
    if std::env::var_os("IRON_ALLOW_NO_GPU").is_some() {
        eprintln!("SKIPPED (no GPU): {reason}");
        Ok(None)
    } else {
        Err(reason.into())
    }
}

fn open() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| format!("no GPU adapter: {e}"))?;
    iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
        .map_err(|e| format!("the GPU device did not open: {e}"))
}

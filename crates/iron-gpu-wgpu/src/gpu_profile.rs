//! `GpuProfile` from wgpu. The classification itself is the pure
//! function [`GpuProfile::classify`] in `iron-platform`; this module only
//! translates `wgpu::AdapterInfo`, `Limits` and downlevel capabilities into
//! the plain descriptor and the budgets into engine policies. Classification
//! uses device type and PCI vendor id, never a machine or model name.
use super::GpuFramePolicy;
use iron_platform::GpuBudget;
#[cfg(feature = "wgpu")]
use iron_platform::{GpuAdapterDescriptor, GpuBackendKind, GpuDeviceType, GpuProfile};

#[cfg(feature = "wgpu")]
/// Plain-data view of an adapter, testable without a GPU.
pub fn adapter_descriptor(
    info: &wgpu::AdapterInfo,
    limits: &wgpu::Limits,
    webgpu_compliant: bool,
) -> GpuAdapterDescriptor {
    GpuAdapterDescriptor {
        vendor_id: info.vendor,
        device_id: info.device,
        device_type: match info.device_type {
            wgpu::DeviceType::IntegratedGpu => GpuDeviceType::Integrated,
            wgpu::DeviceType::DiscreteGpu => GpuDeviceType::Discrete,
            wgpu::DeviceType::VirtualGpu => GpuDeviceType::Virtual,
            wgpu::DeviceType::Cpu => GpuDeviceType::Cpu,
            wgpu::DeviceType::Other => GpuDeviceType::Other,
        },
        backend: match info.backend {
            wgpu::Backend::Vulkan => GpuBackendKind::Vulkan,
            wgpu::Backend::Metal => GpuBackendKind::Metal,
            wgpu::Backend::Dx12 => GpuBackendKind::Dx12,
            wgpu::Backend::Gl => GpuBackendKind::Gl,
            wgpu::Backend::BrowserWebGpu => GpuBackendKind::BrowserWebGpu,
            _ => GpuBackendKind::Other,
        },
        max_texture_dimension_2d: limits.max_texture_dimension_2d,
        max_buffer_size: limits.max_buffer_size,
        webgpu_compliant,
    }
}

#[cfg(feature = "wgpu")]
/// Profile of a live adapter: `get_info()`, `limits()` and downlevel capabilities.
pub fn profile_for_adapter(adapter: &wgpu::Adapter) -> GpuProfile {
    GpuProfile::classify(&adapter_descriptor(
        &adapter.get_info(),
        &adapter.limits(),
        adapter.get_downlevel_capabilities().is_webgpu_compliant(),
    ))
}

/// Frame admission policy derived from a class budget.
pub fn frame_policy_for(budget: &GpuBudget) -> GpuFramePolicy {
    GpuFramePolicy {
        max_frames_in_flight: budget.max_frames_in_flight,
        memory_high_bytes: budget.memory_high_bytes,
        memory_low_bytes: budget.memory_low_bytes,
    }
}

#[cfg(all(test, feature = "wgpu"))]
mod tests {
    use super::*;
    use iron_platform::GpuClass;

    fn info(
        vendor: u32,
        device_type: wgpu::DeviceType,
        backend: wgpu::Backend,
    ) -> wgpu::AdapterInfo {
        let mut info = wgpu::AdapterInfo::new(device_type, backend);
        info.name = "synthetic adapter (name is never inspected)".into();
        info.vendor = vendor;
        info.device = 0x2D04;
        info
    }

    fn classify(vendor: u32, ty: wgpu::DeviceType, backend: wgpu::Backend) -> GpuProfile {
        GpuProfile::classify(&adapter_descriptor(
            &info(vendor, ty, backend),
            &wgpu::Limits::default(),
            true,
        ))
    }

    #[test]
    fn a_discrete_nvidia_dx12_adapter_keeps_the_historical_defaults() {
        // A discrete desktop GPU: discrete, vendor 0x10DE, DX12.
        let profile = classify(0x10DE, wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12);
        assert_eq!(profile.class, GpuClass::Discrete);
        assert!(!profile.capability_limited);
        let budget = profile.budget();
        assert_eq!(frame_policy_for(&budget), GpuFramePolicy::default());
        assert_eq!(budget.os_policy, Some(OsMemoryBudgetPolicy::default()));
    }

    #[test]
    fn device_type_and_backend_map_to_classes() {
        use wgpu::{Backend, DeviceType};
        assert_eq!(
            classify(0x8086, DeviceType::IntegratedGpu, Backend::Vulkan).class,
            GpuClass::Integrated
        );
        assert_eq!(
            classify(0x1414, DeviceType::Cpu, Backend::Dx12).class,
            GpuClass::Software
        );
        assert_eq!(
            classify(0x10DE, DeviceType::DiscreteGpu, Backend::BrowserWebGpu).class,
            GpuClass::Web
        );
        assert_eq!(
            classify(0x106B, DeviceType::Other, Backend::Metal).class,
            GpuClass::Integrated
        );
    }

    use super::super::OsMemoryBudgetPolicy;
}

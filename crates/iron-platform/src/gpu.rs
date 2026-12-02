//! `GpuProfile`: generic GPU classification by device type,
//! vendor (PCI vendor id), limits and downlevel capabilities.
//!
//! Machine names, board models or driver strings are never inspected: the
//! [`GpuProfile::classify`] function is pure over [`GpuAdapterDescriptor`], a
//! simple structure filled by the host from `wgpu::Adapter::get_info()`,
//! `limits()` and `get_downlevel_capabilities()`. Budgets come from
//! the class, not from the device.

use crate::OsMemoryBudgetPolicy;

const MIB: u64 = 1024 * 1024;

/// Device type reported by the graphics backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuDeviceType {
    /// Type not reported or unknown.
    Other,
    /// GPU integrated into the processor.
    Integrated,
    /// Dedicated GPU.
    Discrete,
    /// Virtual GPU (virtual machine).
    Virtual,
    /// Software rasterizer (WARP, llvmpipe...).
    Cpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Graphics API used by the adapter.
pub enum GpuBackendKind {
    /// Vulkan.
    Vulkan,
    /// Metal.
    Metal,
    /// Direct3D 12.
    Dx12,
    /// OpenGL or OpenGL ES.
    Gl,
    /// The browser's WebGPU.
    BrowserWebGpu,
    /// Another API.
    Other,
}

/// Vendor identified by the PCI vendor id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    /// NVIDIA.
    Nvidia,
    /// AMD.
    Amd,
    /// Intel.
    Intel,
    /// Apple.
    Apple,
    /// Qualcomm.
    Qualcomm,
    /// Arm.
    Arm,
    /// Imagination Technologies.
    ImaginationTechnologies,
    /// Microsoft software rasterizer (WARP / Basic Render Driver).
    Microsoft,
    /// Mesa (llvmpipe, lavapipe, softpipe).
    Mesa,
    /// PCI identifier with no known entry.
    Unknown(u32),
}

impl GpuVendor {
    /// Classifies a PCI vendor identifier.
    pub fn from_pci_id(vendor: u32) -> Self {
        match vendor {
            0x10DE => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 | 0x8087 => Self::Intel,
            0x106B => Self::Apple,
            0x5143 => Self::Qualcomm,
            0x13B5 => Self::Arm,
            0x1010 => Self::ImaginationTechnologies,
            0x1414 => Self::Microsoft,
            0x10005 => Self::Mesa,
            other => Self::Unknown(other),
        }
    }
}

/// Minimum adapter data, without `wgpu` types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuAdapterDescriptor {
    /// PCI identifier of the vendor.
    pub vendor_id: u32,
    /// Device identifier.
    pub device_id: u32,
    /// Device type reported by the backend.
    pub device_type: GpuDeviceType,
    /// Graphics API in use.
    pub backend: GpuBackendKind,
    /// `limits().max_texture_dimension_2d`.
    pub max_texture_dimension_2d: u32,
    /// `limits().max_buffer_size`.
    pub max_buffer_size: u64,
    /// `get_downlevel_capabilities().is_webgpu_compliant()`.
    pub webgpu_compliant: bool,
}

/// Budget class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuClass {
    /// Dedicated video memory.
    Discrete,
    /// Memory shared with the system (iGPU, SoC, virtual GPU).
    Integrated,
    /// Software rasterizer: no OS video budget.
    Software,
    /// Browser: the budget belongs to the browser, not the OS.
    Web,
}

/// Budgets derived from the class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuBudget {
    /// Frames in flight allowed for the class.
    pub max_frames_in_flight: u32,
    /// High watermark of the logical payload (bytes).
    pub memory_high_bytes: u64,
    /// Low watermark of the logical payload (bytes).
    pub memory_low_bytes: u64,
    /// `None` when the OS does not report a video budget for this class.
    pub os_policy: Option<OsMemoryBudgetPolicy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Budget class and vendor of an adapter.
pub struct GpuProfile {
    /// Budget class of the adapter.
    pub class: GpuClass,
    /// Vendor of the adapter.
    pub vendor: GpuVendor,
    /// Limits or capabilities below the comfortable minimum; halves
    /// the watermarks.
    pub capability_limited: bool,
}

/// Limits below which the adapter is treated as limited.
pub const MIN_COMFORTABLE_TEXTURE_DIMENSION: u32 = 8192;
/// Smallest `max_buffer_size` that is still considered comfortable.
pub const MIN_COMFORTABLE_BUFFER_SIZE: u64 = 256 * MIB;

impl GpuProfile {
    /// Pure and deterministic. Order of the rules:
    /// 1. a browser backend becomes `Web`;
    /// 2. `Cpu` and rasterizer vendors (Microsoft, Mesa) become `Software`;
    /// 3. `Discrete` becomes `Discrete`; `Integrated` and `Virtual` become `Integrated`;
    /// 4. unknown type (`Other`, common on GL): NVIDIA and AMD become
    ///    `Discrete`, any other vendor becomes `Integrated` (the
    ///    conservative side, with smaller budgets).
    ///
    /// `capability_limited` holds when the maximum 2D texture is smaller than 8192,
    /// the maximum buffer smaller than 256 MiB, or the adapter is not compliant with
    /// WebGPU and is not discrete.
    pub fn classify(adapter: &GpuAdapterDescriptor) -> Self {
        let vendor = GpuVendor::from_pci_id(adapter.vendor_id);
        let class = if adapter.backend == GpuBackendKind::BrowserWebGpu {
            GpuClass::Web
        } else if adapter.device_type == GpuDeviceType::Cpu
            || matches!(vendor, GpuVendor::Microsoft | GpuVendor::Mesa)
        {
            GpuClass::Software
        } else {
            match adapter.device_type {
                GpuDeviceType::Discrete => GpuClass::Discrete,
                GpuDeviceType::Integrated | GpuDeviceType::Virtual => GpuClass::Integrated,
                _ => match vendor {
                    GpuVendor::Nvidia | GpuVendor::Amd => GpuClass::Discrete,
                    _ => GpuClass::Integrated,
                },
            }
        };
        let capability_limited = adapter.max_texture_dimension_2d
            < MIN_COMFORTABLE_TEXTURE_DIMENSION
            || adapter.max_buffer_size < MIN_COMFORTABLE_BUFFER_SIZE
            || (!adapter.webgpu_compliant && class != GpuClass::Discrete);
        Self {
            class,
            vendor,
            capability_limited,
        }
    }

    /// Budget of the class. Discrete keeps the engine's historical values
    /// (2 frames, 512/384 MiB, headroom of 64 MiB or 10%).
    pub fn budget(&self) -> GpuBudget {
        let (frames, high, low, os_policy) = match self.class {
            GpuClass::Discrete => (
                2,
                512 * MIB,
                384 * MIB,
                Some(OsMemoryBudgetPolicy::default()),
            ),
            GpuClass::Integrated => (
                2,
                256 * MIB,
                192 * MIB,
                // Memory shared with the system: more headroom.
                Some(OsMemoryBudgetPolicy {
                    minimum_headroom_bytes: 96 * MIB,
                    headroom_basis_points: 1500,
                    recovery_basis_points: 800,
                    ..OsMemoryBudgetPolicy::default()
                }),
            ),
            GpuClass::Software => (1, 128 * MIB, 96 * MIB, None),
            GpuClass::Web => (2, 256 * MIB, 192 * MIB, None),
        };
        let (high, low) = if self.capability_limited {
            ((high / 2).max(64 * MIB), (low / 2).max(48 * MIB))
        } else {
            (high, low)
        };
        GpuBudget {
            max_frames_in_flight: frames,
            memory_high_bytes: high,
            memory_low_bytes: low,
            os_policy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(
        vendor_id: u32,
        device_type: GpuDeviceType,
        backend: GpuBackendKind,
    ) -> GpuAdapterDescriptor {
        GpuAdapterDescriptor {
            vendor_id,
            device_id: 0x1234,
            device_type,
            backend,
            max_texture_dimension_2d: 16384,
            max_buffer_size: 2048 * MIB,
            webgpu_compliant: true,
        }
    }

    #[test]
    fn discrete_gpus_keep_the_historical_budget_regardless_of_vendor() {
        for vendor in [0x10DE, 0x1002, 0x8086, 0xBEEF] {
            let profile = GpuProfile::classify(&adapter(
                vendor,
                GpuDeviceType::Discrete,
                GpuBackendKind::Dx12,
            ));
            assert_eq!(profile.class, GpuClass::Discrete);
            let budget = profile.budget();
            assert_eq!(budget.max_frames_in_flight, 2);
            assert_eq!(budget.memory_high_bytes, 512 * MIB);
            assert_eq!(budget.memory_low_bytes, 384 * MIB);
            assert_eq!(budget.os_policy, Some(OsMemoryBudgetPolicy::default()));
        }
    }

    #[test]
    fn integrated_and_virtual_are_conservative() {
        for kind in [GpuDeviceType::Integrated, GpuDeviceType::Virtual] {
            let profile = GpuProfile::classify(&adapter(0x8086, kind, GpuBackendKind::Vulkan));
            assert_eq!(profile.class, GpuClass::Integrated);
            let budget = profile.budget();
            assert!(budget.memory_high_bytes < 512 * MIB);
            assert!(budget.os_policy.is_some_and(|p| p.validate().is_ok()));
        }
    }

    #[test]
    fn software_rasterizers_are_detected_by_type_or_vendor() {
        let by_type =
            GpuProfile::classify(&adapter(0x9999, GpuDeviceType::Cpu, GpuBackendKind::Gl));
        let by_vendor =
            GpuProfile::classify(&adapter(0x1414, GpuDeviceType::Other, GpuBackendKind::Dx12));
        let mesa =
            GpuProfile::classify(&adapter(0x10005, GpuDeviceType::Other, GpuBackendKind::Gl));
        for profile in [by_type, by_vendor, mesa] {
            assert_eq!(profile.class, GpuClass::Software);
            let budget = profile.budget();
            assert_eq!(budget.max_frames_in_flight, 1);
            assert_eq!(budget.os_policy, None);
        }
        assert_eq!(by_vendor.vendor, GpuVendor::Microsoft);
    }

    #[test]
    fn browser_backend_is_web_even_if_the_device_looks_discrete() {
        let profile = GpuProfile::classify(&adapter(
            0x10DE,
            GpuDeviceType::Discrete,
            GpuBackendKind::BrowserWebGpu,
        ));
        assert_eq!(profile.class, GpuClass::Web);
        assert_eq!(profile.budget().os_policy, None);
    }

    #[test]
    fn unknown_device_type_falls_back_to_vendor_then_to_integrated() {
        let nvidia =
            GpuProfile::classify(&adapter(0x10DE, GpuDeviceType::Other, GpuBackendKind::Gl));
        let amd = GpuProfile::classify(&adapter(0x1002, GpuDeviceType::Other, GpuBackendKind::Gl));
        let apple = GpuProfile::classify(&adapter(
            0x106B,
            GpuDeviceType::Other,
            GpuBackendKind::Metal,
        ));
        let unknown =
            GpuProfile::classify(&adapter(0xABCD, GpuDeviceType::Other, GpuBackendKind::Gl));
        assert_eq!(nvidia.class, GpuClass::Discrete);
        assert_eq!(amd.class, GpuClass::Discrete);
        assert_eq!(apple.class, GpuClass::Integrated);
        assert_eq!(unknown.class, GpuClass::Integrated);
        assert_eq!(unknown.vendor, GpuVendor::Unknown(0xABCD));
    }

    #[test]
    fn low_limits_or_non_compliant_integrated_halve_the_watermarks() {
        let mut small = adapter(0x8086, GpuDeviceType::Integrated, GpuBackendKind::Gl);
        small.max_texture_dimension_2d = 4096;
        let limited = GpuProfile::classify(&small);
        assert!(limited.capability_limited);
        let normal = GpuProfile::classify(&adapter(
            0x8086,
            GpuDeviceType::Integrated,
            GpuBackendKind::Vulkan,
        ));
        assert!(!normal.capability_limited);
        assert_eq!(
            limited.budget().memory_high_bytes,
            normal.budget().memory_high_bytes / 2
        );

        let mut tiny_buffer = adapter(0x10DE, GpuDeviceType::Discrete, GpuBackendKind::Dx12);
        tiny_buffer.max_buffer_size = 64 * MIB;
        assert!(GpuProfile::classify(&tiny_buffer).capability_limited);

        // A discrete GPU that is not WebGPU-conformant (but has high limits) is not downgraded.
        let mut non_compliant = adapter(0x10DE, GpuDeviceType::Discrete, GpuBackendKind::Gl);
        non_compliant.webgpu_compliant = false;
        assert!(!GpuProfile::classify(&non_compliant).capability_limited);
        let mut non_compliant_igpu = adapter(0x8086, GpuDeviceType::Integrated, GpuBackendKind::Gl);
        non_compliant_igpu.webgpu_compliant = false;
        assert!(GpuProfile::classify(&non_compliant_igpu).capability_limited);
    }

    #[test]
    fn classification_ignores_device_id() {
        let a = GpuProfile::classify(&GpuAdapterDescriptor {
            device_id: 1,
            ..adapter(0x10DE, GpuDeviceType::Discrete, GpuBackendKind::Vulkan)
        });
        let b = GpuProfile::classify(&GpuAdapterDescriptor {
            device_id: 0xFFFF_FFFF,
            ..adapter(0x10DE, GpuDeviceType::Discrete, GpuBackendKind::Vulkan)
        });
        assert_eq!(a, b);
    }

    #[test]
    fn halved_watermarks_have_floors_and_stay_ordered() {
        let profile = GpuProfile {
            class: GpuClass::Software,
            vendor: GpuVendor::Mesa,
            capability_limited: true,
        };
        let budget = profile.budget();
        assert!(budget.memory_low_bytes <= budget.memory_high_bytes);
        assert!(budget.memory_low_bytes > 0);
    }
}

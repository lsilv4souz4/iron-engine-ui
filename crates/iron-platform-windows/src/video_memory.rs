//! Read-only current-process DXGI video-memory queries. Never sets reservations.
use windows::{
    core::Interface,
    Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ERROR_NOT_FOUND,
        DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO,
    },
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Video memory usage and budget for one adapter, in bytes.
pub struct VideoMemorySample {
    /// DXGI adapter LUID.
    pub adapter_luid: i64,
    /// Local (dedicated) memory in use.
    pub local_usage: u64,
    /// Local (dedicated) memory budget granted by the OS.
    pub local_budget: u64,
    /// Non-local (shared) memory in use.
    pub non_local_usage: u64,
    /// Non-local (shared) memory budget.
    pub non_local_budget: u64,
}
/// Why a [`VideoMemoryMonitor`] could not be opened or sampled.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VideoMemoryError {
    /// The vendor or device id is zero.
    UnknownAdapter {
        /// PCI vendor id.
        vendor: u32,
        /// PCI device id.
        device: u32,
    },
    /// No DXGI adapter has this vendor and device id.
    AdapterNotFound {
        /// PCI vendor id.
        vendor: u32,
        /// PCI device id.
        device: u32,
    },
    /// More than one DXGI adapter has this vendor and device id.
    AmbiguousAdapter {
        /// PCI vendor id.
        vendor: u32,
        /// PCI device id.
        device: u32,
    },
    /// More than 256 adapters were listed without reaching the end.
    EnumerationLimit,
    /// A DXGI call failed; the error carries its HRESULT.
    Dxgi(windows::core::Error),
}

impl std::fmt::Display for VideoMemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownAdapter { .. } => f.write_str("Unknown GPU adapter identity"),
            Self::AdapterNotFound { vendor, device } => write!(
                f,
                "GPU adapter not found in DXGI (vendor {vendor:#06x}, device {device:#06x})"
            ),
            Self::AmbiguousAdapter { vendor, device } => write!(
                f,
                "Ambiguous GPU identity: multiple matching DXGI adapters (vendor {vendor:#06x}, device {device:#06x})"
            ),
            Self::EnumerationLimit => f.write_str("DXGI adapter enumeration limit exceeded"),
            Self::Dxgi(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for VideoMemoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Dxgi(error) => Some(error),
            _ => None,
        }
    }
}

/// Create and use on the same native profiling/completion thread. Identity matching rejects ambiguous
/// identical GPUs rather than silently sampling another adapter.
///
/// Known limitation: two identical GPUs (same vendor and device id) are reported
/// as "Ambiguous" because the matching key is `(vendor, device)`. `wgpu::AdapterInfo`
/// (wgpu 30) carries no adapter LUID, so the engine cannot tell the DXGI adapters
/// apart; the monitor is then unavailable and the OS budget stays "unknown" instead
/// of sampling the wrong GPU.
#[derive(Debug)]
pub struct VideoMemoryMonitor {
    adapter: IDXGIAdapter3,
    luid: i64,
}
impl VideoMemoryMonitor {
    /// Opens a monitor for the adapter matching vendor and device ids; Err if the identity is unknown or ambiguous.
    pub fn new(vendor: u32, device: u32) -> Result<Self, VideoMemoryError> {
        if vendor == 0 || device == 0 {
            return Err(VideoMemoryError::UnknownAdapter { vendor, device });
        }
        // SAFETY: DXGI returns an owned COM interface; windows-rs releases it.
        let factory: IDXGIFactory1 =
            unsafe { CreateDXGIFactory1() }.map_err(VideoMemoryError::Dxgi)?;
        let mut found = None;
        for index in 0..256 {
            // SAFETY: factory is a live interface; index is bounds-checked by DXGI.
            let adapter = match unsafe { factory.EnumAdapters1(index) } {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => {
                    return found.ok_or(VideoMemoryError::AdapterNotFound { vendor, device })
                }
                Err(e) => return Err(VideoMemoryError::Dxgi(e)),
            };
            // SAFETY: live adapter; the generated binding initializes its result.
            let desc = unsafe { adapter.GetDesc1() }.map_err(VideoMemoryError::Dxgi)?;
            if desc.VendorId == vendor && desc.DeviceId == device {
                if found.is_some() {
                    return Err(VideoMemoryError::AmbiguousAdapter { vendor, device });
                }
                let adapter = adapter
                    .cast::<IDXGIAdapter3>()
                    .map_err(VideoMemoryError::Dxgi)?;
                let luid = (i64::from(desc.AdapterLuid.HighPart) << 32)
                    | i64::from(desc.AdapterLuid.LowPart);
                found = Some(Self { adapter, luid });
            }
        }
        Err(VideoMemoryError::EnumerationLimit)
    }
    /// Current usage and OS-assigned budget for this process, not system totals
    /// or a driver-provided peak. Local is not necessarily dedicated VRAM on UMA.
    pub fn sample(&self) -> Result<VideoMemorySample, VideoMemoryError> {
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: writable initialized output structs, valid adapter and node 0.
        // These queries do not mutate reservations, resources or other processes.
        unsafe {
            self.adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
                .map_err(VideoMemoryError::Dxgi)?;
            self.adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut non_local)
                .map_err(VideoMemoryError::Dxgi)?;
        }
        Ok(VideoMemorySample {
            adapter_luid: self.luid,
            local_usage: local.CurrentUsage,
            local_budget: local.Budget,
            non_local_usage: non_local.CurrentUsage,
            non_local_budget: non_local.Budget,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_memory_errors_carry_the_identity_and_text() {
        let err = VideoMemoryMonitor::new(0, 0x1234).err();
        assert_eq!(
            err,
            Some(VideoMemoryError::UnknownAdapter {
                vendor: 0,
                device: 0x1234
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Unknown GPU adapter identity")
        );
        assert_eq!(
            VideoMemoryError::AmbiguousAdapter {
                vendor: 0x10de,
                device: 0x2684
            }
            .to_string(),
            "Ambiguous GPU identity: multiple matching DXGI adapters (vendor 0x10de, device 0x2684)"
        );
        assert_eq!(
            VideoMemoryError::EnumerationLimit.to_string(),
            "DXGI adapter enumeration limit exceeded"
        );
        let dxgi = VideoMemoryError::Dxgi(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ));
        assert!(std::error::Error::source(&dxgi).is_some());
    }

    /// Identities that match no adapter go through the real DXGI
    /// enumeration to its end (`DXGI_ERROR_NOT_FOUND`) and come back as
    /// `AdapterNotFound` with the identity, not as a DXGI error.
    #[test]
    fn an_identity_no_adapter_has_is_not_found() {
        // 0xFFFF is no PCI vendor; 0x1414 (Microsoft, the WARP adapter every
        // Windows lists) with a device id it does not use.
        for (vendor, device) in [(0xFFFF, 0xFFFF), (0x1414, 0xFFFE)] {
            let err = VideoMemoryMonitor::new(vendor, device).err();
            assert_eq!(
                err,
                Some(VideoMemoryError::AdapterNotFound { vendor, device })
            );
            assert_eq!(
                err.map(|e| e.to_string()),
                Some(format!(
                    "GPU adapter not found in DXGI (vendor {vendor:#06x}, device {device:#06x})"
                ))
            );
        }
        assert_eq!(
            VideoMemoryMonitor::new(0x10de, 0).err(),
            Some(VideoMemoryError::UnknownAdapter {
                vendor: 0x10de,
                device: 0
            })
        );
    }

    /// An identity DXGI lists exactly once opens a monitor on that adapter.
    #[test]
    fn a_listed_identity_opens_its_adapter() -> windows::core::Result<()> {
        // SAFETY: owned COM interfaces released by windows-rs.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
        let mut listed = Vec::new();
        for index in 0.. {
            // SAFETY: live factory; DXGI checks the index.
            match unsafe { factory.EnumAdapters1(index) } {
                Ok(adapter) => {
                    // SAFETY: live adapter.
                    let desc = unsafe { adapter.GetDesc1() }?;
                    let luid = (i64::from(desc.AdapterLuid.HighPart) << 32)
                        | i64::from(desc.AdapterLuid.LowPart);
                    listed.push((desc.VendorId, desc.DeviceId, luid));
                }
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e),
            }
        }
        let unique = listed.iter().find(|(v, d, _)| {
            *v != 0
                && *d != 0
                && listed
                    .iter()
                    .filter(|(v2, d2, _)| v2 == v && d2 == d)
                    .count()
                    == 1
        });
        assert!(
            unique.is_some(),
            "DXGI listed no adapter with a unique identity: {listed:?}"
        );
        let Some(&(vendor, device, luid)) = unique else {
            return Ok(());
        };
        let monitor = VideoMemoryMonitor::new(vendor, device);
        let sample = monitor.as_ref().map(VideoMemoryMonitor::sample);
        assert!(
            matches!(sample, Ok(Ok(s)) if s.adapter_luid == luid),
            "{vendor:#06x}:{device:#06x} -> {sample:?}"
        );
        Ok(())
    }
}

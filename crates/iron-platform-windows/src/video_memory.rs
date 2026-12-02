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
    pub fn new(vendor: u32, device: u32) -> Result<Self, String> {
        if vendor == 0 || device == 0 {
            return Err("Unknown GPU adapter identity".into());
        }
        // SAFETY: DXGI returns an owned COM interface; windows-rs releases it.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(|e| e.to_string())?;
        let mut found = None;
        for index in 0..256 {
            // SAFETY: factory is a live interface; index is bounds-checked by DXGI.
            let adapter = match unsafe { factory.EnumAdapters1(index) } {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => {
                    return found.ok_or_else(|| "GPU adapter not found in DXGI".into())
                }
                Err(e) => return Err(e.to_string()),
            };
            // SAFETY: live adapter; the generated binding initializes its result.
            let desc = unsafe { adapter.GetDesc1() }.map_err(|e| e.to_string())?;
            if desc.VendorId == vendor && desc.DeviceId == device {
                if found.is_some() {
                    return Err("Ambiguous GPU identity: multiple matching DXGI adapters".into());
                }
                let adapter = adapter.cast::<IDXGIAdapter3>().map_err(|e| e.to_string())?;
                let luid = (i64::from(desc.AdapterLuid.HighPart) << 32)
                    | i64::from(desc.AdapterLuid.LowPart);
                found = Some(Self { adapter, luid });
            }
        }
        Err("DXGI adapter enumeration limit exceeded".into())
    }
    /// Current usage and OS-assigned budget for this process, not system totals
    /// or a driver-provided peak. Local is not necessarily dedicated VRAM on UMA.
    pub fn sample(&self) -> Result<VideoMemorySample, String> {
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: writable initialized output structs, valid adapter and node 0.
        // These queries do not mutate reservations, resources or other processes.
        unsafe {
            self.adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
                .map_err(|e| e.to_string())?;
            self.adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut non_local)
                .map_err(|e| e.to_string())?;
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

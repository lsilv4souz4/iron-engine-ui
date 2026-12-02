//! The engine reaches the system only through `iron-platform`
//! contracts, so a mock platform drives services, probes and storage
//! deterministically, without touching the OS.
use iron_engine_ui::platform::{mock::MockPlatform, GpuClass, OsVideoMemorySample, PlatformError};
use iron_engine_ui::render::{gpu_profile, GpuMemoryProbe};
use iron_engine_ui::services::{FileDialogOptions, PlatformServices, ServiceError};

#[test]
fn services_built_over_the_mock_platform_use_it_for_everything() -> Result<(), ServiceError> {
    let (platform, mock) = MockPlatform::services();
    let services = PlatformServices::from_platform(platform);

    assert!(!services.clipboard.is_isolated());
    services.clipboard.set_text("a\r\nb\n")?;
    assert_eq!(services.clipboard.get_text()?, "a\r\nb\n");

    services.open_url("https://example.com")?;
    assert!(services.open_url("file:///C:/Windows/notepad.exe").is_err());
    assert_eq!(mock.opened_urls(), vec!["https://example.com"]);

    mock.push_file_response(Ok(Some("layout.json".into())));
    let chosen = services
        .file_dialog
        .open_file_with(&FileDialogOptions::new("Open"))?;
    assert_eq!(chosen, Some("layout.json".into()));
    assert_eq!(mock.file_requests()[0].title, "Open");
    Ok(())
}

#[test]
fn unsupported_platform_errors_keep_their_category() {
    use iron_engine_ui::platform::stubs::stub_services;
    use iron_engine_ui::platform::OsFamily;
    let services = PlatformServices::from_platform(stub_services(OsFamily::Linux));
    assert!(matches!(
        services.clipboard.get_text(),
        Err(ServiceError::Unsupported(_))
    ));
    assert!(matches!(
        services.file_dialog.open_file("t", None),
        Err(ServiceError::Unsupported(_))
    ));
    assert!(matches!(
        services.open_url("https://example.com"),
        Err(ServiceError::Unsupported(_))
    ));
    assert!(matches!(
        services.open_url("javascript:alert(1)"),
        Err(ServiceError::OpenUrl(_))
    ));
}

#[test]
fn memory_probe_reads_the_os_budget_through_the_contract() {
    let (platform, mock) = MockPlatform::services();
    let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12);
    info.vendor = 0x10DE;
    info.device = 0x2D04;
    let mut probe = GpuMemoryProbe::with_platform(&info, &*platform.memory);
    assert!(probe.os_unavailable_reason().is_none());
    // No sample configured yet: the mock monitor reports an error, not zeros.
    let empty = probe.sample_os();
    assert_eq!(empty.os_local_usage_bytes, None);
    assert!(probe.os_unavailable_reason().is_some());

    mock.set_video_sample(Some(OsVideoMemorySample {
        adapter_luid: 7,
        local_usage: 100,
        local_budget: 1000,
        non_local_usage: 10,
        non_local_budget: 500,
    }));
    let sample = probe.sample_os();
    assert_eq!(sample.os_adapter_luid, Some(7));
    assert_eq!(sample.os_local_usage_bytes, Some(100));
    assert_eq!(sample.os_local_budget_bytes, Some(1000));
    assert_eq!(sample.peak_os_local_usage_bytes, Some(100));
    assert!(probe.os_unavailable_reason().is_none());
}

#[test]
fn memory_probe_on_a_platform_without_budget_says_so_honestly() {
    use iron_engine_ui::platform::{stubs::stub_services, OsFamily};
    let stubs = stub_services(OsFamily::Web);
    let info = wgpu::AdapterInfo::new(wgpu::DeviceType::Other, wgpu::Backend::BrowserWebGpu);
    let mut probe = GpuMemoryProbe::with_platform(&info, &*stubs.memory);
    assert_eq!(
        probe.os_unavailable_reason(),
        Some("OS video-memory queries unavailable on this platform")
    );
    assert_eq!(probe.sample_os().os_local_usage_bytes, None);
}

#[test]
fn gpu_profile_budget_matches_the_engine_defaults_for_a_discrete_adapter() {
    let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
    info.vendor = 0x1002;
    let descriptor = gpu_profile::adapter_descriptor(&info, &wgpu::Limits::default(), true);
    let profile = iron_engine_ui::platform::GpuProfile::classify(&descriptor);
    assert_eq!(profile.class, GpuClass::Discrete);
    assert_eq!(
        gpu_profile::frame_policy_for(&profile.budget()),
        iron_engine_ui::render::GpuFramePolicy::default()
    );
}

#[test]
fn platform_error_helpers_are_exposed() {
    assert!(PlatformError::unsupported("x", "y").is_unsupported());
}

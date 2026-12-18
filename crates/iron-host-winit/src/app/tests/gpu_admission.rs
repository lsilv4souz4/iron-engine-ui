use super::*;
#[test]
fn closed_or_hidden_waiters_cannot_block_other_native_windows(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = WinitApp::new("Admission test", 800, 600).with_gpu_frame_policy(
        iron_gpu_wgpu::GpuFramePolicy {
            max_frames_in_flight: 1,
            ..Default::default()
        },
    )?;
    let p = app.gpu_governor.try_acquire(1, 0, 10).ok_or("permit")?;
    assert!(app.gpu_governor.try_acquire(7, 0, 10).is_none());
    assert!(app.gpu_governor.try_acquire(8, 0, 10).is_none());
    app.set_native_occluded(WindowId::from(7), true);
    assert_eq!(app.gpu_governor.next_waiter(), Some(8));
    // Neither window exists any longer. Pruning does not release actual GPU work.
    app.retry_gpu_waiter();
    assert_eq!(app.gpu_governor.next_waiter(), None);
    assert_eq!(app.gpu_admission_stats().frames_in_flight, 1);
    drop(p);
    assert_eq!(app.gpu_admission_stats().frames_in_flight, 0);
    Ok(())
}
#[test]
fn admission_default_is_global_two_frames_and_memory_tracking_enabled() {
    let app = WinitApp::new("Admission test", 800, 600);
    assert_eq!(app.gpu_governor.policy().max_frames_in_flight, 2);
    assert!(app.gpu_memory.snapshot().tracking_enabled);
    assert_eq!(estimate_frame_bytes(1920, 1080), 34_226_176);
    assert!(estimate_frame_bytes(u32::MAX, u32::MAX) > 0);
}
#[test]
fn deferred_redraw_does_not_start_or_duplicate_diagnostic_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    let governor = iron_gpu_wgpu::GpuFrameGovernor::new(iron_gpu_wgpu::GpuFramePolicy {
        max_frames_in_flight: 1,
        ..Default::default()
    })?;
    let memory = iron_gpu_wgpu::GpuMemoryTracker::new();
    let diagnostics = Some(UiDiagnostics::new(8));
    let id = WindowId::from(1);
    let p = admit_native_frame(&governor, &memory, id, [800, 600], &diagnostics).ok_or("permit")?;
    assert!(admit_native_frame(&governor, &memory, id, [800, 600], &diagnostics).is_none());
    let d = diagnostics.as_ref().ok_or("diagnostics")?;
    assert_eq!(d.frame_counters().frames, 1);
    assert_eq!(d.frame_counters().submits, 0);
    drop(p);
    drop(admit_native_frame(
        &governor,
        &memory,
        id,
        [800, 600],
        &diagnostics,
    ));
    assert_eq!(d.frame_counters().frames, 2);
    Ok(())
}
#[test]
fn os_memory_policy_is_configurable_independently_of_frame_limits(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = WinitApp::new("Budget", 800, 600);
    assert_eq!(
        app.os_memory_policy.is_some(),
        crate::platform::shared().memory.supports_gpu_budget()
    );
    let app =
        app.with_os_memory_policy(None)?
            .with_gpu_frame_policy(iron_gpu_wgpu::GpuFramePolicy {
                max_frames_in_flight: 1,
                ..Default::default()
            })?;
    assert_eq!(app.os_memory_policy, None);
    assert_eq!(app.gpu_governor.policy().max_frames_in_flight, 1);
    let app = app.with_os_memory_policy(Some(Default::default()))?;
    assert!(app.os_memory_policy.is_some());
    assert_eq!(app.gpu_governor.policy().max_frames_in_flight, 1);
    Ok(())
}

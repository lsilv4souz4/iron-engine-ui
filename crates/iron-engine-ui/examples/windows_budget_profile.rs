//! Public native budget consumer. Channel waits belong to this offline CLI only.
use iron_engine_ui::{
    render::{GpuFrameGovernor, OsBudgetStatus, OsMemoryBudgetPolicy},
    window::GpuCompletionService,
};
use std::{
    future::Future,
    task::{Context, Poll, Waker},
    time::Duration,
};
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "windows-budget.csv".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    println!("adapter={:?}", adapter.get_info());
    let (device, _queue) = block_on(adapter.request_device(&Default::default()))?;
    let governor = GpuFrameGovernor::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new_with_os_memory_budget(
        device,
        adapter.get_info(),
        governor.clone(),
        OsMemoryBudgetPolicy::default(),
        move || {
            let _ = tx.send(());
        },
    )?;
    let mut csv=String::from("phase,status,updates,local_usage,local_budget,local_limit,nonlocal_usage,nonlocal_budget,nonlocal_limit,backend_report_present,admitted,under_pressure\n");
    for phase in ["initial", "explicit_refresh"] {
        if phase == "explicit_refresh" {
            assert!(service.refresh_memory_budget());
        }
        rx.recv_timeout(Duration::from_secs(15))?;
        let stats = governor.stats();
        let s = stats.os_budget;
        assert!(matches!(
            s.status,
            OsBudgetStatus::Available | OsBudgetStatus::Unavailable
        ));
        assert_eq!(s.observation.backend_reserved_bytes, None);
        assert_eq!(stats.admitted, 0);
        let v = |v: Option<u64>| v.map(|v| v.to_string()).unwrap_or_default();
        csv.push_str(&format!(
            "{phase},{:?},{},{},{},{},{},{},{},false,{},{}\n",
            s.status,
            s.updates,
            v(s.observation.os_local_usage_bytes),
            v(s.observation.os_local_budget_bytes),
            v(s.local_limit_bytes),
            v(s.observation.os_non_local_usage_bytes),
            v(s.observation.os_non_local_budget_bytes),
            v(s.non_local_limit_bytes),
            stats.admitted,
            s.under_pressure
        ));
        println!("{phase}={s:?}");
    }
    assert!(!service.is_failed());
    std::fs::write(&destination, csv)?;
    println!("CSV={destination}");
    Ok(())
}

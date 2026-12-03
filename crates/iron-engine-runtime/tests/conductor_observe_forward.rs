//! A job on the I/O executor shows up in the shared observer
//! (`iron_engine_runtime::observe`). Own file: the observer is process-wide.

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::mpsc;
use std::time::Duration;

#[test]
fn an_io_job_is_recorded_with_its_run_time() -> Result<(), Box<dyn std::error::Error>> {
    let observer = iron_engine_runtime::observe::global();
    observer.reset();
    observer.set_enabled(true);
    let (tx, rx) = mpsc::channel();
    let _reply = iron_engine_runtime::conductor::spawn_blocking(
        "observe-probe",
        || std::thread::sleep(Duration::from_millis(2)),
        move || {
            let _ = tx.send(());
        },
    )?;
    rx.recv_timeout(Duration::from_secs(5))?;
    let mut count = 0;
    for _ in 0..1000 {
        if count > 0 {
            break;
        }
        count = observer
            .snapshot()
            .queues
            .iter()
            .find(|q| q.name == "io")
            .map_or(0, |q| q.job_ms.count);
        std::thread::sleep(Duration::from_millis(5));
    }
    observer.set_enabled(false);
    observer.reset();
    assert!(count >= 1, "no io job recorded");
    Ok(())
}

//! The process-wide executors start no thread before their first job. This
//! file is its own test process with a single test, so nothing else used
//! the executors before it.

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{
    compute_threads, executor_stats, spawn_with, SpawnError, Traits,
};
use std::time::Duration;

#[test]
fn executors_start_threads_only_on_first_use() -> Result<(), SpawnError> {
    let before = executor_stats();
    assert_eq!(before.compute.threads, 0);
    assert_eq!(before.io.threads, 0);
    assert_eq!(before.compute.max_threads, compute_threads());
    assert_eq!(before.compute.submitted, 0);

    let reply = spawn_with(Traits::compute(), || 2 + 2, || {})?;
    assert_eq!(reply.recv_timeout(Duration::from_secs(10)), Ok(4));

    let after = executor_stats();
    assert_eq!(after.compute.threads, 1, "one job needs one thread");
    assert_eq!(after.compute.submitted, 1);
    assert_eq!(after.io.threads, 0, "the I/O executor is still untouched");
    Ok(())
}

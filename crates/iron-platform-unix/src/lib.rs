//! What Linux and macOS share in the `iron-platform` contracts.
//!
//! **Depends on:** `iron-platform` (the contracts it implements) and, on Linux and macOS only, `iron-engine-runtime` (the conductor creates the socket's thread).
//!
//! * `UnixSocketInstanceChannel`: the single-instance channel over a Unix
//!   socket (only `std`, no FFI), on Linux and macOS.
//! * `process_cpu_time`: process CPU time through `getrusage` with the
//!   Darwin ABI, on macOS and iOS only. It is the only `unsafe` of the crate.
//!
//! What chooses this crate is `iron-platform-detect` (the channel) and
//! `iron-platform-macos` / `iron-platform-ios` (the CPU time).

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod instance;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use instance::UnixSocketInstanceChannel;

// The MCP token file, readable only by its owner.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod private_file;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use private_file::write_private_file;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod rusage;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use rusage::process_cpu_time;

/// Sum of user and kernel time from two `(seconds, microseconds)` pairs;
/// `None` if any part is negative or out of range.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", test)),
    allow(dead_code)
)]
fn timevals_to_duration(user: (i64, i32), system: (i64, i32)) -> Option<std::time::Duration> {
    use std::time::Duration;
    let part = |(sec, usec): (i64, i32)| {
        let sec = u64::try_from(sec).ok()?;
        let usec = u64::try_from(usec).ok().filter(|u| *u < 1_000_000)?;
        Some(Duration::from_secs(sec) + Duration::from_micros(usec))
    };
    part(user)?.checked_add(part(system)?)
}

#[cfg(test)]
mod tests {
    use super::timevals_to_duration;
    use std::time::Duration;

    #[test]
    fn timevals_add_and_reject_garbage() {
        assert_eq!(
            timevals_to_duration((1, 500_000), (0, 250_000)),
            Some(Duration::from_millis(1750))
        );
        assert_eq!(timevals_to_duration((-1, 0), (0, 0)), None);
        assert_eq!(timevals_to_duration((0, 1_000_000), (0, 0)), None);
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[test]
    fn cpu_time_grows_with_work() {
        let first = super::process_cpu_time();
        let mut x = 0u64;
        for i in 0..3_000_000u64 {
            x = x.wrapping_mul(31).wrapping_add(i);
        }
        std::hint::black_box(x);
        let second = super::process_cpu_time();
        assert!(first.is_some() && second >= first, "{first:?} {second:?}");
    }
}

//! Process-wide CPU accounting for idle probes. Read-only, no handles kept.
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetCurrentThreadStackLimits, GetProcessTimes},
};

fn filetime_100ns(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// User plus kernel CPU time consumed by the current process so far.
pub fn process_cpu_time() -> Option<Duration> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing,
    // and the four FILETIME out-parameters are valid, writable locals for the
    // duration of this synchronous call.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    let ticks = filetime_100ns(kernel).saturating_add(filetime_100ns(user));
    Some(Duration::from_nanos(ticks.saturating_mul(100)))
}

/// Stack reserved for the calling thread (`GetCurrentThreadStackLimits`):
/// 1 MB for the main thread of an executable linked without `/STACK`.
pub fn thread_stack_bytes() -> Option<u64> {
    let (mut low, mut high) = (0usize, 0usize);
    // SAFETY: the two out-parameters are valid, writable locals for the
    // duration of this synchronous call, which takes no handles.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    u64::try_from(high.checked_sub(low)?).ok()
}

/// Asks Windows to take back the idle pages of this process
/// (`SetProcessWorkingSetSizeEx(-1, -1)`); they come back on demand.
pub fn trim_working_set() -> bool {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing;
    // (usize::MAX, usize::MAX) is the documented "trim" request and the call
    // takes no pointers.
    unsafe {
        windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            0,
        ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread spawned with a known stack reserve reports about that much
    /// (Windows rounds the reserve up to whole pages).
    #[test]
    fn thread_stack_reserve_is_reported() {
        const WANTED: usize = 3 * 1024 * 1024;
        let seen = std::thread::Builder::new()
            .stack_size(WANTED)
            .spawn(thread_stack_bytes)
            .and_then(|handle| {
                handle
                    .join()
                    .map_err(|_| std::io::Error::other("thread panicked"))
            });
        let bytes = seen.as_ref().ok().copied().flatten();
        assert!(bytes.is_some(), "no stack size: {seen:?}");
        let bytes = bytes.unwrap_or(0);
        let wanted = WANTED as u64;
        assert!(
            (wanted..wanted + 64 * 1024).contains(&bytes),
            "{bytes} bytes for a {wanted}-byte reserve"
        );
        assert!(thread_stack_bytes().is_some_and(|b| b >= 64 * 1024));
    }

    #[test]
    fn cpu_time_is_available_and_monotonic() {
        let first = process_cpu_time();
        assert!(first.is_some());
        // Burn CPU until the clock (coarse: ~1-16 ms) visibly advances; bounded
        // by wall time so a broken clock fails instead of hanging.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut spin = 0u64;
        let mut later = process_cpu_time();
        while later <= first && std::time::Instant::now() < deadline {
            for i in 0..1_000_000u64 {
                spin = std::hint::black_box(spin.wrapping_add(i ^ (spin >> 3)));
            }
            later = process_cpu_time();
        }
        std::hint::black_box(spin);
        assert!(
            later > first,
            "CPU time never advanced: {first:?} -> {later:?}"
        );
    }
}

#[cfg(test)]
mod trim_tests {
    /// Windows accepts the trim request for this process.
    #[test]
    fn trimming_the_working_set_is_accepted() {
        assert!(super::trim_working_set());
    }
}

/// The process working set (memory resident in RAM), in bytes.
pub fn process_resident_bytes() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: an all-zero PROCESS_MEMORY_COUNTERS is a valid value of this
    // plain C struct of integers.
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = size;
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing;
    // `counters` is a valid, writable local of `size` bytes for this call.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some(counters.WorkingSetSize as u64)
}

#[cfg(test)]
mod resident_tests {
    #[test]
    fn the_working_set_is_known_and_plausible() {
        let bytes = super::process_resident_bytes().unwrap_or_default();
        assert!(bytes > 1024 * 1024, "{bytes}");
    }
}

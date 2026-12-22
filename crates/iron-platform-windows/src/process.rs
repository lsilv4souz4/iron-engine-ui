//! Process-wide CPU accounting for idle probes. Read-only, no handles kept.
use iron_platform::ProcessSample;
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
    let (_, kernel, user) = process_times()?;
    Some(kernel + user)
}

/// Start of the process (in 100 ns of the system clock), kernel and user time.
fn process_times() -> Option<(u64, Duration, Duration)> {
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
    let time = |t| Duration::from_nanos(filetime_100ns(t).saturating_mul(100));
    Some((filetime_100ns(creation), time(kernel), time(user)))
}

/// Everything Windows tells about the process in one reading.
pub(crate) fn sample() -> ProcessSample {
    use windows_sys::Win32::System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
        },
        SystemInformation::GetSystemTimeAsFileTime,
        Threading::GetProcessHandleCount,
        WindowsProgramming::QueryProcessCycleTime,
    };
    let mut s = ProcessSample::default();
    if let Some((started, kernel, user)) = process_times() {
        s.cpu_system = Some(kernel);
        s.cpu_user = Some(user);
        let mut now = FILETIME::default();
        // SAFETY: a valid, writable local.
        unsafe { GetSystemTimeAsFileTime(&mut now) };
        s.uptime = filetime_100ns(now)
            .checked_sub(started)
            .map(|t| Duration::from_nanos(t.saturating_mul(100)));
    }
    let mut cycles = 0u64;
    let mut handles = 0u32;
    // SAFETY: a pseudo-handle that needs no closing and writable locals.
    unsafe {
        if QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) != 0 {
            s.cpu_cycles = Some(cycles);
        }
        if GetProcessHandleCount(GetCurrentProcess(), &mut handles) != 0 {
            s.handles = Some(handles);
        }
    }
    let mut memory = PROCESS_MEMORY_COUNTERS_EX2::default();
    let full = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>();
    // Before Windows 10 22H2 there is no private working set: the same
    // structure without its last two fields.
    for size in [full, full - 16] {
        memory.cb = size as u32;
        // SAFETY: `memory` starts with the fields of PROCESS_MEMORY_COUNTERS
        // and has at least `size` writable bytes.
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                std::ptr::from_mut(&mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
                size as u32,
            )
        };
        if ok != 0 {
            s.resident_bytes = Some(memory.WorkingSetSize as u64);
            s.peak_resident_bytes = Some(memory.PeakWorkingSetSize as u64);
            s.committed_bytes = Some(memory.PrivateUsage as u64);
            s.minor_faults = Some(u64::from(memory.PageFaultCount));
            s.private_resident_bytes =
                (size == full).then_some(memory.PrivateWorkingSetSize as u64);
            break;
        }
    }
    s.threads = thread_count();
    s
}

/// The kind of core this thread runs on now.
pub(crate) fn core_kind() -> Option<iron_platform::CoreKind> {
    use windows_sys::Win32::System::{
        Kernel::PROCESSOR_NUMBER, Threading::GetCurrentProcessorNumberEx,
    };
    static CORES: std::sync::OnceLock<iron_platform::CoreMap> = std::sync::OnceLock::new();
    let cores = CORES.get_or_init(core_map);
    let mut now = PROCESSOR_NUMBER::default();
    // SAFETY: a valid, writable local.
    unsafe { GetCurrentProcessorNumberEx(&mut now) };
    cores.kind(core_number(now.Group, now.Number))
}

fn core_number(group: u16, number: u8) -> u32 {
    (u32::from(group) << 8) | u32::from(number)
}

/// Every core with its efficiency class: the higher, the faster.
fn core_map() -> iron_platform::CoreMap {
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
    };
    const ONE: usize = std::mem::size_of::<SYSTEM_CPU_SET_INFORMATION>();
    let mut bytes = 0u32;
    // SAFETY: no buffer is given, only the place for the size it needs; a null
    // process means the cores of the system.
    unsafe {
        GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut bytes, std::ptr::null_mut(), 0)
    };
    let mut list = vec![SYSTEM_CPU_SET_INFORMATION::default(); bytes as usize / ONE];
    let room = u32::try_from(list.len() * ONE).unwrap_or(0);
    // SAFETY: `list` has `room` writable bytes and the alignment of its items.
    let ok = unsafe {
        GetSystemCpuSetInformation(list.as_mut_ptr(), room, &mut bytes, std::ptr::null_mut(), 0)
    };
    // Items of another size (a later Windows) could not be read as a list.
    if ok == 0 || list.iter().any(|item| item.Size as usize != ONE) {
        return iron_platform::CoreMap::default();
    }
    iron_platform::CoreMap::new(list.iter().map(|item| {
        // SAFETY: `CpuSet` is the only member of this union.
        let core = unsafe { item.Anonymous.CpuSet };
        (
            core_number(core.Group, core.LogicalProcessorIndex),
            u32::from(core.EfficiencyClass),
        )
    }))
}

/// Threads of this process, from the system's list of processes.
fn thread_count() -> Option<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let own = std::process::id();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: the list is an owned handle, closed below; `entry` has its size
    // set, as the calls require.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut more = Process32FirstW(list, &mut entry) != 0;
        while more && entry.th32ProcessID != own {
            more = Process32NextW(list, &mut entry) != 0;
        }
        CloseHandle(list);
        more.then_some(entry.cntThreads)
    }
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

    /// The reading follows what the process does: memory it takes, time it
    /// spends, threads it starts.
    #[test]
    fn the_sample_follows_the_process() {
        let before = sample();
        assert!(before.threads.is_some_and(|t| t >= 1), "{before:?}");
        assert!(before.handles.is_some_and(|h| h > 0), "{before:?}");
        assert!(before.resident_bytes <= before.peak_resident_bytes);
        assert!(before.private_resident_bytes <= before.resident_bytes);
        let taken = std::hint::black_box(vec![1u8; 32 * 1024 * 1024]);
        let after = sample();
        let grown = |f: fn(&ProcessSample) -> Option<u64>| {
            f(&after)
                .unwrap_or(0)
                .saturating_sub(f(&before).unwrap_or(0))
        };
        // Other tests of the process may free memory meanwhile: a margin.
        assert!(grown(|s| s.committed_bytes) > 24 * 1024 * 1024, "{after:?}");
        assert!(grown(|s| s.minor_faults) > 0);
        assert!(grown(|s| s.cpu_cycles) > 0);
        assert!(after.uptime > before.uptime);
        drop(taken);
    }

    /// On a machine with two kinds of core the thread is on one of them; on
    /// any other there is no kind to tell.
    #[test]
    fn the_kind_of_core_is_told_only_where_there_are_two() {
        let map = core_map();
        let kinds: Vec<_> = (0..256).filter_map(|n| map.kind(n)).collect();
        println!("{kinds:?}");
        assert_eq!(core_kind().is_some(), !kinds.is_empty());
        if !kinds.is_empty() {
            assert!(kinds.contains(&iron_platform::CoreKind::Fast));
            assert!(kinds.contains(&iron_platform::CoreKind::Slow));
        }
    }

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

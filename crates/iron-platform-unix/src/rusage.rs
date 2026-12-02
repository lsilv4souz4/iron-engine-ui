//! Process CPU time through `getrusage` (Darwin ABI, macOS and iOS).

use std::time::Duration;

#[repr(C)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i32,
}

/// Darwin's `struct rusage`: two `timeval` and 14 `long`.
#[repr(C)]
struct Rusage {
    ru_utime: Timeval,
    ru_stime: Timeval,
    rest: [i64; 14],
}

const RUSAGE_SELF: i32 = 0;

extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

/// Sum of user and kernel time of this process; `None` if the call fails or
/// returns a value out of range.
#[allow(unsafe_code)]
pub fn process_cpu_time() -> Option<Duration> {
    let zero = || Timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut usage = Rusage {
        ru_utime: zero(),
        ru_stime: zero(),
        rest: [0; 14],
    };
    // SAFETY: `usage` is a valid `struct rusage` writable during the
    // synchronous call; `RUSAGE_SELF` asks about this process.
    if unsafe { getrusage(RUSAGE_SELF, &mut usage) } != 0 {
        return None;
    }
    crate::timevals_to_duration(
        (usage.ru_utime.tv_sec, usage.ru_utime.tv_usec),
        (usage.ru_stime.tv_sec, usage.ru_stime.tv_usec),
    )
}

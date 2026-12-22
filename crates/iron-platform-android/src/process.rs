//! Process CPU time read from `/proc/self/stat` (fields `utime` and
//! `stime`, in clock ticks). On Android the tick (`CLK_TCK`) is fixed at
//! 100 by the kernel ABI, so there is no `getconf` to query; outside
//! Android the metric is unavailable (`None`), never an assumed value.

use crate::AndroidPlatform;
use iron_platform::ProcessMetrics;
use std::time::Duration;

/// Ticks per second (`USER_HZ`) exposed in `/proc/<pid>/stat`. Android
/// uses the fixed value 100 defined by the kernel ABI, regardless of the
/// internal timer frequency, so there is no need to ask the system.
const CLOCK_TICKS: u64 = 100;

/// `utime + stime` (in ticks) of a line of `/proc/<pid>/stat`. The process
/// name (field 2) sits between parentheses and may contain spaces and
/// parentheses: counting starts after the last `)`.
pub(crate) fn parse_stat_ticks(stat: &str) -> Option<u64> {
    iron_platform::cpu_ticks_from_proc_stat(stat)
}

/// Ticks converted to a duration, with `ticks_per_second` coming from the system.
pub(crate) fn ticks_to_duration(ticks: u64, ticks_per_second: u64) -> Option<Duration> {
    iron_platform::clock_ticks_to_duration(ticks, ticks_per_second)
}

impl ProcessMetrics for AndroidPlatform {
    fn process_platform(&self) -> &'static str {
        "android"
    }

    /// Process CPU time. Outside Android the metric is unknown,
    /// so it returns `None` instead of inventing a value.
    fn cpu_time(&self) -> Option<Duration> {
        if !cfg!(target_os = "android") {
            return None;
        }
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        ticks_to_duration(parse_stat_ticks(&stat)?, CLOCK_TICKS)
    }
    fn resident_bytes(&self) -> Option<u64> {
        if !cfg!(target_os = "android") {
            return None;
        }
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        iron_platform::resident_bytes_from_proc_status(&status)
    }
    fn core_kind(&self) -> Option<iron_platform::CoreKind> {
        if !cfg!(target_os = "android") {
            return None;
        }
        static CORES: std::sync::OnceLock<iron_platform::CoreMap> = std::sync::OnceLock::new();
        let read = |file: &str| std::fs::read_to_string(file).ok();
        let cores = CORES.get_or_init(|| iron_platform::CoreMap::from_sysfs(read));
        cores.kind(iron_platform::core_from_proc_stat(&read(
            "/proc/thread-self/stat",
        )?)?)
    }
    fn sample(&self) -> iron_platform::ProcessSample {
        if !cfg!(target_os = "android") {
            return iron_platform::ProcessSample::default();
        }
        let mut sample = iron_platform::ProcessSample::default();
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            sample.read_proc_status(&status);
        }
        if let (Ok(stat), Some(ticks)) = (
            std::fs::read_to_string("/proc/self/stat"),
            Some(CLOCK_TICKS),
        ) {
            sample.read_proc_stat(&stat, ticks);
        }
        // One entry per open file; the folder being read is one of them.
        sample.file_descriptors = std::fs::read_dir("/proc/self/fd")
            .ok()
            .and_then(|files| u32::try_from(files.count().saturating_sub(1)).ok());
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_line_survives_spaces_and_parentheses_in_the_name() {
        let line = "4242 (a (b) c) S 1 2 3 4 5 6 7 8 9 10 250 75 0 0 20 0 1 0 100 0 0";
        assert_eq!(parse_stat_ticks(line), Some(325));
        assert_eq!(parse_stat_ticks("1 (x) S 1 2"), None);
        assert_eq!(parse_stat_ticks("sem nome"), None);
    }

    #[test]
    fn ticks_convert_with_the_system_rate() {
        assert_eq!(
            ticks_to_duration(325, 100),
            Some(Duration::from_millis(3250))
        );
        assert_eq!(
            ticks_to_duration(1, 1024),
            Some(Duration::from_nanos(976_562))
        );
        assert_eq!(ticks_to_duration(5, 0), None);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn cpu_time_is_unknown_off_android() {
        assert_eq!(AndroidPlatform.cpu_time(), None);
    }
}

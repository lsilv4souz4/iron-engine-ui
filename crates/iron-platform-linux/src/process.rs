//! Process CPU time read from `/proc/self/stat` (fields `utime` and
//! `stime`, in clock ticks). The tick duration (`CLK_TCK`) comes from
//! `getconf CLK_TCK`, queried once per process; without it the metric
//! is unavailable (`None`), never an assumed value.

use crate::system::run;
use crate::LinuxPlatform;
use iron_platform::ProcessMetrics;
use std::sync::OnceLock;
use std::time::Duration;

/// `utime + stime` (in ticks) of a `/proc/<pid>/stat` line. The process
/// name (field 2) sits between parentheses and may contain spaces and
/// parentheses: counting starts after the last `)`.
pub(crate) fn parse_stat_ticks(stat: &str) -> Option<u64> {
    iron_platform::cpu_ticks_from_proc_stat(stat)
}

/// Ticks converted to a duration, with `ticks_per_second` coming from the system.
pub(crate) fn ticks_to_duration(ticks: u64, ticks_per_second: u64) -> Option<Duration> {
    iron_platform::clock_ticks_to_duration(ticks, ticks_per_second)
}

/// Positive `CLK_TCK` from the `getconf` output.
pub(crate) fn parse_clock_ticks(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|ticks| *ticks > 0)
}

fn clock_ticks() -> Option<u64> {
    static TICKS: OnceLock<Option<u64>> = OnceLock::new();
    *TICKS.get_or_init(|| {
        run("getconf", &["CLK_TCK"])
            .ok()
            .filter(|done| done.success)
            .and_then(|done| parse_clock_ticks(&done.stdout))
    })
}

impl ProcessMetrics for LinuxPlatform {
    fn process_platform(&self) -> &'static str {
        "linux"
    }

    fn cpu_time(&self) -> Option<Duration> {
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        ticks_to_duration(parse_stat_ticks(&stat)?, clock_ticks()?)
    }
    fn resident_bytes(&self) -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        iron_platform::resident_bytes_from_proc_status(&status)
    }
    fn core_kind(&self) -> Option<iron_platform::CoreKind> {
        static CORES: std::sync::OnceLock<iron_platform::CoreMap> = std::sync::OnceLock::new();
        let read = |file: &str| std::fs::read_to_string(file).ok();
        let cores = CORES.get_or_init(|| iron_platform::CoreMap::from_sysfs(read));
        cores.kind(iron_platform::core_from_proc_stat(&read(
            "/proc/thread-self/stat",
        )?)?)
    }
    fn sample(&self) -> iron_platform::ProcessSample {
        let mut sample = iron_platform::ProcessSample::default();
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            sample.read_proc_status(&status);
        }
        if let (Ok(stat), Some(ticks)) = (std::fs::read_to_string("/proc/self/stat"), clock_ticks())
        {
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
        assert_eq!(parse_clock_ticks("100\n"), Some(100));
        assert_eq!(parse_clock_ticks("0"), None);
        assert_eq!(parse_clock_ticks("undefined"), None);
    }
}

//! What a process uses, as the system counts it: the numbers a profiler reads
//! from outside, asked from inside.
//!
//! Every field is optional: `None` means the platform does not tell, never
//! zero. Reading them costs a few system calls; nothing here runs by itself.

use std::time::Duration;

/// One reading of the process, from [`ProcessMetrics::sample`](crate::ProcessMetrics::sample).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessSample {
    /// CPU time spent in the program's own code.
    pub cpu_user: Option<Duration>,
    /// CPU time spent in the system on its behalf.
    pub cpu_system: Option<Duration>,
    /// CPU cycles used. Exact where CPU time counts whole clock ticks and
    /// misses work that always ends between two of them.
    pub cpu_cycles: Option<u64>,
    /// Memory resident in RAM, the pages shared with other programs included.
    pub resident_bytes: Option<u64>,
    /// Resident memory only this process uses: what closing it gives back.
    pub private_resident_bytes: Option<u64>,
    /// The most resident memory it has had.
    pub peak_resident_bytes: Option<u64>,
    /// Private memory promised to the process, in RAM or not (commit charge).
    pub committed_bytes: Option<u64>,
    /// Address space in use.
    pub virtual_bytes: Option<u64>,
    /// Threads.
    pub threads: Option<u32>,
    /// Open handles (Windows).
    pub handles: Option<u32>,
    /// Open file descriptors (Linux, Android).
    pub file_descriptors: Option<u32>,
    /// Page faults answered without the disk; every fault where the platform
    /// does not tell them apart.
    pub minor_faults: Option<u64>,
    /// Page faults that read from the disk.
    pub major_faults: Option<u64>,
    /// Times a thread gave the CPU up by itself.
    pub voluntary_switches: Option<u64>,
    /// Times the system took the CPU from a thread.
    pub involuntary_switches: Option<u64>,
    /// Time since the process started.
    pub uptime: Option<Duration>,
}

impl ProcessSample {
    /// User plus system CPU time.
    pub fn cpu_total(&self) -> Option<Duration> {
        match (self.cpu_user, self.cpu_system) {
            (None, None) => None,
            (user, system) => Some(user.unwrap_or_default() + system.unwrap_or_default()),
        }
    }

    /// Fills in what the text of `/proc/self/status` tells (Linux, Android).
    pub fn read_proc_status(&mut self, status: &str) {
        for line in status.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let Some(number) = value
                .split_ascii_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
            else {
                continue;
            };
            let bytes = number.checked_mul(1024);
            match key {
                "VmRSS" => self.resident_bytes = bytes,
                "VmHWM" => self.peak_resident_bytes = bytes,
                "VmSize" => self.virtual_bytes = bytes,
                // Anonymous pages: the part no file backs.
                "RssAnon" => self.private_resident_bytes = bytes,
                "VmData" => self.committed_bytes = bytes,
                "Threads" => self.threads = u32::try_from(number).ok(),
                "voluntary_ctxt_switches" => self.voluntary_switches = Some(number),
                "nonvoluntary_ctxt_switches" => self.involuntary_switches = Some(number),
                _ => {}
            }
        }
    }

    /// Fills in what a `/proc/self/stat` line tells, with the clock ticks per
    /// second of the system (Linux, Android).
    pub fn read_proc_stat(&mut self, stat: &str, ticks_per_second: u64) {
        let Some(rest) = stat.rfind(')').and_then(|at| stat.get(at + 1..)) else {
            return;
        };
        // Field 3 (`state`) is the first one after the name.
        let field =
            |n: usize| -> Option<u64> { rest.split_ascii_whitespace().nth(n - 3)?.parse().ok() };
        let time = |n| crate::clock_ticks_to_duration(field(n)?, ticks_per_second);
        self.minor_faults = field(10);
        self.major_faults = field(12);
        self.cpu_user = time(14);
        self.cpu_system = time(15);
    }
}

/// What the process uses of the GPU, from
/// [`ProcessMetrics::gpu_usage`](crate::ProcessMetrics::gpu_usage).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuProcessUsage {
    /// Share of the time each kind of engine (`3D`, `Copy`, `VideoDecode`...)
    /// worked for this process since the reading before, 0 to 1. Empty in the
    /// first reading and when the GPU rested.
    pub engines: Vec<(String, f64)>,
    /// Sum over the engines since the reading before (can pass 1); `None` in
    /// the first reading.
    pub utilization: Option<f64>,
    /// Memory of the graphics card in use.
    pub dedicated_bytes: Option<u64>,
    /// System memory the GPU uses.
    pub shared_bytes: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_files_fill_the_sample() {
        let mut s = ProcessSample::default();
        s.read_proc_status(
            "Name:\tapp\nVmSize:\t 4000 kB\nVmHWM:\t 300 kB\nVmRSS:\t 200 kB\nRssAnon:\t 120 kB\nThreads:\t9\nvoluntary_ctxt_switches:\t31\nnonvoluntary_ctxt_switches:\t7\n",
        );
        s.read_proc_stat(
            "42 (my (odd) app) S 1 2 3 4 5 6 70 8 3 10 250 50 0 0 20 0 1",
            100,
        );
        assert_eq!(s.resident_bytes, Some(200 * 1024));
        assert_eq!(s.peak_resident_bytes, Some(300 * 1024));
        assert_eq!(s.private_resident_bytes, Some(120 * 1024));
        assert_eq!(s.virtual_bytes, Some(4000 * 1024));
        assert_eq!(
            (s.threads, s.voluntary_switches, s.involuntary_switches),
            (Some(9), Some(31), Some(7))
        );
        assert_eq!((s.minor_faults, s.major_faults), (Some(70), Some(3)));
        assert_eq!(s.cpu_total(), Some(Duration::from_secs(3)));
    }

    #[test]
    fn garbage_leaves_everything_unknown() {
        let mut s = ProcessSample::default();
        s.read_proc_status("no colon here\nVmRSS: many kB\n");
        s.read_proc_stat("no name", 100);
        assert_eq!(s, ProcessSample::default());
        assert_eq!(s.cpu_total(), None);
    }
}

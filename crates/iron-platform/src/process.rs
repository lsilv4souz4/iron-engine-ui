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

/// Which cores of a processor with two kinds of them a thread runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreKind {
    /// The cores made for speed.
    Fast,
    /// The cores made to save energy: the same work takes longer there.
    Slow,
}

/// The cores of the machine and how fast each is, to tell which kind one is.
#[derive(Clone, Debug, Default)]
pub struct CoreMap {
    /// Number of the core and its speed, in any unit; the larger, the faster.
    speeds: Vec<(u32, u32)>,
}

impl CoreMap {
    /// The cores with their number and speed (in any unit that grows with it).
    pub fn new(speeds: impl IntoIterator<Item = (u32, u32)>) -> Self {
        Self {
            speeds: speeds.into_iter().collect(),
        }
    }

    /// The cores as Linux and Android tell them; `read` gives the text of a
    /// file, `None` when it is not there.
    pub fn from_sysfs(read: impl Fn(&str) -> Option<String>) -> Self {
        let speed = |file: String| read(&file)?.trim().parse::<u32>().ok();
        let all = |file: &str| -> Vec<(u32, u32)> {
            (0u32..1024)
                .map_while(|n| Some((n, speed(format!("/sys/devices/system/cpu/cpu{n}/{file}"))?)))
                .collect()
        };
        let capacity = all("cpu_capacity");
        Self {
            speeds: if capacity.is_empty() {
                all("cpufreq/cpuinfo_max_freq")
            } else {
                capacity
            },
        }
    }

    /// The kind of a core. `None` when the machine has only one kind, or does
    /// not tell. Slow is under two thirds of the fastest: the few percent
    /// between cores of the same design are not another kind.
    pub fn kind(&self, core: u32) -> Option<CoreKind> {
        let fastest = self.speeds.iter().map(|(_, s)| *s).max()?;
        let slow = |speed: u32| u64::from(speed) * 3 < u64::from(fastest) * 2;
        if !self.speeds.iter().any(|(_, s)| slow(*s)) {
            return None;
        }
        let (_, speed) = self.speeds.iter().find(|(n, _)| *n == core)?;
        Some(if slow(*speed) {
            CoreKind::Slow
        } else {
            CoreKind::Fast
        })
    }
}

/// The core a thread last ran on, from its `/proc/.../stat` line.
pub fn core_from_proc_stat(stat: &str) -> Option<u32> {
    // Field 39; the first one after the name is field 3.
    let rest = stat.get(stat.rfind(')')? + 1..)?;
    rest.split_ascii_whitespace().nth(36)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_is_slow_next_to_the_fastest_of_the_machine() {
        // Two kinds, as Windows ranks them.
        let two = CoreMap::new([(0, 1), (1, 1), (2, 0), (3, 0)]);
        assert_eq!(two.kind(1), Some(CoreKind::Fast));
        assert_eq!(two.kind(2), Some(CoreKind::Slow));
        assert_eq!(two.kind(9), None);
        // One kind, with the favored core a little faster.
        let one = CoreMap::new([(0, 5_600), (1, 5_400), (2, 5_400)]);
        assert_eq!(one.kind(0), None);
        assert_eq!(CoreMap::default().kind(0), None);
        // A phone: little, middle and big cores.
        let phone = CoreMap::from_sysfs(|file| {
            let speeds = ["325", "325", "870", "1024"];
            let n = file
                .strip_prefix("/sys/devices/system/cpu/cpu")?
                .strip_suffix("/cpu_capacity")?;
            Some(format!("{}\n", speeds.get(n.parse::<usize>().ok()?)?))
        });
        assert_eq!(phone.kind(0), Some(CoreKind::Slow));
        assert_eq!(phone.kind(2), Some(CoreKind::Fast));
        assert_eq!(phone.kind(3), Some(CoreKind::Fast));
    }

    #[test]
    fn the_core_is_field_39_of_the_stat_line() {
        let after: Vec<String> = (4..=52).map(|n| n.to_string()).collect();
        let line = format!("7 (a (b) c) S {}", after.join(" "));
        assert_eq!(core_from_proc_stat(&line), Some(39));
        assert_eq!(core_from_proc_stat("7 (a) S 1"), None);
    }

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

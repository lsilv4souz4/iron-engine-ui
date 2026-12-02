//! Process CPU time through `getrusage`. Outside iOS the metric is
//! unavailable (`None`), never an assumed value.

use crate::IosPlatform;
use iron_platform::ProcessMetrics;
use std::time::Duration;

impl ProcessMetrics for IosPlatform {
    fn process_platform(&self) -> &'static str {
        "ios"
    }

    fn cpu_time(&self) -> Option<Duration> {
        #[cfg(target_os = "ios")]
        {
            iron_platform_unix::process_cpu_time()
        }
        #[cfg(not(target_os = "ios"))]
        {
            None
        }
    }
}

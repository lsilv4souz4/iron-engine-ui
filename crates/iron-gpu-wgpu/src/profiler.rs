//! Opt-in GPU timestamp envelopes. No polling, waiting, submission or timers.
//! Device creation must explicitly request TIMESTAMP_QUERY when supported.
pub use iron_engine_core::scene::GpuTimingSample;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Counters describing timestamp scope activity.
pub struct GpuProfileCounters {
    /// Scopes encoded into a command buffer.
    pub encoded: u64,
    /// Scopes skipped because every slot was busy.
    pub capacity_dropped: u64,
    /// Completed samples discarded because the history was full.
    pub history_dropped: u64,
    /// Readback mappings that failed.
    pub readback_errors: u64,
    /// Samples whose timestamps could not be decoded.
    pub invalid_timestamps: u64,
}
#[derive(Debug, Default)]
struct History {
    samples: VecDeque<GpuTimingSample>,
    counters: GpuProfileCounters,
}
#[derive(Debug)]
struct Slot {
    queries: wgpu::QuerySet,
    resolve: super::memory::TrackedBuffer,
    readback: super::memory::TrackedBuffer,
    busy: Arc<AtomicBool>,
}
#[derive(Debug)]
struct Lease(Arc<AtomicBool>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
/// A bounded ring of independent query/readback resources. A full ring skips
/// instrumentation, never rendering. Collection depends on the host's normal
/// submit/poll processing. Dropping an unsubmitted encoder releases its lease.
#[derive(Debug)]
pub struct GpuProfiler {
    slots: Vec<Slot>,
    period_ns: f64,
    history: Arc<Mutex<History>>,
}
impl GpuProfiler {
    /// Creates a profiler with `max_in_flight` slots (1..=64) and no memory tracking.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        max_in_flight: usize,
    ) -> Result<Self, GpuProfilerError> {
        Self::new_with_memory(
            device,
            queue,
            max_in_flight,
            super::GpuMemoryTracker::default(),
        )
    }
    /// Like `new`, reporting its query buffers to `memory`. Slots exist only when TIMESTAMP_QUERY is supported.
    pub fn new_with_memory(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        max_in_flight: usize,
        memory: super::GpuMemoryTracker,
    ) -> Result<Self, GpuProfilerError> {
        if !(1..=64).contains(&max_in_flight) {
            return Err(GpuProfilerError::SlotCount { max_in_flight });
        }
        let period_ns = f64::from(queue.get_timestamp_period());
        let supported = device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            && period_ns.is_finite()
            && period_ns > 0.0;
        let slots = if supported {
            (0..max_in_flight)
                .map(|_| Slot {
                    queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                        label: Some("UI GPU timestamps"),
                        ty: wgpu::QueryType::Timestamp,
                        count: 2,
                    }),
                    resolve: memory.create_buffer(
                        device,
                        &wgpu::BufferDescriptor {
                            label: Some("UI timestamp resolve"),
                            size: 256,
                            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                            mapped_at_creation: false,
                        },
                    ),
                    readback: memory.create_buffer(
                        device,
                        &wgpu::BufferDescriptor {
                            label: Some("UI timestamp readback"),
                            size: 16,
                            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                            mapped_at_creation: false,
                        },
                    ),
                    busy: Arc::new(AtomicBool::new(false)),
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(Self {
            slots,
            period_ns,
            history: Arc::default(),
        })
    }
    /// True when timestamp slots were created.
    pub fn is_supported(&self) -> bool {
        !self.slots.is_empty()
    }
    /// Number of slots still in flight.
    pub fn pending_slots(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.busy.load(Ordering::Acquire))
            .count()
    }
    /// Buffer payload only; excludes driver-owned query storage and resources in flight.
    pub fn retained_buffer_bytes(&self) -> u64 {
        self.slots.len() as u64 * (256 + 16)
    }
    /// Current profiler counters.
    pub fn counters(&self) -> GpuProfileCounters {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .counters
    }
    /// At most 256 completed samples are retained. Export outside measured code.
    pub fn drain_samples(&self) -> Vec<GpuTimingSample> {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .samples
            .drain(..)
            .collect()
    }
    /// Enclose any work encoded into this same encoder. Empty compute-pass markers
    /// require only TIMESTAMP_QUERY, not native-only inside-encoder extensions.
    /// Samples become available asynchronously after the host submits this encoder.
    pub fn measure<R>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        tag: u64,
        work: impl FnOnce(&mut wgpu::CommandEncoder) -> R,
    ) -> R {
        self.try_measure(encoder, tag, work).0
    }
    /// [`measure`](Self::measure) that also says whether the scope was
    /// encoded: `false` when timestamps are unsupported or every slot is
    /// still in flight (no sample will ever carry `tag`).
    pub fn try_measure<R>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        tag: u64,
        work: impl FnOnce(&mut wgpu::CommandEncoder) -> R,
    ) -> (R, bool) {
        if !self.is_supported() {
            return (work(encoder), false);
        }
        let Some(slot) = self.slots.iter().find(|s| {
            s.busy
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        }) else {
            self.history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .counters
                .capacity_dropped += 1;
            return (work(encoder), false);
        };
        let lease = Lease(slot.busy.clone());
        drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("UI GPU scope begin"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &slot.queries,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: None,
            }),
        }));
        let result = work(encoder);
        drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("UI GPU scope end"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &slot.queries,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(1),
            }),
        }));
        slot.resolve.track(encoder);
        slot.readback.track(encoder);
        encoder.resolve_query_set(&slot.queries, 0..2, &slot.resolve, 0);
        encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.readback, 0, 16);
        let buffer = slot.readback.clone();
        let history = self.history.clone();
        let period = self.period_ns;
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .counters
            .encoded += 1;
        encoder.map_buffer_on_submit(&slot.readback, wgpu::MapMode::Read, .., move |mapped| {
            // Keep the lease captured even when the encoder is discarded before submit.
            let _lease = lease;
            if mapped.is_err() {
                history
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .counters
                    .readback_errors += 1;
                return;
            }
            let elapsed = buffer
                .slice(..)
                .get_mapped_range()
                .ok()
                .and_then(|bytes| decode_interval(&bytes, period));
            buffer.unmap();
            let mut history = history.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(elapsed_ns) = elapsed {
                if history.samples.len() == 256 {
                    history.samples.pop_front();
                    history.counters.history_dropped += 1;
                }
                history
                    .samples
                    .push_back(GpuTimingSample { tag, elapsed_ns });
            } else {
                history.counters.invalid_timestamps += 1;
            }
        });
        (result, true)
    }
}
/// A process-wide unique tag for a timestamp scope, shared by the ordered
/// executor and the host's flat path so a result never matches two frames.
pub fn next_gpu_tag() -> u64 {
    static NEXT_TAG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_TAG.fetch_add(1, Ordering::Relaxed)
}
/// Why a [`GpuProfiler`] could not be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GpuProfilerError {
    /// `max_in_flight` is outside `1..=64`.
    SlotCount {
        /// The rejected slot count.
        max_in_flight: usize,
    },
}

impl std::fmt::Display for GpuProfilerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SlotCount { max_in_flight } => {
                write!(f, "GPU profile slots must be 1..=64, got {max_in_flight}")
            }
        }
    }
}

impl std::error::Error for GpuProfilerError {}

fn decode_interval(bytes: &[u8], period: f64) -> Option<f64> {
    if !period.is_finite() || period <= 0.0 {
        return None;
    }
    let start = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
    let end = u64::from_le_bytes(bytes.get(8..16)?.try_into().ok()?);
    let ns = end.checked_sub(start)? as f64 * period;
    ns.is_finite().then_some(ns)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slot_count_error_names_the_rejected_count() {
        let err = GpuProfilerError::SlotCount { max_in_flight: 0 };
        assert!(matches!(
            err,
            GpuProfilerError::SlotCount { max_in_flight: 0 }
        ));
        assert_eq!(err.to_string(), "GPU profile slots must be 1..=64, got 0");
    }
    #[test]
    fn timestamp_decode_rejects_reversed_invalid_and_short_data() {
        let bytes = [12u64.to_le_bytes(), 32u64.to_le_bytes()].concat();
        assert_eq!(decode_interval(&bytes, 2.5), Some(50.0));
        assert_eq!(decode_interval(&bytes[..8], 1.0), None);
        assert_eq!(decode_interval(&bytes, f64::NAN), None);
        assert_eq!(decode_interval(&bytes, 0.0), None);
        let reversed = [32u64.to_le_bytes(), 12u64.to_le_bytes()].concat();
        assert_eq!(decode_interval(&reversed, 1.0), None);
    }
}

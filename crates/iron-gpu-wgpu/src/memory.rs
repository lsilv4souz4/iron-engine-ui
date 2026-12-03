//! Logical GPU payload lifetimes, independent of allocator reservation/residency.
//! Pending means encoded work whose completion/discard has not been observed.
pub use iron_engine_core::scene::GpuMemorySnapshot;
use std::{
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Mutex},
};
use wgpu::util::DeviceExt;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
/// Category of a tracked GPU resource.
pub enum GpuMemoryKind {
    /// Material (sampled) textures.
    MaterialTexture,
    /// Glyph atlas textures.
    GlyphAtlas,
    /// Vertex buffers.
    VertexBuffer,
    /// Uniform buffers.
    UniformBuffer,
    /// Upload and other generic buffers.
    UploadBuffer,
    /// Buffers used for profiling readback and query resolution.
    ProfilingBuffer,
    /// External (image) textures.
    ImageTexture,
    /// Render targets kept between frames: the persistent frame of
    /// the flat path's partial repaint.
    FrameTexture,
}

// The snapshot has one slot per kind, and the last kind takes the
// last slot.
const _: () =
    assert!(GpuMemoryKind::FrameTexture as usize + 1 == iron_engine_core::scene::GPU_MEMORY_KINDS);
#[derive(Debug, Clone, Copy)]
struct Record {
    bytes: u64,
    kind: GpuMemoryKind,
    owner: bool,
    pending: u64,
    /// Epoch of the open batch that already holds one pending reference.
    batch: u64,
}
/// One encoding scope collecting every resource it touches: one
/// completion callback per scope instead of one boxed closure per `track`.
#[derive(Debug)]
struct OpenBatch {
    /// Address of the encoder being recorded; tracks against another encoder
    /// fall back to per-resource leases.
    encoder: usize,
    epoch: u64,
    ids: Vec<u64>,
}
#[derive(Debug, Default)]
struct State {
    records: HashMap<u64, Record>,
    next: u64,
    stats: GpuMemorySnapshot,
    batch: Option<OpenBatch>,
    epoch: u64,
}
impl State {
    fn account(&mut self, r: Record, add: bool) {
        let apply = |value: &mut u64, amount: u64| {
            if add {
                *value += amount;
            } else {
                *value -= amount;
            }
        };
        apply(&mut self.stats.live_resources, 1);
        apply(&mut self.stats.live_bytes, r.bytes);
        if let Some(slot) = self.stats.live_bytes_by_kind.get_mut(r.kind as usize) {
            apply(slot, r.bytes);
        }
        if r.owner {
            apply(&mut self.stats.retained_bytes, r.bytes);
        }
        if r.pending > 0 {
            apply(&mut self.stats.pending_bytes, r.bytes);
            if !r.owner {
                apply(&mut self.stats.retired_pending_bytes, r.bytes);
            }
        }
    }
    fn peaks(&mut self) {
        self.stats.peak_live_bytes = self.stats.peak_live_bytes.max(self.stats.live_bytes);
        self.stats.peak_pending_bytes = self.stats.peak_pending_bytes.max(self.stats.pending_bytes);
        self.stats.peak_retired_pending_bytes = self
            .stats
            .peak_retired_pending_bytes
            .max(self.stats.retired_pending_bytes);
        self.stats.peak_pending_scopes = self
            .stats
            .peak_pending_scopes
            .max(self.stats.pending_scopes);
    }
    fn change(&mut self, id: u64, f: impl FnOnce(&mut Record)) {
        let Some(record) = self.records.get_mut(&id) else {
            return;
        };
        let before = *record;
        f(record);
        let after = *record;
        self.account(before, false);
        if after.owner || after.pending > 0 {
            self.account(after, true);
        } else {
            self.records.remove(&id);
        }
        self.peaks();
    }
}
/// What the UI holds on the GPU ([`GpuMemoryTracker::ui_report`]), so an
/// app can tell its own allocations from the UI's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiGpuMemoryReport {
    /// `false`: the tracker is disabled and the byte counts are zero.
    pub tracking_enabled: bool,
    /// Textures the UI allocated (materials, glyph atlas, uploaded images).
    pub texture_bytes: u64,
    /// Buffers the UI allocated (vertices, uniforms, uploads, profiling).
    pub buffer_bytes: u64,
    /// `texture_bytes + buffer_bytes`.
    pub total_bytes: u64,
    /// Live UI resources.
    pub resources: u64,
    /// App textures registered for zero-copy display on this thread (their
    /// memory belongs to the app).
    pub app_textures: usize,
    /// `wgpu::Instance`s the host created in this process (filled by the
    /// host; 1 in a normal run). A second instance in the process belongs
    /// to someone else, for example an app compositor not sharing the
    /// UI's device.
    pub wgpu_instances: usize,
}
/// Share one tracker across renderers on a device to avoid double counting shared
/// resources. Disabled by default: no registry/callback allocation in normal mode.
#[derive(Debug, Default, Clone)]
pub struct GpuMemoryTracker(Option<Arc<Mutex<State>>>);
impl GpuMemoryTracker {
    /// Creates an enabled tracker with empty state.
    pub fn new() -> Self {
        Self(Some(Arc::new(Mutex::new(State {
            stats: GpuMemorySnapshot {
                tracking_enabled: true,
                ..Default::default()
            },
            ..Default::default()
        }))))
    }
    /// Current statistics; all zeros with tracking disabled.
    pub fn snapshot(&self) -> GpuMemorySnapshot {
        self.0
            .as_ref()
            .map_or_else(GpuMemorySnapshot::default, |s| {
                s.lock().unwrap_or_else(|p| p.into_inner()).stats
            })
    }
    /// Diagnostics: GPU memory the UI itself owns, split into textures
    /// and buffers, from this tracker's counters (all zeros while tracking is
    /// disabled: enable it with [`GpuMemoryTracker::new`]). App-owned
    /// textures shown through `WgpuTextureExt::from_wgpu` are not included.
    pub fn ui_report(&self) -> UiGpuMemoryReport {
        let s = self.snapshot();
        let by = |kind: GpuMemoryKind| {
            s.live_bytes_by_kind
                .get(kind as usize)
                .copied()
                .unwrap_or_default()
        };
        let texture_bytes = by(GpuMemoryKind::MaterialTexture)
            + by(GpuMemoryKind::GlyphAtlas)
            + by(GpuMemoryKind::ImageTexture);
        UiGpuMemoryReport {
            tracking_enabled: s.tracking_enabled,
            texture_bytes,
            buffer_bytes: s.live_bytes.saturating_sub(texture_bytes),
            total_bytes: s.live_bytes,
            resources: s.live_resources,
            app_textures: crate::app_texture::app_texture_count(),
            wgpu_instances: 0,
        }
    }
    /// Reset observed peaks to current values, including work still pending.
    pub fn reset_peaks(&self) {
        if let Some(state) = &self.0 {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            s.stats.peak_live_bytes = s.stats.live_bytes;
            s.stats.peak_pending_bytes = s.stats.pending_bytes;
            s.stats.peak_retired_pending_bytes = s.stats.retired_pending_bytes;
            s.stats.peak_pending_scopes = s.stats.pending_scopes;
        }
    }
    pub(crate) fn allocate(&self, bytes: u64, kind: GpuMemoryKind) -> Allocation {
        let Some(state) = &self.0 else {
            return Allocation::default();
        };
        let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
        s.next += 1;
        let id = s.next;
        let r = Record {
            bytes,
            kind,
            owner: true,
            pending: 0,
            batch: 0,
        };
        s.account(r, true);
        s.records.insert(id, r);
        s.peaks();
        Allocation(Some(Arc::new(Owner {
            tracker: self.clone(),
            id,
        })))
    }
    /// Register an encoding scope. Two render calls in one encoder are two scopes,
    /// not two submissions. No submit, poll, timer or wait is introduced here.
    pub fn track_scope(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(state) = &self.0 else {
            return;
        };
        {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            s.stats.pending_scopes += 1;
            s.peaks();
        }
        let lease = Scope(self.clone());
        encoder.on_submitted_work_done(move || drop(lease));
    }
    /// Open a batched encoding scope: counts as one `track_scope`, and every
    /// resource tracked against `encoder` until [`Self::end_batch`] holds a
    /// single pending reference released by ONE completion callback. Snapshot
    /// semantics are unchanged: a resource is pending while any encoded scope
    /// that used it has not completed or been discarded. Returns false (and
    /// behaves as `track_scope`) when tracking is off or a batch is open.
    pub(crate) fn begin_batch(&self, encoder: &mut wgpu::CommandEncoder) -> bool {
        let Some(state) = &self.0 else {
            return false;
        };
        let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
        if s.batch.is_some() {
            drop(s);
            self.track_scope(encoder);
            return false;
        }
        s.epoch += 1;
        let epoch = s.epoch;
        s.batch = Some(OpenBatch {
            encoder: encoder_key(encoder),
            epoch,
            ids: Vec::new(),
        });
        s.stats.pending_scopes += 1;
        s.peaks();
        true
    }
    /// Close the batch opened by [`Self::begin_batch`] on the same encoder.
    pub(crate) fn end_batch(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(state) = &self.0 else {
            return;
        };
        let batch = {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            match &s.batch {
                Some(b) if b.encoder == encoder_key(encoder) => s.batch.take(),
                _ => None,
            }
        };
        if let Some(batch) = batch {
            let lease = BatchLease {
                tracker: self.clone(),
                ids: batch.ids,
            };
            encoder.on_submitted_work_done(move || drop(lease));
        }
    }
    fn change(&self, id: u64, f: impl FnOnce(&mut Record)) {
        if let Some(s) = &self.0 {
            s.lock().unwrap_or_else(|p| p.into_inner()).change(id, f);
        }
    }
    pub(crate) fn buffer(&self, buffer: wgpu::Buffer) -> TrackedBuffer {
        let usage = buffer.usage();
        let kind =
            if usage.intersects(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::QUERY_RESOLVE) {
                GpuMemoryKind::ProfilingBuffer
            } else if usage.contains(wgpu::BufferUsages::UNIFORM) {
                GpuMemoryKind::UniformBuffer
            } else if usage.contains(wgpu::BufferUsages::VERTEX) {
                GpuMemoryKind::VertexBuffer
            } else {
                GpuMemoryKind::UploadBuffer
            };
        let allocation = self.allocate(buffer.size(), kind);
        TrackedBuffer { buffer, allocation }
    }
    pub(crate) fn create_buffer(
        &self,
        device: &wgpu::Device,
        descriptor: &wgpu::BufferDescriptor<'_>,
    ) -> TrackedBuffer {
        self.buffer(device.create_buffer(descriptor))
    }
    pub(crate) fn create_buffer_init(
        &self,
        device: &wgpu::Device,
        descriptor: &wgpu::util::BufferInitDescriptor<'_>,
    ) -> TrackedBuffer {
        self.buffer(device.create_buffer_init(descriptor))
    }
}
#[derive(Debug)]
struct Owner {
    tracker: GpuMemoryTracker,
    id: u64,
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.tracker.change(self.id, |r| r.owner = false);
    }
}
#[derive(Debug, Default, Clone)]
pub(crate) struct Allocation(Option<Arc<Owner>>);
impl Allocation {
    pub(crate) fn track(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(owner) = &self.0 else {
            return;
        };
        if let Some(state) = &owner.tracker.0 {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((key, epoch)) = s.batch.as_ref().map(|b| (b.encoder, b.epoch)) {
                if key == encoder_key(encoder) {
                    let fresh = s.records.get(&owner.id).is_some_and(|r| r.batch != epoch);
                    if fresh {
                        s.change(owner.id, |r| {
                            r.pending += 1;
                            r.batch = epoch;
                        });
                        if let Some(batch) = &mut s.batch {
                            batch.ids.push(owner.id);
                        }
                    }
                    return;
                }
            }
            s.change(owner.id, |r| r.pending += 1);
        }
        let lease = Lease {
            tracker: owner.tracker.clone(),
            id: owner.id,
        };
        encoder.on_submitted_work_done(move || drop(lease));
    }
}
#[derive(Debug)]
struct Lease {
    tracker: GpuMemoryTracker,
    id: u64,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.tracker.change(self.id, |r| r.pending -= 1);
    }
}
fn encoder_key(encoder: &wgpu::CommandEncoder) -> usize {
    std::ptr::from_ref(encoder) as usize
}
#[derive(Debug)]
struct BatchLease {
    tracker: GpuMemoryTracker,
    ids: Vec<u64>,
}
impl Drop for BatchLease {
    fn drop(&mut self) {
        if let Some(state) = &self.tracker.0 {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            for id in &self.ids {
                s.change(*id, |r| r.pending -= 1);
            }
            s.stats.pending_scopes -= 1;
        }
    }
}
#[derive(Debug)]
struct Scope(GpuMemoryTracker);
impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(s) = &self.0 .0 {
            s.lock()
                .unwrap_or_else(|p| p.into_inner())
                .stats
                .pending_scopes -= 1;
        }
    }
}
#[derive(Debug, Clone)]
pub(crate) struct TrackedBuffer {
    buffer: wgpu::Buffer,
    allocation: Allocation,
}
impl TrackedBuffer {
    pub(crate) fn track(&self, encoder: &mut wgpu::CommandEncoder) {
        self.allocation.track(encoder);
    }
}
impl Deref for TrackedBuffer {
    type Target = wgpu::Buffer;
    fn deref(&self) -> &Self::Target {
        &self.buffer
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owners_and_pending_references_are_unique_and_reset_preserves_live_baseline() {
        let tracker = GpuMemoryTracker::new();
        let a = tracker.allocate(64, GpuMemoryKind::MaterialTexture);
        let clone = a.clone();
        let owner = a.0.as_ref().map(|o| o.id).unwrap_or(0);
        tracker.change(owner, |r| r.pending += 2);
        assert_eq!(tracker.snapshot().live_bytes, 64);
        assert_eq!(tracker.snapshot().pending_bytes, 64);
        drop(a);
        assert_eq!(tracker.snapshot().retained_bytes, 64);
        drop(clone);
        assert_eq!(tracker.snapshot().retired_pending_bytes, 64);
        tracker.reset_peaks();
        assert_eq!(tracker.snapshot().peak_live_bytes, 64);
        tracker.change(owner, |r| r.pending -= 1);
        assert_eq!(tracker.snapshot().pending_bytes, 64);
        tracker.change(owner, |r| r.pending -= 1);
        assert_eq!(tracker.snapshot().live_bytes, 0);
        assert_eq!(tracker.snapshot().live_resources, 0);
    }
}

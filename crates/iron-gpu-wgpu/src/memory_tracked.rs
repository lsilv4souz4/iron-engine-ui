//! The wgpu side of the tracker: what keeps a resource pending until the GPU
//! is done with the commands that use it.

use super::*;
use std::ops::Deref;
use wgpu::util::DeviceExt;

impl GpuMemoryTracker {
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

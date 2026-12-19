#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Persistent per-encoding upload slots for the ordered executor (REN-02).
//!
//! Each encoding writes its uniforms and vertices with ONE
//! `Queue::write_buffer_with` into a slot owned by that encoding until its
//! command buffer completes or is discarded. The write lands at the next
//! `Queue::submit`, before that submission's commands; because a busy slot is
//! never rewritten, encodings recorded before an earlier one is submitted
//! still read their own bytes (the same guarantee the former per-draw
//! immutable buffers gave). Capacity grows by doubling; when every slot is
//! busy the oldest handle is replaced, and wgpu keeps the replaced buffer
//! alive for the work that still references it.
use super::memory::TrackedBuffer;
use super::GpuMemoryTracker;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Slots kept for reuse; two frames in flight plus one being encoded fit.
const MAX_SLOTS: usize = 4;

#[derive(Debug)]
pub(crate) struct UploadSlot {
    busy: Arc<AtomicBool>,
    pub(crate) buffer: TrackedBuffer,
    capacity: u64,
    /// Bind groups referencing `buffer`; dropped whenever it is recreated.
    pub(crate) primitive_bindings: Option<wgpu::BindGroup>,
    /// Text bindings also reference the glyph pages; keyed by their generation.
    pub(crate) text_bindings: Option<(u64, wgpu::BindGroup)>,
}

struct SlotLease(Arc<AtomicBool>);
impl Drop for SlotLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Debug, Default)]
pub(crate) struct UploadRing {
    slots: Vec<UploadSlot>,
    next_replacement: usize,
    /// Buffers created (initial or grown) since construction.
    pub(crate) allocations: u64,
    /// Bytes the last encoding asked for.
    last_bytes: u64,
}

impl UploadRing {
    fn create(
        device: &wgpu::Device,
        memory: &GpuMemoryTracker,
        bytes: u64,
    ) -> (TrackedBuffer, u64) {
        // Callers reject frames above max_buffer_size before acquiring.
        let capacity = bytes
            .max(64 * 1024)
            .next_power_of_two()
            .min(device.limits().max_buffer_size)
            .max(bytes);
        let buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Ordered frame uploads"),
                size: capacity,
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        (buffer, capacity)
    }
    /// Drops the free slots a past peak left at least four times larger than
    /// the last encoding needed; the next frame creates one of the right
    /// size. For when the app is at rest. Returns the bytes given back.
    pub(crate) fn release_idle(&mut self) -> u64 {
        let keep = self
            .last_bytes
            .max(64 * 1024)
            .next_power_of_two()
            .saturating_mul(4);
        let mut released = 0;
        self.slots.retain(|slot| {
            let idle = slot.capacity >= keep && !slot.busy.load(Ordering::Acquire);
            if idle {
                released += slot.capacity;
            }
            !idle
        });
        released
    }
    /// A slot holding at least `bytes`, reserved for `encoder` until its work
    /// completes or the encoder is dropped.
    pub(crate) fn acquire(
        &mut self,
        device: &wgpu::Device,
        memory: &GpuMemoryTracker,
        encoder: &mut wgpu::CommandEncoder,
        bytes: u64,
    ) -> &mut UploadSlot {
        self.last_bytes = bytes;
        let free = self.slots.iter().position(|s| {
            s.busy
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        });
        let index = match free {
            Some(index) => index,
            None => {
                let (buffer, capacity) = Self::create(device, memory, bytes);
                self.allocations += 1;
                let slot = UploadSlot {
                    busy: Arc::new(AtomicBool::new(true)),
                    buffer,
                    capacity,
                    primitive_bindings: None,
                    text_bindings: None,
                };
                if self.slots.len() < MAX_SLOTS {
                    self.slots.push(slot);
                    self.slots.len() - 1
                } else {
                    let index = self.next_replacement % MAX_SLOTS;
                    self.next_replacement += 1;
                    self.slots[index] = slot;
                    index
                }
            }
        };
        let slot = &mut self.slots[index];
        if slot.capacity < bytes {
            let (buffer, capacity) = Self::create(device, memory, bytes);
            self.allocations += 1;
            slot.buffer = buffer;
            slot.capacity = capacity;
            slot.primitive_bindings = None;
            slot.text_bindings = None;
        }
        let lease = SlotLease(slot.busy.clone());
        encoder.on_submitted_work_done(move || drop(lease));
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lease_release_frees_the_slot_flag() {
        let busy = Arc::new(AtomicBool::new(true));
        drop(SlotLease(busy.clone()));
        assert!(!busy.load(Ordering::Acquire));
    }
}

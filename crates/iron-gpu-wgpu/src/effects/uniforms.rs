//! Pass uniforms and upload to the buffer.
use super::*;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct FxUniforms {
    pub(super) scene: PrimitiveUniforms,
    pub(super) rect: [f32; 4],
    pub(super) size: [f32; 4],
    pub(super) p: [[f32; 4]; 4],
    pub(super) m: [[f32; 4]; 5],
    pub(super) w: [[f32; 4]; 16],
}

impl FxUniforms {
    pub(super) fn new(size: [u32; 2]) -> Self {
        let mut u: Self = bytemuck::Zeroable::zeroed();
        u.size = [size[0] as f32, size[1] as f32, 0.0, 0.0];
        u.rect = [0.0, 0.0, size[0] as f32, size[1] as f32];
        u
    }
}

impl Effects {
    /// Writes the uniform into the next slot (grows the buffer if needed; the
    /// old groups hold the previous buffer until the end of the frame).
    pub(super) fn upload(
        &mut self,
        g: &Gfx<'_>,
        value: &FxUniforms,
    ) -> Option<(wgpu::Buffer, u64)> {
        let need = self.slot + 1;
        if self.uniforms.as_ref().is_none_or(|u| u.1 < need) {
            let capacity = need.next_power_of_two().max(32);
            if capacity * self.stride > g.device.limits().max_buffer_size {
                return None;
            }
            let buffer = self.memory.create_buffer(
                g.device,
                &wgpu::BufferDescriptor {
                    label: Some("Canvas Effects Uniforms"),
                    size: capacity * self.stride,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            );
            self.uniforms = Some((buffer, capacity));
            self.slot = 0;
        }
        let (buffer, _) = self.uniforms.as_ref()?;
        let offset = self.slot * self.stride;
        g.queue
            .write_buffer(buffer, offset, bytemuck::bytes_of(value));
        self.slot += 1;
        Some(((**buffer).clone(), offset))
    }
}

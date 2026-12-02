//! Texture pool by (size, format): no allocation after warm-up.
use super::*;

/// Frames without use before a free pool texture is dropped.
pub(super) const POOL_KEEP_FRAMES: u64 = 120;

/// Pool texture.
#[derive(Debug)]
pub(super) struct PoolTex {
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) size: [u32; 2],
    pub(super) format: wgpu::TextureFormat,
    pub(super) last_used: u64,
    pub(super) _allocation: Allocation,
}

#[derive(Debug, Default)]
pub(super) struct Pool {
    pub(super) free: Vec<PoolTex>,
    pub(super) allocations: u64,
}

impl Pool {
    pub(super) fn acquire(
        &mut self,
        device: &wgpu::Device,
        memory: &GpuMemoryTracker,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> PoolTex {
        if let Some(i) = self
            .free
            .iter()
            .position(|t| t.size == size && t.format == format)
        {
            return self.free.swap_remove(i);
        }
        self.allocations += 1;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Canvas effect layer"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texel = if format == WIDE { 8 } else { 4 };
        PoolTex {
            view: texture.create_view(&Default::default()),
            texture,
            size,
            format,
            last_used: 0,
            _allocation: memory.allocate(
                u64::from(size[0]) * u64::from(size[1]) * texel,
                GpuMemoryKind::MaterialTexture,
            ),
        }
    }

    pub(super) fn release(&mut self, mut t: PoolTex, frame: u64) {
        t.last_used = frame;
        self.free.push(t);
    }

    pub(super) fn trim(&mut self, frame: u64) {
        self.free
            .retain(|t| t.last_used + POOL_KEEP_FRAMES >= frame);
    }
}

impl Effects {
    pub(super) fn acquire(
        &mut self,
        g: &Gfx<'_>,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> PoolTex {
        self.pool.acquire(g.device, &self.memory, size, format)
    }

    pub(super) fn release(&mut self, t: PoolTex) {
        let frame = self.frame;
        self.pool.release(t, frame);
    }
}

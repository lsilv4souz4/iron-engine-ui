//! Passes (one pipeline each) and the encoding of a pass.
use super::*;

/// Passes (one pipeline each).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    Composite,
    BlurWide,
    BlurFinal,
    Down,
    Up,
    Color,
    Mask,
    ShadowWide,
    ShadowLayer,
    Image,
    Pattern,
    Present,
}

pub(super) const PASSES: [Pass; 12] = [
    Pass::Composite,
    Pass::BlurWide,
    Pass::BlurFinal,
    Pass::Down,
    Pass::Up,
    Pass::Color,
    Pass::Mask,
    Pass::ShadowWide,
    Pass::ShadowLayer,
    Pass::Image,
    Pass::Pattern,
    Pass::Present,
];

impl Pass {
    pub(super) fn spec(self) -> (&'static str, &'static str, bool, bool) {
        // (vertex, fragment, alvo largo?, mistura pré-multiplicada?)
        match self {
            Pass::Composite => ("vs_quad", "fs_composite", false, false),
            Pass::BlurWide => ("vs_quad", "fs_blur", true, false),
            Pass::BlurFinal => ("vs_quad", "fs_blur", false, false),
            Pass::Down => ("vs_quad", "fs_down", true, false),
            Pass::Up => ("vs_quad", "fs_up", false, false),
            Pass::Color => ("vs_quad", "fs_color", false, false),
            Pass::Mask => ("vs_quad", "fs_mask", false, false),
            Pass::ShadowWide => ("vs_quad", "fs_shadow", true, false),
            Pass::ShadowLayer => ("vs_quad", "fs_shadow", false, false),
            Pass::Image => ("vs_quad", "fs_image", false, true),
            Pass::Pattern => ("vs_quad", "fs_pattern", false, true),
            Pass::Present => ("vs_present", "fs_present", false, true),
        }
    }
}

impl Effects {
    pub(super) fn pipeline(&self, pass: Pass) -> Option<&wgpu::RenderPipeline> {
        self.pipelines
            .iter()
            .find(|(p, _)| *p == pass)
            .map(|(_, pl)| pl)
    }

    /// Encodes one `pass` into `target` (cleared first if `clear`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        &mut self,
        g: &mut Gfx<'_>,
        pass: Pass,
        target: &wgpu::TextureView,
        clear: bool,
        value: &FxUniforms,
        tex: [Option<&wgpu::TextureView>; 3],
        scissor: Option<[u32; 4]>,
    ) {
        let Some((buffer, offset)) = self.upload(g, value) else {
            return;
        };
        let Some(pipeline) = self.pipeline(pass) else {
            return;
        };
        let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Canvas Effects"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<FxUniforms>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(tex[0].unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(tex[1].unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(tex[2].unwrap_or(&self.dummy)),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.linear),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.nearest),
                },
            ],
        });
        if let Some((tracked, _)) = &self.uniforms {
            tracked.track(g.encoder);
        }
        let mut rp = g.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Canvas effect"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([x, y, w, h]) = scissor {
            if w == 0 || h == 0 {
                return;
            }
            rp.set_scissor_rect(x, y, w, h);
        }
        rp.set_pipeline(pipeline);
        rp.set_bind_group(0, &bind, &[offset as u32]);
        rp.draw(0..6, 0..1);
        self.stats.last_passes += 1;
    }

    pub(super) fn clear(g: &mut Gfx<'_>, view: &wgpu::TextureView) {
        let _ = g.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Canvas effect clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
}

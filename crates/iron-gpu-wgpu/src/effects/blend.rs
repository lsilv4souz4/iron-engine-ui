//! Layer compositing (the blend modes of blend.rs).
use super::*;

impl Effects {
    /// Composites `src` over `dst` (returns the new `dst`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn composite(
        &mut self,
        g: &mut Gfx<'_>,
        src: &PoolTex,
        dst: PoolTex,
        mode: BlendMode,
        opacity: f32,
        mask: Option<&PoolTex>,
        clip_px: [f32; 4],
    ) -> PoolTex {
        let out = self.acquire(g, dst.size, LAYER);
        let mut u = FxUniforms::new(dst.size);
        u.p[0] = [
            mode.code() as f32,
            opacity,
            if mask.is_some() { 1.0 } else { 0.0 },
            0.0,
        ];
        u.p[1] = clip_px;
        self.run(
            g,
            Pass::Composite,
            &out.view,
            false,
            &u,
            [Some(&src.view), Some(&dst.view), mask.map(|m| &m.view)],
            None,
        );
        self.release(dst);
        out
    }
}

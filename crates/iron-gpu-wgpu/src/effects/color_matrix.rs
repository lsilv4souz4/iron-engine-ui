//! Color matrix (the CanvasFilter color filter).
use super::*;

impl Effects {
    pub(super) fn color(&mut self, g: &mut Gfx<'_>, src: PoolTex, m: &ColorMatrix) -> PoolTex {
        let t = self.acquire(g, src.size, LAYER);
        let mut u = FxUniforms::new(src.size);
        for (i, v) in m.0.iter().enumerate() {
            if let Some(cell) = u.m.get_mut(i / 4).and_then(|row| row.get_mut(i % 4)) {
                *cell = *v;
            }
        }
        self.run(
            g,
            Pass::Color,
            &t.view,
            false,
            &u,
            [Some(&src.view), None, None],
            None,
        );
        self.release(src);
        t
    }
}

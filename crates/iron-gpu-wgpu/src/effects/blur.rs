//! Separable Gaussian blur (exact kernel or three boxes) in Rgba16Float.
use super::*;

/// Format of the blur temporaries (no rounding between passes).
pub(super) const WIDE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Largest σ (px) blurred at full resolution; above it, downscales by 2×, 4× or 8×.
pub(super) const MAX_FULL_SIGMA: f32 = 12.0;

/// Atlas view and `[x, y, w, h]` rectangles of each level.
/// Blur step: direction and box `(left, right)` (`None` = kernel).
pub(super) type BlurStep = ([f32; 2], Option<(u32, u32)>);

/// 1D passes of the CPU blur (`filter.rs: blur_passes`): `None` = exact kernel,
/// otherwise `(left, right)` of the three W3C boxes.
pub(super) fn blur_plan(sigma: f32) -> (Option<Vec<f32>>, Vec<(u32, u32)>) {
    if sigma < 2.0 {
        let r = (3.0 * sigma).ceil() as usize;
        let mut k: Vec<f32> = (0..=2 * r)
            .map(|i| {
                let d = i as f32 - r as f32;
                (-(d * d) / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let total: f32 = k.iter().sum();
        for v in &mut k {
            *v /= total;
        }
        (Some(k), Vec::new())
    } else {
        let d = ((sigma * 3.0 * std::f32::consts::TAU.sqrt() / 4.0 + 0.5).floor() as u32).max(1);
        if d % 2 == 1 {
            let h = (d - 1) / 2;
            (None, vec![(h, h); 3])
        } else {
            let h = d / 2;
            (None, vec![(h, h - 1), (h - 1, h), (h, h)])
        }
    }
}

impl Effects {
    /// Blur of `src` with σ in px (like `gaussian_blur`); `tint` tints the
    /// alpha (shadow). Consumes `src`.
    pub(super) fn blur(
        &mut self,
        g: &mut Gfx<'_>,
        src: PoolTex,
        sigma: f32,
        tint: Option<[f32; 4]>,
    ) -> PoolTex {
        let size = src.size;
        let finish = if tint.is_some() { 2.0 } else { 1.0 };
        if !(sigma.is_finite() && sigma > 0.0) {
            return src;
        }
        let mut f = 1u32;
        while sigma / f as f32 > MAX_FULL_SIGMA && f < 8 {
            f *= 2;
        }
        let low = [size[0].div_ceil(f), size[1].div_ceil(f)];
        let mut cur = src;
        if f > 1 {
            let t = self.acquire(g, low, WIDE);
            let mut u = FxUniforms::new(low);
            u.p[1][3] = f as f32;
            self.run(
                g,
                Pass::Down,
                &t.view,
                false,
                &u,
                [Some(&cur.view), None, None],
                None,
            );
            self.release(cur);
            cur = t;
        }
        let (kernel, boxes) = blur_plan(sigma / f as f32);
        // (direction, step): kernel = one pass per axis; boxes = three.
        let mut steps: Vec<BlurStep> = Vec::new();
        for dir in [[1.0, 0.0], [0.0, 1.0]] {
            if kernel.is_some() {
                steps.push((dir, None));
            } else {
                for b in &boxes {
                    steps.push((dir, Some(*b)));
                }
            }
        }
        let n = steps.len();
        for (i, (dir, step)) in steps.into_iter().enumerate() {
            let last = i + 1 == n;
            let final_here = last && f == 1;
            let t = self.acquire(g, low, if final_here { LAYER } else { WIDE });
            let mut u = FxUniforms::new(low);
            u.p[0] = [
                dir[0],
                dir[1],
                if step.is_some() { 1.0 } else { 0.0 },
                if final_here { finish } else { 0.0 },
            ];
            if let Some(c) = tint {
                u.p[2] = c;
            }
            match step {
                Some((l, r)) => u.p[1] = [l as f32, r as f32, 0.0, 0.0],
                None => {
                    if let Some(k) = &kernel {
                        let r = (k.len() / 2).min(31);
                        u.p[1] = [0.0, 0.0, r as f32, 0.0];
                        for (j, v) in k.iter().take(64).enumerate() {
                            if let Some(cell) =
                                u.w.get_mut(j / 4).and_then(|row| row.get_mut(j % 4))
                            {
                                *cell = *v;
                            }
                        }
                    }
                }
            }
            let pass = if final_here {
                Pass::BlurFinal
            } else {
                Pass::BlurWide
            };
            self.run(
                g,
                pass,
                &t.view,
                false,
                &u,
                [Some(&cur.view), None, None],
                None,
            );
            self.release(cur);
            cur = t;
        }
        if f > 1 {
            let t = self.acquire(g, size, LAYER);
            let mut u = FxUniforms::new(size);
            u.p[0][3] = finish;
            u.p[1][3] = f as f32;
            if let Some(c) = tint {
                u.p[2] = c;
            }
            self.run(
                g,
                Pass::Up,
                &t.view,
                false,
                &u,
                [Some(&cur.view), None, None],
                None,
            );
            self.release(cur);
            cur = t;
        }
        cur
    }
}

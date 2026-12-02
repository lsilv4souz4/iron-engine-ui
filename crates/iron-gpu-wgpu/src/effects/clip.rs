//! AA clips: off-screen texture space and clip closing.
use super::*;

/// Px per dp of the off-screen texture, per axis.
#[derive(Debug, Clone, Copy)]
pub(super) struct Space {
    pub(super) sx: f32,
    pub(super) sy: f32,
    pub(super) size: [u32; 2],
}

impl Space {
    pub(super) fn rect_px(&self, r: LayoutRect) -> [f32; 4] {
        [
            (r.x * self.sx).max(0.0),
            (r.y * self.sy).max(0.0),
            ((r.x + r.width) * self.sx).min(self.size[0] as f32),
            ((r.y + r.height) * self.sy).min(self.size[1] as f32),
        ]
    }

    pub(super) fn full(&self) -> [f32; 4] {
        [0.0, 0.0, self.size[0] as f32, self.size[1] as f32]
    }

    /// Px → dp of the scene.
    pub(super) fn to_dp(self) -> Affine2 {
        Affine2::scale(1.0 / self.sx, 1.0 / self.sy)
    }
}

/// Quad rectangle `[x0, y0, x1, y1]` (integer px) inside the target.
pub(super) fn quad(r: [f32; 4], size: [u32; 2]) -> Option<[f32; 4]> {
    let x0 = r[0].floor().max(0.0);
    let y0 = r[1].floor().max(0.0);
    let x1 = r[2].ceil().min(size[0] as f32);
    let y1 = r[3].ceil().min(size[1] as f32);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

pub(super) fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Closes the top of the stack by compositing it onto the layer below.
pub(super) fn close(fx: &mut Effects, g: &mut Gfx<'_>, stack: &mut Vec<Frame>, space: Space) {
    if stack.len() <= 1 {
        return;
    }
    let Some(frame) = stack.pop() else {
        return;
    };
    let Some(parent) = stack.pop() else {
        fx.release(frame.tex);
        return;
    };
    let mut below = parent.tex;
    match frame.kind {
        FrameKind::Layer(effects, clip) => {
            let avg = (space.sx + space.sy) * 0.5;
            let mut src = frame.tex;
            for f in &effects.filters {
                src = match f {
                    CanvasFilter::Blur(sigma) => fx.blur(g, src, sigma * avg, None),
                    CanvasFilter::Color(m) => fx.color(g, src, m),
                };
            }
            if let Some((bitmap, rect)) = &effects.mask {
                src = apply_mask(fx, g, src, bitmap, *rect, space);
            }
            let clip_px = clip.map_or(space.full(), |r| space.rect_px(r));
            if let Some(shadow) = effects.shadow {
                if let Some(sh) = shadow_of(fx, g, &src, shadow, space) {
                    below =
                        fx.composite(g, &sh, below, effects.blend, effects.opacity, None, clip_px);
                    fx.release(sh);
                }
            }
            below = fx.composite(
                g,
                &src,
                below,
                effects.blend,
                effects.opacity,
                None,
                clip_px,
            );
            fx.release(src);
        }
        FrameKind::Clip(mask) => {
            below = fx.composite(
                g,
                &frame.tex,
                below,
                BlendMode::Src,
                1.0,
                Some(&mask),
                space.full(),
            );
            fx.release(frame.tex);
            fx.release(mask);
        }
        FrameKind::Root => {
            fx.release(frame.tex);
        }
    }
    stack.push(Frame {
        tex: below,
        kind: parent.kind,
    });
}

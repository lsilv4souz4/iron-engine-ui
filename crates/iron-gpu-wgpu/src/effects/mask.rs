//! Alpha mask for layers and clips.
use super::*;

pub(super) fn apply_mask(
    fx: &mut Effects,
    g: &mut Gfx<'_>,
    src: PoolTex,
    bitmap: &Arc<Bitmap>,
    rect: LayoutRect,
    space: Space,
) -> PoolTex {
    let Some((view, levels)) = fx.bitmap(g, bitmap) else {
        return src;
    };
    let t = fx.acquire(g, src.size, LAYER);
    let mut u = FxUniforms::new(src.size);
    u.p[0] = [
        rect.x * space.sx,
        rect.y * space.sy,
        rect.width * space.sx,
        rect.height * space.sy,
    ];
    if let Some(l0) = levels.first() {
        u.w[0] = *l0;
    }
    fx.run(
        g,
        Pass::Mask,
        &t.view,
        false,
        &u,
        [Some(&src.view), Some(&view), None],
        None,
    );
    fx.release(src);
    t
}

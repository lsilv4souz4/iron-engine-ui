//! Layer shadow: offset, blurred and tinted alpha.
use super::*;

/// Shadow of `layer`: alpha offset (integer px), blurred and tinted.
pub(super) fn shadow_of(
    fx: &mut Effects,
    g: &mut Gfx<'_>,
    layer: &PoolTex,
    shadow: Shadow,
    space: Space,
) -> Option<PoolTex> {
    if shadow.color.a == 0 || !shadow.blur.is_finite() {
        return None;
    }
    let off = [
        (shadow.offset.0 * space.sx).round(),
        (shadow.offset.1 * space.sy).round(),
    ];
    let tint = premul_unit(shadow.color);
    let sigma = shadow.blur * (space.sx + space.sy) * 0.5;
    let blurred = sigma > 0.0;
    let t = fx.acquire(g, layer.size, if blurred { WIDE } else { LAYER });
    let mut u = FxUniforms::new(layer.size);
    u.p[0] = [off[0], off[1], if blurred { 0.0 } else { 1.0 }, 0.0];
    u.p[2] = tint;
    let pass = if blurred {
        Pass::ShadowWide
    } else {
        Pass::ShadowLayer
    };
    fx.run(
        g,
        pass,
        &t.view,
        false,
        &u,
        [Some(&layer.view), None, None],
        None,
    );
    Some(if blurred {
        fx.blur(g, t, sigma, Some(tint))
    } else {
        t
    })
}

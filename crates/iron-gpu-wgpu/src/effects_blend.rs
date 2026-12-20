//! WGSL port of `iron_engine_core::scene::blend` (25 modes), used by the GPU effect compositor.
//! Values are premultiplied RGBA in 0..1 in the same (sRGB-encoded) space as the CPU bytes / 255.

/// WGSL source: `fn blend_px(s: vec4<f32>, d: vec4<f32>, mode: u32, opacity: f32) -> vec4<f32>`.
pub(crate) const BLEND_WGSL: &str = r#"
// Mode codes (index in BlendMode::ALL, same as BlendMode::code()):
//   0  Clear            (clear)
//   1  Src              (copy)
//   2  Dst              (destination)
//   3  SrcOver          (source-over)
//   4  DstOver          (destination-over)
//   5  SrcIn            (source-in)
//   6  DstIn            (destination-in)
//   7  SrcOut           (source-out)
//   8  DstOut           (destination-out)
//   9  SrcAtop          (source-atop)
//   10 DstAtop          (destination-atop)
//   11 Xor              (xor)
//   12 Plus             (lighter)
//   13 Multiply         (multiply)
//   14 Screen           (screen)
//   15 Overlay          (overlay)
//   16 Darken           (darken)
//   17 Lighten          (lighten)
//   18 ColorDodge       (color-dodge)
//   19 ColorBurn        (color-burn)
//   20 HardLight        (hard-light)
//   21 SoftLight        (soft-light)
//   22 Difference       (difference)
//   23 Exclusion        (exclusion)
//   24 Vibrant          (vibrant)

// NaN -> 0, otherwise clamp to 0..1 (Rust `unit`).
fn bm_unit(v: f32) -> f32 {
    return select(clamp(v, 0.0, 1.0), 0.0, v != v);
}

// Rust `finish`: alpha in 0..1, color in 0..alpha.
fn bm_finish(co: vec3<f32>, ao: f32) -> vec4<f32> {
    let a = bm_unit(ao);
    return vec4<f32>(min(max(co, vec3<f32>(0.0)), vec3<f32>(a)), a);
}

// W3C hard-light: b = backdrop, s = source.
fn bm_hard_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b * (2.0 * s);
    }
    let t = 2.0 * s - 1.0;
    return b + t - b * t;
}

// W3C soft-light with the D(Cb) function.
fn bm_soft_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    var d: f32;
    if (b <= 0.25) {
        d = ((16.0 * b - 12.0) * b + 4.0) * b;
    } else {
        d = sqrt(b);
    }
    return b + (2.0 * s - 1.0) * (d - b);
}

// W3C B(Cb, Cs) for the separable modes (unpremultiplied colors).
fn bm_separable(mode: u32, cb: f32, cs: f32) -> f32 {
    switch mode {
        case 13u: { return cb * cs; }
        case 14u: { return cb + cs - cb * cs; }
        case 15u: { return bm_hard_light(cs, cb); }
        case 16u: { return min(cb, cs); }
        case 17u: { return max(cb, cs); }
        case 18u: {
            if (cb <= 0.0) { return 0.0; }
            if (cs >= 1.0) { return 1.0; }
            return min(cb / (1.0 - cs), 1.0);
        }
        case 19u: {
            if (cb >= 1.0) { return 1.0; }
            if (cs <= 0.0) { return 0.0; }
            return 1.0 - min((1.0 - cb) / cs, 1.0);
        }
        case 20u: { return bm_hard_light(cb, cs); }
        case 21u: { return bm_soft_light(cb, cs); }
        case 22u: { return abs(cb - cs); }
        case 23u: { return cb + cs - 2.0 * cb * cs; }
        default: { return cb; }
    }
}

// One channel of the separable path (premultiplied in, premultiplied out).
fn bm_sep_channel(cs: f32, cb: f32, sa: f32, da: f32, mode: u32) -> f32 {
    var cs_u = 0.0;
    if (sa > 0.0) {
        cs_u = bm_unit(cs / sa);
    }
    var cb_u = 0.0;
    if (da > 0.0) {
        cb_u = bm_unit(cb / da);
    }
    return cs * (1.0 - da) + cb * (1.0 - sa) + sa * da * bm_separable(mode, cb_u, cs_u);
}

fn bm_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}
fn bm_weigh(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}
fn bm_over(c: vec4<f32>, a: f32) -> vec3<f32> {
    if (a <= 0.0) { return vec3<f32>(0.0); }
    return clamp(c.rgb / a, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Rust `vibrant`: ink that takes color from the backdrop and keeps its contrast.
fn bm_vibrant(cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    let below = bm_weigh(bm_linear(cb));
    let light = (below + 0.05) * 4.65 - 0.05;
    let dark = (below + 0.05) / 4.65 - 0.05;
    var up = dark < 0.0;
    if (bm_weigh(bm_linear(cs)) >= below) { up = light <= 1.0; }
    let gray = bm_weigh(cb);
    var ink = bm_linear(clamp(cs + 0.5 * (cb - gray), vec3<f32>(0.0), vec3<f32>(1.0)));
    let has = bm_weigh(ink);
    if (up && has < light) {
        ink = ink + (vec3<f32>(1.0) - ink) * min((light - has) / (1.0 - has), 1.0);
    } else if (!up && has > dark) {
        ink = ink * max(dark / has, 0.0);
    }
    return select(1.055 * pow(ink, vec3<f32>(1.0 / 2.4)) - 0.055, ink * 12.92, ink <= vec3<f32>(0.0031308));
}

// Rust `blend(src, dst, mode)`. kind: 0 = Porter-Duff, 1 = Plus, 2 = separable.
fn bm_blend(src: vec4<f32>, dst: vec4<f32>, mode: u32) -> vec4<f32> {
    let s = src.rgb;
    let d = dst.rgb;
    let sa = bm_unit(src.a);
    let da = bm_unit(dst.a);

    var pd = vec2<f32>(0.0, 0.0);
    var kind = 2u;
    switch mode {
        case 0u: { kind = 0u; pd = vec2<f32>(0.0, 0.0); }
        case 1u: { kind = 0u; pd = vec2<f32>(1.0, 0.0); }
        case 2u: { kind = 0u; pd = vec2<f32>(0.0, 1.0); }
        case 3u: { kind = 0u; pd = vec2<f32>(1.0, 1.0 - sa); }
        case 4u: { kind = 0u; pd = vec2<f32>(1.0 - da, 1.0); }
        case 5u: { kind = 0u; pd = vec2<f32>(da, 0.0); }
        case 6u: { kind = 0u; pd = vec2<f32>(0.0, sa); }
        case 7u: { kind = 0u; pd = vec2<f32>(1.0 - da, 0.0); }
        case 8u: { kind = 0u; pd = vec2<f32>(0.0, 1.0 - sa); }
        case 9u: { kind = 0u; pd = vec2<f32>(da, 1.0 - sa); }
        case 10u: { kind = 0u; pd = vec2<f32>(1.0 - da, sa); }
        case 11u: { kind = 0u; pd = vec2<f32>(1.0 - da, 1.0 - sa); }
        case 12u: { kind = 1u; }
        case 13u: { kind = 2u; }
        case 14u: { kind = 2u; }
        case 15u: { kind = 2u; }
        case 16u: { kind = 2u; }
        case 17u: { kind = 2u; }
        case 18u: { kind = 2u; }
        case 19u: { kind = 2u; }
        case 20u: { kind = 2u; }
        case 21u: { kind = 2u; }
        case 22u: { kind = 2u; }
        case 23u: { kind = 2u; }
        case 24u: { kind = 3u; }
        default: { kind = 2u; }
    }

    if (kind == 0u) {
        let ao = pd.x * sa + pd.y * da;
        return bm_finish(pd.x * s + pd.y * d, ao);
    }
    if (kind == 1u) {
        let co = min(s + d, vec3<f32>(1.0));
        return bm_finish(co, min(sa + da, 1.0));
    }

    let ao = sa + da - sa * da;
    if (kind == 3u) {
        let ink = bm_vibrant(bm_over(dst, da), bm_over(src, sa));
        return bm_finish(s * (1.0 - da) + d * (1.0 - sa) + sa * da * ink, ao);
    }
    let co = vec3<f32>(
        bm_sep_channel(s.x, d.x, sa, da, mode),
        bm_sep_channel(s.y, d.y, sa, da, mode),
        bm_sep_channel(s.z, d.z, sa, da, mode),
    );
    return bm_finish(co, ao);
}

// Entry point: the source is scaled by opacity (clamped 0..1) before blending, as `blend_u8` does.
fn blend_px(s: vec4<f32>, d: vec4<f32>, mode: u32, opacity: f32) -> vec4<f32> {
    let k = bm_unit(opacity);
    return bm_blend(s * k, d, mode);
}
"#;

#[cfg(test)]
mod tests {
    use super::BLEND_WGSL;
    use iron_engine_core::scene::BlendMode;

    #[test]
    fn wgsl_has_entry_and_a_case_per_mode() {
        assert!(BLEND_WGSL.contains("fn blend_px("));
        for mode in BlendMode::ALL {
            let case = format!("case {}u", mode.code());
            assert!(BLEND_WGSL.contains(&case), "falta `{case}` no WGSL");
        }
    }
}

//! # WGSL Shader of the 2D SDF Uber-Renderer
//!
//! Analytically evaluates asymmetric corners (CornerRadius4),
//! elevation shadows, interactive ripple, notched borders and clipping.
//!
//! Color contract: the output is linear and **premultiplied**, and the
//! edge coverage is applied exactly once; the pipeline uses
//! `BlendState::PREMULTIPLIED_ALPHA_BLENDING`.
//!
//! Shadows: two layers `[offset_y, blur, spread, opacity]`
//! (`shadow_data` = ambient, `shadow_key` = key in the MD3 tokens), each one a
//! Gaussian (σ = blur/2) of a rounded rectangle inflated by the spread,
//! integrated as in Evan Wallace, "Fast Rounded Rectangle Shadows": analytic
//! erf in x and four samples in y. Continuous corners use the circular
//! outline in the shadow (a difference invisible after the blur). The layers are
//! composited with OVER and stay only outside the shape, like `box-shadow` in CSS.
//!
//! The instance stays 160 bytes. `notch_data.w` holds the corner
//! geometry flag (-1, 0, 1) plus 4 × a paint code `flags + 16 × mode`; every
//! unstyled primitive has code 0, so it draws byte for byte as before. Mode 0
//! is everything above. 1-3 draw one band of a linear / radial / conic
//! gradient (geometry in `ripple_data`, band range in `notch_data.xy`): only
//! the pixels whose gradient position falls in the band's range, with the two
//! stop colors interpolated premultiplied in sRGB (then decoded), so the bands
//! of one gradient tile the shape without seams. 4 and 5 are a colored box
//! shadow (`ripple_data` = offset x/y, blur, spread) outside or inside the
//! shape. The two low flag bits carry the border style (dashed, dotted,
//! double) as an arc-length pattern fitted to the perimeter. In mode 0, flag
//! bit 4 (`RIPPLE_TINTED`) tints the ripple wave with `state_color.rgb` and
//! composites it over the fill; without it the wave is white, as before.

pub const PRIMITIVE_SHADER_WGSL: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Uniforms {
    screen_size: vec2<f32>,
    scale_factor: f32,
    _pad: f32,
    matrix_x:vec4<f32>,
    matrix_y:vec4<f32>,
    clip_info:vec4<f32>,
    clips:array<SceneClip,32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct VertexInput {
    @builtin(vertex_index) v_idx: u32,
    @location(0) bounds: vec4<f32>,
    @location(1) clip_bounds: vec4<f32>,
    @location(2) corner_radii: vec4<f32>,
    @location(3) bg_color: vec4<f32>,
    @location(4) state_color: vec4<f32>,
    @location(5) border_color: vec4<f32>,
    @location(6) ripple_data: vec4<f32>,
    @location(7) shadow_data: vec4<f32>,
    @location(8) notch_data: vec4<f32>,
    @location(9) shadow_key: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) pixel_pos: vec2<f32>,
    @location(2) bounds: vec4<f32>,
    @location(3) clip_bounds: vec4<f32>,
    @location(4) corner_radii: vec4<f32>,
    @location(5) bg_color: vec4<f32>,
    @location(6) state_color: vec4<f32>,
    @location(7) border_color: vec4<f32>,
    @location(8) ripple_data: vec4<f32>,
    @location(9) shadow_data: vec4<f32>,
    @location(10) notch_data: vec4<f32>,
    @location(11) shadow_key: vec4<f32>,
};

// |offset| + 3σ + spread + 1px of coverage; zero-opacity layers add nothing.
// Mirrors GpuPrimitiveInstance::shadow_margin (damage bounds).
fn layer_margin(l: vec4<f32>) -> f32 {
    if (l.w <= 0.0) { return 0.0; }
    return abs(l.x) + max(l.y, 0.0) * 1.5 + max(l.z, 0.0) + 1.0;
}

// The paint code above the corner geometry flag in notch_data.w
// (see GpuPrimitiveInstance::with_paint_mode): floor((w + 1.5) / 4).
fn paint_code(w: f32) -> u32 {
    return u32(max(floor((w + 1.5) * 0.25), 0.0));
}

// Reach of a colored outer box shadow [dx, dy, blur, spread];
// mirrors GpuPrimitiveInstance::shadow_margin.
fn box_shadow_margin(s: vec4<f32>, alpha: f32) -> f32 {
    if (alpha <= 0.0) { return 0.0; }
    return max(abs(s.x), abs(s.y)) + max(s.z, 0.0) * 1.5 + max(s.w, 0.0) + 1.0;
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;

    // Margin to expand the quad so both shadow layers are drawn
    // plus ~2 physical pixels for the anti-aliased fringe: without it, edge
    // pixels whose centers fall just outside `bounds` (fractional top/left
    // edges) were never rasterized and lost their partial coverage.
    let aa_margin = 2.0 / max(u.scale_factor, 1e-3);
    var shadow_margin = max(layer_margin(in.shadow_data), layer_margin(in.shadow_key));
    if ((paint_code(in.notch_data.w) >> 4u) == 4u) {
        shadow_margin = max(shadow_margin, box_shadow_margin(in.ripple_data, in.bg_color.a));
    }
    shadow_margin = shadow_margin + aa_margin;
    let x0 = in.bounds.x - shadow_margin;
    let y0 = in.bounds.y - shadow_margin;
    let x1 = in.bounds.x + in.bounds.z + shadow_margin;
    let y1 = in.bounds.y + in.bounds.w + shadow_margin;

    var pos: vec2<f32>;
    switch (in.v_idx) {
        case 0u: { pos = vec2<f32>(x0, y0); }
        case 1u: { pos = vec2<f32>(x1, y0); }
        case 2u: { pos = vec2<f32>(x0, y1); }
        case 3u: { pos = vec2<f32>(x1, y0); }
        case 4u: { pos = vec2<f32>(x1, y1); }
        default: { pos = vec2<f32>(x0, y1); }
    }

    // Instance geometry and clipping stay logical; convert only for projection.
    let v=vec3<f32>(pos,1.0);
    let world=vec2<f32>(dot(u.matrix_x.xyz,v),dot(u.matrix_y.xyz,v));
    let clip_x = (world.x * u.scale_factor / u.screen_size.x) * 2.0 - 1.0;
    let clip_y = 1.0 - (world.y * u.scale_factor / u.screen_size.y) * 2.0;

    out.clip_position = vec4<f32>(clip_x, clip_y, 0.0, 1.0);
    out.pixel_pos = pos;
    out.local_pos = pos - in.bounds.xy;
    out.bounds = in.bounds;
    out.clip_bounds = in.clip_bounds;
    out.corner_radii = in.corner_radii;
    out.bg_color = in.bg_color;
    out.state_color = in.state_color;
    out.border_color = in.border_color;
    out.ripple_data = in.ripple_data;
    out.shadow_data = in.shadow_data;
    out.notch_data = in.notch_data;
    out.shadow_key = in.shadow_key;

    return out;
}

// Abramowitz-Stegun 7.1.27 (|error| < 5e-4), per component.
fn erf2(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    r = r * r;
    return s - s / (r * r);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066283 * sigma);
}

// Coverage of the horizontal slice at height y of a rounded box (radius
// `corner`) convolved with a 1D gaussian in x.
fn shadow_slice(x: f32, y: f32, sigma: f32, corner: f32, half: vec2<f32>) -> f32 {
    let delta = min(half.y - corner - abs(y), 0.0);
    let curved = half.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((vec2<f32>(x, x) + vec2<f32>(-curved, curved)) * (0.70710678 / sigma));
    return integral.y - integral.x;
}

// Gaussian-blurred rounded box at p (relative to its center), 0..1.
fn rounded_box_shadow(p: vec2<f32>, half: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let low = p.y - half.y;
    let high = p.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        value = value + shadow_slice(p.x, p.y - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y = y + step;
    }
    return clamp(value, 0.0, 1.0);
}

// One CSS-like shadow layer [offset_y, blur, spread, opacity] -> alpha.
fn shadow_layer(p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>, l: vec4<f32>, fw: f32) -> f32 {
    if (!(l.w > 0.0)) { return 0.0; }
    let q = p - vec2<f32>(0.0, l.x);
    // CSS spread inflates both the box and its corner radii.
    let spread = max(l.z, 0.0);
    let half = half_size + vec2<f32>(spread);
    var radius: f32;
    if (q.x > 0.0) {
        if (q.y > 0.0) { radius = radii.z; } else { radius = radii.y; }
    } else {
        if (q.y > 0.0) { radius = radii.w; } else { radius = radii.x; }
    }
    radius = clamp(radius + spread, 0.0, max(0.0, min(half.x, half.y)));
    let sigma = max(l.y, 0.0) * 0.5;
    if (sigma < 0.25) {
        // Hard shadow: anti-aliased inflated shape. `fw` comes from the main
        // contour because derivatives are not allowed in this branch.
        let d = sd_rounded_box(q, half, vec4<f32>(radius), false);
        return clamp(0.5 - d / max(fw, 1e-4), 0.0, 1.0) * min(l.w, 1.0);
    }
    return rounded_box_shadow(q, half, sigma, radius) * min(l.w, 1.0);
}

// A rounded box `half_size` with `radii`, moved by nothing (the
// caller offsets `q`), grown by `spread` (shrunk when negative) and blurred by
// `blur` (σ = blur / 2): 0..1.
fn blurred_box(q: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>, blur: f32, spread: f32, fw: f32) -> f32 {
    let half = max(half_size + vec2<f32>(spread), vec2<f32>(0.0));
    var radius: f32;
    if (q.x > 0.0) {
        if (q.y > 0.0) { radius = radii.z; } else { radius = radii.y; }
    } else {
        if (q.y > 0.0) { radius = radii.w; } else { radius = radii.x; }
    }
    radius = clamp(radius + spread, 0.0, max(0.0, min(half.x, half.y)));
    let sigma = max(blur, 0.0) * 0.5;
    if (sigma < 0.25) {
        let d = sd_rounded_box(q, half, vec4<f32>(radius), false);
        return clamp(0.5 - d / max(fw, 1e-4), 0.0, 1.0);
    }
    return rounded_box_shadow(q, half, sigma, radius);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}

// Box-filter coverage of the interval [a, b] at `x` (pixel width `fw`).
fn interval(x: f32, a: f32, b: f32, fw: f32) -> f32 {
    let w = max(fw, 1e-4);
    return clamp((b - x) / w + 0.5, 0.0, 1.0) - clamp((a - x) / w + 0.5, 0.0, 1.0);
}

// Arc length of the point `p` (centered) projected on the rounded rectangle
// `half` / `r`, clockwise from the end of the top-left corner; `.y` is the
// perimeter.
fn perimeter_position(p: vec2<f32>, half: vec2<f32>, r4: vec4<f32>) -> vec2<f32> {
    let m = max(0.0, min(half.x, half.y));
    let r = clamp(r4, vec4<f32>(0.0), vec4<f32>(m));
    let q = 1.5707963;
    let top = max(2.0 * half.x - r.x - r.y, 0.0);
    let right = max(2.0 * half.y - r.y - r.z, 0.0);
    let bottom = max(2.0 * half.x - r.z - r.w, 0.0);
    let left = max(2.0 * half.y - r.w - r.x, 0.0);
    let s1 = top;
    let s2 = s1 + q * r.y;
    let s3 = s2 + right;
    let s4 = s3 + q * r.z;
    let s5 = s4 + bottom;
    let s6 = s5 + q * r.w;
    let s7 = s6 + left;
    let total = s7 + q * r.x;
    var s = 0.0;
    if (p.x > half.x - r.y && p.y < -half.y + r.y) {
        let v = p - vec2<f32>(half.x - r.y, -half.y + r.y);
        s = s1 + clamp(atan2(v.x, -v.y), 0.0, q) * r.y;
    } else if (p.x > half.x - r.z && p.y > half.y - r.z) {
        let v = p - vec2<f32>(half.x - r.z, half.y - r.z);
        s = s3 + clamp(atan2(v.y, v.x), 0.0, q) * r.z;
    } else if (p.x < -half.x + r.w && p.y > half.y - r.w) {
        let v = p - vec2<f32>(-half.x + r.w, half.y - r.w);
        s = s5 + clamp(atan2(-v.x, v.y), 0.0, q) * r.w;
    } else if (p.x < -half.x + r.x && p.y < -half.y + r.x) {
        let v = p - vec2<f32>(-half.x + r.x, -half.y + r.x);
        s = s7 + clamp(atan2(-v.y, -v.x), 0.0, q) * r.x;
    } else {
        let dt = p.y + half.y;
        let dr = half.x - p.x;
        let db = half.y - p.y;
        let dl = p.x + half.x;
        let nearest = min(min(dt, dr), min(db, dl));
        if (nearest == dt) {
            s = clamp(p.x + half.x - r.x, 0.0, top);
        } else if (nearest == dr) {
            s = s2 + clamp(p.y + half.y - r.y, 0.0, right);
        } else if (nearest == db) {
            s = s4 + clamp(half.x - r.z - p.x, 0.0, bottom);
        } else {
            s = s6 + clamp(half.y - r.w - p.y, 0.0, left);
        }
    }
    return vec2<f32>(s, total);
}

// Dashed (1), dotted (2) or double (3) border coverage of width `w` at the
// signed distance `dist` from the outer edge.
fn styled_border(style: u32, p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>, dist: f32, w: f32, fw: f32) -> f32 {
    let depth = -dist;
    if (style == 3u) {
        return interval(depth, 0.0, w / 3.0, fw) + interval(depth, w * 2.0 / 3.0, w, fw);
    }
    // Centerline of the border: the shape inset by half the width.
    let half = max(half_size - vec2<f32>(w * 0.5), vec2<f32>(0.0));
    let along = perimeter_position(p, half, max(radii - vec4<f32>(w * 0.5), vec4<f32>(0.0)));
    let perimeter = max(along.y, 1e-3);
    if (style == 2u) {
        let count = max(round(perimeter / (2.0 * w)), 1.0);
        let period = perimeter / count;
        let u = along.x - floor(along.x / period) * period - period * 0.5;
        let r = length(vec2<f32>(u, depth - w * 0.5));
        return clamp(0.5 - (r - w * 0.5) / max(fw, 1e-4), 0.0, 1.0);
    }
    let count = max(round(perimeter / (6.0 * w)), 1.0);
    let period = perimeter / count;
    let dash = period * 0.5;
    // A dash centered on the start of the top edge.
    let shifted = along.x + dash * 0.5;
    let u = shifted - floor(shifted / period) * period;
    let on = interval(u, 0.0, dash, fw) + interval(u, period, period + dash, fw);
    return interval(depth, 0.0, w, fw) * clamp(on, 0.0, 1.0);
}

// One band of a gradient (modes 1-3), premultiplied linear; discards the
// pixels other bands own.
fn gradient_band(in: VertexOutput, mode: u32, flags: u32) -> vec4<f32> {
    let lp = in.pixel_pos - in.bounds.xy;
    let g = in.ripple_data;
    var t = 0.0;
    if (mode == 1u) {
        let d = g.zw - g.xy;
        t = dot(lp - g.xy, d) / max(dot(d, d), 1e-12);
    } else if (mode == 2u) {
        t = length((lp - g.xy) / max(g.zw, vec2<f32>(1e-4)));
    } else {
        let v = lp - g.xy;
        let turn = (atan2(v.x, -v.y) - g.z) / 6.2831853;
        t = turn - floor(turn);
    }
    let start = in.notch_data.x;
    let end = in.notch_data.y;
    if ((t < start && (flags & 4u) == 0u) || (t >= end && (flags & 8u) == 0u)) {
        discard;
    }
    var k = select(0.0, 1.0, t >= end);
    if (end - start > 1e-6) {
        k = clamp((t - start) / (end - start), 0.0, 1.0);
    }
    let c0 = in.bg_color;
    let c1 = in.state_color;
    let mixed = mix(vec4<f32>(c0.rgb * c0.a, c0.a), vec4<f32>(c1.rgb * c1.a, c1.a), k);
    if (mixed.a <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(srgb_to_linear(mixed.rgb / mixed.a) * mixed.a, mixed.a);
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>, continuous: bool) -> f32 {
    var radius: f32;
    if (p.x > 0.0) {
        if (p.y > 0.0) {
            radius = r.z; // bottom-right
        } else {
            radius = r.y; // top-right
        }
    } else {
        if (p.y > 0.0) {
            radius = r.w; // bottom-left
        } else {
            radius = r.x; // top-left
        }
    }
    radius = clamp(radius, 0.0, max(0.0, min(b.x, b.y)));
    let q = abs(p) - b + vec2<f32>(radius, radius);
    if (continuous) {
        let positive = max(q, vec2<f32>(0.0));
        let scale = max(positive.x, positive.y);
        if (scale < 1e-6) { return min(max(q.x, q.y), 0.0) - radius; }
        let v = positive / scale;
        let v2 = v * v;
        let norm = sqrt(sqrt(dot(v2, v2)));
        let gradient = length(v2 * v) / (norm * norm * norm);
        return (scale * norm - radius) / max(gradient, 1e-6);
    }
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - radius;
}

// Width of one pixel across the edge of a box `b` at `p` (from its center),
// with `d` the distance there. Along a straight side it comes from the
// position: at a sharp corner the two sides meet inside one block of four
// pixels, where the derivative of the distance doubles on some drivers and
// the corner loses a quarter of its coverage.
fn edge_width(p: vec2<f32>, b: vec2<f32>, d: f32) -> f32 {
    let smooth_width = fwidth(d);
    let w = fwidth(p);
    let e = abs(p) - b;
    let straight = select(w.y, w.x, e.x > e.y);
    return max(select(smooth_width, straight, d <= max(e.x, e.y) + 1e-3), 1e-4);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let world=vec3<f32>(in.clip_position.xy/u.scale_factor,1.0);
    for (var i=0u;i<u32(u.clip_info.x);i=i+1u) {
        let c=u.clips[i];
        let p=vec2<f32>(dot(c.inverse_x.xyz,world),dot(c.inverse_y.xyz,world));
        if (c.rect.z<=0.0 || c.rect.w<=0.0 || any(p<c.rect.xy) || any(p>=c.rect.xy+c.rect.zw)) {discard;}
    }
    // Clipping scissor
    let cp = in.pixel_pos;
    let cb = in.clip_bounds;
    if (cb.z <= 0.0 || cb.w <= 0.0 || cp.x < cb.x || cp.x >= cb.x + cb.z || cp.y < cb.y || cp.y >= cb.y + cb.w) {
        discard;
    }

    let half_size = in.bounds.zw * 0.5;
    let center = in.bounds.xy + half_size;
    let p = cp - center;

    // The corner flag is notch_data.w without the paint code.
    let code = paint_code(in.notch_data.w);
    let mode = code >> 4u;
    let flags = code & 15u;
    let continuous = in.notch_data.w - 4.0 * f32(code) > 0.5;
    let dist = sd_rounded_box(p, half_size, in.corner_radii, continuous);
    let fw = edge_width(p, half_size, dist);

    // Alpha of the main shape with anti-aliasing
    let surface_alpha = clamp(0.5 - dist / max(fw, 1e-4), 0.0, 1.0);

    // Colored box shadows (outside / inside the shape only).
    if (mode == 4u || mode == 5u) {
        let s = in.ripple_data;
        let color = in.bg_color;
        // One call for both kinds: each call site is compiled again, and
        // this function is the costliest of the shader.
        let outer = mode == 4u;
        let blurred = blurred_box(p - s.xy, half_size, in.corner_radii, s.z, select(-s.w, s.w, outer), fw);
        var a = select((1.0 - blurred) * surface_alpha, blurred * (1.0 - surface_alpha), outer);
        a = a * color.a;
        // A glow only adds light.
        return vec4<f32>(color.rgb * a, select(a, 0.0, outer && flags == 1u));
    }

    // Shadow: key OVER ambient, both black (premultiplied alpha).
    let ambient = shadow_layer(p, half_size, in.corner_radii, in.shadow_data, fw);
    let key = shadow_layer(p, half_size, in.corner_radii, in.shadow_key, fw);
    let shadow_alpha = key + ambient * (1.0 - key);

    var shape: vec4<f32>;
    if (mode >= 1u && mode <= 3u) {
        // One band of a gradient.
        shape = gradient_band(in, mode, flags);
    } else {
        // Mix of base color + State Layer
        var col = mix(in.bg_color.rgb, in.state_color.rgb, in.state_color.a);
        let alpha = in.bg_color.a;

        // Radial ripple wave: strongest at its origin, zero at its radius.
        var rip_factor = 0.0;
        let rip_rad = in.ripple_data.z;
        if (rip_rad > 0.0) {
            let rip_center = in.ripple_data.xy;
            let rip_dist = distance(cp, rip_center);
            if (rip_dist <= rip_rad) {
                rip_factor = (1.0 - rip_dist / rip_rad) * in.ripple_data.w;
            }
        }
        let tinted = (flags & 4u) != 0u;
        if (!tinted && rip_factor != 0.0) {
            // Untinted wave: white, at a fifth of the alpha given.
            col = mix(col, vec3<f32>(1.0), rip_factor * 0.2);
        }

        // Premultiplied fill.
        shape = vec4<f32>(col * alpha, alpha);

        if (tinted && rip_factor > 0.0) {
            // Tinted wave (RIPPLE_TINTED): `state_color.rgb` composited with
            // OVER at the alpha given, so it shows over a transparent fill.
            let a = clamp(rip_factor, 0.0, 1.0);
            shape = vec4<f32>(in.state_color.rgb * a, a) + shape * (1.0 - a);
        }
    }

    // Analytic border with Notch Cutout (OutlinedTextField), composited with OVER
    // over the fill (a translucent border does not darken twice).
    let border_w = in.notch_data.z;
    if (mode == 0u && border_w > 0.0 && in.border_color.a > 0.0) {
        let is_in_notch = (cp.x >= in.notch_data.x && cp.x <= in.notch_data.y && cp.y <= in.bounds.y + border_w * 2.0);
        if (!is_in_notch) {
            // The covered part of [0, w] inside the edge, in pixels
            // (`interval`, as the dashed and dotted styles). The old formula
            // added half the width in dp to a value in pixels: right at
            // scale 1, too thin and soft above it.
            var border_mask = interval(-dist, 0.0, border_w, fw);
            let style = flags & 3u;
            if (style != 0u) {
                border_mask = styled_border(style, p, half_size, in.corner_radii, dist, border_w, fw);
            }
            let b = border_mask * in.border_color.a;
            shape = vec4<f32>(in.border_color.rgb * b, b) + shape * (1.0 - b);
        }
    }

    // Premultiplied output. The `surface_alpha` fraction of the pixel shows the
    // shape; the rest shows the shadow (which never sits under the shape, as in
    // CSS). Coverage enters only once: white over white on a
    // fractional border stays 1.0.
    let shadow = vec4<f32>(0.0, 0.0, 0.0, shadow_alpha);
    return mix(shadow, shape, surface_alpha);
}
"#;

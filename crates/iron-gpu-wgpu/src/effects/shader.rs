//! WGSL shader of the effects (a single text, used by the passes).
pub(super) const FX_WGSL: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Fx {
    screen_size: vec2<f32>,
    scale_factor: f32,
    _pad: f32,
    matrix_x: vec4<f32>,
    matrix_y: vec4<f32>,
    clip_info: vec4<f32>,
    clips: array<SceneClip,32>,
    rect: vec4<f32>,
    size: vec4<f32>,
    p: array<vec4<f32>,4>,
    m: array<vec4<f32>,5>,
    w: array<vec4<f32>,16>,
};
@group(0) @binding(0) var<uniform> u: Fx;
@group(0) @binding(1) var t0: texture_2d<f32>;
@group(0) @binding(2) var t1: texture_2d<f32>;
@group(0) @binding(3) var t2: texture_2d<f32>;
@group(0) @binding(4) var s_linear: sampler;
@group(0) @binding(5) var s_nearest: sampler;

struct QuadOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

fn corner(i: u32) -> vec2<f32> {
    var c = array<vec2<f32>,6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0));
    return c[i];
}

@vertex
fn vs_quad(@builtin(vertex_index) i: u32) -> QuadOut {
    let k = corner(i);
    let p = mix(u.rect.xy, u.rect.zw, k);
    var o: QuadOut;
    o.pos = vec4<f32>(p.x / u.size.x * 2.0 - 1.0, 1.0 - p.y / u.size.y * 2.0, 0.0, 1.0);
    o.uv = k;
    return o;
}

/// Rounds half away from zero (the CPU's `f32::round`).
fn rnd(x: f32) -> f32 { return sign(x) * floor(abs(x) + 0.5); }
fn rnd4(x: vec4<f32>) -> vec4<f32> { return sign(x) * floor(abs(x) + vec4<f32>(0.5)); }

fn ipx(pos: vec4<f32>) -> vec2<i32> { return vec2<i32>(floor(pos.xy)); }

fn ld(t: texture_2d<f32>, p: vec2<i32>) -> vec4<f32> {
    let d = vec2<i32>(textureDimensions(t));
    if (any(p < vec2<i32>(0)) || any(p >= d)) { return vec4<f32>(0.0); }
    return textureLoad(t, p, 0);
}

fn wv(i: u32) -> f32 { return u.w[i / 4u][i % 4u]; }
fn mv(i: u32) -> f32 { return u.m[i / 4u][i % 4u]; }

// ---- composition (modes of blend.rs) ----
@fragment
fn fs_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let p = ipx(in.pos);
    let s = ld(t0, p);
    let d = ld(t1, p);
    var cov = 1.0;
    if (u.p[0].z > 0.5) { cov = ld(t2, p).a; }
    let c = in.pos.xy;
    let r4 = u.p[1];
    if (c.x < r4.x || c.y < r4.y || c.x >= r4.z || c.y >= r4.w) { cov = 0.0; }
    let r = rnd4(clamp(blend_px(s, d, u32(u.p[0].x), u.p[0].y), vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0) / 255.0;
    return d + (r - d) * cov;
}

// ---- blur ----
fn finish_px(v: vec4<f32>) -> vec4<f32> {
    let mode = u.p[0].w;
    if (mode > 1.5) {
        let a = rnd(clamp(v.a, 0.0, 1.0) * 255.0) / 255.0;
        return u.p[2] * a;
    }
    if (mode > 0.5) {
        let a = rnd(clamp(v.a, 0.0, 1.0) * 255.0) / 255.0;
        let c = min(rnd4(vec4<f32>(clamp(v.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 0.0) * 255.0).rgb / 255.0, vec3<f32>(a));
        return vec4<f32>(c, a);
    }
    return v;
}

@fragment
fn fs_blur(in: QuadOut) -> @location(0) vec4<f32> {
    let p = ipx(in.pos);
    let dir = vec2<i32>(i32(u.p[0].x), i32(u.p[0].y));
    var acc = vec4<f32>(0.0);
    if (u.p[0].z < 0.5) {
        let r = i32(u.p[1].z);
        for (var k = -r; k <= r; k = k + 1) {
            acc = acc + wv(u32(k + r)) * ld(t0, p + dir * k);
        }
    } else {
        let l = i32(u.p[1].x);
        let rr = i32(u.p[1].y);
        for (var k = -l; k <= rr; k = k + 1) {
            acc = acc + ld(t0, p + dir * k);
        }
        acc = acc / f32(l + rr + 1);
    }
    return finish_px(acc);
}

@fragment
fn fs_down(in: QuadOut) -> @location(0) vec4<f32> {
    let f = i32(u.p[1].w);
    let base = ipx(in.pos) * f;
    var acc = vec4<f32>(0.0);
    for (var j = 0; j < f; j = j + 1) {
        for (var i = 0; i < f; i = i + 1) {
            acc = acc + ld(t0, base + vec2<i32>(i, j));
        }
    }
    return acc / f32(f * f);
}

@fragment
fn fs_up(in: QuadOut) -> @location(0) vec4<f32> {
    let f = u.p[1].w;
    let uv = in.pos.xy / (vec2<f32>(textureDimensions(t0)) * f);
    return finish_px(textureSampleLevel(t0, s_linear, uv, 0.0));
}

// ---- color matrix (filter.rs: color_matrix_pixel) ----
@fragment
fn fs_color(in: QuadOut) -> @location(0) vec4<f32> {
    let px = rnd4(ld(t0, ipx(in.pos)) * 255.0);
    let alpha = px.a;
    var c = vec3<f32>(0.0);
    if (alpha > 0.0) { c = min(px.rgb / alpha, vec3<f32>(1.0)); }
    let x = vec4<f32>(c, alpha / 255.0);
    var o = vec4<f32>(0.0);
    for (var i = 0u; i < 4u; i = i + 1u) {
        let v = mv(i * 5u) * x.r + mv(i * 5u + 1u) * x.g + mv(i * 5u + 2u) * x.b + mv(i * 5u + 3u) * x.a + mv(i * 5u + 4u);
        o[i] = clamp(v, 0.0, 1.0);
    }
    let a = rnd(o.a * 255.0);
    let rgb = min(rnd4(vec4<f32>(o.rgb * o.a * 255.0, 0.0)).rgb, vec3<f32>(a));
    return vec4<f32>(rgb, a) / 255.0;
}

// ---- manual sampling (bitmap.rs: sample_level / sample_lod) ----
fn wrap_i(i: i32, n: i32, wrap: u32) -> i32 {
    if (n <= 0) { return -1; }
    if (wrap == 1u) { return ((i % n) + n) % n; }
    if (wrap == 2u) {
        let m = ((i % (2 * n)) + 2 * n) % (2 * n);
        return select(m, 2 * n - 1 - m, m >= n);
    }
    if (wrap == 3u) {
        if (i < 0 || i >= n) { return -1; }
        return i;
    }
    return clamp(i, 0, n - 1);
}

fn texel(t: texture_2d<f32>, lv: vec4<f32>, x: i32, y: i32, wrap: u32) -> vec4<f32> {
    let xi = wrap_i(x, i32(lv.z), wrap);
    let yi = wrap_i(y, i32(lv.w), wrap);
    if (xi < 0 || yi < 0) { return vec4<f32>(0.0); }
    return textureLoad(t, vec2<i32>(i32(lv.x) + xi, i32(lv.y) + yi), 0);
}

fn cubic_w(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2));
}

fn sample_level(t: texture_2d<f32>, lv: vec4<f32>, x: f32, y: f32, filt: u32, wrap: u32) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    if (filt == 0u) {
        out = texel(t, lv, i32(floor(x)), i32(floor(y)), wrap);
    } else {
        let px = x - 0.5;
        let py = y - 0.5;
        let fx = floor(px);
        let fy = floor(py);
        let bx = i32(fx);
        let by = i32(fy);
        if (filt == 2u) {
            let wx = cubic_w(px - fx);
            let wy = cubic_w(py - fy);
            for (var j = 0; j < 4; j = j + 1) {
                for (var i = 0; i < 4; i = i + 1) {
                    out = out + wx[i] * wy[j] * texel(t, lv, bx - 1 + i, by - 1 + j, wrap);
                }
            }
        } else {
            let tx = px - fx;
            let ty = py - fy;
            out = (1.0 - tx) * (1.0 - ty) * texel(t, lv, bx, by, wrap)
                + tx * (1.0 - ty) * texel(t, lv, bx + 1, by, wrap)
                + (1.0 - tx) * ty * texel(t, lv, bx, by + 1, wrap)
                + tx * ty * texel(t, lv, bx + 1, by + 1, wrap);
        }
    }
    out = clamp(out, vec4<f32>(0.0), vec4<f32>(1.0));
    return vec4<f32>(min(out.rgb, vec3<f32>(out.a)), out.a);
}

fn sample_lod(t: texture_2d<f32>, x: f32, y: f32, footprint: f32, filt: u32, wrap: u32) -> vec4<f32> {
    let levels = u32(u.p[3].x);
    let base = u.w[0];
    if (levels <= 1u || footprint <= 1.0) {
        return sample_level(t, base, x, y, filt, wrap);
    }
    let lod = min(log2(footprint), f32(levels - 1u));
    let l0 = u32(floor(lod));
    let l1 = min(l0 + 1u, levels - 1u);
    let frac = lod - f32(l0);
    let a = u.w[l0];
    let b = u.w[l1];
    let ca = sample_level(t, a, x * a.z / base.z, y * a.w / base.w, filt, wrap);
    let cb = sample_level(t, b, x * b.z / base.z, y * b.w / base.w, filt, wrap);
    return ca * (1.0 - frac) + cb * frac;
}

// ---- alpha mask (ext.rs: apply_alpha_mask) ----
@fragment
fn fs_mask(in: QuadOut) -> @location(0) vec4<f32> {
    let v = ld(t0, ipx(in.pos));
    let c = in.pos.xy;
    let r = u.p[0];
    let mw = u.w[0].z;
    let mh = u.w[0].w;
    let uu = (c.x - r.x) / r.z * mw;
    let vv = (c.y - r.y) / r.w * mh;
    var a = 0.0;
    if (r.z > 0.0 && r.w > 0.0 && uu >= 0.0 && vv >= 0.0 && uu < mw && vv < mh) {
        a = sample_level(t1, u.w[0], uu, vv, 1u, 0u).a;
    }
    return rnd4(v * 255.0 * a) / 255.0;
}

// ---- shadow: offset alpha (tinted when there is no blur) ----
@fragment
fn fs_shadow(in: QuadOut) -> @location(0) vec4<f32> {
    let off = vec2<i32>(i32(u.p[0].x), i32(u.p[0].y));
    let a = ld(t0, ipx(in.pos) - off).a;
    if (u.p[0].z > 0.5) { return u.p[2] * a; }
    return vec4<f32>(a);
}

// ---- image (ext.rs: draw_bitmap_raw) ----
fn convex_d(p: vec2<f32>) -> f32 {
    var pts = array<vec2<f32>,4>(u.m[2].xy, u.m[2].zw, u.m[3].xy, u.m[3].zw);
    var area = 0.0;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let a = pts[i];
        let b = pts[(i + 1u) % 4u];
        area = area + a.x * b.y - b.x * a.y;
    }
    if (abs(area) < 1e-9) { return 1.0e9; }
    let sg = select(-1.0, 1.0, area > 0.0);
    var d = -1.0e9;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let a = pts[i];
        let b = pts[(i + 1u) % 4u];
        let e = b - a;
        let l = length(e);
        if (l < 1e-9) { continue; }
        let n = vec2<f32>(sg * e.y / l, -sg * e.x / l);
        d = max(d, dot(p - a, n));
    }
    return d;
}

@fragment
fn fs_image(in: QuadOut) -> @location(0) vec4<f32> {
    let c = in.pos.xy;
    let bb = u.m[4];
    var cov = 0.0;
    if (u.p[2].z > 0.5) {
        if (c.x >= rnd(bb.x) && c.x < rnd(bb.z) && c.y >= rnd(bb.y) && c.y < rnd(bb.w)) { cov = 1.0; }
    } else if (u.p[2].w > 0.5) {
        let x = floor(c.x);
        let y = floor(c.y);
        let ox = clamp(min(bb.z, x + 1.0) - max(bb.x, x), 0.0, 1.0);
        let oy = clamp(min(bb.w, y + 1.0) - max(bb.y, y), 0.0, 1.0);
        cov = ox * oy;
    } else {
        cov = clamp(0.5 - convex_d(c), 0.0, 1.0);
    }
    if (cov <= 1.0 / 512.0) { discard; }
    let w = vec3<f32>(c, 1.0);
    let l = vec2<f32>(dot(u.m[0].xyz, w), dot(u.m[1].xyz, w));
    let src = u.p[0];
    let dst = u.p[1];
    var uu = src.x + (l.x - dst.x) / dst.z * src.z;
    var vv = src.y + (l.y - dst.y) / dst.w * src.w;
    uu = clamp(uu, src.x, src.x + src.z - 1e-3);
    vv = clamp(vv, src.y, src.y + src.w - 1e-3);
    let col = sample_lod(t0, uu, vv, u.p[2].y, u32(u.p[2].x), 0u);
    return col * cov;
}

// ---- pattern (ext.rs: Pattern::sample over the coverage) ----
@fragment
fn fs_pattern(in: QuadOut) -> @location(0) vec4<f32> {
    let cov = ld(t1, ipx(in.pos)).a;
    if (cov <= 0.0) { discard; }
    let w = vec3<f32>(in.pos.xy, 1.0);
    var q = vec2<f32>(dot(u.m[0].xyz, w), dot(u.m[1].xyz, w));
    let lv = u.w[0];
    let wx = u32(u.p[0].x);
    let wy = u32(u.p[0].y);
    if (wx == 1u) { q.x = q.x - floor(q.x / lv.z) * lv.z; }
    if (wy == 1u) { q.y = q.y - floor(q.y / lv.w) * lv.w; }
    if ((wx == 3u && (q.x < 0.0 || q.x >= lv.z)) || (wy == 3u && (q.y < 0.0 || q.y >= lv.w))) { discard; }
    let wrap = select(0u, 1u, wx == 1u && wy == 1u);
    return sample_level(t0, lv, q.x, q.y, u32(u.p[0].z), wrap) * cov;
}

// ---- present: root → target ----
struct PresentOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_present(@builtin(vertex_index) i: u32) -> PresentOut {
    let k = corner(i);
    let lp = vec3<f32>(k * u.p[0].xy, 1.0);
    let d = vec2<f32>(dot(u.matrix_x.xyz, lp), dot(u.matrix_y.xyz, lp)) * u.scale_factor;
    var o: PresentOut;
    o.pos = vec4<f32>(d.x / u.screen_size.x * 2.0 - 1.0, 1.0 - d.y / u.screen_size.y * 2.0, 0.0, 1.0);
    o.uv = k;
    return o;
}

fn clipped(device: vec2<f32>) -> bool {
    let world = vec3<f32>(device / u.scale_factor, 1.0);
    for (var i = 0u; i < u32(u.clip_info.x); i = i + 1u) {
        let c = u.clips[i];
        let p = vec2<f32>(dot(c.inverse_x.xyz, world), dot(c.inverse_y.xyz, world));
        if (c.rect.z <= 0.0 || c.rect.w <= 0.0 || any(p < c.rect.xy) || any(p >= c.rect.xy + c.rect.zw)) { return true; }
    }
    return false;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_present(in: PresentOut) -> @location(0) vec4<f32> {
    if (clipped(in.pos.xy)) { discard; }
    var c = textureSampleLevel(t0, s_linear, in.uv, 0.0);
    if (u.p[0].w > 0.5) { c = textureSampleLevel(t0, s_nearest, in.uv, 0.0); }
    return vec4<f32>(srgb_to_linear(c.rgb), c.a) * u.p[0].z;
}
"#;

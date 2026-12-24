#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! # Vector scene on the GPU
//!
//! Draws [`crate::PaintCommand::Vector`] with five
//! pipelines from a single WGSL module (the same on native and WebGPU):
//!
//! * **Stroke** ([`VectorItem::Stroke`]): one instance per segment reads four
//!   consecutive vertices of the same buffer (`previous, a, b, next`, stride of
//!   one vertex) and draws a quad in screen pixels. The fragment computes the
//!   distance to the segment (butt/square/round caps and dashing) and to the
//!   join at the start (miter/bevel/round), and only paints the pixel if this
//!   segment is the closest among its neighbors: the coverage is that of the union,
//!   with no double blending at the joins (the "dots" on smooth curves).
//! * **Fill** ([`VectorItem::Fill`]): triangles from
//!   [`tessellate_fill`](iron_engine_core::scene::vector::tessellate_fill) ("non-zero" trapezoids) with a 1 screen-pixel fringe.
//! * **Points, rectangles and segments**: instanced, with analytic distance
//!   and anti-aliasing in the fragment.
//!
//! Gradients (linear and radial, up to 8 stops), dashing, clipping by
//! rectangle (scene stack, command clip, scene area and item
//! clip, all transformed) and by path (polygon of up to 64 vertices)
//! are per-item uniforms. The geometry lives in **one vertex buffer per
//! scene**, keyed by [`VectorScene::id`]: it is only re-uploaded when the generation
//! changes (and reused if it fits); transform, clip and opacity are
//! per-frame uniforms. Scenes that disappear are dropped two frames later.
use super::memory::{GpuMemoryTracker, TrackedBuffer};
use super::pipeline::{elapsed_ms, PipelineTiming, PrimitiveUniforms};
use super::{Affine2, TransformClip};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::vector::{
    clip_polygon, stroke_runs, tessellate_fill_rule, VectorItem, VectorPaint, VectorScene,
    MAX_CLIP_POINTS, MAX_STOPS,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Weak;

#[path = "effects/mod.rs"]
mod effects;
pub use effects::EffectStats;

/// Part of the uniform that does not depend on the frame (only on the scene), plus the
/// inverse of the matrix.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct VectorParams {
    inverse_x: [f32; 4],
    inverse_y: [f32; 4],
    /// `[paint kind, number of stops, opacity, shape/cap]`.
    paint: [f32; 4],
    paint_geo: [f32; 4],
    stop_offsets: [[f32; 4]; 2],
    stop_colors: [[f32; 4]; 8],
    /// `[half width px, cap, join, miter limit]`.
    stroke: [f32; 4],
    /// `[number of entries, sum, offset, 0]`.
    dash_info: [f32; 4],
    dash: [[f32; 4]; 2],
    /// `[number of path-clip vertices, 0, 0, 0]`.
    poly_info: [f32; 4],
    poly: [[f32; 4]; 32],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct VectorUniforms {
    scene: PrimitiveUniforms,
    params: VectorParams,
}

pub(crate) const VECTOR_SHADER_WGSL: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Uniforms {
    screen_size: vec2<f32>,
    scale_factor: f32,
    _pad: f32,
    matrix_x: vec4<f32>,
    matrix_y: vec4<f32>,
    clip_info: vec4<f32>,
    clips: array<SceneClip,32>,
    inverse_x: vec4<f32>,
    inverse_y: vec4<f32>,
    paint: vec4<f32>,
    paint_geo: vec4<f32>,
    stop_offsets: array<vec4<f32>,2>,
    stop_colors: array<vec4<f32>,8>,
    stroke: vec4<f32>,
    dash_info: vec4<f32>,
    dash: array<vec4<f32>,2>,
    poly_info: vec4<f32>,
    poly: array<vec4<f32>,32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

const FAR: f32 = 1.0e9;

fn to_device(p: vec2<f32>) -> vec2<f32> {
    let v = vec3<f32>(p, 1.0);
    return vec2<f32>(dot(u.matrix_x.xyz, v), dot(u.matrix_y.xyz, v)) * u.scale_factor;
}

fn ndc(d: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(d.x / u.screen_size.x * 2.0 - 1.0, 1.0 - d.y / u.screen_size.y * 2.0, 0.0, 1.0);
}

fn local_of_device(d: vec2<f32>) -> vec2<f32> {
    let w = vec3<f32>(d / u.scale_factor, 1.0);
    return vec2<f32>(dot(u.inverse_x.xyz, w), dot(u.inverse_y.xyz, w));
}

fn poly_point(i: u32) -> vec2<f32> {
    let v = u.poly[i / 2u];
    if ((i % 2u) == 0u) { return v.xy; }
    return v.zw;
}

fn poly_contains(p: vec2<f32>) -> bool {
    let n = u32(u.poly_info.x);
    var wind = 0;
    for (var i = 0u; i < n; i = i + 1u) {
        let a = poly_point(i);
        let b = poly_point((i + 1u) % n);
        let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
        if (a.y <= p.y) {
            if (b.y > p.y && side > 0.0) { wind = wind + 1; }
        } else if (b.y <= p.y && side < 0.0) {
            wind = wind - 1;
        }
    }
    return wind != 0;
}

/// Outside some clip (transformed rectangles and path).
fn clipped(device: vec2<f32>) -> bool {
    let world = vec3<f32>(device / u.scale_factor, 1.0);
    for (var i = 0u; i < u32(u.clip_info.x); i = i + 1u) {
        let c = u.clips[i];
        let p = vec2<f32>(dot(c.inverse_x.xyz, world), dot(c.inverse_y.xyz, world));
        if (c.rect.z <= 0.0 || c.rect.w <= 0.0 || any(p < c.rect.xy) || any(p >= c.rect.xy + c.rect.zw)) { return true; }
    }
    if (u.poly_info.x >= 3.0 && !poly_contains(local_of_device(device))) { return true; }
    return false;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

/// Straight sRGB color (0..1) with coverage: premultiplied in sRGB and
/// decoded, like the CPU canvas texture sampled as sRGB.
fn shade(color: vec4<f32>, cov: f32) -> vec4<f32> {
    let a = color.a * cov;
    // CanvasGPU: `_pad = 1` draws into an effects layer in sRGB bytes
    // (without decoding), like the CPU canvas buffer.
    if (u._pad > 0.5) { return vec4<f32>(color.rgb * a, a) * u.paint.z; }
    return vec4<f32>(srgb_to_linear(color.rgb * a), a) * u.paint.z;
}

fn stop_offset(i: u32) -> f32 {
    return u.stop_offsets[i / 4u][i % 4u];
}

fn paint_color(local: vec2<f32>) -> vec4<f32> {
    let kind = u32(u.paint.x);
    let n = u32(u.paint.y);
    if (kind == 0u || n <= 1u) { return u.stop_colors[0]; }
    var t = 0.0;
    if (kind == 1u) {
        let d = u.paint_geo.zw - u.paint_geo.xy;
        let l2 = dot(d, d);
        if (l2 > 1e-12) { t = dot(local - u.paint_geo.xy, d) / l2; }
    } else if (kind == 3u) {
        let q = local - u.paint_geo.xy;
        let turns = (atan2(q.y, q.x) - u.paint_geo.z) / 6.2831853;
        t = turns - floor(turns);
    } else {
        let r = u.paint_geo.z;
        t = 1.0;
        if (r > 1e-6) { t = length(local - u.paint_geo.xy) / r; }
    }
    t = clamp(t, 0.0, 1.0);
    if (t <= stop_offset(0u)) { return u.stop_colors[0]; }
    for (var i = 1u; i < n; i = i + 1u) {
        let o = stop_offset(i);
        if (t <= o) {
            let o0 = stop_offset(i - 1u);
            let span = o - o0;
            var k = 1.0;
            if (span > 1e-6) { k = (t - o0) / span; }
            return mix(u.stop_colors[i - 1u], u.stop_colors[i], k);
        }
    }
    return u.stop_colors[n - 1u];
}

fn coverage(d: f32) -> f32 { return clamp(0.5 - d, 0.0, 1.0); }

fn box2(x: f32, y: f32) -> f32 {
    let m = max(vec2<f32>(x, y), vec2<f32>(0.0));
    return length(m) + min(max(x, y), 0.0);
}

fn dash_gap(s: f32) -> f32 {
    let total = u.dash_info.y;
    var phase = (s + u.dash_info.z) % total;
    if (phase < 0.0) { phase = phase + total; }
    let n = u32(u.dash_info.x);
    var start = 0.0;
    var gap = 0.0;
    for (var i = 0u; i < n; i = i + 1u) {
        let end = start + u.dash[i / 4u][i % 4u];
        if (phase < end || i + 1u == n) {
            let edge = max(min(phase - start, end - phase), 0.0);
            gap = select(edge, -edge, (i % 2u) == 0u);
            break;
        }
        start = end;
    }
    return gap;
}

/// Distance `e` past the cut where a segment meets the next one, or its join.
/// The cut is not an edge of the stroke, so being before it says nothing about
/// the distance to the outline (`past_cut` of `scene::vector::sdf`).
fn past_cut(e: f32) -> f32 { return select(-FAR, e, e > 0.01); }

fn seg_sdf(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, sa: f32, sb: f32, start_cap: bool, end_cap: bool) -> f32 {
    let hw = u.stroke.x;
    let cap = u32(u.stroke.y);
    let ab = b - a;
    let len = length(ab);
    let ap = p - a;
    if (len < 1e-6) {
        if (!(start_cap && end_cap)) { return FAR; }
        if (cap == 2u) { return length(ap) - hw; }
        if (cap == 1u) { return box2(abs(ap.x) - hw, abs(ap.y) - hw); }
        return FAR;
    }
    let dir = ab / len;
    let t = dot(ap, dir);
    let n = abs(dir.x * ap.y - dir.y * ap.x);
    var e_start = -t;
    if (!start_cap) { e_start = past_cut(e_start); }
    var e_end = t - len;
    if (!end_cap) { e_end = past_cut(e_end); }
    var capped_end = end_cap;
    if (e_start > e_end) { e_end = e_start; capped_end = start_cap; }
    var e_dash = -FAR;
    if (u.dash_info.x > 0.5 && abs(sb - sa) > 1e-9) {
        let k = (sb - sa) / len;
        let s = sa + clamp(t, 0.0, len) * k;
        e_dash = dash_gap(s) / abs(k);
    }
    var e = e_end;
    var capped = capped_end;
    if (e_dash > e_end) { e = e_dash; capped = true; }
    let y = n - hw;
    if (!capped) { return box2(e, y); }
    if (cap == 1u) { return box2(e - hw, y); }
    if (cap == 2u) {
        if (e > 0.0) { return sqrt(e * e + n * n) - hw; }
        return y;
    }
    return box2(e, y);
}

/// The join polygon: `q0` is the vertex, so the first and the last edge are
/// the cuts with the two segments.
/// Distance past the edge `a`-`b` of a polygon wound by `sgn`; an edge with
/// no length says nothing (`-FAR`), and `cut` marks the two edges that are
/// cuts with a segment.
fn convex_edge(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, sgn: f32, cut: bool) -> f32 {
    let e = b - a;
    let l = length(e);
    let nrm = vec2<f32>(sgn * e.y / max(l, 1e-9), -sgn * e.x / max(l, 1e-9));
    let v = dot(p - a, nrm);
    return select(select(v, past_cut(v), cut), -FAR, l < 1e-9);
}

// The two polygons a join has, each written edge by edge: a loop over an
// array of points is what the Direct3D compiler takes longest on, and this
// function is copied into every join of the stroke shader.
fn convex4(p: vec2<f32>, q0: vec2<f32>, q1: vec2<f32>, q2: vec2<f32>, q3: vec2<f32>) -> f32 {
    var area = 0.0;
    area = area + q0.x * q1.y - q1.x * q0.y;
    area = area + q1.x * q2.y - q2.x * q1.y;
    area = area + q2.x * q3.y - q3.x * q2.y;
    area = area + q3.x * q0.y - q0.x * q3.y;
    let sgn = select(-1.0, 1.0, area > 0.0);
    var d = max(-FAR, convex_edge(p, q0, q1, sgn, true));
    d = max(d, convex_edge(p, q1, q2, sgn, false));
    d = max(d, convex_edge(p, q2, q3, sgn, false));
    d = max(d, convex_edge(p, q3, q0, sgn, true));
    return select(d, FAR, abs(area) < 1e-9);
}

fn convex3(p: vec2<f32>, q0: vec2<f32>, q1: vec2<f32>, q2: vec2<f32>) -> f32 {
    var area = 0.0;
    area = area + q0.x * q1.y - q1.x * q0.y;
    area = area + q1.x * q2.y - q2.x * q1.y;
    area = area + q2.x * q0.y - q0.x * q2.y;
    let sgn = select(-1.0, 1.0, area > 0.0);
    var d = max(-FAR, convex_edge(p, q0, q1, sgn, true));
    d = max(d, convex_edge(p, q1, q2, sgn, false));
    d = max(d, convex_edge(p, q2, q0, sgn, true));
    return select(d, FAR, abs(area) < 1e-9);
}

fn join_sdf(p: vec2<f32>, z: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let hw = u.stroke.x;
    let join = u32(u.stroke.z);
    let d0 = a - z;
    let d1 = b - a;
    let l0 = length(d0);
    let l1 = length(d1);
    if (l0 < 1e-6 || l1 < 1e-6) { return FAR; }
    let u0 = d0 / l0;
    let u1 = d1 / l1;
    let cr = u0.x * u1.y - u0.y * u1.x;
    let dt = dot(u0, u1);
    if (abs(cr) < 1e-4 && dt > 0.0) { return FAR; }
    if (join == 1u) { return length(p - a) - hw; }
    let s = select(1.0, -1.0, cr > 0.0);
    let n0 = vec2<f32>(-u0.y, u0.x) * s;
    let n1 = vec2<f32>(-u1.y, u1.x) * s;
    let o0 = a + n0 * hw;
    let o1 = a + n1 * hw;
    if (join == 0u) {
        let m = n0 + n1;
        let ml = length(m);
        if (ml > 1e-6) {
            let cos_half = dot(n0, m) / ml;
            if (cos_half > 1e-6 && 1.0 / cos_half <= u.stroke.w) {
                let tip = a + m * (hw / cos_half / ml);
                return max(convex4(p, a, o0, tip, o1), length(p - a) - length(tip - a));
            }
        }
    }
    // The polygon lies in the disk of radius `hw` (bevel) or `|tip - a|`
    // (miter) around the vertex: bounding by it keeps a flat polygon from
    // covering pixels far away (a "whisker" at every vertex of a smooth curve).
    return max(convex3(p, a, o0, o1), length(p - a) - hw);
}

fn dash_on(s: f32) -> bool {
    return u.dash_info.x < 0.5 || dash_gap(s) <= 0.0;
}

fn degenerate(p: vec2<f32>, q: vec2<f32>) -> bool {
    return all(abs(p - q) < vec2<f32>(1e-4));
}

fn corner(i: u32) -> vec2<f32> {
    switch (i) {
        case 0u: { return vec2<f32>(-1.0, -1.0); }
        case 1u: { return vec2<f32>(1.0, -1.0); }
        case 2u: { return vec2<f32>(-1.0, 1.0); }
        case 3u: { return vec2<f32>(1.0, -1.0); }
        case 4u: { return vec2<f32>(1.0, 1.0); }
        default: { return vec2<f32>(-1.0, 1.0); }
    }
}

// ------------------------------------------------------------- stroke

struct StrokeOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) z: vec2<f32>,
    @location(1) @interpolate(flat) a: vec2<f32>,
    @location(2) @interpolate(flat) b: vec2<f32>,
    @location(3) @interpolate(flat) n: vec2<f32>,
    @location(4) @interpolate(flat) s: vec4<f32>,
};

@vertex
fn vs_stroke(
    @builtin(vertex_index) vi: u32,
    @location(0) p0: vec3<f32>,
    @location(1) p1: vec3<f32>,
    @location(2) p2: vec3<f32>,
    @location(3) p3: vec3<f32>,
) -> StrokeOut {
    var out: StrokeOut;
    out.z = to_device(p0.xy);
    out.a = to_device(p1.xy);
    out.b = to_device(p2.xy);
    out.n = to_device(p3.xy);
    out.s = vec4<f32>(p0.z, p1.z, p2.z, p3.z);
    let hw = u.stroke.x;
    var ext = hw * 1.5 + 2.0;
    if (u32(u.stroke.z) == 0u) { ext = hw * max(u.stroke.w, 1.5) + 2.0; }
    var dir = out.b - out.a;
    let len = length(dir);
    if (len < 1e-6) { dir = vec2<f32>(1.0, 0.0); } else { dir = dir / len; }
    let nrm = vec2<f32>(-dir.y, dir.x);
    let c = corner(vi);
    var along = out.a - dir * ext;
    if (c.x > 0.0) { along = out.b + dir * ext; }
    out.pos = ndc(along + nrm * ext * c.y);
    return out;
}

/// Whether the pixel belongs to the segment after a vertex, not to the one
/// before it. `before` and `after` are the distances to the two segments, cut
/// at the vertex; `v0` is where the one before starts, `on0` and `on1` say
/// whether the dash is on at `v0` and at the vertex, `join` is the distance to
/// the join at the vertex.
fn to_next(p: vec2<f32>, v0: vec2<f32>, before_cut: f32, after_cut: f32, on0: bool, on1: bool, join: f32) -> bool {
    var before = before_cut;
    // It also paints the round join at its start. (Its other joins need one
    // more vertex, and stay inside their own wedge.)
    if (u32(u.stroke.z) == 1u && on0) { before = min(before, length(p - v0) - u.stroke.x); }
    var after = after_cut;
    if (on1) { after = min(after, join); }
    return after <= before;
}

@fragment
fn fs_stroke(in: StrokeOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy;
    if (clipped(p)) { discard; }
    let start_cap = degenerate(in.z, in.a);
    let end_cap = degenerate(in.b, in.n);
    // Each distance is worked out once and used wherever it is asked for:
    // the Direct3D compiler copies a function into every call, and this
    // shader was most of what the first vector scene waited for.
    let on_z = dash_on(in.s.x);
    let on_a = dash_on(in.s.y);
    let on_b = dash_on(in.s.z);
    let join_a = join_sdf(p, in.z, in.a, in.b);
    var d = seg_sdf(p, in.a, in.b, in.s.y, in.s.z, start_cap, end_cap);
    if (!start_cap && on_a) { d = min(d, join_a); }
    // Pixel owner: a vertex gives each pixel to one of its two segments, so a
    // pixel of the stroke is painted once. Both segments ask `to_next` with the
    // same values worked out by the same functions: two formulas that only
    // agree on paper round apart, and then neither paints.
    let cut = seg_sdf(p, in.a, in.b, in.s.y, in.s.z, false, false);
    if (!start_cap) {
        let before = seg_sdf(p, in.z, in.a, in.s.x, in.s.y, false, false);
        if (!to_next(p, in.z, before, cut, on_z, on_a, join_a)) { discard; }
    }
    if (!end_cap) {
        let after = seg_sdf(p, in.b, in.n, in.s.z, in.s.w, false, false);
        let join_b = join_sdf(p, in.a, in.b, in.n);
        if (to_next(p, in.a, cut, after, on_a, on_b, join_b)) { discard; }
    }
    let cov = coverage(d);
    if (cov <= 0.0) { discard; }
    return shade(paint_color(local_of_device(p)), cov);
}

// ---------------------------------------------------------------- fill

struct FillOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) alpha: f32,
    @location(1) @interpolate(flat) lo: vec3<f32>,
    @location(2) @interpolate(flat) hi: vec3<f32>,
};

/// Coverage from the distance (screen px) to the line `n·p + c` of the trapezoid.
fn line_cov(line: vec3<f32>, local: vec2<f32>) -> f32 {
    if (line.x == 0.0 && line.y == 0.0) { return 1.0; }
    let d = dot(line.xy, local) + line.z;
    let gx = dot(line.xy, vec2<f32>(u.inverse_x.x, u.inverse_y.x));
    let gy = dot(line.xy, vec2<f32>(u.inverse_x.y, u.inverse_y.y));
    let g = length(vec2<f32>(gx, gy)) / u.scale_factor;
    return clamp(0.5 + d / max(g, 1e-9), 0.0, 1.0);
}

@vertex
fn vs_fill(
    @location(0) pos: vec2<f32>,
    @location(1) extrude: vec2<f32>,
    @location(2) alpha: f32,
    @location(3) lo: vec3<f32>,
    @location(4) hi: vec3<f32>,
) -> FillOut {
    var d = to_device(pos);
    let el = length(extrude);
    if (el > 0.0) {
        let lin = vec2<f32>(
            u.matrix_x.x * extrude.x + u.matrix_x.y * extrude.y,
            u.matrix_y.x * extrude.x + u.matrix_y.y * extrude.y,
        );
        let ll = length(lin);
        if (ll > 1e-12) { d = d + lin / ll * el; }
    }
    var out: FillOut;
    out.pos = ndc(d);
    out.alpha = alpha;
    out.lo = lo;
    out.hi = hi;
    return out;
}

@fragment
fn fs_fill(in: FillOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy;
    if (clipped(p) || in.alpha <= 0.0) { discard; }
    let local = local_of_device(p);
    let cov = in.alpha * line_cov(in.lo, local) * line_cov(in.hi, local);
    if (cov <= 0.0) { discard; }
    return shade(paint_color(local), cov);
}

// ------------------------------------------------------------- points

struct PointOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) center: vec2<f32>,
    @location(1) @interpolate(flat) radius: f32,
    @location(2) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn vs_points(
    @builtin(vertex_index) vi: u32,
    @location(0) center: vec2<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
) -> PointOut {
    var out: PointOut;
    out.center = to_device(center);
    out.radius = radius * u.scale_factor;
    out.color = color;
    out.pos = ndc(out.center + corner(vi) * (out.radius + 1.5));
    return out;
}

@fragment
fn fs_points(in: PointOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy;
    if (clipped(p)) { discard; }
    let q = abs(p - in.center);
    let r = in.radius;
    let shape = u32(u.paint.w);
    var d = length(p - in.center) - r;
    if (shape == 1u) { d = box2(q.x - r, q.y - r); }
    if (shape == 2u) { d = (q.x + q.y - r) * 0.70710678; }
    let cov = coverage(d);
    if (cov <= 0.0) { discard; }
    return shade(in.color, cov);
}

// ---------------------------------------------------------- rectangles

struct RectOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
};

@vertex
fn vs_rects(
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) radius: f32,
) -> RectOut {
    // Margin of 1.5 screen px on each local axis.
    let sx = length(vec2<f32>(u.matrix_x.x, u.matrix_y.x)) * u.scale_factor;
    let sy = length(vec2<f32>(u.matrix_x.y, u.matrix_y.y)) * u.scale_factor;
    let m = vec2<f32>(1.5 / max(sx, 1e-6), 1.5 / max(sy, 1e-6));
    let c = corner(vi) * 0.5 + vec2<f32>(0.5);
    let lo = rect.xy - m;
    let hi = rect.xy + rect.zw + m;
    let local = lo + (hi - lo) * c;
    var out: RectOut;
    out.pos = ndc(to_device(local));
    out.local = local;
    out.rect = rect;
    out.color = color;
    out.radius = radius;
    return out;
}

@fragment
fn fs_rects(in: RectOut) -> @location(0) vec4<f32> {
    let h = in.rect.zw * 0.5;
    let r = clamp(in.radius, 0.0, max(min(h.x, h.y), 0.0));
    let q = abs(in.local - in.rect.xy - h) - h + vec2<f32>(r);
    let d_local = box2(q.x, q.y) - r;
    let g = length(vec2<f32>(dpdx(d_local), dpdy(d_local)));
    let p = in.pos.xy;
    if (clipped(p) || in.rect.z <= 0.0 || in.rect.w <= 0.0) { discard; }
    let cov = coverage(d_local / max(g, 1e-6));
    if (cov <= 0.0) { discard; }
    return shade(in.color, cov);
}

// ------------------------------------------------- triangles with colors

struct MeshOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_mesh(@location(0) at: vec2<f32>, @location(1) color: vec4<f32>) -> MeshOut {
    var out: MeshOut;
    out.pos = ndc(to_device(at));
    out.color = color;
    return out;
}

@fragment
fn fs_mesh(in: MeshOut) -> @location(0) vec4<f32> {
    if (clipped(in.pos.xy)) { discard; }
    return shade(in.color, 1.0);
}

// ------------------------------------------------------------ segments

struct SegOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) ab: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn vs_segments(
    @builtin(vertex_index) vi: u32,
    @location(0) ab: vec4<f32>,
    @location(1) color: vec4<f32>,
) -> SegOut {
    let a = to_device(ab.xy);
    let b = to_device(ab.zw);
    let ext = u.stroke.x * 1.5 + 2.0;
    var dir = b - a;
    let len = length(dir);
    if (len < 1e-6) { dir = vec2<f32>(1.0, 0.0); } else { dir = dir / len; }
    let nrm = vec2<f32>(-dir.y, dir.x);
    let c = corner(vi);
    var along = a - dir * ext;
    if (c.x > 0.0) { along = b + dir * ext; }
    var out: SegOut;
    out.pos = ndc(along + nrm * ext * c.y);
    out.ab = vec4<f32>(a, b);
    out.color = color;
    return out;
}

@fragment
fn fs_segments(in: SegOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy;
    if (clipped(p)) { discard; }
    let cov = coverage(seg_sdf(p, in.ab.xy, in.ab.zw, 0.0, 0.0, true, true));
    if (cov <= 0.0) { discard; }
    return shade(in.color, cov);
}
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fill,
    Stroke,
    Points,
    Rects,
    Segments,
    Mesh,
}

/// An item of the scene in the buffer: ranges `(start byte, number of instances or
/// vertices)`, the fixed parameters and the local clip.
#[derive(Debug)]
struct GpuDraw {
    kind: Kind,
    ranges: Vec<(u64, u32)>,
    params: VectorParams,
    /// Width in dp (stroke/segments): the half width in px is per frame.
    width: f32,
    clip: Option<LayoutRect>,
}

#[derive(Debug)]
struct GpuScene {
    generation: u64,
    scene: Weak<VectorScene>,
    buffer: Option<TrackedBuffer>,
    bytes: u64,
    draws: Vec<GpuDraw>,
    last_frame: u64,
}

/// Work of the vector scenes in one encoding.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VectorWork {
    pub commands: usize,
    pub draws: usize,
    pub instances: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
}

/// Draws [`crate::PaintCommand::Vector`].
#[derive(Debug)]
pub struct VectorRenderer {
    memory: GpuMemoryTracker,
    pipelines: [wgpu::RenderPipeline; 5],
    /// CanvasGPU: the same pipelines for the effect layers
    /// (`Rgba8Unorm`, sRGB bytes), created on first use.
    byte_pipelines: Option<[wgpu::RenderPipeline; 5]>,
    /// Triangles with colors, for the target and for the effect layers; made
    /// by the first scene that has some.
    mesh_pipelines: [Option<wgpu::RenderPipeline>; 2],
    target_format: wgpu::TextureFormat,
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// CanvasGPU: layers, filters, images and AA clips.
    effects: Option<effects::Effects>,
    uniform_layout: wgpu::BindGroupLayout,
    uniforms: Option<(TrackedBuffer, wgpu::BindGroup, u64)>,
    scenes: HashMap<u64, GpuScene>,
    frame: u64,
    slots: u64,
    work: VectorWork,
    timing: PipelineTiming,
}

const INITIAL_SLOTS: u64 = 16;
/// Bytes of a stroke vertex (`x, y, s`).
const STROKE_STRIDE: u64 = 12;

fn pack_color(c: iron_engine_core::scene::CanvasColor) -> u32 {
    u32::from_le_bytes([c.r, c.g, c.b, c.a])
}

fn color4(c: iron_engine_core::scene::CanvasColor) -> [f32; 4] {
    [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0)
}

impl VectorRenderer {
    /// Creates the vector renderer for `format`, reporting the buffers to `memory`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        crate::note_lazy_renderer("vector");
        Self::create(device, format, memory)
    }

    /// Compiles the shaders of this renderer on `device` and drops it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn warm(device: &wgpu::Device) {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        drop(Self::create(device, format, GpuMemoryTracker::default()));
    }

    fn create(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        let shader_started = crate::HostInstant::now();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Vector Shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(VECTOR_SHADER_WGSL)),
        });
        let shader_ms = elapsed_ms(shader_started);
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Vector Uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<VectorUniforms>() as u64
                    ),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Vector Pipeline Layout"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let pipeline_started = crate::HostInstant::now();
        let pipelines = build_pipelines(device, &shader, &layout, format);
        Self {
            memory,
            pipelines,
            target_format: format,
            byte_pipelines: None,
            mesh_pipelines: [None, None],
            shader,
            layout,
            effects: None,
            uniform_layout,
            uniforms: None,
            scenes: HashMap::new(),
            frame: 0,
            slots: 0,
            work: VectorWork::default(),
            timing: PipelineTiming {
                name: "vector",
                shader_ms,
                pipeline_ms: elapsed_ms(pipeline_started),
            },
        }
    }
}

/// The pipeline for triangles with colors.
fn mesh_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4];
    let buffers = [Some(wgpu::VertexBufferLayout {
        array_stride: 12,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    })];
    let entries = ["Vector Mesh", "vs_mesh", "fs_mesh"];
    vector_pipeline(device, shader, layout, format, entries, &buffers)
}

fn vector_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    [label, vs, fs]: [&str; 3],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: crate::cache_for_new_pipeline(device).as_ref(),
    })
}

/// The five vector pipelines for `format`.
fn build_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 5] {
    {
        let instance = wgpu::VertexStepMode::Instance;
        // The same buffer in four slots offset by one vertex: instance
        // i reads vertices i, i+1, i+2 and i+3 (stride of one vertex).
        let s0 = wgpu::vertex_attr_array![0 => Float32x3];
        let s1 = wgpu::vertex_attr_array![1 => Float32x3];
        let s2 = wgpu::vertex_attr_array![2 => Float32x3];
        let s3 = wgpu::vertex_attr_array![3 => Float32x3];
        let slot = |attributes| wgpu::VertexBufferLayout {
            array_stride: STROKE_STRIDE,
            step_mode: instance,
            attributes,
        };
        let stroke = [
            Some(slot(&s0)),
            Some(slot(&s1)),
            Some(slot(&s2)),
            Some(slot(&s3)),
        ];
        let fill_attrs = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32x3, 4 => Float32x3
        ];
        let fill = [Some(wgpu::VertexBufferLayout {
            array_stride: 44,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &fill_attrs,
        })];
        let point_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Unorm8x4];
        let points = [Some(wgpu::VertexBufferLayout {
            array_stride: 16,
            step_mode: instance,
            attributes: &point_attrs,
        })];
        let rect_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4, 2 => Float32];
        let rects = [Some(wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: instance,
            attributes: &rect_attrs,
        })];
        let seg_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4];
        let segs = [Some(wgpu::VertexBufferLayout {
            array_stride: 20,
            step_mode: instance,
            attributes: &seg_attrs,
        })];
        type Spec<'a> = (
            [&'static str; 3],
            &'a [Option<wgpu::VertexBufferLayout<'a>>],
        );
        let specs: [Spec<'_>; 5] = [
            (["Vector Fill", "vs_fill", "fs_fill"], &fill),
            (["Vector Stroke", "vs_stroke", "fs_stroke"], &stroke),
            (["Vector Points", "vs_points", "fs_points"], &points),
            (["Vector Rects", "vs_rects", "fs_rects"], &rects),
            (["Vector Segments", "vs_segments", "fs_segments"], &segs),
        ];
        let make = |(entries, buffers): &Spec<'_>| {
            vector_pipeline(device, shader, layout, format, *entries, buffers)
        };
        // Each pipeline has shaders of its own, and where nothing keeps
        // them between runs (Direct3D 12) compiling them is the whole cost:
        // the five compile at the same time, with the caller waiting.
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(built) = iron_engine_core::core::conductor::compute::par_map(&specs, 1, make) {
            if let Ok(pipelines) = <[wgpu::RenderPipeline; 5]>::try_from(built) {
                return pipelines;
            }
        }
        specs.each_ref().map(make)
    }
}

impl VectorRenderer {
    /// Pipeline creation times of this renderer.
    pub fn creation_timing(&self) -> PipelineTiming {
        self.timing
    }

    /// Starts an encoding of at most `draws` items: drops the scenes that
    /// disappeared and grows the uniform (power of two, never mid-frame).
    pub(crate) fn begin_frame(&mut self, device: &wgpu::Device, draws: u64) {
        self.slots = 0;
        self.work = VectorWork::default();
        self.frame += 1;
        let frame = self.frame;
        self.scenes
            .retain(|_, s| s.scene.strong_count() > 0 || s.last_frame + 2 >= frame);
        if let Some(fx) = &mut self.effects {
            let scenes = &self.scenes;
            fx.begin_frame(|id| scenes.contains_key(&id));
        }
        if draws == 0 || self.uniforms.as_ref().is_some_and(|u| u.2 >= draws) {
            return;
        }
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let size = std::mem::size_of::<VectorUniforms>() as u64;
        let stride = size.div_ceil(alignment) * alignment;
        let capacity = draws.next_power_of_two().max(INITIAL_SLOTS);
        if capacity * stride > device.limits().max_buffer_size {
            self.uniforms = None;
            return;
        }
        let buffer = self.memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Vector Uniforms"),
                size: capacity * stride,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Vector Uniforms"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size),
                }),
            }],
        });
        self.uniforms = Some((buffer, bind, capacity));
    }

    /// Drops effect-pool textures no scene holds now.
    pub(crate) fn release_free_effect_textures(&mut self) {
        if let Some(fx) = &mut self.effects {
            fx.release_free();
        }
    }
    pub(crate) fn work(&self) -> VectorWork {
        self.work
    }

    /// Retained scenes and the bytes of the buffers.
    pub fn live_scenes(&self) -> (usize, u64) {
        (
            self.scenes.len(),
            self.scenes.values().map(|s| s.bytes).sum(),
        )
    }

    /// Builds the data and parameters of each item of `scene`.
    fn build(scene: &VectorScene) -> (Vec<u32>, Vec<GpuDraw>) {
        let mut data: Vec<u32> = Vec::new();
        let mut draws = Vec::with_capacity(scene.draws().len());
        let f = |v: f32| v.to_bits();
        for d in scene.draws() {
            let mut params = VectorParams::zeroed_params();
            let mut width = 0.0;
            let mut ranges = Vec::new();
            let start = |data: &Vec<u32>| (data.len() * 4) as u64;
            let kind = match &d.item {
                VectorItem::Fill { path, paint } | VectorItem::FillEvenOdd { path, paint } => {
                    set_paint(&mut params, paint);
                    let even_odd = matches!(d.item, VectorItem::FillEvenOdd { .. });
                    let verts = tessellate_fill_rule(path, even_odd);
                    let at = start(&data);
                    for v in &verts {
                        data.extend_from_slice(&[
                            f(v.pos[0]),
                            f(v.pos[1]),
                            f(v.extrude[0]),
                            f(v.extrude[1]),
                            f(v.alpha),
                            f(v.lo[0]),
                            f(v.lo[1]),
                            f(v.lo[2]),
                            f(v.hi[0]),
                            f(v.hi[1]),
                            f(v.hi[2]),
                        ]);
                    }
                    ranges.push((at, verts.len() as u32));
                    Kind::Fill
                }
                VectorItem::Stroke { path, style, paint } => {
                    set_paint(&mut params, paint);
                    width = style.width;
                    params.stroke = [
                        0.0,
                        style.cap.code() as f32,
                        style.join.code() as f32,
                        style.miter(),
                    ];
                    if let Some(dash) = style.dash_pattern() {
                        params.dash_info = [dash.len as f32, dash.total, dash.offset, 0.0];
                        for (i, v) in dash.pattern.iter().enumerate() {
                            params.dash[i / 4][i % 4] = *v;
                        }
                    }
                    for run in stroke_runs(path) {
                        let at = start(&data);
                        for v in &run {
                            data.extend_from_slice(&[f(v[0]), f(v[1]), f(v[2])]);
                        }
                        ranges.push((at, run.len().saturating_sub(3) as u32));
                    }
                    Kind::Stroke
                }
                VectorItem::Points { shape, points } => {
                    params.paint[3] = shape.code() as f32;
                    let at = start(&data);
                    for p in points {
                        data.extend_from_slice(&[f(p.x), f(p.y), f(p.radius), pack_color(p.color)]);
                    }
                    ranges.push((at, points.len() as u32));
                    Kind::Points
                }
                VectorItem::Rects { rects } => {
                    let at = start(&data);
                    for r in rects {
                        let [x, y, w, h] = r.rect.to_array();
                        data.extend_from_slice(&[
                            f(x),
                            f(y),
                            f(w),
                            f(h),
                            pack_color(r.color),
                            f(r.radius),
                        ]);
                    }
                    ranges.push((at, rects.len() as u32));
                    Kind::Rects
                }
                VectorItem::Segments {
                    width: w,
                    cap,
                    segments,
                } => {
                    width = *w;
                    params.stroke = [0.0, cap.code() as f32, 0.0, 4.0];
                    let at = start(&data);
                    for g in segments {
                        data.extend_from_slice(&[
                            f(g.a.0),
                            f(g.a.1),
                            f(g.b.0),
                            f(g.b.1),
                            pack_color(g.color),
                        ]);
                    }
                    ranges.push((at, segments.len() as u32));
                    Kind::Segments
                }
                VectorItem::Mesh { vertices } => {
                    let at = start(&data);
                    for v in vertices {
                        data.extend_from_slice(&[f(v.x), f(v.y), pack_color(v.color)]);
                    }
                    ranges.push((at, (vertices.len() / 3 * 3) as u32));
                    Kind::Mesh
                }
                // CanvasGPU: white coverage of the clip with AA and of the pattern
                // (the effects path draws into a separate mask).
                VectorItem::PushClip { path, even_odd }
                | VectorItem::FillPattern { path, even_odd, .. } => {
                    set_paint(&mut params, &WHITE);
                    let verts = tessellate_fill_rule(path, *even_odd);
                    let at = start(&data);
                    for v in &verts {
                        data.extend_from_slice(&[
                            f(v.pos[0]),
                            f(v.pos[1]),
                            f(v.extrude[0]),
                            f(v.extrude[1]),
                            f(v.alpha),
                            f(v.lo[0]),
                            f(v.lo[1]),
                            f(v.lo[2]),
                            f(v.hi[0]),
                            f(v.hi[1]),
                            f(v.hi[2]),
                        ]);
                    }
                    ranges.push((at, verts.len() as u32));
                    Kind::Fill
                }
                VectorItem::StrokePattern { path, style, .. } => {
                    set_paint(&mut params, &WHITE);
                    width = style.width;
                    params.stroke = [
                        0.0,
                        style.cap.code() as f32,
                        style.join.code() as f32,
                        style.miter(),
                    ];
                    if let Some(dash) = style.dash_pattern() {
                        params.dash_info = [dash.len as f32, dash.total, dash.offset, 0.0];
                        for (i, v) in dash.pattern.iter().enumerate() {
                            params.dash[i / 4][i % 4] = *v;
                        }
                    }
                    for run in stroke_runs(path) {
                        let at = start(&data);
                        for v in &run {
                            data.extend_from_slice(&[f(v[0]), f(v[1]), f(v[2])]);
                        }
                        ranges.push((at, run.len().saturating_sub(3) as u32));
                    }
                    Kind::Stroke
                }
                VectorItem::PushLayer(_)
                | VectorItem::PopLayer
                | VectorItem::PopClip
                | VectorItem::Image(_) => Kind::Fill,
            };
            if let Some(path) = &d.clip_path {
                let poly = clip_polygon(path);
                params.poly_info = [poly.len().min(MAX_CLIP_POINTS) as f32, 0.0, 0.0, 0.0];
                for (i, p) in poly.iter().take(MAX_CLIP_POINTS).enumerate() {
                    let slot = &mut params.poly[i / 2];
                    slot[(i % 2) * 2] = p[0];
                    slot[(i % 2) * 2 + 1] = p[1];
                }
            }
            ranges.retain(|r| r.1 > 0);
            draws.push(GpuDraw {
                kind,
                ranges,
                params,
                width,
                clip: d.clip,
            });
        }
        (data, draws)
    }

    /// Brings the GPU copy of `handle` up to date (re-uploads only if the generation changed).
    fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        handle: &iron_engine_core::scene::VectorHandle,
    ) -> bool {
        let frame = self.frame;
        if let Some(s) = self.scenes.get_mut(&handle.id()) {
            s.last_frame = frame;
            if s.generation == handle.generation() {
                s.scene = handle.downgrade();
                return true;
            }
        }
        let (data, draws) = Self::build(handle.scene());
        let bytes = (data.len() * 4) as u64;
        if bytes > device.limits().max_buffer_size {
            return false;
        }
        let entry = self.scenes.entry(handle.id()).or_insert_with(|| GpuScene {
            generation: 0,
            scene: handle.downgrade(),
            buffer: None,
            bytes: 0,
            draws: Vec::new(),
            last_frame: frame,
        });
        if bytes > 0 {
            let fits = entry.buffer.as_ref().is_some_and(|b| b.size() >= bytes);
            if !fits {
                let size = bytes.next_power_of_two().max(256);
                entry.buffer = Some(self.memory.create_buffer(
                    device,
                    &wgpu::BufferDescriptor {
                        label: Some("Vector Geometry"),
                        size,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    },
                ));
                entry.bytes = size;
            }
            if let Some(buffer) = &entry.buffer {
                queue.write_buffer(buffer, 0, bytemuck::cast_slice(&data));
            }
        }
        entry.generation = handle.generation();
        entry.scene = handle.downgrade();
        entry.draws = draws;
        entry.last_frame = frame;
        self.work.uploads += 1;
        self.work.upload_bytes += bytes;
        true
    }

    /// Encodes a [`crate::PaintCommand::Vector`]
    /// (one pass) with the matrix and clips of the flattened operation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        frame: ([u32; 2], f32),
        matrix: Affine2,
        clips: &[TransformClip],
        command: &crate::PaintCommand,
        scissor: [u32; 4],
    ) -> bool {
        let crate::PaintCommand::Vector {
            scene,
            transform,
            clip,
            opacity,
        } = command
        else {
            return false;
        };
        let (size, scale) = frame;
        if !opacity.is_finite()
            || *opacity <= 0.0
            || !transform.0.iter().all(|v| v.is_finite())
            || !clip.to_array().iter().all(|v| v.is_finite())
            || command.vector_area().is_empty()
        {
            return false;
        }
        let local = transform.then(matrix);
        if local.inverse().is_none() {
            return false;
        }
        if !self.sync(device, queue, scene) {
            return false;
        }
        if scene.scene().has_effects() {
            return self.draw_effects(
                device,
                queue,
                encoder,
                view,
                frame,
                matrix,
                clips,
                (scene, *transform, *clip, *opacity),
                scissor,
            );
        }
        // Scene stack + command clip + scene area.
        let mut base: Vec<TransformClip> = clips.to_vec();
        base.push(TransformClip {
            rect: *clip,
            transform: matrix,
        });
        base.push(TransformClip {
            rect: scene.scene().bounds(),
            transform: local,
        });
        let all: Vec<usize> = (0..scene.scene().draws().len()).collect();
        let drew = self.encode_run(
            device,
            queue,
            encoder,
            RunTarget {
                view,
                size,
                scale,
                scissor,
                bytes: false,
            },
            local,
            &base,
            scene.id(),
            &all,
            *opacity,
        );
        if drew {
            self.work.commands += 1;
        }
        drew
    }

    /// Encodes (one pass) the items `indices` of scene `scene_id` into
    /// `target`, with the matrix `local` (local dp → target dp) and the clips
    /// `base`.
    #[allow(clippy::too_many_arguments)]
    fn encode_run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: RunTarget<'_>,
        local: Affine2,
        base: &[TransformClip],
        scene_id: u64,
        indices: &[usize],
        opacity: f32,
    ) -> bool {
        let RunTarget {
            view,
            size,
            scale,
            scissor,
            bytes,
        } = target;
        let Some(inverse) = local.inverse() else {
            return false;
        };
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let usize_ = std::mem::size_of::<VectorUniforms>() as u64;
        let stride = usize_.div_ceil(alignment) * alignment;
        let Some((ubuf, ubind, capacity)) = &self.uniforms else {
            return false;
        };
        let Some(gpu) = self.scenes.get(&scene_id) else {
            return false;
        };
        let mut drawn = indices.iter().filter_map(|i| gpu.draws.get(*i));
        let [on_screen, in_layer] = &mut self.mesh_pipelines;
        let mesh = if bytes { in_layer } else { on_screen };
        if mesh.is_none() && drawn.any(|d| d.kind == Kind::Mesh) {
            let format = if bytes {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                self.target_format
            };
            *mesh = Some(mesh_pipeline(device, &self.shader, &self.layout, format));
        }
        let Some(vbuf) = &gpu.buffer else {
            return false;
        };
        let pipelines = if bytes {
            match &self.byte_pipelines {
                Some(p) => p,
                None => return false,
            }
        } else {
            &self.pipelines
        };
        let [ia, ib, ic, id, ix, iy] = inverse.0;
        let mut planned: Vec<(usize, u64)> = Vec::new();
        for &index in indices {
            let Some(d) = gpu.draws.get(index) else {
                continue;
            };
            if d.ranges.is_empty() || self.slots >= *capacity {
                continue;
            }
            let mut all = base.to_vec();
            if let Some(r) = d.clip {
                all.push(TransformClip {
                    rect: r,
                    transform: local,
                });
            }
            if all.len() > 32 {
                continue;
            }
            let mut params = d.params;
            params.inverse_x = [ia, ic, ix, 0.0];
            params.inverse_y = [ib, id, iy, 0.0];
            params.paint[2] = opacity.min(1.0);
            if matches!(d.kind, Kind::Stroke | Kind::Segments) {
                params.stroke[0] =
                    iron_engine_core::scene::StrokeStyle::new(d.width).half_width_px(scale);
                if params.stroke[0] <= 0.0 {
                    continue;
                }
            }
            let mut scene = PrimitiveUniforms::for_scene(size[0], size[1], scale, local, &all);
            scene._pad = if bytes { 1.0 } else { 0.0 };
            let value = VectorUniforms { scene, params };
            let offset = self.slots * stride;
            queue.write_buffer(ubuf, offset, bytemuck::bytes_of(&value));
            self.slots += 1;
            planned.push((index, offset));
        }
        if planned.is_empty() {
            return false;
        }
        ubuf.track(encoder);
        vbuf.track(encoder);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Vector scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = scissor;
        pass.set_scissor_rect(x, y, w, h);
        let mut bound: Option<Kind> = None;
        for (index, offset) in planned {
            let Some(d) = gpu.draws.get(index) else {
                continue;
            };
            if bound != Some(d.kind) {
                let p = match d.kind {
                    Kind::Fill => pipelines.first(),
                    Kind::Stroke => pipelines.get(1),
                    Kind::Points => pipelines.get(2),
                    Kind::Rects => pipelines.get(3),
                    Kind::Segments => pipelines.get(4),
                    Kind::Mesh => mesh.as_ref(),
                };
                let Some(p) = p else { continue };
                pass.set_pipeline(p);
                bound = Some(d.kind);
            }
            pass.set_bind_group(0, ubind, &[offset as u32]);
            for &(at, count) in &d.ranges {
                if d.kind == Kind::Stroke {
                    for k in 0..4u32 {
                        pass.set_vertex_buffer(k, vbuf.slice(at + u64::from(k) * STROKE_STRIDE..));
                    }
                } else {
                    pass.set_vertex_buffer(0, vbuf.slice(at..));
                }
                match d.kind {
                    Kind::Fill | Kind::Mesh => pass.draw(0..count, 0..1),
                    _ => pass.draw(0..6, 0..count),
                }
                self.work.instances += u64::from(count);
            }
            self.work.draws += 1;
        }
        true
    }
}

/// Target of [`VectorRenderer::encode_run`].
struct RunTarget<'a> {
    view: &'a wgpu::TextureView,
    size: [u32; 2],
    scale: f32,
    scissor: [u32; 4],
    /// Effect layer in sRGB bytes (`Rgba8Unorm`, own pipelines).
    bytes: bool,
}

impl VectorParams {
    fn zeroed_params() -> Self {
        let mut p: Self = bytemuck::Zeroable::zeroed();
        p.paint = [0.0, 1.0, 1.0, 0.0];
        p.stroke = [0.0, 0.0, 0.0, 4.0];
        p
    }
}

const WHITE: VectorPaint = VectorPaint::Solid(iron_engine_core::scene::CanvasColor::rgba(
    255, 255, 255, 255,
));

fn set_paint(params: &mut VectorParams, paint: &VectorPaint) {
    let stops = paint.stops();
    params.paint[0] = paint.code() as f32;
    params.paint[1] = stops.len().min(MAX_STOPS) as f32;
    params.paint_geo = paint.geometry();
    for (i, s) in stops.iter().take(MAX_STOPS).enumerate() {
        params.stop_offsets[i / 4][i % 4] = s.offset;
        params.stop_colors[i] = color4(s.color);
    }
}

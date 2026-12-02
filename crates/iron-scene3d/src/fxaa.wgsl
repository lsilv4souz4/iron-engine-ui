// iron-scene3d FXAA: fast approximate anti-aliasing as a post-process.
// Finds edges by luma contrast and blends along them (the classic
// two-tap/four-tap FXAA by Timothy Lottes).

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle covering the screen.
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

// Perceived brightness of a linear color.
fn luma(c: vec4<f32>) -> f32 {
    return sqrt(dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114)));
}

fn tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src, smp, uv, 0.0);
}

@fragment
fn fs_fxaa(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(src));
    let m = tap(in.uv);
    let l_m = luma(m);
    let l_nw = luma(tap(in.uv + vec2<f32>(-1.0, -1.0) * texel));
    let l_ne = luma(tap(in.uv + vec2<f32>(1.0, -1.0) * texel));
    let l_sw = luma(tap(in.uv + vec2<f32>(-1.0, 1.0) * texel));
    let l_se = luma(tap(in.uv + vec2<f32>(1.0, 1.0) * texel));
    let l_min = min(l_m, min(min(l_nw, l_ne), min(l_sw, l_se)));
    let l_max = max(l_m, max(max(l_nw, l_ne), max(l_sw, l_se)));
    // Low contrast: not an edge.
    if (l_max - l_min < max(0.0312, l_max * 0.125)) {
        return m;
    }
    var dir = vec2<f32>(-((l_nw + l_ne) - (l_sw + l_se)), (l_nw + l_sw) - (l_ne + l_se));
    let reduce = max((l_nw + l_ne + l_sw + l_se) * 0.03125, 1.0 / 128.0);
    let scale = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * scale, vec2<f32>(-8.0), vec2<f32>(8.0)) * texel;
    let a = 0.5 * (tap(in.uv + dir * (1.0 / 3.0 - 0.5)) + tap(in.uv + dir * (2.0 / 3.0 - 0.5)));
    let b = a * 0.5 + 0.25 * (tap(in.uv - dir * 0.5) + tap(in.uv + dir * 0.5));
    let l_b = luma(b);
    if (l_b < l_min || l_b > l_max) {
        return a;
    }
    return b;
}

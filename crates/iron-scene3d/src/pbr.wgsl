// iron-scene3d PBR (glTF metallic-roughness), forward, one pass.
//
// Group 0: frame (camera + lights). Group 1: per-draw storage (model
// matrices), indexed by the instance index so one bind group serves every
// draw. Group 2: the material (factors, five textures, five samplers).

struct Frame {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,          // xyz = camera position
    ambient: vec4<f32>,      // rgb = ambient radiance (linear), a unused
    counts: vec4<u32>,       // x = light count
    exposure: vec4<f32>,     // x = exposure, y = tone map (0 none, 1 neutral)
    light_view_proj: mat4x4<f32>,
    shadow: vec4<f32>,       // x = on, y = normal offset, z = shadowed light index
    env_top: vec4<f32>,      // rgb sky up, w = intensity (0: no sky)
    env_horizon: vec4<f32>,
    env_bottom: vec4<f32>,
};

struct Light {
    // kind: 0 directional, 1 point, 2 spot.
    position_kind: vec4<f32>,   // xyz position (world), w kind
    direction_range: vec4<f32>, // xyz direction the light points to, w range (0 = infinite)
    color_intensity: vec4<f32>, // rgb linear color, a intensity
    cone: vec4<f32>,            // x cos(inner), y cos(outer)
};

struct Draw {
    model: mat4x4<f32>,
    normal: mat4x4<f32>,  // inverse transpose of model (upper 3x3 used)
    tint: vec4<f32>,      // rgb added to the lit color (highlight)
    skin: vec4<u32>,      // x = first joint matrix of a skinned draw, z = 1 with uv1
};

struct Material {
    base_color: vec4<f32>,  // linear, straight alpha
    emissive: vec4<f32>,    // rgb linear, w = 1 with a normal map
    params: vec4<f32>,      // x metallic, y roughness, z alpha cutoff, w normal scale
    params2: vec4<f32>,     // x occlusion strength, y = 1 when opaque, z = uv1 slot bits
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> lights: array<Light>;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
@group(0) @binding(3) var shadow_smp: sampler_comparison;
@group(1) @binding(0) var<storage, read> draws: array<Draw>;
@group(1) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;
@group(2) @binding(0) var<uniform> mat: Material;
@group(2) @binding(1) var base_tex: texture_2d<f32>;
@group(2) @binding(2) var mr_tex: texture_2d<f32>;
@group(2) @binding(3) var normal_tex: texture_2d<f32>;
@group(2) @binding(4) var occlusion_tex: texture_2d<f32>;
@group(2) @binding(5) var emissive_tex: texture_2d<f32>;
@group(2) @binding(6) var base_smp: sampler;
@group(2) @binding(7) var mr_smp: sampler;
@group(2) @binding(8) var normal_smp: sampler;
@group(2) @binding(9) var occlusion_smp: sampler;
@group(2) @binding(10) var emissive_smp: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // The mesh's second texture coordinates (vertex buffer 2); only read
    // when the draw says the mesh has them.
    @location(5) uv1: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) tint: vec3<f32>,
    @location(4) uv1: vec2<f32>,
};

// Set 1 when the mesh has one, else set 0 (glTF: a missing TEXCOORD_1).
fn second_uv(v: VsIn, d: Draw) -> vec2<f32> {
    return select(v.uv, v.uv1, d.skin.z != 0u);
}

// The coordinates texture slot `slot` reads (bit `slot` of params2.z).
fn slot_uv(in: VsOut, slot: u32) -> vec2<f32> {
    let bits = u32(mat.params2.z);
    return select(in.uv, in.uv1, ((bits >> slot) & 1u) != 0u);
}

@vertex
fn vs_main(v: VsIn, @builtin(instance_index) instance: u32) -> VsOut {
    let d = draws[instance];
    let world = d.model * vec4<f32>(v.position, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world = world.xyz;
    out.normal = (d.normal * vec4<f32>(v.normal, 0.0)).xyz;
    out.uv = v.uv;
    out.uv1 = second_uv(v, d);
    out.tint = d.tint.rgb;
    return out;
}

struct SkinIn {
    @location(3) joint: vec4<u32>,
    @location(4) weight: vec4<f32>,
};

// A skinned vertex: the joints' matrices, blended by the weights, place it
// in the world (the draw's model matrix is the identity).
@vertex
fn vs_skinned(v: VsIn, s: SkinIn, @builtin(instance_index) instance: u32) -> VsOut {
    let d = draws[instance];
    let o = d.skin.x;
    let m = joints[o + s.joint.x] * s.weight.x + joints[o + s.joint.y] * s.weight.y
        + joints[o + s.joint.z] * s.weight.z + joints[o + s.joint.w] * s.weight.w;
    let world = m * vec4<f32>(v.position, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world = world.xyz;
    out.normal = (m * vec4<f32>(v.normal, 0.0)).xyz;
    out.uv = v.uv;
    out.uv1 = second_uv(v, d);
    out.tint = d.tint.rgb;
    return out;
}

const PI: f32 = 3.14159265;

fn d_ggx(n_h: f32, a: f32) -> f32 {
    let a2 = a * a;
    let f = n_h * n_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * f * f);
}

fn v_smith(n_v: f32, n_l: f32, a: f32) -> f32 {
    // Height-correlated Smith (the glTF reference form).
    let a2 = a * a;
    let gv = n_l * sqrt(n_v * n_v * (1.0 - a2) + a2);
    let gl = n_v * sqrt(n_l * n_l * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

fn f_schlick(f0: vec3<f32>, v_h: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - v_h, 5.0);
}

// Fraction of light reaching `world` from the shadowed light: 3x3 PCF
// over the shadow map (textureSampleCompareLevel needs no uniform flow).
fn shadow_factor(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = frame.light_view_proj * vec4<f32>(world + n * frame.shadow.y, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0) {
        return 1.0;
    }
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_map));
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            sum = sum + textureSampleCompareLevel(
                shadow_map, shadow_smp, uv + vec2<f32>(f32(x), f32(y)) * texel, ndc.z);
        }
    }
    return sum / 9.0;
}

// The gradient sky in direction `d`.
fn sky(d: vec3<f32>) -> vec3<f32> {
    let y = clamp(d.y, -1.0, 1.0);
    if (y >= 0.0) {
        return mix(frame.env_horizon.rgb, frame.env_top.rgb, sqrt(y));
    }
    return mix(frame.env_horizon.rgb, frame.env_bottom.rgb, sqrt(-y));
}

// Light reaching a surface facing `n` from the whole sky (cosine-weighted
// hemisphere of the gradient, closed form along y).
fn sky_irradiance(n: vec3<f32>) -> vec3<f32> {
    let up = 0.5 * (frame.env_top.rgb + frame.env_horizon.rgb);
    let down = 0.5 * (frame.env_bottom.rgb + frame.env_horizon.rgb);
    return mix(down, up, n.y * 0.5 + 0.5);
}

// Split-sum environment BRDF, analytic fit (Karis, "Physically Based
// Shading on Mobile").
fn env_brdf(f0: vec3<f32>, rough: f32, n_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// Khronos PBR Neutral tone mapper.
fn neutral(c_in: vec3<f32>) -> vec3<f32> {
    let start = 0.8 - 0.04;
    let desat = 0.15;
    let x = min(c_in.r, min(c_in.g, c_in.b));
    var offset = 0.04;
    if (x < 0.08) { offset = x - 6.25 * x * x; }
    var c = c_in - vec3<f32>(offset);
    let peak = max(c.r, max(c.g, c.b));
    if (peak < start) { return c; }
    let d = 1.0 - start;
    let new_peak = 1.0 - d * d / (peak + d - start);
    c = c * (new_peak / peak);
    let g = 1.0 - 1.0 / (desat * (peak - new_peak) + 1.0);
    return mix(c, vec3<f32>(new_peak), g);
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Every texture is sampled first, in uniform control flow.
    let normal_uv = slot_uv(in, 2u);
    let base_s = textureSample(base_tex, base_smp, slot_uv(in, 0u));
    let mr_s = textureSample(mr_tex, mr_smp, slot_uv(in, 1u));
    let normal_s = textureSample(normal_tex, normal_smp, normal_uv);
    let occlusion_s = textureSample(occlusion_tex, occlusion_smp, slot_uv(in, 3u));
    let emissive_s = textureSample(emissive_tex, emissive_smp, slot_uv(in, 4u));
    // Screen-space derivatives for the normal map, also before any branch.
    let dp1 = dpdx(in.world);
    let dp2 = dpdy(in.world);
    let duv1 = dpdx(normal_uv);
    let duv2 = dpdy(normal_uv);

    let m = mat;
    var base = m.base_color * base_s;
    // Mask: cut below the threshold, solid above it.
    let cutoff = m.params.z;
    if (cutoff > 0.0) {
        if (base.a < cutoff) { discard; }
        base.a = 1.0;
    }
    // Opaque: solid whatever the texture's alpha holds.
    if (m.params2.y > 0.5) {
        base.a = 1.0;
    }
    let metallic = clamp(m.params.x * mr_s.b, 0.0, 1.0);
    let rough = clamp(m.params.y * mr_s.g, 0.045, 1.0);
    let a = rough * rough;
    var n = normalize(in.normal);
    if (!front) { n = -n; }
    if (m.emissive.w > 0.5) {
        // Cotangent frame from derivatives (no stored tangents needed).
        let dp2perp = cross(dp2, n);
        let dp1perp = cross(n, dp1);
        let t = dp2perp * duv1.x + dp1perp * duv2.x;
        let b = dp2perp * duv1.y + dp1perp * duv2.y;
        let invmax = inverseSqrt(max(dot(t, t), dot(b, b)) + 1e-20);
        var tn = normal_s.xyz * 2.0 - 1.0;
        tn = vec3<f32>(tn.xy * m.params.w, tn.z);
        // WebGPU's dpdy grows downwards (OpenGL's upwards), which negates
        // both: t is -dP/du and b is -dP/dv. glTF wants T = +dP/du and, as
        // its UVs grow downwards, B = -dP/dv (image up).
        let tbn = mat3x3<f32>(-t * invmax, b * invmax, n);
        n = normalize(tbn * tn);
    }
    let v = normalize(frame.eye.xyz - in.world);
    let n_v = max(dot(n, v), 1e-4);
    let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
    let diffuse = base.rgb * (1.0 - metallic);
    let occlusion = 1.0 + m.params2.x * (occlusion_s.r - 1.0);
    var color = frame.ambient.rgb * diffuse * occlusion + m.emissive.rgb * emissive_s.rgb;
    if (frame.env_top.w > 0.0) {
        // The sky: soft light on the diffuse part, and a reflection that
        // blurs towards the hemisphere average as roughness grows.
        let r = reflect(-v, n);
        let prefiltered = mix(sky(r), sky_irradiance(r), rough);
        let env = diffuse * sky_irradiance(n) + prefiltered * env_brdf(f0, rough, n_v);
        color = color + env * occlusion * frame.env_top.w;
    }
    for (var i = 0u; i < frame.counts.x; i = i + 1u) {
        let li = lights[i];
        let kind = u32(li.position_kind.w);
        var l: vec3<f32>;
        var atten = 1.0;
        if (kind == 0u) {
            l = -normalize(li.direction_range.xyz);
        } else {
            let to = li.position_kind.xyz - in.world;
            let dist = length(to);
            l = to / max(dist, 1e-5);
            // glTF KHR_lights_punctual falloff.
            atten = 1.0 / max(dist * dist, 1e-4);
            let range = li.direction_range.w;
            if (range > 0.0) {
                let r = dist / range;
                atten = atten * clamp(1.0 - r * r * r * r, 0.0, 1.0);
            }
            if (kind == 2u) {
                let cd = dot(normalize(li.direction_range.xyz), -l);
                let t = clamp((cd - li.cone.y) / max(li.cone.x - li.cone.y, 1e-4), 0.0, 1.0);
                atten = atten * t * t;
            }
        }
        let n_l = max(dot(n, l), 0.0);
        if (n_l <= 0.0) { continue; }
        if (frame.shadow.x > 0.5 && i == u32(frame.shadow.z)) {
            atten = atten * shadow_factor(in.world, normalize(in.normal));
        }
        let h = normalize(l + v);
        let n_h = max(dot(n, h), 0.0);
        let v_h = max(dot(v, h), 0.0);
        let f = f_schlick(f0, v_h);
        let spec = f * d_ggx(n_h, a) * v_smith(n_v, n_l, a);
        let kd = (vec3<f32>(1.0) - f) * diffuse / PI;
        color = color + (kd + spec) * li.color_intensity.rgb * li.color_intensity.a * n_l * atten;
    }
    color = color + in.tint;
    color = color * frame.exposure.x;
    if (frame.exposure.y > 0.5) { color = neutral(color); }
    // Premultiplied output for the UI compositor.
    return vec4<f32>(color * base.a, base.a);
}

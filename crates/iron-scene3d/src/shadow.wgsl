// iron-scene3d shadow map: depth only, seen from the light.

struct LightCam {
    view_proj: mat4x4<f32>,
};

struct Draw {
    model: mat4x4<f32>,
    normal: mat4x4<f32>,
    tint: vec4<f32>,
    skin: vec4<u32>,
};

@group(0) @binding(0) var<uniform> light: LightCam;
@group(1) @binding(0) var<storage, read> draws: array<Draw>;
@group(1) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;

@vertex
fn vs_shadow(@location(0) position: vec3<f32>, @builtin(instance_index) instance: u32) -> @builtin(position) vec4<f32> {
    return light.view_proj * draws[instance].model * vec4<f32>(position, 1.0);
}

@vertex
fn vs_shadow_skinned(
    @location(0) position: vec3<f32>,
    @location(3) joint: vec4<u32>,
    @location(4) weight: vec4<f32>,
    @builtin(instance_index) instance: u32,
) -> @builtin(position) vec4<f32> {
    let o = draws[instance].skin.x;
    let m = joints[o + joint.x] * weight.x + joints[o + joint.y] * weight.y
        + joints[o + joint.z] * weight.z + joints[o + joint.w] * weight.w;
    return light.view_proj * m * vec4<f32>(position, 1.0);
}

// Alpha-masked casters: the holes a MASK material cuts let the light
// through. The material is the main pass's (group 2), only its base color
// and cutoff are read.
struct Material {
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    params: vec4<f32>,      // z = alpha cutoff
    params2: vec4<f32>,     // z bit 0 = the base color reads uv1
};

@group(2) @binding(0) var<uniform> mat: Material;
@group(2) @binding(1) var base_tex: texture_2d<f32>;
@group(2) @binding(6) var base_smp: sampler;

struct MaskedOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // Set 1 when the mesh has one (draw skin.z), else set 0.
    @location(1) uv1: vec2<f32>,
};

@vertex
fn vs_shadow_masked(
    @location(0) position: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(5) uv1: vec2<f32>,
    @builtin(instance_index) instance: u32,
) -> MaskedOut {
    var out: MaskedOut;
    out.clip = light.view_proj * draws[instance].model * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.uv1 = select(uv, uv1, draws[instance].skin.z != 0u);
    return out;
}

@vertex
fn vs_shadow_masked_skinned(
    @location(0) position: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joint: vec4<u32>,
    @location(4) weight: vec4<f32>,
    @location(5) uv1: vec2<f32>,
    @builtin(instance_index) instance: u32,
) -> MaskedOut {
    let o = draws[instance].skin.x;
    let m = joints[o + joint.x] * weight.x + joints[o + joint.y] * weight.y
        + joints[o + joint.z] * weight.z + joints[o + joint.w] * weight.w;
    var out: MaskedOut;
    out.clip = light.view_proj * m * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.uv1 = select(uv, uv1, draws[instance].skin.z != 0u);
    return out;
}

@fragment
fn fs_shadow_masked(in: MaskedOut) {
    let uv = select(in.uv, in.uv1, (u32(mat.params2.z) & 1u) != 0u);
    let alpha = mat.base_color.a * textureSample(base_tex, base_smp, uv).a;
    if (alpha < mat.params.z) {
        discard;
    }
}

// Depth-only caster pass. Transforms local or world-space positions via the
// per-instance model matrix into world space, then light clip space.
struct LightSpace {
    light_view_projection: mat4x4<f32>,
}
@group(0) @binding(0) var<uniform> light_space: LightSpace;
struct BoneMat3x4 {
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
}
@group(0) @binding(1) var<storage, read> skin_palettes: array<BoneMat3x4>;

struct InstanceIn {
    @location(5) model_0: vec4<f32>,
    @location(6) model_1: vec4<f32>,
    @location(7) model_2: vec4<f32>,
    @location(8) model_3: vec4<f32>,
}

struct SkinIn {
    @location(12) joints: vec4<u32>,
    @location(13) weights: vec4<f32>,
}

@vertex fn vs_main(@location(0) position: vec3<f32>, inst: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let world = (model * vec4<f32>(position, 1.0)).xyz;
    return light_space.light_view_projection * vec4<f32>(world, 1.0);
}

@vertex fn vs_skinned(
    @builtin(instance_index) inst_idx: u32,
    @location(0) position: vec3<f32>,
    inst: InstanceIn,
    skin: SkinIn,
) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let base = inst_idx * 64u;
    let b0 = skin_palettes[base + min(skin.joints.x, 63u)];
    let b1 = skin_palettes[base + min(skin.joints.y, 63u)];
    let b2 = skin_palettes[base + min(skin.joints.z, 63u)];
    let b3 = skin_palettes[base + min(skin.joints.w, 63u)];
    let row0 = b0.row0 * skin.weights.x + b1.row0 * skin.weights.y + b2.row0 * skin.weights.z + b3.row0 * skin.weights.w;
    let row1 = b0.row1 * skin.weights.x + b1.row1 * skin.weights.y + b2.row1 * skin.weights.z + b3.row1 * skin.weights.w;
    let row2 = b0.row2 * skin.weights.x + b1.row2 * skin.weights.y + b2.row2 * skin.weights.z + b3.row2 * skin.weights.w;
    let p4 = vec4<f32>(position, 1.0);
    let posed = vec3<f32>(dot(row0, p4), dot(row1, p4), dot(row2, p4));
    let world = (model * vec4<f32>(posed, 1.0)).xyz;
    return light_space.light_view_projection * vec4<f32>(world, 1.0);
}

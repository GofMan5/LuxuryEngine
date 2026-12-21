// Fast cross-bilateral depth-aware upsample from half-resolution SSAO to full resolution.
// Uses projective z-linearization directly from inv_view_projection row 3/4 (2 FMAs per tap,
// zero full mat4 multiplies) with nearest-depth fallback to prevent silhouette bleeding.

struct Lighting {
    view_projection: mat4x4<f32>,
    inv_view_projection: mat4x4<f32>,
    camera_position: vec4<f32>,
    light_direction: vec4<f32>,
    light_color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> lighting: Lighting;
@group(0) @binding(1) var depth_texture: texture_depth_2d;
@group(0) @binding(2) var half_ao_texture: texture_2d<f32>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let p = pos[idx];
    var out: VertexOut;
    out.position = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let full_dim = vec2<i32>(textureDimensions(depth_texture));
    let half_dim = vec2<i32>(textureDimensions(half_ao_texture));
    let full_px = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), full_dim - vec2<i32>(1));
    let d_center = textureLoad(depth_texture, full_px, 0);
    if d_center >= 0.99999 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }

    // For perspective projections, clip.w = 1 / (inv_vp[2].w * d + inv_vp[3].w) (plus ndc xy terms ignored for local delta).
    let cw2 = lighting.inv_view_projection[2].w;
    let cw3 = lighting.inv_view_projection[3].w;
    let z_center = 1.0 / max(abs(cw2 * d_center + cw3), 1e-6);
    let sigma_z = max(0.008, z_center * 0.003);
    let inv_two_sigma_z = 0.5 / (sigma_z * sigma_z);

    let half_f = in.uv * vec2<f32>(half_dim) - vec2<f32>(0.5);
    let base = vec2<i32>(floor(half_f));
    let frac = clamp(half_f - vec2<f32>(base), vec2<f32>(0.0), vec2<f32>(1.0));
    let scale = vec2<f32>(full_dim) / max(vec2<f32>(half_dim), vec2<f32>(1.0));

    var accum = vec4<f32>(0.0);
    var weight_sum = 0.0;
    var best_dz = 1e30;
    var best_ao = vec4<f32>(1.0);

    for (var dy: i32 = 0; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = 0; dx <= 1; dx = dx + 1) {
            let hp = clamp(base + vec2<i32>(dx, dy), vec2<i32>(0), half_dim - vec2<i32>(1));
            let ao = textureLoad(half_ao_texture, hp, 0);
            let rep_full = clamp(
                vec2<i32>((vec2<f32>(hp) + vec2<f32>(0.5)) * scale),
                vec2<i32>(0),
                full_dim - vec2<i32>(1),
            );
            let d_tap = textureLoad(depth_texture, rep_full, 0);
            if d_tap >= 0.99999 {
                continue;
            }
            let z_tap = 1.0 / max(abs(cw2 * d_tap + cw3), 1e-6);
            let dz = abs(z_tap - z_center);
            if dz < best_dz {
                best_dz = dz;
                best_ao = ao;
            }
            let wx = select(1.0 - frac.x, frac.x, dx == 1);
            let wy = select(1.0 - frac.y, frac.y, dy == 1);
            let w_depth = exp(-(dz * dz) * inv_two_sigma_z);
            let w = wx * wy * w_depth;
            accum = accum + ao * w;
            weight_sum = weight_sum + w;
        }
    }

    if weight_sum > 1e-4 {
        return accum / weight_sum;
    }
    return best_ao;
}

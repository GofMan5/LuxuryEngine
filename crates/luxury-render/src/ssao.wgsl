// Crisp single-pass Screen-Space Ambient Occlusion from the 1x Depth32Float prepass.
struct Lighting {
    view_projection: mat4x4<f32>,
    inv_view_projection: mat4x4<f32>,
    camera_position: vec4<f32>,
    light_direction: vec4<f32>,
    light_color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> lighting: Lighting;
@group(0) @binding(1) var depth_texture: texture_depth_2d;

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

fn world_pos_from_uv(uv: vec2<f32>, dim: vec2<i32>) -> vec4<f32> {
    let coord = clamp(vec2<i32>(uv * vec2<f32>(dim)), vec2<i32>(0), dim - vec2<i32>(1));
    let d = textureLoad(depth_texture, coord, 0);
    if d >= 0.99999 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let ndc = vec3<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d);
    let wp = lighting.inv_view_projection * vec4<f32>(ndc, 1.0);
    return vec4<f32>(wp.xyz / wp.w, 1.0);
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let dim = vec2<i32>(textureDimensions(depth_texture));
    let center = world_pos_from_uv(in.uv, dim);
    if center.w < 0.5 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    let texel = 1.0 / max(vec2<f32>(dim), vec2<f32>(1.0));
    let px = world_pos_from_uv(in.uv + vec2<f32>(texel.x, 0.0), dim);
    let py = world_pos_from_uv(in.uv + vec2<f32>(0.0, texel.y), dim);
    var n = normalize(lighting.camera_position.xyz - center.xyz);
    if px.w > 0.5 && py.w > 0.5 {
        let cross_n = cross(px.xyz - center.xyz, center.xyz - py.xyz);
        if dot(cross_n, cross_n) > 1e-10 {
            n = normalize(cross_n);
            if dot(n, lighting.camera_position.xyz - center.xyz) < 0.0 {
                n = -n;
            }
        }
    }

    // Key jitter hash to full-res depth pixel coordinates so half-res AO aligns with full-res.
    let hash_px = floor(in.uv * vec2<f32>(dim));
    let hash = fract(sin(dot(hash_px, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    let base_angle = hash * 6.2831853;
    let cam_dist = length(lighting.camera_position.xyz - center.xyz);
    let screen_radius = clamp(12.0 / max(cam_dist, 1.0), 4.0, 26.0);

    var occlusion = 0.0;
    for (var i: i32 = 0; i < 8; i = i + 1) {
        let fi = f32(i);
        let ang = base_angle + fi * 2.3999632; // golden angle
        let frac = (fi + 0.5) / 8.0;
        let offset = vec2<f32>(cos(ang), sin(ang)) * (screen_radius * frac) * texel;
        let sample_uv = in.uv + offset;
        if sample_uv.x >= 0.0 && sample_uv.x <= 1.0 && sample_uv.y >= 0.0 && sample_uv.y <= 1.0 {
            let sp = world_pos_from_uv(sample_uv, dim);
            if sp.w > 0.5 {
                let diff = sp.xyz - center.xyz;
                let dist_sq = dot(diff, diff);
                if dist_sq > 1e-5 && dist_sq < 2.25 {
                    let dist = sqrt(dist_sq);
                    let dir_occ = max(dot(n, diff / dist) - 0.08, 0.0);
                    let range_w = 1.0 - smoothstep(0.35, 1.5, dist);
                    occlusion = occlusion + dir_occ * range_w;
                }
            }
        }
    }
    let ao = clamp(1.0 - (occlusion / 8.0) * 1.85, 0.32, 1.0);

    // 8-tap screen-space contact shadow raymarch along directional sun vector.
    var contact_occ = 0.0;
    let sun_len_sq = dot(lighting.light_direction.xyz, lighting.light_direction.xyz);
    if sun_len_sq > 1e-6 {
        let sun_dir = lighting.light_direction.xyz * inverseSqrt(sun_len_sq);
        let max_ray_m = clamp(cam_dist * 0.03, 0.22, 0.65);
        for (var s: i32 = 0; s < 8; s = s + 1) {
            let t = ((f32(s) + hash) / 8.0) * max_ray_m;
            if t > 0.025 {
                let sample_world = center.xyz + sun_dir * t;
                let clip = lighting.view_projection * vec4<f32>(sample_world, 1.0);
                if clip.w > 0.01 {
                    let ndc = clip.xyz / clip.w;
                    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                    if suv.x >= 0.0 && suv.x <= 1.0 && suv.y >= 0.0 && suv.y <= 1.0 {
                        let blocker = world_pos_from_uv(suv, dim);
                        if blocker.w > 0.5 {
                            let ray_dist = length(sample_world - lighting.camera_position.xyz);
                            let blocker_dist = length(blocker.xyz - lighting.camera_position.xyz);
                            if blocker_dist + 0.015 < ray_dist && ray_dist - blocker_dist < 0.45 {
                                contact_occ = 1.0;
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    let contact_shadow = mix(1.0, 0.22, contact_occ);
    return vec4<f32>(ao, contact_shadow, ao, 1.0);
}

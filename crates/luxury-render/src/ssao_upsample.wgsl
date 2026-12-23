// Fast cross-bilateral depth-aware upsample from half-resolution SSAO to full resolution,
// with exact full-resolution AO + contact-shadow fallback on silhouette/crease edges and
// sharp AO discontinuities.
// Uses projective z-linearization directly from inv_view_projection row 3/4 (2 FMAs per tap,
// zero full mat4 multiplies) and affine inverse-depth Laplacian curvature (exactly zero on
// flat tilted planes) to isolate only geometric edges without firing on flat surfaces.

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

fn world_pos_from_coord(coord: vec2<i32>, dim: vec2<i32>, texel: vec2<f32>) -> vec4<f32> {
    let c = clamp(coord, vec2<i32>(0), dim - vec2<i32>(1));
    let d = textureLoad(depth_texture, c, 0);
    if d >= 0.99999 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let uv = (vec2<f32>(c) + vec2<f32>(0.5)) * texel;
    let ndc = vec3<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d);
    let wp = lighting.inv_view_projection * vec4<f32>(ndc, 1.0);
    return vec4<f32>(wp.xyz / wp.w, 1.0);
}

// Exact match to `ssao.wgsl` evaluated only for edge/discontinuity pixels.
fn eval_full_res_ssao(center_coord: vec2<i32>, full_dim: vec2<i32>) -> vec4<f32> {
    let texel = 1.0 / max(vec2<f32>(full_dim), vec2<f32>(1.0));
    let center_uv = (vec2<f32>(center_coord) + vec2<f32>(0.5)) * texel;
    let center = world_pos_from_coord(center_coord, full_dim, texel);
    if center.w < 0.5 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }

    let px = world_pos_from_coord(center_coord + vec2<i32>(1, 0), full_dim, texel);
    let py = world_pos_from_coord(center_coord + vec2<i32>(0, 1), full_dim, texel);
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

    let hash_px = vec2<f32>(center_coord);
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
        let sample_uv = center_uv + offset;
        if sample_uv.x >= 0.0 && sample_uv.x <= 1.0 && sample_uv.y >= 0.0 && sample_uv.y <= 1.0 {
            let sc = clamp(vec2<i32>(floor(sample_uv * vec2<f32>(full_dim))), vec2<i32>(0), full_dim - vec2<i32>(1));
            let sp = world_pos_from_coord(sc, full_dim, texel);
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
                        let bc = clamp(vec2<i32>(floor(suv * vec2<f32>(full_dim))), vec2<i32>(0), full_dim - vec2<i32>(1));
                        let blocker = world_pos_from_coord(bc, full_dim, texel);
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

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let full_dim = vec2<i32>(textureDimensions(depth_texture));
    let max_coord = full_dim - vec2<i32>(1);
    let half_dim = vec2<i32>(textureDimensions(half_ao_texture));
    let full_px = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), max_coord);
    let d_center = textureLoad(depth_texture, full_px, 0);
    if d_center >= 0.99999 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }

    // When full_dim is an exact 2x multiple of half_dim, each half-res texel `p` in `ssao.wgsl`
    // evaluates exactly at full-res pixel `2*p + 1` (zero error, zero extra sampling).
    if all(half_dim * 2 == full_dim) && (full_px.x & 1) == 1 && (full_px.y & 1) == 1 {
        return textureLoad(half_ao_texture, full_px / vec2<i32>(2), 0);
    }

    // For perspective projections, inv_z = abs(inv_vp[2].w * d + inv_vp[3].w) is affine on flat planes.
    let cw2 = lighting.inv_view_projection[2].w;
    let cw3 = lighting.inv_view_projection[3].w;
    let iz_center = abs(cw2 * d_center + cw3);
    let z_center = 1.0 / max(iz_center, 1e-6);

    // 4 L1-cached immediate depth neighbors isolate silhouettes and sharp geometric creases.
    let d_l = textureLoad(depth_texture, clamp(full_px + vec2<i32>(-1, 0), vec2<i32>(0), max_coord), 0);
    let d_r = textureLoad(depth_texture, clamp(full_px + vec2<i32>(1, 0), vec2<i32>(0), max_coord), 0);
    let d_u = textureLoad(depth_texture, clamp(full_px + vec2<i32>(0, -1), vec2<i32>(0), max_coord), 0);
    let d_d = textureLoad(depth_texture, clamp(full_px + vec2<i32>(0, 1), vec2<i32>(0), max_coord), 0);
    let any_sky = (d_l >= 0.99999) || (d_r >= 0.99999) || (d_u >= 0.99999) || (d_d >= 0.99999);
    let iz_l = abs(cw2 * d_l + cw3);
    let iz_r = abs(cw2 * d_r + cw3);
    let iz_u = abs(cw2 * d_u + cw3);
    let iz_d = abs(cw2 * d_d + cw3);
    let inv_iz_c = 1.0 / max(iz_center, 1e-6);
    let rel_lap = (abs(iz_l + iz_r - 2.0 * iz_center) + abs(iz_u + iz_d - 2.0 * iz_center)) * inv_iz_c;
    // Also detect exact 1-pixel normal-change edges via AO neighbor spread below.
    if any_sky || rel_lap > 0.015 {
        return eval_full_res_ssao(full_px, full_dim);
    }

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
    var ao_min = 1e30;
    var ao_max = -1e30;

    for (var dy: i32 = 0; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = 0; dx <= 1; dx = dx + 1) {
            let hp = clamp(base + vec2<i32>(dx, dy), vec2<i32>(0), half_dim - vec2<i32>(1));
            let ao = textureLoad(half_ao_texture, hp, 0);
            ao_min = min(ao_min, ao.x);
            ao_max = max(ao_max, ao.x);
            let rep_full = clamp(
                vec2<i32>((vec2<f32>(hp) + vec2<f32>(0.5)) * scale),
                vec2<i32>(0),
                max_coord,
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

    if (ao_max - ao_min) > 0.14 {
        return eval_full_res_ssao(full_px, full_dim);
    }

    if weight_sum > 1e-4 {
        return accum / weight_sum;
    }
    return best_ao;
}

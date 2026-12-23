// Capability-gated bindless lit PBR mesh shader (static rigid instances).
// Uses a single Group 1 texture binding array + Material SSBO so arbitrary material
// variety collapses into O(pipelines * geometries) indirect draw calls.

enable wgpu_binding_array;

struct Lighting {
    view_projection: mat4x4<f32>,
    inv_view_projection: mat4x4<f32>,
    camera_position: vec4<f32>,
    light_direction: vec4<f32>,
    light_color: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_ground: vec4<f32>,
    fog_color: vec4<f32>,
    viewport_depth: vec4<f32>,
    camera_forward: vec4<f32>,
}

struct GpuLocalLight {
    pos_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    dir_type: vec4<f32>,
    cone_pad: vec4<f32>,
}

struct LocalLightBlock {
    count: vec4<u32>,
    lights: array<GpuLocalLight>,
}

struct ClusterSpan {
    offset: u32,
    count: u32,
}

struct BoneMat3x4 {
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
}

@group(0) @binding(0) var<uniform> lighting: Lighting;
@group(0) @binding(1) var<storage, read> local_lights: LocalLightBlock;
@group(0) @binding(2) var screen_ao_texture: texture_2d<f32>;
@group(0) @binding(3) var screen_ao_sampler: sampler;
@group(0) @binding(4) var<storage, read> cluster_grid: array<ClusterSpan>;
@group(0) @binding(5) var<storage, read> cluster_indices: array<u32>;
@group(0) @binding(6) var<storage, read> skin_palettes: array<BoneMat3x4>;

struct BindlessMaterial {
    // x: normal_scale (0 = skip normal map), y: occlusion_strength (0 = skip AO)
    factors: vec4<f32>,
    // rgb: emissive multiplier
    emissive_factor: vec4<f32>,
    // x: base_color, y: normal, z: metallic_roughness, w: occlusion
    tex0: vec4<u32>,
    // x: emissive, yzw: reserved
    tex1: vec4<u32>,
}

@group(1) @binding(0) var bindless_textures: binding_array<texture_2d<f32>, 2048>;
@group(1) @binding(1) var base_color_sampler: sampler;
@group(1) @binding(2) var<storage, read> bindless_materials: array<BindlessMaterial>;

struct Shadow {
    light_vp: array<mat4x4<f32>, 4>,
    depth_bias: vec4<f32>,
    cascade_splits: vec4<f32>,
}

@group(2) @binding(0) var<uniform> shadow: Shadow;
@group(2) @binding(1) var shadow_map: texture_depth_2d_array;
@group(2) @binding(2) var shadow_sampler: sampler_comparison;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) base_color: vec4<f32>,
    @location(4) metal_rough: vec2<f32>,
    @location(14) tangent: vec4<f32>,
}

struct InstanceIn {
    @location(5) model_0: vec4<f32>,
    @location(6) model_1: vec4<f32>,
    @location(7) model_2: vec4<f32>,
    @location(8) model_3: vec4<f32>,
    @location(9) normal_0: vec3<f32>,
    @location(10) normal_1: vec3<f32>,
    @location(11) normal_2: vec3<f32>,
}

struct MatIndexIn {
    @location(15) material_idx: u32,
}

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) base_color: vec4<f32>,
    @location(4) metal_rough: vec2<f32>,
    @location(5) tangent: vec4<f32>,
    @location(6) @interpolate(flat) material_idx: u32,
}

@vertex fn vs_main(in: VertexIn, inst: InstanceIn, mat: MatIndexIn) -> VertexOut {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let normal_mat = mat3x3<f32>(inst.normal_0, inst.normal_1, inst.normal_2);
    let world = (model * vec4<f32>(in.position, 1.0)).xyz;
    var out: VertexOut;
    out.position = lighting.view_projection * vec4<f32>(world, 1.0);
    out.world = world;
    out.normal = normal_mat * in.normal;
    out.uv = in.uv;
    out.base_color = in.base_color;
    out.metal_rough = in.metal_rough;
    out.tangent = vec4<f32>(normal_mat * in.tangent.xyz, in.tangent.w);
    out.material_idx = mat.material_idx;
    return out;
}

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let nh2 = n_dot_h * n_dot_h;
    let d = (1.0 - nh2) + nh2 * a2;
    return a2 / (3.14159265 * d * d);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let g_v = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let g_l = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return g_v * g_l;
}

fn fresnel_schlick(cosine: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(max(1.0 - cosine, 0.0), 5.0);
}

fn fresnel_schlick_roughness(cosine: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(max(1.0 - cosine, 0.0), 5.0);
}

fn sample_cascade_pcf(world: vec3<f32>, n: vec3<f32>, cos_theta: f32, vp: mat4x4<f32>, layer: i32, bias_scale: f32) -> vec2<f32> {
    let normal_offset = n * (shadow.depth_bias.z * bias_scale * (1.0 - cos_theta));
    let ndc = (vp * vec4<f32>(world + normal_offset, 1.0)).xyz;
    if !(abs(ndc.x) < 0.995 && abs(ndc.y) < 0.995 && ndc.z >= 0.0 && ndc.z <= 1.0) {
        return vec2<f32>(1.0, 0.0);
    }
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let bias = (shadow.depth_bias.x + shadow.depth_bias.y * (1.0 - cos_theta)) * bias_scale;
    let texel = shadow.depth_bias.w;
    if texel <= 0.0 {
        let vis = textureSampleCompareLevel(shadow_map, shadow_sampler, uv, layer, ndc.z - bias);
        return vec2<f32>(vis, 1.0);
    }
    var sum = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let offset = vec2<f32>(f32(dx), f32(dy)) * texel;
            sum = sum + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, layer, ndc.z - bias);
        }
    }
    return vec2<f32>(sum / 9.0, 1.0);
}

fn directional_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let l = lighting.light_direction.xyz;
    let cos_theta = clamp(dot(n, l), 0.0, 1.0);
    let dist = length(lighting.camera_position.xyz - world);
    let split0 = shadow.cascade_splits.x;
    let count = u32(round(shadow.cascade_splits.w));
    let s0 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[0], 0, 1.0);
    if count <= 1u || split0 <= 0.0 {
        return s0.x;
    }
    if count <= 2u {
        let s1 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[1], 1, 2.0);
        if s0.y < 0.5 || dist >= split0 {
            return s1.x;
        }
        let blend = smoothstep(split0 * 0.78, split0, dist);
        return mix(s0.x, s1.x, blend);
    }
    let split1 = shadow.cascade_splits.y;
    let split2 = shadow.cascade_splits.z;
    if dist < split0 && s0.y > 0.5 {
        let s1 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[1], 1, 1.8);
        let blend = smoothstep(split0 * 0.80, split0, dist);
        return mix(s0.x, select(s0.x, s1.x, s1.y > 0.5), blend);
    }
    let s1 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[1], 1, 1.8);
    if dist < split1 && s1.y > 0.5 {
        let s2 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[2], 2, 2.8);
        let blend = smoothstep(split1 * 0.82, split1, dist);
        return mix(s1.x, select(s1.x, s2.x, s2.y > 0.5), blend);
    }
    let s2 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[2], 2, 2.8);
    if dist < split2 && s2.y > 0.5 {
        let s3 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[3], 3, 4.2);
        let blend = smoothstep(split2 * 0.84, split2, dist);
        return mix(s2.x, select(s2.x, s3.x, s3.y > 0.5), blend);
    }
    return sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[3], 3, 4.2).x;
}

fn env_sky_color(dir: vec3<f32>, sun_dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, -1.0, 1.0);
    let sky_top = vec3<f32>(0.16, 0.34, 0.68);
    let sky_horizon = vec3<f32>(0.58, 0.72, 0.88);
    let ground_col = vec3<f32>(0.14, 0.13, 0.12);
    let upper = mix(sky_horizon, sky_top, pow(max(up, 0.0), 0.55));
    let base_sky = mix(ground_col, upper, smoothstep(-0.12, 0.08, up));
    let sun_dot = max(dot(normalize(dir), sun_dir), 0.0);
    let halo = pow(sun_dot, 8.0) * 0.25 + pow(sun_dot, 96.0) * 1.4;
    return base_sky + lighting.light_color.rgb * halo;
}

fn eval_direct_light(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    radiance: vec3<f32>,
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
) -> vec3<f32> {
    let n_dot_l = max(dot(n, l), 0.0);
    if n_dot_l <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = normalize(v + l);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_h = clamp(dot(n, h), 0.0, 1.0);
    let v_dot_h = clamp(dot(v, h), 0.0, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = fresnel_schlick(v_dot_h, f0);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diffuse = kd * albedo / 3.14159265;
    let d = distribution_ggx(n_dot_h, roughness);
    let g = geometry_smith(n_dot_v, n_dot_l, roughness);
    let specular_times_cosine = d * g * f / (4.0 * n_dot_v);
    return (diffuse * n_dot_l + specular_times_cosine) * radiance;
}

fn eval_surface_normal_bindless(in: VertexOut, mat: BindlessMaterial, duvdx: vec2<f32>, duvdy: vec2<f32>) -> vec3<f32> {
    var n = normalize(in.normal);
    if mat.factors.x > 0.0 {
        let t_raw = in.tangent.xyz;
        if dot(t_raw, t_raw) > 1e-6 {
            let t = normalize(t_raw - n * dot(n, t_raw));
            let b = cross(n, t) * in.tangent.w;
            let map_n = textureSampleGrad(bindless_textures[mat.tex0.y], base_color_sampler, in.uv, duvdx, duvdy).xyz * 2.0 - vec3<f32>(1.0);
            let scaled_n = normalize(vec3<f32>(
                map_n.x * mat.factors.x,
                map_n.y * mat.factors.x,
                map_n.z,
            ));
            n = normalize(mat3x3<f32>(t, b, n) * scaled_n);
        }
    }
    return n;
}

fn shade_bindless(in: VertexOut, mat: BindlessMaterial, n: vec3<f32>, duvdx: vec2<f32>, duvdy: vec2<f32>, vis: f32) -> vec4<f32> {
    let texel = textureSampleGrad(bindless_textures[mat.tex0.x], base_color_sampler, in.uv, duvdx, duvdy);
    let base = texel * in.base_color;
    let mr = textureSampleGrad(bindless_textures[mat.tex0.z], base_color_sampler, in.uv, duvdx, duvdy);
    let occ_sample = textureSampleGrad(bindless_textures[mat.tex0.w], base_color_sampler, in.uv, duvdx, duvdy).r;
    let emissive_sample = textureSampleGrad(bindless_textures[mat.tex1.x], base_color_sampler, in.uv, duvdx, duvdy).rgb;

    let metallic = clamp(in.metal_rough.x * mr.b, 0.0, 1.0);
    let roughness = max(in.metal_rough.y * mr.g, 0.045);

    let v = normalize(lighting.camera_position.xyz - in.world);
    let sun_dir = lighting.light_direction.xyz;
    let vp_size = max(lighting.viewport_depth.xy, vec2<f32>(textureDimensions(screen_ao_texture)));
    let screen_uv = clamp(in.position.xy / max(vp_size, vec2<f32>(1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let ao_and_contact = textureSampleLevel(screen_ao_texture, screen_ao_sampler, screen_uv, 0.0);
    let screen_ao = ao_and_contact.r;
    let contact_shadow = ao_and_contact.g;
    let sun_vis = vis * mix(1.0, contact_shadow, 0.85);

    var direct = eval_direct_light(n, v, sun_dir, lighting.light_color.rgb * sun_vis, base.rgb, metallic, roughness);

    let total_local_lights = local_lights.count.x;
    if total_local_lights > 0u {
        let vp_w = max(lighting.viewport_depth.x, 1.0);
        let vp_h = max(lighting.viewport_depth.y, 1.0);
        let z_near = max(lighting.viewport_depth.z, 0.01);
        let z_far = max(lighting.viewport_depth.w, z_near + 1.0);
        let view_z = clamp(dot(in.world - lighting.camera_position.xyz, lighting.camera_forward.xyz), z_near, z_far);
        let tx = min(u32(floor(clamp(in.position.x / vp_w, 0.0, 0.9999) * 16.0)), 15u);
        let ty = min(u32(floor(clamp(in.position.y / vp_h, 0.0, 0.9999) * 9.0)), 8u);
        let tz = min(u32(floor(clamp(log(view_z / z_near) / log(z_far / z_near), 0.0, 0.9999) * 24.0)), 23u);
        let cluster_id = (tz * 9u + ty) * 16u + tx;
        let span = cluster_grid[cluster_id];
        let light_count = min(span.count, 128u);
        for (var ci: u32 = 0u; ci < light_count; ci = ci + 1u) {
            let light_idx = cluster_indices[span.offset + ci];
            let lt = local_lights.lights[light_idx];
            let to_light = lt.pos_radius.xyz - in.world;
            let dist_sq = dot(to_light, to_light);
            let radius = max(lt.pos_radius.w, 1e-3);
            if dist_sq < radius * radius && dist_sq > 1e-8 {
                let dist = sqrt(dist_sq);
                let l = to_light / dist;
                let ratio = dist / radius;
                let falloff = clamp(1.0 - pow(ratio, 4.0), 0.0, 1.0);
                var atten = (falloff * falloff) / (dist_sq + 1.0);
                if lt.dir_type.w > 0.5 {
                    let spot_dir = normalize(lt.dir_type.xyz);
                    let cos_ang = dot(-l, spot_dir);
                    let spot_factor = clamp((cos_ang - lt.cone_pad.y) / max(lt.cone_pad.x - lt.cone_pad.y, 1e-4), 0.0, 1.0);
                    atten = atten * spot_factor;
                }
                let rad = lt.color_intensity.rgb * (lt.color_intensity.w * atten);
                direct = direct + eval_direct_light(n, v, l, rad, base.rgb, metallic, roughness);
            }
        }
    }

    let mat_ao = mix(1.0, occ_sample, mat.factors.y);
    let ao = clamp(mat_ao * screen_ao, 0.0, 1.0);

    var indirect: vec3<f32>;
    if lighting.camera_position.w > 0.5 {
        let n_dot_v = max(dot(n, v), 1e-4);
        let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
        let f_ibl = fresnel_schlick_roughness(n_dot_v, f0, roughness);
        let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);
        let sky_irr = mix(vec3<f32>(0.18, 0.16, 0.15), vec3<f32>(0.42, 0.56, 0.78), n.y * 0.5 + 0.5);
        let r_dir = reflect(-v, n);
        let env_spec = mix(env_sky_color(r_dir, sun_dir), sky_irr, roughness * 0.85);
        let ambient_floor = max(lighting.light_direction.w, 0.08);
        indirect = (kd_ibl * base.rgb * sky_irr * (ambient_floor * 2.4) + f_ibl * env_spec * (0.45 * (1.0 - roughness * 0.6))) * ao;
    } else {
        indirect = base.rgb * lighting.light_direction.w * ao;
    }

    let emissive = emissive_sample * mat.emissive_factor.rgb;
    var final_rgb = direct + indirect + emissive;
    if lighting.sky_zenith.w > 0.0 {
        let fog_dist = max(length(lighting.camera_position.xyz - in.world) - lighting.sky_horizon.w, 0.0);
        let h_factor = exp(-max(in.world.y, 0.0) * lighting.sky_ground.w);
        let fog = clamp(1.0 - exp(-lighting.sky_zenith.w * fog_dist * h_factor), 0.0, 1.0);
        final_rgb = mix(final_rgb, lighting.fog_color.rgb, fog);
    }
    return vec4<f32>(final_rgb, base.a);
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let duvdx = dpdx(in.uv);
    let duvdy = dpdy(in.uv);
    let mat = bindless_materials[in.material_idx];
    let n = eval_surface_normal_bindless(in, mat, duvdx, duvdy);
    return shade_bindless(in, mat, n, duvdx, duvdy, 1.0);
}

@fragment fn fs_shadowed(in: VertexOut) -> @location(0) vec4<f32> {
    let duvdx = dpdx(in.uv);
    let duvdy = dpdy(in.uv);
    let mat = bindless_materials[in.material_idx];
    let n = eval_surface_normal_bindless(in, mat, duvdx, duvdy);
    let vis = directional_visibility(in.world, n);
    return shade_bindless(in, mat, n, duvdx, duvdy, vis);
}

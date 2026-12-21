// 80 x 45 x 32 Froxel Volumetric Fog Compute Shader:
// 1. `cs_scatter` computes inscatter radiance (Henyey-Greenstein solar + CSM shadows + local lights)
//    and extinction density for each froxel slice along exponential depth.
// 2. `cs_integrate` accumulates front-to-back Beer-Lambert transmittance per screen XY ray.

struct FogUniform {
    inv_vp: mat4x4<f32>,
    vp: mat4x4<f32>,
    camera_pos_density: vec4<f32>, // xyz = cam pos, w = volumetric density
    sun_dir_g: vec4<f32>,          // xyz = unit towards sun, w = HG g (~0.65)
    sun_color_znear: vec4<f32>,    // rgb = sun radiance, w = z_near
    fog_color_zfar: vec4<f32>,     // rgb = fog color, w = z_far
    params0: vec4<f32>,            // x = height_falloff, y = shadow_enabled, z = ambient_scatter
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

struct Shadow {
    light_vp: array<mat4x4<f32>, 4>,
    depth_bias: vec4<f32>,
    cascade_splits: vec4<f32>,
}

const GRID_X: u32 = 80u;
const GRID_Y: u32 = 45u;
const GRID_Z: u32 = 32u;

@group(0) @binding(0) var<uniform> fog: FogUniform;
@group(0) @binding(1) var<storage, read_write> scatter_buf: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> integrated_buf: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> local_lights: LocalLightBlock;
@group(0) @binding(4) var<uniform> shadow: Shadow;
@group(0) @binding(5) var shadow_map: texture_depth_2d_array;
@group(0) @binding(6) var shadow_sampler: sampler_comparison;

fn froxel_index(x: u32, y: u32, z: u32) -> u32 {
    return (z * GRID_Y + y) * GRID_X + x;
}

fn slice_linear_depth(slice_f: f32, z_near: f32, z_far: f32) -> f32 {
    let zn = max(z_near, 0.05);
    let zf = max(z_far, zn + 1.0);
    return zn * pow(zf / zn, clamp(slice_f / f32(GRID_Z), 0.0, 1.0));
}

fn henyey_greenstein(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-3);
    return (1.0 - g2) / (4.0 * 3.14159265 * pow(denom, 1.5));
}

fn sample_csm_visibility(world_pos: vec3<f32>, view_dist: f32) -> f32 {
    if fog.params0.y < 0.5 {
        return 1.0;
    }
    let count = u32(clamp(shadow.cascade_splits.w, 1.0, 4.0));
    var layer: u32 = 0u;
    if count > 1u && view_dist > shadow.cascade_splits.x {
        layer = 1u;
    }
    if count > 2u && view_dist > shadow.cascade_splits.y {
        layer = 2u;
    }
    if count > 3u && view_dist > shadow.cascade_splits.z {
        layer = 3u;
    }
    let lp = shadow.light_vp[layer] * vec4<f32>(world_pos, 1.0);
    let ndc = lp.xyz / max(lp.w, 1e-5);
    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if suv.x <= 0.0 || suv.x >= 1.0 || suv.y <= 0.0 || suv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_sampler, suv, i32(layer), ndc.z - 0.002);
}

@compute @workgroup_size(8, 4, 4)
fn cs_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= GRID_X || gid.y >= GRID_Y || gid.z >= GRID_Z {
        return;
    }
    let uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(GRID_X),
        (f32(gid.y) + 0.5) / f32(GRID_Y),
    );
    let ndc_xy = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let near_h = fog.inv_vp * vec4<f32>(ndc_xy, 0.0, 1.0);
    let far_h = fog.inv_vp * vec4<f32>(ndc_xy, 1.0, 1.0);
    let near_w = near_h.xyz / max(near_h.w, 1e-6);
    let far_w = far_h.xyz / max(far_h.w, 1e-6);
    let ray_dir = normalize(far_w - near_w);

    let d_lin = slice_linear_depth(f32(gid.z) + 0.5, fog.sun_color_znear.w, fog.fog_color_zfar.w);
    let t_frac = clamp(
        (d_lin - fog.sun_color_znear.w) / max(fog.fog_color_zfar.w - fog.sun_color_znear.w, 1e-3),
        0.0,
        1.0,
    );
    let world_pos = mix(near_w, far_w, t_frac);

    let falloff = max(fog.params0.x, 0.0);
    let height_factor = exp(-falloff * max(world_pos.y, 0.0));
    let extinction = max(fog.camera_pos_density.w * height_factor, 0.0);

    let cos_theta = dot(ray_dir, normalize(fog.sun_dir_g.xyz));
    let phase = henyey_greenstein(cos_theta, fog.sun_dir_g.w);
    let sun_vis = sample_csm_visibility(world_pos, d_lin);

    var radiance = fog.fog_color_zfar.rgb * fog.params0.z
        + fog.sun_color_znear.rgb * (phase * sun_vis * 2.4);

    let n_lights = min(local_lights.count.x, 32u);
    for (var i = 0u; i < n_lights; i = i + 1u) {
        let light = local_lights.lights[i];
        let to_l = light.pos_radius.xyz - world_pos;
        let dist2 = dot(to_l, to_l);
        let rad = max(light.pos_radius.w, 0.01);
        if dist2 < rad * rad {
            let dist = sqrt(max(dist2, 1e-4));
            let atten = pow(1.0 - clamp(dist / rad, 0.0, 1.0), 2.0);
            var spot_factor = 1.0;
            if light.dir_type.w > 0.5 {
                let l_to_p = -to_l / dist;
                let spot_cos = dot(l_to_p, normalize(light.dir_type.xyz));
                spot_factor = smoothstep(light.cone_pad.y, light.cone_pad.x, spot_cos);
            }
            radiance += light.color_intensity.rgb * (light.color_intensity.w * atten * spot_factor * 0.35);
        }
    }

    let idx = froxel_index(gid.x, gid.y, gid.z);
    scatter_buf[idx] = vec4<f32>(radiance * extinction, extinction);
}

@compute @workgroup_size(8, 8, 1)
fn cs_integrate(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= GRID_X || gid.y >= GRID_Y {
        return;
    }
    var accum_light = vec3<f32>(0.0);
    var transmittance: f32 = 1.0;
    var prev_d = fog.sun_color_znear.w;

    for (var z = 0u; z < GRID_Z; z = z + 1u) {
        let next_d = slice_linear_depth(f32(z + 1u), fog.sun_color_znear.w, fog.fog_color_zfar.w);
        let step_len = max(next_d - prev_d, 0.01);
        prev_d = next_d;

        let idx = froxel_index(gid.x, gid.y, z);
        let sample = scatter_buf[idx];
        let ext = max(sample.w, 0.0);
        let slice_trans = exp(-ext * step_len);
        let slice_scatter = select(
            sample.rgb * step_len,
            (sample.rgb / ext) * (1.0 - slice_trans),
            ext > 1e-5,
        );
        accum_light += slice_scatter * transmittance;
        transmittance *= slice_trans;
        integrated_buf[idx] = vec4<f32>(accum_light, transmittance);
    }
}

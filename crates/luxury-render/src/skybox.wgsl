// Procedural atmospheric skybox + solar disc rendered at far depth (z = 1.0)
// in linear HDR space, matched to directional light direction & exposure.
struct Lighting {
    view_projection: mat4x4<f32>,
    inv_view_projection: mat4x4<f32>,
    camera_position: vec4<f32>,
    light_direction: vec4<f32>,
    light_color: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_ground: vec4<f32>,
    // xyz: exponential fog color; w: procedural cloud coverage [0..1].
    fog_color: vec4<f32>,
    viewport_depth: vec4<f32>,
    // xyz: forward; w: elapsed sky_time_secs for cloud wind.
    camera_forward: vec4<f32>,
}

@group(0) @binding(0) var<uniform> lighting: Lighting;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc_xy: vec2<f32>,
}

fn hash21(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    let d = dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + 33.33);
    return fract((p3.x + p3.y) * d);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm_clouds(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.52;
    for (var i = 0u; i < 4u; i = i + 1u) {
        acc = acc + amp * value_noise(p);
        p = p * 2.07 + vec2<f32>(13.1, 7.7);
        amp = amp * 0.5;
    }
    return acc;
}

@vertex fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let p = pos[idx];
    var out: VertexOut;
    out.position = vec4<f32>(p, 1.0, 1.0);
    out.ndc_xy = p;
    return out;
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let near_p = lighting.inv_view_projection * vec4<f32>(in.ndc_xy, 0.0, 1.0);
    let far_p = lighting.inv_view_projection * vec4<f32>(in.ndc_xy, 1.0, 1.0);
    let ray_dir = normalize(far_p.xyz / far_p.w - near_p.xyz / near_p.w);

    let sun_dir = normalize(lighting.light_direction.xyz);
    let up = clamp(ray_dir.y, -1.0, 1.0);

    let zenith = lighting.sky_zenith.rgb;
    let horizon = lighting.sky_horizon.rgb;
    let ground = lighting.sky_ground.rgb;

    let sky_t = pow(clamp(1.0 - max(up, 0.0), 0.0, 1.0), 2.4);
    let upper = mix(zenith, horizon, sky_t);
    var col = mix(ground, upper, smoothstep(-0.08, 0.03, up));

    let sun_cos = max(dot(ray_dir, sun_dir), 0.0);
    let sun_halo = pow(sun_cos, 10.0) * 0.30 + pow(sun_cos, 128.0) * 1.10;
    let sun_disc = smoothstep(0.9988, 0.9995, sun_cos) * 5.0;
    col = col + lighting.light_color.rgb * (sun_halo + sun_disc);

    if lighting.sky_zenith.w > 0.0 {
        let horizon_haze = clamp(1.0 - smoothstep(0.0, 0.25, abs(up)), 0.0, 1.0);
        let fog_blend = clamp(lighting.sky_zenith.w * 28.0, 0.0, 0.85) * horizon_haze;
        col = mix(col, lighting.fog_color.rgb, fog_blend);
    }

    // Subtle procedural starfield at night when sky zenith luminance is low.
    let sky_luma = dot(zenith, vec3<f32>(0.2126, 0.7152, 0.0722));
    if sky_luma < 0.06 && up > 0.05 {
        let star_cell = floor(ray_dir.xz / max(up, 0.15) * 140.0);
        let star_h = hash21(star_cell);
        if star_h > 0.996 {
            let night_weight = clamp((0.06 - sky_luma) / 0.05, 0.0, 1.0);
            col = col + vec3<f32>(0.85, 0.90, 1.0) * (night_weight * 0.9);
        }
    }

    // 2.5D animated FBM volumetric-lit cloud layer when `cloud_coverage > 0.0`.
    let coverage = lighting.fog_color.w;
    if coverage > 0.001 && up > 0.02 {
        let cloud_uv = (ray_dir.xz / max(up, 0.08)) * 0.65
            + vec2<f32>(0.028, 0.011) * lighting.camera_forward.w;
        let density_raw = fbm_clouds(cloud_uv);
        let threshold = mix(0.78, 0.34, clamp(coverage, 0.0, 1.0));
        let alpha = smoothstep(threshold, threshold + 0.22, density_raw)
            * smoothstep(0.02, 0.18, up);
        let forward_scatter = pow(sun_cos, 6.0) * 0.55;
        let cloud_lit = mix(horizon * 0.72, vec3<f32>(1.0) * lighting.light_color.rgb, 0.55 + forward_scatter);
        col = mix(col, cloud_lit, alpha * 0.88);
    }

    return vec4<f32>(col, 1.0);
}

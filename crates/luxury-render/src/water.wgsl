// AAA Open-World Gerstner Water Shader:
// - 4-octave Gerstner wave height + analytical surface normals (matches CPU buoyancy.rs 1:1)
// - Depth-based refraction with UV wave distortion + scene-depth test
// - Beer-Lambert optical absorption (shallow-to-deep exponential color gradient)
// - Schlick Fresnel reflection + sun GGX specular sparkle + shoreline foam

struct WaterUniforms {
    view_projection: mat4x4<f32>,
    camera_pos_time: vec4<f32>,      // xyz: camera_pos, w: time_secs
    center_half_extents: vec4<f32>,  // xy: center_xz, zw: half_extents_xz
    wave_params: vec4<f32>,          // x: level_y, y: amplitude, z: wavelength, w: speed
    deep_color_foam: vec4<f32>,      // rgb: deep_color, w: foam_depth_m
    shallow_color_ocean: vec4<f32>,  // rgb: shallow_color, w: 1.0 if ocean
    absorption_bed: vec4<f32>,       // rgb: absorption, w: bed_y_fallback
    sun_dir_near: vec4<f32>,         // xyz: unit toward sun, w: z_near
    sun_color_far: vec4<f32>,        // rgb: sun radiance, w: z_far
    viewport_grid: vec4<f32>,        // xy: viewport size px, z: grid_subdiv, w: unused
}

@group(0) @binding(0) var<uniform> water: WaterUniforms;
@group(0) @binding(1) var scene_color_tex: texture_2d<f32>;
@group(0) @binding(2) var scene_depth_tex: texture_depth_2d;
@group(0) @binding(3) var scene_sampler: sampler;

struct VertexIn {
    @location(0) uv_xz: vec2<f32>, // [0, 1]^2 across water extent
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) wave_crest: f32,
}

const TAU: f32 = 6.28318530718;

fn eval_wave_and_normal(x: f32, z: f32, t: f32) -> vec4<f32> {
    let base_y = water.wave_params.x;
    let amp = water.wave_params.y;
    let wl_base = max(water.wave_params.z, 0.25);
    let speed = water.wave_params.w;
    if amp <= 0.0 {
        return vec4<f32>(0.0, 1.0, 0.0, base_y);
    }
    let dirs = array<vec2<f32>, 4>(
        vec2<f32>(0.85, 0.52),
        vec2<f32>(-0.62, 0.78),
        vec2<f32>(0.35, -0.93),
        vec2<f32>(-0.91, -0.41),
    );
    let amp_ratios = array<f32, 4>(0.50, 0.25, 0.15, 0.10);
    let len_ratios = array<f32, 4>(1.00, 0.55, 0.31, 0.18);

    var y = base_y;
    var dhdx = 0.0;
    var dhdz = 0.0;
    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        let wl = max(wl_base * len_ratios[i], 0.25);
        let k = TAU / wl;
        let d = dirs[i];
        let a = amp * amp_ratios[i];
        let phase = k * (d.x * x + d.y * z) + t * speed * sqrt(k);
        y = y + a * sin(phase);
        let c = a * k * cos(phase);
        dhdx = dhdx + d.x * c;
        dhdz = dhdz + d.y * c;
    }
    let n = normalize(vec3<f32>(-dhdx, 1.0, -dhdz));
    return vec4<f32>(n, y);
}

fn linearize_depth(d: f32) -> f32 {
    let z_near = max(water.sun_dir_near.w, 0.05);
    let z_far = max(water.sun_color_far.w, z_near + 1.0);
    return (z_near * z_far) / max(z_far - d * (z_far - z_near), 1e-4);
}

@vertex
fn vs_water(in: VertexIn) -> VertexOut {
    let wx = water.center_half_extents.x + (in.uv_xz.x * 2.0 - 1.0) * water.center_half_extents.z;
    let wz = water.center_half_extents.y + (in.uv_xz.y * 2.0 - 1.0) * water.center_half_extents.w;
    let wn = eval_wave_and_normal(wx, wz, water.camera_pos_time.w);
    let world = vec3<f32>(wx, wn.w, wz);

    var out: VertexOut;
    out.clip = water.view_projection * vec4<f32>(world, 1.0);
    out.world = world;
    out.normal = wn.xyz;
    out.wave_crest = clamp((wn.w - water.wave_params.x) / max(water.wave_params.y, 0.05), -1.0, 1.0);
    return out;
}

@fragment
fn fs_water(in: VertexOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(clamp(in.clip.xy, vec2<f32>(0.0), water.viewport_grid.xy - vec2<f32>(1.0)));
    let scene_d = textureLoad(scene_depth_tex, px, 0);
    if in.clip.z > scene_d {
        discard;
    }

    let water_lin = linearize_depth(in.clip.z);
    let scene_lin = linearize_depth(scene_d);
    let water_thickness = select(
        max(in.world.y - water.absorption_bed.w, 0.5),
        max(scene_lin - water_lin, 0.01),
        scene_d < 0.9999,
    );

    let n = normalize(in.normal);
    let v = normalize(water.camera_pos_time.xyz - in.world);
    let sun_dir = normalize(water.sun_dir_near.xyz);

    // Refracted background sampling distorted smoothly by surface slope & shallow damp.
    let screen_uv = clamp(in.clip.xy / max(water.viewport_grid.xy, vec2<f32>(1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let refract_scale = clamp(water_thickness * 0.25, 0.0, 1.0) * 0.025;
    let refract_uv = clamp(screen_uv + n.xz * refract_scale, vec2<f32>(0.002), vec2<f32>(0.998));
    let refracted_rgb = textureSampleLevel(scene_color_tex, scene_sampler, refract_uv, 0.0).rgb;

    // Beer-Lambert optical absorption across RGB wavelengths.
    let transmit = exp(-water_thickness * max(water.absorption_bed.rgb, vec3<f32>(0.02)));
    let scatter_tint = mix(water.deep_color_foam.rgb, water.shallow_color_ocean.rgb, transmit.r);
    let body_rgb = refracted_rgb * transmit + scatter_tint * (vec3<f32>(1.0) - transmit);

    // Schlick Fresnel reflection + sky & crisp sun GGX specular sparkle.
    let n_dot_v = max(dot(n, v), 0.0);
    let fresnel = 0.02 + 0.98 * pow(clamp(1.0 - n_dot_v, 0.0, 1.0), 5.0);
    let r_dir = reflect(-v, n);
    let sky_up = clamp(r_dir.y, 0.0, 1.0);
    let sky_refl = mix(vec3<f32>(0.48, 0.66, 0.86), vec3<f32>(0.14, 0.34, 0.68), pow(sky_up, 0.6));
    let h_vec = normalize(v + sun_dir);
    let spec = pow(max(dot(n, h_vec), 0.0), 196.0) * 2.2;
    let reflected = sky_refl + water.sun_color_far.rgb * spec;

    var water_rgb = mix(body_rgb, reflected, fresnel);

    // Shoreline + high wave-crest foam.
    let foam_d = max(water.deep_color_foam.w, 0.05);
    let shore_foam = smoothstep(foam_d, 0.0, water_thickness);
    let crest_foam = smoothstep(0.62, 0.96, in.wave_crest);
    let foam = clamp(max(shore_foam, crest_foam * 0.65), 0.0, 1.0);
    water_rgb = mix(water_rgb, vec3<f32>(0.90, 0.94, 0.98), foam * 0.85);

    // Subtle underwater atmospheric tint if camera dips below wave surface.
    let cam_wave = eval_wave_and_normal(water.camera_pos_time.x, water.camera_pos_time.z, water.camera_pos_time.w).w;
    if water.camera_pos_time.y < cam_wave {
        let uw_dist = length(water.camera_pos_time.xyz - in.world);
        let uw_fog = clamp(1.0 - exp(-0.08 * uw_dist), 0.0, 0.88);
        water_rgb = mix(water_rgb, water.deep_color_foam.rgb * 1.15, uw_fog);
    }
    return vec4<f32>(water_rgb, 1.0);
}

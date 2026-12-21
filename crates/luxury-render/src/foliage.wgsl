// Instanced GPU grass/foliage blade shader with wind waves, up to 32 player/vehicle
// bending spheres, and subsurface scattering lit via shared @group(0) lighting.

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

@group(0) @binding(0) var<uniform> lighting: Lighting;

struct FoliageRenderUniforms {
    // xy: wind_dir_xz, z: wind_strength, w: time_secs
    wind_time: vec4<f32>,
    // rgb: base color, w: bender_count
    base_color_benders: vec4<f32>,
    // rgb: tip color, w: specular_translucency
    tip_color_pad: vec4<f32>,
    // up to 32 interactive bending spheres (xyz: pos, w: radius)
    benders: array<vec4<f32>, 32>,
}

struct FoliageInstanceGpu {
    pos_scale: vec4<f32>,
    yaw_tint_width_pad: vec4<f32>,
}

@group(1) @binding(0) var<uniform> foliage: FoliageRenderUniforms;
@group(1) @binding(1) var<storage, read> instances: array<FoliageInstanceGpu>;

struct VertexIn {
    // x: side (-0.5..0.5 tapered by height), y: normalized height t in [0, 1]
    @location(0) blade_uv: vec2<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) t_and_tint: vec2<f32>,
}

@vertex
fn vs_foliage(in: VertexIn, @builtin(instance_index) inst_idx: u32) -> VertexOut {
    let inst = instances[inst_idx];
    let base = inst.pos_scale.xyz;
    let h = inst.pos_scale.w;
    let yaw = inst.yaw_tint_width_pad.x;
    let tint = inst.yaw_tint_width_pad.y;
    let width = inst.yaw_tint_width_pad.z;
    let t = in.blade_uv.y;

    let c = cos(yaw);
    let s = sin(yaw);
    let side_dir = vec3<f32>(c, 0.0, s);
    let face_dir = vec3<f32>(-s, 0.25, c);

    // Taper width cleanly to zero at tip and bend quadratically under wind + collision spheres.
    let taper = width * (1.0 - t * 0.92);
    var local = side_dir * (in.blade_uv.x * taper) + vec3<f32>(0.0, t * h, 0.0);

    let phase = dot(base.xz, foliage.wind_time.xy) * 0.35 + foliage.wind_time.w * 2.8;
    let sway = (sin(phase) * 0.65 + sin(phase * 2.13 + tint * 6.0) * 0.35) * foliage.wind_time.z;
    let wind_offset = vec3<f32>(foliage.wind_time.x, 0.0, foliage.wind_time.y) * (sway * t * t * h);
    local = local + wind_offset;

    let bender_count = min(u32(foliage.base_color_benders.w), 32u);
    var bend_push = vec3<f32>(0.0);
    for (var i: u32 = 0u; i < bender_count; i = i + 1u) {
        let b = foliage.benders[i];
        let delta = base - b.xyz;
        let dist = length(delta);
        let rad = max(b.w, 0.01);
        if dist < rad {
            let weight = (1.0 - dist / rad) * (t * t);
            let horiz = vec3<f32>(delta.x, 0.0, delta.z);
            let push_dir = select(vec3<f32>(1.0, 0.0, 0.0), normalize(horiz), length(horiz) > 1e-4);
            bend_push = bend_push + push_dir * (weight * h * 0.85);
            local.y = local.y * (1.0 - 0.55 * weight);
        }
    }
    let world = base + local + bend_push;
    let n = normalize(mix(face_dir, vec3<f32>(0.0, 1.0, 0.0), 0.45));

    var out: VertexOut;
    out.clip = lighting.view_projection * vec4<f32>(world, 1.0);
    out.world = world;
    out.normal = n;
    out.t_and_tint = vec2<f32>(t, tint);
    return out;
}

@fragment
fn fs_foliage(in: VertexOut) -> @location(0) vec4<f32> {
    let base_c = foliage.base_color_benders.rgb;
    let tip_c = foliage.tip_color_pad.rgb;
    let albedo = mix(base_c, tip_c, in.t_and_tint.x) * mix(0.85, 1.15, in.t_and_tint.y);

    let sun_dir = normalize(lighting.light_direction.xyz);
    let v = normalize(lighting.camera_position.xyz - in.world);
    let n = normalize(in.normal);
    let ndotl = max(abs(dot(n, sun_dir)), 0.15);
    let backlit = pow(max(dot(v, -sun_dir), 0.0), 3.0) * foliage.tip_color_pad.w * in.t_and_tint.x;
    let sun_rad = lighting.light_color.rgb * lighting.light_color.a;
    let ao = mix(0.45, 1.0, in.t_and_tint.x);
    let ambient = lighting.light_direction.w * 1.4;
    var rgb = albedo * (sun_rad * (ndotl + backlit * 0.6) + vec3<f32>(ambient)) * ao;

    if lighting.sky_zenith.w > 0.0 {
        let fog_dist = max(length(lighting.camera_position.xyz - in.world) - lighting.sky_horizon.w, 0.0);
        let h_factor = exp(-max(in.world.y, 0.0) * lighting.sky_ground.w);
        let fog = clamp(1.0 - exp(-lighting.sky_zenith.w * fog_dist * h_factor), 0.0, 1.0);
        rgb = mix(rgb, lighting.fog_color.rgb, fog);
    }
    return vec4<f32>(rgb, 1.0);
}

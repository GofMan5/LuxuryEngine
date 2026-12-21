// Instanced 3D camera-facing billboard particles with soft radial alpha and fog.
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
}

@group(0) @binding(0) var<uniform> lighting: Lighting;

struct ParticleIn {
    @location(0) pos_size: vec4<f32>,
    @location(1) color: vec4<f32>,
}

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec3<f32>,
}

@vertex fn vs_main(@builtin(vertex_index) vid: u32, inst: ParticleIn) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vid];
    // Extract camera right & up axes directly from view_projection columns.
    let vp = lighting.view_projection;
    let raw_right = vec3<f32>(vp[0].x, vp[1].x, vp[2].x);
    let raw_up = vec3<f32>(vp[0].y, vp[1].y, vp[2].y);
    let right = select(vec3<f32>(1.0, 0.0, 0.0), normalize(raw_right), dot(raw_right, raw_right) > 1e-8);
    let up = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_up), dot(raw_up, raw_up) > 1e-8);

    let half_size = inst.pos_size.w * 0.5;
    let world = inst.pos_size.xyz + (right * corner.x + up * corner.y) * half_size;

    var out: VertexOut;
    out.position = lighting.view_projection * vec4<f32>(world, 1.0);
    out.local_uv = corner;
    out.color = inst.color;
    out.world = world;
    return out;
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let r2 = dot(in.local_uv, in.local_uv);
    if r2 >= 1.0 {
        discard;
    }
    let falloff = pow(clamp(1.0 - r2, 0.0, 1.0), 1.4);
    var rgb = in.color.rgb;
    if lighting.sky_zenith.w > 0.0 {
        let dist = max(length(lighting.camera_position.xyz - in.world) - lighting.sky_horizon.w, 0.0);
        let h_factor = exp(-max(in.world.y, 0.0) * lighting.sky_ground.w);
        let fog = clamp(1.0 - exp(-lighting.sky_zenith.w * dist * h_factor), 0.0, 1.0);
        rgb = mix(rgb, lighting.fog_color.rgb, fog);
    }
    return vec4<f32>(rgb, clamp(in.color.a * falloff, 0.0, 1.0));
}

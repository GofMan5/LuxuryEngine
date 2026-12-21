// Fullscreen Froxel Volumetric Fog Composite Pass (renders onto Rgba16Float HDR buffer
// with premultiplied transmittance blend: color = inscatter + transmittance * dst).

struct FogUniform {
    inv_vp: mat4x4<f32>,
    vp: mat4x4<f32>,
    camera_pos_density: vec4<f32>,
    sun_dir_g: vec4<f32>,
    sun_color_znear: vec4<f32>,
    fog_color_zfar: vec4<f32>,
    params0: vec4<f32>,
}

const GRID_X: u32 = 80u;
const GRID_Y: u32 = 45u;
const GRID_Z: u32 = 32u;

@group(0) @binding(0) var<uniform> fog: FogUniform;
@group(0) @binding(1) var<storage, read> integrated_buf: array<vec4<f32>>;
@group(0) @binding(2) var scene_depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid >> 1u) * 4 - 1);
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

fn load_froxel(x: u32, y: u32, z: u32) -> vec4<f32> {
    let cx = min(x, GRID_X - 1u);
    let cy = min(y, GRID_Y - 1u);
    let cz = min(z, GRID_Z - 1u);
    return integrated_buf[(cz * GRID_Y + cy) * GRID_X + cx];
}

@fragment fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = textureDimensions(scene_depth_tex);
    let px = vec2<i32>(
        clamp(i32(in.uv.x * f32(dims.x)), 0, i32(dims.x) - 1),
        clamp(i32(in.uv.y * f32(dims.y)), 0, i32(dims.y) - 1),
    );
    let raw_depth = textureLoad(scene_depth_tex, px, 0);
    let ndc = vec4<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0, raw_depth, 1.0);
    let world_h = fog.inv_vp * ndc;
    let world_pos = world_h.xyz / max(world_h.w, 1e-6);
    let view_dist = select(
        fog.fog_color_zfar.w,
        length(world_pos - fog.camera_pos_density.xyz),
        raw_depth < 0.99999,
    );

    let zn = max(fog.sun_color_znear.w, 0.05);
    let zf = max(fog.fog_color_zfar.w, zn + 1.0);
    let slice_f = clamp(log(max(view_dist, zn) / zn) / log(zf / zn) * f32(GRID_Z) - 0.5, 0.0, f32(GRID_Z - 1u));
    let z0 = u32(floor(slice_f));
    let z1 = min(z0 + 1u, GRID_Z - 1u);
    let tz = fract(slice_f);

    let gx = u32(clamp(in.uv.x * f32(GRID_X), 0.0, f32(GRID_X - 1u)));
    let gy = u32(clamp(in.uv.y * f32(GRID_Y), 0.0, f32(GRID_Y - 1u)));
    let a = load_froxel(gx, gy, z0);
    let b = load_froxel(gx, gy, z1);
    return mix(a, b, tz);
}

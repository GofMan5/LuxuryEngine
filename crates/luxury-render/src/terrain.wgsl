// Open-World CDLOD Terrain Shader:
// - Continuous LOD vertex morphing across 33x33 patch instances (zero T-junction cracks)
// - Cave / tunnel cell hole_mask discard
// - Height-contrast 8-layer splat blending + triplanar steep-cliff rock projection
// - Shared GGX PBR, 4-cascade texel-snapped CSM, Clustered Forward+ local lights, SSAO, Height Fog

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

@group(0) @binding(0) var<uniform> lighting: Lighting;
@group(0) @binding(1) var<storage, read> local_lights: LocalLightBlock;
@group(0) @binding(2) var screen_ao_texture: texture_2d<f32>;
@group(0) @binding(3) var screen_ao_sampler: sampler;
@group(0) @binding(4) var<storage, read> cluster_grid: array<ClusterSpan>;
@group(0) @binding(5) var<storage, read> cluster_indices: array<u32>;

struct TerrainUniforms {
    // xyz: terrain world-local origin, w: cell_size_m
    origin_cell: vec4<f32>,
    // x: grid_width, y: grid_depth, z: height_scale_m, w: active_layer_count
    dims_scale: vec4<f32>,
    // x: 1.0 when hole_mask present, yzw: unused
    flags: vec4<u32>,
}

struct GpuTerrainNode {
    // xy: origin_xz, z: size_m, w: lod_level
    origin_size_lod: vec4<f32>,
    // x: morph_start_m, y: morph_end_m, zw: unused
    morph_pad: vec4<f32>,
}

struct GpuTerrainLayer {
    // rgb: albedo, w: roughness
    albedo_rough: vec4<f32>,
    // x: metallic, y: uv_scale, z: height_contrast, w: slope_rock_weight
    props: vec4<f32>,
}

@group(1) @binding(0) var<uniform> terrain: TerrainUniforms;
@group(1) @binding(1) var<storage, read> terrain_nodes: array<GpuTerrainNode>;
@group(1) @binding(2) var<storage, read> heights_m: array<f32>;
@group(1) @binding(3) var<storage, read> splats_packed: array<vec2<u32>>;
@group(1) @binding(4) var<storage, read> hole_words: array<u32>;
@group(1) @binding(5) var<storage, read> terrain_layers: array<GpuTerrainLayer>;

struct Shadow {
    light_vp: array<mat4x4<f32>, 4>,
    depth_bias: vec4<f32>,
    cascade_splits: vec4<f32>,
}

@group(2) @binding(0) var<uniform> shadow: Shadow;
@group(2) @binding(1) var shadow_map: texture_depth_2d_array;
@group(2) @binding(2) var shadow_sampler: sampler_comparison;

struct VertexIn {
    @location(0) grid_xz: vec2<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) grid_coord: vec2<f32>,
}

const PATCH_DIM: f32 = 32.0;
const PI: f32 = 3.14159265359;
const CLUSTER_NX: u32 = 16u;
const CLUSTER_NY: u32 = 9u;
const CLUSTER_NZ: u32 = 24u;

fn read_vertex_height(ix: u32, iz: u32) -> f32 {
    let w = u32(terrain.dims_scale.x);
    let d = u32(terrain.dims_scale.y);
    let cx = min(ix, w - 1u);
    let cz = min(iz, d - 1u);
    return terrain.origin_cell.y + heights_m[cz * w + cx];
}

fn sample_height_world(wx: f32, wz: f32) -> f32 {
    let w = terrain.dims_scale.x;
    let d = terrain.dims_scale.y;
    let cell = terrain.origin_cell.w;
    let gx = clamp((wx - terrain.origin_cell.x) / cell, 0.0, w - 1.0001);
    let gz = clamp((wz - terrain.origin_cell.z) / cell, 0.0, d - 1.0001);
    let ix = u32(floor(gx));
    let iz = u32(floor(gz));
    let fx = fract(gx);
    let fz = fract(gz);
    let h00 = read_vertex_height(ix, iz);
    let h10 = read_vertex_height(ix + 1u, iz);
    let h01 = read_vertex_height(ix, iz + 1u);
    let h11 = read_vertex_height(ix + 1u, iz + 1u);
    return mix(mix(h00, h10, fx), mix(h01, h11, fx), fz);
}

fn sample_splat8(gx: f32, gz: f32) -> array<f32, 8> {
    let w_u = u32(terrain.dims_scale.x);
    let d_u = u32(terrain.dims_scale.y);
    let ix = min(u32(round(clamp(gx, 0.0, terrain.dims_scale.x - 1.0))), w_u - 1u);
    let iz = min(u32(round(clamp(gz, 0.0, terrain.dims_scale.y - 1.0))), d_u - 1u);
    let packed = splats_packed[iz * w_u + ix];
    var out: array<f32, 8>;
    out[0] = f32(packed.x & 0xffu) / 255.0;
    out[1] = f32((packed.x >> 8u) & 0xffu) / 255.0;
    out[2] = f32((packed.x >> 16u) & 0xffu) / 255.0;
    out[3] = f32((packed.x >> 24u) & 0xffu) / 255.0;
    out[4] = f32(packed.y & 0xffu) / 255.0;
    out[5] = f32((packed.y >> 8u) & 0xffu) / 255.0;
    out[6] = f32((packed.y >> 16u) & 0xffu) / 255.0;
    out[7] = f32((packed.y >> 24u) & 0xffu) / 255.0;
    return out;
}

fn is_cell_hole(gx: f32, gz: f32) -> bool {
    if terrain.flags.x == 0u {
        return false;
    }
    let cells_x = max(u32(terrain.dims_scale.x) - 1u, 1u);
    let cells_z = max(u32(terrain.dims_scale.y) - 1u, 1u);
    if gx < 0.0 || gz < 0.0 || gx >= f32(cells_x) || gz >= f32(cells_z) {
        return false;
    }
    let ix = min(u32(floor(gx)), cells_x - 1u);
    let iz = min(u32(floor(gz)), cells_z - 1u);
    let idx = iz * cells_x + ix;
    let byte_val = (hole_words[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xffu;
    return byte_val >= 128u;
}

@vertex
fn vs_terrain(in: VertexIn, @builtin(instance_index) inst_idx: u32) -> VertexOut {
    let node = terrain_nodes[inst_idx];
    let step = node.origin_size_lod.z / PATCH_DIM;
    let base_xz = node.origin_size_lod.xy + in.grid_xz * step;
    let pre_y = sample_height_world(base_xz.x, base_xz.y);
    let cam_dist = length(lighting.camera_position.xyz - vec3<f32>(base_xz.x, pre_y, base_xz.y));
    let morph = clamp(
        (cam_dist - node.morph_pad.x) / max(node.morph_pad.y - node.morph_pad.x, 1.0),
        0.0,
        1.0,
    );
    // Morph odd patch vertices onto the even coarser parent grid so LOD transitions are crack-free.
    let snapped_grid = floor(in.grid_xz * 0.5) * 2.0;
    let morphed_grid = mix(in.grid_xz, snapped_grid, morph);
    let max_world_x = terrain.origin_cell.x + (terrain.dims_scale.x - 1.0) * terrain.origin_cell.w;
    let max_world_z = terrain.origin_cell.z + (terrain.dims_scale.y - 1.0) * terrain.origin_cell.w;
    let wx = min(node.origin_size_lod.x + morphed_grid.x * step, max_world_x);
    let wz = min(node.origin_size_lod.y + morphed_grid.y * step, max_world_z);
    let wy = sample_height_world(wx, wz);

    let cell = terrain.origin_cell.w;
    let h_l = sample_height_world(wx - cell, wz);
    let h_r = sample_height_world(wx + cell, wz);
    let h_d = sample_height_world(wx, wz - cell);
    let h_u = sample_height_world(wx, wz + cell);
    let normal = normalize(vec3<f32>(h_l - h_r, 2.0 * cell, h_d - h_u));

    let world = vec3<f32>(wx, wy, wz);
    var out: VertexOut;
    out.clip = lighting.view_projection * vec4<f32>(world, 1.0);
    out.world = world;
    out.normal = normal;
    out.grid_coord = vec2<f32>(
        (wx - terrain.origin_cell.x) / cell,
        (wz - terrain.origin_cell.z) / cell,
    );
    return out;
}

fn proc_micro_height(p: vec2<f32>) -> f32 {
    let a = sin(p.x * 1.73 + sin(p.y * 1.31)) * 0.5 + 0.5;
    let b = cos(p.y * 3.17 - cos(p.x * 2.43)) * 0.5 + 0.5;
    return a * 0.65 + b * 0.35;
}

fn triplanar_cliff_factor(world: vec3<f32>, n: vec3<f32>, scale: f32) -> f32 {
    let bw = pow(abs(n), vec3<f32>(4.0));
    let w = bw / max(bw.x + bw.y + bw.z, 1e-4);
    let hx = proc_micro_height(world.yz * scale);
    let hy = proc_micro_height(world.xz * scale);
    let hz = proc_micro_height(world.xy * scale);
    return hx * w.x + hy * w.y + hz * w.z;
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
            sum = sum + textureSampleCompareLevel(
                shadow_map,
                shadow_sampler,
                uv + offset,
                layer,
                ndc.z - bias,
            );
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
        return mix(s0.x, s1.x, smoothstep(split0 * 0.78, split0, dist));
    }
    let split1 = shadow.cascade_splits.y;
    let split2 = shadow.cascade_splits.z;
    if dist < split0 && s0.y > 0.5 {
        let s1 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[1], 1, 1.8);
        return mix(s0.x, select(s0.x, s1.x, s1.y > 0.5), smoothstep(split0 * 0.80, split0, dist));
    }
    let s1 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[1], 1, 1.8);
    if dist < split1 && s1.y > 0.5 {
        let s2 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[2], 2, 2.8);
        return mix(s1.x, select(s1.x, s2.x, s2.y > 0.5), smoothstep(split1 * 0.82, split1, dist));
    }
    let s2 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[2], 2, 2.8);
    if dist < split2 && s2.y > 0.5 {
        let s3 = sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[3], 3, 4.2);
        return mix(s2.x, select(s2.x, s3.x, s3.y > 0.5), smoothstep(split2 * 0.84, split2, dist));
    }
    return sample_cascade_pcf(world, n, cos_theta, shadow.light_vp[3], 3, 4.2).x;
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
    let n_dot_h = max(dot(n, h), 0.0);
    let h_dot_v = max(dot(h, v), 0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    let d_ggx = a2 / (PI * denom * denom);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let g_v = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let g_l = n_dot_l / (n_dot_l * (1.0 - k) + k);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - h_dot_v, 0.0, 1.0), 5.0);
    let spec = (d_ggx * g_v * g_l * fresnel) / max(4.0 * n_dot_v * n_dot_l, 1e-4);
    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);
    let diff = kd * albedo / PI;
    return (diff + spec) * radiance * n_dot_l;
}

fn shade_terrain(in: VertexOut, vis: f32) -> vec4<f32> {
    if is_cell_hole(in.grid_coord.x, in.grid_coord.y) {
        discard;
    }

    let n = normalize(in.normal);
    let layer_count = min(u32(terrain.dims_scale.w), 8u);
    let splats = sample_splat8(in.grid_coord.x, in.grid_coord.y);
    let steepness = clamp(1.0 - abs(n.y), 0.0, 1.0);

    var albedo = vec3<f32>(0.35, 0.42, 0.25);
    var roughness = 0.85;
    var metallic = 0.0;

    if layer_count > 0u {
        var max_score = -1e9;
        var scores: array<f32, 8>;
        for (var i: u32 = 0u; i < layer_count; i = i + 1u) {
            let layer = terrain_layers[i];
            let micro = triplanar_cliff_factor(in.world, n, max(layer.props.y, 0.1));
            let base_w = max(splats[i], 0.01);
            let cliff_boost = layer.props.w * steepness * 1.5;
            let score = (base_w + cliff_boost) * mix(0.6, 1.4, micro) * max(layer.props.z, 0.5);
            scores[i] = score;
            max_score = max(max_score, score);
        }
        var sum_w = 0.0;
        var acc_col = vec3<f32>(0.0);
        var acc_r = 0.0;
        var acc_m = 0.0;
        for (var i: u32 = 0u; i < layer_count; i = i + 1u) {
            let w = max(scores[i] - (max_score - 0.35), 0.0);
            let layer = terrain_layers[i];
            let micro = triplanar_cliff_factor(in.world, n, max(layer.props.y, 0.1));
            let tint = mix(0.82, 1.18, micro);
            acc_col = acc_col + layer.albedo_rough.rgb * tint * w;
            acc_r = acc_r + layer.albedo_rough.w * w;
            acc_m = acc_m + layer.props.x * w;
            sum_w = sum_w + w;
        }
        if sum_w > 1e-4 {
            albedo = acc_col / sum_w;
            roughness = clamp(acc_r / sum_w, 0.05, 1.0);
            metallic = clamp(acc_m / sum_w, 0.0, 1.0);
        }
    }

    let v = normalize(lighting.camera_position.xyz - in.world);
    let sun_dir = normalize(lighting.light_direction.xyz);
    let sun_rad = lighting.light_color.rgb * lighting.light_color.a;
    var direct = eval_direct_light(n, v, sun_dir, sun_rad, albedo, metallic, roughness) * vis;

    let screen_ao = textureSample(
        screen_ao_texture,
        screen_ao_sampler,
        in.clip.xy / max(lighting.viewport_depth.xy, vec2<f32>(1.0)),
    ).r;

    if local_lights.count.x > 0u {
        let px = clamp(in.clip.x / max(lighting.viewport_depth.x, 1.0), 0.0, 0.9999);
        let py = clamp(in.clip.y / max(lighting.viewport_depth.y, 1.0), 0.0, 0.9999);
        let tile_x = min(u32(px * f32(CLUSTER_NX)), CLUSTER_NX - 1u);
        let tile_y = min(u32(py * f32(CLUSTER_NY)), CLUSTER_NY - 1u);
        let z_near = max(lighting.viewport_depth.z, 0.05);
        let z_far = max(lighting.viewport_depth.w, z_near + 1.0);
        let view_z = clamp(dot(in.world - lighting.camera_position.xyz, lighting.camera_forward.xyz), z_near, z_far);
        let log_slice = floor(log(view_z / z_near) / log(z_far / z_near) * f32(CLUSTER_NZ));
        let slice_z = clamp(u32(log_slice), 0u, CLUSTER_NZ - 1u);
        let cluster_id = tile_x + tile_y * CLUSTER_NX + slice_z * (CLUSTER_NX * CLUSTER_NY);
        let span = cluster_grid[cluster_id];
        let light_count = min(span.count, 128u);
        for (var ci: u32 = 0u; ci < light_count; ci = ci + 1u) {
            let lt = local_lights.lights[cluster_indices[span.offset + ci]];
            let to_l = lt.pos_radius.xyz - in.world;
            let dist_sq = dot(to_l, to_l);
            let rad = max(lt.pos_radius.w, 1e-3);
            if dist_sq < rad * rad && dist_sq > 1e-8 {
                let d = sqrt(dist_sq);
                let falloff = clamp(1.0 - pow(d / rad, 4.0), 0.0, 1.0);
                let atten = (falloff * falloff) / (dist_sq + 1.0);
                direct = direct + eval_direct_light(
                    n,
                    v,
                    to_l / d,
                    lt.color_intensity.rgb * (lt.color_intensity.w * atten),
                    albedo,
                    metallic,
                    roughness,
                );
            }
        }
    }

    let sky_irr = mix(vec3<f32>(0.18, 0.16, 0.15), vec3<f32>(0.42, 0.56, 0.78), n.y * 0.5 + 0.5);
    let ambient_floor = max(lighting.light_direction.w, 0.10);
    let indirect = albedo * sky_irr * (ambient_floor * 2.2) * screen_ao;
    var final_rgb = direct + indirect;

    if lighting.sky_zenith.w > 0.0 {
        let fog_dist = max(length(lighting.camera_position.xyz - in.world) - lighting.sky_horizon.w, 0.0);
        let h_factor = exp(-max(in.world.y, 0.0) * lighting.sky_ground.w);
        let fog = clamp(1.0 - exp(-lighting.sky_zenith.w * fog_dist * h_factor), 0.0, 1.0);
        final_rgb = mix(final_rgb, lighting.fog_color.rgb, fog);
    }
    return vec4<f32>(final_rgb, 1.0);
}

@fragment
fn fs_terrain(in: VertexOut) -> @location(0) vec4<f32> {
    return shade_terrain(in, 1.0);
}

@fragment
fn fs_terrain_shadowed(in: VertexOut) -> @location(0) vec4<f32> {
    return shade_terrain(in, directional_visibility(in.world, normalize(in.normal)));
}

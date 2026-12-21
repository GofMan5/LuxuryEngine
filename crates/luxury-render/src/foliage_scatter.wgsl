// GPU compute foliage scatter (0..120m): camera-snapped grid jitter, terrain height/hole
// lookup, frustum cull, and indirect instance buffer population with atomic draw args.

struct ScatterUniforms {
    // xy: snapped world center XZ, z: radius_m, w: spacing_m
    center_radius_spacing: vec4<f32>,
    // x: grid_dim, y: time_secs, z: density_threshold, w: has_terrain (1.0 or 0.0)
    grid_time_density_terrain: vec4<f32>,
    // xyz: terrain origin, w: cell_size_m
    terrain_origin_cell: vec4<f32>,
    // x: terrain_w, y: terrain_d, z: blade_width, w: blade_height
    terrain_dims_blade: vec4<f32>,
    // 6 camera frustum planes (xyz normal, w d)
    frustum_planes: array<vec4<f32>, 6>,
}

struct DrawIndexedIndirectArgs {
    index_count: u32,
    instance_count: atomic<u32>,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

struct FoliageInstanceGpu {
    // xyz: world base pos, w: height scale
    pos_scale: vec4<f32>,
    // x: yaw rad, y: random tint, z: width scale, w: unused
    yaw_tint_width_pad: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: ScatterUniforms;
@group(0) @binding(1) var<storage, read> heights_m: array<f32>;
@group(0) @binding(2) var<storage, read> hole_words: array<u32>;
@group(0) @binding(3) var<storage, read_write> out_instances: array<FoliageInstanceGpu>;
@group(0) @binding(4) var<storage, read_write> indirect_args: DrawIndexedIndirectArgs;

fn hash21(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    let d = dot(p3, vec3<f32>(p3.y + 33.33, p3.z + 33.33, p3.x + 33.33));
    return fract((p3.x + p3.y) * d);
}

fn read_h(ix: u32, iz: u32, w: u32, d: u32) -> f32 {
    return params.terrain_origin_cell.y + heights_m[min(iz, d - 1u) * w + min(ix, w - 1u)];
}

fn sample_terrain_y(wx: f32, wz: f32) -> f32 {
    if params.grid_time_density_terrain.w < 0.5 {
        return params.terrain_origin_cell.y;
    }
    let w_f = params.terrain_dims_blade.x;
    let d_f = params.terrain_dims_blade.y;
    let w = u32(w_f);
    let d = u32(d_f);
    let cell = params.terrain_origin_cell.w;
    let gx = clamp((wx - params.terrain_origin_cell.x) / cell, 0.0, w_f - 1.0001);
    let gz = clamp((wz - params.terrain_origin_cell.z) / cell, 0.0, d_f - 1.0001);
    let ix = u32(floor(gx));
    let iz = u32(floor(gz));
    let fx = fract(gx);
    let fz = fract(gz);
    return mix(
        mix(read_h(ix, iz, w, d), read_h(ix + 1u, iz, w, d), fx),
        mix(read_h(ix, iz + 1u, w, d), read_h(ix + 1u, iz + 1u, w, d), fx),
        fz,
    );
}

fn is_terrain_hole_or_outside(wx: f32, wz: f32) -> bool {
    if params.grid_time_density_terrain.w < 0.5 {
        return false;
    }
    let cell = params.terrain_origin_cell.w;
    let cells_x = max(u32(params.terrain_dims_blade.x) - 1u, 1u);
    let cells_z = max(u32(params.terrain_dims_blade.y) - 1u, 1u);
    let gx = (wx - params.terrain_origin_cell.x) / cell;
    let gz = (wz - params.terrain_origin_cell.z) / cell;
    if gx < 0.0 || gz < 0.0 || gx >= f32(cells_x) || gz >= f32(cells_z) {
        return true;
    }
    let ix = min(u32(floor(gx)), cells_x - 1u);
    let iz = min(u32(floor(gz)), cells_z - 1u);
    let idx = iz * cells_x + ix;
    let val = (hole_words[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xffu;
    return val >= 128u;
}

fn visible_in_frustum(center: vec3<f32>, radius: f32) -> bool {
    for (var i: u32 = 0u; i < 6u; i = i + 1u) {
        let p = params.frustum_planes[i];
        if dot(p.xyz, center) + p.w < -radius {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(8, 8, 1)
fn cs_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dim = u32(params.grid_time_density_terrain.x);
    if gid.x >= dim || gid.y >= dim {
        return;
    }
    let spacing = params.center_radius_spacing.w;
    let half_span = 0.5 * f32(dim) * spacing;
    let cell_origin = vec2<f32>(
        params.center_radius_spacing.x - half_span + f32(gid.x) * spacing,
        params.center_radius_spacing.y - half_span + f32(gid.y) * spacing,
    );
    let snapped_key = floor(cell_origin / max(spacing, 0.05));
    let jx = hash21(snapped_key);
    let jz = hash21(snapped_key + vec2<f32>(17.3, 41.9));
    let keep_rnd = hash21(snapped_key + vec2<f32>(91.7, 13.1));
    if keep_rnd > params.grid_time_density_terrain.z {
        return;
    }

    let wx = cell_origin.x + (jx - 0.5) * spacing * 0.9;
    let wz = cell_origin.y + (jz - 0.5) * spacing * 0.9;
    let dist_xz = length(vec2<f32>(wx, wz) - params.center_radius_spacing.xy);
    if dist_xz > params.center_radius_spacing.z {
        return;
    }
    if is_terrain_hole_or_outside(wx, wz) {
        return;
    }
    let wy = sample_terrain_y(wx, wz);
    let blade_h = params.terrain_dims_blade.w * mix(0.75, 1.35, jx);
    if !visible_in_frustum(vec3<f32>(wx, wy + blade_h * 0.5, wz), blade_h + 0.5) {
        return;
    }

    let slot = atomicAdd(&indirect_args.instance_count, 1u);
    if slot >= arrayLength(&out_instances) {
        return;
    }
    out_instances[slot] = FoliageInstanceGpu(
        vec4<f32>(wx, wy, wz, blade_h),
        vec4<f32>(jx * 6.2831853, jz, params.terrain_dims_blade.z * mix(0.85, 1.2, keep_rnd), 0.0),
    );
}

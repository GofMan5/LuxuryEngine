// Clustered Forward+ 3D froxel light assignment compute pass (16x9x24 = 3456 clusters).
// Each workgroup processes 4x3x4 = 48 clusters, cooperatively caching batches of 48
// local lights into workgroup shared memory before testing cluster world AABBs.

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

struct ClusterParams {
    inv_view_projection: mat4x4<f32>,
    camera_pos: vec4<f32>,
    camera_fwd: vec4<f32>,
    // x: z_near, y: z_far, z: cluster_x (16), w: cluster_y (9)
    depth_grid: vec4<f32>,
    // x: cluster_z (24), y: max_lights_per_cluster (128), z: total_clusters, w: pad
    counts: vec4<u32>,
}

struct ClusterSpan {
    offset: u32,
    count: u32,
}

@group(0) @binding(0) var<uniform> params: ClusterParams;
@group(0) @binding(1) var<storage, read> local_lights: LocalLightBlock;
@group(0) @binding(2) var<storage, read_write> cluster_grid: array<ClusterSpan>;
@group(0) @binding(3) var<storage, read_write> cluster_indices: array<u32>;
@group(0) @binding(4) var<storage, read_write> global_counter: atomic<u32>;

var<workgroup> shared_lights: array<GpuLocalLight, 48>;

@compute @workgroup_size(4, 3, 4)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local_idx: u32,
) {
    let tx = gid.x;
    let ty = gid.y;
    let tz = gid.z;
    let nx = u32(params.depth_grid.z);
    let ny = u32(params.depth_grid.w);
    let nz = params.counts.x;
    let in_bounds = tx < nx && ty < ny && tz < nz;
    let cluster_id = (tz * ny + ty) * nx + tx;
    let total_lights = local_lights.count.x;

    var aabb_min = vec3<f32>(1e30);
    var aabb_max = vec3<f32>(-1e30);
    if in_bounds && total_lights > 0u {
        let z_near = max(params.depth_grid.x, 0.01);
        let z_far = max(params.depth_grid.y, z_near + 1.0);
        let log_ratio = log(z_far / z_near);
        let d0 = z_near * exp(log_ratio * (f32(tz) / f32(nz)));
        let d1 = z_near * exp(log_ratio * (f32(tz + 1u) / f32(nz)));
        let u0 = -1.0 + 2.0 * (f32(tx) / f32(nx));
        let u1 = -1.0 + 2.0 * (f32(tx + 1u) / f32(nx));
        let v0 = 1.0 - 2.0 * (f32(ty + 1u) / f32(ny));
        let v1 = 1.0 - 2.0 * (f32(ty) / f32(ny));
        let fwd = params.camera_fwd.xyz;
        let cam_pos = params.camera_pos.xyz;
        for (var iy: u32 = 0u; iy < 2u; iy = iy + 1u) {
            let ndc_y = select(v0, v1, iy == 1u);
            for (var ix: u32 = 0u; ix < 2u; ix = ix + 1u) {
                let ndc_x = select(u0, u1, ix == 1u);
                let p0h = params.inv_view_projection * vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
                let p1h = params.inv_view_projection * vec4<f32>(ndc_x, ndc_y, 1.0, 1.0);
                let p0 = p0h.xyz / p0h.w;
                let p1 = p1h.xyz / p1h.w;
                let ray = p1 - p0;
                let ray_len = max(length(ray), 1e-6);
                let dir = ray / ray_len;
                let cos_f = dot(dir, fwd);
                let t0 = dot(p0 - cam_pos, fwd);
                let safe_cos = select(cos_f, 1e-4, abs(cos_f) < 1e-4);
                let w0 = p0 + dir * ((d0 - t0) / safe_cos);
                let w1 = p0 + dir * ((d1 - t0) / safe_cos);
                aabb_min = min(aabb_min, min(w0, w1));
                aabb_max = max(aabb_max, max(w0, w1));
            }
        }
    }

    var local_list: array<u32, 128>;
    var local_count: u32 = 0u;
    let max_per_cluster = min(params.counts.y, 128u);

    for (var batch_start: u32 = 0u; batch_start < total_lights; batch_start = batch_start + 48u) {
        let load_idx = batch_start + local_idx;
        if load_idx < total_lights {
            shared_lights[local_idx] = local_lights.lights[load_idx];
        } else {
            shared_lights[local_idx].pos_radius = vec4<f32>(0.0, 0.0, 0.0, -1.0);
        }
        workgroupBarrier();

        if in_bounds {
            let batch_end = min(48u, total_lights - batch_start);
            for (var si: u32 = 0u; si < batch_end; si = si + 1u) {
                let radius = shared_lights[si].pos_radius.w;
                if radius > 0.0 {
                    let lpos = shared_lights[si].pos_radius.xyz;
                    let closest = clamp(lpos, aabb_min, aabb_max);
                    let delta = lpos - closest;
                    if dot(delta, delta) <= radius * radius && local_count < max_per_cluster {
                        local_list[local_count] = batch_start + si;
                        local_count = local_count + 1u;
                    }
                }
            }
        }
        workgroupBarrier();
    }

    if !in_bounds {
        return;
    }

    if local_count == 0u {
        cluster_grid[cluster_id] = ClusterSpan(0u, 0u);
        return;
    }

    let base_offset = atomicAdd(&global_counter, local_count);
    let max_slots = arrayLength(&cluster_indices);
    let clamped_count = select(
        0u,
        min(local_count, max_slots - base_offset),
        base_offset < max_slots,
    );
    cluster_grid[cluster_id] = ClusterSpan(base_offset, clamped_count);
    for (var k: u32 = 0u; k < clamped_count; k = k + 1u) {
        cluster_indices[base_offset + k] = local_list[k];
    }
}

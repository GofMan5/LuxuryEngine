// GPU 6-plane Frustum + Hi-Z Occlusion Culling compute pass.
// Reads static instance transforms & bounds, tests clip frustum + Hi-Z pyramid,
// and compacts visible instances while atomically building DrawIndexedIndirect args.

struct CullParams {
    view_projection: mat4x4<f32>,
    // x: width, y: height, z: max_mip, w: hiz_enabled (>0.5)
    screen_dims: vec4<f32>,
    // x: instance_count, y: group_count, z: 0, w: 0
    counts: vec4<u32>,
}

struct GpuCullItem {
    // xyz: local AABB min, w: 1.0 when bounds are valid else 0.0
    aabb_min: vec4<f32>,
    // xyz: local AABB max, w: unused
    aabb_max: vec4<f32>,
    // x: group_id, y: in_instance_idx, z: out_base_instance, w: unused
    draw_meta: vec4<u32>,
}

struct IndirectDrawArgs {
    index_count: u32,
    instance_count: atomic<u32>,
    first_index: u32,
    base_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(0) var<uniform> params: CullParams;
@group(0) @binding(1) var<storage, read> cull_items: array<GpuCullItem>;
@group(0) @binding(2) var<storage, read> in_instance_words: array<u32>;
@group(0) @binding(3) var<storage, read_write> out_instance_words: array<u32>;
@group(0) @binding(4) var<storage, read_write> indirect_args: array<IndirectDrawArgs>;
@group(0) @binding(5) var hiz_texture: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> out_mat_indices: array<u32>;

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if idx >= params.counts.x {
        return;
    }
    let item = cull_items[idx];
    let in_word_base = item.draw_meta.y * 25u;
    var visible = true;

    if item.aabb_min.w > 0.5 {
        let m0 = vec4<f32>(
            bitcast<f32>(in_instance_words[in_word_base + 0u]),
            bitcast<f32>(in_instance_words[in_word_base + 1u]),
            bitcast<f32>(in_instance_words[in_word_base + 2u]),
            bitcast<f32>(in_instance_words[in_word_base + 3u]),
        );
        let m1 = vec4<f32>(
            bitcast<f32>(in_instance_words[in_word_base + 4u]),
            bitcast<f32>(in_instance_words[in_word_base + 5u]),
            bitcast<f32>(in_instance_words[in_word_base + 6u]),
            bitcast<f32>(in_instance_words[in_word_base + 7u]),
        );
        let m2 = vec4<f32>(
            bitcast<f32>(in_instance_words[in_word_base + 8u]),
            bitcast<f32>(in_instance_words[in_word_base + 9u]),
            bitcast<f32>(in_instance_words[in_word_base + 10u]),
            bitcast<f32>(in_instance_words[in_word_base + 11u]),
        );
        let m3 = vec4<f32>(
            bitcast<f32>(in_instance_words[in_word_base + 12u]),
            bitcast<f32>(in_instance_words[in_word_base + 13u]),
            bitcast<f32>(in_instance_words[in_word_base + 14u]),
            bitcast<f32>(in_instance_words[in_word_base + 15u]),
        );
        let mvp = params.view_projection * mat4x4<f32>(m0, m1, m2, m3);

        var all_left = true;
        var all_right = true;
        var all_bottom = true;
        var all_top = true;
        var all_near = true;
        var all_far = true;
        var any_behind_near = false;
        var ndc_min = vec3<f32>(1e30);
        var ndc_max = vec3<f32>(-1e30);

        for (var cz: u32 = 0u; cz < 2u; cz = cz + 1u) {
            let pz = select(item.aabb_min.z, item.aabb_max.z, cz == 1u);
            for (var cy: u32 = 0u; cy < 2u; cy = cy + 1u) {
                let py = select(item.aabb_min.y, item.aabb_max.y, cy == 1u);
                for (var cx: u32 = 0u; cx < 2u; cx = cx + 1u) {
                    let px = select(item.aabb_min.x, item.aabb_max.x, cx == 1u);
                    let clip = mvp * vec4<f32>(px, py, pz, 1.0);
                    if clip.w <= 0.001 {
                        any_behind_near = true;
                    }
                    if clip.x >= -clip.w { all_left = false; }
                    if clip.x <=  clip.w { all_right = false; }
                    if clip.y >= -clip.w { all_bottom = false; }
                    if clip.y <=  clip.w { all_top = false; }
                    if clip.z >= 0.0     { all_near = false; }
                    if clip.z <=  clip.w { all_far = false; }
                    if clip.w > 0.001 {
                        let ndc = clip.xyz / clip.w;
                        ndc_min = min(ndc_min, ndc);
                        ndc_max = max(ndc_max, ndc);
                    }
                }
            }
        }

        if all_left || all_right || all_bottom || all_top || all_near || all_far {
            visible = false;
        } else if params.screen_dims.w > 0.5 && !any_behind_near {
            let u_min = clamp(ndc_min.x * 0.5 + 0.5, 0.0, 1.0);
            let u_max = clamp(ndc_max.x * 0.5 + 0.5, 0.0, 1.0);
            let v_min = clamp(0.5 - ndc_max.y * 0.5, 0.0, 1.0);
            let v_max = clamp(0.5 - ndc_min.y * 0.5, 0.0, 1.0);
            let box_min_z = clamp(ndc_min.z, 0.0, 1.0);
            let w_px = (u_max - u_min) * params.screen_dims.x;
            let h_px = (v_max - v_min) * params.screen_dims.y;
            let max_span = max(max(w_px, h_px), 1.0);
            let mip = min(u32(ceil(log2(max_span))), u32(params.screen_dims.z));
            let mip_dim = vec2<i32>(textureDimensions(hiz_texture, i32(mip)));
            let max_coord = mip_dim - vec2<i32>(1);
            let p0 = clamp(
                vec2<i32>(floor(vec2<f32>(u_min, v_min) * vec2<f32>(mip_dim))),
                vec2<i32>(0),
                max_coord,
            );
            let p1 = clamp(
                vec2<i32>(floor(vec2<f32>(u_max, v_max) * vec2<f32>(mip_dim))),
                vec2<i32>(0),
                max_coord,
            );
            let x_end = min(p1.x, p0.x + 2);
            let y_end = min(p1.y, p0.y + 2);
            var max_occluder_z: f32 = 0.0;
            for (var py: i32 = p0.y; py <= y_end; py = py + 1) {
                for (var px: i32 = p0.x; px <= x_end; px = px + 1) {
                    max_occluder_z = max(
                        max_occluder_z,
                        textureLoad(hiz_texture, vec2<i32>(px, py), i32(mip)).r,
                    );
                }
            }
            if box_min_z > max_occluder_z + 1e-4 {
                visible = false;
            }
        }
    }

    if visible {
        let slot = atomicAdd(&indirect_args[item.draw_meta.x].instance_count, 1u);
        let out_idx = item.draw_meta.z + slot;
        let out_word_base = out_idx * 25u;
        for (var w: u32 = 0u; w < 25u; w = w + 1u) {
            out_instance_words[out_word_base + w] = in_instance_words[in_word_base + w];
        }
        out_mat_indices[out_idx] = item.draw_meta.w;
    }
}

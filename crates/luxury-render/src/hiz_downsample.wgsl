// Conservative max-depth downsample from Hi-Z mip N to mip N+1 (handles odd edges).

@group(0) @binding(0) var src_mip: texture_2d<f32>;
@group(0) @binding(1) var dst_mip: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dim = textureDimensions(dst_mip);
    if gid.x >= dst_dim.x || gid.y >= dst_dim.y {
        return;
    }
    let src_dim = vec2<i32>(textureDimensions(src_mip));
    let base = vec2<i32>(gid.xy) * 2;
    let clamp_max = src_dim - vec2<i32>(1);
    let c00 = min(base + vec2<i32>(0, 0), clamp_max);
    let c10 = min(base + vec2<i32>(1, 0), clamp_max);
    let c01 = min(base + vec2<i32>(0, 1), clamp_max);
    let c11 = min(base + vec2<i32>(1, 1), clamp_max);
    var max_d = max(
        max(textureLoad(src_mip, c00, 0).r, textureLoad(src_mip, c10, 0).r),
        max(textureLoad(src_mip, c01, 0).r, textureLoad(src_mip, c11, 0).r),
    );
    if (src_dim.x & 1) != 0 && base.x + 2 == src_dim.x - 1 {
        let e0 = textureLoad(src_mip, vec2<i32>(base.x + 2, c00.y), 0).r;
        let e1 = textureLoad(src_mip, vec2<i32>(base.x + 2, c01.y), 0).r;
        max_d = max(max_d, max(e0, e1));
    }
    if (src_dim.y & 1) != 0 && base.y + 2 == src_dim.y - 1 {
        let e0 = textureLoad(src_mip, vec2<i32>(c00.x, base.y + 2), 0).r;
        let e1 = textureLoad(src_mip, vec2<i32>(c10.x, base.y + 2), 0).r;
        max_d = max(max_d, max(e0, e1));
    }
    if (src_dim.x & 1) != 0 && (src_dim.y & 1) != 0
        && base.x + 2 == src_dim.x - 1 && base.y + 2 == src_dim.y - 1 {
        max_d = max(max_d, textureLoad(src_mip, vec2<i32>(base.x + 2, base.y + 2), 0).r);
    }
    textureStore(dst_mip, vec2<i32>(gid.xy), vec4<f32>(max_d, 0.0, 0.0, 1.0));
}

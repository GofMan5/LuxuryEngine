// Copies 1x Depth32Float prepass depth into Hi-Z pyramid mip 0 (R32Float).

@group(0) @binding(0) var src_depth: texture_depth_2d;
@group(0) @binding(1) var dst_mip: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dim = textureDimensions(dst_mip);
    if gid.x >= dst_dim.x || gid.y >= dst_dim.y {
        return;
    }
    let d = textureLoad(src_depth, vec2<i32>(gid.xy), 0);
    textureStore(dst_mip, vec2<i32>(gid.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}

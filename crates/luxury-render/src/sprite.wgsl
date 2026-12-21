// Vertices carry `xyz`: for flat 2D sprites z is the inert 0.5; for the
// depth-tested 3D box pass z is the per-corner NDC depth in 0..1.
struct Camera { scale: vec4<f32> }
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
}

@vertex fn vs_main(@location(0) xyz: vec3<f32>, @location(1) uv: vec2<f32>,
                  @location(2) tint: vec4<f32>) -> VertexOut {
    var out: VertexOut;
    // camera.scale.xy maps meters to clip; camera.scale.zw is the world-space camera center.
    let xy = xyz.xy;
    out.position = vec4<f32>((xy - camera.scale.zw) * camera.scale.xy, xyz.z, 1.0);
    out.uv = uv;
    out.tint = tint;
    return out;
}

@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Texture hardware decodes sRGB RGB (alpha remains linear); tint/blend are linear.
    return textureSample(sprite_texture, sprite_sampler, in.uv) * in.tint;
}

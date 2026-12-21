// HDR post-processing passes:
// - fs_bright: extracts super-1.0 highlights into half-res bloom texture
// - fs_blur_h / fs_blur_v: separable 5-tap Gaussian blur on half-res HDR
// - fs_tonemap: composites HDR scene + bloom, applies ACES Filmic tone mapping
//   and writes to the final sRGB target before UI/overlay passes.

struct PostUniform {
    // x: exposure, y: bloom_intensity (0.0 disables bloom), z: 1 / bloom_w, w: 1 / bloom_h
    params: vec4<f32>,
    // x: rcas_sharpness (0.0 disables RCAS), y: 1 / hdr_w, z: 1 / hdr_h, w: unused
    fx_params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> post: PostUniform;
@group(0) @binding(1) var hdr_texture: texture_2d<f32>;
@group(0) @binding(2) var bloom_texture: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let p = pos[idx];
    var out: VertexOut;
    out.position = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment fn fs_bright(in: VertexOut) -> @location(0) vec4<f32> {
    let hdr = textureSample(hdr_texture, linear_sampler, in.uv).rgb;
    let luma = dot(hdr, vec3<f32>(0.2126, 0.7152, 0.0722));
    let soft = smoothstep(0.95, 1.65, luma);
    return vec4<f32>(max(hdr - vec3<f32>(0.95), vec3<f32>(0.0)) * soft, 1.0);
}

fn blur_5(uv: vec2<f32>, step_dir: vec2<f32>) -> vec3<f32> {
    let w0 = 0.227027;
    let w1 = 0.1945946;
    let w2 = 0.1216216;
    var acc = textureSample(hdr_texture, linear_sampler, uv).rgb * w0;
    acc = acc + textureSample(hdr_texture, linear_sampler, uv + step_dir * 1.2).rgb * w1;
    acc = acc + textureSample(hdr_texture, linear_sampler, uv - step_dir * 1.2).rgb * w1;
    acc = acc + textureSample(hdr_texture, linear_sampler, uv + step_dir * 2.8).rgb * w2;
    acc = acc + textureSample(hdr_texture, linear_sampler, uv - step_dir * 2.8).rgb * w2;
    return acc;
}

@fragment fn fs_blur_h(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(blur_5(in.uv, vec2<f32>(post.params.z, 0.0)), 1.0);
}

@fragment fn fs_blur_v(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(blur_5(in.uv, vec2<f32>(0.0, post.params.w)), 1.0);
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn rcas_sharpen(uv: vec2<f32>, center: vec3<f32>) -> vec3<f32> {
    let dx = vec2<f32>(post.fx_params.y, 0.0);
    let dy = vec2<f32>(0.0, post.fx_params.z);
    let n = textureSample(hdr_texture, linear_sampler, uv - dy).rgb;
    let s = textureSample(hdr_texture, linear_sampler, uv + dy).rgb;
    let e = textureSample(hdr_texture, linear_sampler, uv + dx).rgb;
    let w = textureSample(hdr_texture, linear_sampler, uv - dx).rgb;
    let min_nb = min(min(n, s), min(e, w));
    let max_nb = max(max(n, s), max(e, w));
    let lobe = (min_nb - max_nb) * clamp(post.fx_params.x, 0.0, 1.0) * 0.25;
    let ring = n + s + e + w;
    return max((center + ring * lobe) / max(vec3<f32>(1.0) + 4.0 * lobe, vec3<f32>(1e-4)), vec3<f32>(0.0));
}

@fragment fn fs_tonemap(in: VertexOut) -> @location(0) vec4<f32> {
    let scene = textureSample(hdr_texture, linear_sampler, in.uv);
    let sharpened = select(
        scene.rgb,
        rcas_sharpen(in.uv, scene.rgb),
        post.fx_params.x > 0.001,
    );
    let bloom = textureSample(bloom_texture, linear_sampler, in.uv).rgb;
    let combined = (sharpened + bloom * post.params.y) * post.params.x;
    let mapped = aces_filmic(combined);
    return vec4<f32>(mapped, scene.a);
}

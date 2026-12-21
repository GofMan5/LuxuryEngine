// Temporal Anti-Aliasing (TAA) resolve with depth reprojection and 3x3 YCoCg variance clamp.

struct TaaUniform {
    prev_vp_inv_curr_vp: mat4x4<f32>,
    texel_and_flags: vec4<f32>, // x: 1/w, y: 1/h, z: history_valid (0 or 1), w: blend_alpha
}

@group(0) @binding(0) var<uniform> taa: TaaUniform;
@group(0) @binding(1) var curr_tex: texture_2d<f32>;
@group(0) @binding(2) var history_tex: texture_2d<f32>;
@group(0) @binding(3) var depth_tex: texture_depth_2d;
@group(0) @binding(4) var linear_sampler: sampler;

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

fn rgb_to_ycocg(c: vec3<f32>) -> vec3<f32> {
    let co = c.r - c.b;
    let t = c.b + co * 0.5;
    let cg = c.g - t;
    let y = t + cg * 0.5;
    return vec3<f32>(y, co, cg);
}

fn ycocg_to_rgb(c: vec3<f32>) -> vec3<f32> {
    let t = c.x - c.z * 0.5;
    let g = c.z + t;
    let b = t - c.y * 0.5;
    let r = b + c.y;
    return max(vec3<f32>(r, g, b), vec3<f32>(0.0));
}

@fragment fn fs_taa(in: VsOut) -> @location(0) vec4<f32> {
    let curr_sample = textureSampleLevel(curr_tex, linear_sampler, in.uv, 0.0);
    if taa.texel_and_flags.z < 0.5 {
        return curr_sample;
    }

    let dims = textureDimensions(depth_tex);
    let px = vec2<i32>(
        clamp(i32(in.uv.x * f32(dims.x)), 0, i32(dims.x) - 1),
        clamp(i32(in.uv.y * f32(dims.y)), 0, i32(dims.y) - 1),
    );
    let d = textureLoad(depth_tex, px, 0);
    let ndc = vec4<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0, d, 1.0);
    let prev_h = taa.prev_vp_inv_curr_vp * ndc;
    let prev_ndc = prev_h.xy / max(abs(prev_h.w), 1e-6);
    let prev_uv = vec2<f32>(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);

    if prev_uv.x <= 0.0 || prev_uv.x >= 1.0 || prev_uv.y <= 0.0 || prev_uv.y >= 1.0 {
        return curr_sample;
    }

    var n_min = vec3<f32>(1e6);
    var n_max = vec3<f32>(-1e6);
    let texel = taa.texel_and_flags.xy;
    for (var oy = -1; oy <= 1; oy = oy + 1) {
        for (var ox = -1; ox <= 1; ox = ox + 1) {
            let suv = clamp(in.uv + vec2<f32>(f32(ox), f32(oy)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
            let s = rgb_to_ycocg(textureSampleLevel(curr_tex, linear_sampler, suv, 0.0).rgb);
            n_min = min(n_min, s);
            n_max = max(n_max, s);
        }
    }

    let hist_rgb = textureSampleLevel(history_tex, linear_sampler, prev_uv, 0.0).rgb;
    let hist_ycocg = clamp(rgb_to_ycocg(hist_rgb), n_min, n_max);
    let clamped_hist = ycocg_to_rgb(hist_ycocg);
    let blended = mix(clamped_hist, curr_sample.rgb, taa.texel_and_flags.w);
    return vec4<f32>(blended, curr_sample.a);
}

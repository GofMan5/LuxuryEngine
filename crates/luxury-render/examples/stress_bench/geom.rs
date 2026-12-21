//! Math, procedural geometry, and texture helpers for `stress_bench`.

use luxury_render::{MeshDraw, MeshVertex, SpriteTexture};
use std::sync::Arc;

pub fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

pub fn mat4_perspective_rh(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

fn vec3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vec3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn vec3_norm(v: [f32; 3]) -> [f32; 3] {
    let len = vec3_dot(v, v).sqrt().max(1e-6);
    [v[0] / len, v[1] / len, v[2] / len]
}

pub fn mat4_look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = vec3_norm(vec3_sub(target, eye));
    let s = vec3_norm(vec3_cross(f, up));
    let u = vec3_cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-vec3_dot(s, eye), -vec3_dot(u, eye), vec3_dot(f, eye), 1.0],
    ]
}

pub fn mat4_ortho_rh(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32) -> [[f32; 4]; 4] {
    [
        [2.0 / (r - l), 0.0, 0.0, 0.0],
        [0.0, 2.0 / (t - b), 0.0, 0.0],
        [0.0, 0.0, 1.0 / (n - f), 0.0],
        [-(r + l) / (r - l), -(t + b) / (t - b), n / (n - f), 1.0],
    ]
}

pub fn box_mesh(hx: f32, hy: f32, hz: f32, color: [f32; 4], rough: f32, metal: f32) -> MeshDraw {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
                [-hx, hy, -hz],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
        ),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (fi, (n, pts)) in faces.iter().enumerate() {
        let base = (fi * 4) as u32;
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for (p, uv) in pts.iter().zip(uvs.iter()) {
            vertices.push(MeshVertex {
                world: *p,
                normal: *n,
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: *uv,
                base_color: color,
                metallic: metal,
                roughness: rough,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshDraw { vertices, indices }
}

/// High-poly UV sphere (`rings * segments * 2` triangles; stays within `MAX_MESH_VERTICES`).
pub fn sphere_mesh(
    radius: f32,
    rings: u32,
    segments: u32,
    color: [f32; 4],
    rough: f32,
    metal: f32,
) -> MeshDraw {
    let mut vertices = Vec::with_capacity(((rings + 1) * (segments + 1)) as usize);
    let mut indices = Vec::with_capacity((rings * segments * 6) as usize);
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * std::f32::consts::PI;
        let (sp, cp) = phi.sin_cos();
        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * std::f32::consts::TAU;
            let (st, ct) = theta.sin_cos();
            let nx = sp * ct;
            let ny = cp;
            let nz = sp * st;
            vertices.push(MeshVertex {
                world: [nx * radius, ny * radius, nz * radius],
                normal: [nx, ny, nz],
                tangent: [-st, 0.0, ct, 1.0],
                uv: [u, v],
                base_color: color,
                metallic: metal,
                roughness: rough,
            });
        }
    }
    let stride = segments + 1;
    for r in 0..rings {
        for s in 0..segments {
            let a = r * stride + s;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    MeshDraw { vertices, indices }
}

pub fn solid_texture(rgba: [u8; 4]) -> Arc<SpriteTexture> {
    let mut data = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        data.extend_from_slice(&rgba);
    }
    Arc::new(SpriteTexture {
        width: 4,
        height: 4,
        rgba: data,
    })
}

/// Generates a deterministic textured checkerboard/gradient RGBA texture for material variety.
pub fn procedural_texture(seed: usize, size: u32, alpha_cutout: bool) -> Arc<SpriteTexture> {
    let r0 = ((seed.wrapping_mul(67) + 40) % 215 + 30) as u8;
    let g0 = ((seed.wrapping_mul(131) + 70) % 215 + 30) as u8;
    let b0 = ((seed.wrapping_mul(197) + 110) % 215 + 30) as u8;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let checker = ((x >> 1) ^ (y >> 1)) & 1;
            let dim = if checker == 0 { 1.0f32 } else { 0.65f32 };
            let a = if alpha_cutout && ((x + y) & 3 == 0) {
                0u8
            } else {
                255u8
            };
            rgba.push((f32::from(r0) * dim) as u8);
            rgba.push((f32::from(g0) * dim) as u8);
            rgba.push((f32::from(b0) * dim) as u8);
            rgba.push(a);
        }
    }
    Arc::new(SpriteTexture {
        width: size,
        height: size,
        rgba,
    })
}

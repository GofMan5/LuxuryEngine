//! Octahedral Hemisphere Impostor Baker & Billboard Instancer (`LOD3` `200..2500m`).
//!
//! Bakes an `N×N` octahedral view atlas (`albedo` + `normal` RGBA8) of any static `MeshDraw`
//! in pure Rust so distant trees, rocks, and props render cleanly in a single batched draw call.

use crate::mesh::{MeshDraw, MeshVertex};
use crate::sprite::SpriteTexture;

/// Baked `N×N` octahedral impostor atlas texture pair + spatial fit bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct OctahedralImpostorAtlas {
    pub grid_cells: u32,
    pub cell_px: u32,
    pub atlas_px: u32,
    pub albedo: SpriteTexture,
    pub normal_atlas: SpriteTexture,
    pub bounding_radius: f32,
    pub center_offset: [f32; 3],
}

#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn mul3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn norm3(a: [f32; 3]) -> [f32; 3] {
    let l2 = dot3(a, a);
    if l2 > 1e-12 {
        mul3(a, l2.sqrt().recip())
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// Encodes a unit upper-hemisphere view direction (`y >= 0`) to `[0, 1]^2` octahedral UV.
pub fn encode_octahedral_hemisphere(dir: [f32; 3]) -> [f32; 2] {
    let v = norm3([dir[0], dir[1].max(0.0), dir[2]]);
    let l1 = v[0].abs() + v[1] + v[2].abs();
    let (ox, oz) = if l1 > 1e-6 {
        (v[0] / l1, v[2] / l1)
    } else {
        (0.0, 0.0)
    };
    let u = ((ox - oz) * 0.5 + 0.5).clamp(0.0, 1.0);
    let w = ((ox + oz) * 0.5 + 0.5).clamp(0.0, 1.0);
    [u, w]
}

/// Decodes `[0, 1]^2` octahedral hemisphere UV back into a unit view direction (`y >= 0`).
pub fn decode_octahedral_hemisphere(uv: [f32; 2]) -> [f32; 3] {
    let a = uv[0] * 2.0 - 1.0;
    let b = uv[1] * 2.0 - 1.0;
    let ox = (a + b) * 0.5;
    let oz = (b - a) * 0.5;
    let y = (1.0 - ox.abs() - oz.abs()).max(0.0);
    norm3([ox, y, oz])
}

/// Bakes an `grid_cells × grid_cells` octahedral impostor atlas from `mesh`.
pub fn bake_octahedral_impostor_atlas(
    mesh: &MeshDraw,
    texture: Option<&SpriteTexture>,
    grid_cells: u32,
    cell_px: u32,
) -> OctahedralImpostorAtlas {
    let grid = grid_cells.clamp(2, 16);
    let cell = cell_px.clamp(8, 128);
    let atlas_px = grid * cell;
    let total_px = (atlas_px * atlas_px) as usize;

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for axis in 0..3 {
            min_p[axis] = min_p[axis].min(v.world[axis]);
            max_p[axis] = max_p[axis].max(v.world[axis]);
        }
    }
    if min_p.iter().chain(max_p.iter()).any(|v| !v.is_finite()) {
        min_p = [-0.5; 3];
        max_p = [0.5; 3];
    }
    let center = mul3(add3(min_p, max_p), 0.5);
    let diag = sub3(max_p, min_p);
    let radius = (dot3(diag, diag).sqrt() * 0.5).max(0.1);

    let mut albedo_rgba = vec![0_u8; total_px * 4];
    let mut normal_rgba = vec![128_u8; total_px * 4];
    for p in normal_rgba.as_chunks_mut::<4>().0 {
        p[3] = 0;
    }

    let mut depth_buf = vec![f32::INFINITY; (cell * cell) as usize];
    for cy in 0..grid {
        for cx in 0..grid {
            let u = (cx as f32 + 0.5) / grid as f32;
            let v = (cy as f32 + 0.5) / grid as f32;
            let dir = decode_octahedral_hemisphere([u, v]);
            let up_hint = if dir[1].abs() > 0.96 {
                [0.0, 0.0, 1.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let right = norm3(cross3(up_hint, dir));
            let up = norm3(cross3(dir, right));
            let basis = [right, up, dir];

            depth_buf.fill(f32::INFINITY);
            for tri in mesh.indices.as_chunks::<3>().0 {
                let va = &mesh.vertices[tri[0] as usize];
                let vb = &mesh.vertices[tri[1] as usize];
                let vc = &mesh.vertices[tri[2] as usize];
                rasterize_cell_triangle(
                    [va, vb, vc],
                    center,
                    radius,
                    basis,
                    cell,
                    atlas_px,
                    cx,
                    cy,
                    texture,
                    &mut depth_buf,
                    &mut albedo_rgba,
                    &mut normal_rgba,
                );
            }
        }
    }

    OctahedralImpostorAtlas {
        grid_cells: grid,
        cell_px: cell,
        atlas_px,
        albedo: SpriteTexture {
            width: atlas_px,
            height: atlas_px,
            rgba: albedo_rgba,
        },
        normal_atlas: SpriteTexture {
            width: atlas_px,
            height: atlas_px,
            rgba: normal_rgba,
        },
        bounding_radius: radius,
        center_offset: center,
    }
}

/// Builds a single batched impostor billboard `MeshDraw` for distant (`200..2500m`) instances
/// `[x, y, z, scale]` facing `camera_pos`.
pub fn build_impostor_billboard_mesh(
    atlas: &OctahedralImpostorAtlas,
    instances: &[[f32; 4]],
    camera_pos: [f32; 3],
) -> MeshDraw {
    let mut vertices = Vec::with_capacity(instances.len() * 4);
    let mut indices = Vec::with_capacity(instances.len() * 6);
    let grid = atlas.grid_cells as f32;

    for &[ix, iy, iz, scale] in instances {
        let center = add3([ix, iy, iz], mul3(atlas.center_offset, scale));
        let to_cam = norm3(sub3(camera_pos, center));
        let uv_oct = encode_octahedral_hemisphere(to_cam);
        let cx = (uv_oct[0] * grid).floor().clamp(0.0, grid - 1.0);
        let cy = (uv_oct[1] * grid).floor().clamp(0.0, grid - 1.0);
        let u0 = cx / grid;
        let v0 = cy / grid;
        let u1 = (cx + 1.0) / grid;
        let v1 = (cy + 1.0) / grid;

        let up_hint = if to_cam[1].abs() > 0.96 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = norm3(cross3(up_hint, to_cam));
        let up = norm3(cross3(to_cam, right));
        let r = atlas.bounding_radius * scale;
        let rx = mul3(right, r);
        let uy = mul3(up, r);

        let base = vertices.len() as u32;
        let corners = [
            (sub3(sub3(center, rx), uy), [u0, v1]),
            (sub3(add3(center, rx), uy), [u1, v1]),
            (add3(add3(center, rx), uy), [u1, v0]),
            (add3(sub3(center, rx), uy), [u0, v0]),
        ];
        for (pos, uv) in corners {
            vertices.push(MeshVertex {
                world: pos,
                normal: to_cam,
                uv,
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.85,
                tangent: [right[0], right[1], right[2], 1.0],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    MeshDraw { vertices, indices }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_cell_triangle(
    verts: [&MeshVertex; 3],
    center: [f32; 3],
    radius: f32,
    basis: [[f32; 3]; 3],
    cell: u32,
    atlas_px: u32,
    cx: u32,
    cy: u32,
    tex: Option<&SpriteTexture>,
    depth_buf: &mut [f32],
    albedo_out: &mut [u8],
    normal_out: &mut [u8],
) {
    let inv_r = 1.0 / radius;
    let project = |v: &MeshVertex| {
        let local = mul3(sub3(v.world, center), inv_r);
        let vx = dot3(basis[0], local);
        let vy = dot3(basis[1], local);
        let vz = dot3(basis[2], local);
        let sx = (vx * 0.5 + 0.5) * (cell as f32 - 1.0);
        let sy = (0.5 - vy * 0.5) * (cell as f32 - 1.0);
        [sx, sy, -vz]
    };
    let p0 = project(verts[0]);
    let p1 = project(verts[1]);
    let p2 = project(verts[2]);

    let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
    if area.abs() < 1e-5 {
        return;
    }
    let inv_area = 1.0 / area;

    let min_x = (p0[0].min(p1[0]).min(p2[0]).floor() as i32).clamp(0, cell as i32 - 1);
    let max_x = (p0[0].max(p1[0]).max(p2[0]).ceil() as i32).clamp(0, cell as i32 - 1);
    let min_y = (p0[1].min(p1[1]).min(p2[1]).floor() as i32).clamp(0, cell as i32 - 1);
    let max_y = (p0[1].max(p1[1]).max(p2[1]).ceil() as i32).clamp(0, cell as i32 - 1);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let w0 = ((p1[0] - fx) * (p2[1] - fy) - (p1[1] - fy) * (p2[0] - fx)) * inv_area;
            let w1 = ((p2[0] - fx) * (p0[1] - fy) - (p2[1] - fy) * (p0[0] - fx)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = p0[2] * w0 + p1[2] * w1 + p2[2] * w2;
            let d_idx = (py as u32 * cell + px as u32) as usize;
            if z >= depth_buf[d_idx] {
                continue;
            }
            depth_buf[d_idx] = z;

            let uv = [
                verts[0].uv[0] * w0 + verts[1].uv[0] * w1 + verts[2].uv[0] * w2,
                verts[0].uv[1] * w0 + verts[1].uv[1] * w1 + verts[2].uv[1] * w2,
            ];
            let vc = [
                verts[0].base_color[0] * w0
                    + verts[1].base_color[0] * w1
                    + verts[2].base_color[0] * w2,
                verts[0].base_color[1] * w0
                    + verts[1].base_color[1] * w1
                    + verts[2].base_color[1] * w2,
                verts[0].base_color[2] * w0
                    + verts[1].base_color[2] * w1
                    + verts[2].base_color[2] * w2,
                verts[0].base_color[3] * w0
                    + verts[1].base_color[3] * w1
                    + verts[2].base_color[3] * w2,
            ];
            let tex_c = tex.map_or([1.0, 1.0, 1.0, 1.0], |t| sample_tex(t, uv));
            let ax = cx * cell + px as u32;
            let ay = cy * cell + py as u32;
            let out_i = ((ay * atlas_px + ax) * 4) as usize;
            for c_i in 0..4 {
                albedo_out[out_i + c_i] =
                    ((vc[c_i] * tex_c[c_i]).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            let n = norm3([
                verts[0].normal[0] * w0 + verts[1].normal[0] * w1 + verts[2].normal[0] * w2,
                verts[0].normal[1] * w0 + verts[1].normal[1] * w1 + verts[2].normal[1] * w2,
                verts[0].normal[2] * w0 + verts[1].normal[2] * w1 + verts[2].normal[2] * w2,
            ]);
            normal_out[out_i] = ((n[0] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_out[out_i + 1] = ((n[1] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_out[out_i + 2] = ((n[2] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_out[out_i + 3] = 255;
        }
    }
}

fn sample_tex(tex: &SpriteTexture, uv: [f32; 2]) -> [f32; 4] {
    if tex.width == 0 || tex.height == 0 || tex.rgba.len() < (tex.width * tex.height * 4) as usize {
        return [1.0; 4];
    }
    let tx = (uv[0].rem_euclid(1.0) * (tex.width - 1) as f32).round() as u32;
    let ty = (uv[1].rem_euclid(1.0) * (tex.height - 1) as f32).round() as u32;
    let idx = ((ty * tex.width + tx) * 4) as usize;
    [
        f32::from(tex.rgba[idx]) / 255.0,
        f32::from(tex.rgba[idx + 1]) / 255.0,
        f32::from(tex.rgba[idx + 2]) / 255.0,
        f32::from(tex.rgba[idx + 3]) / 255.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octahedral_roundtrip_and_bake_produce_nonzero_tree_atlas() {
        let dir = norm3([0.4, 0.7, -0.5]);
        let uv = encode_octahedral_hemisphere(dir);
        let decoded = decode_octahedral_hemisphere(uv);
        let diff = sub3(decoded, dir);
        assert!(dot3(diff, diff).sqrt() < 1e-4);

        let verts = vec![
            MeshVertex {
                world: [-0.8, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                base_color: [0.1, 0.75, 0.2, 1.0],
                metallic: 0.0,
                roughness: 0.9,
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            MeshVertex {
                world: [0.8, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [1.0, 0.0],
                base_color: [0.1, 0.75, 0.2, 1.0],
                metallic: 0.0,
                roughness: 0.9,
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            MeshVertex {
                world: [0.0, 2.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [0.5, 1.0],
                base_color: [0.2, 0.85, 0.25, 1.0],
                metallic: 0.0,
                roughness: 0.9,
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ];
        let mesh = MeshDraw {
            vertices: verts,
            indices: vec![0, 1, 2, 0, 2, 1],
        };
        let atlas = bake_octahedral_impostor_atlas(&mesh, None, 4, 16);
        assert_eq!(atlas.atlas_px, 64);
        assert!(
            atlas
                .albedo
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 200 && p[1] > 120),
            "expected opaque green pixels baked into octahedral impostor atlas"
        );
        let billboard =
            build_impostor_billboard_mesh(&atlas, &[[500.0, 0.0, 500.0, 2.0]], [0.0, 2.0, 0.0]);
        assert_eq!(billboard.indices.len(), 6);
    }
}

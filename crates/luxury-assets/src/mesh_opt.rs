//! Vertex deduplication, Forsyth-style vertex cache optimization (`ACMR`),
//! vertex-clustering `LOD1..LOD3` mesh decimation, and quantized vertex packing (`f16` / `i16` oct-normals).

use glam::Vec3;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct OptimizedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Compact GPU vertex (`3 * f32` pos + `2 * i16` oct normal + `2 * u16` f16 UV = 20 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackedGpuVertex {
    pub position_bits: [u32; 3],
    pub oct_normal: [i16; 2],
    pub uv_f16: [u16; 2],
}

/// Pure-Rust IEEE-754 binary16 encoder (round-to-zero / bounded normal/subnormal).
pub fn encode_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;
    if exp == 255 {
        return sign | 0x7C00 | u16::from(mant != 0);
    }
    let exp16 = exp - 127 + 15;
    if exp16 >= 31 {
        return sign | 0x7C00;
    }
    if exp16 <= 0 {
        if exp16 < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (1 - exp16);
        return sign | ((m >> 13) as u16);
    }
    sign | ((exp16 as u16) << 10) | ((mant >> 13) as u16)
}

/// Pure-Rust IEEE-754 binary16 decoder.
pub fn decode_f16(half: u16) -> f32 {
    let sign = u32::from(half & 0x8000) << 16;
    let exp = u32::from((half >> 10) & 0x1F);
    let mant = u32::from(half & 0x03FF);
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 127 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | ((e as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | (0xFF << 23) | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

#[inline]
fn oct_wrap(v: [f32; 2]) -> [f32; 2] {
    let sx = if v[0] >= 0.0 { 1.0 } else { -1.0 };
    let sy = if v[1] >= 0.0 { 1.0 } else { -1.0 };
    [(1.0 - v[1].abs()) * sx, (1.0 - v[0].abs()) * sy]
}

pub fn encode_oct_normal_i16(n_in: [f32; 3]) -> [i16; 2] {
    let n = Vec3::from(n_in).normalize_or_zero();
    let denom = n.x.abs() + n.y.abs() + n.z.abs();
    let mut p = if denom > 1e-6 {
        [n.x / denom, n.y / denom]
    } else {
        [0.0, 0.0]
    };
    if n.z < 0.0 {
        p = oct_wrap(p);
    }
    [
        (p[0].clamp(-1.0, 1.0) * 32767.0).round() as i16,
        (p[1].clamp(-1.0, 1.0) * 32767.0).round() as i16,
    ]
}

pub fn decode_oct_normal_i16(oct: [i16; 2]) -> [f32; 3] {
    let x = f32::from(oct[0]) / 32767.0;
    let y = f32::from(oct[1]) / 32767.0;
    let z = 1.0 - x.abs() - y.abs();
    let mut v = Vec3::new(x, y, z);
    if v.z < 0.0 {
        let w = oct_wrap([v.x, v.y]);
        v.x = w[0];
        v.y = w[1];
    }
    v.normalize_or_zero().to_array()
}

pub fn pack_vertex(pos: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> PackedGpuVertex {
    PackedGpuVertex {
        position_bits: [pos[0].to_bits(), pos[1].to_bits(), pos[2].to_bits()],
        oct_normal: encode_oct_normal_i16(normal),
        uv_f16: [encode_f16(uv[0]), encode_f16(uv[1])],
    }
}

#[derive(Hash, PartialEq, Eq)]
struct QuantizedVertKey([i32; 3], [i32; 3], [i32; 2]);

fn quant_key(p: [f32; 3], n: [f32; 3], uv: [f32; 2]) -> QuantizedVertKey {
    QuantizedVertKey(
        [
            (p[0] * 10_000.0).round() as i32,
            (p[1] * 10_000.0).round() as i32,
            (p[2] * 10_000.0).round() as i32,
        ],
        [
            (n[0] * 1_000.0).round() as i32,
            (n[1] * 1_000.0).round() as i32,
            (n[2] * 1_000.0).round() as i32,
        ],
        [
            (uv[0] * 10_000.0).round() as i32,
            (uv[1] * 10_000.0).round() as i32,
        ],
    )
}

/// Welds identical `(pos, normal, uv)` vertices cleanly, removing unreferenced vertices.
pub fn deduplicate_vertices(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> OptimizedMesh {
    let mut map: HashMap<QuantizedVertKey, u32> = HashMap::new();
    let mut out_pos = Vec::new();
    let mut out_norm = Vec::new();
    let mut out_uv = Vec::new();
    let mut out_idx = Vec::with_capacity(indices.len());

    let (tris, _) = indices.as_chunks::<3>();
    for tri in tris {
        let mut mapped = [0u32; 3];
        for (slot, &vi) in tri.iter().enumerate() {
            let idx = vi as usize;
            let p = positions.get(idx).copied().unwrap_or([0.0; 3]);
            let n = normals.get(idx).copied().unwrap_or([0.0, 1.0, 0.0]);
            let uv = uvs.get(idx).copied().unwrap_or([0.0; 2]);
            let key = quant_key(p, n, uv);
            let new_idx = *map.entry(key).or_insert_with(|| {
                let id = out_pos.len() as u32;
                out_pos.push(p);
                out_norm.push(n);
                out_uv.push(uv);
                id
            });
            mapped[slot] = new_idx;
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[0] != mapped[2] {
            out_idx.extend_from_slice(&mapped);
        }
    }
    OptimizedMesh {
        positions: out_pos,
        normals: out_norm,
        uvs: out_uv,
        indices: out_idx,
    }
}

/// Computes Average Cache Miss Ratio (misses per triangle) for a FIFO post-transform vertex cache.
pub fn compute_acmr(indices: &[u32], cache_size: usize) -> f32 {
    let cap = cache_size.max(4);
    let mut cache: Vec<u32> = Vec::with_capacity(cap);
    let mut misses = 0usize;
    let (tris, _) = indices.as_chunks::<3>();
    if tris.is_empty() {
        return 0.0;
    }
    for tri in tris {
        for &v in tri {
            if !cache.contains(&v) {
                misses += 1;
                if cache.len() >= cap {
                    cache.remove(0);
                }
                cache.push(v);
            }
        }
    }
    (misses as f32) / (tris.len() as f32)
}

/// Forsyth-inspired greedy post-transform vertex cache triangle reorder optimizer.
pub fn optimize_vertex_cache(indices: &[u32], vertex_count: usize) -> Vec<u32> {
    let (tris, _) = indices.as_chunks::<3>();
    if tris.is_empty() || vertex_count == 0 {
        return indices.to_vec();
    }
    let tri_count = tris.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); vertex_count];
    for (ti, tri) in tris.iter().enumerate() {
        for &vi in tri {
            if let Some(list) = adj.get_mut(vi as usize) {
                list.push(ti);
            }
        }
    }
    let mut emitted = vec![false; tri_count];
    let mut cache: Vec<u32> = Vec::with_capacity(32);
    let mut out = Vec::with_capacity(indices.len());
    let mut cursor = 0usize;

    while out.len() < tri_count * 3 {
        let mut best_tri = None;
        let mut best_score = -1.0f32;
        for &cv in &cache {
            if let Some(list) = adj.get(cv as usize) {
                for &ti in list {
                    if emitted[ti] {
                        continue;
                    }
                    let t = tris[ti];
                    let score = t
                        .iter()
                        .map(|&v| {
                            if let Some(pos) = cache.iter().position(|&c| c == v) {
                                1.5 - (pos as f32) * 0.04
                            } else {
                                0.0
                            }
                        })
                        .sum::<f32>()
                        + 0.1;
                    if score > best_score {
                        best_score = score;
                        best_tri = Some(ti);
                    }
                }
            }
        }
        let chosen = match best_tri {
            Some(ti) => ti,
            None => {
                while cursor < tri_count && emitted[cursor] {
                    cursor += 1;
                }
                if cursor >= tri_count {
                    break;
                }
                cursor
            }
        };
        emitted[chosen] = true;
        let tri = tris[chosen];
        out.extend_from_slice(&tri);
        for &v in &tri {
            cache.retain(|&c| c != v);
            cache.insert(0, v);
            if cache.len() > 24 {
                cache.pop();
            }
        }
    }
    out
}

/// Generates LOD chain (e.g. `[0.50, 0.25, 0.10]`) via bounds-aware vertex grid clustering.
pub fn generate_lod_chain(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    target_ratios: &[f32],
) -> Vec<OptimizedMesh> {
    if positions.is_empty() || indices.len() < 3 {
        return Vec::new();
    }
    let mut bmin = positions[0];
    let mut bmax = positions[0];
    for p in positions {
        for a in 0..3 {
            bmin[a] = bmin[a].min(p[a]);
            bmax[a] = bmax[a].max(p[a]);
        }
    }
    let extent = [
        (bmax[0] - bmin[0]).max(1e-3),
        (bmax[1] - bmin[1]).max(1e-3),
        (bmax[2] - bmin[2]).max(1e-3),
    ];

    target_ratios
        .iter()
        .map(|&ratio| {
            let r = ratio.clamp(0.02, 0.99);
            let grid_res = ((positions.len() as f32) * r).cbrt().max(2.0).round();
            let mut cell_to_new: HashMap<[i32; 3], u32> = HashMap::new();
            let mut sum_p: Vec<Vec3> = Vec::new();
            let mut sum_n: Vec<Vec3> = Vec::new();
            let mut sum_uv: Vec<[f32; 2]> = Vec::new();
            let mut counts: Vec<u32> = Vec::new();
            let mut remap = vec![0u32; positions.len()];

            for (i, &p) in positions.iter().enumerate() {
                let cx = (((p[0] - bmin[0]) / extent[0]) * grid_res).floor() as i32;
                let cy = (((p[1] - bmin[1]) / extent[1]) * grid_res).floor() as i32;
                let cz = (((p[2] - bmin[2]) / extent[2]) * grid_res).floor() as i32;
                let ni = *cell_to_new.entry([cx, cy, cz]).or_insert_with(|| {
                    let id = sum_p.len() as u32;
                    sum_p.push(Vec3::ZERO);
                    sum_n.push(Vec3::ZERO);
                    sum_uv.push([0.0; 2]);
                    counts.push(0);
                    id
                }) as usize;
                sum_p[ni] += Vec3::from(p);
                sum_n[ni] += Vec3::from(normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]));
                let uv = uvs.get(i).copied().unwrap_or([0.0; 2]);
                sum_uv[ni][0] += uv[0];
                sum_uv[ni][1] += uv[1];
                counts[ni] += 1;
                remap[i] = ni as u32;
            }

            let out_pos: Vec<[f32; 3]> = sum_p
                .iter()
                .zip(&counts)
                .map(|(p, &c)| (*p / (c.max(1) as f32)).to_array())
                .collect();
            let out_norm: Vec<[f32; 3]> = sum_n
                .iter()
                .map(|n| n.normalize_or_zero().to_array())
                .collect();
            let out_uv: Vec<[f32; 2]> = sum_uv
                .iter()
                .zip(&counts)
                .map(|(u, &c)| [u[0] / (c.max(1) as f32), u[1] / (c.max(1) as f32)])
                .collect();

            let mut out_idx = Vec::new();
            let (tris, _) = indices.as_chunks::<3>();
            for tri in tris {
                let a = remap[tri[0] as usize];
                let b = remap[tri[1] as usize];
                let c = remap[tri[2] as usize];
                if a != b && b != c && a != c {
                    out_idx.extend_from_slice(&[a, b, c]);
                }
            }
            OptimizedMesh {
                positions: out_pos,
                normals: out_norm,
                uvs: out_uv,
                indices: out_idx,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_cache_opt_lod_chain_and_packed_vertex_roundtrip() {
        // 16 x 16 regular grid -> 512 triangles -> clear LOD progression!
        let mut pos = Vec::new();
        let mut norm = Vec::new();
        let mut uv = Vec::new();
        let mut idx = Vec::new();
        let n = 17u32;
        for z in 0..n {
            for x in 0..n {
                let fx = x as f32 * 0.5;
                let fz = z as f32 * 0.5;
                pos.push([fx, (fx * 0.4).sin() * 0.3, fz]);
                norm.push([0.0, 1.0, 0.0]);
                uv.push([fx / 8.0, fz / 8.0]);
            }
        }
        for z in 0..(n - 1) {
            for x in 0..(n - 1) {
                let i0 = z * n + x;
                let i1 = i0 + 1;
                let i2 = i0 + n;
                let i3 = i2 + 1;
                idx.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
        }
        let dedup = deduplicate_vertices(&pos, &norm, &uv, &idx);
        let opt = optimize_vertex_cache(&dedup.indices, dedup.positions.len());
        let acmr_opt = compute_acmr(&opt, 16);
        assert!(acmr_opt < 1.2, "expected good ACMR < 1.2, got {acmr_opt}");

        let lods = generate_lod_chain(
            &dedup.positions,
            &dedup.normals,
            &dedup.uvs,
            &opt,
            &[0.50, 0.25, 0.10],
        );
        assert_eq!(lods.len(), 3);
        assert!(lods[0].indices.len() < opt.len());
        assert!(lods[1].indices.len() < lods[0].indices.len());
        assert!(lods[2].indices.len() < lods[1].indices.len());

        let half_err = (decode_f16(encode_f16(0.375)) - 0.375).abs();
        assert!(half_err < 1e-3);
        let orig_n = Vec3::new(0.4, 0.85, -0.34).normalize();
        let dec_n = Vec3::from(decode_oct_normal_i16(encode_oct_normal_i16(
            orig_n.to_array(),
        )));
        assert!(orig_n.angle_between(dec_n) < 2e-3);
    }
}

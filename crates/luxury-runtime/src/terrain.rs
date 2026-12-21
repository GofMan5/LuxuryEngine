//! Open-world CDLOD (Continuous Distance-Dependent Level of Detail) terrain quadtree
//! selection and continuous morph-factor generation.

use crate::world3d::heightfield::HeightfieldCollider;

/// Single selected CDLOD quadtree node submitted to the GPU terrain instancer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CdlodNode {
    pub origin_x: f32,
    pub origin_z: f32,
    pub size_m: f32,
    pub lod_level: u32,
    pub morph_start_m: f32,
    pub morph_end_m: f32,
    pub min_y: f32,
    pub max_y: f32,
}

/// Selects a crack-free list of CDLOD quadtree nodes around `camera_pos`.
///
/// Adjacent nodes differ by at most 1 LOD level because each LOD's morph radius
/// exceeds `2 * size_m`, and each node's `[morph_start_m, morph_end_m]` blends
/// odd vertices onto the parent grid before stepping down.
pub fn select_cdlod_nodes(
    hf: &HeightfieldCollider,
    camera_pos: [f32; 3],
    max_lod: u32,
    max_nodes: usize,
) -> Vec<CdlodNode> {
    let span_x = (hf.grid_width.saturating_sub(1) as f32) * hf.cell_size_m;
    let span_z = (hf.grid_depth.saturating_sub(1) as f32) * hf.cell_size_m;
    let span = span_x.max(span_z).max(hf.cell_size_m * 16.0);
    let leaf_size = (hf.cell_size_m * 16.0).max(8.0);

    let mut lod_count = 0_u32;
    let mut s = leaf_size;
    while s < span && lod_count < max_lod.min(6) {
        s *= 2.0;
        lod_count += 1;
    }

    let mut ranges = [0.0_f32; 7];
    let mut r = leaf_size * 2.5;
    for slot in ranges.iter_mut().take((lod_count + 1) as usize) {
        *slot = r;
        r *= 2.15;
    }

    let mut out = Vec::new();
    let ctx = SelectCtx {
        hf,
        cam: camera_pos,
        span_x,
        span_z,
        ranges,
        max_nodes: max_nodes.max(1),
    };
    ctx.visit_node(hf.origin[0], hf.origin[2], s, lod_count, &mut out);
    out
}

struct SelectCtx<'a> {
    hf: &'a HeightfieldCollider,
    cam: [f32; 3],
    span_x: f32,
    span_z: f32,
    ranges: [f32; 7],
    max_nodes: usize,
}

impl SelectCtx<'_> {
    fn visit_node(&self, ox: f32, oz: f32, size: f32, lod: u32, out: &mut Vec<CdlodNode>) {
        if out.len() >= self.max_nodes {
            return;
        }
        let max_x = self.hf.origin[0] + self.span_x;
        let max_z = self.hf.origin[2] + self.span_z;
        if ox >= max_x || oz >= max_z {
            return;
        }
        let dist = dist_point_aabb_xz_y(
            self.cam,
            [ox, self.hf.min_y, oz],
            [ox + size, self.hf.max_y, oz + size],
        );
        let range = self.ranges[lod as usize];
        let morph_end = range;
        let morph_start = range * 0.65;

        if lod == 0 || dist > self.ranges[(lod - 1) as usize] || out.len() + 4 > self.max_nodes {
            out.push(CdlodNode {
                origin_x: ox,
                origin_z: oz,
                size_m: size,
                lod_level: lod,
                morph_start_m: morph_start,
                morph_end_m: morph_end,
                min_y: self.hf.min_y,
                max_y: self.hf.max_y,
            });
            return;
        }

        let half = size * 0.5;
        for (dx, dz) in [(0.0, 0.0), (half, 0.0), (0.0, half), (half, half)] {
            self.visit_node(ox + dx, oz + dz, half, lod - 1, out);
        }
    }
}

#[inline]
fn dist_point_aabb_xz_y(p: [f32; 3], min: [f32; 3], max: [f32; 3]) -> f32 {
    let cx = p[0].clamp(min[0], max[0]) - p[0];
    let cy = p[1].clamp(min[1], max[1]) - p[1];
    let cz = p[2].clamp(min[2], max[2]) - p[2];
    (cx * cx + cy * cy + cz * cz).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_scene::{TerrainDocument, TerrainLayerMaterial, Uuid};

    #[test]
    fn cdlod_selects_higher_detail_near_camera_and_morph_bounds_ordered() {
        let w = 257_u32;
        let doc = TerrainDocument {
            id: Uuid::from_u128(202),
            name: "hill".into(),
            origin: [-256.0, 0.0, -256.0],
            grid_width: w,
            grid_depth: w,
            cell_size_m: 2.0,
            height_scale_m: 120.0,
            heights_u16: vec![12000; (w * w) as usize],
            splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; (w * w) as usize],
            hole_mask: Vec::new(),
            layers: vec![TerrainLayerMaterial {
                name: "dirt".into(),
                albedo: [0.4, 0.3, 0.2],
                roughness: 0.9,
                metallic: 0.0,
                uv_scale: 1.0,
                height_contrast: 2.5,
                slope_rock_weight: 0.0,
            }],
        };
        let hf = HeightfieldCollider::from_document(&doc, [0.0; 3]);
        let nodes = select_cdlod_nodes(&hf, [0.0, 20.0, 0.0], 4, 256);
        assert!(!nodes.is_empty());
        assert!(nodes.iter().any(|n| n.lod_level == 0));
        assert!(nodes.iter().any(|n| n.lod_level >= 1));
        for n in &nodes {
            assert!(n.morph_start_m < n.morph_end_m);
        }
    }
}

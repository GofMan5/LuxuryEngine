//! AAA Editor World-Building Tools (Phases 9.1–9.2):
//! Terrain Sculpting Brushes (`Raise`/`Lower`/`Flatten`/`Smooth`/`ThermalErosion`),
//! 8-Layer Texture Splat Painting, Foliage Slope-Aware Scattering, Catmull-Rom Spline Road/River Carving,
//! Multi-Body Box Selection, and Snap-to-Terrain placement.

use luxury_scene::{Body3DDocument, TerrainDocument, Uuid};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TerrainBrushKind {
    Raise,
    Lower,
    Flatten(f32),
    Smooth,
    ThermalErosion,
}

impl TerrainBrushKind {
    pub const ALL_LABELS: [&str; 5] = ["Raise", "Lower", "Flatten", "Smooth", "Erode"];
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorldBrushState {
    pub brush_idx: usize,
    pub radius_m: f32,
    pub strength: f32,
    pub splat_layer: usize,
    pub last_scattered: usize,
}

impl Default for WorldBrushState {
    fn default() -> Self {
        Self {
            brush_idx: 0,
            radius_m: 12.0,
            strength: 2.0,
            splat_layer: 1,
            last_scattered: 0,
        }
    }
}

impl WorldBrushState {
    pub fn brush_kind(&self, target_local_y: f32) -> TerrainBrushKind {
        match self.brush_idx {
            0 => TerrainBrushKind::Raise,
            1 => TerrainBrushKind::Lower,
            2 => TerrainBrushKind::Flatten(target_local_y),
            3 => TerrainBrushKind::Smooth,
            _ => TerrainBrushKind::ThermalErosion,
        }
    }
}

pub fn supported_brushes_summary() -> &'static str {
    "Sculpt | Splat | Foliage | Spline"
}

fn terrain_height_local_m(terrain: &TerrainDocument, idx: usize) -> f32 {
    (f32::from(terrain.heights_u16[idx]) / 65_535.0) * terrain.height_scale_m
}

fn encode_height_local_m(terrain: &TerrainDocument, h_local_m: f32) -> u16 {
    let scale = terrain.height_scale_m.max(0.1);
    ((h_local_m / scale).clamp(0.0, 1.0) * 65_535.0).round() as u16
}

fn terrain_cell_coords(terrain: &TerrainDocument, world_xz: [f32; 2]) -> (f32, f32) {
    let cs = terrain.cell_size_m.max(1e-3);
    (
        (world_xz[0] - terrain.origin[0]) / cs,
        (world_xz[1] - terrain.origin[2]) / cs,
    )
}

pub fn sample_terrain_y(terrain: &TerrainDocument, wx: f32, wz: f32) -> f32 {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    if w < 2 || d < 2 || terrain.heights_u16.len() < w * d {
        return terrain.origin[1];
    }
    let (u, v) = terrain_cell_coords(terrain, [wx, wz]);
    let u = u.clamp(0.0, (w - 1) as f32);
    let v = v.clamp(0.0, (d - 1) as f32);
    let x0 = (u.floor() as usize).min(w - 2);
    let z0 = (v.floor() as usize).min(d - 2);
    let fx = u - (x0 as f32);
    let fz = v - (z0 as f32);
    let h00 = terrain_height_local_m(terrain, z0 * w + x0);
    let h10 = terrain_height_local_m(terrain, z0 * w + x0 + 1);
    let h01 = terrain_height_local_m(terrain, (z0 + 1) * w + x0);
    let h11 = terrain_height_local_m(terrain, (z0 + 1) * w + x0 + 1);
    let hx0 = h00 + (h10 - h00) * fx;
    let hx1 = h01 + (h11 - h01) * fx;
    hx0 + (hx1 - hx0) * fz + terrain.origin[1]
}

fn terrain_normal_at(terrain: &TerrainDocument, gx: usize, gz: usize) -> [f32; 3] {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    let cs = terrain.cell_size_m.max(1e-3);
    let xm = gx.saturating_sub(1);
    let xp = (gx + 1).min(w - 1);
    let zm = gz.saturating_sub(1);
    let zp = (gz + 1).min(d - 1);
    let hx =
        terrain_height_local_m(terrain, gz * w + xp) - terrain_height_local_m(terrain, gz * w + xm);
    let hz =
        terrain_height_local_m(terrain, zp * w + gx) - terrain_height_local_m(terrain, zm * w + gx);
    let dx = (xp - xm).max(1) as f32 * cs;
    let dz = (zp - zm).max(1) as f32 * cs;
    let nx = -hx / dx;
    let nz = -hz / dz;
    let len = (nx * nx + 1.0 + nz * nz).sqrt().max(1e-5);
    [nx / len, 1.0 / len, nz / len]
}

pub fn apply_terrain_brush(
    terrain: &mut TerrainDocument,
    world_xz: [f32; 2],
    radius_m: f32,
    strength: f32,
    kind: TerrainBrushKind,
) {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    if w < 2 || d < 2 || terrain.heights_u16.len() < w * d {
        return;
    }
    let cs = terrain.cell_size_m.max(1e-3);
    let r = radius_m.max(cs);
    let src_m: Vec<f32> = (0..w * d)
        .map(|idx| terrain_height_local_m(terrain, idx))
        .collect();
    for gz in 0..d {
        let wz = terrain.origin[2] + (gz as f32) * cs;
        for gx in 0..w {
            let wx = terrain.origin[0] + (gx as f32) * cs;
            let dist = (wx - world_xz[0]).hypot(wz - world_xz[1]);
            if dist > r {
                continue;
            }
            let falloff = (1.0 - dist / r).clamp(0.0, 1.0).powi(2);
            let idx = gz * w + gx;
            let next_m = match kind {
                TerrainBrushKind::Raise => src_m[idx] + strength * falloff,
                TerrainBrushKind::Lower => src_m[idx] - strength * falloff,
                TerrainBrushKind::Flatten(target_y) => {
                    let alpha = (strength * falloff).clamp(0.0, 1.0);
                    src_m[idx] + (target_y - src_m[idx]) * alpha
                }
                TerrainBrushKind::Smooth | TerrainBrushKind::ThermalErosion => {
                    let mut sum = 0.0f32;
                    let mut cnt = 0usize;
                    for dz in -1isize..=1 {
                        for dx in -1isize..=1 {
                            let nx = (gx as isize + dx).clamp(0, (w - 1) as isize) as usize;
                            let nz = (gz as isize + dz).clamp(0, (d - 1) as isize) as usize;
                            sum += src_m[nz * w + nx];
                            cnt += 1;
                        }
                    }
                    let avg = sum / (cnt as f32);
                    let factor = if kind == TerrainBrushKind::ThermalErosion {
                        let diff = src_m[idx] - avg;
                        if diff.abs() > 0.1 {
                            (strength * falloff).clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    } else {
                        (strength * falloff).clamp(0.0, 1.0)
                    };
                    src_m[idx] + (avg - src_m[idx]) * factor
                }
            };
            terrain.heights_u16[idx] = encode_height_local_m(terrain, next_m);
        }
    }
}

pub fn paint_terrain_splat(
    terrain: &mut TerrainDocument,
    world_xz: [f32; 2],
    radius_m: f32,
    layer_idx: usize,
    strength: f32,
) {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    if w < 2 || d < 2 || layer_idx >= 8 || terrain.splat_weights.len() < w * d {
        return;
    }
    let cs = terrain.cell_size_m.max(1e-3);
    let r = radius_m.max(cs);
    for gz in 0..d {
        let wz = terrain.origin[2] + (gz as f32) * cs;
        for gx in 0..w {
            let wx = terrain.origin[0] + (gx as f32) * cs;
            let dist = (wx - world_xz[0]).hypot(wz - world_xz[1]);
            if dist > r {
                continue;
            }
            let alpha = ((1.0 - dist / r).powi(2) * strength).clamp(0.0, 1.0);
            let delta = (alpha * 255.0).round() as u16;
            let row = &mut terrain.splat_weights[gz * w + gx];
            let mut weights_f: [f32; 8] = std::array::from_fn(|i| f32::from(row[i]));
            weights_f[layer_idx] = (weights_f[layer_idx] + f32::from(delta)).min(255.0);
            let sum: f32 = weights_f.iter().sum();
            if sum > 1e-3 {
                for i in 0..8 {
                    row[i] = ((weights_f[i] / sum) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoliagePlacement {
    pub position: [f32; 3],
    pub yaw_rad: f32,
    pub scale: f32,
    pub slope_normal: [f32; 3],
}

pub fn scatter_foliage_brush(
    terrain: &TerrainDocument,
    center_xz: [f32; 2],
    radius_m: f32,
    count: usize,
    max_slope_deg: f32,
    mut rng: u64,
) -> Vec<FoliagePlacement> {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    let min_ny = max_slope_deg.to_radians().cos();
    let mut next_u = || -> f32 {
        rng ^= rng.wrapping_shl(13);
        rng ^= rng.wrapping_shr(7);
        rng ^= rng.wrapping_shl(17);
        if rng == 0 {
            rng = 1;
        }
        ((rng >> 40) as f32) / 16_777_216.0
    };
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let angle = next_u() * std::f32::consts::TAU;
        let rad = next_u().sqrt() * radius_m;
        let wx = center_xz[0] + angle.cos() * rad;
        let wz = center_xz[1] + angle.sin() * rad;
        let (u, v) = terrain_cell_coords(terrain, [wx, wz]);
        let gx = (u.round() as isize).clamp(0, (w.saturating_sub(1)) as isize) as usize;
        let gz = (v.round() as isize).clamp(0, (d.saturating_sub(1)) as isize) as usize;
        let norm = if w >= 2 && d >= 2 && terrain.heights_u16.len() >= w * d {
            terrain_normal_at(terrain, gx, gz)
        } else {
            [0.0, 1.0, 0.0]
        };
        if norm[1] < min_ny {
            continue;
        }
        let wy = sample_terrain_y(terrain, wx, wz);
        out.push(FoliagePlacement {
            position: [wx, wy, wz],
            yaw_rad: next_u() * std::f32::consts::TAU,
            scale: 0.75 + next_u() * 0.55,
            slope_normal: norm,
        });
    }
    out
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineKind {
    Road,
    River,
    Fence,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SplineCurve {
    pub kind: SplineKind,
    pub control_points: Vec<[f32; 3]>,
    pub width_m: f32,
}

impl SplineCurve {
    pub fn sample_catmull_rom(&self, steps_per_seg: usize) -> Vec<[f32; 3]> {
        if self.control_points.len() < 2 {
            return self.control_points.clone();
        }
        let steps = steps_per_seg.max(2);
        let pts = &self.control_points;
        let n = pts.len();
        let mut out = Vec::with_capacity((n - 1) * steps + 1);
        for i in 0..(n - 1) {
            let p0 = pts[i.saturating_sub(1)];
            let p1 = pts[i];
            let p2 = pts[i + 1];
            let p3 = pts[(i + 2).min(n - 1)];
            for s in 0..steps {
                let t = (s as f32) / (steps as f32);
                let t2 = t * t;
                let t3 = t2 * t;
                let mut p = [0.0f32; 3];
                for a in 0..3 {
                    p[a] = 0.5
                        * ((2.0 * p1[a])
                            + (-p0[a] + p2[a]) * t
                            + (2.0 * p0[a] - 5.0 * p1[a] + 4.0 * p2[a] - p3[a]) * t2
                            + (-p0[a] + 3.0 * p1[a] - 3.0 * p2[a] + p3[a]) * t3);
                }
                out.push(p);
            }
        }
        out.push(*pts.last().expect("len >= 2"));
        out
    }
}

pub fn carve_spline_into_terrain(terrain: &mut TerrainDocument, spline: &SplineCurve) {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    if w < 2 || d < 2 || terrain.heights_u16.len() < w * d || spline.kind == SplineKind::Fence {
        return;
    }
    let samples = spline.sample_catmull_rom(8);
    if samples.is_empty() {
        return;
    }
    let cs = terrain.cell_size_m.max(1e-3);
    let half_w = (spline.width_m * 0.5).max(cs);
    let shoulder = half_w + cs * 1.5;
    let depth_offset = if spline.kind == SplineKind::River {
        -1.2
    } else {
        0.0
    };

    for gz in 0..d {
        let wz = terrain.origin[2] + (gz as f32) * cs;
        for gx in 0..w {
            let wx = terrain.origin[0] + (gx as f32) * cs;
            let idx = gz * w + gx;
            let cur_m = terrain_height_local_m(terrain, idx);
            let mut best_d = f32::INFINITY;
            let mut best_y = cur_m;
            for sp in &samples {
                let dist = (wx - sp[0]).hypot(wz - sp[2]);
                if dist < best_d {
                    best_d = dist;
                    best_y = sp[1] + depth_offset - terrain.origin[1];
                }
            }
            if best_d <= shoulder {
                let blend = if best_d <= half_w {
                    1.0
                } else {
                    1.0 - ((best_d - half_w) / (shoulder - half_w)).clamp(0.0, 1.0)
                };
                let next_m = cur_m + (best_y - cur_m) * blend;
                terrain.heights_u16[idx] = encode_height_local_m(terrain, next_m);
            }
        }
    }
}

#[allow(dead_code)]
pub fn box_select_bodies(
    bodies: &[Body3DDocument],
    min_xz: [f32; 2],
    max_xz: [f32; 2],
) -> Vec<Uuid> {
    let lx = min_xz[0].min(max_xz[0]);
    let hx = min_xz[0].max(max_xz[0]);
    let lz = min_xz[1].min(max_xz[1]);
    let hz = min_xz[1].max(max_xz[1]);
    bodies
        .iter()
        .filter(|b| {
            b.center[0] >= lx && b.center[0] <= hx && b.center[2] >= lz && b.center[2] <= hz
        })
        .map(|b| b.id)
        .collect()
}

pub fn snap_body_to_terrain(body: &mut Body3DDocument, terrain: &TerrainDocument) {
    let ground_y = sample_terrain_y(terrain, body.center[0], body.center[2]);
    body.center[1] = ground_y + body.half_extents[1] * body.scale[1].abs();
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_scene::{ColliderShape3D, TerrainLayerMaterial};

    #[test]
    fn terrain_brushes_foliage_spline_carve_box_select_and_snap_work() {
        let mut terrain = TerrainDocument {
            id: Uuid::from_u128(99),
            name: "EditorWorld".into(),
            origin: [-16.0, 0.0, -16.0],
            grid_width: 17,
            grid_depth: 17,
            cell_size_m: 2.0,
            height_scale_m: 65.535,
            heights_u16: vec![0; 17 * 17],
            splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 17 * 17],
            hole_mask: vec![],
            layers: vec![TerrainLayerMaterial {
                name: "Grass".into(),
                albedo: [0.25, 0.5, 0.2],
                roughness: 0.85,
                metallic: 0.0,
                uv_scale: 1.0,
                height_contrast: 1.0,
                slope_rock_weight: 0.0,
            }],
        };
        apply_terrain_brush(&mut terrain, [0.0, 0.0], 6.0, 4.0, TerrainBrushKind::Raise);
        assert!(sample_terrain_y(&terrain, 0.0, 0.0) > 3.5);

        paint_terrain_splat(&mut terrain, [0.0, 0.0], 6.0, 2, 0.8);
        let center_w = terrain.splat_weights[8 * 17 + 8];
        let sum_u16: u16 = center_w.iter().map(|&v| u16::from(v)).sum();
        assert!(center_w[2] > 70 && (250..=260).contains(&sum_u16));

        let road = SplineCurve {
            kind: SplineKind::Road,
            control_points: vec![[-10.0, 0.5, 0.0], [0.0, 0.5, 0.0], [10.0, 0.5, 0.0]],
            width_m: 4.0,
        };
        carve_spline_into_terrain(&mut terrain, &road);
        assert!((sample_terrain_y(&terrain, 0.0, 0.0) - 0.5).abs() < 0.15);

        let scattered = scatter_foliage_brush(&terrain, [0.0, 0.0], 8.0, 24, 45.0, 42);
        assert!(!scattered.is_empty());

        let mut body = Body3DDocument {
            id: Uuid::from_u128(1),
            name: "Crate".into(),
            half_extents: [0.5, 1.0, 0.5],
            center: [0.0, 10.0, 0.0],
            dynamic: false,
            asset: None,
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            shape: ColliderShape3D::Box,
            active: true,
            tags: vec![],
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        };
        snap_body_to_terrain(&mut body, &terrain);
        assert!((body.center[1] - 1.5).abs() < 0.2);

        let selected = box_select_bodies(&[body], [-2.0, -2.0], [2.0, 2.0]);
        assert_eq!(selected, vec![Uuid::from_u128(1)]);
    }
}

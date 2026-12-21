//! Exact triangle-mesh heightfield collider with seamless internal-edge normals,
//! cave/tunnel hole masking, 3D primitive narrowphase (`Sphere`, `Capsule`, `Box`),
//! and DDA grid raycasting.

use super::{
    body::{Aabb3, Body3D},
    collision::{ContactManifold, ContactPoint},
    materials::{Material3D, PairMaterial},
    obb,
};
use crate::Vec3;
use glam::Mat3;
use luxury_scene::{ColliderShape3D, TerrainDocument};

const HOLE_DISCARD_THRESHOLD: u8 = 128;

/// Static terrain heightfield collider backing open-world landscapes and cave cutouts.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightfieldCollider {
    /// World-local minimum `(x, base_y, z)` corner in meters (shifted by FloatingOrigin).
    pub origin: [f32; 3],
    pub grid_width: u32,
    pub grid_depth: u32,
    pub cell_size_m: f32,
    pub height_scale_m: f32,
    /// Decoded heights in meters (`len == grid_width * grid_depth`).
    pub heights_m: Vec<f32>,
    /// Per-cell hole flags (`len == (grid_width - 1) * (grid_depth - 1)`, or empty).
    pub hole_mask: Vec<u8>,
    pub material: Material3D,
    pub min_y: f32,
    pub max_y: f32,
}

impl HeightfieldCollider {
    /// Builds a runtime [`HeightfieldCollider`] from a validated [`TerrainDocument`].
    pub fn from_document(doc: &TerrainDocument, world_offset_m: [f64; 3]) -> Self {
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        let heights_m: Vec<f32> = doc
            .heights_u16
            .iter()
            .map(|&h| {
                let y = (f32::from(h) / 65535.0) * doc.height_scale_m;
                min_h = min_h.min(y);
                max_h = max_h.max(y);
                y
            })
            .collect();
        if !min_h.is_finite() {
            min_h = 0.0;
            max_h = 0.0;
        }
        let origin = [
            (f64::from(doc.origin[0]) - world_offset_m[0]) as f32,
            (f64::from(doc.origin[1]) - world_offset_m[1]) as f32,
            (f64::from(doc.origin[2]) - world_offset_m[2]) as f32,
        ];
        Self {
            origin,
            grid_width: doc.grid_width,
            grid_depth: doc.grid_depth,
            cell_size_m: doc.cell_size_m,
            height_scale_m: doc.height_scale_m,
            heights_m,
            hole_mask: doc.hole_mask.clone(),
            material: Material3D::SOIL,
            min_y: origin[1] + min_h,
            max_y: origin[1] + max_h,
        }
    }

    pub fn recenter(&mut self, shift: [f32; 3]) {
        self.origin[0] -= shift[0];
        self.origin[1] -= shift[1];
        self.origin[2] -= shift[2];
        self.min_y -= shift[1];
        self.max_y -= shift[1];
    }

    pub fn aabb(&self) -> Aabb3 {
        let size_x = (self.grid_width.saturating_sub(1) as f32) * self.cell_size_m;
        let size_z = (self.grid_depth.saturating_sub(1) as f32) * self.cell_size_m;
        Aabb3 {
            min: [self.origin[0], self.min_y - 1.0, self.origin[2]],
            max: [
                self.origin[0] + size_x,
                self.max_y + 1.0,
                self.origin[2] + size_z,
            ],
        }
    }

    #[inline]
    pub fn vertex_y(&self, ix: u32, iz: u32) -> f32 {
        let cx = ix.min(self.grid_width.saturating_sub(1));
        let cz = iz.min(self.grid_depth.saturating_sub(1));
        let idx = (cz as usize) * (self.grid_width as usize) + (cx as usize);
        self.origin[1] + self.heights_m.get(idx).copied().unwrap_or(0.0)
    }

    #[inline]
    pub fn vertex_pos(&self, ix: u32, iz: u32) -> Vec3 {
        Vec3::new(
            self.origin[0] + (ix as f32) * self.cell_size_m,
            self.vertex_y(ix, iz),
            self.origin[2] + (iz as f32) * self.cell_size_m,
        )
    }

    #[inline]
    pub fn is_cell_hole(&self, ix: u32, iz: u32) -> bool {
        if self.hole_mask.is_empty() {
            return false;
        }
        let cells_x = self.grid_width.saturating_sub(1);
        let cells_z = self.grid_depth.saturating_sub(1);
        if ix >= cells_x || iz >= cells_z {
            return true;
        }
        let idx = (iz as usize) * (cells_x as usize) + (ix as usize);
        self.hole_mask.get(idx).copied().unwrap_or(0) >= HOLE_DISCARD_THRESHOLD
    }

    /// Samples exact bilinear-triangulated terrain Y at `(x, z)`, or `None` outside bounds or in a cave hole.
    pub fn sample_height(&self, x: f32, z: f32) -> Option<f32> {
        let (ix, iz, fx, fz) = self.locate_cell(x, z)?;
        if self.is_cell_hole(ix, iz) {
            return None;
        }
        let h00 = self.vertex_y(ix, iz);
        let h10 = self.vertex_y(ix + 1, iz);
        let h01 = self.vertex_y(ix, iz + 1);
        let h11 = self.vertex_y(ix + 1, iz + 1);
        let h = if fx + fz <= 1.0 {
            h00 + (h10 - h00) * fx + (h01 - h00) * fz
        } else {
            h11 + (h01 - h11) * (1.0 - fx) + (h10 - h11) * (1.0 - fz)
        };
        Some(h)
    }

    /// Samples the upward triangle normal at `(x, z)`, or `None` outside bounds or in a cave hole.
    pub fn sample_normal(&self, x: f32, z: f32) -> Option<Vec3> {
        let (ix, iz, fx, fz) = self.locate_cell(x, z)?;
        if self.is_cell_hole(ix, iz) {
            return None;
        }
        let [a, b, c] = self.cell_triangle(ix, iz, fx + fz > 1.0);
        let mut n = (b - a).cross(c - a);
        if n.y < 0.0 {
            n = -n;
        }
        Some(n.normalize_or_zero())
    }

    #[inline]
    fn locate_cell(&self, x: f32, z: f32) -> Option<(u32, u32, f32, f32)> {
        let cells_x = self.grid_width.checked_sub(1)?.max(1);
        let cells_z = self.grid_depth.checked_sub(1)?.max(1);
        let gx = (x - self.origin[0]) / self.cell_size_m;
        let gz = (z - self.origin[2]) / self.cell_size_m;
        if !gx.is_finite()
            || !gz.is_finite()
            || gx < 0.0
            || gz < 0.0
            || gx > cells_x as f32
            || gz > cells_z as f32
        {
            return None;
        }
        let ix = (gx.floor() as u32).min(cells_x - 1);
        let iz = (gz.floor() as u32).min(cells_z - 1);
        Some((
            ix,
            iz,
            (gx - ix as f32).clamp(0.0, 1.0),
            (gz - iz as f32).clamp(0.0, 1.0),
        ))
    }

    #[inline]
    fn cell_triangle(&self, ix: u32, iz: u32, upper: bool) -> [Vec3; 3] {
        if !upper {
            [
                self.vertex_pos(ix, iz),
                self.vertex_pos(ix, iz + 1),
                self.vertex_pos(ix + 1, iz),
            ]
        } else {
            [
                self.vertex_pos(ix + 1, iz + 1),
                self.vertex_pos(ix + 1, iz),
                self.vertex_pos(ix, iz + 1),
            ]
        }
    }
}

/// Builds a [`ContactManifold`] between dynamic/character `body` (at `idx_a`) and `hf` (`idx_b`).
pub fn collide_body_with_heightfield(
    idx_a: usize,
    body: &Body3D,
    idx_b: usize,
    hf: &HeightfieldCollider,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    if !body.active || !body.aabb.overlaps(&hf.aabb().inflated(0.15)) {
        return None;
    }
    let mat = PairMaterial::combine(body.material, hf.material);
    match body.shape {
        ColliderShape3D::Sphere | ColliderShape3D::Capsule => {
            collide_capsule_or_sphere(idx_a, body, idx_b, hf, mat, overlap_eps)
        }
        ColliderShape3D::Box => collide_box(idx_a, body, idx_b, hf, mat, overlap_eps),
    }
}

fn collide_capsule_or_sphere(
    idx_a: usize,
    body: &Body3D,
    idx_b: usize,
    hf: &HeightfieldCollider,
    mat: PairMaterial,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let (seg0, seg1, radius) = obb::capsule_segment_and_radius(body);
    let min_x = seg0.x.min(seg1.x) - radius - overlap_eps.max(0.0);
    let max_x = seg0.x.max(seg1.x) + radius + overlap_eps.max(0.0);
    let min_z = seg0.z.min(seg1.z) - radius - overlap_eps.max(0.0);
    let max_z = seg0.z.max(seg1.z) + radius + overlap_eps.max(0.0);
    let (ix0, ix1, iz0, iz1) = cell_range_for_xz(hf, min_x, max_x, min_z, max_z)?;

    let mut best_pen = overlap_eps;
    let mut best_normal = Vec3::Y;
    let mut best_pt_a = Vec3::ZERO;
    let mut best_pt_b = Vec3::ZERO;

    for iz in iz0..=iz1 {
        for ix in ix0..=ix1 {
            if hf.is_cell_hole(ix, iz) {
                continue;
            }
            for upper in [false, true] {
                let [a, b, c] = hf.cell_triangle(ix, iz, upper);
                let tri_n = (b - a).cross(c - a).normalize_or_zero();
                let seg_pt = closest_point_on_segment_to_triangle(seg0, seg1, a, b, c);
                let (closest, interior) = closest_point_on_triangle(seg_pt, a, b, c);
                let delta = seg_pt - closest;
                let dist = delta.length();
                let pen = radius - dist;
                if pen <= best_pen {
                    continue;
                }
                let mut n = if dist > 1e-6 { delta / dist } else { tri_n };
                // Anti-snag internal edge filter: interior triangle contacts or contacts where
                // the segment center is already above the surface use the smooth face normal.
                if interior || (n.y < tri_n.y && tri_n.y > 0.4 && delta.dot(tri_n) >= -0.02) {
                    n = tri_n;
                }
                if n.y < 0.0 && seg_pt.y >= closest.y - 0.02 {
                    n = -n;
                }
                best_pen = pen;
                best_normal = n;
                best_pt_b = closest;
                best_pt_a = seg_pt - n * radius;
            }
        }
    }

    if best_pen <= overlap_eps {
        return None;
    }
    let mut manifold = ContactManifold::empty(idx_a, idx_b, best_normal, mat);
    manifold.push_point(ContactPoint {
        world_point_a: best_pt_a,
        world_point_b: best_pt_b,
        penetration: best_pen,
    });
    Some(manifold)
}

fn collide_box(
    idx_a: usize,
    body: &Body3D,
    idx_b: usize,
    hf: &HeightfieldCollider,
    mat: PairMaterial,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let center = Vec3::from(body.position);
    let half = Vec3::from(body.effective_half_extents());
    let axes = Mat3::from_quat(body.rotation);
    let mut corners = [Vec3::ZERO; 8];
    for (i, slot) in corners.iter_mut().enumerate() {
        let sx = if i & 1 == 0 { -half.x } else { half.x };
        let sy = if i & 2 == 0 { -half.y } else { half.y };
        let sz = if i & 4 == 0 { -half.z } else { half.z };
        *slot = center + axes.x_axis * sx + axes.y_axis * sy + axes.z_axis * sz;
    }

    let mut contacts = Vec::with_capacity(8);
    let mut normal_sum = Vec3::ZERO;
    for corner in corners {
        let Some(ground_y) = hf.sample_height(corner.x, corner.z) else {
            continue;
        };
        let n = hf.sample_normal(corner.x, corner.z).unwrap_or(Vec3::Y);
        let pen = (ground_y - corner.y) * n.y.max(0.2);
        if pen > overlap_eps {
            contacts.push(ContactPoint {
                world_point_a: corner,
                world_point_b: Vec3::new(corner.x, ground_y, corner.z),
                penetration: pen,
            });
            normal_sum += n * pen;
        }
    }
    if contacts.is_empty() {
        return None;
    }
    let avg_normal = normal_sum.normalize_or_zero();
    let manifold_normal = if avg_normal.length_squared() > 0.5 {
        avg_normal
    } else {
        Vec3::Y
    };
    contacts.sort_by(|a, b| b.penetration.total_cmp(&a.penetration));
    let mut manifold = ContactManifold::empty(idx_a, idx_b, manifold_normal, mat);
    for pt in contacts.into_iter().take(4) {
        manifold.push_point(pt);
    }
    Some(manifold)
}

/// Exact DDA grid raycast against [`HeightfieldCollider`], respecting cave holes.
pub fn raycast_heightfield(
    origin: [f32; 3],
    unit_dir: [f32; 3],
    max_distance: f32,
    hf: &HeightfieldCollider,
) -> Option<(f32, [f32; 3])> {
    let cells_x = hf.grid_width.checked_sub(1)?;
    let cells_z = hf.grid_depth.checked_sub(1)?;
    if cells_x == 0 || cells_z == 0 {
        return None;
    }
    let aabb = hf.aabb();
    let (mut t_min, mut t_max) = (0.0_f32, max_distance);
    for axis in 0..3 {
        let o = origin[axis];
        let d = unit_dir[axis];
        if d.abs() < 1e-8 {
            if o < aabb.min[axis] || o > aabb.max[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (aabb.min[axis] - o) * inv;
            let mut t1 = (aabb.max[axis] - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return None;
            }
        }
    }

    let ray_o = Vec3::from(origin);
    let ray_d = Vec3::from(unit_dir);
    let start_p = ray_o + ray_d * t_min;
    let end_p = ray_o + ray_d * t_max;
    let min_x = start_p.x.min(end_p.x) - hf.cell_size_m;
    let max_x = start_p.x.max(end_p.x) + hf.cell_size_m;
    let min_z = start_p.z.min(end_p.z) - hf.cell_size_m;
    let max_z = start_p.z.max(end_p.z) + hf.cell_size_m;
    let (ix0, ix1, iz0, iz1) = cell_range_for_xz(hf, min_x, max_x, min_z, max_z)?;

    let mut best_t = max_distance + 1.0;
    let mut best_n = [0.0_f32, 1.0, 0.0];
    for iz in iz0..=iz1 {
        for ix in ix0..=ix1 {
            if hf.is_cell_hole(ix, iz) {
                continue;
            }
            for upper in [false, true] {
                let [a, b, c] = hf.cell_triangle(ix, iz, upper);
                if let Some((t, n)) = intersect_ray_triangle(ray_o, ray_d, a, b, c)
                    && t >= 0.0
                    && t < best_t
                    && t <= max_distance
                {
                    best_t = t;
                    let up_n = if n.y < 0.0 { -n } else { n };
                    best_n = up_n.to_array();
                }
            }
        }
    }
    (best_t <= max_distance).then_some((best_t, best_n))
}

#[inline]
fn cell_range_for_xz(
    hf: &HeightfieldCollider,
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
) -> Option<(u32, u32, u32, u32)> {
    let cells_x = hf.grid_width.checked_sub(1)?;
    let cells_z = hf.grid_depth.checked_sub(1)?;
    if cells_x == 0 || cells_z == 0 {
        return None;
    }
    let gx0 = ((min_x - hf.origin[0]) / hf.cell_size_m).floor();
    let gx1 = ((max_x - hf.origin[0]) / hf.cell_size_m).floor();
    let gz0 = ((min_z - hf.origin[2]) / hf.cell_size_m).floor();
    let gz1 = ((max_z - hf.origin[2]) / hf.cell_size_m).floor();
    if gx1 < 0.0 || gz1 < 0.0 || gx0 >= cells_x as f32 || gz0 >= cells_z as f32 {
        return None;
    }
    let ix0 = (gx0.max(0.0) as u32).min(cells_x - 1);
    let ix1 = (gx1.max(0.0) as u32).min(cells_x - 1);
    let iz0 = (gz0.max(0.0) as u32).min(cells_z - 1);
    let iz1 = (gz1.max(0.0) as u32).min(cells_z - 1);
    Some((ix0, ix1, iz0, iz1))
}

fn closest_point_on_segment_to_triangle(seg0: Vec3, seg1: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    if (seg1 - seg0).length_squared() <= 1e-10 {
        return seg0;
    }
    // Evaluate endpoints, midpoint, and triangle-plane intersection along segment.
    let n = (b - a).cross(c - a).normalize_or_zero();
    let mut best_p = seg0;
    let mut best_d2 = f32::INFINITY;
    let mut candidates = [seg0, seg1, (seg0 + seg1) * 0.5, seg0];
    let denom = (seg1 - seg0).dot(n);
    if denom.abs() > 1e-6 {
        let t = ((a - seg0).dot(n) / denom).clamp(0.0, 1.0);
        candidates[3] = seg0 + (seg1 - seg0) * t;
    }
    for p in candidates {
        let (q, _) = closest_point_on_triangle(p, a, b, c);
        let d2 = (p - q).length_squared();
        if d2 < best_d2 {
            best_d2 = d2;
            best_p = p;
        }
    }
    best_p
}

/// Returns `(closest_point, is_strictly_interior)` on triangle `(a, b, c)` to `p`.
pub(super) fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, bool) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, false);
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, false);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, false);
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, false);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, false);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, false);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, true)
}

pub(super) fn intersect_ray_triangle(
    origin: Vec3,
    dir: Vec3,
    a: Vec3,
    b: Vec3,
    c: Vec3,
) -> Option<(f32, Vec3)> {
    let e1 = b - a;
    let e2 = c - a;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-7 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    (t >= 0.0).then(|| (t, e1.cross(e2).normalize_or_zero()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_scene::{TerrainLayerMaterial, Uuid};

    fn test_slope_terrain(with_center_hole: bool) -> TerrainDocument {
        let w = 17_u32;
        let d = 17_u32;
        let mut heights = Vec::with_capacity((w * d) as usize);
        for z in 0..d {
            for x in 0..w {
                // Smooth hill sloping up along +X: 0m to 8m across 32m.
                let t = (x as f32) / ((w - 1) as f32);
                let u16_h = (t * 0.25 * 65535.0).round().clamp(0.0, 65535.0) as u16;
                let _ = z;
                heights.push(u16_h);
            }
        }
        let mut hole_mask = Vec::new();
        if with_center_hole {
            hole_mask = vec![0_u8; ((w - 1) * (d - 1)) as usize];
            for iz in 7..=9 {
                for ix in 7..=9 {
                    hole_mask[(iz * (w - 1) + ix) as usize] = 255;
                }
            }
        }
        TerrainDocument {
            id: Uuid::from_u128(100),
            name: "test-terrain".into(),
            origin: [0.0, 0.0, 0.0],
            grid_width: w,
            grid_depth: d,
            cell_size_m: 2.0,
            height_scale_m: 32.0,
            heights_u16: heights,
            splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; (w * d) as usize],
            hole_mask,
            layers: vec![TerrainLayerMaterial {
                name: "grass".into(),
                albedo: [0.3, 0.55, 0.2],
                roughness: 0.85,
                metallic: 0.0,
                uv_scale: 1.0,
                height_contrast: 2.5,
                slope_rock_weight: 0.0,
            }],
        }
    }

    #[test]
    fn heightfield_sphere_rolls_downhill_and_falls_into_cave_hole() {
        let hf = HeightfieldCollider::from_document(&test_slope_terrain(true), [0.0; 3]);
        assert!(hf.sample_height(2.0, 2.0).is_some());
        assert!(hf.sample_height(15.0, 15.0).is_none()); // cave hole!

        let hit = raycast_heightfield([4.0, 20.0, 4.0], [0.0, -1.0, 0.0], 40.0, &hf)
            .expect("ray hits slope");
        assert!(hit.0 > 15.0 && hit.1[1] > 0.9);
        assert!(raycast_heightfield([15.0, 20.0, 15.0], [0.0, -1.0, 0.0], 40.0, &hf).is_none());

        let mut world = super::super::World3D::new();
        let char_id = Uuid::from_u128(1);
        let ball_id = Uuid::from_u128(2);
        let mut char_body = Body3D::dynamic_box([4.0, 2.5, 4.0], [0.35, 0.9, 0.35]);
        char_body.shape = ColliderShape3D::Capsule;
        char_body.sync_aabb();
        world.insert(char_id, char_body).unwrap();
        world.set_character(char_id, 5.0).unwrap();

        let mut ball = Body3D::dynamic_box([20.0, 6.0, 4.0], [0.5, 0.5, 0.5]);
        ball.shape = ColliderShape3D::Sphere;
        ball.sync_aabb();
        world.insert(ball_id, ball).unwrap();
        world.set_terrain(Some(hf));

        let step = std::time::Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..90 {
            world
                .step(
                    step,
                    super::super::Move3D {
                        right: true,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let b = world.body(ball_id).unwrap();
        // Ball rolls downhill toward -X cleanly on the heightfield without sinking below terrain.
        assert!(
            b.position[0] < 19.5,
            "ball rolled downhill x={}",
            b.position[0]
        );
        assert!(
            b.position[1] > 0.0,
            "ball stayed supported by slope y={}",
            b.position[1]
        );

        // Teleport character above cave hole (15.0, 15.0) and verify free-fall below terrain!
        let mut ch = world.body(char_id).unwrap();
        ch.set_position_vec(Vec3::new(15.0, 3.0, 15.0));
        world.bodies.insert(char_id, ch);
        world.grounded = false;
        world.vertical_velocity = 0.0;
        for _ in 0..90 {
            world.step(step, Default::default()).unwrap();
        }
        let ch_after = world.body(char_id).unwrap();
        assert!(
            ch_after.position[1] < -1.0,
            "character fell through cave hole y={}",
            ch_after.position[1]
        );
    }
}

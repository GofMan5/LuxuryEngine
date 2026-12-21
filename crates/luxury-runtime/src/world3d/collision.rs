//! Broadphase Sweep-and-Prune, exact 3D narrowphase `ContactManifold` generation
//! (`Box`/OBB, `Sphere`, `Capsule`), internal-edge seam filtering, and Continuous
//! Collision Detection (Conservative Advancement TOI) against tunneling.

use super::{
    body::{Aabb3, Body3D},
    bvh::DynamicBvh,
    materials::PairMaterial,
    obb,
};
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::ColliderShape3D;

const FACE_AXIS_BIAS: f32 = 1.01;
const EDGE_AXIS_TOL: f32 = 1e-4;
const CLIP_EPS: f32 = 1e-5;
const SEAM_Y_TOL: f32 = 2.5e-3;
const SEAM_XZ_PAD: f32 = 0.05;

/// Single world-space contact feature in a [`ContactManifold`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactPoint {
    /// Contact point on body A's surface in world coordinates.
    pub world_point_a: Vec3,
    /// Contact point on body B's surface in world coordinates.
    pub world_point_b: Vec3,
    /// Penetration depth along manifold `normal` (`> 0` means overlapping).
    pub penetration: f32,
}

/// Contact manifold between body `idx_a` and body `idx_b`.
///
/// Convention: `normal` is unit-length and points **from B toward A**
/// (displacing A by `+normal * penetration` separates A out of B).
#[derive(Debug, Clone, Copy)]
pub struct ContactManifold {
    pub idx_a: usize,
    pub idx_b: usize,
    pub normal: Vec3,
    pub points: [ContactPoint; 4],
    pub point_count: usize,
    pub material: PairMaterial,
}

impl ContactManifold {
    pub fn empty(idx_a: usize, idx_b: usize, normal: Vec3, material: PairMaterial) -> Self {
        let zero_pt = ContactPoint {
            world_point_a: Vec3::ZERO,
            world_point_b: Vec3::ZERO,
            penetration: 0.0,
        };
        Self {
            idx_a,
            idx_b,
            normal,
            points: [zero_pt; 4],
            point_count: 0,
            material,
        }
    }

    pub fn push_point(&mut self, pt: ContactPoint) {
        if self.point_count < 4 {
            self.points[self.point_count] = pt;
            self.point_count += 1;
        }
    }

    pub fn max_penetration(&self) -> f32 {
        self.points[..self.point_count]
            .iter()
            .map(|p| p.penetration)
            .fold(0.0_f32, f32::max)
    }
}

/// Deterministic X-axis Sweep-and-Prune broadphase collecting active candidate pairs `(i, j)` with `i < j`.
pub fn collect_broadphase_pairs(bodies: &[Body3D], margin: f32) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, Aabb3)> = bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| b.active)
        .map(|(i, b)| (i, b.aabb.inflated(margin)))
        .collect();
    order.sort_by(|a, b| {
        a.1.min[0]
            .total_cmp(&b.1.min[0])
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut pairs = Vec::new();
    for a_pos in 0..order.len() {
        let (ia, ref aabb_a) = order[a_pos];
        let ba = &bodies[ia];
        for (ib, aabb_b) in order.iter().skip(a_pos + 1) {
            if aabb_b.min[0] > aabb_a.max[0] {
                break;
            }
            let bb = &bodies[*ib];
            if !ba.dynamic && !bb.dynamic {
                continue;
            }
            if (ba.sleeping || !ba.dynamic) && (bb.sleeping || !bb.dynamic) {
                continue;
            }
            if !ba.collision_filter.interacts(bb.collision_filter) {
                continue;
            }
            if aabb_a.min[1] <= aabb_b.max[1]
                && aabb_a.max[1] >= aabb_b.min[1]
                && aabb_a.min[2] <= aabb_b.max[2]
                && aabb_a.max[2] >= aabb_b.min[2]
            {
                let pair = if ia < *ib { (ia, *ib) } else { (*ib, ia) };
                pairs.push(pair);
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// Zero-allocation BVH broadphase writing unique sorted candidate pairs into `pairs`.
/// For large worlds (`>= 1024` bodies), partitions query ranges across scoped worker lanes.
pub fn collect_broadphase_pairs_bvh_into(
    bodies: &[Body3D],
    bvh: &DynamicBvh,
    margin: f32,
    hits: &mut Vec<u32>,
    pairs: &mut Vec<(usize, usize)>,
) {
    pairs.clear();
    if bodies.len() < 128 || bvh.leaf_count() == 0 {
        pairs.extend(collect_broadphase_pairs(bodies, margin));
        return;
    }
    let collect_range =
        |start: usize, end: usize, local_hits: &mut Vec<u32>, out: &mut Vec<(usize, usize)>| {
            for (offset, ba) in bodies[start..end].iter().enumerate() {
                let ia = start + offset;
                if !ba.active || !ba.dynamic || ba.sleeping {
                    continue;
                }
                let region = ba.aabb.inflated(margin);
                bvh.query_aabb(&region, local_hits);
                for &raw_b in local_hits.iter() {
                    let ib = raw_b as usize;
                    if ib == ia || ib >= bodies.len() {
                        continue;
                    }
                    let bb = &bodies[ib];
                    if !bb.active || !ba.collision_filter.interacts(bb.collision_filter) {
                        continue;
                    }
                    if bb.dynamic && !bb.sleeping && ib < ia {
                        continue;
                    }
                    if region.overlaps(&bb.aabb.inflated(margin)) {
                        let pair = if ia < ib { (ia, ib) } else { (ib, ia) };
                        out.push(pair);
                    }
                }
            }
        };

    let hw = luxury_core::JobPool::global().worker_count();
    if bodies.len() >= 1024 && hw >= 2 {
        let lanes = hw.min(bodies.len() / 256).min(8);
        let chunk = bodies.len().div_ceil(lanes);
        let mut lane_pairs: Vec<Vec<(usize, usize)>> = Vec::with_capacity(lanes);
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(lanes.saturating_sub(1));
            for lane in 1..lanes {
                let s = lane * chunk;
                let e = (s + chunk).min(bodies.len());
                if s >= e {
                    break;
                }
                handles.push(scope.spawn(move || {
                    let mut local_hits = Vec::with_capacity(16);
                    let mut local_out = Vec::new();
                    collect_range(s, e, &mut local_hits, &mut local_out);
                    local_out
                }));
            }
            collect_range(0, chunk.min(bodies.len()), hits, pairs);
            for h in handles {
                if let Ok(part) = h.join() {
                    lane_pairs.push(part);
                }
            }
        });
        for part in lane_pairs {
            pairs.extend(part);
        }
    } else {
        collect_range(0, bodies.len(), hits, pairs);
    }
    if pairs.len() > 1 {
        pairs.sort_unstable();
        pairs.dedup();
    }
}

/// Computes minimum translation vector pushing `moving` out of `obstacle`, or `None`.
pub fn compute_pair_mtv(moving: &Body3D, obstacle: &Body3D, eps: f32) -> Option<Vec3> {
    if !moving.aabb.overlaps(&obstacle.aabb) {
        return None;
    }
    let m = build_pair_manifold(0, moving, 1, obstacle, eps)?;
    let depth = m.max_penetration();
    (depth > eps).then_some(m.normal * depth)
}

/// Exact narrowphase manifold for any collider pair (`Box`, `Sphere`, `Capsule`).
pub fn build_pair_manifold(
    idx_a: usize,
    a: &Body3D,
    idx_b: usize,
    b: &Body3D,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let mat = PairMaterial::combine(a.material, b.material);
    match (a.shape, b.shape) {
        (ColliderShape3D::Box, ColliderShape3D::Box) => {
            obb_vs_obb_manifold(idx_a, a, idx_b, b, mat, overlap_eps)
        }
        (ColliderShape3D::Sphere | ColliderShape3D::Capsule, ColliderShape3D::Box) => {
            capsule_vs_obb_manifold(idx_a, a, idx_b, b, mat, overlap_eps)
        }
        (ColliderShape3D::Box, ColliderShape3D::Sphere | ColliderShape3D::Capsule) => {
            let mut flipped = capsule_vs_obb_manifold(idx_b, b, idx_a, a, mat, overlap_eps)?;
            flipped.idx_a = idx_a;
            flipped.idx_b = idx_b;
            flipped.normal = -flipped.normal;
            for pt in &mut flipped.points[..flipped.point_count] {
                std::mem::swap(&mut pt.world_point_a, &mut pt.world_point_b);
            }
            Some(flipped)
        }
        (
            ColliderShape3D::Sphere | ColliderShape3D::Capsule,
            ColliderShape3D::Sphere | ColliderShape3D::Capsule,
        ) => capsule_vs_capsule_manifold(idx_a, a, idx_b, b, mat, overlap_eps),
    }
}

/// BVH-accelerated seam filtering (`O(log N)` per manifold when `bvh` is provided).
pub fn filter_coplanar_seams_with_bvh(
    manifolds: &mut [ContactManifold],
    bodies: &[Body3D],
    bvh: Option<&DynamicBvh>,
    hits: &mut Vec<u32>,
) {
    for m in manifolds.iter_mut() {
        let a = &bodies[m.idx_a];
        let b = &bodies[m.idx_b];
        let (dyn_body, stat_body, dyn_is_a) = match (a.dynamic, b.dynamic) {
            (true, false) => (a, b, true),
            (false, true) => (b, a, false),
            _ => continue,
        };
        if dyn_body.shape == ColliderShape3D::Box && !obb::is_identity_quat(stat_body.rotation) {
            continue;
        }
        // Normal pointing out of static into dynamic:
        let n_out = if dyn_is_a { m.normal } else { -m.normal };
        if n_out.y >= 0.7 || n_out.y < -0.25 {
            continue;
        }
        let stat_top = stat_body.aabb.max[1];
        let dyn_bottom = dyn_body.aabb.min[1];
        if (dyn_bottom - stat_top).abs() > 0.12 {
            continue;
        }
        let mut bridged = false;
        for pt in &m.points[..m.point_count] {
            let p = if dyn_is_a {
                pt.world_point_b
            } else {
                pt.world_point_a
            };
            let px = p.x + n_out.x * 0.02;
            let pz = p.z + n_out.z * 0.02;
            let check_other = |idx: usize| -> bool {
                if idx == m.idx_a || idx == m.idx_b {
                    return false;
                }
                let other = &bodies[idx];
                other.active
                    && !other.dynamic
                    && (other.aabb.max[1] - stat_top).abs() <= SEAM_Y_TOL
                    && px >= other.aabb.min[0] - SEAM_XZ_PAD
                    && px <= other.aabb.max[0] + SEAM_XZ_PAD
                    && pz >= other.aabb.min[2] - SEAM_XZ_PAD
                    && pz <= other.aabb.max[2] + SEAM_XZ_PAD
            };
            let found = if let Some(tree) = bvh {
                let probe = Aabb3 {
                    min: [px - SEAM_XZ_PAD, stat_top - SEAM_Y_TOL, pz - SEAM_XZ_PAD],
                    max: [px + SEAM_XZ_PAD, stat_top + SEAM_Y_TOL, pz + SEAM_XZ_PAD],
                };
                tree.query_aabb(&probe, hits);
                hits.iter().any(|&idx| check_other(idx as usize))
            } else {
                (0..bodies.len()).any(check_other)
            };
            if found {
                bridged = true;
                break;
            }
        }
        if bridged {
            let vert_pen = (stat_top - dyn_bottom).max(0.0);
            if vert_pen <= 0.0 {
                m.point_count = 0;
            } else {
                m.normal = if dyn_is_a { Vec3::Y } else { -Vec3::Y };
                for pt in &mut m.points[..m.point_count] {
                    pt.penetration = vert_pen;
                }
            }
        }
    }
}

/// BVH-accelerated Conservative Advancement TOI query (`O(log N)` broadphase).
pub fn find_first_toi_with_bvh(
    body_idx: usize,
    bodies: &[Body3D],
    bvh: Option<&DynamicBvh>,
    hits: &mut Vec<u32>,
    disp: Vec3,
    ang_vel: Vec3,
) -> Option<(f32, usize)> {
    let body = &bodies[body_idx];
    let disp_len = disp.length();
    if disp_len <= 1e-6 {
        return None;
    }
    let he = body.effective_half_extents();
    let r_bound = Vec3::from(he).length();
    let max_rot_speed = ang_vel.length() * r_bound;
    let total_speed = disp_len + max_rot_speed;
    if total_speed <= 1e-6 {
        return None;
    }

    let swept = swept_aabb(body.aabb, disp, 0.01);
    let mut best_toi: Option<(f32, usize)> = None;

    let mut test_obs = |obs_idx: usize| {
        if obs_idx == body_idx || obs_idx >= bodies.len() {
            return;
        }
        let obs = &bodies[obs_idx];
        if !obs.active || !swept.overlaps(&obs.aabb) {
            return;
        }
        let d0 = obb::bodies_separation_distance(body, obs);
        if d0 <= 1e-4 {
            return;
        }
        if let Some(t) = conservative_advance_pair(body, disp, ang_vel, total_speed, obs)
            && best_toi.is_none_or(|(best_t, _)| t < best_t)
        {
            best_toi = Some((t, obs_idx));
        }
    };

    if let Some(tree) = bvh {
        tree.query_aabb(&swept, hits);
        for &obs_idx in hits.iter() {
            test_obs(obs_idx as usize);
        }
    } else {
        for obs_idx in 0..bodies.len() {
            test_obs(obs_idx);
        }
    }
    best_toi
}

fn conservative_advance_pair(
    moving: &Body3D,
    disp: Vec3,
    ang_vel: Vec3,
    total_speed: f32,
    obstacle: &Body3D,
) -> Option<f32> {
    let tol = 5e-5;
    let mut t = 0.0_f32;
    let mut probe = *moving;
    let start_pos = Vec3::from(moving.position);
    let start_rot = moving.rotation;
    let ang_speed = ang_vel.length();
    let ang_axis = if ang_speed > 1e-6 {
        ang_vel / ang_speed
    } else {
        Vec3::Y
    };

    for _ in 0..24 {
        let pos = start_pos + disp * t;
        let rot = if ang_speed > 1e-6 {
            (Quat::from_axis_angle(ang_axis, ang_speed * t) * start_rot).normalize()
        } else {
            start_rot
        };
        probe.position = pos.to_array();
        probe.rotation = rot;
        let d = obb::bodies_separation_distance(&probe, obstacle);
        if d <= tol {
            return Some(t.clamp(0.0, 1.0));
        }
        let dt_safe = (d / total_speed).max(1e-4);
        t += dt_safe;
        if t > 1.0 {
            return None;
        }
    }
    None
}

#[inline]
pub fn swept_aabb(aabb: Aabb3, disp: Vec3, margin: f32) -> Aabb3 {
    Aabb3 {
        min: [
            aabb.min[0] + disp.x.min(0.0) - margin,
            aabb.min[1] + disp.y.min(0.0) - margin,
            aabb.min[2] + disp.z.min(0.0) - margin,
        ],
        max: [
            aabb.max[0] + disp.x.max(0.0) + margin,
            aabb.max[1] + disp.y.max(0.0) + margin,
            aabb.max[2] + disp.z.max(0.0) + margin,
        ],
    }
}

fn capsule_vs_capsule_manifold(
    idx_a: usize,
    a: &Body3D,
    idx_b: usize,
    b: &Body3D,
    mat: PairMaterial,
    eps: f32,
) -> Option<ContactManifold> {
    let (a0, a1, ra) = obb::capsule_segment_and_radius(a);
    let (b0, b1, rb) = obb::capsule_segment_and_radius(b);
    let (pa, pb) = obb::closest_segment_segment(a0, a1, b0, b1);
    let diff = pa - pb;
    let r_sum = ra + rb;
    let limit = (r_sum - eps).max(0.0);
    let dist_sq = diff.length_squared();
    if dist_sq >= limit * limit {
        return None;
    }
    let (normal, dist) = if dist_sq > 1e-10 {
        let d = dist_sq.sqrt();
        (diff / d, d)
    } else {
        (Vec3::Y, 0.0)
    };
    let pen = r_sum - dist;
    let mut manifold = ContactManifold::empty(idx_a, idx_b, normal, mat);
    manifold.push_point(ContactPoint {
        world_point_a: pa - normal * ra,
        world_point_b: pb + normal * rb,
        penetration: pen,
    });
    Some(manifold)
}

fn capsule_vs_obb_manifold(
    idx_cap: usize,
    cap: &Body3D,
    idx_obb: usize,
    obb_body: &Body3D,
    mat: PairMaterial,
    eps: f32,
) -> Option<ContactManifold> {
    let (a0, a1, radius) = obb::capsule_segment_and_radius(cap);
    let obb_center = Vec3::from(obb_body.position);
    let obb_half = Vec3::from(obb_body.effective_half_extents());
    let (p_seg, q_obb) = obb::closest_segment_obb(a0, a1, obb_center, obb_half, obb_body.rotation);
    let diff = p_seg - q_obb;
    let dist_sq = diff.length_squared();
    let limit = (radius - eps).max(0.0);
    if dist_sq >= limit * limit {
        return None;
    }

    let (normal, best_pen) = if dist_sq > 1e-10 {
        let dist = dist_sq.sqrt();
        (diff / dist, radius - dist)
    } else {
        let inv = obb_body.rotation.conjugate();
        let local = inv * (p_seg - obb_center);
        let margins = obb_half - local.abs();
        let mut axis_idx = 0;
        let mut min_margin = margins.x;
        if margins.y < min_margin {
            min_margin = margins.y;
            axis_idx = 1;
        }
        if margins.z < min_margin {
            min_margin = margins.z;
            axis_idx = 2;
        }
        let mut local_n = Vec3::ZERO;
        local_n[axis_idx] = if local[axis_idx] >= 0.0 { 1.0 } else { -1.0 };
        let world_n = (obb_body.rotation * local_n).normalize_or_zero();
        (world_n, min_margin.max(0.0) + radius)
    };

    let mut manifold = ContactManifold::empty(idx_cap, idx_obb, normal, mat);
    // For genuine non-degenerate capsules lying near parallel to a face, emit both endpoint contacts.
    if (a1 - a0).length_squared() > 1e-6 && dist_sq > 1e-10 {
        for end in [a0, a1] {
            let q = obb::closest_point_obb(end, obb_center, obb_half, obb_body.rotation);
            let d = (end - q).length();
            if d < limit && (end - q).dot(normal) > 0.5 * d {
                manifold.push_point(ContactPoint {
                    world_point_a: end - normal * radius,
                    world_point_b: q,
                    penetration: radius - d,
                });
            }
        }
    }
    if manifold.point_count == 0 {
        manifold.push_point(ContactPoint {
            world_point_a: p_seg - normal * radius,
            world_point_b: q_obb,
            penetration: best_pen,
        });
    }
    Some(manifold)
}

#[derive(Clone, Copy)]
enum SatWinner {
    FaceA(usize),
    FaceB(usize),
    Edge(usize, usize),
}

fn obb_vs_obb_manifold(
    idx_a: usize,
    a: &Body3D,
    idx_b: usize,
    b: &Body3D,
    mat: PairMaterial,
    eps: f32,
) -> Option<ContactManifold> {
    let ca = Vec3::from(a.position);
    let ha = Vec3::from(a.effective_half_extents());
    let ma = Mat3::from_quat(a.rotation);
    let axes_a = [ma.x_axis, ma.y_axis, ma.z_axis];

    let cb = Vec3::from(b.position);
    let hb = Vec3::from(b.effective_half_extents());
    let mb = Mat3::from_quat(b.rotation);
    let axes_b = [mb.x_axis, mb.y_axis, mb.z_axis];
    let delta = ca - cb;

    let mut min_face_pen = f32::INFINITY;
    let mut best_face = None;
    let mut min_edge_pen = f32::INFINITY;
    let mut best_edge = None;

    let eval_axis = |raw: Vec3| -> Option<(f32, Vec3)> {
        let len_sq = raw.length_squared();
        if len_sq <= 1e-10 {
            return None;
        }
        let axis = raw / len_sq.sqrt();
        let proj_a = ha.x * axis.dot(axes_a[0]).abs()
            + ha.y * axis.dot(axes_a[1]).abs()
            + ha.z * axis.dot(axes_a[2]).abs();
        let proj_b = hb.x * axis.dot(axes_b[0]).abs()
            + hb.y * axis.dot(axes_b[1]).abs()
            + hb.z * axis.dot(axes_b[2]).abs();
        let overlap = proj_a + proj_b - delta.dot(axis).abs();
        let dir = if delta.dot(axis) >= 0.0 { axis } else { -axis };
        Some((overlap, dir))
    };

    for (i, &ax) in axes_a.iter().enumerate() {
        let Some((ov, dir)) = eval_axis(ax) else {
            continue;
        };
        if ov <= eps {
            return None;
        }
        if ov < min_face_pen {
            min_face_pen = ov;
            best_face = Some((SatWinner::FaceA(i), dir));
        }
    }
    for (j, &bx) in axes_b.iter().enumerate() {
        let Some((ov, dir)) = eval_axis(bx) else {
            continue;
        };
        if ov <= eps {
            return None;
        }
        if ov < min_face_pen {
            min_face_pen = ov;
            best_face = Some((SatWinner::FaceB(j), dir));
        }
    }
    for (i, &ax) in axes_a.iter().enumerate() {
        for (j, &bx) in axes_b.iter().enumerate() {
            let Some((ov, dir)) = eval_axis(ax.cross(bx)) else {
                continue;
            };
            if ov <= eps {
                return None;
            }
            if ov < min_edge_pen {
                min_edge_pen = ov;
                best_edge = Some((SatWinner::Edge(i, j), dir));
            }
        }
    }

    // Prefer face axes over slightly shallower edge axes to prevent numerical jitter.
    let (winner, normal) = if let Some((w_e, dir_e)) = best_edge
        && min_edge_pen * FACE_AXIS_BIAS + EDGE_AXIS_TOL < min_face_pen
    {
        (w_e, dir_e)
    } else {
        best_face?
    };

    let mut manifold = ContactManifold::empty(idx_a, idx_b, normal, mat);
    match winner {
        SatWinner::FaceA(ref_idx) => {
            clip_face_contact(
                &mut manifold,
                ca,
                ha,
                axes_a,
                cb,
                hb,
                axes_b,
                ref_idx,
                -normal,
                true,
                eps,
            );
        }
        SatWinner::FaceB(ref_idx) => {
            clip_face_contact(
                &mut manifold,
                cb,
                hb,
                axes_b,
                ca,
                ha,
                axes_a,
                ref_idx,
                normal,
                false,
                eps,
            );
        }
        SatWinner::Edge(ia, jb) => {
            let (pa, pb) = closest_obb_edges(ca, ha, axes_a, cb, hb, axes_b, ia, jb, normal);
            let pen = min_edge_pen;
            manifold.push_point(ContactPoint {
                world_point_a: pa,
                world_point_b: pb,
                penetration: pen,
            });
        }
    }

    if manifold.point_count == 0 {
        manifold.push_point(ContactPoint {
            world_point_a: ca - normal * 0.5 * min_face_pen,
            world_point_b: cb + normal * 0.5 * min_face_pen,
            penetration: min_face_pen.min(min_edge_pen),
        });
    }
    Some(manifold)
}

#[allow(clippy::too_many_arguments)]
fn clip_face_contact(
    manifold: &mut ContactManifold,
    ref_pos: Vec3,
    ref_half: Vec3,
    ref_axes: [Vec3; 3],
    inc_pos: Vec3,
    inc_half: Vec3,
    inc_axes: [Vec3; 3],
    ref_axis_idx: usize,
    ref_outward_n: Vec3,
    ref_is_a: bool,
    overlap_eps: f32,
) {
    let u_idx = (ref_axis_idx + 1) % 3;
    let v_idx = (ref_axis_idx + 2) % 3;
    let u_axis = ref_axes[u_idx];
    let v_axis = ref_axes[v_idx];
    let hu = ref_half[u_idx];
    let hv = ref_half[v_idx];
    let ref_plane_pt = ref_pos + ref_outward_n * ref_half[ref_axis_idx];

    // Incident face is the one most anti-parallel to ref_outward_n.
    let mut best_inc_axis = 0;
    let mut best_dot = 0.0_f32;
    let mut best_sign = 1.0_f32;
    for (k, &axis) in inc_axes.iter().enumerate() {
        let d = axis.dot(ref_outward_n);
        if d.abs() > best_dot.abs() {
            best_dot = d;
            best_inc_axis = k;
            best_sign = if d > 0.0 { -1.0 } else { 1.0 };
        }
    }
    let iu = (best_inc_axis + 1) % 3;
    let iv = (best_inc_axis + 2) % 3;
    let inc_center = inc_pos + inc_axes[best_inc_axis] * (best_sign * inc_half[best_inc_axis]);
    let eu = inc_axes[iu] * inc_half[iu];
    let ev = inc_axes[iv] * inc_half[iv];

    let mut poly = [
        inc_center + eu + ev,
        inc_center - eu + ev,
        inc_center - eu - ev,
        inc_center + eu - ev,
    ]
    .to_vec();

    // Sutherland-Hodgman clip against the 4 side planes of the reference face.
    poly = clip_poly_plane(&poly, u_axis, ref_pos.dot(u_axis) + hu);
    poly = clip_poly_plane(&poly, -u_axis, -(ref_pos.dot(u_axis) - hu));
    poly = clip_poly_plane(&poly, v_axis, ref_pos.dot(v_axis) + hv);
    poly = clip_poly_plane(&poly, -v_axis, -(ref_pos.dot(v_axis) - hv));

    let mut candidates: Vec<(Vec3, f32)> = Vec::with_capacity(poly.len());
    let depth_floor = overlap_eps - CLIP_EPS;
    for p in poly {
        let depth = (ref_plane_pt - p).dot(ref_outward_n);
        if depth > depth_floor {
            candidates.push((p, depth));
        }
    }
    if candidates.is_empty() {
        return;
    }
    reduce_to_four(&mut candidates, ref_outward_n);
    for (p_inc, depth) in candidates {
        let p_ref = p_inc + ref_outward_n * depth;
        let (pt_a, pt_b) = if ref_is_a {
            (p_ref, p_inc)
        } else {
            (p_inc, p_ref)
        };
        manifold.push_point(ContactPoint {
            world_point_a: pt_a,
            world_point_b: pt_b,
            penetration: depth,
        });
    }
}

fn clip_poly_plane(poly: &[Vec3], plane_normal: Vec3, plane_offset: f32) -> Vec<Vec3> {
    let Some(&last) = poly.last() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(poly.len() + 2);
    let mut prev = last;
    let mut prev_dist = prev.dot(plane_normal) - plane_offset;
    for &curr in poly {
        let curr_dist = curr.dot(plane_normal) - plane_offset;
        let prev_in = prev_dist <= CLIP_EPS;
        let curr_in = curr_dist <= CLIP_EPS;
        if prev_in != curr_in {
            let denom = prev_dist - curr_dist;
            let t = if denom.abs() > 1e-10 {
                (prev_dist / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            out.push(prev + (curr - prev) * t);
        }
        if curr_in {
            out.push(curr);
        }
        prev = curr;
        prev_dist = curr_dist;
    }
    out
}

fn reduce_to_four(pts: &mut Vec<(Vec3, f32)>, normal: Vec3) {
    if pts.len() <= 4 {
        return;
    }
    let mut best_i0 = 0;
    for i in 1..pts.len() {
        if pts[i].1 > pts[best_i0].1 {
            best_i0 = i;
        }
    }
    let p0 = pts[best_i0].0;
    let mut best_i1 = 0;
    let mut best_d1 = -1.0_f32;
    for (i, &(p, _)) in pts.iter().enumerate() {
        let d = (p - p0).length_squared();
        if d > best_d1 {
            best_d1 = d;
            best_i1 = i;
        }
    }
    let p1 = pts[best_i1].0;
    let mut best_i2 = best_i1;
    let mut best_area2 = 0.0_f32;
    for (i, &(p, _)) in pts.iter().enumerate() {
        let a = (p1 - p0).cross(p - p0).dot(normal).abs();
        if a > best_area2 {
            best_area2 = a;
            best_i2 = i;
        }
    }
    let p2 = pts[best_i2].0;
    let mut best_i3 = best_i2;
    let mut best_area3 = 0.0_f32;
    for (i, &(p, _)) in pts.iter().enumerate() {
        if i == best_i0 || i == best_i1 || i == best_i2 {
            continue;
        }
        let a = (p1 - p0).cross(p - p0).length_squared() + (p2 - p0).cross(p - p0).length_squared();
        if a > best_area3 {
            best_area3 = a;
            best_i3 = i;
        }
    }
    let chosen = [pts[best_i0], pts[best_i1], pts[best_i2], pts[best_i3]];
    pts.clear();
    pts.extend_from_slice(&chosen);
}

#[allow(clippy::too_many_arguments)]
fn closest_obb_edges(
    ca: Vec3,
    ha: Vec3,
    axes_a: [Vec3; 3],
    cb: Vec3,
    hb: Vec3,
    axes_b: [Vec3; 3],
    ia: usize,
    jb: usize,
    normal_b_to_a: Vec3,
) -> (Vec3, Vec3) {
    let mut pa_mid = ca;
    for (k, &ax) in axes_a.iter().enumerate() {
        if k != ia {
            let s = if ax.dot(normal_b_to_a) > 0.0 {
                -1.0
            } else {
                1.0
            };
            pa_mid += ax * (s * ha[k]);
        }
    }
    let mut pb_mid = cb;
    for (k, &bx) in axes_b.iter().enumerate() {
        if k != jb {
            let s = if bx.dot(normal_b_to_a) > 0.0 {
                1.0
            } else {
                -1.0
            };
            pb_mid += bx * (s * hb[k]);
        }
    }
    let ea = axes_a[ia] * ha[ia];
    let eb = axes_b[jb] * hb[jb];
    obb::closest_segment_segment(pa_mid - ea, pa_mid + ea, pb_mid - eb, pb_mid + eb)
}

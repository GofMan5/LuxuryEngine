//! Oriented bounding box, capsule, sphere, slope, step-up, and raycast primitive math.
//! Uses canonical `(body.position, body.rotation)` as single source of truth.

use super::{Aabb3, Body3D};
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::ColliderShape3D;

/// Maximum vertical step height the character controller can climb automatically
/// without jumping (in meters). Sized for ~0.25-0.38 m staircase risers while staying
/// strictly below waist-high blocks and crates.
pub const STEP_HEIGHT: f32 = 0.42;

/// Maximum walkable incline cosine (~46 deg so 45 deg ramps are walkable).
pub const MAX_WALKABLE_SLOPE_COS: f32 = 0.694_658_4;

/// Grace period after leaving a ledge where jumping is still permitted.
pub const COYOTE_TIME_SECS: f32 = 0.10;

/// Grace period before landing where an early jump press is queued.
pub const JUMP_BUFFER_SECS: f32 = 0.12;

/// Minimum penetration threshold to consider two bodies strictly overlapping at spawn.
pub const OVERLAP_EPS: f32 = 1e-5;

#[inline]
pub fn is_identity_quat(q: Quat) -> bool {
    q.x.abs() <= 1e-6 && q.y.abs() <= 1e-6 && q.z.abs() <= 1e-6 && (q.w.abs() - 1.0).abs() <= 1e-5
}

/// Computes the conservative world-space AABB enclosing a body with canonical
/// `center` (COM position), effective scaled `half`, `rotation`, and `shape`.
pub fn rotated_aabb(
    center: [f32; 3],
    half: [f32; 3],
    rotation: Quat,
    shape: ColliderShape3D,
) -> Aabb3 {
    let ext = match shape {
        ColliderShape3D::Box => {
            if is_identity_quat(rotation) {
                half
            } else {
                let m = Mat3::from_quat(rotation);
                let ax = m.x_axis.abs();
                let ay = m.y_axis.abs();
                let az = m.z_axis.abs();
                let world_half = ax * half[0] + ay * half[1] + az * half[2];
                world_half.to_array()
            }
        }
        ColliderShape3D::Capsule => {
            let r = half[0].max(half[2]);
            let seg_h = (half[1] - r).max(0.0);
            let up = (rotation * Vec3::Y).abs();
            let cap_half = up * seg_h + Vec3::splat(r);
            [
                cap_half.x.max(half[0].min(r)),
                cap_half.y,
                cap_half.z.max(half[2].min(r)),
            ]
        }
        ColliderShape3D::Sphere => {
            let r = half[0].max(half[1]).max(half[2]);
            [r, r, r]
        }
    };
    Aabb3::centered(center, ext)
}

/// Extracts segment endpoints and radius for `Sphere` (degenerate segment) or `Capsule`.
#[inline]
pub fn capsule_segment_and_radius(body: &Body3D) -> (Vec3, Vec3, f32) {
    let center = Vec3::from(body.position);
    let eff = body.effective_half_extents();
    match body.shape {
        ColliderShape3D::Sphere => {
            let r = eff[0].max(eff[1]).max(eff[2]);
            (center, center, r)
        }
        ColliderShape3D::Capsule => {
            let r = eff[0].max(eff[2]);
            let seg_h = (eff[1] - r).max(0.0);
            let up = body.rotation * Vec3::Y;
            (center - up * seg_h, center + up * seg_h, r)
        }
        ColliderShape3D::Box => (center, center, eff[0].min(eff[1]).min(eff[2])),
    }
}

/// Closest point on an oriented box `(center, half, rot)` to `point` in world space.
pub fn closest_point_obb(point: Vec3, center: Vec3, half: Vec3, rot: Quat) -> Vec3 {
    let inv = rot.conjugate();
    let local = inv * (point - center);
    let clamped = local.clamp(-half, half);
    center + rot * clamped
}

/// Closest points `(p_a, p_b)` on two line segments `a0..a1` and `b0..b1`.
pub fn closest_segment_segment(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> (Vec3, Vec3) {
    let d1 = a1 - a0;
    let d2 = b1 - b0;
    let r = a0 - b0;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let f = d2.dot(r);

    let (s, t) = if a <= 1e-12 && e <= 1e-12 {
        (0.0, 0.0)
    } else if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (a0 + d1 * s, b0 + d2 * t)
}

/// Closest points `(on_segment, on_obb)` between segment `a0..a1` and OBB `(center, half, rot)`.
pub fn closest_segment_obb(
    a0: Vec3,
    a1: Vec3,
    center: Vec3,
    half: Vec3,
    rot: Quat,
) -> (Vec3, Vec3) {
    let dir = a1 - a0;
    let len_sq = dir.length_squared();
    if len_sq <= 1e-12 {
        let q = closest_point_obb(a0, center, half, rot);
        return (a0, q);
    }
    let center_t = ((center - a0).dot(dir) / len_sq).clamp(0.0, 1.0);
    let mut best_p = a0;
    let mut best_q = closest_point_obb(a0, center, half, rot);
    let mut best_dist_sq = (best_p - best_q).length_squared();

    for t_init in [0.0, 1.0, 0.5, center_t] {
        let mut p = a0 + dir * t_init;
        let mut q = closest_point_obb(p, center, half, rot);
        for _ in 0..4 {
            let t = ((q - a0).dot(dir) / len_sq).clamp(0.0, 1.0);
            p = a0 + dir * t;
            q = closest_point_obb(p, center, half, rot);
        }
        let d2 = (p - q).length_squared();
        if d2 < best_dist_sq {
            best_dist_sq = d2;
            best_p = p;
            best_q = q;
        }
    }
    (best_p, best_q)
}

/// Minimum separating distance (> 0 if separated, <= 0 if overlapping) between two OBBs
/// across all 15 SAT axes. Positive result is a valid lower bound on Euclidean distance.
pub fn obb_obb_sat_separation(ca: Vec3, ha: Vec3, ra: Quat, cb: Vec3, hb: Vec3, rb: Quat) -> f32 {
    let ma = Mat3::from_quat(ra);
    let mb = Mat3::from_quat(rb);
    let axes_a = [ma.x_axis, ma.y_axis, ma.z_axis];
    let axes_b = [mb.x_axis, mb.y_axis, mb.z_axis];
    let delta = ca - cb;

    let mut max_sep = f32::NEG_INFINITY;
    let mut eval_axis = |raw: Vec3| {
        let len_sq = raw.length_squared();
        if len_sq <= 1e-10 {
            return;
        }
        let axis = raw / len_sq.sqrt();
        let proj_a = ha.x * axis.dot(axes_a[0]).abs()
            + ha.y * axis.dot(axes_a[1]).abs()
            + ha.z * axis.dot(axes_a[2]).abs();
        let proj_b = hb.x * axis.dot(axes_b[0]).abs()
            + hb.y * axis.dot(axes_b[1]).abs()
            + hb.z * axis.dot(axes_b[2]).abs();
        let sep = delta.dot(axis).abs() - (proj_a + proj_b);
        if sep > max_sep {
            max_sep = sep;
        }
    };

    for a in axes_a {
        eval_axis(a);
    }
    for b in axes_b {
        eval_axis(b);
    }
    for a in axes_a {
        for b in axes_b {
            eval_axis(a.cross(b));
        }
    }
    max_sep
}

/// Lower-bound Euclidean separation distance between `a` and `b` (> 0 when disjoint).
pub fn bodies_separation_distance(a: &Body3D, b: &Body3D) -> f32 {
    match (a.shape, b.shape) {
        (ColliderShape3D::Box, ColliderShape3D::Box) => obb_obb_sat_separation(
            Vec3::from(a.position),
            Vec3::from(a.effective_half_extents()),
            a.rotation,
            Vec3::from(b.position),
            Vec3::from(b.effective_half_extents()),
            b.rotation,
        ),
        (ColliderShape3D::Capsule | ColliderShape3D::Sphere, ColliderShape3D::Box) => {
            let (a0, a1, r) = capsule_segment_and_radius(a);
            let (p_seg, q_obb) = closest_segment_obb(
                a0,
                a1,
                Vec3::from(b.position),
                Vec3::from(b.effective_half_extents()),
                b.rotation,
            );
            (p_seg - q_obb).length() - r
        }
        (ColliderShape3D::Box, ColliderShape3D::Capsule | ColliderShape3D::Sphere) => {
            let (b0, b1, r) = capsule_segment_and_radius(b);
            let (p_seg, q_obb) = closest_segment_obb(
                b0,
                b1,
                Vec3::from(a.position),
                Vec3::from(a.effective_half_extents()),
                a.rotation,
            );
            (p_seg - q_obb).length() - r
        }
        (
            ColliderShape3D::Capsule | ColliderShape3D::Sphere,
            ColliderShape3D::Capsule | ColliderShape3D::Sphere,
        ) => {
            let (a0, a1, ra) = capsule_segment_and_radius(a);
            let (b0, b1, rb) = capsule_segment_and_radius(b);
            let (pa, pb) = closest_segment_segment(a0, a1, b0, b1);
            (pa - pb).length() - (ra + rb)
        }
    }
}

/// Returns whether two bodies strictly overlap (penetration > `OVERLAP_EPS`).
pub fn bodies_overlap(a: &Body3D, b: &Body3D) -> bool {
    if !a.aabb.overlaps(&b.aabb) {
        return false;
    }
    if !a.has_oriented_or_curved_collider() && !b.has_oriented_or_curved_collider() {
        return true;
    }
    body_mtv(a, b).is_some()
}

/// Minimum translation vector pushing `moving` out of `obstacle`, or `None` if
/// separated or merely touching.
pub fn body_mtv(moving: &Body3D, obstacle: &Body3D) -> Option<Vec3> {
    super::collision::compute_pair_mtv(moving, obstacle, OVERLAP_EPS)
}

/// Ray intersection against a body supporting `Box` (OBB), `Capsule`, and `Sphere`.
pub fn intersect_ray_body(
    origin: [f32; 3],
    unit_dir: [f32; 3],
    max_distance: f32,
    body: &Body3D,
) -> Option<(f32, [f32; 3])> {
    if !body.has_oriented_or_curved_collider() {
        return super::queries::ray_aabb_hit(origin, unit_dir, max_distance, &body.aabb);
    }
    let center = Vec3::from(body.position);
    let eff = Vec3::from(body.effective_half_extents());
    let inv = body.rotation.conjugate();
    let lo = inv * (Vec3::from(origin) - center);
    let ld = (inv * Vec3::from(unit_dir)).normalize_or_zero();

    let (t, local_n) = match body.shape {
        ColliderShape3D::Box => {
            let local_aabb = Aabb3 {
                min: (-eff).to_array(),
                max: eff.to_array(),
            };
            let (t, n) = super::queries::ray_aabb_hit(
                lo.to_array(),
                ld.to_array(),
                max_distance,
                &local_aabb,
            )?;
            (t, Vec3::from(n))
        }
        ColliderShape3D::Sphere => {
            let r = eff.x.max(eff.y).max(eff.z);
            ray_sphere_hit(lo, ld, Vec3::ZERO, r, max_distance)?
        }
        ColliderShape3D::Capsule => {
            let r = eff.x.max(eff.z);
            let seg_h = (eff.y - r).max(0.0);
            ray_capsule_hit(lo, ld, r, seg_h, max_distance)?
        }
    };

    let world_n = (body.rotation * local_n).normalize_or_zero();
    Some((t, world_n.to_array()))
}

fn ray_sphere_hit(
    origin: Vec3,
    dir: Vec3,
    center: Vec3,
    radius: f32,
    max_distance: f32,
) -> Option<(f32, Vec3)> {
    let m = origin - center;
    let b = m.dot(dir);
    let c = m.dot(m) - radius * radius;
    if c <= 0.0 {
        let n = m.normalize_or(-dir);
        return Some((0.0, n));
    }
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    if t < 0.0 || t > max_distance {
        return None;
    }
    let hit = origin + dir * t;
    Some((t, (hit - center).normalize_or_zero()))
}

fn ray_capsule_hit(
    origin: Vec3,
    dir: Vec3,
    radius: f32,
    seg_half: f32,
    max_distance: f32,
) -> Option<(f32, Vec3)> {
    if seg_half <= 1e-6 {
        return ray_sphere_hit(origin, dir, Vec3::ZERO, radius, max_distance);
    }
    let mut best: Option<(f32, Vec3)> = None;
    let mut consider = |t: f32, n: Vec3| {
        if t >= 0.0 && t <= max_distance && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, n));
        }
    };

    let a = dir.x * dir.x + dir.z * dir.z;
    if a > 1e-10 {
        let b = origin.x * dir.x + origin.z * dir.z;
        let c = origin.x * origin.x + origin.z * origin.z - radius * radius;
        if c <= 0.0 && origin.y.abs() <= seg_half {
            let n = Vec3::new(origin.x, 0.0, origin.z).normalize_or(-dir);
            return Some((0.0, n));
        }
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let t = (-b - disc.sqrt()) / a;
            if t >= 0.0 && t <= max_distance {
                let p = origin + dir * t;
                if p.y.abs() <= seg_half {
                    consider(t, Vec3::new(p.x, 0.0, p.z).normalize_or_zero());
                }
            }
        }
    }
    if let Some((t, n)) = ray_sphere_hit(origin, dir, Vec3::Y * seg_half, radius, max_distance) {
        consider(t, n);
    }
    if let Some((t, n)) = ray_sphere_hit(origin, dir, Vec3::Y * -seg_half, radius, max_distance) {
        consider(t, n);
    }
    best
}

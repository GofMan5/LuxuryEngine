//! Projected Gauss-Seidel (Sequential Impulse) velocity/position solver passes,
//! warm-starting cache updates, and parallel island execution.

use super::{
    body::Body3D,
    collision::ContactManifold,
    islands,
    solver::{
        BAUMGARTE_FACTOR, CachedManifoldImpulses, CachedPointImpulse, MAX_POS_CORRECTION_PER_ITER,
        PENETRATION_SLOP, PGS_POSITION_ITERS, PGS_VELOCITY_ITERS, PreparedConstraint,
    },
};
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_core::JobPool;
use luxury_scene::Uuid;
use std::collections::{BTreeMap, HashMap};

pub(super) fn apply_warm_start(entries: &mut [(Uuid, Body3D)], constraints: &[PreparedConstraint]) {
    for c in constraints {
        for p in &c.points[..c.point_count] {
            let j = c.normal * p.jn_sum + c.t1 * p.jt_sum[0] + c.t2 * p.jt_sum[1];
            if j.length_squared() > 1e-12 {
                apply_impulse_pair(entries, c.idx_a, c.idx_b, p.r_a, p.r_b, j);
            }
        }
    }
}

pub(super) fn solve_velocity_iteration(
    entries: &mut [(Uuid, Body3D)],
    constraints: &mut [PreparedConstraint],
    reverse: bool,
) {
    let count = constraints.len();
    for step in 0..count {
        let c_idx = if reverse { count - 1 - step } else { step };
        let c = &mut constraints[c_idx];
        let n = c.normal;
        let t1 = c.t1;
        let t2 = c.t2;
        let p_count = c.point_count;
        for p_step in 0..p_count {
            let p_idx = if reverse {
                p_count - 1 - p_step
            } else {
                p_step
            };
            let p = &mut c.points[p_idx];
            if p.k_n > 1e-12 {
                let v_rel = contact_relative_velocity(entries, c.idx_a, c.idx_b, p.r_a, p.r_b);
                let vn = v_rel.dot(n);
                let d_jn = (p.target_vn - vn) / p.k_n;
                let old_jn = p.jn_sum;
                p.jn_sum = (old_jn + d_jn).max(0.0);
                let delta_jn = p.jn_sum - old_jn;
                if delta_jn.abs() > 1e-12 {
                    apply_impulse_pair(entries, c.idx_a, c.idx_b, p.r_a, p.r_b, n * delta_jn);
                }
            }

            if (c.static_mu > 0.0 || c.kinetic_mu > 0.0) && p.jn_sum > 0.0 {
                let v_rel = contact_relative_velocity(entries, c.idx_a, c.idx_b, p.r_a, p.r_b);
                let d_jt1 = if p.k_t1 > 1e-12 {
                    -v_rel.dot(t1) / p.k_t1
                } else {
                    0.0
                };
                let d_jt2 = if p.k_t2 > 1e-12 {
                    -v_rel.dot(t2) / p.k_t2
                } else {
                    0.0
                };
                let old1 = p.jt_sum[0];
                let old2 = p.jt_sum[1];
                let mut new1 = old1 + d_jt1;
                let mut new2 = old2 + d_jt2;
                let mag_sq = new1 * new1 + new2 * new2;
                let max_static = c.static_mu * p.jn_sum;
                if mag_sq > max_static * max_static {
                    let mag = mag_sq.sqrt().max(1e-12);
                    let scale = (c.kinetic_mu * p.jn_sum) / mag;
                    new1 *= scale;
                    new2 *= scale;
                }
                p.jt_sum[0] = new1;
                p.jt_sum[1] = new2;
                let jt_delta = t1 * (new1 - old1) + t2 * (new2 - old2);
                if jt_delta.length_squared() > 1e-12 {
                    apply_impulse_pair(entries, c.idx_a, c.idx_b, p.r_a, p.r_b, jt_delta);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PosPoint {
    local_a: Vec3,
    local_b: Vec3,
    pen0: f32,
    w_a0: Vec3,
    w_b0: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PosManifold {
    idx_a: usize,
    idx_b: usize,
    normal: Vec3,
    points: [PosPoint; 4],
    point_count: usize,
}

pub(super) fn solve_positions_split_impulse(
    entries: &mut [(Uuid, Body3D)],
    manifolds: &[ContactManifold],
    pos_manifolds: &mut Vec<PosManifold>,
) {
    // Capture local anchors relative to each body's pose at the start of position correction
    // so multi-point manifolds track remaining penetration accurately across iterations.
    let zero_pt = PosPoint {
        local_a: Vec3::ZERO,
        local_b: Vec3::ZERO,
        pen0: 0.0,
        w_a0: Vec3::ZERO,
        w_b0: Vec3::ZERO,
    };
    pos_manifolds.clear();
    for m in manifolds {
        let ba = &entries[m.idx_a].1;
        let bb = &entries[m.idx_b].1;
        if ba.inv_mass <= 0.0 && bb.inv_mass <= 0.0 {
            continue;
        }
        let inv_ra = ba.rotation.conjugate();
        let inv_rb = bb.rotation.conjugate();
        let pos_a = Vec3::from(ba.position);
        let pos_b = Vec3::from(bb.position);
        let mut pts = [zero_pt; 4];
        let mut pt_count = 0usize;
        for cp in &m.points[..m.point_count] {
            if cp.penetration > PENETRATION_SLOP && pt_count < 4 {
                pts[pt_count] = PosPoint {
                    local_a: inv_ra * (cp.world_point_a - pos_a),
                    local_b: inv_rb * (cp.world_point_b - pos_b),
                    pen0: cp.penetration,
                    w_a0: cp.world_point_a,
                    w_b0: cp.world_point_b,
                };
                pt_count += 1;
            }
        }
        if pt_count > 0 {
            pos_manifolds.push(PosManifold {
                idx_a: m.idx_a,
                idx_b: m.idx_b,
                normal: m.normal,
                points: pts,
                point_count: pt_count,
            });
        }
    }
    if pos_manifolds.is_empty() {
        return;
    }

    for _ in 0..PGS_POSITION_ITERS {
        let mut max_err = 0.0_f32;
        for pm in pos_manifolds.iter() {
            let n = pm.normal;
            for pp in &pm.points[..pm.point_count] {
                let ba = entries[pm.idx_a].1;
                let bb = entries[pm.idx_b].1;
                let curr_wa = Vec3::from(ba.position) + ba.rotation * pp.local_a;
                let curr_wb = Vec3::from(bb.position) + bb.rotation * pp.local_b;
                let sep_delta = ((curr_wa - pp.w_a0) - (curr_wb - pp.w_b0)).dot(n);
                let pen = pp.pen0 - sep_delta;
                if pen <= PENETRATION_SLOP {
                    continue;
                }
                let r_a = curr_wa - Vec3::from(ba.position);
                let r_b = curr_wb - Vec3::from(bb.position);
                let inv_ia = ba.inv_inertia_world();
                let inv_ib = bb.inv_inertia_world();
                let k_n = effective_mass_inv(ba.inv_mass, bb.inv_mass, inv_ia, inv_ib, r_a, r_b, n);
                if k_n <= 1e-12 {
                    continue;
                }
                let err =
                    ((pen - PENETRATION_SLOP) * BAUMGARTE_FACTOR).min(MAX_POS_CORRECTION_PER_ITER);
                max_err = max_err.max(pen - PENETRATION_SLOP);
                let p_imp = (err / k_n) * n;
                if ba.inv_mass > 0.0 {
                    let pos_a = Vec3::from(ba.position) + p_imp * ba.inv_mass;
                    let d_ang_a = inv_ia * r_a.cross(p_imp);
                    let rot_a = integrate_rotation(ba.rotation, d_ang_a, 1.0);
                    entries[pm.idx_a].1.set_pose(pos_a, rot_a);
                }
                if bb.inv_mass > 0.0 {
                    let pos_b = Vec3::from(bb.position) - p_imp * bb.inv_mass;
                    let d_ang_b = -(inv_ib * r_b.cross(p_imp));
                    let rot_b = integrate_rotation(bb.rotation, d_ang_b, 1.0);
                    entries[pm.idx_b].1.set_pose(pos_b, rot_b);
                }
            }
        }
        if max_err <= PENETRATION_SLOP {
            break;
        }
    }
}

pub(super) fn store_warm_cache(
    entries: &[(Uuid, Body3D)],
    constraints: &[PreparedConstraint],
    cache: &mut BTreeMap<(Uuid, Uuid), CachedManifoldImpulses>,
) {
    cache.clear();
    for c in constraints {
        let (id_a, ba) = &entries[c.idx_a];
        let id_b = entries[c.idx_b].0;
        let inv_rot_a = ba.rotation.conjugate();
        let mut pts = Vec::with_capacity(c.point_count);
        for p in &c.points[..c.point_count] {
            if p.penetration >= 0.0
                && (p.jn_sum > 0.0 || p.jt_sum[0].abs() + p.jt_sum[1].abs() > 0.0)
            {
                pts.push(CachedPointImpulse {
                    local_a: (inv_rot_a * p.r_a).to_array(),
                    normal_impulse: p.jn_sum,
                    tangent_impulse: p.jt_sum,
                });
            }
        }
        if !pts.is_empty() {
            cache.insert(
                (*id_a, id_b),
                CachedManifoldImpulses {
                    normal: c.normal.to_array(),
                    points: pts,
                },
            );
        }
    }
}

#[inline]
fn contact_relative_velocity(
    entries: &[(Uuid, Body3D)],
    idx_a: usize,
    idx_b: usize,
    r_a: Vec3,
    r_b: Vec3,
) -> Vec3 {
    let ba = &entries[idx_a].1;
    let bb = &entries[idx_b].1;
    let va = Vec3::from(ba.velocity) + Vec3::from(ba.angular_velocity).cross(r_a);
    let vb = Vec3::from(bb.velocity) + Vec3::from(bb.angular_velocity).cross(r_b);
    va - vb
}

#[inline]
fn apply_impulse_pair(
    entries: &mut [(Uuid, Body3D)],
    idx_a: usize,
    idx_b: usize,
    r_a: Vec3,
    r_b: Vec3,
    impulse: Vec3,
) {
    let ba = &mut entries[idx_a].1;
    if ba.inv_mass > 0.0 {
        let v = Vec3::from(ba.velocity) + impulse * ba.inv_mass;
        let w = Vec3::from(ba.angular_velocity) + ba.inv_inertia_world() * r_a.cross(impulse);
        ba.velocity = v.to_array();
        ba.angular_velocity = w.to_array();
    }
    let bb = &mut entries[idx_b].1;
    if bb.inv_mass > 0.0 {
        let v = Vec3::from(bb.velocity) - impulse * bb.inv_mass;
        let w = Vec3::from(bb.angular_velocity) - bb.inv_inertia_world() * r_b.cross(impulse);
        bb.velocity = v.to_array();
        bb.angular_velocity = w.to_array();
    }
}

#[inline]
pub(super) fn effective_mass_inv(
    inv_ma: f32,
    inv_mb: f32,
    inv_ia: Mat3,
    inv_ib: Mat3,
    r_a: Vec3,
    r_b: Vec3,
    dir: Vec3,
) -> f32 {
    let ang_a = (inv_ia * r_a.cross(dir)).cross(r_a).dot(dir);
    let ang_b = (inv_ib * r_b.cross(dir)).cross(r_b).dot(dir);
    inv_ma + inv_mb + ang_a + ang_b
}

#[inline]
pub(super) fn tangent_basis(normal: Vec3) -> (Vec3, Vec3) {
    let ref_axis = if normal.x.abs() < 0.57735 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let t1 = normal.cross(ref_axis).normalize_or(Vec3::Z);
    let t2 = normal.cross(t1).normalize_or(Vec3::X);
    (t1, t2)
}

#[inline]
pub(super) fn integrate_rotation(rot: Quat, omega: Vec3, dt: f32) -> Quat {
    let angle = omega.length() * dt;
    if angle <= 1e-8 {
        return rot;
    }
    let axis = omega / omega.length();
    (Quat::from_axis_angle(axis, angle) * rot).normalize()
}

pub(super) fn solve_velocity_islands_parallel(
    entries: &mut [(Uuid, Body3D)],
    constraints: &[PreparedConstraint],
    islands: &[islands::PhysicsIsland],
    body_to_island: &mut Vec<usize>,
    cache: &mut BTreeMap<(Uuid, Uuid), CachedManifoldImpulses>,
) {
    // Map each constraint's `(idx_a, idx_b)` to an island via any dynamic endpoint.
    body_to_island.clear();
    body_to_island.resize(entries.len(), usize::MAX);
    for (isl_idx, isl) in islands.iter().enumerate() {
        for &d_idx in &isl.dynamic_indices {
            body_to_island[d_idx] = isl_idx;
        }
    }
    let mut per_island_constraints: Vec<Vec<&PreparedConstraint>> = vec![Vec::new(); islands.len()];
    for c in constraints {
        let isl_idx = if body_to_island[c.idx_a] != usize::MAX {
            body_to_island[c.idx_a]
        } else {
            body_to_island[c.idx_b]
        };
        if isl_idx < islands.len() {
            per_island_constraints[isl_idx].push(c);
        }
    }

    struct IslandWork {
        global_indices: Vec<usize>,
        local_entries: Vec<(Uuid, Body3D)>,
        local_constraints: Vec<PreparedConstraint>,
    }

    let works: Vec<IslandWork> = per_island_constraints
        .into_iter()
        .filter(|cs| !cs.is_empty())
        .map(|cs| {
            let mut global_to_local: HashMap<usize, usize> = HashMap::new();
            let mut global_indices = Vec::new();
            let mut local_entries = Vec::new();
            let mut get_or_add = |g_idx: usize| -> usize {
                if let Some(&loc) = global_to_local.get(&g_idx) {
                    loc
                } else {
                    let loc = local_entries.len();
                    global_to_local.insert(g_idx, loc);
                    global_indices.push(g_idx);
                    local_entries.push(entries[g_idx]);
                    loc
                }
            };
            let local_constraints: Vec<PreparedConstraint> = cs
                .into_iter()
                .map(|c| {
                    let mut cloned = c.clone();
                    cloned.idx_a = get_or_add(c.idx_a);
                    cloned.idx_b = get_or_add(c.idx_b);
                    cloned
                })
                .collect();
            IslandWork {
                global_indices,
                local_entries,
                local_constraints,
            }
        })
        .collect();

    let results = JobPool::global().parallel_map(works, 1, |work| {
        let mut local_entries = work.local_entries.clone();
        let mut local_constraints = work.local_constraints.clone();
        apply_warm_start(&mut local_entries, &local_constraints);
        for iter in 0..PGS_VELOCITY_ITERS {
            solve_velocity_iteration(&mut local_entries, &mut local_constraints, iter % 2 == 1);
        }
        let mut local_cache = BTreeMap::new();
        store_warm_cache(&local_entries, &local_constraints, &mut local_cache);
        let dyn_updates: Vec<(usize, [f32; 3], [f32; 3])> = work
            .global_indices
            .iter()
            .zip(local_entries.iter())
            .filter_map(|(&g_idx, (_, b))| {
                (b.inv_mass > 0.0).then_some((g_idx, b.velocity, b.angular_velocity))
            })
            .collect();
        (dyn_updates, local_cache)
    });

    cache.clear();
    for (dyn_updates, local_cache) in results {
        for (g_idx, vel, ang_vel) in dyn_updates {
            entries[g_idx].1.velocity = vel;
            entries[g_idx].1.angular_velocity = ang_vel;
        }
        cache.extend(local_cache);
    }
}

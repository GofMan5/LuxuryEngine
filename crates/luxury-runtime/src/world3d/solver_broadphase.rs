//! Reusable solver scratch buffers, BVH-accelerated wake propagation, and CCD TOI pass.

use std::collections::BTreeMap;

use luxury_scene::Uuid;

use crate::Vec3;

use super::{
    ContactEvent3D,
    body::{Aabb3, Body3D},
    bvh::DynamicBvh,
    collision::{self, ContactManifold, find_first_toi_with_bvh},
    solver::{
        PreparedConstraint, integrate_rotation, prepare_constraints, solve_velocity_iteration,
    },
    solver_pgs::PosManifold,
};

/// Reusable per-world scratch buffers eliminating steady-state heap allocations
/// and redundant BVH rebuilds inside `step_rigid_bodies_with_scratch`.
#[derive(Debug, Clone, Default)]
pub struct SolverScratch {
    pub(super) pre_vels: Vec<[f32; 3]>,
    pub(super) mid_vels: Vec<Vec3>,
    pub(super) toi_handled: Vec<bool>,
    pub(super) bodies_snapshot: Vec<Body3D>,
    pub(super) post_snapshot: Vec<Body3D>,
    pub(super) in_contact: Vec<bool>,
    pub(super) grounded_flags: Vec<bool>,
    pub(super) is_dyn: Vec<bool>,
    pub(super) bvh: DynamicBvh,
    pub(super) bvh_leaves: Vec<(u32, Aabb3)>,
    pub(super) bvh_leaf_by_idx: Vec<u32>,
    pub(super) bvh_valid: bool,
    pub(super) bvh_hits: Vec<u32>,
    pub(super) pairs: Vec<(usize, usize)>,
    pub(super) manifolds: Vec<ContactManifold>,
    pub(super) post_manifolds: Vec<ContactManifold>,
    pub(super) constraints: Vec<PreparedConstraint>,
    pub(super) pos_manifolds: Vec<PosManifold>,
    pub(super) body_to_island: Vec<usize>,
    newly_woken: Vec<usize>,
    fast_indices: Vec<usize>,
    ccd_snapshot: Vec<Body3D>,
}

pub(super) fn propagate_wake_islands(
    entries: &mut [(Uuid, Body3D)],
    char_id: Option<Uuid>,
    use_bvh: bool,
    scratch: &mut SolverScratch,
) {
    for _ in 0..3 {
        scratch.newly_woken.clear();
        for i in 0..entries.len() {
            let (id_i, bi) = &entries[i];
            if !bi.active || !bi.sleeping || Some(*id_i) == char_id {
                continue;
            }
            let aabb_i = bi.aabb.inflated(0.02);
            let check_other = |j: usize| -> bool {
                if i == j {
                    return false;
                }
                let (id_j, bj) = &entries[j];
                if !bj.active || !aabb_i.overlaps(&bj.aabb) {
                    return false;
                }
                if Some(*id_j) == char_id {
                    return Vec3::from(bj.velocity).length_squared() > 1e-4;
                }
                bj.dynamic && !bj.sleeping
            };
            let should_wake = if use_bvh {
                scratch.bvh.query_aabb(&aabb_i, &mut scratch.bvh_hits);
                scratch.bvh_hits.iter().any(|&j| check_other(j as usize))
            } else {
                (0..entries.len()).any(check_other)
            };
            if should_wake {
                scratch.newly_woken.push(i);
            }
        }
        if scratch.newly_woken.is_empty() {
            break;
        }
        for &i in &scratch.newly_woken {
            entries[i].1.wake();
        }
    }
}

pub(super) fn run_ccd_pass(
    entries: &mut [(Uuid, Body3D)],
    char_id: Option<Uuid>,
    dt: f32,
    use_bvh: bool,
    scratch: &mut SolverScratch,
    contact_events: &mut Vec<ContactEvent3D>,
) {
    scratch.fast_indices.clear();
    let mut global_min_he = f32::INFINITY;
    let mut max_disp_len = 0.0_f32;
    for (_, b) in entries.iter() {
        if !b.active {
            continue;
        }
        let he = b.effective_half_extents();
        global_min_he = global_min_he.min(he[0].min(he[1]).min(he[2]));
    }
    for i in 0..entries.len() {
        let (id, b) = &entries[i];
        if !b.active || !b.dynamic || Some(*id) == char_id || b.sleeping {
            continue;
        }
        let disp = Vec3::from(b.velocity) * dt;
        let disp_len = disp.length();
        if disp_len <= 1e-5 {
            continue;
        }
        max_disp_len = max_disp_len.max(disp_len);
        let he = b.effective_half_extents();
        let min_he = he[0].min(he[1]).min(he[2]);
        if disp_len > 0.25 * min_he {
            scratch.fast_indices.push(i);
            continue;
        }
        // Exact global lower bound: if no active body in the world is thinner than
        // 4 * disp_len, no neighbor query can ever trigger CCD for this body.
        if disp_len <= 0.25 * global_min_he {
            continue;
        }
        let swept = collision::swept_aabb(b.aabb, disp, 0.01);
        let check_thin = |j: usize| -> bool {
            if j == i {
                return false;
            }
            let other = &entries[j].1;
            if !other.active || !swept.overlaps(&other.aabb) {
                return false;
            }
            let ohe = other.effective_half_extents();
            let omin = ohe[0].min(ohe[1]).min(ohe[2]);
            disp_len > 0.25 * min_he.min(omin)
        };
        let thin_neighbor = if use_bvh {
            scratch.bvh.query_aabb(&swept, &mut scratch.bvh_hits);
            scratch.bvh_hits.iter().any(|&j| check_thin(j as usize))
        } else {
            (0..entries.len()).any(check_thin)
        };
        if thin_neighbor {
            scratch.fast_indices.push(i);
        }
    }
    let _ = max_disp_len;

    if scratch.fast_indices.is_empty() {
        return;
    }

    scratch.ccd_snapshot.clear();
    scratch.ccd_snapshot.extend(entries.iter().map(|(_, b)| *b));
    let fast_len = scratch.fast_indices.len();
    for k in 0..fast_len {
        let idx = scratch.fast_indices[k];
        let mut remaining_t = 1.0_f32;
        for _bounce in 0..3 {
            let body = entries[idx].1;
            let disp = Vec3::from(body.velocity) * (dt * remaining_t);
            let ang = Vec3::from(body.angular_velocity) * (dt * remaining_t);
            let Some((toi, obs_idx)) = find_first_toi_with_bvh(
                idx,
                &scratch.ccd_snapshot,
                use_bvh.then_some(&scratch.bvh),
                &mut scratch.bvh_hits,
                disp,
                ang,
            ) else {
                if remaining_t < 1.0 {
                    let next_pos = Vec3::from(body.position) + disp;
                    let next_rot = integrate_rotation(
                        body.rotation,
                        Vec3::from(body.angular_velocity),
                        dt * remaining_t,
                    );
                    entries[idx].1.set_pose(next_pos, next_rot);
                    scratch.ccd_snapshot[idx] = entries[idx].1;
                    scratch.toi_handled[idx] = true;
                }
                break;
            };

            let sub_dt = dt * remaining_t * toi;
            let hit_pos = Vec3::from(body.position) + disp * toi;
            let hit_rot =
                integrate_rotation(body.rotation, Vec3::from(body.angular_velocity), sub_dt);
            entries[idx].1.set_pose(hit_pos, hit_rot);
            scratch.ccd_snapshot[idx] = entries[idx].1;
            scratch.toi_handled[idx] = true;

            let a_copy = entries[idx].1;
            let b_copy = entries[obs_idx].1;
            if let Some(m) = collision::build_pair_manifold(idx, &a_copy, obs_idx, &b_copy, -5e-4)
                && m.point_count > 0
            {
                let empty_cache = BTreeMap::new();
                let mut c = Vec::new();
                prepare_constraints(
                    entries,
                    &[m],
                    (dt * remaining_t).max(1e-4),
                    &empty_cache,
                    Some(contact_events),
                    -5e-4,
                    &mut c,
                );
                for iter in 0..12 {
                    solve_velocity_iteration(entries, &mut c, iter % 2 == 1);
                }
            }
            if entries[obs_idx].1.dynamic {
                entries[obs_idx].1.wake();
                scratch.ccd_snapshot[obs_idx] = entries[obs_idx].1;
            }
            remaining_t *= (1.0 - toi).max(0.0);
            if remaining_t <= 1e-4 {
                break;
            }
        }
    }
}

//! 6-DOF Sequential Impulse (Projected Gauss-Seidel) rigid-body solver with
//! Coulomb static/kinetic friction, split-impulse position stabilization,
//! persistent warm-starting, adaptive CCD TOI sub-stepping, and sleep settling.

pub use super::solver_broadphase::SolverScratch;
pub(super) use super::solver_pgs::{integrate_rotation, solve_velocity_iteration};
use super::{
    ContactEvent3D,
    body::Body3D,
    collision::{
        self, ContactManifold, collect_broadphase_pairs_bvh_into, filter_coplanar_seams_with_bvh,
    },
    earth::{IMPACT_EVENT_THRESHOLD_MPS, apply_angular_air_drag, apply_linear_air_drag},
    islands,
    joints::{self, Joint3D},
    solver_broadphase::{propagate_wake_islands, run_ccd_pass},
    solver_pgs::{
        apply_warm_start, effective_mass_inv, solve_positions_split_impulse,
        solve_velocity_islands_parallel, store_warm_cache, tangent_basis,
    },
    trimesh::{
        SolverExtras, append_world_collider_manifolds, build_body_pair_manifold,
        rebuild_post_manifold,
    },
};
use crate::Vec3;
use luxury_scene::Uuid;
use std::collections::BTreeMap;

/// Maximum linear fall speed safeguard for extreme unbounded drops (m/s).
/// Normal Earth terminal velocities (~10-90 m/s) emerge organically from quadratic air drag.
pub const MAX_FALL_SPEED: f32 = 500.0;

pub(super) const PGS_VELOCITY_ITERS: usize = 20;
pub(super) const PGS_POSITION_ITERS: usize = 8;
const BROADPHASE_MARGIN: f32 = 0.005;
const SPECULATIVE_GAP_MARGIN: f32 = 0.002;
pub(super) const PENETRATION_SLOP: f32 = 0.0;
pub(super) const BAUMGARTE_FACTOR: f32 = 0.35;
pub(super) const MAX_POS_CORRECTION_PER_ITER: f32 = 0.15;
const SLEEP_LINEAR_SPEED_SQ: f32 = 0.025 * 0.025;
const SLEEP_ANGULAR_SPEED_SQ: f32 = 0.04 * 0.04;
const SLEEP_TIME_SECS: f32 = 0.45;
const WARM_MATCH_DIST_SQ: f32 = 0.035 * 0.035;

/// Persistent accumulated impulses for a contact pair between two ticks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CachedManifoldImpulses {
    pub normal: [f32; 3],
    pub points: Vec<CachedPointImpulse>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CachedPointImpulse {
    pub local_a: [f32; 3],
    pub normal_impulse: f32,
    pub tangent_impulse: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PreparedPoint {
    pub(super) r_a: Vec3,
    pub(super) r_b: Vec3,
    pub(super) penetration: f32,
    pub(super) k_n: f32,
    pub(super) k_t1: f32,
    pub(super) k_t2: f32,
    pub(super) target_vn: f32,
    pub(super) jn_sum: f32,
    pub(super) jt_sum: [f32; 2],
}

#[derive(Debug, Clone)]
pub(super) struct PreparedConstraint {
    pub(super) idx_a: usize,
    pub(super) idx_b: usize,
    pub(super) normal: Vec3,
    pub(super) t1: Vec3,
    pub(super) t2: Vec3,
    pub(super) static_mu: f32,
    pub(super) kinetic_mu: f32,
    pub(super) points: [PreparedPoint; 4],
    pub(super) point_count: usize,
}

/// Zero-allocation steady-state variant of rigid-body stepping reusing `scratch`.
#[allow(clippy::too_many_arguments)]
pub fn step_rigid_bodies_with_scratch(
    entries: &mut Vec<(Uuid, Body3D)>,
    char_id: Option<Uuid>,
    extras: SolverExtras<'_>,
    joints_list: &mut [Joint3D],
    gravity: f32,
    air_density: f32,
    dt: f32,
    cache: &mut BTreeMap<(Uuid, Uuid), CachedManifoldImpulses>,
    contact_events: &mut Vec<ContactEvent3D>,
    scratch: &mut SolverScratch,
) {
    if dt <= 0.0 || entries.is_empty() {
        return;
    }
    let orig_len = entries.len();
    let terrain_idx = extras.terrain.map(|hf| {
        let mut anchor = Body3D::static_box([0.0; 3], [0.5; 3]);
        anchor.active = false;
        anchor.material = hf.material;
        entries.push((Uuid::nil(), anchor));
        orig_len
    });
    let mesh_start_idx = entries.len();
    for (id, mesh) in extras.static_meshes {
        let mut anchor = Body3D::static_box([0.0; 3], [0.5; 3]);
        anchor.active = false;
        anchor.material = mesh.material;
        entries.push((*id, anchor));
    }
    let substeps = if dt > 0.0055 { 2 } else { 1 };
    let sub_dt = dt / (substeps as f32);
    for _ in 0..substeps {
        step_rigid_bodies_substep(
            entries,
            char_id,
            extras,
            joints_list,
            terrain_idx,
            mesh_start_idx,
            gravity,
            air_density,
            sub_dt,
            cache,
            contact_events,
            scratch,
        );
    }
    entries.truncate(orig_len);
    scratch.bvh_leaf_by_idx.truncate(orig_len);
    if orig_len >= 128 && scratch.bvh_valid {
        sync_bvh(entries, dt, scratch);
    }
}

fn sync_bvh(entries: &[(Uuid, Body3D)], dt: f32, scratch: &mut SolverScratch) {
    let n = entries.len();
    let needs_rebuild = !scratch.bvh_valid || scratch.bvh_leaf_by_idx.len() != n;
    if !needs_rebuild {
        // Count escaped leaves in one linear O(N) pass before mutating the tree;
        // if >10% escaped, jump directly to a fast top-down rebuild instead of
        // paying O(N log N) AVL reinsertions and then throwing the tree away.
        let mut active_count = 0usize;
        let mut escaped_count = 0usize;
        let mut topology_changed = false;
        for (idx, (_, b)) in entries.iter().enumerate() {
            let leaf = scratch.bvh_leaf_by_idx[idx];
            if !b.active {
                if leaf != u32::MAX {
                    topology_changed = true;
                    break;
                }
                continue;
            }
            if leaf == u32::MAX {
                topology_changed = true;
                break;
            }
            active_count += 1;
            if !scratch.bvh.contains_leaf(leaf, &b.aabb) {
                escaped_count += 1;
                if escaped_count * 10 > n.max(10) {
                    break;
                }
            }
        }
        if !topology_changed && escaped_count == 0 {
            return;
        }
        if !topology_changed && escaped_count * 10 <= active_count.max(10) {
            for (idx, (_, b)) in entries.iter().enumerate() {
                if !b.active {
                    continue;
                }
                let leaf = scratch.bvh_leaf_by_idx[idx];
                if !scratch.bvh.contains_leaf(leaf, &b.aabb) {
                    let disp = [b.velocity[0] * dt, b.velocity[1] * dt, b.velocity[2] * dt];
                    scratch.bvh.update(leaf, b.aabb, disp);
                }
            }
            return;
        }
    }

    scratch.bvh_leaves.clear();
    scratch.bvh_leaves.extend(
        entries
            .iter()
            .enumerate()
            .filter(|(_, (_, b))| b.active)
            .map(|(i, (_, b))| (i as u32, b.aabb)),
    );
    scratch.bvh_leaf_by_idx.resize(n, u32::MAX);
    scratch
        .bvh
        .rebuild_from_entries_with_leaves(&mut scratch.bvh_leaves, &mut scratch.bvh_leaf_by_idx);
    scratch.bvh_valid = true;
}

#[allow(clippy::too_many_arguments)]
fn step_rigid_bodies_substep(
    entries: &mut [(Uuid, Body3D)],
    char_id: Option<Uuid>,
    extras: SolverExtras<'_>,
    joints_list: &mut [Joint3D],
    terrain_idx: Option<usize>,
    mesh_start_idx: usize,
    gravity: f32,
    air_density: f32,
    dt: f32,
    cache: &mut BTreeMap<(Uuid, Uuid), CachedManifoldImpulses>,
    contact_events: &mut Vec<ContactEvent3D>,
    scratch: &mut SolverScratch,
) {
    let n = entries.len();
    let use_bvh = n >= 128;

    let any_sleeping = entries.iter().any(|(_, b)| b.active && b.sleeping);
    if any_sleeping {
        if use_bvh {
            sync_bvh(entries, dt, scratch);
        }
        propagate_wake_islands(entries, char_id, use_bvh, scratch);
    }

    // Track pre-force velocities to preserve exact Velocity-Verlet kinematics.
    scratch.pre_vels.clear();
    scratch.mid_vels.clear();
    scratch.pre_vels.reserve(n);
    scratch.mid_vels.reserve(n);
    let mut has_dynamic = false;

    for (id, body) in entries.iter_mut() {
        let v = body.velocity;
        scratch.pre_vels.push(v);
        if !body.active || !body.dynamic || Some(*id) == char_id || body.sleeping {
            scratch.mid_vels.push(Vec3::from(v));
            continue;
        }
        has_dynamic = true;
        let v0 = Vec3::from(v);
        let mut v_mid = v0 + Vec3::new(0.0, -0.5 * gravity * dt, 0.0);
        v_mid = apply_linear_air_drag(body, v_mid, air_density, dt);
        scratch.mid_vels.push(v_mid);
        let mut v1 = v_mid + Vec3::new(0.0, -0.5 * gravity * dt, 0.0);
        v1.y = v1.y.max(-MAX_FALL_SPEED);
        body.velocity = v1.to_array();

        let inv_i = body.inv_inertia_world();
        let w = apply_angular_air_drag(
            body,
            Vec3::from(body.angular_velocity),
            inv_i,
            air_density,
            dt,
        );
        body.angular_velocity = w.to_array();
    }

    if !has_dynamic {
        return;
    }

    if use_bvh && !any_sleeping {
        sync_bvh(entries, dt, scratch);
    }

    // Continuous Collision Detection (CCD / TOI) pre-pass accelerated by BVH.
    scratch.toi_handled.clear();
    scratch.toi_handled.resize(n, false);
    run_ccd_pass(entries, char_id, dt, use_bvh, scratch, contact_events);

    // Collect contact manifolds via reused cached SAH DynamicBvh (`>= 128`) or SAP.
    scratch.bodies_snapshot.clear();
    scratch
        .bodies_snapshot
        .extend(entries.iter().map(|(_, b)| *b));
    if use_bvh {
        collect_broadphase_pairs_bvh_into(
            &scratch.bodies_snapshot,
            &scratch.bvh,
            BROADPHASE_MARGIN,
            &mut scratch.bvh_hits,
            &mut scratch.pairs,
        );
    } else {
        scratch.pairs.clear();
        scratch.pairs.extend(collision::collect_broadphase_pairs(
            &scratch.bodies_snapshot,
            BROADPHASE_MARGIN,
        ));
    }
    let mut manifolds = std::mem::take(&mut scratch.manifolds);
    manifolds.clear();
    for &(ia, ib) in &scratch.pairs {
        let involves_char = Some(entries[ia].0) == char_id || Some(entries[ib].0) == char_id;
        if involves_char
            && (!scratch.bodies_snapshot[ia].dynamic || !scratch.bodies_snapshot[ib].dynamic)
        {
            continue;
        }
        let gap_margin = if involves_char {
            0.0
        } else {
            SPECULATIVE_GAP_MARGIN
        };
        if let Some(m) = build_body_pair_manifold(
            ia,
            entries,
            &scratch.bodies_snapshot,
            ib,
            extras,
            -gap_margin,
        ) && m.point_count > 0
        {
            manifolds.push(m);
        }
    }
    append_world_collider_manifolds(
        &scratch.bodies_snapshot,
        entries,
        char_id,
        extras,
        terrain_idx,
        mesh_start_idx,
        -SPECULATIVE_GAP_MARGIN,
        &mut manifolds,
    );
    filter_coplanar_seams_with_bvh(
        &mut manifolds,
        &scratch.bodies_snapshot,
        use_bvh.then_some(&scratch.bvh),
        &mut scratch.bvh_hits,
    );

    // Track which bodies experienced contact constraints this tick.
    scratch.in_contact.clear();
    scratch.in_contact.resize(n, false);
    scratch.grounded_flags.clear();
    scratch.grounded_flags.resize(n, false);
    for m in &manifolds {
        if m.point_count == 0 {
            continue;
        }
        scratch.in_contact[m.idx_a] = true;
        scratch.in_contact[m.idx_b] = true;
        if m.normal.y > 0.55 {
            scratch.grounded_flags[m.idx_a] = true;
        }
        if m.normal.y < -0.55 {
            scratch.grounded_flags[m.idx_b] = true;
        }
    }

    let mut constraints = std::mem::take(&mut scratch.constraints);
    prepare_constraints(
        entries,
        &manifolds,
        dt,
        cache,
        Some(contact_events),
        0.0,
        &mut constraints,
    );
    if !constraints.is_empty() {
        scratch.is_dyn.clear();
        scratch
            .is_dyn
            .extend(entries.iter().map(|(_, b)| b.active && b.dynamic));
        let islands = islands::build_contact_islands(n, &scratch.is_dyn, &manifolds);
        if islands.len() >= 2 && constraints.len() >= 12 {
            solve_velocity_islands_parallel(
                entries,
                &constraints,
                &islands,
                &mut scratch.body_to_island,
                cache,
            );
        } else {
            apply_warm_start(entries, &constraints);
            for iter in 0..PGS_VELOCITY_ITERS {
                solve_velocity_iteration(entries, &mut constraints, iter % 2 == 1);
            }
            store_warm_cache(entries, &constraints, cache);
        }
    } else {
        cache.clear();
    }
    scratch.constraints = constraints;
    if !joints_list.is_empty() {
        for _ in 0..4 {
            joints::solve_joints_velocity(entries, joints_list, dt);
        }
    }

    // Integrate positions & orientations.
    for (idx, (id, body)) in entries.iter_mut().enumerate() {
        if !body.active || !body.dynamic || Some(*id) == char_id || body.sleeping {
            continue;
        }
        if !scratch.toi_handled[idx] {
            let lin_step = if scratch.in_contact[idx] {
                Vec3::from(body.velocity) * dt
            } else {
                scratch.mid_vels[idx] * dt
            };
            let pos = Vec3::from(body.position) + lin_step;
            let rot = integrate_rotation(body.rotation, Vec3::from(body.angular_velocity), dt);
            body.set_pose(pos, rot);
        }
        body.grounded = scratch.grounded_flags[idx];
    }

    // Re-collect post-integration manifolds for exact position stabilization.
    if !manifolds.is_empty() {
        scratch.post_snapshot.clear();
        scratch
            .post_snapshot
            .extend(entries.iter().map(|(_, b)| *b));
        let mut post_manifolds = std::mem::take(&mut scratch.post_manifolds);
        post_manifolds.clear();
        for m in &manifolds {
            if let Some(pm) = rebuild_post_manifold(
                m,
                entries,
                &scratch.post_snapshot,
                extras,
                terrain_idx,
                mesh_start_idx,
            ) && pm.point_count > 0
            {
                post_manifolds.push(pm);
            }
        }
        filter_coplanar_seams_with_bvh(
            &mut post_manifolds,
            &scratch.post_snapshot,
            use_bvh.then_some(&scratch.bvh),
            &mut scratch.bvh_hits,
        );
        if !post_manifolds.is_empty() {
            solve_positions_split_impulse(entries, &post_manifolds, &mut scratch.pos_manifolds);
        }
        scratch.post_manifolds = post_manifolds;
    }
    scratch.manifolds = manifolds;
    joints::solve_joints_position(entries, joints_list);

    // Update sleep timers on calm, supported bodies.
    for (idx, (id, body)) in entries.iter_mut().enumerate() {
        if !body.active || !body.dynamic || Some(*id) == char_id || body.sleeping {
            continue;
        }
        let v_sq = Vec3::from(body.velocity).length_squared();
        let w_sq = Vec3::from(body.angular_velocity).length_squared();
        if scratch.in_contact[idx]
            && v_sq <= SLEEP_LINEAR_SPEED_SQ
            && w_sq <= SLEEP_ANGULAR_SPEED_SQ
        {
            body.sleep_timer += dt;
            if body.sleep_timer >= SLEEP_TIME_SECS {
                body.sleeping = true;
                body.velocity = [0.0; 3];
                body.angular_velocity = [0.0; 3];
            }
        } else {
            body.sleep_timer = 0.0;
        }
    }
}

pub(super) fn prepare_constraints(
    entries: &[(Uuid, Body3D)],
    manifolds: &[ContactManifold],
    dt: f32,
    cache: &BTreeMap<(Uuid, Uuid), CachedManifoldImpulses>,
    mut contact_events: Option<&mut Vec<ContactEvent3D>>,
    event_min_pen: f32,
    out: &mut Vec<PreparedConstraint>,
) {
    out.clear();
    for m in manifolds {
        if m.point_count == 0 {
            continue;
        }
        let (id_a, ba) = &entries[m.idx_a];
        let (id_b, bb) = &entries[m.idx_b];
        if ba.inv_mass <= 0.0 && bb.inv_mass <= 0.0 {
            continue;
        }
        let n = m.normal;
        let (t1, t2) = tangent_basis(n);
        let pos_a = Vec3::from(ba.position);
        let pos_b = Vec3::from(bb.position);
        let va = Vec3::from(ba.velocity);
        let wa = Vec3::from(ba.angular_velocity);
        let vb = Vec3::from(bb.velocity);
        let wb = Vec3::from(bb.angular_velocity);
        let inv_ia = ba.inv_inertia_world();
        let inv_ib = bb.inv_inertia_world();
        let cached = cache.get(&(*id_a, *id_b));

        let dummy = PreparedPoint {
            r_a: Vec3::ZERO,
            r_b: Vec3::ZERO,
            penetration: 0.0,
            k_n: 0.0,
            k_t1: 0.0,
            k_t2: 0.0,
            target_vn: 0.0,
            jn_sum: 0.0,
            jt_sum: [0.0; 2],
        };
        let mut points = [dummy; 4];
        let mut max_impact_speed = 0.0_f32;
        let mut max_impact_point = [0.0_f32; 3];

        for (i, cp) in m.points[..m.point_count].iter().enumerate() {
            let r_a = cp.world_point_a - pos_a;
            let r_b = cp.world_point_b - pos_b;
            let k_n = effective_mass_inv(ba.inv_mass, bb.inv_mass, inv_ia, inv_ib, r_a, r_b, n);
            let k_t1 = effective_mass_inv(ba.inv_mass, bb.inv_mass, inv_ia, inv_ib, r_a, r_b, t1);
            let k_t2 = effective_mass_inv(ba.inv_mass, bb.inv_mass, inv_ia, inv_ib, r_a, r_b, t2);

            let v_rel = (va + wa.cross(r_a)) - (vb + wb.cross(r_b));
            let vn_init = v_rel.dot(n);
            if cp.penetration >= event_min_pen && -vn_init > max_impact_speed {
                max_impact_speed = -vn_init;
                max_impact_point = cp.world_point_a.to_array();
            }

            let target_vn = if cp.penetration >= 0.0 {
                if -vn_init > m.material.restitution_threshold {
                    m.material.restitution * (-vn_init)
                } else {
                    0.0
                }
            } else {
                // Speculative contact: allow closing the remaining gap cleanly without bouncing early.
                let gap = -cp.penetration;
                if -vn_init > m.material.restitution_threshold {
                    let after_gap = -vn_init - gap / dt;
                    if after_gap > 0.0 {
                        m.material.restitution * after_gap - gap / dt
                    } else {
                        -gap / dt
                    }
                } else {
                    -gap / dt
                }
            };

            let (jn_sum, jt_sum) = if cp.penetration >= 0.0
                && let Some(prev) = cached
                && Vec3::from(prev.normal).dot(n) > 0.96
            {
                let local_a = ba.rotation.conjugate() * r_a;
                prev.points
                    .iter()
                    .find(|p| {
                        (Vec3::from(p.local_a) - local_a).length_squared() <= WARM_MATCH_DIST_SQ
                    })
                    .map(|p| (p.normal_impulse, p.tangent_impulse))
                    .unwrap_or((0.0, [0.0; 2]))
            } else {
                (0.0, [0.0; 2])
            };

            points[i] = PreparedPoint {
                r_a,
                r_b,
                penetration: cp.penetration,
                k_n,
                k_t1,
                k_t2,
                target_vn,
                jn_sum,
                jt_sum,
            };
        }

        if max_impact_speed >= IMPACT_EVENT_THRESHOLD_MPS
            && let Some(events) = contact_events.as_deref_mut()
            && !events.iter().any(|e| {
                (e.body_a == *id_a && e.body_b == *id_b) || (e.body_a == *id_b && e.body_b == *id_a)
            })
        {
            events.push(ContactEvent3D {
                body_a: *id_a,
                body_b: *id_b,
                impact_speed: max_impact_speed,
                point: max_impact_point,
                normal: n.to_array(),
            });
        }

        out.push(PreparedConstraint {
            idx_a: m.idx_a,
            idx_b: m.idx_b,
            normal: n,
            t1,
            t2,
            static_mu: m.material.static_friction,
            kinetic_mu: m.material.kinetic_friction,
            points,
            point_count: m.point_count,
        });
    }
}

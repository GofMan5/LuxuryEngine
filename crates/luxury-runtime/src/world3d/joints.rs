//! 6-DOF Rigid-Body Joints (`Fixed`, `BallSocket`, `Hinge`, `Slider`, `SpringDamper`),
//! `break_force`/`break_torque` fracturing, and Rust-like structural building stability graphs.

use super::body::Body3D;
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::Uuid;
use std::collections::{HashMap, VecDeque};

/// Stable handle identifying a constraint joint in [`super::World3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub u64);

/// Supported mechanical and structural joint kinds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
    Fixed {
        rest_rotation: Quat,
    },
    BallSocket {
        max_cone_rad: Option<f32>,
        axis_a: Vec3,
        axis_b: Vec3,
    },
    Hinge {
        axis_a: Vec3,
        axis_b: Vec3,
        limits_rad: Option<(f32, f32)>,
        motor_speed: f32,
        motor_max_torque: f32,
    },
    Slider {
        axis_a: Vec3,
        limits_m: Option<(f32, f32)>,
    },
    SpringDamper {
        rest_length: f32,
        stiffness: f32,
        damping: f32,
    },
}

/// Active joint constraint connecting `body_a` to `body_b` (or world anchor when `body_b == None`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint3D {
    pub id: JointId,
    pub body_a: Uuid,
    pub body_b: Option<Uuid>,
    /// Local anchor on `body_a`.
    pub anchor_a: [f32; 3],
    /// Local anchor on `body_b`, or world-local point if `body_b == None`.
    pub anchor_b: [f32; 3],
    pub kind: JointKind,
    pub break_force: Option<f32>,
    pub break_torque: Option<f32>,
    pub broken: bool,
    pub last_force_n: f32,
    pub last_torque_nm: f32,
}

impl Joint3D {
    pub fn recenter_world_anchor(&mut self, shift: [f32; 3]) {
        if self.body_b.is_none() {
            self.anchor_b[0] -= shift[0];
            self.anchor_b[1] -= shift[1];
            self.anchor_b[2] -= shift[2];
        }
    }
}

/// Applies Sequential Impulse velocity constraints (Linear + Angular motors/limits) for joints.
pub fn solve_joints_velocity(entries: &mut [(Uuid, Body3D)], joints: &mut [Joint3D], dt: f32) {
    if joints.is_empty() || dt <= 0.0 {
        return;
    }
    let idx_map: HashMap<Uuid, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();

    for joint in joints.iter_mut() {
        if joint.broken {
            continue;
        }
        let Some(&ia) = idx_map.get(&joint.body_a) else {
            continue;
        };
        let ib_opt = joint.body_b.and_then(|id| idx_map.get(&id).copied());
        if joint.body_b.is_some() && ib_opt.is_none() {
            continue;
        }
        let ba = entries[ia].1;
        let bb = ib_opt.map(|ib| entries[ib].1);
        let inv_ma = if ba.dynamic { ba.inv_mass } else { 0.0 };
        let inv_mb = bb.map_or(0.0, |b| if b.dynamic { b.inv_mass } else { 0.0 });
        if inv_ma <= 0.0 && inv_mb <= 0.0 {
            continue;
        }
        let inv_ia = if ba.dynamic && !ba.angular_locked {
            ba.inv_inertia_world()
        } else {
            Mat3::ZERO
        };
        let inv_ib = bb.map_or(Mat3::ZERO, |b| {
            if b.dynamic && !b.angular_locked {
                b.inv_inertia_world()
            } else {
                Mat3::ZERO
            }
        });

        let r_a = ba.rotation * Vec3::from(joint.anchor_a);
        let wa = Vec3::from(ba.position) + r_a;
        let (r_b, wb) = match bb {
            Some(b) => {
                let rb = b.rotation * Vec3::from(joint.anchor_b);
                (rb, Vec3::from(b.position) + rb)
            }
            None => (Vec3::ZERO, Vec3::from(joint.anchor_b)),
        };

        let va = Vec3::from(ba.velocity) + Vec3::from(ba.angular_velocity).cross(r_a);
        let vb = bb.map_or(Vec3::ZERO, |b| {
            Vec3::from(b.velocity) + Vec3::from(b.angular_velocity).cross(r_b)
        });
        let rel_v = va - vb;

        let mut linear_impulse = Vec3::ZERO;
        let mut angular_impulse = Vec3::ZERO;

        match joint.kind {
            JointKind::SpringDamper {
                rest_length,
                stiffness,
                damping,
            } => {
                let delta = wa - wb;
                let dist = delta.length();
                if dist > 1e-5 {
                    let dir = delta / dist;
                    let force = -stiffness * (dist - rest_length) - damping * rel_v.dot(dir);
                    linear_impulse = dir * (force * dt);
                }
            }
            JointKind::Slider { axis_a, limits_m } => {
                let axis = (ba.rotation * axis_a).normalize_or_zero();
                let (t1, t2) = ortho_basis(axis);
                // Constrain lateral motion perpendicular to slider axis.
                for perp in [t1, t2] {
                    let k = point_eff_mass(inv_ma, inv_mb, inv_ia, inv_ib, r_a, r_b, perp);
                    if k > 1e-8 {
                        let bias = perp.dot(wa - wb) * (0.2 / dt);
                        let jn = -(rel_v.dot(perp) + bias) / k;
                        linear_impulse += perp * jn;
                    }
                }
                if let Some((min_m, max_m)) = limits_m {
                    let pos_along = (wb - wa).dot(axis);
                    if pos_along < min_m || pos_along > max_m {
                        let limit_pen = if pos_along < min_m {
                            pos_along - min_m
                        } else {
                            pos_along - max_m
                        };
                        let k = point_eff_mass(inv_ma, inv_mb, inv_ia, inv_ib, r_a, r_b, axis);
                        if k > 1e-8 {
                            let jn = -(rel_v.dot(axis) - limit_pen * (0.2 / dt)) / k;
                            linear_impulse += axis * jn;
                        }
                    }
                }
                angular_impulse = solve_fixed_rotation(
                    ba.rotation,
                    bb.map_or(Quat::IDENTITY, |b| b.rotation),
                    Quat::IDENTITY,
                    inv_ia,
                    inv_ib,
                    Vec3::from(ba.angular_velocity),
                    bb.map_or(Vec3::ZERO, |b| Vec3::from(b.angular_velocity)),
                    dt,
                );
            }
            JointKind::Fixed { rest_rotation } => {
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    let k = point_eff_mass(inv_ma, inv_mb, inv_ia, inv_ib, r_a, r_b, axis);
                    if k > 1e-8 {
                        let bias = axis.dot(wa - wb) * (0.22 / dt);
                        let jn = -(rel_v.dot(axis) + bias) / k;
                        linear_impulse += axis * jn;
                    }
                }
                angular_impulse = solve_fixed_rotation(
                    ba.rotation,
                    bb.map_or(Quat::IDENTITY, |b| b.rotation),
                    rest_rotation,
                    inv_ia,
                    inv_ib,
                    Vec3::from(ba.angular_velocity),
                    bb.map_or(Vec3::ZERO, |b| Vec3::from(b.angular_velocity)),
                    dt,
                );
            }
            JointKind::BallSocket {
                max_cone_rad,
                axis_a,
                axis_b,
            } => {
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    let k = point_eff_mass(inv_ma, inv_mb, inv_ia, inv_ib, r_a, r_b, axis);
                    if k > 1e-8 {
                        let bias = axis.dot(wa - wb) * (0.22 / dt);
                        let jn = -(rel_v.dot(axis) + bias) / k;
                        linear_impulse += axis * jn;
                    }
                }
                if let Some(cone_max) = max_cone_rad {
                    let wa_axis = (ba.rotation * axis_a).normalize_or_zero();
                    let wb_axis =
                        (bb.map_or(Quat::IDENTITY, |b| b.rotation) * axis_b).normalize_or_zero();
                    let dot = wa_axis.dot(wb_axis).clamp(-1.0, 1.0);
                    let ang = dot.acos();
                    if ang > cone_max {
                        let swing_axis = wb_axis.cross(wa_axis).normalize_or_zero();
                        let eff_w = inv_inertia_scalar(inv_ia, inv_ib, swing_axis);
                        if eff_w > 1e-8 {
                            let rel_w = Vec3::from(ba.angular_velocity)
                                - bb.map_or(Vec3::ZERO, |b| Vec3::from(b.angular_velocity));
                            let bias = (ang - cone_max) * (0.25 / dt);
                            let j_w = -(rel_w.dot(swing_axis) + bias) / eff_w;
                            angular_impulse += swing_axis * j_w;
                        }
                    }
                }
            }
            JointKind::Hinge {
                axis_a,
                axis_b,
                limits_rad,
                motor_speed,
                motor_max_torque,
            } => {
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    let k = point_eff_mass(inv_ma, inv_mb, inv_ia, inv_ib, r_a, r_b, axis);
                    if k > 1e-8 {
                        let bias = axis.dot(wa - wb) * (0.25 / dt);
                        let jn = -(rel_v.dot(axis) + bias) / k;
                        linear_impulse += axis * jn;
                    }
                }
                let ha = (ba.rotation * axis_a).normalize_or_zero();
                let hb = (bb.map_or(Quat::IDENTITY, |b| b.rotation) * axis_b).normalize_or_zero();
                let err_vec = ha.cross(hb);
                let rel_w = Vec3::from(ba.angular_velocity)
                    - bb.map_or(Vec3::ZERO, |b| Vec3::from(b.angular_velocity));
                let (p1, p2) = ortho_basis(ha);
                for ortho in [p1, p2] {
                    let eff_w = inv_inertia_scalar(inv_ia, inv_ib, ortho);
                    if eff_w > 1e-8 {
                        let j_align =
                            -(rel_w.dot(ortho) - err_vec.dot(ortho) * (0.25 / dt)) / eff_w;
                        angular_impulse += ortho * j_align;
                    }
                }
                if motor_max_torque > 0.0 {
                    let eff_w = inv_inertia_scalar(inv_ia, inv_ib, ha);
                    if eff_w > 1e-8 {
                        let w_along = (rel_w + inv_ia * angular_impulse).dot(ha);
                        let max_j = motor_max_torque * dt;
                        let j_motor = ((motor_speed - w_along) / eff_w).clamp(-max_j, max_j);
                        angular_impulse += ha * j_motor;
                    }
                }
                if let Some((min_ang, max_ang)) = limits_rad {
                    let q_rel = bb.map_or(Quat::IDENTITY, |b| b.rotation).conjugate() * ba.rotation;
                    let ang = 2.0 * q_rel.xyz().dot(axis_b).atan2(q_rel.w);
                    if ang < min_ang || ang > max_ang {
                        let corr = if ang < min_ang {
                            ang - min_ang
                        } else {
                            ang - max_ang
                        };
                        let eff_w = inv_inertia_scalar(inv_ia, inv_ib, ha);
                        if eff_w > 1e-8 {
                            let j_lim = -(rel_w.dot(ha) + corr * (0.25 / dt)) / eff_w;
                            angular_impulse += ha * j_lim;
                        }
                    }
                }
            }
        }

        let force_n = linear_impulse.length() / dt;
        let torque_nm = (angular_impulse + r_a.cross(linear_impulse)).length() / dt;
        joint.last_force_n = force_n;
        joint.last_torque_nm = torque_nm;
        if joint.break_force.is_some_and(|max_f| force_n > max_f)
            || joint.break_torque.is_some_and(|max_t| torque_nm > max_t)
        {
            joint.broken = true;
            continue;
        }

        apply_joint_impulse(
            entries,
            ia,
            ib_opt,
            r_a,
            r_b,
            inv_ma,
            inv_mb,
            inv_ia,
            inv_ib,
            linear_impulse,
            angular_impulse,
        );
    }
}

/// Stabilizes joint anchor separation drift after velocity integration.
pub fn solve_joints_position(entries: &mut [(Uuid, Body3D)], joints: &[Joint3D]) {
    if joints.is_empty() {
        return;
    }
    let idx_map: HashMap<Uuid, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    for joint in joints {
        if joint.broken
            || matches!(
                joint.kind,
                JointKind::SpringDamper { .. } | JointKind::Slider { .. }
            )
        {
            continue;
        }
        let Some(&ia) = idx_map.get(&joint.body_a) else {
            continue;
        };
        let ib_opt = joint.body_b.and_then(|id| idx_map.get(&id).copied());
        let ba = entries[ia].1;
        let bb = ib_opt.map(|ib| entries[ib].1);
        let inv_ma = if ba.dynamic { ba.inv_mass } else { 0.0 };
        let inv_mb = bb.map_or(0.0, |b| if b.dynamic { b.inv_mass } else { 0.0 });
        let tot = inv_ma + inv_mb;
        if tot <= 1e-8 {
            continue;
        }
        let wa = Vec3::from(ba.position) + ba.rotation * Vec3::from(joint.anchor_a);
        let wb = match bb {
            Some(b) => Vec3::from(b.position) + b.rotation * Vec3::from(joint.anchor_b),
            None => Vec3::from(joint.anchor_b),
        };
        let err = wb - wa;
        if err.length_squared() <= 1e-7 {
            continue;
        }
        let corr = err * 0.45;
        if inv_ma > 0.0 {
            let next_p = Vec3::from(ba.position) + corr * (inv_ma / tot);
            entries[ia].1.set_pose(next_p, ba.rotation);
        }
        if let (Some(ib), Some(b)) = (ib_opt, bb)
            && inv_mb > 0.0
        {
            let next_p = Vec3::from(b.position) - corr * (inv_mb / tot);
            entries[ib].1.set_pose(next_p, b.rotation);
        }
    }
}

/// Rust-style modular structural stability solver: foundations provide `1.0` stability,
/// each non-foundation edge loses `decay`, and unsupported pieces fracture automatically.
#[derive(Debug, Clone, Default)]
pub struct StructuralGraph {
    pub nodes: HashMap<Uuid, StructuralNode>,
    pub edges: Vec<(Uuid, Uuid, JointId)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StructuralNode {
    pub is_foundation: bool,
    pub decay: f32,
    pub min_stability: f32,
    pub stability: f32,
}

impl StructuralGraph {
    /// Propagates support breadth-first from foundations and breaks joints on collapsed nodes.
    pub fn evaluate_stability(&mut self, joints: &mut [Joint3D]) -> Vec<Uuid> {
        let mut adj: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for &(a, b, jid) in &self.edges {
            if joints.iter().any(|j| j.id == jid && !j.broken) {
                adj.entry(a).or_default().push(b);
                adj.entry(b).or_default().push(a);
            }
        }
        let mut queue = VecDeque::new();
        for (&id, n) in &mut self.nodes {
            n.stability = if n.is_foundation {
                queue.push_back(id);
                1.0
            } else {
                0.0
            };
        }
        while let Some(u) = queue.pop_front() {
            let u_stab = self.nodes[&u].stability;
            if let Some(nbrs) = adj.get(&u) {
                for &v in nbrs {
                    if let Some(vn) = self.nodes.get_mut(&v) {
                        let cand = (u_stab - vn.decay).max(0.0);
                        if cand > vn.stability + 1e-4 {
                            vn.stability = cand;
                            queue.push_back(v);
                        }
                    }
                }
            }
        }
        let collapsed: Vec<Uuid> = self
            .nodes
            .iter()
            .filter_map(|(&id, n)| {
                (!n.is_foundation && n.stability < n.min_stability).then_some(id)
            })
            .collect();
        for &cid in &collapsed {
            for &(a, b, jid) in &self.edges {
                if a == cid || b == cid {
                    for j in joints.iter_mut() {
                        if j.id == jid {
                            j.broken = true;
                        }
                    }
                }
            }
        }
        collapsed
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_joint_impulse(
    entries: &mut [(Uuid, Body3D)],
    ia: usize,
    ib_opt: Option<usize>,
    r_a: Vec3,
    r_b: Vec3,
    inv_ma: f32,
    inv_mb: f32,
    inv_ia: Mat3,
    inv_ib: Mat3,
    lin_j: Vec3,
    ang_j: Vec3,
) {
    if inv_ma > 0.0 {
        let b = &mut entries[ia].1;
        b.wake();
        b.velocity = (Vec3::from(b.velocity) + lin_j * inv_ma).to_array();
        b.angular_velocity =
            (Vec3::from(b.angular_velocity) + inv_ia * (r_a.cross(lin_j) + ang_j)).to_array();
    }
    if let Some(ib) = ib_opt
        && inv_mb > 0.0
    {
        let b = &mut entries[ib].1;
        b.wake();
        b.velocity = (Vec3::from(b.velocity) - lin_j * inv_mb).to_array();
        b.angular_velocity =
            (Vec3::from(b.angular_velocity) - inv_ib * (r_b.cross(lin_j) + ang_j)).to_array();
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_fixed_rotation(
    rot_a: Quat,
    rot_b: Quat,
    rest_rot: Quat,
    inv_ia: Mat3,
    inv_ib: Mat3,
    w_a: Vec3,
    w_b: Vec3,
    dt: f32,
) -> Vec3 {
    let mut err_q = (rot_a * (rot_b * rest_rot).conjugate()).normalize();
    if err_q.w < 0.0 {
        err_q = -err_q;
    }
    let rot_err = err_q.xyz() * 2.0;
    let rel_w = w_a - w_b;
    let mut out = Vec3::ZERO;
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        let eff = inv_inertia_scalar(inv_ia, inv_ib, axis);
        if eff > 1e-8 {
            out += axis * (-(rel_w.dot(axis) + rot_err.dot(axis) * (0.2 / dt)) / eff);
        }
    }
    out
}

#[inline]
fn point_eff_mass(
    inv_ma: f32,
    inv_mb: f32,
    inv_ia: Mat3,
    inv_ib: Mat3,
    r_a: Vec3,
    r_b: Vec3,
    n: Vec3,
) -> f32 {
    let ra_n = r_a.cross(n);
    let rb_n = r_b.cross(n);
    inv_ma + inv_mb + ra_n.dot(inv_ia * ra_n) + rb_n.dot(inv_ib * rb_n)
}

#[inline]
fn inv_inertia_scalar(inv_ia: Mat3, inv_ib: Mat3, axis: Vec3) -> f32 {
    axis.dot(inv_ia * axis) + axis.dot(inv_ib * axis)
}

#[inline]
fn ortho_basis(n: Vec3) -> (Vec3, Vec3) {
    let hint = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let t1 = hint.cross(n).normalize_or_zero();
    let t2 = n.cross(t1).normalize_or_zero();
    (t1, t2)
}

#[cfg(test)]
mod tests {
    use super::super::{Move3D, World3D};
    use super::*;
    use std::time::Duration;

    #[test]
    fn hinge_motor_rotates_door_and_breakable_joint_snaps_with_cascade_collapse() {
        let mut world = World3D::new();
        let door_id = Uuid::from_u128(10);
        let door = Body3D::dynamic_box([0.5, 2.0, 0.0], [0.5, 1.0, 0.08]);
        world.insert(door_id, door).unwrap();
        let hinge_id = world.add_joint(Joint3D {
            id: JointId(1),
            body_a: door_id,
            body_b: None,
            anchor_a: [-0.5, 0.0, 0.0],
            anchor_b: [0.0, 2.0, 0.0],
            kind: JointKind::Hinge {
                axis_a: Vec3::Y,
                axis_b: Vec3::Y,
                limits_rad: None,
                motor_speed: 3.0,
                motor_max_torque: 500.0,
            },
            break_force: None,
            break_torque: None,
            broken: false,
            last_force_n: 0.0,
            last_torque_nm: 0.0,
        });
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..30 {
            world.step(dt, Move3D::default()).unwrap();
        }
        let d = world.body(door_id).unwrap();
        assert!(d.angular_velocity[1].abs() > 1.0, "hinge motor spun door");
        assert!(
            !world
                .joints()
                .iter()
                .find(|j| j.id == hinge_id)
                .unwrap()
                .broken
        );

        // Breakable fixed joint holding heavy weight beyond break_force -> snaps automatically!
        let heavy_id = Uuid::from_u128(20);
        let heavy = Body3D::dynamic_box([5.0, 5.0, 0.0], [0.5, 0.5, 0.5]).with_mass_kg(200.0);
        world.insert(heavy_id, heavy).unwrap();
        let weak_id = world.add_joint(Joint3D {
            id: JointId(2),
            body_a: heavy_id,
            body_b: None,
            anchor_a: [0.0, 0.5, 0.0],
            anchor_b: [5.0, 5.5, 0.0],
            kind: JointKind::Fixed {
                rest_rotation: Quat::IDENTITY,
            },
            break_force: Some(150.0), // Weight is 200 * 9.81 = 1962 N -> breaks!
            break_torque: None,
            broken: false,
            last_force_n: 0.0,
            last_torque_nm: 0.0,
        });
        for _ in 0..10 {
            world.step(dt, Move3D::default()).unwrap();
        }
        assert!(
            world
                .joints()
                .iter()
                .find(|j| j.id == weak_id)
                .unwrap()
                .broken
        );

        // StructuralGraph cascade stability collapse when foundation loses link.
        let (f, w1, w2) = (
            Uuid::from_u128(100),
            Uuid::from_u128(101),
            Uuid::from_u128(102),
        );
        let mut graph = StructuralGraph::default();
        graph.nodes.insert(
            f,
            StructuralNode {
                is_foundation: true,
                decay: 0.0,
                min_stability: 1.0,
                stability: 1.0,
            },
        );
        graph.nodes.insert(
            w1,
            StructuralNode {
                is_foundation: false,
                decay: 0.25,
                min_stability: 0.2,
                stability: 0.0,
            },
        );
        graph.nodes.insert(
            w2,
            StructuralNode {
                is_foundation: false,
                decay: 0.25,
                min_stability: 0.2,
                stability: 0.0,
            },
        );
        let mut g_joints = vec![
            Joint3D {
                id: JointId(10),
                body_a: f,
                body_b: Some(w1),
                anchor_a: [0.0; 3],
                anchor_b: [0.0; 3],
                kind: JointKind::Fixed {
                    rest_rotation: Quat::IDENTITY,
                },
                break_force: None,
                break_torque: None,
                broken: false,
                last_force_n: 0.0,
                last_torque_nm: 0.0,
            },
            Joint3D {
                id: JointId(11),
                body_a: w1,
                body_b: Some(w2),
                anchor_a: [0.0; 3],
                anchor_b: [0.0; 3],
                kind: JointKind::Fixed {
                    rest_rotation: Quat::IDENTITY,
                },
                break_force: None,
                break_torque: None,
                broken: false,
                last_force_n: 0.0,
                last_torque_nm: 0.0,
            },
        ];
        graph.edges.push((f, w1, JointId(10)));
        graph.edges.push((w1, w2, JointId(11)));
        assert!(graph.evaluate_stability(&mut g_joints).is_empty());
        g_joints[0].broken = true; // Destroy base support!
        let collapsed = graph.evaluate_stability(&mut g_joints);
        assert!(collapsed.contains(&w1) && collapsed.contains(&w2));
        assert!(g_joints[1].broken);
    }
}

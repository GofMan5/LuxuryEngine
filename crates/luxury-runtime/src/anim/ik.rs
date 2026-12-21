//! Analytical Inverse Kinematics: Two-Bone Limb IK, Terrain Foot IK via `World3D::raycast`,
//! Clamped Spine/Head Look-At chain, and Two-Hand Weapon Foregrip IK.

use crate::world3d::World3D;
use glam::{Quat, Vec3};

/// Resolved joint world delta rotations and effector endpoint for a 2-bone limb chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoBoneIkResult {
    pub upper_rot: Quat,
    pub lower_rot: Quat,
    pub new_mid_pos: Vec3,
    pub new_end_pos: Vec3,
}

/// Analytical Law-of-Cosines Two-Bone IK solver with pole-vector plane orientation.
pub fn solve_two_bone_ik(
    root_pos: Vec3,
    mid_pos: Vec3,
    end_pos: Vec3,
    target_pos: Vec3,
    pole_pos: Vec3,
) -> TwoBoneIkResult {
    let upper_vec = mid_pos - root_pos;
    let lower_vec = end_pos - mid_pos;
    let len_a = upper_vec.length().max(1e-4);
    let len_b = lower_vec.length().max(1e-4);
    let to_target = target_pos - root_pos;
    let max_reach = (len_a + len_b) * 0.999;
    let min_reach = (len_a - len_b).abs().max(0.02);
    let dist = to_target.length().clamp(min_reach, max_reach);
    let target_dir = to_target.normalize_or_zero();
    if target_dir.length_squared() < 0.5 {
        return TwoBoneIkResult {
            upper_rot: Quat::IDENTITY,
            lower_rot: Quat::IDENTITY,
            new_mid_pos: mid_pos,
            new_end_pos: end_pos,
        };
    }

    let cos_upper =
        ((len_a * len_a + dist * dist - len_b * len_b) / (2.0 * len_a * dist)).clamp(-1.0, 1.0);
    let sin_upper = (1.0 - cos_upper * cos_upper).max(0.0).sqrt();

    // Build orthonormal bend plane spanning `target_dir` and `pole_pos - root_pos`.
    let pole_dir = pole_pos - root_pos;
    let ortho_pole = (pole_dir - target_dir * pole_dir.dot(target_dir))
        .try_normalize()
        .unwrap_or_else(|| target_dir.any_orthonormal_vector());

    let desired_upper_dir = (target_dir * cos_upper + ortho_pole * sin_upper).normalize();
    let new_mid_pos = root_pos + desired_upper_dir * len_a;
    let desired_end_pos = root_pos + target_dir * dist;
    let desired_lower_dir = (desired_end_pos - new_mid_pos).normalize_or_zero();

    let upper_rot = Quat::from_rotation_arc(upper_vec.normalize_or_zero(), desired_upper_dir);
    let rotated_lower_dir = upper_rot * lower_vec.normalize_or_zero();
    let lower_rot = Quat::from_rotation_arc(rotated_lower_dir, desired_lower_dir);

    TwoBoneIkResult {
        upper_rot,
        lower_rot,
        new_mid_pos,
        new_end_pos: new_mid_pos + desired_lower_dir * len_b,
    }
}

/// Outputs for left/right foot placement & pelvis vertical offset on sloped/uneven ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootIkResult {
    pub left_foot_y: f32,
    pub right_foot_y: f32,
    pub pelvis_offset_y: f32,
    pub left_slope_rot: Quat,
    pub right_slope_rot: Quat,
}

/// Raycasts downward under left and right feet in `World3D`, aligning feet & lowering pelvis.
pub fn solve_terrain_foot_ik(
    world: &World3D,
    left_foot: Vec3,
    right_foot: Vec3,
    max_step_down: f32,
) -> FootIkResult {
    let probe_foot = |foot: Vec3| -> (f32, Quat) {
        let origin = [foot.x, foot.y + 0.55, foot.z];
        let max_d = 0.55 + max_step_down.max(0.1);
        if let Some(hit) = world.raycast(origin, [0.0, -1.0, 0.0], max_d, None) {
            let normal = Vec3::from(hit.normal).normalize_or_zero();
            let rot = if normal.y > 0.25 {
                Quat::from_rotation_arc(Vec3::Y, normal)
            } else {
                Quat::IDENTITY
            };
            (hit.point[1], rot)
        } else {
            (foot.y, Quat::IDENTITY)
        }
    };

    let (left_foot_y, left_slope_rot) = probe_foot(left_foot);
    let (right_foot_y, right_slope_rot) = probe_foot(right_foot);
    let left_delta = left_foot_y - left_foot.y;
    let right_delta = right_foot_y - right_foot.y;
    let pelvis_offset_y = left_delta
        .min(right_delta)
        .clamp(-max_step_down.max(0.1), 0.35);

    FootIkResult {
        left_foot_y,
        right_foot_y,
        pelvis_offset_y,
        left_slope_rot,
        right_slope_rot,
    }
}

/// Distributes a clamped look-at yaw/pitch delta across a spine/neck/head bone chain.
pub fn solve_look_at_chain(
    chain_forwards: &[Vec3],
    target_dir: Vec3,
    max_total_angle_rad: f32,
) -> Vec<Quat> {
    if chain_forwards.is_empty() {
        return Vec::new();
    }
    let goal = target_dir.normalize_or_zero();
    if goal.length_squared() < 0.5 {
        return vec![Quat::IDENTITY; chain_forwards.len()];
    }
    let n = chain_forwards.len() as f32;
    let max_per = (max_total_angle_rad.max(0.0) / n).clamp(0.0, std::f32::consts::PI);
    chain_forwards
        .iter()
        .map(|fwd| {
            let f = fwd.normalize_or_zero();
            if f.length_squared() < 0.5 {
                return Quat::IDENTITY;
            }
            let raw = Quat::from_rotation_arc(f, goal);
            let (axis, angle) = raw.to_axis_angle();
            if angle <= max_per || !axis.is_finite() {
                raw
            } else {
                Quat::from_axis_angle(axis, max_per)
            }
        })
        .collect()
}

/// Locks the off-hand IK effector onto a weapon's world-space foregrip socket.
pub fn solve_two_hand_grip_ik(
    shoulder_pos: Vec3,
    elbow_pos: Vec3,
    hand_pos: Vec3,
    foregrip_target: Vec3,
    elbow_pole: Vec3,
) -> TwoBoneIkResult {
    solve_two_bone_ik(
        shoulder_pos,
        elbow_pos,
        hand_pos,
        foregrip_target,
        elbow_pole,
    )
}

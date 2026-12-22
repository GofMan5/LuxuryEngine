//! Analytic 2-Bone Foot IK & ground adaptation with self-capsule exclusion, layer filtering,
//! smooth pelvis drop, knee pole-vector stability, clamped ankle normal alignment,
//! jump/sprint weight fade-out, and zero-allocation steady-state raycasting.

use super::ik::solve_two_bone_ik;
use super::locomotion::CharacterPoseBuffer;
use crate::world3d::World3D;
use glam::{Mat4, Quat, Vec3};
use luxury_scene::{StaticModel, Uuid};

/// Joint chain and constraint config for one humanoid leg.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootIkLegConfig {
    pub hip_bone: usize,
    pub knee_bone: usize,
    pub ankle_bone: usize,
    pub toe_bone: Option<usize>,
    /// Vertical distance from ankle joint down to the sole of the foot (meters).
    pub foot_height_offset_m: f32,
    /// Local forward bend axis hint (relative to character facing) for the knee pole vector.
    pub pole_local_dir: Vec3,
}

/// Complete ground-adaptation Foot IK configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootIkConfig {
    pub enabled: bool,
    pub hips_bone: usize,
    pub left: FootIkLegConfig,
    pub right: FootIkLegConfig,
    /// Collision layer mask queried by foot rays (excludes character/ragdoll layers).
    pub layer_mask: u32,
    pub ray_up_m: f32,
    pub ray_down_m: f32,
    /// Maximum leg extension ratio (`<= 0.99`) preventing knee snapping / hyper-extension.
    pub max_reach_ratio: f32,
    /// Maximum ankle pitch/roll alignment angle (degrees, clamped `<= 38`).
    pub max_ankle_tilt_deg: f32,
    /// Maximum downward/upward pelvis shift (meters).
    pub pelvis_offset_limit_m: f32,
    pub pelvis_smooth_rate: f32,
    pub foot_smooth_rate: f32,
    /// Minimum ground normal Y accepted as a foot placement surface (`cos(max_tilt)` floor).
    pub min_surface_normal_y: f32,
}

impl FootIkConfig {
    /// Creates a standard humanoid Foot IK config from joint node indices.
    pub fn humanoid(hips_bone: usize, left: FootIkLegConfig, right: FootIkLegConfig) -> Self {
        Self {
            enabled: true,
            hips_bone,
            left,
            right,
            // Exclude ragdoll layer (1 << 8); hit static world, terrain, props.
            layer_mask: !(1 << 8),
            ray_up_m: 0.65,
            ray_down_m: 0.85,
            max_reach_ratio: 0.985,
            max_ankle_tilt_deg: 36.0,
            pelvis_offset_limit_m: 0.45,
            pelvis_smooth_rate: 14.0,
            foot_smooth_rate: 18.0,
            min_surface_normal_y: 0.45,
        }
    }
}

/// Telemetry for one foot raycast & 2-bone IK solve (used by Test Gym debug gizmos).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FootIkLegDebug {
    pub ray_start: Vec3,
    pub ray_end: Vec3,
    pub hit: bool,
    pub hit_point: Vec3,
    pub hit_normal: Vec3,
    pub target_ankle: Vec3,
    pub knee_pos: Vec3,
    pub applied_weight: f32,
}

/// Frame snapshot of both feet and pelvis drop produced by [`FootIkState::solve_and_apply`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FootIkDebugFrame {
    pub active: bool,
    pub pelvis_offset_y: f32,
    pub left: FootIkLegDebug,
    pub right: FootIkLegDebug,
}

/// Persistent smoothed state & scratch buffers for zero-allocation Foot IK.
#[derive(Debug, Clone)]
pub struct FootIkState {
    pub pelvis_offset_y: f32,
    pub left_offset_y: f32,
    pub right_offset_y: f32,
    pub left_normal: Vec3,
    pub right_normal: Vec3,
    pub applied_weight: f32,
    pub last_debug: FootIkDebugFrame,
    ray_scratch: Vec<u32>,
}

impl Default for FootIkState {
    fn default() -> Self {
        Self {
            pelvis_offset_y: 0.0,
            left_offset_y: 0.0,
            right_offset_y: 0.0,
            left_normal: Vec3::Y,
            right_normal: Vec3::Y,
            applied_weight: 0.0,
            last_debug: FootIkDebugFrame::default(),
            ray_scratch: Vec::with_capacity(32),
        }
    }
}

impl FootIkState {
    pub fn reset(&mut self) {
        self.pelvis_offset_y = 0.0;
        self.left_offset_y = 0.0;
        self.right_offset_y = 0.0;
        self.left_normal = Vec3::Y;
        self.right_normal = Vec3::Y;
        self.applied_weight = 0.0;
        self.last_debug = FootIkDebugFrame::default();
    }

    /// Raycasts beneath both feet (excluding `ignore_body`), smoothly lowers the pelvis,
    /// solves analytic 2-bone IK for both legs, aligns ankles to clamped surface normals,
    /// and updates `pose.world_mats` in place with zero heap allocations.
    #[allow(clippy::too_many_arguments)]
    pub fn solve_and_apply(
        &mut self,
        world: &World3D,
        model: &StaticModel,
        config: &FootIkConfig,
        pose: &mut CharacterPoseBuffer,
        body_to_world: Mat4,
        ignore_body: Option<Uuid>,
        global_weight_hint: f32,
        left_contact: f32,
        right_contact: f32,
        dt_secs: f32,
    ) -> FootIkDebugFrame {
        let dt = if dt_secs.is_finite() {
            dt_secs.max(0.0)
        } else {
            0.0
        };
        let target_weight = if config.enabled {
            global_weight_hint.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let blend_k = (dt * config.foot_smooth_rate.max(1.0)).clamp(0.0, 1.0);
        self.applied_weight += (target_weight - self.applied_weight) * blend_k;

        let world_to_model = body_to_world.inverse();
        if !world_to_model.is_finite() || self.applied_weight <= 1e-3 {
            self.pelvis_offset_y += (0.0 - self.pelvis_offset_y) * blend_k;
            self.left_offset_y = 0.0;
            self.right_offset_y = 0.0;
            self.last_debug = FootIkDebugFrame {
                active: false,
                pelvis_offset_y: self.pelvis_offset_y,
                ..FootIkDebugFrame::default()
            };
            return self.last_debug;
        }

        let ray_up = config.ray_up_m.clamp(0.15, 1.5);
        let ray_down = config.ray_down_m.clamp(0.2, 2.0);
        let max_pelvis = config.pelvis_offset_limit_m.clamp(0.0, 0.75);
        let max_tilt_rad = config.max_ankle_tilt_deg.clamp(0.0, 38.0).to_radians();

        let (l_raw_hit, l_dbg_base) = self.probe_foot(
            world,
            config.layer_mask,
            ignore_body,
            body_to_world,
            pose,
            &config.left,
            ray_up,
            ray_down,
            config.min_surface_normal_y,
        );
        let (r_raw_hit, r_dbg_base) = self.probe_foot(
            world,
            config.layer_mask,
            ignore_body,
            body_to_world,
            pose,
            &config.right,
            ray_up,
            ray_down,
            config.min_surface_normal_y,
        );

        let l_weight = (self.applied_weight * left_contact.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let r_weight = (self.applied_weight * right_contact.clamp(0.0, 1.0)).clamp(0.0, 1.0);

        let l_target_delta = l_raw_hit.map_or(0.0, |(_, dy, _)| dy) * l_weight;
        let r_target_delta = r_raw_hit.map_or(0.0, |(_, dy, _)| dy) * r_weight;
        self.left_offset_y += (l_target_delta - self.left_offset_y) * blend_k;
        self.right_offset_y += (r_target_delta - self.right_offset_y) * blend_k;

        let l_norm_goal = l_raw_hit.map_or(Vec3::Y, |(_, _, n)| n);
        let r_norm_goal = r_raw_hit.map_or(Vec3::Y, |(_, _, n)| n);
        self.left_normal = self
            .left_normal
            .lerp(l_norm_goal, blend_k)
            .normalize_or_zero();
        if self.left_normal.length_squared() < 0.5 {
            self.left_normal = Vec3::Y;
        }
        self.right_normal = self
            .right_normal
            .lerp(r_norm_goal, blend_k)
            .normalize_or_zero();
        if self.right_normal.length_squared() < 0.5 {
            self.right_normal = Vec3::Y;
        }

        // Smooth pelvis drop toward the lower supporting foot (never pulls upward into mid-air).
        let target_pelvis = match (l_raw_hit, r_raw_hit) {
            (Some(_), Some(_)) => self.left_offset_y.min(self.right_offset_y),
            (Some(_), None) => self.left_offset_y.min(0.0),
            (None, Some(_)) => self.right_offset_y.min(0.0),
            (None, None) => 0.0,
        }
        .clamp(-max_pelvis, 0.0);
        let pelvis_k = (dt * config.pelvis_smooth_rate.max(1.0)).clamp(0.0, 1.0);
        self.pelvis_offset_y += (target_pelvis - self.pelvis_offset_y) * pelvis_k;

        // 1. Shift pelvis vertically in world space and re-propagate full character subtree.
        if let Some(hips_wm) = pose.world_mats.get(config.hips_bone).copied()
            && self.pelvis_offset_y.abs() > 1e-5
            && self.pelvis_offset_y.is_finite()
        {
            let hips_world = body_to_world * hips_wm;
            let (hs, hr, mut ht) = hips_world.to_scale_rotation_translation();
            ht.y += self.pelvis_offset_y;
            pose.world_mats[config.hips_bone] =
                world_to_model * Mat4::from_scale_rotation_translation(hs, hr, ht);
            pose.propagate_subtree_from_world(model, config.hips_bone);
        }

        // 2. Solve analytic 2-bone IK for left and right legs with clamped reach & ankle alignment.
        let max_ratio = config.max_reach_ratio.clamp(0.5, 0.99);
        let left_dbg = Self::solve_one_leg(
            model,
            pose,
            body_to_world,
            world_to_model,
            &config.left,
            l_dbg_base,
            self.left_offset_y - self.pelvis_offset_y,
            self.left_normal,
            l_weight,
            max_ratio,
            max_tilt_rad,
        );
        let right_dbg = Self::solve_one_leg(
            model,
            pose,
            body_to_world,
            world_to_model,
            &config.right,
            r_dbg_base,
            self.right_offset_y - self.pelvis_offset_y,
            self.right_normal,
            r_weight,
            max_ratio,
            max_tilt_rad,
        );

        self.last_debug = FootIkDebugFrame {
            active: true,
            pelvis_offset_y: self.pelvis_offset_y,
            left: left_dbg,
            right: right_dbg,
        };
        self.last_debug
    }

    #[allow(clippy::too_many_arguments)]
    fn probe_foot(
        &mut self,
        world: &World3D,
        layer_mask: u32,
        ignore_body: Option<Uuid>,
        body_to_world: Mat4,
        pose: &CharacterPoseBuffer,
        leg: &FootIkLegConfig,
        ray_up: f32,
        ray_down: f32,
        min_ny: f32,
    ) -> (Option<(Vec3, f32, Vec3)>, FootIkLegDebug) {
        let Some(ankle_wm) = pose.world_mats.get(leg.ankle_bone).copied() else {
            return (None, FootIkLegDebug::default());
        };
        let ankle_world = (body_to_world * ankle_wm).transform_point3(Vec3::ZERO);
        let sole_world = ankle_world - Vec3::Y * leg.foot_height_offset_m.max(0.0);
        let ray_start = sole_world + Vec3::Y * ray_up;
        let ray_len = ray_up + ray_down;
        let ray_end = ray_start - Vec3::Y * ray_len;

        let hit_opt = world.raycast_with_filter(
            ray_start.to_array(),
            [0.0, -1.0, 0.0],
            ray_len,
            layer_mask,
            ignore_body,
            &mut self.ray_scratch,
        );
        if let Some(hit) = hit_opt {
            let normal = Vec3::from(hit.normal).normalize_or_zero();
            let point = Vec3::from(hit.point);
            if point.is_finite() && normal.is_finite() && normal.y >= min_ny {
                let delta_y = point.y - sole_world.y;
                return (
                    Some((point, delta_y, normal)),
                    FootIkLegDebug {
                        ray_start,
                        ray_end,
                        hit: true,
                        hit_point: point,
                        hit_normal: normal,
                        target_ankle: point + Vec3::Y * leg.foot_height_offset_m.max(0.0),
                        knee_pos: Vec3::ZERO,
                        applied_weight: 0.0,
                    },
                );
            }
        }
        (
            None,
            FootIkLegDebug {
                ray_start,
                ray_end,
                hit: false,
                hit_point: sole_world,
                hit_normal: Vec3::Y,
                target_ankle: ankle_world,
                knee_pos: Vec3::ZERO,
                applied_weight: 0.0,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_one_leg(
        model: &StaticModel,
        pose: &mut CharacterPoseBuffer,
        body_to_world: Mat4,
        world_to_model: Mat4,
        leg: &FootIkLegConfig,
        mut dbg: FootIkLegDebug,
        ankle_delta_y: f32,
        surface_normal: Vec3,
        weight: f32,
        max_reach_ratio: f32,
        max_tilt_rad: f32,
    ) -> FootIkLegDebug {
        let (Some(hip_m), Some(knee_m), Some(ankle_m)) = (
            pose.world_mats.get(leg.hip_bone).copied(),
            pose.world_mats.get(leg.knee_bone).copied(),
            pose.world_mats.get(leg.ankle_bone).copied(),
        ) else {
            return dbg;
        };
        let hip_w = body_to_world * hip_m;
        let knee_w = body_to_world * knee_m;
        let ankle_w = body_to_world * ankle_m;
        let (hip_s, hip_r, hip_pos) = hip_w.to_scale_rotation_translation();
        let (knee_s, knee_r, knee_pos) = knee_w.to_scale_rotation_translation();
        let (ankle_s, ankle_r, ankle_pos) = ankle_w.to_scale_rotation_translation();

        let len_a = (knee_pos - hip_pos).length().max(1e-4);
        let len_b = (ankle_pos - knee_pos).length().max(1e-4);
        let max_reach = (len_a + len_b) * max_reach_ratio;
        let min_reach = (len_a - len_b).abs().max(0.05);

        let raw_target = ankle_pos + Vec3::Y * ankle_delta_y;
        let to_target = raw_target - hip_pos;
        let dist = to_target.length();
        let clamped_target = if dist > max_reach && dist > 1e-6 {
            hip_pos + to_target * (max_reach / dist)
        } else if dist < min_reach && dist > 1e-6 {
            hip_pos + to_target * (min_reach / dist)
        } else {
            raw_target
        };

        // Pole vector projected from body space ensures knees always bend forward, never inverting.
        let pole_world_dir = body_to_world
            .transform_vector3(leg.pole_local_dir)
            .normalize_or_zero();
        let pole_pos = knee_pos
            + if pole_world_dir.length_squared() > 0.5 {
                pole_world_dir * 0.75
            } else {
                Vec3::Z * 0.75
            };

        let ik = solve_two_bone_ik(hip_pos, knee_pos, ankle_pos, clamped_target, pole_pos);
        if !ik.upper_rot.is_finite() || !ik.lower_rot.is_finite() || !ik.new_mid_pos.is_finite() {
            dbg.knee_pos = knee_pos;
            return dbg;
        }

        let new_hip_r = (ik.upper_rot * hip_r).normalize();
        let new_knee_r = (ik.lower_rot * ik.upper_rot * knee_r).normalize();
        let clamped_tilt = clamped_surface_tilt(surface_normal, max_tilt_rad);
        let new_ankle_r = (Quat::IDENTITY.slerp(clamped_tilt, weight) * ankle_r).normalize();

        pose.world_mats[leg.hip_bone] =
            world_to_model * Mat4::from_scale_rotation_translation(hip_s, new_hip_r, hip_pos);
        pose.world_mats[leg.knee_bone] = world_to_model
            * Mat4::from_scale_rotation_translation(knee_s, new_knee_r, ik.new_mid_pos);
        pose.world_mats[leg.ankle_bone] = world_to_model
            * Mat4::from_scale_rotation_translation(ankle_s, new_ankle_r, ik.new_end_pos);

        if let Some(toe_idx) = leg.toe_bone {
            pose.propagate_subtree_from_world(model, leg.ankle_bone);
            let _ = toe_idx;
        }
        dbg.target_ankle = clamped_target;
        dbg.knee_pos = ik.new_mid_pos;
        dbg.applied_weight = weight;
        dbg
    }
}

/// Builds a rotation aligning `Vec3::Y` to `normal`, clamped to `max_tilt_rad` (`<= 38 deg`).
#[inline]
pub fn clamped_surface_tilt(normal: Vec3, max_tilt_rad: f32) -> Quat {
    let n = normal.normalize_or_zero();
    if !n.is_finite() || n.length_squared() < 0.5 || n.y <= 0.1 {
        return Quat::IDENTITY;
    }
    let raw = Quat::from_rotation_arc(Vec3::Y, n);
    let (axis, angle) = raw.to_axis_angle();
    if !axis.is_finite() || !angle.is_finite() {
        return Quat::IDENTITY;
    }
    let limit = max_tilt_rad.clamp(0.0, 38.0_f32.to_radians());
    if angle <= limit {
        raw.normalize()
    } else {
        Quat::from_axis_angle(axis, limit).normalize()
    }
}

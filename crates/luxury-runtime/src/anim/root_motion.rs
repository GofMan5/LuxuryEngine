//! Root-motion extraction with loop wrap-around safety, `NaN`/`Inf` rejection,
//! maximum step clamping, and automatic zeroing of extracted local components
//! so motion is never double-applied to both capsule and mesh.

use glam::{EulerRot, Quat, Vec3};
use luxury_scene::{Animation, NodeTrs, TrsPath};

/// Controls which components of `root_bone` motion are extracted to drive the physics capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RootMotionMode {
    /// Do not extract root motion; capsule is driven purely by input/velocity.
    #[default]
    Disabled,
    /// Extract horizontal `(X, Z)` translation and optional yaw; keep vertical `Y` in the pose.
    LockXz,
    /// Extract full `(X, Y, Z)` translation and optional yaw.
    Full,
}

/// Configuration for [`RootMotionExtractor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootMotionConfig {
    pub root_bone: usize,
    pub mode: RootMotionMode,
    pub extract_yaw: bool,
    /// Maximum allowed linear displacement per tick (meters). Spikes above this are clamped.
    pub max_step_distance_m: f32,
    /// Maximum allowed yaw change per tick (radians). Spikes above this are clamped.
    pub max_step_yaw_rad: f32,
}

impl Default for RootMotionConfig {
    fn default() -> Self {
        Self {
            root_bone: 0,
            mode: RootMotionMode::LockXz,
            extract_yaw: true,
            max_step_distance_m: 0.35,
            max_step_yaw_rad: 0.65,
        }
    }
}

/// Per-tick extracted root motion delta in the character's local frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RootMotionDelta {
    pub delta_pos: Vec3,
    pub delta_yaw: f32,
    pub wrapped: bool,
    pub clamped: bool,
}

/// Stateful extractor tracking the previous sample across loop boundaries without heap allocations.
#[derive(Debug, Clone, Default)]
pub struct RootMotionExtractor {
    config: RootMotionConfig,
    prev_clip: Option<usize>,
    prev_time: f32,
    prev_pos: Vec3,
    prev_yaw: f32,
    initialized: bool,
}

impl RootMotionExtractor {
    pub fn new(config: RootMotionConfig) -> Self {
        Self {
            config,
            prev_clip: None,
            prev_time: 0.0,
            prev_pos: Vec3::ZERO,
            prev_yaw: 0.0,
            initialized: false,
        }
    }

    pub fn config(&self) -> RootMotionConfig {
        self.config
    }

    pub fn set_mode(&mut self, mode: RootMotionMode) {
        self.config.mode = mode;
    }

    pub fn reset(&mut self) {
        self.prev_clip = None;
        self.prev_time = 0.0;
        self.prev_pos = Vec3::ZERO;
        self.prev_yaw = 0.0;
        self.initialized = false;
    }

    /// Extracts root-motion delta for `(clip_index, clip, sample_time)` and zeroes the
    /// extracted component(s) in `local_pose[root_bone]` relative to `rest_trs`.
    ///
    /// Returns [`RootMotionDelta::default`] when disabled, on the very first frame of a clip,
    /// or when inputs are non-finite.
    pub fn extract_and_consume(
        &mut self,
        clip_index: usize,
        clip: &Animation,
        sample_time: f32,
        looping: bool,
        rest_root: NodeTrs,
        local_pose: &mut [NodeTrs],
    ) -> RootMotionDelta {
        let Some(root_slot) = local_pose.get_mut(self.config.root_bone) else {
            return RootMotionDelta::default();
        };
        if self.config.mode == RootMotionMode::Disabled {
            self.reset();
            return RootMotionDelta::default();
        }
        let duration = clip.duration();
        if !sample_time.is_finite()
            || !duration.is_finite()
            || !root_slot.translation.is_finite()
            || !root_slot.rotation.is_finite()
        {
            // Sanitize corrupted pose slot back to rest so nothing downstream sees NaN/Inf.
            *root_slot = rest_root;
            return RootMotionDelta::default();
        }

        let cur_pos = root_slot.translation;
        let cur_yaw = extract_yaw_rad(root_slot.rotation);

        let mut delta_pos = Vec3::ZERO;
        let mut delta_yaw = 0.0_f32;
        let mut wrapped = false;

        if self.initialized && self.prev_clip == Some(clip_index) {
            if looping && duration > 1e-5 && sample_time + 1e-5 < self.prev_time {
                // Loop wrap-around: (end - prev) + (curr - start) avoids giant negative teleport.
                wrapped = true;
                let (start_pos, start_yaw) =
                    sample_root_tr(clip, self.config.root_bone, 0.0, rest_root);
                let (end_pos, end_yaw) =
                    sample_root_tr(clip, self.config.root_bone, duration, rest_root);
                delta_pos = (end_pos - self.prev_pos) + (cur_pos - start_pos);
                if self.config.extract_yaw {
                    delta_yaw = shortest_angle_diff(self.prev_yaw, end_yaw)
                        + shortest_angle_diff(start_yaw, cur_yaw);
                }
            } else {
                delta_pos = cur_pos - self.prev_pos;
                if self.config.extract_yaw {
                    delta_yaw = shortest_angle_diff(self.prev_yaw, cur_yaw);
                }
            }
        }

        self.prev_clip = Some(clip_index);
        self.prev_time = sample_time;
        self.prev_pos = cur_pos;
        self.prev_yaw = cur_yaw;
        self.initialized = true;

        // Always consume extracted component(s) from the local pose so mesh & capsule stay locked.
        match self.config.mode {
            RootMotionMode::Disabled => {}
            RootMotionMode::LockXz => {
                root_slot.translation.x = rest_root.translation.x;
                root_slot.translation.z = rest_root.translation.z;
                delta_pos.y = 0.0;
            }
            RootMotionMode::Full => {
                root_slot.translation = rest_root.translation;
            }
        }
        if self.config.extract_yaw {
            let yaw_q = Quat::from_rotation_y(cur_yaw);
            let stripped = yaw_q.conjugate() * root_slot.rotation;
            root_slot.rotation = if stripped.is_finite() && stripped.length_squared() > 1e-12 {
                stripped.normalize()
            } else {
                rest_root.rotation
            };
        } else {
            delta_yaw = 0.0;
        }

        if !delta_pos.is_finite() || !delta_yaw.is_finite() {
            return RootMotionDelta {
                delta_pos: Vec3::ZERO,
                delta_yaw: 0.0,
                wrapped,
                clamped: true,
            };
        }

        let mut clamped = false;
        let max_d = self.config.max_step_distance_m.max(0.0);
        let len_sq = delta_pos.length_squared();
        if len_sq > max_d * max_d && len_sq > 1e-12 {
            delta_pos *= max_d / len_sq.sqrt();
            clamped = true;
        }
        let max_yaw = self.config.max_step_yaw_rad.max(0.0);
        if delta_yaw.abs() > max_yaw {
            delta_yaw = delta_yaw.clamp(-max_yaw, max_yaw);
            clamped = true;
        }

        RootMotionDelta {
            delta_pos,
            delta_yaw,
            wrapped,
            clamped,
        }
    }

    /// Rotates a local-space root motion delta by `facing_yaw_rad` into world space.
    #[inline]
    pub fn delta_to_world(local_delta: Vec3, facing_yaw_rad: f32) -> Vec3 {
        if !local_delta.is_finite() || !facing_yaw_rad.is_finite() {
            return Vec3::ZERO;
        }
        Quat::from_rotation_y(facing_yaw_rad) * local_delta
    }
}

fn sample_root_tr(
    clip: &Animation,
    root_bone: usize,
    time: f32,
    rest_root: NodeTrs,
) -> (Vec3, f32) {
    let mut pos = rest_root.translation;
    let mut rot = rest_root.rotation;
    for ch in &clip.channels {
        if ch.node != root_bone {
            continue;
        }
        if let Some(s) = ch.sample(time) {
            match ch.path {
                TrsPath::Translation if s.translation.is_finite() => pos = s.translation,
                TrsPath::Rotation if s.rotation.is_finite() => rot = s.rotation,
                _ => {}
            }
        }
    }
    (pos, extract_yaw_rad(rot))
}

#[inline]
pub(crate) fn extract_yaw_rad(q: Quat) -> f32 {
    if !q.is_finite() || q.length_squared() <= 1e-12 {
        return 0.0;
    }
    let (yaw, _, _) = q.normalize().to_euler(EulerRot::YXZ);
    if yaw.is_finite() { yaw } else { 0.0 }
}

#[inline]
pub(crate) fn shortest_angle_diff(from: f32, to: f32) -> f32 {
    if !from.is_finite() || !to.is_finite() {
        return 0.0;
    }
    let mut d = (to - from) % std::f32::consts::TAU;
    if d > std::f32::consts::PI {
        d -= std::f32::consts::TAU;
    } else if d <= -std::f32::consts::PI {
        d += std::f32::consts::TAU;
    }
    d
}

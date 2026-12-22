//! Zero-allocation flat TRS pose buffers, NaN/antipodal-safe SLERP, phase-synced
//! locomotion BlendSpace (`Idle <-> Walk <-> Run <-> Sprint` + `Jump`/`Fall`/`Land`),
//! and clamped head/chest Look-At layering.

use glam::{Mat4, Quat, Vec3};
use luxury_scene::{Animation, NodeTrs, StaticModel, TrsPath};

/// Quaternion SLERP guarded against antipodal flip (`dot < 0`), degenerate inputs, and `NaN`.
#[inline]
pub fn safe_slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let alpha = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let qa = if a.is_finite() && a.length_squared() > 1e-12 {
        a.normalize()
    } else {
        Quat::IDENTITY
    };
    let qb_raw = if b.is_finite() && b.length_squared() > 1e-12 {
        b.normalize()
    } else {
        Quat::IDENTITY
    };
    if alpha <= 0.0 {
        return qa;
    }
    if alpha >= 1.0 {
        return qb_raw;
    }
    let qb = if qa.dot(qb_raw) < 0.0 {
        -qb_raw
    } else {
        qb_raw
    };
    let res = qa.slerp(qb, alpha);
    if res.is_finite() && res.length_squared() > 1e-12 {
        res.normalize()
    } else {
        qa
    }
}

/// Blends two [`NodeTrs`] values using `safe_slerp` for rotation and finite-guarded lerp for T/S.
#[inline]
pub fn safe_blend_trs(a: NodeTrs, b: NodeTrs, t: f32) -> NodeTrs {
    let alpha = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ta = if a.translation.is_finite() {
        a.translation
    } else {
        Vec3::ZERO
    };
    let tb = if b.translation.is_finite() {
        b.translation
    } else {
        Vec3::ZERO
    };
    let sa = if a.scale.is_finite() {
        a.scale
    } else {
        Vec3::ONE
    };
    let sb = if b.scale.is_finite() {
        b.scale
    } else {
        Vec3::ONE
    };
    NodeTrs {
        translation: ta.lerp(tb, alpha),
        rotation: safe_slerp(a.rotation, b.rotation, alpha),
        scale: sa.lerp(sb, alpha),
    }
}

/// Flat, preallocated pose & forward-kinematics scratch buffers for zero-allocation steady-state updates.
#[derive(Debug, Clone)]
pub struct CharacterPoseBuffer {
    pub rest: Vec<NodeTrs>,
    pub local: Vec<NodeTrs>,
    pub scratch_a: Vec<NodeTrs>,
    pub scratch_b: Vec<NodeTrs>,
    pub scratch_c: Vec<NodeTrs>,
    pub local_mats: Vec<Mat4>,
    pub world_mats: Vec<Mat4>,
    pub parents: Vec<Option<usize>>,
    pub roots: Vec<usize>,
    pub fk_stack: Vec<(usize, Mat4)>,
    pub cursors_a: Vec<usize>,
    pub cursors_b: Vec<usize>,
    pub cursors_c: Vec<usize>,
}

impl CharacterPoseBuffer {
    /// Preallocates all pose, cursor, and FK stack buffers once for `model`.
    pub fn from_model(model: &StaticModel) -> Self {
        let n = model.nodes.len();
        let rest: Vec<NodeTrs> = (0..n).map(|i| model.rest_trs(i)).collect();
        let parents = model.parents.clone();
        let roots: Vec<usize> = {
            let r: Vec<usize> = (0..n)
                .filter(|&i| parents.get(i).copied().flatten().is_none())
                .collect();
            if r.is_empty() { model.roots.clone() } else { r }
        };
        let max_channels = model
            .animations
            .iter()
            .map(|a| a.channels.len())
            .max()
            .unwrap_or(0);
        Self {
            local: rest.clone(),
            scratch_a: rest.clone(),
            scratch_b: rest.clone(),
            scratch_c: rest.clone(),
            rest,
            local_mats: vec![Mat4::IDENTITY; n],
            world_mats: model.world.clone(),
            parents,
            roots,
            fk_stack: Vec::with_capacity(n.max(16)),
            cursors_a: vec![0; max_channels],
            cursors_b: vec![0; max_channels],
            cursors_c: vec![0; max_channels],
        }
    }

    pub fn node_count(&self) -> usize {
        self.rest.len()
    }

    /// Resets `dst` to rest TRS without allocating.
    pub fn reset_to_rest(rest: &[NodeTrs], dst: &mut [NodeTrs]) {
        let len = rest.len().min(dst.len());
        dst[..len].copy_from_slice(&rest[..len]);
    }

    /// Samples `clip` at `time` into `dst` (starting from rest TRS) with persistent `cursors`.
    /// Zero heap allocations.
    pub fn sample_clip_into(
        clip: &Animation,
        time: f32,
        rest: &[NodeTrs],
        dst: &mut [NodeTrs],
        cursors: &mut [usize],
    ) {
        Self::reset_to_rest(rest, dst);
        let safe_time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        for (ci, ch) in clip.channels.iter().enumerate() {
            if ch.node >= dst.len() {
                continue;
            }
            let cur = match cursors.get_mut(ci) {
                Some(c) => c,
                None => continue,
            };
            let Some(sampled) = ch.sample_with_cursor(safe_time, cur) else {
                continue;
            };
            let slot = &mut dst[ch.node];
            match ch.path {
                TrsPath::Translation if sampled.translation.is_finite() => {
                    slot.translation = sampled.translation;
                }
                TrsPath::Rotation if sampled.rotation.is_finite() => {
                    slot.rotation = sampled.rotation;
                }
                TrsPath::Scale if sampled.scale.is_finite() => {
                    slot.scale = sampled.scale;
                }
                _ => {}
            }
        }
    }

    /// Blends `a` toward `b` by `weight` into `out` with zero heap allocations.
    pub fn blend_into(a: &[NodeTrs], b: &[NodeTrs], weight: f32, out: &mut [NodeTrs]) {
        let count = a.len().min(b.len()).min(out.len());
        for i in 0..count {
            out[i] = safe_blend_trs(a[i], b[i], weight);
        }
    }

    /// Propagates `self.local` through the model hierarchy into `self.world_mats` without allocating.
    pub fn compute_world_mats(&mut self, model: &StaticModel) {
        let n = self.local.len().min(self.local_mats.len());
        for i in 0..n {
            self.local_mats[i] = self.local[i].matrix();
        }
        self.fk_stack.clear();
        for &root in self.roots.iter().rev() {
            if root < n {
                self.fk_stack.push((root, Mat4::IDENTITY));
            }
        }
        while let Some((node, parent_m)) = self.fk_stack.pop() {
            let wm = parent_m * self.local_mats[node];
            self.world_mats[node] = wm;
            if let Some(entry) = model.nodes.get(node) {
                for &child in entry.children.iter().rev() {
                    if child < n {
                        self.fk_stack.push((child, wm));
                    }
                }
            }
        }
    }

    /// Re-propagates a single subtree starting at `root_node` using its already-updated
    /// `self.world_mats[root_node]` and local matrices `self.local_mats`.
    pub fn propagate_subtree_from_world(&mut self, model: &StaticModel, root_node: usize) {
        let n = self.world_mats.len();
        if root_node >= n {
            return;
        }
        self.fk_stack.clear();
        let root_m = self.world_mats[root_node];
        if let Some(entry) = model.nodes.get(root_node) {
            for &child in entry.children.iter().rev() {
                if child < n {
                    self.fk_stack.push((child, root_m));
                }
            }
        }
        while let Some((node, parent_m)) = self.fk_stack.pop() {
            let wm = parent_m * self.local_mats[node];
            self.world_mats[node] = wm;
            if let Some(entry) = model.nodes.get(node) {
                for &child in entry.children.iter().rev() {
                    if child < n {
                        self.fk_stack.push((child, wm));
                    }
                }
            }
        }
    }

    /// Writes `model`'s `BoneMat3x4`-ready `Mat4` skin palette for `skin_idx` without allocating.
    pub fn write_skin_palette(
        &self,
        model: &StaticModel,
        skin_idx: usize,
        out: &mut [[[f32; 4]; 4]; 64],
    ) {
        let Some(skin) = model.skins.get(skin_idx) else {
            return;
        };
        for (slot, &joint_node) in skin.joints.iter().enumerate().take(64) {
            if let Some(wm) = self.world_mats.get(joint_node) {
                out[slot] = model.skin_matrix(skin_idx, slot, wm).to_cols_array_2d();
            }
        }
    }
}

/// High-level locomotion state for the out-of-the-box character state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocomotionState {
    #[default]
    Idle,
    Walk,
    Run,
    Sprint,
    Jump,
    Fall,
    Land,
}

impl LocomotionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Walk => "WALK",
            Self::Run => "RUN",
            Self::Sprint => "SPRINT",
            Self::Jump => "JUMP",
            Self::Fall => "FALL",
            Self::Land => "LAND",
        }
    }

    pub const fn is_airborne(self) -> bool {
        matches!(self, Self::Jump | Self::Fall)
    }
}

/// Clip indices inside `StaticModel::animations` plus speed anchors for phase-synced blending.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocomotionClipSet {
    pub idle: usize,
    pub walk: usize,
    pub run: usize,
    pub sprint: Option<usize>,
    pub jump: Option<usize>,
    pub fall: Option<usize>,
    pub land: Option<usize>,
    pub walk_speed_mps: f32,
    pub run_speed_mps: f32,
    pub sprint_speed_mps: f32,
    pub crossfade_secs: f32,
    /// Optional upper-body look-at bones in local model space.
    pub chest_bone: Option<usize>,
    pub head_bone: Option<usize>,
    pub max_look_at_rad: f32,
}

impl Default for LocomotionClipSet {
    fn default() -> Self {
        Self {
            idle: 0,
            walk: 1,
            run: 2,
            sprint: None,
            jump: None,
            fall: None,
            land: None,
            walk_speed_mps: 2.2,
            run_speed_mps: 5.0,
            sprint_speed_mps: 7.2,
            crossfade_secs: 0.14,
            chest_bone: None,
            head_bone: None,
            max_look_at_rad: 0.65,
        }
    }
}

/// Zero-allocation locomotion evaluator output consumed by Root Motion and Foot IK stages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocomotionEval {
    pub state: LocomotionState,
    pub primary_clip: usize,
    pub primary_time: f32,
    pub primary_looping: bool,
    pub cycle_phase: f32,
    pub speed_norm: f32,
    /// Suggested Foot IK weight `[0..=1]` (1 grounded/slow, reduced in sprint, 0 airborne).
    pub foot_ik_weight_hint: f32,
    /// Left/right foot stance-contact curve `[0..=1]` synchronized to `cycle_phase`.
    pub left_contact: f32,
    pub right_contact: f32,
}

/// Phase-synced `Idle <-> Walk <-> Run <-> Sprint` + `Jump`/`Fall`/`Land` controller.
#[derive(Debug, Clone)]
pub struct LocomotionRig {
    clips: LocomotionClipSet,
    state: LocomotionState,
    cycle_phase: f32,
    idle_time: f32,
    air_time: f32,
    land_timer: f32,
    prev_grounded: bool,
    smoothed_speed: f32,
    blend_state: LocomotionState,
    blend_elapsed: f32,
}

impl LocomotionRig {
    pub fn new(clips: LocomotionClipSet) -> Self {
        Self {
            clips,
            state: LocomotionState::Idle,
            cycle_phase: 0.0,
            idle_time: 0.0,
            air_time: 0.0,
            land_timer: 0.0,
            prev_grounded: true,
            smoothed_speed: 0.0,
            blend_state: LocomotionState::Idle,
            blend_elapsed: clips.crossfade_secs.max(0.01),
        }
    }

    pub fn state(&self) -> LocomotionState {
        self.state
    }

    pub fn cycle_phase(&self) -> f32 {
        self.cycle_phase
    }

    pub fn reset(&mut self) {
        self.state = LocomotionState::Idle;
        self.cycle_phase = 0.0;
        self.idle_time = 0.0;
        self.air_time = 0.0;
        self.land_timer = 0.0;
        self.prev_grounded = true;
        self.smoothed_speed = 0.0;
        self.blend_state = LocomotionState::Idle;
        self.blend_elapsed = self.clips.crossfade_secs.max(0.01);
    }

    /// Evaluates the locomotion blend space and state machine into `pose.local` with zero allocations.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_into(
        &mut self,
        model: &StaticModel,
        pose: &mut CharacterPoseBuffer,
        horiz_speed_mps: f32,
        vertical_vel_mps: f32,
        grounded: bool,
        sprint: bool,
        dt_secs: f32,
    ) -> LocomotionEval {
        let dt = if dt_secs.is_finite() {
            dt_secs.max(0.0)
        } else {
            0.0
        };
        let speed = if horiz_speed_mps.is_finite() {
            horiz_speed_mps.max(0.0)
        } else {
            0.0
        };
        let vy = if vertical_vel_mps.is_finite() {
            vertical_vel_mps
        } else {
            0.0
        };
        let smooth_k = (dt * 10.0).clamp(0.0, 1.0);
        self.smoothed_speed += (speed - self.smoothed_speed) * smooth_k;

        let next_state = if !grounded {
            self.land_timer = 0.0;
            self.air_time += dt;
            if vy > 0.35 && self.clips.jump.is_some() {
                LocomotionState::Jump
            } else {
                LocomotionState::Fall
            }
        } else {
            if !self.prev_grounded && self.air_time > 0.14 && self.clips.land.is_some() {
                self.land_timer = 0.18;
            }
            self.air_time = 0.0;
            if self.land_timer > 0.0 {
                self.land_timer = (self.land_timer - dt).max(0.0);
                LocomotionState::Land
            } else if self.smoothed_speed < 0.12 {
                LocomotionState::Idle
            } else if sprint && self.smoothed_speed > self.clips.run_speed_mps * 0.85 {
                LocomotionState::Sprint
            } else if self.smoothed_speed > self.clips.walk_speed_mps * 1.15 {
                LocomotionState::Run
            } else {
                LocomotionState::Walk
            }
        };
        if next_state != self.state {
            self.blend_state = self.state;
            self.blend_elapsed = 0.0;
            self.state = next_state;
        } else {
            self.blend_elapsed += dt;
        }
        self.prev_grounded = grounded;

        // Advance phase-synced gait cycle (shared across Walk/Run/Sprint so feet never slide).
        let walk_dur = clip_dur(model, self.clips.walk);
        let run_dur = clip_dur(model, self.clips.run);
        let sprint_idx = self.clips.sprint.unwrap_or(self.clips.run);
        let sprint_dur = clip_dur(model, sprint_idx);
        let idle_dur = clip_dur(model, self.clips.idle);
        self.idle_time = (self.idle_time + dt).rem_euclid(idle_dur);

        let (primary_clip, primary_time, primary_looping) = self.eval_locomotion_blend(
            model, pose, dt, walk_dur, run_dur, sprint_idx, sprint_dur, idle_dur,
        );

        let speed_norm =
            (self.smoothed_speed / self.clips.sprint_speed_mps.max(1e-3)).clamp(0.0, 1.0);
        let foot_ik_weight_hint = match self.state {
            LocomotionState::Jump | LocomotionState::Fall => 0.0,
            LocomotionState::Land => 0.85,
            LocomotionState::Sprint => 0.45,
            LocomotionState::Run => 0.65,
            LocomotionState::Walk => 0.90,
            LocomotionState::Idle => 1.0,
        };
        // Smooth alternating foot-stance curves across one gait cycle (L planted [0.0..0.5], R [0.5..1.0]).
        let (left_contact, right_contact) = if self.smoothed_speed < 0.15 && grounded {
            (1.0, 1.0)
        } else {
            let s = (self.cycle_phase * std::f32::consts::TAU).sin();
            (
                (0.5 + 0.5 * s).clamp(0.0, 1.0),
                (0.5 - 0.5 * s).clamp(0.0, 1.0),
            )
        };

        LocomotionEval {
            state: self.state,
            primary_clip,
            primary_time,
            primary_looping,
            cycle_phase: self.cycle_phase,
            speed_norm,
            foot_ik_weight_hint,
            left_contact,
            right_contact,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_locomotion_blend(
        &mut self,
        model: &StaticModel,
        pose: &mut CharacterPoseBuffer,
        dt: f32,
        walk_dur: f32,
        run_dur: f32,
        sprint_idx: usize,
        sprint_dur: f32,
        idle_dur: f32,
    ) -> (usize, f32, bool) {
        let s = self.smoothed_speed;
        let w_spd = self.clips.walk_speed_mps.max(0.2);
        let r_spd = self.clips.run_speed_mps.max(w_spd + 0.2);
        let sp_spd = self.clips.sprint_speed_mps.max(r_spd + 0.2);

        // Compute normalized cycle playback rate from blended clip durations.
        let cycle_rate = if s <= w_spd {
            let t = (s / w_spd).clamp(0.0, 1.0);
            (0.65 + 0.35 * t) / walk_dur
        } else if s <= r_spd {
            let t = ((s - w_spd) / (r_spd - w_spd)).clamp(0.0, 1.0);
            let dur = walk_dur + (run_dur - walk_dur) * t;
            1.0 / dur.max(0.1)
        } else {
            let t = ((s - r_spd) / (sp_spd - r_spd)).clamp(0.0, 1.0);
            let dur = run_dur + (sprint_dur - run_dur) * t;
            1.0 / dur.max(0.1)
        };
        if s > 0.08 {
            self.cycle_phase = (self.cycle_phase + dt * cycle_rate).rem_euclid(1.0);
        }

        let idle_idx = self
            .clips
            .idle
            .min(model.animations.len().saturating_sub(1));
        let walk_idx = self
            .clips
            .walk
            .min(model.animations.len().saturating_sub(1));
        let run_idx = self.clips.run.min(model.animations.len().saturating_sub(1));
        let sprint_idx = sprint_idx.min(model.animations.len().saturating_sub(1));

        // 1. Sample airborne/land state directly if active.
        if let Some(air_clip_idx) = match self.state {
            LocomotionState::Jump => self.clips.jump.or(self.clips.fall),
            LocomotionState::Fall => self.clips.fall.or(self.clips.jump),
            LocomotionState::Land => self.clips.land,
            _ => None,
        } && let Some(clip) = model.animations.get(air_clip_idx)
        {
            let dur = clip.duration().max(1e-3);
            let t = if matches!(self.state, LocomotionState::Fall) {
                self.air_time.rem_euclid(dur)
            } else {
                (self.air_time).min(dur)
            };
            CharacterPoseBuffer::sample_clip_into(
                clip,
                t,
                &pose.rest,
                &mut pose.local,
                &mut pose.cursors_c,
            );
            return (air_clip_idx, t, matches!(self.state, LocomotionState::Fall));
        }

        // 2. Grounded 1D phase-synced BlendSpace: Idle <-> Walk <-> Run <-> Sprint.
        let (idx_a, time_a, idx_b, time_b, alpha) = if s <= w_spd {
            let t = (s / w_spd).clamp(0.0, 1.0);
            (
                idle_idx,
                self.idle_time,
                walk_idx,
                self.cycle_phase * walk_dur,
                t,
            )
        } else if s <= r_spd {
            let t = ((s - w_spd) / (r_spd - w_spd)).clamp(0.0, 1.0);
            (
                walk_idx,
                self.cycle_phase * walk_dur,
                run_idx,
                self.cycle_phase * run_dur,
                t,
            )
        } else {
            let t = ((s - r_spd) / (sp_spd - r_spd)).clamp(0.0, 1.0);
            (
                run_idx,
                self.cycle_phase * run_dur,
                sprint_idx,
                self.cycle_phase * sprint_dur,
                t,
            )
        };

        if let Some(clip_a) = model.animations.get(idx_a) {
            CharacterPoseBuffer::sample_clip_into(
                clip_a,
                time_a,
                &pose.rest,
                &mut pose.scratch_a,
                &mut pose.cursors_a,
            );
        } else {
            CharacterPoseBuffer::reset_to_rest(&pose.rest, &mut pose.scratch_a);
        }
        if alpha > 1e-4
            && idx_b != idx_a
            && let Some(clip_b) = model.animations.get(idx_b)
        {
            CharacterPoseBuffer::sample_clip_into(
                clip_b,
                time_b,
                &pose.rest,
                &mut pose.scratch_b,
                &mut pose.cursors_b,
            );
            CharacterPoseBuffer::blend_into(
                &pose.scratch_a,
                &pose.scratch_b,
                alpha,
                &mut pose.local,
            );
        } else {
            pose.local.copy_from_slice(&pose.scratch_a);
        }

        // Crossfade smoothly when returning from Jump/Fall/Land.
        if self.blend_state.is_airborne()
            && self.blend_elapsed < self.clips.crossfade_secs
            && let Some(prev_idx) = self.clips.fall.or(self.clips.jump)
            && let Some(prev_clip) = model.animations.get(prev_idx)
        {
            let w = (self.blend_elapsed / self.clips.crossfade_secs.max(1e-3)).clamp(0.0, 1.0);
            CharacterPoseBuffer::sample_clip_into(
                prev_clip,
                0.0,
                &pose.rest,
                &mut pose.scratch_c,
                &mut pose.cursors_c,
            );
            pose.scratch_a.copy_from_slice(&pose.local);
            CharacterPoseBuffer::blend_into(&pose.scratch_c, &pose.scratch_a, w, &mut pose.local);
        }

        let _ = idle_dur;
        if alpha >= 0.5 {
            (idx_b, time_b, true)
        } else {
            (idx_a, time_a, true)
        }
    }

    /// Applies an optional clamped yaw/pitch look-at offset onto `chest_bone` / `head_bone`.
    pub fn apply_look_at_local(&self, pose: &mut CharacterPoseBuffer, target_dir_local: Vec3) {
        let dir = target_dir_local.normalize_or_zero();
        if !dir.is_finite() || dir.length_squared() < 0.5 {
            return;
        }
        let max_angle = self.clips.max_look_at_rad.clamp(0.0, 1.2);
        if max_angle <= 1e-4 {
            return;
        }
        let raw_rot = Quat::from_rotation_arc(Vec3::Z, dir);
        let (axis, angle) = raw_rot.to_axis_angle();
        if !axis.is_finite() {
            return;
        }
        let clamped_angle = angle.clamp(0.0, max_angle);
        match (self.clips.chest_bone, self.clips.head_bone) {
            (Some(chest), Some(head)) => {
                if let Some(slot) = pose.local.get_mut(chest) {
                    let q = Quat::from_axis_angle(axis, clamped_angle * 0.35);
                    slot.rotation = safe_slerp(slot.rotation, (q * slot.rotation).normalize(), 1.0);
                }
                if let Some(slot) = pose.local.get_mut(head) {
                    let q = Quat::from_axis_angle(axis, clamped_angle * 0.65);
                    slot.rotation = safe_slerp(slot.rotation, (q * slot.rotation).normalize(), 1.0);
                }
            }
            (None, Some(head)) => {
                if let Some(slot) = pose.local.get_mut(head) {
                    let q = Quat::from_axis_angle(axis, clamped_angle);
                    slot.rotation = safe_slerp(slot.rotation, (q * slot.rotation).normalize(), 1.0);
                }
            }
            _ => {}
        }
    }
}

#[inline]
fn clip_dur(model: &StaticModel, idx: usize) -> f32 {
    model
        .animations
        .get(idx)
        .map(|a| a.duration().max(0.1))
        .unwrap_or(1.0)
}

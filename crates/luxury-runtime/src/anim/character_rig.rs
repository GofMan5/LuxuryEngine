//! Out-of-the-box character locomotion facade combining:
//! `Input/Action -> BlendSpace -> RootMotionExtract -> PhysicsCapsuleStep -> FootIK + PelvisDrop -> RagdollHandoff/Sync -> BoneMat3x4 Palette`.

use super::foot_ik::{FootIkConfig, FootIkDebugFrame, FootIkState};
use super::locomotion::{CharacterPoseBuffer, LocomotionClipSet, LocomotionRig, LocomotionState};
use super::root_motion::{RootMotionConfig, RootMotionDelta, RootMotionExtractor};
use crate::world3d::{
    Move3D, RagdollBoneDef, RagdollInstance, RagdollLimits, World3D, World3DError,
};
use glam::{Mat4, Quat, Vec3};
use luxury_scene::{StaticModel, Uuid};
use std::time::Duration;

/// Active simulation mode of [`CharacterLocomotionRig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CharacterRigMode {
    #[default]
    Kinematic,
    Ragdoll,
}

/// Complete plug-and-play character configuration struct.
#[derive(Debug, Clone)]
pub struct CharacterRigConfig {
    pub body_id: Uuid,
    pub clips: LocomotionClipSet,
    pub root_motion: RootMotionConfig,
    pub foot_ik: FootIkConfig,
    pub ragdoll_bones: Vec<RagdollBoneDef>,
    pub ragdoll_limits: RagdollLimits,
    /// Visual-space scale converting glTF model meters into world meters (usually `1.0`).
    pub model_scale: f32,
    /// Local offset from body center down to the character's soles (usually `half_extents.y`).
    pub foot_origin_offset_y: f32,
}

/// Read-only snapshot for debug gizmos and HUD telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CharacterRigTelemetry {
    pub mode: CharacterRigMode,
    pub state: LocomotionState,
    pub ik_enabled: bool,
    pub ik_weight: f32,
    pub pelvis_offset_y: f32,
    pub root_motion_delta_world: Vec3,
    pub root_motion_wrapped: bool,
    pub speed_mps: f32,
    pub foot_ik: FootIkDebugFrame,
    pub ragdoll_active: bool,
}

/// Unified, zero-allocation-steady-state humanoid controller layered cleanly on top of [`World3D`].
pub struct CharacterLocomotionRig {
    config: CharacterRigConfig,
    pose: CharacterPoseBuffer,
    locomotion: LocomotionRig,
    root_motion: RootMotionExtractor,
    foot_ik: FootIkState,
    ragdoll: Option<RagdollInstance>,
    mode: CharacterRigMode,
    facing_yaw: f32,
    last_telemetry: CharacterRigTelemetry,
    world_bone_scratch: Vec<Mat4>,
    pub skin_palette: [[[f32; 4]; 4]; 64],
}

impl CharacterLocomotionRig {
    pub fn new(config: CharacterRigConfig, model: &StaticModel) -> Self {
        let pose = CharacterPoseBuffer::from_model(model);
        let n = pose.node_count();
        let locomotion = LocomotionRig::new(config.clips);
        let root_motion = RootMotionExtractor::new(config.root_motion);
        Self {
            config,
            pose,
            locomotion,
            root_motion,
            foot_ik: FootIkState::default(),
            ragdoll: None,
            mode: CharacterRigMode::Kinematic,
            facing_yaw: 0.0,
            last_telemetry: CharacterRigTelemetry::default(),
            world_bone_scratch: vec![Mat4::IDENTITY; n],
            skin_palette: [Mat4::IDENTITY.to_cols_array_2d(); 64],
        }
    }

    pub fn mode(&self) -> CharacterRigMode {
        self.mode
    }

    pub fn config(&self) -> &CharacterRigConfig {
        &self.config
    }

    pub fn pose(&self) -> &CharacterPoseBuffer {
        &self.pose
    }

    pub fn telemetry(&self) -> CharacterRigTelemetry {
        self.last_telemetry
    }

    pub fn set_ik_enabled(&mut self, enabled: bool) {
        self.config.foot_ik.enabled = enabled;
    }

    pub fn config_mut(&mut self) -> &mut CharacterRigConfig {
        &mut self.config
    }

    pub fn toggle_ik(&mut self) -> bool {
        self.config.foot_ik.enabled = !self.config.foot_ik.enabled;
        self.config.foot_ik.enabled
    }

    /// Applies a pose directly from `self.pose.world_mats` for an external renderer,
    /// returning a copy if requested.
    pub fn mesh_pose_for(&self, asset: Uuid) -> crate::scene3d_meshes::MeshPose {
        crate::scene3d_meshes::MeshPose {
            asset,
            worlds: self.pose.world_mats.clone(),
        }
    }

    pub fn facing_yaw(&self) -> f32 {
        self.facing_yaw
    }

    pub fn set_facing_yaw(&mut self, yaw_rad: f32) {
        if yaw_rad.is_finite() {
            self.facing_yaw = yaw_rad.rem_euclid(std::f32::consts::TAU);
        }
    }

    pub fn pose_mut(&mut self) -> &mut CharacterPoseBuffer {
        &mut self.pose
    }

    pub fn ragdoll_instance(&self) -> Option<&RagdollInstance> {
        self.ragdoll.as_ref()
    }

    /// Computes model-local -> world transform anchored at the character capsule's soles.
    pub fn body_to_world(&self, world: &World3D) -> Mat4 {
        let Some(body) = world.body(self.config.body_id) else {
            return Mat4::IDENTITY;
        };
        let foot_pos = Vec3::new(
            body.position[0],
            body.position[1] - self.config.foot_origin_offset_y,
            body.position[2],
        );
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.config.model_scale.max(0.01)),
            Quat::from_rotation_y(self.facing_yaw),
            foot_pos,
        )
    }

    /// Switches cleanly from kinematic animated pose to dynamic ragdoll, preserving capsule velocity.
    pub fn enter_ragdoll(
        &mut self,
        world: &mut World3D,
        impulse_vel: [f32; 3],
    ) -> Result<(), World3DError> {
        if self.mode == CharacterRigMode::Ragdoll {
            return Ok(());
        }
        let body_vel = world.body_velocity(self.config.body_id).unwrap_or([0.0; 3]);
        let init_vel = [
            body_vel[0] + impulse_vel[0],
            body_vel[1] + impulse_vel[1],
            body_vel[2] + impulse_vel[2],
        ];
        let to_world = self.body_to_world(world);
        for (i, wm) in self.pose.world_mats.iter().enumerate() {
            if let Some(slot) = self.world_bone_scratch.get_mut(i) {
                *slot = to_world * *wm;
            }
        }
        // Deactivate character capsule before spawning ragdoll so spawn overlap checks stay clean.
        world.set_body_active(self.config.body_id, false)?;
        let rag = match world.spawn_ragdoll(
            &self.config.ragdoll_bones,
            &self.world_bone_scratch,
            init_vel,
        ) {
            Ok(r) => r,
            Err(e) => {
                let _ = world.set_body_active(self.config.body_id, true);
                return Err(e);
            }
        };
        world.clamp_ragdoll_velocities(&rag, self.config.ragdoll_limits);
        self.ragdoll = Some(rag);
        self.mode = CharacterRigMode::Ragdoll;
        self.last_telemetry.mode = CharacterRigMode::Ragdoll;
        self.last_telemetry.ragdoll_active = true;
        Ok(())
    }

    /// Exits ragdoll mode, removes ragdoll bodies/joints cleanly, and reactivates the character capsule
    /// at the ragdoll pelvis position (or `fallback_pos` if absent).
    pub fn exit_ragdoll(
        &mut self,
        world: &mut World3D,
        fallback_pos: Option<[f32; 3]>,
    ) -> Result<(), World3DError> {
        let mut restore_pos = fallback_pos;
        if let Some(rag) = self.ragdoll.take() {
            if restore_pos.is_none()
                && let Some(&(_, pelvis_id)) = rag.bones.first()
                && let Some(pelvis) = world.body(pelvis_id)
                && pelvis.position.iter().all(|v| v.is_finite())
            {
                let half_y = world
                    .body(self.config.body_id)
                    .map_or(0.9, |b| b.effective_half_extents()[1]);
                restore_pos = Some([
                    pelvis.position[0],
                    (pelvis.position[1] - 0.1).max(half_y),
                    pelvis.position[2],
                ]);
            }
            world.despawn_ragdoll(&rag);
        }
        world.set_body_active(self.config.body_id, true)?;
        if let Some(pos) = restore_pos {
            world.set_body_pose_and_velocity(self.config.body_id, pos, Quat::IDENTITY, [0.0; 3])?;
        }
        self.mode = CharacterRigMode::Kinematic;
        self.foot_ik.reset();
        self.root_motion.reset();
        self.last_telemetry.mode = CharacterRigMode::Kinematic;
        self.last_telemetry.ragdoll_active = false;
        Ok(())
    }

    /// Full reset of ragdoll, locomotion, root motion, and IK state.
    pub fn reset(&mut self, world: &mut World3D, model: &StaticModel) -> Result<(), World3DError> {
        if let Some(rag) = self.ragdoll.take() {
            world.despawn_ragdoll(&rag);
        }
        let _ = world.set_body_active(self.config.body_id, true);
        self.mode = CharacterRigMode::Kinematic;
        self.locomotion.reset();
        self.root_motion.reset();
        self.foot_ik.reset();
        self.facing_yaw = 0.0;
        CharacterPoseBuffer::reset_to_rest(&self.pose.rest, &mut self.pose.local);
        self.pose.compute_world_mats(model);
        self.pose
            .write_skin_palette(model, 0, &mut self.skin_palette);
        self.last_telemetry = CharacterRigTelemetry {
            ik_enabled: self.config.foot_ik.enabled,
            ..CharacterRigTelemetry::default()
        };
        Ok(())
    }

    /// Runs the full fixed-tick character pipeline:
    /// `Input/Action -> BlendSpace -> RootMotionExtract -> PhysicsCapsuleStep -> FootIK + PelvisDrop -> RagdollSync -> BoneMat3x4`.
    pub fn step(
        &mut self,
        world: &mut World3D,
        model: &StaticModel,
        dt: Duration,
        input: Move3D,
        look_at_target_world: Option<Vec3>,
    ) -> Result<CharacterRigTelemetry, World3DError> {
        let dt_secs = dt.as_secs_f32();
        if self.mode == CharacterRigMode::Ragdoll {
            world.step(dt, Move3D::default())?;
            if let Some(rag) = self.ragdoll.as_ref() {
                world.clamp_ragdoll_velocities(rag, self.config.ragdoll_limits);
                let to_world_inv = self.body_to_world(world).inverse();
                rag.write_bone_worlds(world, to_world_inv, &mut self.pose.world_mats);
                // Top-down propagation so unsimulated child/leaf bones (hands, toes, neck) follow
                // their ragdoll parents tightly with zero allocations and zero floating parts.
                let n = model.nodes.len().min(self.pose.world_mats.len());
                self.pose.fk_stack.clear();
                for &root in self.pose.roots.iter().rev() {
                    if root < n {
                        self.pose.fk_stack.push((root, Mat4::IDENTITY));
                    }
                }
                while let Some((node, parent_m)) = self.pose.fk_stack.pop() {
                    let is_sim = rag.bones.iter().any(|&(j, _)| j == node);
                    let wm = if is_sim {
                        self.pose.world_mats[node]
                    } else if let Some(&lm) = self.pose.local_mats.get(node) {
                        let m = parent_m * lm;
                        self.pose.world_mats[node] = m;
                        m
                    } else {
                        self.pose.world_mats[node]
                    };
                    if let Some(entry) = model.nodes.get(node) {
                        for &child in entry.children.iter().rev() {
                            if child < n {
                                self.pose.fk_stack.push((child, wm));
                            }
                        }
                    }
                }
                self.pose
                    .write_skin_palette(model, 0, &mut self.skin_palette);
            }
            self.last_telemetry = CharacterRigTelemetry {
                mode: CharacterRigMode::Ragdoll,
                state: self.locomotion.state(),
                ik_enabled: self.config.foot_ik.enabled,
                ragdoll_active: true,
                ..CharacterRigTelemetry::default()
            };
            return Ok(self.last_telemetry);
        }

        // 1. Evaluate locomotion BlendSpace into preallocated local pose buffer.
        let body_vel = world.body_velocity(self.config.body_id).unwrap_or([0.0; 3]);
        let horiz_speed = (body_vel[0] * body_vel[0] + body_vel[2] * body_vel[2]).sqrt();
        let eval = self.locomotion.evaluate_into(
            model,
            &mut self.pose,
            horiz_speed,
            world.vertical_velocity(),
            world.is_grounded(),
            input.sprint,
            dt_secs,
        );

        // Optional clamped chest/head Look-At.
        if let Some(target_w) = look_at_target_world {
            let head_origin = self
                .body_to_world(world)
                .transform_point3(Vec3::new(0.0, 1.55, 0.0));
            let dir_local = Quat::from_rotation_y(-self.facing_yaw) * (target_w - head_origin);
            self.locomotion
                .apply_look_at_local(&mut self.pose, dir_local);
        }

        // 2. Extract Root Motion delta and ZERO the extracted components from local pose.
        let mut rm = RootMotionDelta::default();
        if let Some(clip) = model.animations.get(eval.primary_clip) {
            let rest_root = self
                .pose
                .rest
                .get(self.config.root_motion.root_bone)
                .copied()
                .unwrap_or_default();
            rm = self.root_motion.extract_and_consume(
                eval.primary_clip,
                clip,
                eval.primary_time,
                eval.primary_looping,
                rest_root,
                &mut self.pose.local,
            );
        }
        let rm_world = RootMotionExtractor::delta_to_world(rm.delta_pos, self.facing_yaw);
        self.facing_yaw = (self.facing_yaw + rm.delta_yaw).rem_euclid(std::f32::consts::TAU);

        // 3. Step Physics Capsule.
        world.step(dt, input)?;
        // Smooth yaw toward active character facing direction.
        let facing = world.character_facing();
        let target_yaw = facing.x.atan2(facing.z).rem_euclid(std::f32::consts::TAU);
        let mut yaw_diff = (target_yaw - self.facing_yaw) % std::f32::consts::TAU;
        if yaw_diff > std::f32::consts::PI {
            yaw_diff -= std::f32::consts::TAU;
        } else if yaw_diff <= -std::f32::consts::PI {
            yaw_diff += std::f32::consts::TAU;
        }
        let max_turn = 10.0 * dt_secs;
        self.facing_yaw = (self.facing_yaw + yaw_diff.clamp(-max_turn, max_turn))
            .rem_euclid(std::f32::consts::TAU);

        // 4. Forward Kinematics (zero-alloc).
        self.pose.compute_world_mats(model);

        // 5. Analytic 2-Bone Foot IK + smooth Pelvis Drop (self capsule excluded).
        let to_world = self.body_to_world(world);
        let ik_dbg = self.foot_ik.solve_and_apply(
            world,
            model,
            &self.config.foot_ik,
            &mut self.pose,
            to_world,
            Some(self.config.body_id),
            eval.foot_ik_weight_hint,
            eval.left_contact,
            eval.right_contact,
            dt_secs,
        );

        // 6. Write BoneMat3x4 skinning palette (zero-alloc).
        self.pose
            .write_skin_palette(model, 0, &mut self.skin_palette);

        self.last_telemetry = CharacterRigTelemetry {
            mode: CharacterRigMode::Kinematic,
            state: eval.state,
            ik_enabled: self.config.foot_ik.enabled,
            ik_weight: self.foot_ik.applied_weight,
            pelvis_offset_y: self.foot_ik.pelvis_offset_y,
            root_motion_delta_world: rm_world,
            root_motion_wrapped: rm.wrapped,
            speed_mps: horiz_speed,
            foot_ik: ik_dbg,
            ragdoll_active: false,
        };
        Ok(self.last_telemetry)
    }
}

//! Articulated Ragdoll builder binding skeleton joints to cone-limited `Capsule` rigid bodies
//! with self-collision masking, zero-error joint anchors, velocity clamping, clean despawn,
//! and live write-back to GPU skinning matrices / posed world transforms.

use super::{
    CollisionFilter, World3D, World3DError,
    body::Body3D,
    joints::{Joint3D, JointId, JointKind},
};
use crate::{Mat4, Quat, Vec3};
use luxury_scene::{ColliderShape3D, Uuid};

/// Stability bounds enforced on ragdoll bodies during activation and stepping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RagdollLimits {
    pub max_linear_speed_mps: f32,
    pub max_angular_speed_rad_s: f32,
}

impl Default for RagdollLimits {
    fn default() -> Self {
        Self {
            max_linear_speed_mps: 25.0,
            max_angular_speed_rad_s: 16.0,
        }
    }
}

/// Bone-to-capsule descriptor for creating a physics ragdoll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RagdollBoneDef {
    pub joint_index: usize,
    pub parent_bone: Option<usize>,
    pub half_length: f32,
    pub radius: f32,
    pub mass_kg: f32,
    pub cone_limit_rad: f32,
}

/// Active multi-body ragdoll instance inside a [`World3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct RagdollInstance {
    pub bones: Vec<(usize, Uuid)>,
    pub joint_ids: Vec<JointId>,
}

fn clamp_vec3_len(v: [f32; 3], max_len: f32) -> [f32; 3] {
    let vec = Vec3::from(v);
    if !vec.is_finite() {
        return [0.0; 3];
    }
    let len_sq = vec.length_squared();
    let limit = max_len.max(0.0);
    if len_sq > limit * limit && len_sq > 1e-12 {
        (vec * (limit / len_sq.sqrt())).to_array()
    } else {
        vec.to_array()
    }
}

impl World3D {
    /// Spawns connected capsule bodies and cone-limited [`JointKind::BallSocket`] constraints
    /// initialized cleanly from `bone_world_transforms` and `initial_velocity` with zero initial
    /// anchor separation (preventing joint explosions on lateral bones like thighs/arms).
    pub fn spawn_ragdoll(
        &mut self,
        bones: &[RagdollBoneDef],
        bone_world_transforms: &[Mat4],
        initial_velocity: [f32; 3],
    ) -> Result<RagdollInstance, World3DError> {
        let mut created_bones = Vec::with_capacity(bones.len());
        let mut created_poses: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
        let mut joint_ids = Vec::new();
        // Self-collision bitmask prevents adjacent ragdoll capsules exploding on spawn.
        let ragdoll_filter = CollisionFilter {
            layer: 1 << 8,
            mask: !(1 << 8),
        };
        let init_v = clamp_vec3_len(
            initial_velocity,
            RagdollLimits::default().max_linear_speed_mps,
        );
        let base_nonce = (self.spawn_counter.wrapping_add(1) as u128) << 32;

        for (bi, def) in bones.iter().enumerate() {
            let xform = bone_world_transforms
                .get(def.joint_index)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let (_, raw_rot, raw_pos) = xform.to_scale_rotation_translation();
            let pos = if raw_pos.is_finite() {
                raw_pos
            } else {
                Vec3::ZERO
            };
            let rot = if raw_rot.is_finite() && raw_rot.length_squared() > 1e-12 {
                raw_rot.normalize()
            } else {
                Quat::IDENTITY
            };
            let id = Uuid::from_u128(
                0x00FA_9D01_0000_0000_0000_0000_u128
                    .wrapping_add(base_nonce)
                    .wrapping_add((self.bodies.len() + bi + 1) as u128),
            );
            let mut body = Body3D::dynamic_box(
                pos.to_array(),
                [
                    def.radius.max(0.05),
                    def.half_length.max(0.08),
                    def.radius.max(0.05),
                ],
            )
            .with_mass_kg(def.mass_kg.max(0.5));
            body.shape = ColliderShape3D::Capsule;
            body.rotation = rot;
            body.velocity = init_v;
            body.angular_velocity = [0.0; 3];
            body.collision_filter = ragdoll_filter;
            body.sync_aabb();
            body.recompute_mass_properties();
            self.insert(id, body)?;
            created_bones.push((def.joint_index, id));
            created_poses.push((pos, rot));
        }
        self.spawn_counter = self.spawn_counter.wrapping_add(1);

        for (bi, def) in bones.iter().enumerate() {
            if let Some(p_idx) = def.parent_bone
                && let (Some(&(_, child_id)), Some(&(_, parent_id))) =
                    (created_bones.get(bi), created_bones.get(p_idx))
                && let (Some(&(child_pos, child_rot)), Some(&(parent_pos, parent_rot))) =
                    (created_poses.get(bi), created_poses.get(p_idx))
            {
                // Anchor at the child's proximal cap in world space, projected into BOTH bodies'
                // local frames so the constraint starts at zero positional error for arms/legs/spine.
                let anchor_a_local = Vec3::new(0.0, def.half_length.max(0.08), 0.0);
                let anchor_world = child_pos + child_rot * anchor_a_local;
                let anchor_b_local = parent_rot.conjugate() * (anchor_world - parent_pos);
                let next_jid = JointId(self.joints.iter().map(|j| j.id.0).max().unwrap_or(0) + 1);
                let jid = self.add_joint(Joint3D {
                    id: next_jid,
                    body_a: child_id,
                    body_b: Some(parent_id),
                    anchor_a: anchor_a_local.to_array(),
                    anchor_b: anchor_b_local.to_array(),
                    kind: JointKind::BallSocket {
                        max_cone_rad: Some(def.cone_limit_rad.clamp(0.05, std::f32::consts::PI)),
                        axis_a: Vec3::Y,
                        axis_b: Vec3::Y,
                    },
                    break_force: None,
                    break_torque: None,
                    broken: false,
                    last_force_n: 0.0,
                    last_torque_nm: 0.0,
                });
                joint_ids.push(jid);
            }
        }

        Ok(RagdollInstance {
            bones: created_bones,
            joint_ids,
        })
    }

    /// Removes all rigid bodies and joints belonging to `ragdoll` from this world.
    pub fn despawn_ragdoll(&mut self, ragdoll: &RagdollInstance) {
        for &jid in &ragdoll.joint_ids {
            self.remove_joint(jid);
        }
        for &(_, body_id) in &ragdoll.bones {
            self.remove_body_raw(body_id);
        }
    }

    /// Clamps linear/angular speeds and eliminates non-finite values across all ragdoll capsules.
    pub fn clamp_ragdoll_velocities(&mut self, ragdoll: &RagdollInstance, limits: RagdollLimits) {
        for &(_, body_id) in &ragdoll.bones {
            if let Some(body) = self.bodies.get_mut(&body_id) {
                if !body.position.iter().all(|v| v.is_finite())
                    || !body.rotation.is_finite()
                    || body.rotation.length_squared() <= 1e-12
                {
                    body.velocity = [0.0; 3];
                    body.angular_velocity = [0.0; 3];
                    body.rotation = Quat::IDENTITY;
                    continue;
                }
                body.velocity = clamp_vec3_len(body.velocity, limits.max_linear_speed_mps);
                body.angular_velocity =
                    clamp_vec3_len(body.angular_velocity, limits.max_angular_speed_rad_s);
            }
        }
    }
}

impl RagdollInstance {
    /// Synchronizes solved rigid-body bone transforms into GPU skinning matrix slots.
    pub fn write_skin_matrices(
        &self,
        world: &World3D,
        inverse_bind: &[Mat4],
        out: &mut [[[f32; 4]; 4]; 64],
    ) {
        for &(joint_idx, body_id) in &self.bones {
            if joint_idx >= 64 {
                continue;
            }
            if let Some(body) = world.body(body_id) {
                let world_m =
                    Mat4::from_rotation_translation(body.rotation, Vec3::from(body.position));
                let inv_b = inverse_bind
                    .get(joint_idx)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                out[joint_idx] = (world_m * inv_b).to_cols_array_2d();
            }
        }
    }

    /// Writes solved ragdoll capsule transforms into `out_worlds` (model-local space defined by
    /// `root_world_inv`) so existing `MeshPose` + `BoneMat3x4` SSBO rendering works seamlessly.
    pub fn write_bone_worlds(
        &self,
        world: &World3D,
        root_world_inv: Mat4,
        out_worlds: &mut [Mat4],
    ) -> bool {
        let mut all_finite = true;
        for &(joint_idx, body_id) in &self.bones {
            if let (Some(slot), Some(body)) = (out_worlds.get_mut(joint_idx), world.body(body_id)) {
                let pos = Vec3::from(body.position);
                let rot = body.rotation;
                if !pos.is_finite() || !rot.is_finite() {
                    all_finite = false;
                    continue;
                }
                let bone_w = Mat4::from_rotation_translation(rot.normalize(), pos);
                *slot = root_world_inv * bone_w;
            }
        }
        all_finite
    }
}

#[cfg(test)]
mod tests {
    use super::super::Move3D;
    use super::*;
    use std::time::Duration;

    #[test]
    fn ragdoll_falls_with_joint_constraints_and_updates_skin_matrices() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
            )
            .unwrap();

        let defs = [
            RagdollBoneDef {
                joint_index: 0,
                parent_bone: None,
                half_length: 0.30,
                radius: 0.14,
                mass_kg: 30.0,
                cone_limit_rad: 0.6,
            },
            RagdollBoneDef {
                joint_index: 1,
                parent_bone: Some(0),
                half_length: 0.25,
                radius: 0.10,
                mass_kg: 8.0,
                cone_limit_rad: 0.5,
            },
        ];
        let transforms = [
            Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 1.45, 0.0)),
        ];
        let rag = world
            .spawn_ragdoll(&defs, &transforms, [1.5, 0.0, 0.0])
            .unwrap();
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..90 {
            world.step(dt, Move3D::default()).unwrap();
        }
        let pelvis = world.body(rag.bones[0].1).unwrap();
        let head = world.body(rag.bones[1].1).unwrap();
        assert!(pelvis.position[1] >= 0.0 && pelvis.position[1] < 1.5);
        assert!(Vec3::from(pelvis.position).distance(Vec3::from(head.position)) < 1.0);

        let mut palette = [Mat4::IDENTITY.to_cols_array_2d(); 64];
        rag.write_skin_matrices(&world, &[Mat4::IDENTITY; 2], &mut palette);
        assert!((palette[0][3][1] - pelvis.position[1]).abs() < 1e-4);
    }
}

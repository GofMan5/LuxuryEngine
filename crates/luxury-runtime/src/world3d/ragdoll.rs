//! Articulated Ragdoll builder binding skeleton joints to cone-limited `Capsule` rigid bodies
//! with self-collision masking and live write-back to GPU skinning matrices.

use super::{
    CollisionFilter, World3D, World3DError,
    body::Body3D,
    joints::{Joint3D, JointId, JointKind},
};
use crate::{Mat4, Vec3};
use luxury_scene::{ColliderShape3D, Uuid};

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

impl World3D {
    /// Spawns connected capsule bodies and cone-limited [`JointKind::BallSocket`] constraints
    /// initialized cleanly from `bone_world_transforms` and `initial_velocity`.
    pub fn spawn_ragdoll(
        &mut self,
        bones: &[RagdollBoneDef],
        bone_world_transforms: &[Mat4],
        initial_velocity: [f32; 3],
    ) -> Result<RagdollInstance, World3DError> {
        let mut created_bones = Vec::with_capacity(bones.len());
        let mut joint_ids = Vec::new();
        // Self-collision bitmask prevents adjacent ragdoll capsules exploding on spawn.
        let ragdoll_filter = CollisionFilter {
            layer: 1 << 8,
            mask: !(1 << 8),
        };

        for (bi, def) in bones.iter().enumerate() {
            let xform = bone_world_transforms
                .get(def.joint_index)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let (_, rot, pos) = xform.to_scale_rotation_translation();
            let id = Uuid::from_u128(
                0x00FA_9D01_0000_0000_u128 + ((self.bodies.len() + bi + 1) as u128),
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
            body.rotation = rot.normalize();
            body.velocity = initial_velocity;
            body.collision_filter = ragdoll_filter;
            body.sync_aabb();
            body.recompute_mass_properties();
            self.insert(id, body)?;
            created_bones.push((def.joint_index, id));
        }

        for (bi, def) in bones.iter().enumerate() {
            if let Some(p_idx) = def.parent_bone
                && let (Some(&(_, child_id)), Some(&(_, parent_id))) =
                    (created_bones.get(bi), created_bones.get(p_idx))
            {
                let child_y = def.half_length.max(0.08);
                let parent_y = bones[p_idx].half_length.max(0.08);
                let next_jid = JointId(self.joints.iter().map(|j| j.id.0).max().unwrap_or(0) + 1);
                let jid = self.add_joint(Joint3D {
                    id: next_jid,
                    body_a: child_id,
                    body_b: Some(parent_id),
                    anchor_a: [0.0, child_y, 0.0],
                    anchor_b: [0.0, -parent_y, 0.0],
                    kind: JointKind::BallSocket {
                        max_cone_rad: Some(def.cone_limit_rad),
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

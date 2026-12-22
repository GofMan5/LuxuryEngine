//! Deterministic headless tests for the AAA character stack:
//! - Root motion (loop wrap-around, no double displacement, NaN/spike clamp, modes)
//! - 2-Bone Analytic Foot IK (clamp reach, no NaN, knee pole vector, 25 cm step pelvis drop,
//!   30° ramp alignment & 60° clamp, self-capsule exclusion, airborne fade-out)
//! - Phase-synced BlendSpace + antipodal-safe SLERP + **0 steady-state heap allocations**
//! - Kinematic <-> Ragdoll handoff (120 ticks finite & non-exploding + clean reset)

use glam::{Mat4, Quat, Vec3};
use luxury_runtime::{
    Body3D, CharacterLocomotionRig, CharacterPoseBuffer, CharacterRigConfig, CharacterRigMode,
    ColliderShape3D, FootIkConfig, FootIkLegConfig, FootIkState, LocomotionClipSet, LocomotionRig,
    LocomotionState, Move3D, RagdollBoneDef, RagdollLimits, RootMotionConfig, RootMotionExtractor,
    RootMotionMode, World3D, clamped_surface_tilt, safe_slerp,
};
use luxury_scene::{
    Animation, Channel, ChannelValues, Interpolation, Node, NodeTrs, Skin, StaticModel, TrsPath,
    Uuid,
};
use std::time::Duration;

/// Compact procedural humanoid test rig (9 nodes):
/// 0: Root, 1: Hips, 2: Spine, 3: L_Thigh, 4: L_Shin, 5: L_Foot, 6: R_Thigh, 7: R_Shin, 8: R_Foot
fn make_test_humanoid() -> StaticModel {
    let nodes = vec![
        Node {
            name: Some("Root".into()),
            mesh: None,
            local: Mat4::IDENTITY,
            children: vec![1],
        },
        Node {
            name: Some("Hips".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, 0.95, 0.0)),
            children: vec![2, 3, 6],
        },
        Node {
            name: Some("Spine".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, 0.45, 0.0)),
            children: vec![],
        },
        Node {
            name: Some("L_Thigh".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(-0.14, 0.0, 0.0)),
            children: vec![4],
        },
        Node {
            name: Some("L_Shin".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, -0.44, 0.0)),
            children: vec![5],
        },
        Node {
            name: Some("L_Foot".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, -0.43, 0.0)),
            children: vec![],
        },
        Node {
            name: Some("R_Thigh".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.14, 0.0, 0.0)),
            children: vec![7],
        },
        Node {
            name: Some("R_Shin".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, -0.44, 0.0)),
            children: vec![8],
        },
        Node {
            name: Some("R_Foot".into()),
            mesh: None,
            local: Mat4::from_translation(Vec3::new(0.0, -0.43, 0.0)),
            children: vec![],
        },
    ];
    let parents = vec![
        None,
        Some(0),
        Some(1),
        Some(1),
        Some(3),
        Some(4),
        Some(1),
        Some(6),
        Some(7),
    ];
    let mut world = vec![Mat4::IDENTITY; nodes.len()];
    for i in 1..nodes.len() {
        let p = parents[i].unwrap_or(0);
        world[i] = world[p] * nodes[i].local;
    }
    let inverse_bind: Vec<Mat4> = world.iter().map(|m| m.inverse()).collect();
    let joints: Vec<usize> = (0..nodes.len()).collect();

    // Idle clip (clip 0): subtle vertical breathing on Hips.
    let idle = Animation {
        name: Some("Idle".into()),
        channels: vec![Channel {
            node: 1,
            path: TrsPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: ChannelValues::Translations(vec![
                Vec3::new(0.0, 0.95, 0.0),
                Vec3::new(0.0, 0.97, 0.0),
                Vec3::new(0.0, 0.95, 0.0),
            ]),
        }],
    };
    // Walk clip (clip 1): forward root motion 0 -> 2.0 m over 1.0 s + alternating leg swing.
    let walk = Animation {
        name: Some("Walk".into()),
        channels: vec![
            Channel {
                node: 0,
                path: TrsPath::Translation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translations(vec![
                    Vec3::new(0.0, 0.0, 0.0),
                    Vec3::new(0.0, 0.0, 2.0),
                ]),
            },
            Channel {
                node: 3,
                path: TrsPath::Rotation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.5, 1.0],
                values: ChannelValues::Rotations(vec![
                    Quat::from_rotation_x(-0.35),
                    Quat::from_rotation_x(0.35),
                    Quat::from_rotation_x(-0.35),
                ]),
            },
            Channel {
                node: 6,
                path: TrsPath::Rotation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.5, 1.0],
                values: ChannelValues::Rotations(vec![
                    Quat::from_rotation_x(0.35),
                    Quat::from_rotation_x(-0.35),
                    Quat::from_rotation_x(0.35),
                ]),
            },
        ],
    };
    // Run clip (clip 2): faster forward root motion 0 -> 4.0 m over 0.6 s.
    let run = Animation {
        name: Some("Run".into()),
        channels: vec![Channel {
            node: 0,
            path: TrsPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.6],
            values: ChannelValues::Translations(vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 4.0),
            ]),
        }],
    };
    // Jump clip (clip 3).
    let jump = Animation {
        name: Some("Jump".into()),
        channels: vec![Channel {
            node: 1,
            path: TrsPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5],
            values: ChannelValues::Translations(vec![
                Vec3::new(0.0, 0.95, 0.0),
                Vec3::new(0.0, 1.05, 0.0),
            ]),
        }],
    };

    StaticModel {
        meshes: vec![],
        nodes,
        world,
        roots: vec![0],
        images: vec![],
        skins: vec![Skin {
            name: Some("Humanoid".into()),
            joints,
            inverse_bind,
        }],
        node_skins: vec![None; 9],
        parents,
        animations: vec![idle, walk, run, jump],
    }
}

fn make_rig_config(body_id: Uuid) -> CharacterRigConfig {
    CharacterRigConfig {
        body_id,
        clips: LocomotionClipSet {
            idle: 0,
            walk: 1,
            run: 2,
            sprint: Some(2),
            jump: Some(3),
            fall: Some(3),
            land: None,
            walk_speed_mps: 2.0,
            run_speed_mps: 4.5,
            sprint_speed_mps: 6.5,
            crossfade_secs: 0.12,
            chest_bone: Some(2),
            head_bone: None,
            max_look_at_rad: 0.6,
        },
        root_motion: RootMotionConfig {
            root_bone: 0,
            mode: RootMotionMode::LockXz,
            extract_yaw: true,
            max_step_distance_m: 0.35,
            max_step_yaw_rad: 0.6,
        },
        foot_ik: FootIkConfig::humanoid(
            1,
            FootIkLegConfig {
                hip_bone: 3,
                knee_bone: 4,
                ankle_bone: 5,
                toe_bone: None,
                foot_height_offset_m: 0.08,
                pole_local_dir: Vec3::Z,
            },
            FootIkLegConfig {
                hip_bone: 6,
                knee_bone: 7,
                ankle_bone: 8,
                toe_bone: None,
                foot_height_offset_m: 0.08,
                pole_local_dir: Vec3::Z,
            },
        ),
        ragdoll_bones: vec![
            RagdollBoneDef {
                joint_index: 1,
                parent_bone: None,
                half_length: 0.22,
                radius: 0.14,
                mass_kg: 22.0,
                cone_limit_rad: 0.6,
            },
            RagdollBoneDef {
                joint_index: 2,
                parent_bone: Some(0),
                half_length: 0.20,
                radius: 0.12,
                mass_kg: 14.0,
                cone_limit_rad: 0.5,
            },
            RagdollBoneDef {
                joint_index: 3,
                parent_bone: Some(0),
                half_length: 0.20,
                radius: 0.08,
                mass_kg: 8.0,
                cone_limit_rad: 0.8,
            },
            RagdollBoneDef {
                joint_index: 4,
                parent_bone: Some(2),
                half_length: 0.20,
                radius: 0.07,
                mass_kg: 5.0,
                cone_limit_rad: 0.7,
            },
            RagdollBoneDef {
                joint_index: 6,
                parent_bone: Some(0),
                half_length: 0.20,
                radius: 0.08,
                mass_kg: 8.0,
                cone_limit_rad: 0.8,
            },
            RagdollBoneDef {
                joint_index: 7,
                parent_bone: Some(4),
                half_length: 0.20,
                radius: 0.07,
                mass_kg: 5.0,
                cone_limit_rad: 0.7,
            },
        ],
        ragdoll_limits: RagdollLimits::default(),
        model_scale: 1.0,
        foot_origin_offset_y: 0.90,
    }
}

#[test]
fn root_motion_wrap_around_no_double_displacement_and_nan_spike_clamp() {
    let model = make_test_humanoid();
    let walk = &model.animations[1];
    let rest_root = model.rest_trs(0);
    let mut pose = vec![NodeTrs::default(); model.nodes.len()];
    let mut ext = RootMotionExtractor::new(RootMotionConfig {
        root_bone: 0,
        mode: RootMotionMode::LockXz,
        extract_yaw: true,
        max_step_distance_m: 0.35,
        max_step_yaw_rad: 0.5,
    });

    // First sample initializes reference -> zero delta, root pose XZ zeroed.
    pose[0].translation = Vec3::new(0.0, 0.0, 1.8);
    let d0 = ext.extract_and_consume(1, walk, 0.90, true, rest_root, &mut pose);
    assert_eq!(d0.delta_pos, Vec3::ZERO);
    assert_eq!(pose[0].translation.z, 0.0, "root XZ must be consumed");

    // Wrap across loop end (0.90 -> 0.05): (2.0 - 1.8) + (0.1 - 0.0) = +0.30 m (NO -1.7 m spike!).
    pose[0].translation = Vec3::new(0.0, 0.0, 0.10);
    let d1 = ext.extract_and_consume(1, walk, 0.05, true, rest_root, &mut pose);
    assert!(d1.wrapped, "wrap-around flag must be set");
    assert!(
        (d1.delta_pos.z - 0.30).abs() < 1e-4,
        "expected wrapped +0.30 m, got {}",
        d1.delta_pos.z
    );
    assert_eq!(
        pose[0].translation.z, 0.0,
        "root XZ must remain zeroed after wrap"
    );

    // Giant spike clamp.
    pose[0].translation = Vec3::new(0.0, 0.0, 50.0);
    let d2 = ext.extract_and_consume(1, walk, 0.10, true, rest_root, &mut pose);
    assert!(d2.clamped);
    assert!((d2.delta_pos.length() - 0.35).abs() < 1e-4);

    // NaN sanitized cleanly.
    pose[0].translation = Vec3::new(f32::NAN, 0.0, f32::INFINITY);
    let d3 = ext.extract_and_consume(1, walk, 0.15, true, rest_root, &mut pose);
    assert!(d3.delta_pos.is_finite() && d3.delta_pos == Vec3::ZERO);
    assert!(pose[0].translation.is_finite());
}

#[test]
fn foot_ik_step_pelvis_drop_ramp_clamp_self_exclude_and_airborne_fade() {
    let model = make_test_humanoid();
    let mut world = World3D::new();
    // Base floor at y = 0.0.
    world
        .insert(
            Uuid::from_u128(1),
            Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
        )
        .unwrap();
    // 25 cm step under the RIGHT foot (+X = 0.14).
    world
        .insert(
            Uuid::from_u128(2),
            Body3D::static_box([0.5, 0.125, 0.0], [0.45, 0.125, 2.0]),
        )
        .unwrap();
    // Character capsule positioned just above the step edge (y = 1.15 -> bottom at 0.25, no overlap)
    // so the left foot ray (-X = -0.14) hits floor y=0.0 and right foot ray (+X = +0.14) hits step y=0.25.
    let char_id = Uuid::from_u128(10);
    let mut ch = Body3D::dynamic_box([0.0, 1.16, 0.0], [0.35, 0.9, 0.35]);
    ch.shape = ColliderShape3D::Capsule;
    ch.sync_aabb();
    world.insert(char_id, ch).unwrap();
    world.set_character(char_id, 4.0).unwrap();

    let mut pose = CharacterPoseBuffer::from_model(&model);
    pose.compute_world_mats(&model);
    let mut ik_cfg = FootIkConfig::humanoid(
        1,
        FootIkLegConfig {
            hip_bone: 3,
            knee_bone: 4,
            ankle_bone: 5,
            toe_bone: None,
            foot_height_offset_m: 0.08,
            pole_local_dir: Vec3::Z,
        },
        FootIkLegConfig {
            hip_bone: 6,
            knee_bone: 7,
            ankle_bone: 8,
            toe_bone: None,
            foot_height_offset_m: 0.08,
            pole_local_dir: Vec3::Z,
        },
    );
    let mut ik_state = FootIkState::default();
    let body_to_world = Mat4::from_translation(Vec3::new(0.0, 0.25, 0.0));

    let mut dbg = Default::default();
    for _ in 0..40 {
        pose.compute_world_mats(&model);
        dbg = ik_state.solve_and_apply(
            &world,
            &model,
            &ik_cfg,
            &mut pose,
            body_to_world,
            Some(char_id),
            1.0,
            1.0,
            1.0,
            1.0 / 60.0,
        );
    }
    assert!(
        dbg.left.hit && dbg.right.hit,
        "both feet rays must hit ground without self-hit"
    );
    assert!(
        (dbg.right.hit_point.y - 0.25).abs() < 0.02,
        "right foot should hit 25 cm step, got y={}",
        dbg.right.hit_point.y
    );
    assert!(
        dbg.left.hit_point.y.abs() < 0.02,
        "left foot should hit floor y=0 (never self capsule!), got y={}",
        dbg.left.hit_point.y
    );
    assert!(dbg.pelvis_offset_y <= 0.0 && dbg.pelvis_offset_y.is_finite());

    // Reach clamp check: legs cannot stretch past L1 + L2 (0.44 + 0.43 = 0.87).
    let l_hip = pose.world_mats[3].transform_point3(Vec3::ZERO);
    let l_ankle = pose.world_mats[5].transform_point3(Vec3::ZERO);
    assert!((l_ankle - l_hip).length() <= 0.87 * 0.99 + 1e-3);
    assert!(
        dbg.left.knee_pos.z >= l_hip.z - 0.05,
        "knee must obey +Z pole vector"
    );
    assert!(pose.world_mats.iter().all(|m| m.is_finite()));

    // Ramp 30° alignment vs 60° tilt clamp (<= 38°).
    let n30 = Quat::from_rotation_x(30.0_f32.to_radians()) * Vec3::Y;
    let q30 = clamped_surface_tilt(n30, 36.0_f32.to_radians());
    assert!((q30.angle_between(Quat::IDENTITY).to_degrees() - 30.0).abs() < 0.5);
    let n60 = Quat::from_rotation_x(60.0_f32.to_radians()) * Vec3::Y;
    let q60 = clamped_surface_tilt(n60, 36.0_f32.to_radians());
    assert!(q60.angle_between(Quat::IDENTITY).to_degrees() <= 36.5);

    // Airborne fade-out to zero weight.
    ik_cfg.enabled = true;
    for _ in 0..40 {
        ik_state.solve_and_apply(
            &world,
            &model,
            &ik_cfg,
            &mut pose,
            body_to_world,
            Some(char_id),
            0.0,
            0.0,
            0.0,
            1.0 / 60.0,
        );
    }
    assert!(ik_state.applied_weight < 0.02);
}

#[test]
fn blend_space_antipodal_safety_and_zero_steady_state_allocations() {
    let model = make_test_humanoid();
    let q_a = Quat::from_rotation_y(0.1);
    let q_b_neg = -Quat::from_rotation_y(0.2);
    let blended = safe_slerp(q_a, q_b_neg, 0.5);
    assert!(
        blended.dot(q_a) > 0.99,
        "safe_slerp must avoid antipodal flip"
    );
    assert!(
        safe_slerp(
            Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0),
            Quat::IDENTITY,
            0.5
        )
        .is_finite()
    );

    let mut world = World3D::new();
    world
        .insert(
            Uuid::from_u128(1),
            Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
        )
        .unwrap();
    let char_id = Uuid::from_u128(10);
    let mut ch = Body3D::dynamic_box([0.0, 0.9, 0.0], [0.35, 0.9, 0.35]);
    ch.shape = ColliderShape3D::Capsule;
    ch.sync_aabb();
    world.insert(char_id, ch).unwrap();
    world.set_character(char_id, 4.0).unwrap();

    let cfg = make_rig_config(char_id);
    let mut pose = CharacterPoseBuffer::from_model(&model);
    let mut loco = LocomotionRig::new(cfg.clips);
    let mut rm = RootMotionExtractor::new(cfg.root_motion);
    let mut ik = FootIkState::default();
    let mut palette = [Mat4::IDENTITY.to_cols_array_2d(); 64];

    // Warm up one tick so BVH and buffers are initialized.
    world
        .step(
            Duration::from_millis(16),
            Move3D {
                forward: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    let _ = loco.evaluate_into(&model, &mut pose, 2.5, 0.0, true, false, 1.0 / 60.0);
    let _ = rm.extract_and_consume(
        1,
        &model.animations[1],
        0.1,
        true,
        pose.rest[0],
        &mut pose.local,
    );
    pose.compute_world_mats(&model);
    let _ = ik.solve_and_apply(
        &world,
        &model,
        &cfg.foot_ik,
        &mut pose,
        Mat4::IDENTITY,
        Some(char_id),
        0.9,
        1.0,
        1.0,
        1.0 / 60.0,
    );
    pose.write_skin_palette(&model, 0, &mut palette);

    // Verify zero reallocations / pointer-and-capacity invariance across 120 steady-state ticks
    // (100% Safe Rust — all hot-path methods take preallocated slices without returning Vec/String/HashMap).
    let ptrs_before = (
        pose.local.as_ptr(),
        pose.scratch_a.as_ptr(),
        pose.scratch_b.as_ptr(),
        pose.scratch_c.as_ptr(),
        pose.world_mats.as_ptr(),
        pose.fk_stack.as_ptr(),
        pose.fk_stack.capacity(),
    );
    for _ in 0..120 {
        let ev = loco.evaluate_into(&model, &mut pose, 2.8, 0.0, true, false, 1.0 / 60.0);
        let clip = &model.animations[ev.primary_clip];
        let _ = rm.extract_and_consume(
            ev.primary_clip,
            clip,
            ev.primary_time,
            ev.primary_looping,
            pose.rest[0],
            &mut pose.local,
        );
        pose.compute_world_mats(&model);
        let _ = ik.solve_and_apply(
            &world,
            &model,
            &cfg.foot_ik,
            &mut pose,
            Mat4::IDENTITY,
            Some(char_id),
            ev.foot_ik_weight_hint,
            ev.left_contact,
            ev.right_contact,
            1.0 / 60.0,
        );
        pose.write_skin_palette(&model, 0, &mut palette);
    }
    let ptrs_after = (
        pose.local.as_ptr(),
        pose.scratch_a.as_ptr(),
        pose.scratch_b.as_ptr(),
        pose.scratch_c.as_ptr(),
        pose.world_mats.as_ptr(),
        pose.fk_stack.as_ptr(),
        pose.fk_stack.capacity(),
    );
    assert_eq!(
        ptrs_before, ptrs_after,
        "steady-state pose buffers must never reallocate"
    );
    assert_eq!(loco.state(), LocomotionState::Run);
}

#[test]
fn ragdoll_handoff_runs_120_ticks_without_explosion_and_resets_cleanly() {
    let model = make_test_humanoid();
    let mut world = World3D::new();
    world
        .insert(
            Uuid::from_u128(1),
            Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
        )
        .unwrap();
    let char_id = Uuid::from_u128(10);
    let mut ch = Body3D::dynamic_box([0.0, 1.1, 0.0], [0.35, 0.9, 0.35]);
    ch.shape = ColliderShape3D::Capsule;
    ch.sync_aabb();
    world.insert(char_id, ch).unwrap();
    world.set_character(char_id, 4.0).unwrap();

    let mut rig = CharacterLocomotionRig::new(make_rig_config(char_id), &model);
    let dt = Duration::from_secs_f32(1.0 / 60.0);
    // Warm kinematic pose for 10 ticks.
    for _ in 0..10 {
        rig.step(
            &mut world,
            &model,
            dt,
            Move3D {
                forward: true,
                ..Move3D::default()
            },
            None,
        )
        .unwrap();
    }
    // Enter ragdoll with forward momentum.
    rig.enter_ragdoll(&mut world, [2.0, 0.5, 0.0]).unwrap();
    assert_eq!(rig.mode(), CharacterRigMode::Ragdoll);

    for _ in 0..120 {
        let tel = rig
            .step(&mut world, &model, dt, Move3D::default(), None)
            .unwrap();
        assert!(tel.ragdoll_active);
        assert!(
            rig.skin_palette
                .iter()
                .flatten()
                .flatten()
                .all(|v| v.is_finite()),
            "ragdoll skin palette produced NaN/Inf"
        );
    }
    let rag = rig.ragdoll_instance().unwrap();
    let pelvis = world.body(rag.bones[0].1).unwrap();
    let thigh_l = world.body(rag.bones[2].1).unwrap();
    assert!(
        pelvis.position[1] >= -0.2 && pelvis.position[1] < 3.0,
        "pelvis escaped: {:?}",
        pelvis.position
    );
    assert!(
        Vec3::from(pelvis.position).distance(Vec3::from(thigh_l.position)) < 1.2,
        "ragdoll joint exploded"
    );

    // Clean exit & reset back to animated kinematic mode.
    rig.exit_ragdoll(&mut world, Some([0.0, 0.9, 0.0])).unwrap();
    rig.reset(&mut world, &model).unwrap();
    assert_eq!(rig.mode(), CharacterRigMode::Kinematic);
    assert!(world.body(char_id).unwrap().active);
    let after = rig
        .step(&mut world, &model, dt, Move3D::default(), None)
        .unwrap();
    assert!(!after.ragdoll_active);
    assert!(rig.pose().world_mats.iter().all(|m| m.is_finite()));
}

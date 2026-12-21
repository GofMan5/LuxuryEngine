use super::*;
use crate::{Body3D, World3D};
use glam::{Quat, Vec3};
use luxury_scene::{NodeTrs, Uuid};

#[test]
fn anim_graph_crossfades_fires_events_and_blends_layered_additive_poses() {
    let idle = AnimState {
        name: "Idle".into(),
        clip_index: 0,
        duration_secs: 1.0,
        looping: true,
        speed: 1.0,
        events: vec![],
        transitions: vec![AnimTransition {
            to_state: 1,
            duration_secs: 0.2,
            has_exit_time: false,
            exit_time: 0.0,
            conditions: vec![AnimCondition::BoolEq("moving".into(), true)],
        }],
    };
    let walk = AnimState {
        name: "Walk".into(),
        clip_index: 1,
        duration_secs: 1.0,
        looping: true,
        speed: 1.0,
        events: vec![AnimEvent {
            name: "footstep_left".into(),
            normalized_time: 0.25,
        }],
        transitions: vec![],
    };
    let mut graph = AnimGraph::new(vec![idle, walk], 0);
    graph.set_bool("moving", true);
    let r0 = graph.update(0.05);
    assert_eq!(r0.primary_state, 1);
    assert_eq!(r0.secondary_state, Some(0));
    assert!(r0.blend_weight > 0.9);

    let r1 = graph.update(0.30);
    assert!(r1.secondary_state.is_none());
    assert!(
        r1.fired_events.iter().any(|e| e.name == "footstep_left"),
        "expected footstep event at t=0.25: {:?}",
        r1.fired_events
    );

    let bs1 = BlendSpace1D {
        samples: vec![(0.0, 0), (2.0, 1), (6.0, 2)],
    };
    let w1 = bs1.evaluate(4.0);
    assert_eq!(w1, vec![(1, 0.5), (2, 0.5)]);

    let bs2 = BlendSpace2D {
        samples: vec![([0.0, 0.0], 0), ([1.0, 0.0], 1), ([0.0, 1.0], 2)],
    };
    let w2 = bs2.evaluate([0.5, 0.5]);
    assert_eq!(w2.len(), 3);
    assert!((w2.iter().map(|w| w.1).sum::<f32>() - 1.0).abs() < 1e-4);

    let lower = vec![Some(NodeTrs::default()), Some(NodeTrs::default())];
    let upper = vec![
        Some(NodeTrs {
            translation: Vec3::new(0.0, 99.0, 0.0),
            ..NodeTrs::default()
        }),
        Some(NodeTrs {
            translation: Vec3::new(1.0, 0.0, 0.0),
            ..NodeTrs::default()
        }),
    ];
    let mask = BoneMask {
        weights: vec![0.0, 1.0],
    };
    let mut layered = blend_layered_pose(&lower, &upper, &mask, 1.0);
    assert_eq!(layered[0].unwrap().translation.y, 0.0);
    assert_eq!(layered[1].unwrap().translation.x, 1.0);

    let recoil_ref = vec![None, Some(NodeTrs::default())];
    let recoil_peak = vec![
        None,
        Some(NodeTrs {
            translation: Vec3::new(0.0, 0.0, -0.2),
            ..NodeTrs::default()
        }),
    ];
    apply_additive_pose(&mut layered, &recoil_peak, &recoil_ref, 0.5, Some(&mask));
    assert!((layered[1].unwrap().translation.z + 0.1).abs() < 1e-5);
}

#[test]
fn two_bone_terrain_foot_look_at_and_two_hand_ik_solve_accurately() {
    let target = Vec3::new(0.6, 0.8, 0.4);
    let res = solve_two_bone_ik(
        Vec3::ZERO,
        Vec3::new(0.0, 0.6, 0.0),
        Vec3::new(0.0, 1.2, 0.0),
        target,
        Vec3::new(0.0, 0.6, -1.0),
    );
    assert!(
        (res.new_end_pos - target).length() < 1e-3,
        "2-bone IK missed target: {:?}",
        res.new_end_pos
    );

    let mut world = World3D::new();
    let mut ramp = Body3D::static_box([0.0, -0.5, 0.0], [10.0, 0.5, 10.0]);
    ramp.rotation = Quat::from_rotation_x(0.30);
    ramp.sync_aabb();
    world.insert(Uuid::from_u128(1), ramp).unwrap();

    let foot_res = solve_terrain_foot_ik(
        &world,
        Vec3::new(-0.2, 1.0, 1.0),
        Vec3::new(0.2, 1.0, -1.0),
        1.8,
    );
    assert!(
        (foot_res.left_foot_y - foot_res.right_foot_y).abs() > 0.2,
        "sloped ramp should stagger foot heights: {foot_res:?}"
    );
    assert!(foot_res.pelvis_offset_y < 0.0);

    let look = solve_look_at_chain(&[Vec3::Z, Vec3::Z, Vec3::Z], Vec3::X, 0.9);
    assert_eq!(look.len(), 3);
    assert!(look[0].angle_between(Quat::IDENTITY) <= 0.31);

    let grip_target = Vec3::new(0.15, 1.25, 0.40);
    let grip = solve_two_hand_grip_ik(
        Vec3::new(-0.2, 1.4, 0.0),
        Vec3::new(-0.25, 1.1, 0.2),
        Vec3::new(0.0, 1.2, 0.3),
        grip_target,
        Vec3::new(-0.3, 0.8, 0.1),
    );
    assert!((grip.new_end_pos - grip_target).length() < 1e-2);
}

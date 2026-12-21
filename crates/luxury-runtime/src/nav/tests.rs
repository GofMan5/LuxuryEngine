use super::*;
use crate::{Body3D, World3D};
use glam::Vec3;
use luxury_scene::Uuid;

#[test]
fn chunked_navmesh_builds_rebuilds_traverses_offmesh_and_orca_avoids_headon() {
    let mut world = World3D::new();
    // 64x64 flat floor top at y = 0.
    world
        .insert(
            Uuid::from_u128(1),
            Body3D::static_box([32.0, -0.5, 32.0], [32.0, 0.5, 32.0]),
        )
        .unwrap();
    // Solid barrier wall spanning x = 10..22, z = 15..17, height y = 0..2.4.
    let wall_id = Uuid::from_u128(2);
    world
        .insert(
            wall_id,
            Body3D::static_box([16.0, 1.2, 16.0], [6.0, 1.2, 1.0]),
        )
        .unwrap();

    let mut nav = ChunkedNavMesh::default();
    nav.build_tile(0, 0, &world, 10.0, 45.0);

    let start = Vec3::new(16.0, 0.0, 12.0);
    let goal = Vec3::new(16.0, 0.0, 20.0);
    let path = find_path(&nav, start, goal).expect("must find detour path around wall");
    // Detour path must go around x < 10 or x > 22!
    assert!(
        path.iter().any(|p| p.x < 10.5 || p.x > 21.5),
        "path went through wall: {path:?}"
    );

    // Dynamically remove wall & rebuild tile (Phase 8.2.2) -> path pulls tight straight across!
    world.set_body_active(wall_id, false).unwrap();
    nav.rebuild_tile(0, 0, &world, 10.0, 45.0);
    let open_path = find_path(&nav, start, goal).unwrap();
    assert_eq!(
        open_path.len(),
        2,
        "string-pulled open path has direct 2-point LoS"
    );

    // ORCA crowd collision avoidance: two agents walking directly head-on swap cleanly without overlapping.
    let mut crowd = [
        CrowdAgent {
            id: 1,
            position: Vec3::new(0.0, 0.0, 0.0),
            velocity: Vec3::new(2.0, 0.0, 0.0),
            preferred_velocity: Vec3::new(2.0, 0.0, 0.0),
            radius: 0.4,
            max_speed: 3.0,
        },
        CrowdAgent {
            id: 2,
            position: Vec3::new(4.0, 0.0, 0.0),
            velocity: Vec3::new(-2.0, 0.0, 0.0),
            preferred_velocity: Vec3::new(-2.0, 0.0, 0.0),
            radius: 0.4,
            max_speed: 3.0,
        },
    ];
    for _ in 0..80 {
        step_crowd_orca(&mut crowd, 0.05, 5.0);
        let d = (crowd[0].position - crowd[1].position).length();
        assert!(d > 0.65, "ORCA failed: agents overlapped dist={d}");
    }
}

#[test]
fn ai_perception_los_occlusion_and_behavior_tree_selection() {
    let mut world = World3D::new();
    world
        .insert(
            Uuid::from_u128(1),
            Body3D::static_box([5.0, 1.0, 0.0], [0.5, 2.0, 4.0]),
        )
        .unwrap();
    let cfg = PerceptionConfig::default();
    let target_behind_wall = Uuid::from_u128(10);
    let target_loud = Uuid::from_u128(11);
    let perceived = evaluate_perception(
        &world,
        Uuid::from_u128(99),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::X,
        &[
            (target_behind_wall, Vec3::new(10.0, 1.0, 0.0), 0.0),
            (target_loud, Vec3::new(10.0, 1.0, 0.0), 1.0),
        ],
        &cfg,
    );
    assert!(perceived.iter().all(|p| p.id != target_behind_wall));
    assert!(
        perceived
            .iter()
            .any(|p| p.id == target_loud && p.via_hearing && !p.via_vision)
    );

    let tree = BtNode::Selector(vec![
        BtNode::Sequence(vec![
            BtNode::CheckBool("has_target".into(), true),
            BtNode::Action("chase_target".into()),
        ]),
        BtNode::Action("patrol".into()),
    ]);
    let mut bb = Blackboard::default();
    let mut actions = Vec::new();
    assert_eq!(tree.tick(&mut bb, &mut actions), BtStatus::Success);
    assert_eq!(actions, vec!["patrol"]);

    actions.clear();
    bb.bools.insert("has_target".into(), true);
    assert_eq!(tree.tick(&mut bb, &mut actions), BtStatus::Success);
    assert_eq!(actions, vec!["chase_target"]);
}

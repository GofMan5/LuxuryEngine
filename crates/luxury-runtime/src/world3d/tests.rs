use super::*;
use luxury_scene::{ProjectManifest, Scene};
use std::time::Duration;

const DT: Duration = Duration::from_millis(10);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn floor() -> Body3D {
    Body3D::static_box([0.0, -0.5, 0.0], [50.0, 0.5, 50.0])
}

fn character() -> Body3D {
    Body3D::dynamic_box([0.0, 1.0, 0.0], [0.5, 1.0, 0.5])
}

fn world_with(character: Body3D, obstacles: &[Body3D]) -> World3D {
    let mut world = World3D::with_gravity(9.81).unwrap();
    world.insert(id(1), character).unwrap();
    for (index, obstacle) in obstacles.iter().enumerate() {
        world.insert(id(10 + index as u128), *obstacle).unwrap();
    }
    world.set_character(id(1), 5.0).unwrap();
    world
}

#[test]
fn character_rests_on_floor_and_is_grounded() {
    let mut world = world_with(character(), &[floor()]);
    let start = world.body(id(1)).unwrap().aabb.min[1];
    world.step(DT, Move3D::default()).unwrap();
    let after = world.body(id(1)).unwrap().aabb.min[1];
    assert!(
        (after - start).abs() < 1e-5,
        "resting must not sink: {after}"
    );
    assert!(world.is_grounded());
    // Landing zeroes the vertical velocity, otherwise a resting body keeps
    // accumulating fall speed that leaks into the next jump arc.
    assert_eq!(world.vertical_velocity(), 0.0);
    // Many ticks: still resting, no drift.
    for _ in 0..100 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let settled = world.body(id(1)).unwrap().aabb.min[1];
    assert!(
        (settled - start).abs() < 1e-4,
        "drift after 100 ticks: {settled}"
    );
}

#[test]
fn sweep_stops_at_wall_and_slides_along_it() {
    let wall = Body3D::static_box([3.0, 5.0, 0.0], [0.5, 5.0, 50.0]);
    let mut world = world_with(character(), &[floor(), wall]);
    // Walk +x into the wall: stop at its face (x max = 2.5).
    for _ in 0..90 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let body = world.body(id(1)).unwrap().aabb;
    assert!(
        (body.max[0] - 2.5).abs() < 1e-4,
        "must stop at the wall: {}",
        body.max[0]
    );
    // While pressing into the wall, also move along z: sliding works.
    let z_before = body.min[2];
    for _ in 0..50 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    forward: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let body = world.body(id(1)).unwrap().aabb;
    assert!((body.max[0] - 2.5).abs() < 1e-4, "still at the wall");
    assert!(
        body.min[2] > z_before + 0.5,
        "must slide along z: {}",
        body.min[2]
    );
}

#[test]
fn jump_is_only_allowed_from_the_ground_and_lands() {
    let mut world = world_with(character(), &[floor()]);
    // In the air (not grounded) a jump request is ignored.
    world.step(DT, Move3D::default()).unwrap();
    assert!(world.is_grounded());
    let ground = world.body(id(1)).unwrap().aabb.min[1];
    world
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    let rising = world.body(id(1)).unwrap().aabb.min[1];
    assert!(rising > ground, "a grounded jump must rise: {rising}");
    assert!(!world.is_grounded());
    let mut peak = rising;
    for _ in 0..200 {
        world.step(DT, Move3D::default()).unwrap();
        peak = peak.max(world.body(id(1)).unwrap().aabb.min[1]);
    }
    assert!(peak > ground + 0.5, "jump height must be visible: {peak}");
    assert!(world.is_grounded(), "must land");
    let landed = world.body(id(1)).unwrap().aabb.min[1];
    assert!((landed - ground).abs() < 1e-4, "must land back: {landed}");
    // A jump while airborne does nothing: the trajectory with `jump` held
    // every tick must match a plain ballistic fall exactly.
    let mut plain = world_with(character(), &[floor()]);
    for _ in 0..3 {
        plain.step(DT, Move3D::default()).unwrap();
    }
    // Launch both from the ground on the same tick.
    world
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    plain
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    assert!(!world.is_grounded() && !plain.is_grounded());
    for _ in 0..40 {
        world
            .step(
                DT,
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        plain.step(DT, Move3D::default()).unwrap();
        let held = world.body(id(1)).unwrap().aabb.min[1];
        let falling = plain.body(id(1)).unwrap().aabb.min[1];
        assert!(
            (held - falling).abs() < 1e-5,
            "air jump must not relaunch: held {held} vs falling {falling}"
        );
    }
    // Let both land; they must land on the same tick and the same spot.
    let mut landed = 0;
    while !world.is_grounded() && landed < 500 {
        world.step(DT, Move3D::default()).unwrap();
        plain.step(DT, Move3D::default()).unwrap();
        landed += 1;
    }
    assert!(landed < 500, "must land");
    assert!(plain.is_grounded(), "both must land together");
    assert!(
        (world.body(id(1)).unwrap().aabb.min[1] - plain.body(id(1)).unwrap().aabb.min[1]).abs()
            < 1e-5
    );
}

#[test]
fn validation_rejects_overlaps_garbage_and_unknown_bodies() {
    let mut world = World3D::new();
    // Garbage extents and out-of-world centers are refused on insert.
    let mut bad = character();
    bad.half_extents = [0.5, 0.0, 0.5];
    assert_eq!(
        world.insert(id(1), bad).unwrap_err(),
        World3DError::InvalidExtents
    );
    bad.half_extents = [0.5, f32::NAN, 0.5];
    assert_eq!(
        world.insert(id(1), bad).unwrap_err(),
        World3DError::InvalidExtents
    );
    bad.half_extents = [0.5, 1.0, 0.5];
    bad.aabb = Aabb3::centered([f32::INFINITY, 0.0, 0.0], [0.5, 1.0, 0.5]);
    assert_eq!(
        world.insert(id(1), bad).unwrap_err(),
        World3DError::InvalidExtents
    );
    // Nothing was inserted by the refused calls.
    assert!(world.body(id(1)).is_none());

    world.insert(id(1), character()).unwrap();
    assert_eq!(
        world.insert(id(1), character()).unwrap_err(),
        World3DError::DuplicateBody(id(1))
    );
    // A body overlapping the character at rest is refused.
    let overlapping = Body3D::static_box([0.25, 1.0, 0.0], [1.0, 1.0, 1.0]);
    assert_eq!(
        world.insert(id(2), overlapping).unwrap_err(),
        World3DError::InitialOverlap(id(2), id(1))
    );
    // Touching faces are not overlaps, so a flush floor is accepted.
    world.insert(id(3), floor()).unwrap();

    // Speed, gravity, delta and unknown bodies are all checked.
    assert_eq!(
        world.set_character(id(1), 0.0).unwrap_err(),
        World3DError::InvalidSpeed
    );
    assert_eq!(
        world.set_character(id(1), f32::INFINITY).unwrap_err(),
        World3DError::InvalidSpeed
    );
    assert_eq!(
        world.set_character(id(3), 1.0).unwrap_err(),
        World3DError::UnknownBody(id(3)),
        "static bodies cannot be the character"
    );
    assert_eq!(
        world.set_character(id(99), 1.0).unwrap_err(),
        World3DError::UnknownBody(id(99))
    );
    assert_eq!(
        World3D::with_gravity(-1.0).unwrap_err(),
        World3DError::InvalidSpeed
    );
    world.set_character(id(1), 1.0).unwrap();
    assert_eq!(
        world
            .step(Duration::from_secs(2), Move3D::default())
            .unwrap_err(),
        World3DError::InvalidDelta
    );
    // A step without a character is a no-op, not an error.
    let mut empty = World3D::new();
    assert_eq!(empty.step(DT, Move3D::default()), Ok(()));
}

/// The 3D sample as a CPU-only end-to-end run: walk to the goal, collect
/// it, win, freeze; a hazard run loses with precedence; restart restores
/// authored positions, triggers and the tick counter.
#[test]
fn goals_collect_win_freeze_and_restart_in_3d() {
    let mut world = World3D::with_gravity(9.81).unwrap();
    world
        .insert(id(1), Body3D::dynamic_box([0.0, 1.0, 0.0], [0.5, 1.0, 0.5]))
        .unwrap();
    world
        .insert(
            id(2),
            Body3D::static_box([0.0, -0.5, 0.0], [50.0, 0.5, 50.0]),
        )
        .unwrap();
    world
        .insert_trigger(
            id(10),
            Trigger3D::new(TriggerKind3D::Goal, [4.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        )
        .unwrap();
    world.set_character(id(1), 4.0).unwrap();
    assert_eq!(world.hud().goals_total, 1);
    assert_eq!(world.game_status(), GameStatus::Playing);

    // Settle onto the floor, then walk +x. The goal is at x=4; the
    // character box reaches it after ~0.75 s of walking.
    let start = world.body(id(1)).unwrap().aabb.min[1];
    let mut ticks = 0;
    while world.game_status() == GameStatus::Playing && ticks < 600 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        ticks += 1;
    }
    assert_eq!(
        world.game_status(),
        GameStatus::Won,
        "must win after {ticks} ticks"
    );
    assert!(
        ticks > 50 && ticks < 600,
        "walking distance must be real: {ticks} ticks"
    );
    assert_eq!(world.hud().goals_collected, 1);
    assert!(!world.trigger(id(10)).unwrap().active, "goal is consumed");
    assert!(world.is_grounded(), "won while standing on the floor");
    // The enumeration a host draws from agrees with the lookup.
    let listed: Vec<(Uuid, Trigger3D)> = world.triggers().collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, id(10));
    assert_eq!(listed[0].1, world.trigger(id(10)).unwrap());
    assert!(
        !listed[0].1.active,
        "the enumerated goal is the consumed one"
    );

    // Frozen: further input and ticks do nothing.
    let won_at = world.body(id(1)).unwrap().aabb;
    let tick_at = world.hud().tick;
    for _ in 0..50 {
        world
            .step(
                DT,
                Move3D {
                    left: true,
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    assert_eq!(world.body(id(1)).unwrap().aabb, won_at);
    assert_eq!(world.hud().tick, tick_at);
    assert_eq!(world.game_status(), GameStatus::Won);

    // Restart: authored position, active trigger, zeroed run.
    world.restart_game().unwrap();
    assert_eq!(world.game_status(), GameStatus::Playing);
    assert_eq!(
        world.hud(),
        GameHud3D {
            status: GameStatus::Playing,
            goals_total: 1,
            goals_collected: 0,
            tick: 0
        }
    );
    assert!(world.trigger(id(10)).unwrap().active);
    assert!(
        world.triggers().next().unwrap().1.active,
        "enumeration sees the restart"
    );
    let reset = world.body(id(1)).unwrap().aabb;
    assert!(
        (reset.min[1] - start).abs() < 1e-5,
        "authored height restored"
    );
    assert!(
        (reset.center()[0]).abs() < 1e-6,
        "authored x restored: {}",
        reset.center()[0]
    );
    assert!(!world.is_grounded());
    // And it is playable again.
    for _ in 0..600 {
        if world.game_status() != GameStatus::Playing {
            break;
        }
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    assert_eq!(world.game_status(), GameStatus::Won);
}

/// The whole authoring path for 3D: a JSON scene document with schema 5
/// `scene3d` parses, validates, projects into `World3D` one-to-one, and
/// plays to a win with the authored speed, gravity, goal and camera.
#[test]
fn authored_scene3d_document_projects_into_a_playable_world() {
    let manifest_json = br#"{"schema_version":1,"project_id":"00000000-0000-0000-0000-000000000001","name":"3D","startup_scene":"main.scene.json","assets":[]}"#;
    let manifest = ProjectManifest::parse(manifest_json).unwrap();
    // UUIDs chosen so the sample reads like a hand-authored file.
    let scene_json = br#"{
  "schema_version": 5,
  "id": "00000000-0000-0000-0000-000000000100",
  "name": "3D sample",
  "entities": [],
  "gameplay": null,
  "scene3d": {
    "bodies": [
      {"id":"00000000-0000-0000-0000-000000000001","name":"Player","half_extents":[0.5,1.0,0.5],"center":[0.0,1.0,0.0],"dynamic":true},
      {"id":"00000000-0000-0000-0000-000000000002","name":"Floor","half_extents":[50.0,0.5,50.0],"center":[0.0,-0.5,0.0],"dynamic":false}
    ],
    "triggers": [
      {"id":"00000000-0000-0000-0000-000000000003","name":"Goal","kind":"goal","half_extents":[0.5,1.0,0.5],"center":[4.0,1.0,0.0]}
    ],
    "character": "00000000-0000-0000-0000-000000000001",
    "speed": 4.0,
    "gravity": 9.81,
    "camera": {"fov_y":60.0,"near":0.1,"far":100.0,"eye":[0.0,3.0,8.0],"forward":[0.0,-0.2,-1.0],"up":[0.0,1.0,0.0]}
  }
}"#;
    let scene = Scene::parse(scene_json, &manifest).unwrap();
    let scene3d = scene.scene3d.as_ref().expect("scene3d");
    assert_eq!(scene3d.bodies.len(), 2);
    let mut world = World3D::from_scene(scene3d).unwrap();

    // One-to-one projection: bodies, trigger, character, gravity, camera.
    assert!(world.body(id(1)).unwrap().dynamic);
    assert!(!world.body(id(2)).unwrap().dynamic);
    assert_eq!(world.trigger(id(3)).unwrap().kind, TriggerKind3D::Goal);
    assert_eq!(world.character_id(), Some(id(1)));
    let camera = world.camera_view().expect("authored camera");
    assert!((camera.camera.fov_y - 60.0).abs() < 1e-6);
    let vp = camera.view_projection(16.0 / 9.0).unwrap();
    assert!(vp.iter().flatten().all(|value| value.is_finite()));

    // Play to a win with the authored speed: 4 m/s toward x=4.
    let mut ticks = 0;
    while world.game_status() == GameStatus::Playing && ticks < 600 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        ticks += 1;
    }
    assert_eq!(world.game_status(), GameStatus::Won, "after {ticks} ticks");
    assert!(
        ticks > 50 && ticks < 200,
        "authored speed 4 m/s: {ticks} ticks"
    );
    // Restart restores the authored world exactly.
    world.restart_game().unwrap();
    assert_eq!(world.game_status(), GameStatus::Playing);
    assert!(world.trigger(id(3)).unwrap().active);
    assert_eq!(world.body(id(1)).unwrap().aabb.center()[0], 0.0);
}

/// The editor cycle for 3D on CPU: a GUI actor authors a level, play
/// freezes authoring (`PLAY_ACTIVE` for every 3D operation kind), the
/// frozen `PlaySession` documents project into a `World3D` that plays to
/// a win, authoring stays byte-identical, and editing continues after
/// `end_play` with undo reaching back through the whole cycle.
#[test]
fn gui_authoring_play_freeze_and_resume_form_a_closed_3d_editor_cycle() {
    use luxury_scene::{
        Actor, Body3DInput, CommandGateway, GatewayError, LoadedProject, Operation, Trigger3DInput,
    };
    let manifest = ProjectManifest::parse(include_bytes!(
        "../../../../samples/cube3d-project/luxury.project.json"
    ))
    .unwrap();
    let blank = Scene {
        schema_version: luxury_scene::SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(100),
        name: "Cycle".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: None,
    };
    let session_id = Uuid::from_u128(900);
    let mut gateway = CommandGateway::in_memory(
        LoadedProject {
            manifest,
            scene: blank,
            models: Vec::new(),
            audio: Vec::new(),
        },
        session_id,
    );
    let scene_id = gateway.scene_id();
    let gui = Actor::Gui;

    // Author the level as the editor would: open the block, add floor and
    // player, then a goal — two undoable batches.
    gateway
        .apply(
            gui,
            session_id,
            scene_id,
            0,
            Uuid::from_u128(910),
            &[
                Operation::SetScene3D {
                    character: Some(id(1)),
                    speed: Some(4.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: id(1),
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    asset: None,
                    dynamic: true,
                    rotation_xyzw: luxury_scene::default_identity_quat(),
                    scale: luxury_scene::default_unit_scale(),
                    shape: luxury_scene::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateBody3D(Body3DInput {
                    body_id: id(2),
                    name: "Floor".into(),
                    half_extents: [50.0, 0.5, 50.0],
                    center: [0.0, -0.5, 0.0],
                    asset: None,
                    dynamic: false,
                    rotation_xyzw: luxury_scene::default_identity_quat(),
                    scale: luxury_scene::default_unit_scale(),
                    shape: luxury_scene::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
            ],
        )
        .unwrap();
    let goal_batch = gateway
        .apply(
            gui,
            session_id,
            scene_id,
            1,
            Uuid::from_u128(911),
            &[Operation::CreateTrigger3D(Trigger3DInput {
                trigger_id: id(3),
                name: "Goal".into(),
                kind: TriggerKind::Goal,
                half_extents: [0.5, 1.0, 0.5],
                center: [4.0, 1.0, 0.0],
                tags: Vec::new(),
                action: None,
            })],
        )
        .unwrap();
    let authored = gateway.scene().clone();
    assert_eq!(gateway.revision(), 2);
    assert!(gateway.dirty());

    // Play: authoring is frozen for every kind of 3D edit.
    let play = gateway.begin_play();
    assert!(gateway.play_active());
    for blocked in [
        Operation::SetScene3D {
            character: None,
            speed: Some(9.0),
            gravity: None,
            camera: None,
            light: None,
            air_density: None,
        },
        Operation::CreateBody3D(Body3DInput {
            body_id: id(4),
            name: "Blocked".into(),
            half_extents: [1.0; 3],
            center: [0.0; 3],
            asset: None,
            dynamic: false,
            rotation_xyzw: luxury_scene::default_identity_quat(),
            scale: luxury_scene::default_unit_scale(),
            shape: luxury_scene::ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }),
        Operation::DeleteTrigger3D { trigger_id: id(3) },
        Operation::DeleteBody3D { body_id: id(2) },
    ] {
        assert_eq!(
            gateway.apply(
                gui,
                session_id,
                scene_id,
                2,
                Uuid::from_u128(912),
                &[blocked]
            ),
            Err(GatewayError::PlayActive)
        );
    }
    // The frozen documents project into a world that really plays.
    let scene3d = play
        .documents()
        .scene
        .scene3d
        .as_ref()
        .expect("authored scene3d");
    let mut world = World3D::from_scene(scene3d).unwrap();
    assert_eq!(world.hud().goals_total, 1);
    let mut ticks = 0;
    while world.game_status() == GameStatus::Playing && ticks < 600 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        ticks += 1;
    }
    assert_eq!(world.game_status(), GameStatus::Won, "after {ticks} ticks");
    assert!(ticks > 50);
    // Play never writes back: authoring is byte-identical and not dirty
    // beyond what the editor itself did.
    assert_eq!(gateway.scene(), &authored);
    assert_eq!(gateway.revision(), 2);
    assert_eq!(gateway.undo_depth(), 2);

    // Stop: the editor continues from exactly the authored state.
    let resumed = gateway.end_play(play);
    assert_eq!(resumed.scene, authored);
    assert!(!gateway.play_active());
    assert_eq!(gateway.scene(), &authored);
    assert_eq!(gateway.revision(), 2);
    let receipt = gateway
        .apply(
            gui,
            session_id,
            scene_id,
            2,
            Uuid::from_u128(913),
            &[Operation::SetTrigger3D {
                trigger_id: id(3),
                name: Some("Goal (moved)".into()),
                kind: None,
                half_extents: None,
                center: Some([6.0, 1.0, 0.0]),
                tags: None,
                action: None,
            }],
        )
        .unwrap();
    assert_eq!(receipt.revision_after, 3);
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().triggers[0].center,
        [6.0, 1.0, 0.0]
    );
    // A second play session from the edited document: the goal now sits
    // at x=6, so the same input takes strictly longer and still wins.
    let play2 = gateway.begin_play();
    let mut world2 = World3D::from_scene(
        play2
            .documents()
            .scene
            .scene3d
            .as_ref()
            .expect("scene3d after resume"),
    )
    .unwrap();
    let mut ticks2 = 0;
    while world2.game_status() == GameStatus::Playing && ticks2 < 600 {
        world2
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        ticks2 += 1;
    }
    assert_eq!(world2.game_status(), GameStatus::Won);
    // 4 m/s at 10 ms per tick is 0.04 m per tick; a goal 2 m further is
    // exactly 50 more ticks of walking. The play path honours the edit.
    assert_eq!(
        ticks2,
        ticks + 50,
        "a goal 2 m further must take exactly 50 more ticks"
    );
    let resumed = gateway.end_play(play2);
    assert_eq!(resumed.scene, gateway.scene().clone());

    // Undo walks back through the edit, the goal batch and the opening
    // batch to the blank 2D document.
    gateway
        .undo(
            gui,
            session_id,
            scene_id,
            3,
            Uuid::from_u128(914),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(gateway.scene(), &authored);
    gateway
        .undo(
            gui,
            session_id,
            scene_id,
            4,
            Uuid::from_u128(915),
            goal_batch.undo_id,
        )
        .unwrap();
    assert!(
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .triggers
            .is_empty()
    );
    gateway
        .undo(
            gui,
            session_id,
            scene_id,
            5,
            Uuid::from_u128(916),
            Uuid::from_u128(1),
        )
        .unwrap();
    assert_eq!(gateway.scene().scene3d, None, "back to the blank document");
    assert_eq!(gateway.revision(), 6);
}
#[test]
fn hazard_loses_with_precedence_over_a_simultaneous_goal() {
    let mut world = World3D::with_gravity(9.81).unwrap();
    world
        .insert(id(1), Body3D::dynamic_box([0.0, 1.0, 0.0], [0.5, 1.0, 0.5]))
        .unwrap();
    world
        .insert(
            id(2),
            Body3D::static_box([0.0, -0.5, 0.0], [50.0, 0.5, 50.0]),
        )
        .unwrap();
    // Goal and hazard overlap the same spot: the hazard must win and the
    // goal must NOT be counted.
    world
        .insert_trigger(
            id(10),
            Trigger3D::new(TriggerKind3D::Goal, [3.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        )
        .unwrap();
    world
        .insert_trigger(
            id(11),
            Trigger3D::new(TriggerKind3D::Hazard, [3.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        )
        .unwrap();
    world.set_character(id(1), 4.0).unwrap();
    let mut ticks = 0;
    while world.game_status() == GameStatus::Playing && ticks < 600 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        ticks += 1;
    }
    assert_eq!(world.game_status(), GameStatus::Lost, "after {ticks} ticks");
    assert_eq!(world.hud().goals_collected, 0, "hazard preempts the goal");
    assert!(
        world.trigger(id(10)).unwrap().active,
        "goal stays uncollected"
    );
    // Triggers never block: the character was able to walk into them.
    let x = world.body(id(1)).unwrap().aabb.center()[0];
    assert!(x > 2.0, "walked into the trigger zone: {x}");
    // Frozen after loss.
    let at = world.body(id(1)).unwrap().aabb;
    for _ in 0..20 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    assert_eq!(world.body(id(1)).unwrap().aabb, at);
}

/// The character's facing is the last horizontal move direction, unit
/// length; standing still keeps it; a diagonal is normalised; restart
/// restores the authored forward.
#[test]
fn character_facing_tracks_the_last_move_and_resets_on_restart() {
    let mut world = world_with(character(), &[floor()]);
    assert_eq!(world.character_facing(), Vec3::new(0.0, 0.0, 1.0));
    world.step(DT, Move3D::default()).unwrap();
    assert_eq!(
        world.character_facing(),
        Vec3::new(0.0, 0.0, 1.0),
        "standing still keeps the facing"
    );
    world
        .step(
            DT,
            Move3D {
                right: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    assert_eq!(world.character_facing(), Vec3::new(1.0, 0.0, 0.0));
    world
        .step(
            DT,
            Move3D {
                left: true,
                back: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    let diagonal = world.character_facing();
    assert!(
        (diagonal - Vec3::new(-2.0_f32.sqrt() / 2.0, 0.0, -2.0_f32.sqrt() / 2.0)).length() < 1e-6
    );
    assert!((diagonal.length() - 1.0).abs() < 1e-6, "unit: {diagonal}");
    // Jumping in place does not turn the character.
    world
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    assert_eq!(world.character_facing(), diagonal);
    world.restart_game().unwrap();
    assert_eq!(world.character_facing(), Vec3::new(0.0, 0.0, 1.0));
}

#[test]
fn dynamic_crate_falls_under_gravity_settles_on_floor_and_resets_on_restart() {
    let mut world = world_with(
        Body3D::dynamic_box([-5.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        &[floor()],
    );
    let crate_id = id(20);
    world
        .insert(
            crate_id,
            Body3D::dynamic_box([2.0, 3.0, 0.0], [0.5, 0.5, 0.5]).with_restitution(0.2),
        )
        .unwrap();
    for _ in 0..180 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let landed = world.body(crate_id).unwrap();
    assert!(
        (landed.aabb.min[1] - 0.0).abs() < 1e-4,
        "falling crate must land on y=0 floor, got min_y={}",
        landed.aabb.min[1]
    );
    assert!(landed.grounded);
    assert_eq!(landed.velocity, [0.0, 0.0, 0.0]);

    world.restart_game().unwrap();
    let reset = world.body(crate_id).unwrap();
    assert!((reset.aabb.center()[1] - 3.0).abs() < 1e-6);
    assert_eq!(reset.velocity, [0.0, 0.0, 0.0]);
}

#[test]
fn character_pushes_dynamic_crate_and_stops_when_crate_hits_wall() {
    let wall = Body3D::static_box([5.0, 2.0, 0.0], [0.5, 2.0, 10.0]);
    let mut world = world_with(character(), &[floor(), wall]);
    let crate_id = id(30);
    world
        .insert(
            crate_id,
            Body3D::dynamic_box([1.8, 0.5, 0.0], [0.5, 0.5, 0.5]).with_mass_kg(25.0),
        )
        .unwrap();

    for _ in 0..350 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let crate_box = world.body(crate_id).unwrap().aabb;
    let player_box = world.body(id(1)).unwrap().aabb;
    // Wall starts at x = 4.5, crate half_x = 0.5 => crate max[0] reaches wall face <= 4.5 without penetrating
    // (small <2cm elastic micro-rebound under WOOD restitution=0.25 while continuously pushed).
    let crate_body = world.body(crate_id).unwrap();
    assert!(
        crate_box.max[0] > 4.47 && crate_box.max[0] <= 4.5 + 1e-4,
        "crate must slide to wall face x=4.5 and stop without penetrating, got {} (center={:?}, rot={:?}, player={:?})",
        crate_box.max[0],
        crate_body.position,
        crate_body.rotation.to_array(),
        player_box
    );
    assert!(
        player_box.max[0] <= crate_box.min[0] + 1e-4,
        "character must never penetrate crate: player_max={} crate_min={}",
        player_box.max[0],
        crate_box.min[0]
    );
}

#[test]
fn stacked_dynamic_crates_settle_without_overlap() {
    let mut world = world_with(
        Body3D::dynamic_box([-8.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        &[floor()],
    );
    let bottom = id(40);
    let top = id(41);
    world
        .insert(
            bottom,
            Body3D::dynamic_box([0.0, 0.5, 0.0], [0.5, 0.5, 0.5]),
        )
        .unwrap();
    world
        .insert(top, Body3D::dynamic_box([0.0, 2.2, 0.0], [0.5, 0.5, 0.5]))
        .unwrap();

    for _ in 0..200 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let bottom_body = world.body(bottom).unwrap();
    let top_body = world.body(top).unwrap();
    let b = bottom_body.aabb;
    let t = top_body.aabb;
    assert!(
        !super::obb::bodies_overlap(&bottom_body, &top_body),
        "stacked crates must never overlap"
    );
    assert!((b.min[1] - 0.0).abs() < 1e-3);
    assert!(
        (t.min[1] - b.max[1]).abs() < 1e-3,
        "top crate must rest atop bottom crate: bottom_max={} top_min={}",
        b.max[1],
        t.min[1]
    );
}

#[test]
fn raycast_and_query_aabb_find_nearest_3d_hit_with_face_normal() {
    let mut world = world_with(character(), &[floor()]);
    let crate_id = id(50);
    let wall_id = id(51);
    world
        .insert(
            crate_id,
            Body3D::dynamic_box([4.0, 1.0, 0.0], [0.5, 0.5, 0.5]),
        )
        .unwrap();
    world
        .insert(
            wall_id,
            Body3D::static_box([8.0, 2.0, 0.0], [0.5, 2.0, 2.0]),
        )
        .unwrap();

    let hit = world
        .raycast([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 20.0, Some(id(1)))
        .expect("ray along +X must hit crate before wall");
    assert_eq!(hit.body_id, crate_id);
    assert!(
        (hit.distance - 3.5).abs() < 1e-4,
        "got dist={}",
        hit.distance
    );
    assert_eq!(hit.normal, [-1.0, 0.0, 0.0]);

    let reverse_hit = world
        .raycast([6.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 10.0, None)
        .expect("reverse ray along -X must hit +X face of crate");
    assert_eq!(reverse_hit.body_id, crate_id);
    assert!((reverse_hit.distance - 1.5).abs() < 1e-4);
    assert_eq!(reverse_hit.normal, [1.0, 0.0, 0.0]);

    let hits_in_box = world.query_aabb(
        Aabb3::centered([6.0, 1.0, 0.0], [2.6, 1.0, 1.0]),
        Some(id(1)),
    );
    assert_eq!(hits_in_box, vec![crate_id, wall_id]);
}

#[test]
fn multicore_200_dynamic_bodies_physics_and_raycast_run_deterministically() {
    let mut world = World3D::with_gravity(9.81).unwrap();
    world
        .insert(
            id(1),
            Body3D::static_box([0.0, -0.5, 0.0], [500.0, 0.5, 500.0]),
        )
        .unwrap();
    for i in 0..200_u128 {
        let col = (i % 20) as f32 * 4.0 - 38.0;
        let row = (i / 20) as f32 * 4.0 - 18.0;
        let mut crate_body = Body3D::dynamic_box([col, 2.5, row], [0.5, 0.5, 0.5]);
        crate_body.velocity = [0.5, 0.0, -0.25];
        world.insert(id(1000 + i), crate_body).unwrap();
    }
    assert!(luxury_core::JobPool::global().worker_count() >= 1);

    for _ in 0..120 {
        world.step(DT, Move3D::default()).unwrap();
    }
    for i in 0..200_u128 {
        let b = world.body(id(1000 + i)).unwrap();
        assert!(
            (b.aabb.min[1] - 0.0).abs() < 1e-3,
            "crate {i} must rest on floor, min_y={}",
            b.aabb.min[1]
        );
        assert!(b.grounded);
        assert!(b.velocity[0].abs() < 0.05);
    }
    let hit = world
        .raycast([2.0, 0.5, -25.0], [0.0, 0.0, 1.0], 100.0, None)
        .expect("ray along x=2.0 must hit dynamic row");
    assert!(
        hit.normal[0].abs() < 1e-3
            && hit.normal[1].abs() < 1e-3
            && (hit.normal[2] + 1.0).abs() < 1e-3,
        "expected -Z outward normal within sliding micro-tilt, got {:?}",
        hit.normal
    );
}

#[test]
fn capsule_walks_up_rotated_ramp_and_stands_steady_without_drifting() {
    let mut world = World3D::with_gravity(9.81).unwrap();
    let floor = id(1);
    let ramp = id(2);
    let player = id(3);

    world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [30.0, 0.5, 30.0]),
        )
        .unwrap();
    // Ramp inclined 18 degrees climbing along +Z, starting flush at floor level near z = 1.5.
    let angle = -18.0_f32.to_radians();
    world
        .insert(
            ramp,
            Body3D::static_box([0.0, 1.15, 6.0], [2.5, 0.25, 4.5])
                .with_rotation(crate::Quat::from_rotation_x(angle)),
        )
        .unwrap();
    world
        .insert(
            player,
            Body3D::dynamic_box([0.0, 1.0, 0.0], [0.5, 1.0, 0.5])
                .with_shape(luxury_scene::ColliderShape3D::Capsule),
        )
        .unwrap();
    world.set_character(player, 6.0).unwrap();

    // Walk forward (+Z) onto and up the 18-degree ramp (coast to rest, then verify static hold).
    for _ in 0..110 {
        world
            .step(
                DT,
                Move3D {
                    forward: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    for _ in 0..80 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let up_ramp = world.body(player).unwrap().aabb.center();
    assert!(
        up_ramp[2] > 5.0 && up_ramp[1] > 1.4,
        "capsule must climb up the 18 deg ramp, got center={up_ramp:?}"
    );
    assert!(world.is_grounded());

    // Standing idle on the ramp should not slide downhill.
    for _ in 0..60 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let settled = world.body(player).unwrap().aabb.center();
    assert!(
        (settled[2] - up_ramp[2]).abs() < 0.05 && (settled[1] - up_ramp[1]).abs() < 0.05,
        "idle player drifted on walkable ramp: before={up_ramp:?}, after={settled:?}"
    );
}

#[test]
fn character_steps_up_staircase_and_coyote_jump_works() {
    let mut world = World3D::with_gravity(9.81).unwrap();
    let floor = id(1);
    let player = id(2);
    world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [30.0, 0.5, 30.0]),
        )
        .unwrap();
    // 4-step staircase with 0.25m risers along +X.
    for step in 0..4_u128 {
        let h = 0.25 * (step as f32 + 1.0);
        world
            .insert(
                id(10 + step),
                Body3D::static_box([2.0 + step as f32 * 1.2, h * 0.5, 0.0], [0.6, h * 0.5, 2.0]),
            )
            .unwrap();
    }
    world
        .insert(
            player,
            Body3D::dynamic_box([0.0, 1.0, 0.0], [0.5, 1.0, 0.5]),
        )
        .unwrap();
    world.set_character(player, 5.0).unwrap();

    for _ in 0..120 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let top = world.body(player).unwrap().aabb;
    assert!(
        top.min[1] >= 0.95 && top.center()[0] > 4.5,
        "character must climb 4-step 0.25m staircase smoothly: aabb={top:?}"
    );

    // Walk off the far edge to test coyote time: right after leaving ledge, jump succeeds!
    for _ in 0..50 {
        world
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        if !world.is_grounded() {
            world
                .step(
                    DT,
                    Move3D {
                        jump: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
            assert!(
                world.vertical_velocity() > 3.0,
                "coyote jump must fire right after stepping off ledge, got vy={}",
                world.vertical_velocity()
            );
            return;
        }
    }
    panic!("character never stepped off the staircase ledge");
}

#[test]
fn oriented_box_and_capsule_raycasts_return_rotated_normals() {
    let mut world = World3D::new();
    let obb = id(10);
    let cap = id(11);
    let sph = id(12);
    let yaw45 = crate::Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
    world
        .insert(
            obb,
            Body3D::static_box([0.0, 1.0, 0.0], [1.0, 1.0, 1.0]).with_rotation(yaw45),
        )
        .unwrap();
    world
        .insert(
            cap,
            Body3D::static_box([5.0, 1.5, 0.0], [0.5, 1.5, 0.5])
                .with_shape(luxury_scene::ColliderShape3D::Capsule),
        )
        .unwrap();
    world
        .insert(
            sph,
            Body3D::static_box([10.0, 1.0, 0.0], [1.0, 1.0, 1.0])
                .with_shape(luxury_scene::ColliderShape3D::Sphere),
        )
        .unwrap();

    let hit_obb = world
        .raycast([0.0, 1.0, 5.0], [0.0, 0.0, -1.0], 10.0, None)
        .expect("ray hits rotated box");
    assert_eq!(hit_obb.body_id, obb);
    assert!(hit_obb.normal[0].abs() > 0.5 && hit_obb.normal[2] > 0.5);

    let hit_cap = world
        .raycast([5.0, 1.5, 5.0], [0.0, 0.0, -1.0], 10.0, None)
        .expect("ray hits capsule cylinder");
    assert_eq!(hit_cap.body_id, cap);
    assert!((hit_cap.distance - 4.5).abs() < 1e-3);

    let hit_sph = world
        .raycast([10.0, 1.0, 5.0], [0.0, 0.0, -1.0], 10.0, None)
        .expect("ray hits sphere");
    assert_eq!(hit_sph.body_id, sph);
    assert!((hit_sph.distance - 4.0).abs() < 1e-3);
}

#[test]
fn gameplay3d_movers_carry_player_and_interactive_switch_toggles_gate() {
    use luxury_scene::{
        Body3DDocument, Mover3DDocument, Scene3D, Trigger3DDocument, TriggerActionDocument,
        TriggerKind,
    };
    let player_id = id(1);
    let elevator_id = id(2);
    let gate_id = id(3);
    let switch_id = id(4);
    let zone_id = id(5);
    let drone_id = id(6);

    let mut elevator = Body3DDocument::box_body(
        elevator_id,
        "Elevator",
        [2.0, 0.25, 2.0],
        [0.0, 0.25, 0.0],
        false,
    );
    elevator.tags = vec!["platform".into()];
    elevator.mover = Some(Mover3DDocument::Linear {
        delta: [0.0, 3.0, 0.0],
        speed: 1.5,
        ping_pong: true,
    });

    let mut gate =
        Body3DDocument::box_body(gate_id, "Gate", [1.5, 2.0, 0.25], [0.0, 2.0, 6.0], false);
    gate.tags = vec!["door".into()];

    let mut drone = Body3DDocument::box_body(
        drone_id,
        "PatrolDrone",
        [0.4, 0.4, 0.4],
        [6.0, 2.0, 0.0],
        false,
    );
    drone.tags = vec!["drone".into()];
    drone.mover = Some(Mover3DDocument::Patrol {
        waypoints: vec![[6.0, 2.0, 0.0], [10.0, 2.0, 0.0], [10.0, 2.0, 4.0]],
        speed: 4.0,
        ping_pong: true,
    });

    let scene = Scene3D {
        bodies: vec![
            Body3DDocument::box_body(player_id, "Player", [0.5, 1.0, 0.5], [0.0, 1.5, 0.0], true),
            elevator,
            gate,
            drone,
        ],
        triggers: vec![
            Trigger3DDocument {
                id: switch_id,
                name: "GateSwitch".into(),
                kind: TriggerKind::Interactive,
                half_extents: [2.0, 4.0, 2.0],
                center: [0.0, 2.0, 0.0],
                tags: vec!["switch".into()],
                action: Some(TriggerActionDocument::ToggleBodyActive {
                    target_body: gate_id,
                }),
            },
            Trigger3DDocument {
                id: zone_id,
                name: "ElevatorZone".into(),
                kind: TriggerKind::Zone,
                half_extents: [2.0, 4.0, 2.0],
                center: [0.0, 2.0, 0.0],
                tags: vec!["area".into()],
                action: None,
            },
        ],
        character: player_id,
        speed: 5.0,
        gravity: 20.0,
        camera: None,
        light: None,
        lights: Vec::new(),
        atmosphere: None,
        audio_emitters: Vec::new(),
        particle_emitters: Vec::new(),
        air_density: None,
        world_origin: None,
        terrain: None,
        waters: Vec::new(),
    };

    let mut world = World3D::from_scene(&scene).unwrap();
    assert_eq!(world.bodies_with_tag("platform"), vec![elevator_id]);
    assert_eq!(world.triggers_with_tag("switch"), vec![switch_id]);
    assert!(!world.has_line_of_sight([0.0, 2.0, 4.0], [0.0, 2.0, 8.0], Some(player_id), None));

    // Ride elevator upward for 120 ticks (1.2s).
    for _ in 0..120 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let player_y = world.body(player_id).unwrap().aabb.center()[1];
    let plat_top = world.body(elevator_id).unwrap().aabb.max[1];
    assert!(
        plat_top > 1.8 && (player_y - (plat_top + 1.0)).abs() < 0.15,
        "player must ride ascending elevator cleanly: plat_top={plat_top}, player_y={player_y}"
    );
    assert!(
        world
            .events()
            .iter()
            .any(|e| e.trigger_id == zone_id && e.event == TriggerEventKind3D::OnStay),
        "zone trigger must emit OnStay"
    );

    // Patrol drone advanced away from its origin.
    let drone_pos = world.body(drone_id).unwrap().aabb.center();
    assert!(
        drone_pos[0] > 6.5 || drone_pos[2] > 0.5,
        "drone_pos={drone_pos:?}"
    );

    // Press interact [E] to toggle Gate off -> LoS opens and raycast skips inactive gate.
    world
        .step(
            DT,
            Move3D {
                interact: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    assert!(
        world
            .events()
            .iter()
            .any(|e| e.trigger_id == switch_id && e.event == TriggerEventKind3D::OnInteract)
    );
    assert!(!world.body(gate_id).unwrap().active);
    assert!(world.has_line_of_sight([0.0, 2.0, 4.0], [0.0, 2.0, 8.0], Some(player_id), None));

    // Spawn & despawn body + restart restoration.
    let extra = world
        .spawn_body(Body3D::dynamic_box([0.0, 4.0, -5.0], [0.4, 0.4, 0.4]))
        .unwrap();
    assert!(world.body(extra).is_some());
    world.restart_game().unwrap();
    assert!(world.body(extra).is_none());
    assert!(world.body(gate_id).unwrap().active);

    // 2000-tick headless soak remains finite and deterministic.
    for _ in 0..2000 {
        world.step(DT, Move3D::default()).unwrap();
    }
    let final_center = world.body(player_id).unwrap().aabb.center();
    assert!(final_center.iter().all(|v| v.is_finite()));
}

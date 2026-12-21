use super::*;
use luxury_scene::{AssetDefinition, Collider, Entity, Gameplay, GameplayCamera};

const PROJECT: Uuid = Uuid::from_u128(1);
const ASSET: Uuid = Uuid::from_u128(2);
const ROOT: Uuid = Uuid::from_u128(3);
const SCENE: Uuid = Uuid::from_u128(4);
const CHILD: Uuid = Uuid::from_u128(5);
const GRANDCHILD: Uuid = Uuid::from_u128(6);
const OTHER_ROOT: Uuid = Uuid::from_u128(7);

fn transform(translation: [f32; 3], scale: [f32; 3]) -> Transform {
    Transform {
        translation,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale,
    }
}

fn documents() -> (ProjectManifest, Scene) {
    let manifest = ProjectManifest {
        schema_version: 1,
        project_id: PROJECT,
        name: "Runtime test".into(),
        startup_scene: "scenes/start.json".into(),
        assets: vec![AssetDefinition {
            id: ASSET,
            path: "assets/checker.png".into(),
        }],
    };
    let entity = |id: Uuid,
                  name: &str,
                  parent: Option<Uuid>,
                  transform: Transform,
                  sprite: Option<Sprite>|
     -> Entity {
        Entity {
            id,
            name: name.into(),
            parent,
            transform,
            sprite,
            collider: None,
            trigger: None,
        }
    };
    let scene = Scene {
        schema_version: 1,
        id: SCENE,
        name: "Start".into(),
        entities: vec![
            entity(
                CHILD,
                "Child",
                Some(ROOT),
                transform([1.0, 0.0, 0.0], [1.0; 3]),
                None,
            ),
            entity(
                ROOT,
                "Root",
                None,
                transform([10.0, 0.0, 0.0], [2.0, 2.0, 1.0]),
                Some(Sprite {
                    texture: ASSET,
                    size: [1.0, 1.0],
                    tint: [1.0; 4],
                }),
            ),
            entity(
                GRANDCHILD,
                "Grandchild",
                Some(CHILD),
                transform([0.0, 1.0, 0.0], [1.0; 3]),
                None,
            ),
            entity(
                OTHER_ROOT,
                "Other root",
                None,
                transform([0.0, 0.0, -4.0], [1.0; 3]),
                None,
            ),
        ],
        gameplay: None,
        scene3d: None,
    };
    (manifest, scene)
}

fn translation(matrix: [[f32; 4]; 4]) -> [f32; 3] {
    [matrix[3][0], matrix[3][1], matrix[3][2]]
}

fn assert_vec3(actual: [f32; 3], expected: [f32; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
    }
}

#[test]
fn projects_validated_scene_with_stable_ids_and_hierarchy() {
    let (manifest, scene) = documents();
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.project_id(), PROJECT);
    assert_eq!(runtime.scene_id(), SCENE);
    assert_eq!(runtime.entity_count(), 4);
    assert_eq!(
        runtime.ids().collect::<Vec<_>>(),
        vec![ROOT, CHILD, GRANDCHILD, OTHER_ROOT]
    );
    assert_eq!(runtime.root_ids(), &[ROOT, OTHER_ROOT][..]);

    let root = runtime.entity(ROOT).unwrap();
    assert_eq!(root.name, "Root");
    assert_eq!(root.parent_id, None);
    assert_eq!(root.local_transform.translation, [10.0, 0.0, 0.0]);
    assert_eq!(root.sprite.unwrap().texture, ASSET);
    assert_vec3(translation(root.world_matrix), [10.0, 0.0, 0.0]);

    let child = runtime.entity(CHILD).unwrap();
    assert_eq!(child.parent_id, Some(ROOT));
    assert_vec3(translation(child.world_matrix), [12.0, 0.0, 0.0]);

    let grandchild = runtime.entity(GRANDCHILD).unwrap();
    assert_vec3(translation(grandchild.world_matrix), [12.0, 2.0, 0.0]);
    assert_vec3(
        translation(runtime.world_matrix(OTHER_ROOT).unwrap()),
        [0.0, 0.0, -4.0],
    );
    assert!(runtime.entity(Uuid::from_u128(99)).is_none());
}

#[test]
fn local_mutation_propagates_without_changing_ids() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime
        .set_local_transform(CHILD, transform([0.0, 0.0, 5.0], [1.0; 3]))
        .unwrap();
    assert_vec3(
        translation(runtime.world_matrix(CHILD).unwrap()),
        [10.0, 0.0, 5.0],
    );
    assert_vec3(
        translation(runtime.world_matrix(GRANDCHILD).unwrap()),
        [10.0, 2.0, 5.0],
    );
    assert_eq!(
        runtime.ids().collect::<Vec<_>>(),
        vec![ROOT, CHILD, GRANDCHILD, OTHER_ROOT]
    );
    assert_eq!(runtime.entity_count(), 4);
}

#[test]
fn invalid_edits_fail_without_partial_mutation() {
    let (manifest, mut scene) = documents();
    scene.entities[0].parent = Some(GRANDCHILD);
    scene.entities[2].parent = Some(CHILD);
    assert!(matches!(
        RuntimeWorld::from_documents(&manifest, &scene),
        Err(RuntimeError::InvalidProject(_))
    ));

    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let invalid = transform([1.0, 2.0, 3.0], [0.0, 1.0, 1.0]);
    assert_eq!(
        runtime.set_local_transform(CHILD, invalid),
        Err(RuntimeError::InvalidTransform)
    );
    assert_vec3(
        translation(runtime.world_matrix(CHILD).unwrap()),
        [12.0, 0.0, 0.0],
    );
    assert_eq!(
        runtime.set_local_transform(Uuid::from_u128(99), transform([0.0; 3], [1.0; 3])),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
}

#[test]
fn deep_chain_is_propagated_iteratively() {
    let (manifest, mut scene) = documents();
    scene.entities.clear();
    let mut parent = None;
    for index in 0..4096_u128 {
        let id = Uuid::from_u128(10_000 + index);
        scene.entities.push(Entity {
            id,
            name: format!("Chain {index}"),
            parent,
            transform: transform([0.0, 1.0, 0.0], [1.0; 3]),
            sprite: None,
            collider: None,
            trigger: None,
        });
        parent = Some(id);
    }
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let deepest = parent.unwrap();
    assert_vec3(
        translation(runtime.world_matrix(deepest).unwrap()),
        [0.0, 4096.0, 0.0],
    );
}

#[test]
fn sample_project_projects_into_runtime() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let project = luxury_scene::load_project(&root).unwrap();
    let runtime = RuntimeWorld::from_project(&project).unwrap();
    assert_eq!(runtime.entity_count(), 1);
    let id = runtime.ids().next().unwrap();
    let entity = runtime.entity(id).unwrap();
    assert_eq!(entity.name, "Checker sprite");
    assert!(entity.sprite.is_some());
    assert!(
        entity
            .world_matrix
            .iter()
            .flatten()
            .all(|value| value.is_finite())
    );
    let instances = runtime.sprite_instances().unwrap();
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].entity_id, id);
    assert_eq!(instances[0].texture_id, entity.sprite.unwrap().texture);
    assert_eq!(
        instances[0].corners,
        [
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0]
        ]
    );
}

#[test]
fn sprite_instances_use_document_paint_order_and_world_matrices() {
    let (manifest, mut scene) = documents();
    scene.entities[0].sprite = Some(Sprite {
        texture: ASSET,
        size: [1.0, 1.0],
        tint: [0.5, 0.25, 0.75, 1.0],
    });
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let first = runtime.sprite_instances().unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].entity_id, CHILD);
    assert_eq!(first[0].tint, [0.5, 0.25, 0.75, 1.0]);
    assert_vec3(first[0].corners[1], [13.0, -1.0, 0.0]);
    assert_eq!(first[1].entity_id, ROOT);
    assert_vec3(first[1].corners[0], [9.0, -1.0, 0.0]);
    assert_vec3(first[1].corners[2], [11.0, 1.0, 0.0]);
    assert_eq!(runtime.sprite_instances().unwrap(), first);
}

#[test]
fn fixed_runner_advances_exact_ticks_and_carries_remainder() {
    let (manifest, scene) = documents();
    let mut runner = RuntimeRunner::new(
        RuntimeWorld::from_documents(&manifest, &scene).unwrap(),
        Duration::from_millis(10),
        Duration::from_millis(100),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap();
    runner
        .world_mut()
        .set_velocity(CHILD, [2.0, 0.0, 0.0])
        .unwrap();
    let plan = runner.advance(Duration::from_millis(25)).unwrap();
    assert_eq!(plan.steps, 2);
    assert!((plan.alpha - 0.5).abs() < 1e-12);
    assert_eq!(plan.dropped, Duration::ZERO);
    assert_eq!(runner.tick(), 2);
    assert!((runner.world().local_transform(CHILD).unwrap().translation[0] - 1.04).abs() < 1e-5);
    assert_vec3(
        translation(runner.world().world_matrix(CHILD).unwrap()),
        [12.08, 0.0, 0.0],
    );
    assert_vec3(
        translation(runner.world().world_matrix(GRANDCHILD).unwrap()),
        [12.08, 2.0, 0.0],
    );
    let plan = runner.advance(Duration::from_millis(257)).unwrap();
    assert_eq!(plan.steps, 4);
    assert_eq!(plan.dropped, Duration::from_millis(217));
    assert!((plan.alpha - 0.5).abs() < 1e-12);
    assert_eq!(runner.tick(), 6);
    assert!((runner.world().local_transform(CHILD).unwrap().translation[0] - 1.12).abs() < 1e-5);
}

#[test]
fn velocity_validation_and_zero_removal() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.velocity(ROOT), None);
    runtime.set_velocity(ROOT, [1.0, -2.0, 0.5]).unwrap();
    assert_eq!(runtime.velocity(ROOT), Some([1.0, -2.0, 0.5]));
    runtime.set_velocity(ROOT, [0.0; 3]).unwrap();
    assert_eq!(runtime.velocity(ROOT), None);
    for invalid in [
        [f32::NAN, 0.0, 0.0],
        [0.0, f32::INFINITY, 0.0],
        [1e7, 0.0, 0.0],
    ] {
        assert_eq!(
            runtime.set_velocity(ROOT, invalid),
            Err(RuntimeError::InvalidVelocity)
        );
    }
    assert_eq!(
        runtime.set_velocity(Uuid::from_u128(99), [1.0; 3]),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
    assert_eq!(runtime.tick(), 0);
}

#[test]
fn step_without_velocity_ticks_but_rejected_step_is_transactional() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let before = runtime.local_transform(ROOT).unwrap();
    runtime.step(Duration::from_millis(16)).unwrap();
    assert_eq!(runtime.tick(), 1);
    assert_eq!(runtime.local_transform(ROOT).unwrap(), before);

    runtime.set_velocity(ROOT, [1e6, 0.0, 0.0]).unwrap();
    let child_before = runtime.local_transform(CHILD).unwrap();
    let root_world_before = runtime.world_matrix(ROOT).unwrap();
    assert_eq!(
        runtime.step(Duration::from_secs(1)),
        Err(RuntimeError::InvalidTransform)
    );
    assert_eq!(runtime.tick(), 1);
    assert_eq!(runtime.local_transform(ROOT).unwrap(), before);
    assert_eq!(runtime.local_transform(CHILD).unwrap(), child_before);
    assert_eq!(runtime.world_matrix(ROOT).unwrap(), root_world_before);
    assert_eq!(runtime.velocity(ROOT), Some([1e6, 0.0, 0.0]));
}

#[test]
fn move_input_validates_and_normalizes_digital_directions() {
    assert_eq!(MoveInput::new([0.0, 0.0]).unwrap(), MoveInput::ZERO);
    assert_eq!(MoveInput::new([0.8, -0.6]).unwrap().axis, [0.8, -0.6]);
    assert_eq!(MoveInput::new([1.0, 1.0]), Err(RuntimeError::InvalidInput));
    assert_eq!(
        MoveInput::new([f32::NAN, 0.0]),
        Err(RuntimeError::InvalidInput)
    );
    assert_eq!(
        MoveInput::new([0.0, f32::INFINITY]),
        Err(RuntimeError::InvalidInput)
    );
    assert_eq!(
        MoveInput::from_digital(false, true, false, false).axis,
        [1.0, 0.0]
    );
    let diagonal = MoveInput::from_digital(false, true, true, false);
    assert!((diagonal.axis[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert!((diagonal.axis[1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    let opposing = MoveInput::from_digital(true, false, false, true);
    assert!((opposing.axis[0] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert!((opposing.axis[1] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert_eq!(
        MoveInput::from_digital(true, true, true, true),
        MoveInput::ZERO
    );
}

/// Edit/play separation at the gateway boundary: play starts from a
/// frozen copy, the live runtime cannot reach authoring state, commands
/// are refused while play is active, and stop resumes editing at the
/// same revision. Play never writes back.
#[test]
fn play_session_isolates_authoring_state_from_runtime_mutations() {
    use luxury_scene::{Actor, CommandGateway, GatewayError, LoadedProject, Operation};
    let (manifest, scene) = gameplay_scene(3, ROOT, Some([0.5, 0.5]), &[]);
    let session_id = Uuid::from_u128(900);
    let mut gateway = CommandGateway::in_memory(
        LoadedProject {
            manifest,
            scene,
            models: Vec::new(),
            audio: Vec::new(),
        },
        session_id,
    );
    let scene_id = gateway.scene_id();
    let authored = gateway.scene().clone();
    let revision = gateway.revision();

    let play = gateway.begin_play();
    assert!(gateway.play_active());
    let mut runtime = RuntimeWorld::from_project(play.documents()).unwrap();
    // Real play: the controller moves the player across several ticks.
    runtime.set_controller(ROOT, 3.0).unwrap();
    runtime.set_move_input(MoveInput::from_digital(true, false, false, false));
    for _ in 0..10 {
        runtime.step(Duration::from_millis(16)).unwrap();
    }
    let moved = runtime.local_transform(ROOT).unwrap().translation;
    assert!(
        (moved[0] - authored.entities[1].transform.translation[0]).abs() > 0.1,
        "the play world must actually have moved the player"
    );

    // Authoring is untouched by play and closed to new commands.
    assert_eq!(gateway.scene(), &authored);
    assert_eq!(gateway.revision(), revision);
    assert!(!gateway.dirty());
    assert_eq!(
        gateway.apply(
            Actor::Gui,
            session_id,
            scene_id,
            revision,
            Uuid::from_u128(901),
            &[Operation::Rename {
                entity_id: ROOT,
                name: "Not during play".into(),
            }],
        ),
        Err(GatewayError::PlayActive)
    );

    // Stop resumes editing from the same state; the play world is gone.
    let documents = gateway.end_play(play);
    assert!(!gateway.play_active());
    assert_eq!(gateway.scene(), &authored);
    assert_eq!(gateway.revision(), revision);
    let after = gateway
        .apply(
            Actor::Gui,
            session_id,
            scene_id,
            revision,
            Uuid::from_u128(902),
            &[Operation::Rename {
                entity_id: ROOT,
                name: "After play".into(),
            }],
        )
        .unwrap();
    assert_eq!(after.revision_before, revision);
    assert_eq!(after.revision_after, revision + 1);
    assert_eq!(documents.scene, authored);
}

/// Sprint is a real authored mechanic: the multiplier comes from the scene,
/// applies only while the input flag is held, and leaves direction and
/// collision behaviour unchanged.
#[test]
fn sprint_scales_controller_speed_only_while_held() {
    let (manifest, mut scene) = gameplay_scene(3, ROOT, Some([0.5, 0.5]), &[]);
    scene.gameplay.as_mut().unwrap().sprint_multiplier = 2.0;
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let start = runtime.local_transform(ROOT).unwrap().translation[0];

    // Walk: exactly the authored move_speed (3.0 m/s over 0.5 s).
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(500)).unwrap();
    let walked = runtime.local_transform(ROOT).unwrap().translation[0] - start;
    assert!((walked - 1.5).abs() < 1e-4, "walked {walked}");

    // Sprint: the same input, twice the distance. Same axis, so the
    // direction is unchanged and no extra collision resolution is needed.
    runtime.set_move_input(MoveInput::from_digital_sprint(
        false, true, false, false, true,
    ));
    runtime.step(Duration::from_millis(500)).unwrap();
    let sprinted = runtime.local_transform(ROOT).unwrap().translation[0] - start - walked;
    assert!((sprinted - 3.0).abs() < 1e-4, "sprinted {sprinted}");

    // Released: back to walking speed in the same tick.
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(500)).unwrap();
    let again = runtime.local_transform(ROOT).unwrap().translation[0] - start - walked - sprinted;
    assert!((again - 1.5).abs() < 1e-4, "after release {again}");

    // Default scenes have no sprint: the multiplier is exactly 1.
    let (manifest, scene) = gameplay_scene(3, ROOT, Some([0.5, 0.5]), &[]);
    let mut plain = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    let start = plain.local_transform(ROOT).unwrap().translation[0];
    plain.set_move_input(MoveInput::from_digital_sprint(
        false, true, false, false, true,
    ));
    plain.step(Duration::from_millis(500)).unwrap();
    let moved = plain.local_transform(ROOT).unwrap().translation[0] - start;
    assert!(
        (moved - 1.5).abs() < 1e-4,
        "sprint without a multiplier must not speed up: {moved}"
    );

    // Invalid multipliers are refused before they can poison a tick.
    for invalid in [0.0, 0.5, 11.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            runtime.set_sprint_multiplier(ROOT, invalid),
            Err(RuntimeError::InvalidController)
        );
    }
    assert_eq!(
        runtime.set_sprint_multiplier(Uuid::from_u128(99), 2.0),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
}

#[test]
fn controller_input_moves_in_same_tick_and_replaces_manual_velocity() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime.set_controller(ROOT, 2.0).unwrap();
    assert_eq!(runtime.controller(ROOT), Some(2.0));
    runtime.set_velocity(ROOT, [100.0, 0.0, 0.0]).unwrap();
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(100)).unwrap();
    assert!((runtime.local_transform(ROOT).unwrap().translation[0] - 10.2).abs() < 1e-5);
    assert_vec3(
        translation(runtime.world_matrix(CHILD).unwrap()),
        [12.2, 0.0, 0.0],
    );
    runtime.set_move_input(MoveInput::ZERO);
    runtime.step(Duration::from_millis(500)).unwrap();
    assert!((runtime.local_transform(ROOT).unwrap().translation[0] - 10.2).abs() < 1e-5);
    assert_eq!(runtime.velocity(ROOT), Some([100.0, 0.0, 0.0]));
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e7] {
        assert_eq!(
            runtime.set_controller(ROOT, invalid),
            Err(RuntimeError::InvalidController)
        );
    }
    assert_eq!(
        runtime.set_controller(Uuid::from_u128(99), 1.0),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
}

#[test]
fn runner_consumes_one_input_snapshot_for_each_fixed_step() {
    let (manifest, scene) = documents();
    let mut runner = RuntimeRunner::new(
        RuntimeWorld::from_documents(&manifest, &scene).unwrap(),
        Duration::from_millis(10),
        Duration::from_millis(100),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap();
    runner.world_mut().set_controller(ROOT, 1.0).unwrap();
    runner
        .world_mut()
        .set_move_input(MoveInput::from_digital(false, true, true, false));
    let plan = runner.advance(Duration::from_millis(25)).unwrap();
    assert_eq!(plan.steps, 2);
    let expected = f32::from(2_u8) * std::f32::consts::FRAC_1_SQRT_2 / 100.0;
    assert!(
        (runner.world().local_transform(ROOT).unwrap().translation[0] - (10.0 + expected)).abs()
            < 1e-5
    );
    assert!((runner.world().local_transform(ROOT).unwrap().translation[1] - expected).abs() < 1e-5);
    assert_eq!(runner.tick(), 2);
}

#[test]
fn camera_view_uses_active_entity_world_transform() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.camera_view().unwrap(), None);
    runtime
        .set_camera(ROOT, Camera2D { vertical_span: 6.0 })
        .unwrap();
    assert_eq!(runtime.camera(ROOT), Some(Camera2D { vertical_span: 6.0 }));
    runtime.set_active_camera(Some(ROOT)).unwrap();
    assert_eq!(runtime.active_camera(), Some(ROOT));
    let view = runtime.camera_view().unwrap().unwrap();
    assert_eq!(view.entity_id, ROOT);
    assert_eq!(view.center, [10.0, 0.0]);
    assert_eq!(view.vertical_span, 6.0);
    runtime
        .set_local_transform(ROOT, transform([5.0, 7.0, 0.0], [2.0, 2.0, 1.0]))
        .unwrap();
    assert_eq!(runtime.camera_view().unwrap().unwrap().center, [5.0, 7.0]);
    assert_eq!(
        runtime.set_active_camera(Some(CHILD)),
        Err(RuntimeError::InvalidCamera)
    );
    assert_eq!(
        runtime.set_active_camera(Some(Uuid::from_u128(99))),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
    for span in [0.0, -1.0, 0.05, 1000.1, f32::NAN, f32::INFINITY] {
        assert_eq!(
            runtime.set_camera(
                ROOT,
                Camera2D {
                    vertical_span: span
                }
            ),
            Err(RuntimeError::InvalidCamera)
        );
    }
    runtime.set_active_camera(None).unwrap();
    assert_eq!(runtime.camera_view().unwrap(), None);
}

#[test]
fn authored_gameplay_installs_controller_and_active_camera() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 2;
    scene.gameplay = Some(Gameplay {
        player: ROOT,
        move_speed: 2.5,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: CHILD,
            vertical_span: 4.0,
        },
    });
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.controller(ROOT), Some(2.5));
    assert_eq!(runtime.camera(CHILD), Some(Camera2D { vertical_span: 4.0 }));
    assert_eq!(runtime.active_camera(), Some(CHILD));
    assert_eq!(runtime.camera_view().unwrap().unwrap().center, [12.0, 0.0]);

    runtime.set_move_input(MoveInput::new([1.0, 0.0]).unwrap());
    runtime.step(Duration::from_secs(1)).unwrap();
    assert_vec3(
        runtime.local_transform(ROOT).unwrap().translation,
        [12.5, 0.0, 0.0],
    );
    let view = runtime.camera_view().unwrap().unwrap();
    assert_eq!(view.entity_id, CHILD);
    assert!((view.center[0] - 14.5).abs() < 1e-5, "{:?}", view.center);
    assert!((view.center[1]).abs() < 1e-5, "{:?}", view.center);

    // Gameplay is part of schema 2; a v1 document must not silently carry it.
    let mut invalid = scene.clone();
    invalid.schema_version = 1;
    assert!(matches!(
        RuntimeWorld::from_documents(&manifest, &invalid),
        Err(RuntimeError::InvalidProject(_))
    ));
}

#[test]
fn controller_step_overflow_is_transactional() {
    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime.set_controller(ROOT, 1e6).unwrap();
    runtime.set_move_input(MoveInput::new([1.0, 0.0]).unwrap());
    let before = runtime.local_transform(ROOT).unwrap();
    let child_before = runtime.world_matrix(CHILD).unwrap();
    assert_eq!(
        runtime.step(Duration::from_secs(1)),
        Err(RuntimeError::InvalidTransform)
    );
    assert_eq!(runtime.tick(), 0);
    assert_eq!(runtime.local_transform(ROOT).unwrap(), before);
    assert_eq!(runtime.world_matrix(CHILD).unwrap(), child_before);
    assert_eq!(runtime.controller(ROOT), Some(1e6));
}

#[test]
fn runner_rejects_invalid_clock_configuration() {
    let (manifest, scene) = documents();
    let world = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert!(matches!(
        RuntimeRunner::new(
            world,
            Duration::ZERO,
            Duration::from_secs(1),
            NonZeroU32::new(1).unwrap(),
        ),
        Err(RuntimeError::InvalidClock)
    ));
}

#[test]
fn world_bounds_reject_projection_and_failed_edits_transactionally() {
    let (manifest, mut scene) = documents();
    scene.entities.clear();
    let mut parent = None;
    for index in 0..3_u128 {
        let id = Uuid::from_u128(20_000 + index);
        scene.entities.push(Entity {
            id,
            name: format!("Scaled {index}"),
            parent,
            transform: transform([0.0; 3], [1e4; 3]),
            sprite: None,
            collider: None,
            trigger: None,
        });
        parent = Some(id);
    }
    assert_eq!(
        RuntimeWorld::from_documents(&manifest, &scene).unwrap_err(),
        RuntimeError::WorldOutOfBounds
    );

    let (manifest, scene) = documents();
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime
        .set_local_transform(ROOT, transform([1e6, 0.0, 0.0], [1e4; 3]))
        .unwrap();
    let child_before = runtime.world_matrix(CHILD).unwrap();
    assert_eq!(
        runtime.set_local_transform(CHILD, transform([1e6, 0.0, 0.0], [1e4; 3])),
        Err(RuntimeError::WorldOutOfBounds)
    );
    assert_eq!(runtime.world_matrix(CHILD).unwrap(), child_before);
    assert_eq!(
        runtime.local_transform(CHILD).unwrap().translation,
        [1.0, 0.0, 0.0]
    );
}

fn gameplay_scene(
    schema_version: u32,
    player: Uuid,
    collider: Option<[f32; 2]>,
    obstacles: &[(Uuid, [f32; 3], [f32; 2])],
) -> (ProjectManifest, Scene) {
    let (manifest, mut scene) = documents();
    scene.schema_version = schema_version;
    scene.entities[1].transform = transform([0.0; 3], [1.0; 3]);
    scene.entities[1].collider = collider.map(|half_extents| Collider { half_extents });
    scene.entities[3].collider = None;
    for (id, translation, half_extents) in obstacles {
        scene.entities.push(Entity {
            id: *id,
            name: format!("Obstacle {id}"),
            parent: None,
            transform: transform(*translation, [1.0; 3]),
            sprite: None,
            collider: Some(Collider {
                half_extents: *half_extents,
            }),
            trigger: None,
        });
    }
    scene.gameplay = Some(Gameplay {
        player,
        move_speed: 3.0,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: player,
            vertical_span: 6.0,
        },
    });
    (manifest, scene)
}

fn game_scene(
    goals: &[(Uuid, [f32; 3])],
    hazards: &[(Uuid, [f32; 3])],
) -> (ProjectManifest, Scene) {
    let (manifest, mut scene) = gameplay_scene(4, ROOT, Some([0.5, 0.5]), &[]);
    scene.schema_version = 4;
    for (kind, entries) in [(TriggerKind::Goal, goals), (TriggerKind::Hazard, hazards)] {
        for (id, translation) in entries {
            scene.entities.push(Entity {
                id: *id,
                name: format!("Trigger {id}"),
                parent: None,
                transform: transform(*translation, [1.0; 3]),
                sprite: None,
                collider: None,
                trigger: Some(luxury_scene::Trigger {
                    kind: match kind {
                        TriggerKind::Goal => AuthoredTriggerKind::Goal,
                        TriggerKind::Hazard => AuthoredTriggerKind::Hazard,
                    },
                    half_extents: [0.5, 0.5],
                }),
            });
        }
    }
    (manifest, scene)
}

#[test]
fn goals_collect_win_freeze_and_restart() {
    let goal_a = Uuid::from_u128(60);
    let goal_b = Uuid::from_u128(61);
    let (manifest, scene) =
        game_scene(&[(goal_a, [2.0, 0.0, 0.0]), (goal_b, [4.0, 0.0, 0.0])], &[]);
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.game_status(), GameStatus::Playing);
    assert_eq!((runtime.goals_total(), runtime.goals_collected()), (2, 0));
    assert_eq!(
        runtime.hud(),
        GameHud {
            status: GameStatus::Playing,
            goals_total: 2,
            goals_collected: 0,
            goals_remaining: 2,
            tick: 0,
        }
    );
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(700)).unwrap();
    assert_eq!(runtime.goals_collected(), 1);
    assert_eq!(runtime.trigger_active(goal_a), Some(false));
    assert_eq!(runtime.goals_remaining(), 1);
    runtime.step(Duration::from_millis(700)).unwrap();
    assert_eq!(runtime.goals_collected(), 2);
    assert_eq!(runtime.trigger_active(goal_b), Some(false));
    assert_eq!(runtime.game_status(), GameStatus::Won);
    assert_eq!(
        runtime.hud(),
        GameHud {
            status: GameStatus::Won,
            goals_total: 2,
            goals_collected: 2,
            goals_remaining: 0,
            tick: runtime.tick(),
        }
    );
    let frozen = translation(runtime.world_matrix(ROOT).unwrap());
    let tick = runtime.tick();
    runtime.step(Duration::from_millis(700)).unwrap();
    assert_eq!(runtime.tick(), tick);
    assert_vec3(translation(runtime.world_matrix(ROOT).unwrap()), frozen);
    runtime.restart_game().unwrap();
    assert_eq!(runtime.game_status(), GameStatus::Playing);
    assert_eq!((runtime.goals_collected(), runtime.tick()), (0, 0));
    assert_eq!(runtime.trigger_active(goal_a), Some(true));
    assert_eq!(runtime.trigger_active(goal_b), Some(true));
    assert_eq!(runtime.move_input(), MoveInput::ZERO);
    assert_vec3(translation(runtime.world_matrix(ROOT).unwrap()), [0.0; 3]);
    assert_eq!(
        runtime.trigger(Uuid::from_u128(99)),
        None,
        "unknown trigger UUIDs are absent"
    );
}

#[test]
fn hazard_loses_with_precedence_and_terminal_run_is_frozen() {
    let goal = Uuid::from_u128(62);
    let hazard = Uuid::from_u128(63);
    let (manifest, scene) = game_scene(&[(goal, [4.0, 0.0, 0.0])], &[(hazard, [2.0, 0.0, 0.0])]);
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(700)).unwrap();
    assert_eq!(runtime.game_status(), GameStatus::Lost);
    assert_eq!(runtime.goals_collected(), 0);
    assert_eq!(
        runtime.hud(),
        GameHud {
            status: GameStatus::Lost,
            goals_total: 1,
            goals_collected: 0,
            goals_remaining: 1,
            tick: runtime.tick(),
        }
    );
    assert_eq!(runtime.trigger_active(goal), Some(true));
    let frozen = translation(runtime.world_matrix(ROOT).unwrap());
    runtime.step(Duration::from_secs(10)).unwrap();
    assert_vec3(translation(runtime.world_matrix(ROOT).unwrap()), frozen);
}

#[test]
fn collider_bounds_follow_hierarchy_and_scale() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 3;
    scene.entities[1].collider = Some(Collider {
        half_extents: [0.5, 0.5],
    });
    scene.entities[0].collider = Some(Collider {
        half_extents: [0.5, 0.25],
    });
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(
        runtime.collider_bounds(ROOT).unwrap(),
        Some([[9.0, -1.0], [11.0, 1.0]])
    );
    // Child translation and local half-extents are scaled by the root's (2,2,1) scale.
    assert_eq!(
        runtime.collider_bounds(CHILD).unwrap(),
        Some([[11.0, -0.5], [13.0, 0.5]])
    );
    assert_eq!(runtime.collider_bounds(OTHER_ROOT).unwrap(), None);
    assert_eq!(
        runtime.collider_bounds(Uuid::from_u128(99)),
        Err(RuntimeError::UnknownEntity(Uuid::from_u128(99)))
    );
    assert!(runtime.colliding_pairs().unwrap().is_empty());
}

#[test]
fn static_collider_query_detects_overlap_not_touching() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 3;
    scene.entities[1].collider = Some(Collider {
        half_extents: [0.5, 0.5],
    });
    scene.entities[3].collider = Some(Collider {
        half_extents: [1.0, 1.0],
    });
    scene.entities[3].transform.translation = [12.0, 0.0, 0.0];
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert!(runtime.colliding_pairs().unwrap().is_empty());
    scene.entities[3].transform.translation = [9.5, 0.0, 0.0];
    let runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    assert_eq!(runtime.colliding_pairs().unwrap(), vec![(ROOT, OTHER_ROOT)]);
}

#[test]
fn controller_stops_and_slides_at_static_colliders_without_tunnelling() {
    let wall = Uuid::from_u128(50);
    let (manifest, mut scene) = gameplay_scene(
        3,
        ROOT,
        Some([0.5, 0.5]),
        &[(wall, [2.0, 0.0, 0.0], [0.5, 1.0])],
    );
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    // A single 1 s step would travel 3 m without the wall; the sweep clips at 1 m.
    runtime.step(Duration::from_secs(1)).unwrap();
    assert_vec3(
        translation(runtime.world_matrix(ROOT).unwrap()),
        [1.0, 0.0, 0.0],
    );
    // Sliding up stays possible while the right wall blocks horizontal movement.
    runtime.set_move_input(MoveInput::from_digital(false, false, true, false));
    runtime.step(Duration::from_millis(100)).unwrap();
    assert_vec3(
        translation(runtime.world_matrix(ROOT).unwrap()),
        [1.0, 0.3, 0.0],
    );
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_millis(100)).unwrap();
    assert_vec3(
        translation(runtime.world_matrix(ROOT).unwrap()),
        [1.0, 0.3, 0.0],
    );
    // A very fast step cannot tunnel through the wall.
    scene.gameplay.as_mut().unwrap().move_speed = 1e6;
    let mut runtime = RuntimeWorld::from_documents(&manifest, &scene).unwrap();
    runtime.set_move_input(MoveInput::from_digital(false, true, false, false));
    runtime.step(Duration::from_secs(1)).unwrap();
    let x = translation(runtime.world_matrix(ROOT).unwrap())[0];
    assert!((x - 1.0).abs() < 1e-4, "{x}");
}

#[test]
fn non_root_player_collider_is_rejected() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 3;
    scene.entities[0].collider = Some(Collider {
        half_extents: [0.5, 0.5],
    });
    scene.gameplay = Some(Gameplay {
        player: CHILD,
        move_speed: 3.0,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: CHILD,
            vertical_span: 6.0,
        },
    });
    assert!(matches!(
        RuntimeWorld::from_documents(&manifest, &scene),
        Err(RuntimeError::InvalidProject(_))
    ));
}

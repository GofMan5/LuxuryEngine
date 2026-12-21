use super::*;
use crate::{
    AssetDefinition, Entity, Gameplay, GameplayCamera, ProjectManifest, Scene, Transform,
    TriggerKind,
};

fn transform(x: f32) -> Transform {
    Transform {
        translation: [x, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    }
}

fn entity(id: u128, name: &str, parent: Option<Uuid>, x: f32) -> Entity {
    Entity {
        id: Uuid::from_u128(id),
        name: name.to_owned(),
        parent,
        transform: transform(x),
        sprite: None,
        collider: None,
        trigger: None,
    }
}

fn loaded() -> LoadedProject {
    let manifest = ProjectManifest {
        schema_version: 1,
        project_id: Uuid::from_u128(100),
        name: "Gateway".to_owned(),
        startup_scene: "main.scene.json".to_owned(),
        assets: vec![AssetDefinition {
            id: Uuid::from_u128(200),
            path: "checker.png".to_owned(),
        }],
    };
    let scene = Scene {
        schema_version: crate::SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(101),
        name: "Start".to_owned(),
        entities: vec![entity(1, "Root", None, 0.0)],
        gameplay: Some(Gameplay {
            player: Uuid::from_u128(1),
            move_speed: 3.0,
            sprint_multiplier: 1.0,
            camera: GameplayCamera {
                entity: Uuid::from_u128(1),
                vertical_span: 6.0,
            },
        }),
        scene3d: None,
    };
    LoadedProject {
        manifest,
        scene,
        models: Vec::new(),
        audio: Vec::new(),
    }
}

fn gateway() -> (CommandGateway, Uuid, Uuid) {
    let session = Uuid::from_u128(900);
    let scene = Uuid::from_u128(101);
    let gateway = CommandGateway::in_memory(loaded(), session);
    (gateway, session, scene)
}

#[cfg(windows)]
fn edited_persistent_gateway() -> (std::path::PathBuf, CommandGateway, Uuid, Vec<u8>) {
    use std::fs;

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("luxury-save-flush-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let fixture = loaded();
    let live = root.join("main.scene.json");
    let original = fixture.scene.to_json(&fixture.manifest).unwrap();
    fs::write(
        root.join("luxury.project.json"),
        fixture.manifest.to_json().unwrap(),
    )
    .unwrap();
    fs::write(root.join("checker.png"), b"metadata only").unwrap();
    fs::write(&live, &original).unwrap();

    let session = Uuid::from_u128(905);
    let mut gateway = crate::ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene = gateway.scene_id();
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(906),
            &[create(2, "Edited", None)],
        )
        .unwrap();
    (root, gateway, session, original)
}

#[cfg(windows)]
#[test]
fn save_failure_between_renames_restores_live_and_releases_the_key() {
    use crate::capability::SaveFault;
    use std::fs;

    let (root, mut gateway, session, original) = edited_persistent_gateway();
    let scene = gateway.scene_id();
    let live = root.join("main.scene.json");
    let backup = root.join("main.scene.json.bak");
    let expected = scene_json(&gateway);
    let entries = || {
        let mut names: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort_unstable();
        names
    };
    let before = entries();
    gateway.persistence.as_mut().unwrap().saver.fail_once = Some(SaveFault::BeforeInstall);
    let key = Uuid::from_u128(907);
    assert_eq!(
        gateway.save(Actor::Gui, session, scene, 1, key),
        Err(GatewayError::Io)
    );
    assert_eq!(fs::read(&live).unwrap(), original);
    assert_eq!(entries(), before, "no staging or stray backup remains");
    assert_eq!(gateway.persisted_revision(), 0);
    assert!(gateway.dirty());
    assert_eq!(
        scene_json(&gateway),
        expected,
        "authoring edits are retained"
    );

    let receipt = gateway.save(Actor::Gui, session, scene, 1, key).unwrap();
    assert_eq!(receipt.persisted_revision, 1);
    assert!(!gateway.dirty());
    assert_eq!(fs::read(&live).unwrap(), expected);
    assert_eq!(fs::read(&backup).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn installed_save_with_failed_flush_updates_baseline_and_replays_without_io() {
    use crate::capability::SaveFault;
    use std::fs;

    let (root, mut gateway, session, original) = edited_persistent_gateway();
    let scene = gateway.scene_id();
    let live = root.join("main.scene.json");
    let backup = root.join("main.scene.json.bak");
    let expected = scene_json(&gateway);
    gateway.persistence.as_mut().unwrap().saver.fail_once = Some(SaveFault::DirectoryFlush);
    let key = Uuid::from_u128(907);
    let unconfirmed = Err(GatewayError::SaveDurabilityUnconfirmed);
    assert_eq!(
        gateway.save(Actor::Gui, session, scene, 1, key),
        unconfirmed
    );
    assert_eq!(gateway.persisted_revision(), 1);
    assert!(!gateway.dirty());
    assert_eq!(fs::read(&live).unwrap(), expected);
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(
        gateway.save(Actor::Gui, session, scene, 1, key),
        unconfirmed
    );
    assert_eq!(
        fs::read(&backup).unwrap(),
        original,
        "replay did not rotate backup"
    );
    assert_eq!(
        gateway.save(Actor::Gui, session, scene, 0, key),
        Err(GatewayError::IdempotencyConflict)
    );
    // A deliberately new request sees the installed file, not a stale digest.
    let receipt = gateway
        .save(Actor::Gui, session, scene, 1, Uuid::from_u128(908))
        .unwrap();
    assert_eq!(receipt.persisted_revision, 1);
    assert_eq!(fs::read(&backup).unwrap(), expected);
}

/// A document with no 2D content, so it can legally open a 3D block. The
/// regular fixture keeps entities+gameplay and must stay 2D (the format
/// forbids mixing), which the 3D tests assert explicitly.
fn gateway_blank() -> (CommandGateway, Uuid, Uuid) {
    let mut loaded = loaded();
    loaded.scene.entities.clear();
    loaded.scene.gameplay = None;
    let session = Uuid::from_u128(900);
    let scene = Uuid::from_u128(101);
    (CommandGateway::in_memory(loaded, session), session, scene)
}
/// Canonical scene bytes: what the gateway would persist, and the exact
/// equality undo must restore.
fn scene_json(gateway: &CommandGateway) -> Vec<u8> {
    gateway.scene().to_json(gateway.manifest()).unwrap()
}

fn create(id: u128, name: &str, parent: Option<Uuid>) -> Operation {
    Operation::Create(EntityInput {
        entity_id: Uuid::from_u128(id),
        parent_id: parent,
        name: name.to_owned(),
        local_transform: transform(1.0),
    })
}

#[test]
fn scene3d_authoring_is_atomic_validated_and_undoable() {
    // A document with 2D content cannot open a 3D block: the format forbids
    // mixing, so the gateway refuses before any state changes.
    let (mut mixed, mixed_session, mixed_scene) = gateway();
    assert_eq!(
        mixed.apply(
            Actor::Gui,
            mixed_session,
            mixed_scene,
            0,
            Uuid::from_u128(7000),
            &[Operation::SetScene3D {
                character: Some(Uuid::from_u128(1)),
                speed: Some(4.0),
                gravity: Some(9.81),
                camera: None,
                light: None,
                air_density: None,
            }],
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(mixed.revision(), 0);

    let (mut gateway, session, scene) = gateway_blank();
    let gui = Actor::Gui;
    let before_2d = scene_json(&gateway);
    let player = Uuid::from_u128(1);
    let floor = Uuid::from_u128(2);
    let goal = Uuid::from_u128(3);

    // A 2D document cannot grow a body without opening the 3D block.
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(7001),
            &[Operation::CreateBody3D(Body3DInput {
                body_id: floor,
                name: "Floor".into(),
                half_extents: [50.0, 0.5, 50.0],
                center: [0.0, -0.5, 0.0],
                asset: None,
                dynamic: false,
                rotation_xyzw: crate::default_identity_quat(),
                scale: crate::default_unit_scale(),
                shape: crate::ColliderShape3D::Box,
                active: true,
                tags: Vec::new(),
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            })],
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(scene_json(&gateway), before_2d);
    // Opening needs explicit character/speed/gravity (no hidden defaults).
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(7002),
            &[Operation::SetScene3D {
                character: Some(player),
                speed: None,
                gravity: None,
                camera: None,
                light: None,
                air_density: None,
            }],
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(scene_json(&gateway), before_2d);

    // Open the block and author the sample level in one atomic batch.
    let receipt = gateway
        .apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(7003),
            &[
                Operation::SetScene3D {
                    character: Some(player),
                    speed: Some(4.0),
                    gravity: Some(9.81),
                    camera: Some(Some(Camera3DInput {
                        fov_y: 60.0,
                        near: 0.1,
                        far: 100.0,
                        eye: [0.0, 3.0, 8.0],
                        forward: [0.0, -0.2, -1.0],
                        up: [0.0, 1.0, 0.0],
                    })),
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: player,
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    asset: None,
                    dynamic: true,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateBody3D(Body3DInput {
                    body_id: floor,
                    name: "Floor".into(),
                    half_extents: [50.0, 0.5, 50.0],
                    center: [0.0, -0.5, 0.0],
                    asset: None,
                    dynamic: false,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateTrigger3D(Trigger3DInput {
                    trigger_id: goal,
                    name: "Goal".into(),
                    kind: TriggerKind::Goal,
                    half_extents: [0.5, 1.0, 0.5],
                    center: [4.0, 1.0, 0.0],
                    tags: Vec::new(),
                    action: None,
                }),
            ],
        )
        .unwrap();
    assert_eq!(receipt.revision_after, 1);
    assert_eq!(
        receipt.affected_ids,
        vec![player, floor, goal],
        "touched ids follow operation order without duplicates"
    );
    let level = scene_json(&gateway);
    let scene3d = gateway.scene().scene3d.as_ref().expect("scene3d");
    assert_eq!(scene3d.bodies.len(), 2);
    assert_eq!(scene3d.triggers.len(), 1);
    assert!(scene3d.camera.is_some());

    // Atomic: a batch whose second half is invalid leaves nothing behind.
    let wall = Uuid::from_u128(4);
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7004),
            &[
                Operation::CreateBody3D(Body3DInput {
                    body_id: wall,
                    name: "Wall".into(),
                    half_extents: [0.5, 2.0, 10.0],
                    center: [8.0, 2.0, 0.0],
                    asset: None,
                    dynamic: false,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                // Cross-record rule: the character cannot become static.
                Operation::SetBody3D {
                    body_id: player,
                    name: None,
                    half_extents: None,
                    center: None,
                    dynamic: Some(false),
                    asset: None,
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                    active: None,
                    tags: None,
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
            ],
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(
        scene_json(&gateway),
        level,
        "no partial wall, no static character"
    );
    assert_eq!(gateway.revision(), 1);
    // Deleting the character is refused before validation even runs.
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7005),
            &[Operation::DeleteBody3D { body_id: player }],
        ),
        Err(GatewayError::Validation)
    );
    // A body id may not collide with a trigger id, and vice versa.
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7006),
            &[Operation::CreateBody3D(Body3DInput {
                body_id: goal,
                name: "Clash".into(),
                half_extents: [1.0; 3],
                center: [0.0; 3],
                asset: None,
                dynamic: false,
                rotation_xyzw: crate::default_identity_quat(),
                scale: crate::default_unit_scale(),
                shape: crate::ColliderShape3D::Box,
                active: true,
                tags: Vec::new(),
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            })],
        ),
        Err(GatewayError::Validation)
    );
    // Unknown targets are NotFound, never silently created.
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7007),
            &[Operation::SetTrigger3D {
                trigger_id: wall,
                name: Some("Ghost".into()),
                kind: None,
                half_extents: None,
                center: None,
                tags: None,
                action: None,
            }],
        ),
        Err(GatewayError::NotFound)
    );

    // Partial update changes only what was named; a no-op batch is NO_CHANGE.
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7008),
            &[Operation::SetBody3D {
                body_id: floor,
                name: None,
                half_extents: None,
                center: None,
                dynamic: None,
                asset: None,
                rotation_xyzw: None,
                scale: None,
                shape: None,
                active: None,
                tags: None,
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }],
        ),
        Err(GatewayError::NoChange)
    );
    let receipt = gateway
        .apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(7009),
            &[
                Operation::SetBody3D {
                    body_id: floor,
                    name: Some("Ground".into()),
                    half_extents: None,
                    center: Some([0.0, -0.6, 0.0]),
                    dynamic: None,
                    asset: None,
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                    active: None,
                    tags: None,
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
                Operation::SetTrigger3D {
                    trigger_id: goal,
                    name: None,
                    kind: Some(TriggerKind::Hazard),
                    half_extents: None,
                    center: None,
                    tags: None,
                    action: None,
                },
                Operation::SetScene3D {
                    character: None,
                    speed: Some(5.0),
                    gravity: None,
                    camera: Some(None),
                    light: None,
                    air_density: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(receipt.affected_ids, vec![floor, goal]);
    let edited = gateway.scene().scene3d.clone().unwrap();
    assert_eq!(edited.bodies[1].name, "Ground");
    assert_eq!(edited.bodies[1].center, [0.0, -0.6, 0.0]);
    assert_eq!(edited.triggers[0].kind, TriggerKind::Hazard);
    assert!((edited.speed - 5.0).abs() < 1e-6);
    assert!(edited.camera.is_none(), "camera cleared");
    assert!(!edited.bodies[1].dynamic, "untouched field kept");

    // Undo restores the whole block exactly, then again back to 2D.
    gateway
        .undo(
            gui,
            session,
            scene,
            2,
            Uuid::from_u128(7010),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(scene_json(&gateway), level);
    gateway
        .undo(
            gui,
            session,
            scene,
            3,
            Uuid::from_u128(7011),
            Uuid::from_u128(1),
        )
        .unwrap_or_else(|error| panic!("undo opening batch: {error:?}"));
    assert_eq!(
        scene_json(&gateway),
        before_2d,
        "undo of the opening batch returns to the 2D document"
    );
    assert_eq!(gateway.scene().scene3d, None);
    // Deleted 3D bodies are tombstoned like deleted entities.
    let wall = Uuid::from_u128(4);
    gateway
        .apply(
            gui,
            session,
            scene,
            4,
            Uuid::from_u128(7012),
            &[
                Operation::SetScene3D {
                    character: Some(player),
                    speed: Some(4.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: player,
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    asset: None,
                    dynamic: true,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateBody3D(Body3DInput {
                    body_id: wall,
                    name: "Wall".into(),
                    half_extents: [0.5, 2.0, 10.0],
                    center: [8.0, 2.0, 0.0],
                    asset: None,
                    dynamic: false,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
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
    let receipt = gateway
        .apply(
            gui,
            session,
            scene,
            5,
            Uuid::from_u128(7013),
            &[Operation::DeleteBody3D { body_id: wall }],
        )
        .unwrap();
    assert_eq!(gateway.scene().scene3d.as_ref().unwrap().bodies.len(), 1);
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            6,
            Uuid::from_u128(7014),
            &[Operation::CreateTrigger3D(Trigger3DInput {
                trigger_id: wall,
                name: "Reused".into(),
                kind: TriggerKind::Goal,
                half_extents: [0.5, 0.5, 0.5],
                center: [0.0; 3],
                tags: Vec::new(),
                action: None,
            })],
        ),
        Err(GatewayError::Validation),
        "a deleted 3D id stays tombstoned for the session"
    );
    gateway
        .undo(
            gui,
            session,
            scene,
            6,
            Uuid::from_u128(7015),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(gateway.scene().scene3d.as_ref().unwrap().bodies.len(), 2);
}

/// `set_body3d` rebinds the mesh: an object binds (and the document is
/// `set_body3d` rebinds the mesh: an object binds (and a schema-5
/// document is written at 6), null unbinds, absent keeps. A binding to
/// an asset the manifest does not declare — or that is not a glTF — is
/// refused with the document untouched; undo restores the previous
/// binding byte for byte. (Until M7-24 a rebind needed delete + create.)
#[test]
fn set_body3d_rebinds_the_mesh_binding_atomically() {
    // The real sample: its two glTF assets are imported, so the gateway
    // can check a binding's node against the model.
    let mut loaded = crate::load_project(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/gltf-triangle-project"),
    )
    .unwrap();
    let triangle = loaded.manifest.assets[0].id;
    let twin = loaded.manifest.assets[1].id;
    assert_eq!(loaded.models.len(), 2);
    let scene_id = loaded.scene.id;
    // Start from plain boxes at schema 5: no bindings, no light.
    let scene3d = loaded.scene.scene3d.as_mut().unwrap();
    scene3d.light = None;
    for body in &mut scene3d.bodies {
        body.asset = None;
    }
    loaded.scene.schema_version = 5;
    let prop = scene3d
        .bodies
        .iter()
        .find(|body| !body.dynamic && body.name == "Sign")
        .map(|body| body.id)
        .expect("the static Sign body");
    let models = std::mem::take(&mut loaded.models);
    let manifest = loaded.manifest.clone();
    let scene = loaded.scene.clone();
    let gateway_of = |manifest, scene, models| {
        CommandGateway::in_memory(
            LoadedProject {
                manifest,
                scene,
                models,
                audio: Vec::new(),
            },
            Uuid::from_u128(900),
        )
    };
    let mut gateway = gateway_of(manifest, scene, models);
    let (session, gui) = (Uuid::from_u128(900), Actor::Gui);
    let binding_of = |gateway: &CommandGateway| {
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .bodies
            .iter()
            .find(|body| body.id == prop)
            .unwrap()
            .asset
    };
    let rebind = |binding: Option<crate::AssetBinding>| Operation::SetBody3D {
        body_id: prop,
        name: None,
        half_extents: None,
        center: None,
        dynamic: None,
        asset: Some(binding),
        rotation_xyzw: None,
        scale: None,
        shape: None,
        active: None,
        tags: None,
        mover: None,
        material: None,
        mass_kg: None,
        restitution: None,
        friction: None,
    };
    assert_eq!(binding_of(&gateway), None);

    // Bind to the triangle's root node: schema 5 → 6, revision 1.
    let receipt = gateway
        .apply(
            gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(7300),
            &[rebind(Some(crate::AssetBinding {
                asset_id: triangle,
                node: 0,
            }))],
        )
        .unwrap();
    assert_eq!(receipt.revision_after, 1);
    assert_eq!(gateway.scene().schema_version, crate::SCENE_SCHEMA_VERSION);
    assert_eq!(
        binding_of(&gateway),
        Some(crate::AssetBinding {
            asset_id: triangle,
            node: 0
        })
    );
    assert!(gateway.scene().validate(gateway.manifest()).is_ok());

    // Rebind to the twin container together with a name and size edit;
    // the second operation's absent `asset` keeps what the first set.
    let receipt = gateway
        .apply(
            gui,
            session,
            scene_id,
            1,
            Uuid::from_u128(7301),
            &[
                Operation::SetBody3D {
                    body_id: prop,
                    name: Some("Signpost".into()),
                    half_extents: None,
                    center: None,
                    dynamic: None,
                    asset: Some(Some(crate::AssetBinding {
                        asset_id: twin,
                        node: 0,
                    })),
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                    active: None,
                    tags: None,
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
                Operation::SetBody3D {
                    body_id: prop,
                    name: None,
                    half_extents: Some([0.25, 0.25, 0.25]),
                    center: None,
                    dynamic: None,
                    asset: None,
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                    active: None,
                    tags: None,
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(receipt.revision_after, 2);
    fn body(gateway: &CommandGateway, prop: Uuid) -> &crate::Body3DDocument {
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .bodies
            .iter()
            .find(|body| body.id == prop)
            .unwrap()
    }
    assert_eq!(body(&gateway, prop).asset.unwrap().asset_id, twin);
    assert_eq!(body(&gateway, prop).name, "Signpost");
    assert_eq!(body(&gateway, prop).half_extents, [0.25, 0.25, 0.25]);

    // An asset the manifest does not declare, a nil id, and a declared
    // asset's node that the imported model does not have are refused
    // with the revision and the binding untouched.
    for (id, key, binding) in [
        (
            Uuid::from_u128(7302),
            2,
            crate::AssetBinding {
                asset_id: Uuid::from_u128(999),
                node: 0,
            },
        ),
        (
            Uuid::from_u128(7303),
            2,
            crate::AssetBinding {
                asset_id: Uuid::from_u128(0),
                node: 0,
            },
        ),
        (
            Uuid::from_u128(7307),
            2,
            crate::AssetBinding {
                asset_id: triangle,
                node: 7,
            },
        ),
    ] {
        let operations = [rebind(Some(binding))];
        assert_eq!(
            gateway.apply(gui, session, scene_id, key, id, &operations),
            Err(GatewayError::Validation),
            "{binding:?}"
        );
        assert_eq!(gateway.revision(), 2);
        assert_eq!(body(&gateway, prop).asset.unwrap().asset_id, twin);
    }
    // A declared asset that is not a glTF is refused by the scene
    // validator: the sprite project's manifest declares a PNG only.
    let png_manifest = ProjectManifest::parse(include_bytes!(
        "../../../../samples/sprite-project/luxury.project.json"
    ))
    .unwrap();
    let png = png_manifest.assets[0].id;
    let bound = gateway.scene().clone();
    let mut png_gateway = gateway_of(png_manifest, bound, Vec::new());
    assert_eq!(
        png_gateway.apply(
            gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(7304),
            &[rebind(Some(crate::AssetBinding {
                asset_id: png,
                node: 0,
            }))],
        ),
        Err(GatewayError::Validation),
        "a PNG is not a mesh"
    );
    assert_eq!(png_gateway.revision(), 0);

    // Null unbinds; the document keeps schema 6 (its version is never
    // lowered) and validates.
    let receipt = gateway
        .apply(
            gui,
            session,
            scene_id,
            2,
            Uuid::from_u128(7305),
            &[rebind(None)],
        )
        .unwrap();
    assert_eq!(receipt.revision_after, 3);
    assert_eq!(binding_of(&gateway), None);
    assert_eq!(gateway.scene().schema_version, crate::SCENE_SCHEMA_VERSION);
    assert!(gateway.scene().validate(gateway.manifest()).is_ok());
    // Undo restores the binding, byte for byte.
    let unbound = scene_json(&gateway);
    gateway
        .undo(
            gui,
            session,
            scene_id,
            3,
            Uuid::from_u128(7306),
            receipt.undo_id,
        )
        .unwrap();
    assert_ne!(scene_json(&gateway), unbound);
    assert_eq!(body(&gateway, prop).asset.unwrap().asset_id, twin);
}

#[test]
fn scene3d_writes_follow_mcp_grants_and_replay() {
    // A schema-4 document with no 2D content opens the 3D block and is
    // written at schema 5, the version that defines `scene3d`.
    let mut loaded = loaded();
    loaded.scene.entities.clear();
    loaded.scene.gameplay = None;
    loaded.scene.schema_version = 4;
    // The same exchange over the real sprite-project documents the MCP
    // tests use: an asset-bearing manifest and a schema-4 scene.
    let sprite_manifest = ProjectManifest::parse(include_bytes!(
        "../../../../samples/sprite-project/luxury.project.json"
    ))
    .unwrap();
    let mut sprite_scene = Scene::parse(
        include_bytes!("../../../../samples/sprite-project/main.scene.json"),
        &sprite_manifest,
    )
    .unwrap();
    sprite_scene.entities.clear();
    sprite_scene.gameplay = None;
    let sprite_scene = Scene::parse(
        &sprite_scene.to_json(&sprite_manifest).unwrap(),
        &sprite_manifest,
    )
    .unwrap();
    let sprite_scene_id = sprite_scene.id;
    let mut sprite = CommandGateway::in_memory(
        LoadedProject {
            manifest: sprite_manifest,
            scene: sprite_scene,
            models: Vec::new(),
            audio: Vec::new(),
        },
        Uuid::from_u128(900),
    );
    let sprite_result = sprite.apply(
        Actor::Gui,
        Uuid::from_u128(900),
        sprite_scene_id,
        0,
        Uuid::from_u128(7098),
        &[
            Operation::SetScene3D {
                character: Some(Uuid::from_u128(1)),
                speed: Some(4.0),
                gravity: Some(9.81),
                camera: None,
                light: None,
                air_density: None,
            },
            Operation::CreateBody3D(Body3DInput {
                body_id: Uuid::from_u128(1),
                name: "Player".into(),
                half_extents: [0.5, 1.0, 0.5],
                center: [0.0, 1.0, 0.0],
                asset: None,
                dynamic: true,
                rotation_xyzw: crate::default_identity_quat(),
                scale: crate::default_unit_scale(),
                shape: crate::ColliderShape3D::Box,
                active: true,
                tags: Vec::new(),
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }),
        ],
    );
    assert_eq!(
        sprite_result.as_ref().map(|r| r.revision_after),
        Ok(1),
        "sprite-project open: {sprite_result:?}"
    );
    let mut gateway = CommandGateway::in_memory(loaded, Uuid::from_u128(900));
    let receipt = gateway
        .apply(
            Actor::Gui,
            Uuid::from_u128(900),
            Uuid::from_u128(101),
            0,
            Uuid::from_u128(7099),
            &[
                Operation::SetScene3D {
                    character: Some(Uuid::from_u128(1)),
                    speed: Some(4.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: Uuid::from_u128(1),
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    asset: None,
                    dynamic: true,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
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
        .unwrap_or_else(|error| panic!("open 3D on schema 4: {error:?}"));
    assert_eq!(receipt.revision_after, 1);
    assert_eq!(gateway.scene().schema_version, crate::SCENE_SCHEMA_VERSION);
    assert!(gateway.scene().validate(gateway.manifest()).is_ok());
    let (mut gateway, session, scene) = gateway_blank();
    let mcp = Actor::Mcp;
    let player = Uuid::from_u128(1);
    let wall = Uuid::from_u128(4);
    let open = [
        Operation::SetScene3D {
            character: Some(player),
            speed: Some(4.0),
            gravity: Some(9.81),
            camera: None,
            light: None,
            air_density: None,
        },
        Operation::CreateBody3D(Body3DInput {
            body_id: player,
            name: "Player".into(),
            half_extents: [0.5, 1.0, 0.5],
            center: [0.0, 1.0, 0.0],
            asset: None,
            dynamic: true,
            rotation_xyzw: crate::default_identity_quat(),
            scale: crate::default_unit_scale(),
            shape: crate::ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }),
        Operation::CreateBody3D(Body3DInput {
            body_id: wall,
            name: "Wall".into(),
            half_extents: [0.5, 2.0, 10.0],
            center: [8.0, 2.0, 0.0],
            asset: None,
            dynamic: false,
            rotation_xyzw: crate::default_identity_quat(),
            scale: crate::default_unit_scale(),
            shape: crate::ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }),
    ];
    // No SceneWrite grant: refused before anything else.
    assert_eq!(
        gateway.apply(mcp, session, scene, 0, Uuid::from_u128(7101), &open),
        Err(GatewayError::PermissionDenied)
    );
    assert_eq!(gateway.revision(), 0);
    gateway.grant(Grant::SceneWrite);
    let receipt = gateway
        .apply(mcp, session, scene, 0, Uuid::from_u128(7102), &open)
        .unwrap();
    assert_eq!(receipt.revision_after, 1);
    let after_open = scene_json(&gateway);
    // Replay with the same key and payload returns the same receipt.
    assert_eq!(
        gateway
            .apply(mcp, session, scene, 0, Uuid::from_u128(7102), &open)
            .unwrap(),
        receipt
    );
    assert_eq!(scene_json(&gateway), after_open);
    // The same key with a different payload is a conflict, not a write.
    assert_eq!(
        gateway.apply(
            mcp,
            session,
            scene,
            1,
            Uuid::from_u128(7102),
            &[Operation::SetScene3D {
                character: None,
                speed: Some(9.0),
                gravity: None,
                camera: None,
                light: None,
                air_density: None,
            }],
        ),
        Err(GatewayError::IdempotencyConflict)
    );
    assert_eq!(scene_json(&gateway), after_open);
    // Deleting a 3D body needs the delete grant, exactly like 2D entities.
    assert_eq!(
        gateway.apply(
            mcp,
            session,
            scene,
            1,
            Uuid::from_u128(7103),
            &[Operation::DeleteBody3D { body_id: wall }],
        ),
        Err(GatewayError::PermissionDenied)
    );
    gateway.grant(Grant::SceneDelete);
    let receipt = gateway
        .apply(
            mcp,
            session,
            scene,
            1,
            Uuid::from_u128(7104),
            &[Operation::DeleteBody3D { body_id: wall }],
        )
        .unwrap();
    assert_eq!(receipt.affected_ids, vec![wall]);
    assert_eq!(gateway.scene().scene3d.as_ref().unwrap().bodies.len(), 1);
    // An MCP actor undoes its own entry; the block comes back whole.
    gateway
        .undo(
            mcp,
            session,
            scene,
            2,
            Uuid::from_u128(7105),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(gateway.scene().scene3d.as_ref().unwrap().bodies.len(), 2);
}
#[test]
fn apply_batch_and_undo_restore_content_and_ids() {
    let (mut gateway, session, scene) = gateway();
    let key = Uuid::from_u128(1000);
    let receipt = gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            key,
            &[
                create(2, "Child", Some(Uuid::from_u128(1))),
                Operation::Rename {
                    entity_id: Uuid::from_u128(1),
                    name: "Player".to_owned(),
                },
            ],
        )
        .unwrap();
    assert_eq!(receipt.revision_before, 0);
    assert_eq!(receipt.revision_after, 1);
    assert_eq!(gateway.revision(), 1);
    assert!(gateway.dirty());
    assert_eq!(gateway.scene().entities.len(), 2);
    assert_eq!(gateway.scene().entities[0].name, "Player");

    let undo = gateway
        .undo(
            Actor::Gui,
            session,
            scene,
            1,
            Uuid::from_u128(1001),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(undo.revision_after, 2);
    assert_eq!(gateway.scene().entities.len(), 1);
    assert_eq!(gateway.scene().entities[0].name, "Root");

    let redo = gateway.redo(Actor::Gui, session, scene, 2).unwrap();
    assert_eq!(redo.revision_after, 3);
    assert_eq!(gateway.scene().entities.len(), 2);
}

#[test]
fn mixed_batch_restores_painter_order_and_never_reuses_a_deleted_id() {
    let (mut gateway, session, scene) = gateway();
    let gui = Actor::Gui;
    let delete = |id| Operation::Delete {
        entity_id: Uuid::from_u128(id),
    };
    let json = |g: &CommandGateway| g.scene().to_json(g.manifest()).unwrap();
    gateway
        .apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(6000),
            &[
                create(2, "First", None),
                create(3, "Middle", None),
                create(4, "Last", None),
            ],
        )
        .unwrap();
    let before = json(&gateway);
    let key = Uuid::from_u128(6001);
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            1,
            key,
            &[delete(2), create(2, "Reused", None),]
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(json(&gateway), before);
    assert_eq!(gateway.revision(), 1);
    assert_eq!(gateway.undo_depth(), 1);

    let receipt = gateway
        .apply(
            gui,
            session,
            scene,
            1,
            key,
            &[
                delete(4),
                delete(2),
                create(5, "Transient", None),
                delete(5),
                create(6, "New", None),
            ],
        )
        .unwrap();
    let after = json(&gateway);
    gateway
        .undo(
            gui,
            session,
            scene,
            2,
            Uuid::from_u128(6002),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(json(&gateway), before);
    assert_eq!(
        gateway.apply(
            gui,
            session,
            scene,
            3,
            Uuid::from_u128(6003),
            &[create(5, "Reused transient", None),]
        ),
        Err(GatewayError::Validation)
    );
    gateway.redo(gui, session, scene, 3).unwrap();
    assert_eq!(json(&gateway), after);
}

#[test]
fn receipt_keys_are_scoped_and_delete_replays_require_current_grants() {
    let (mut gateway, session, scene) = gateway();
    let mcp = Actor::Mcp;
    gateway.grant(Grant::SceneWrite);
    gateway.grant(Grant::SceneDelete);
    let key = Uuid::from_u128(6100);
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            key,
            &[create(2, "Gui", None)],
        )
        .unwrap();
    let created = gateway
        .apply(mcp, session, scene, 1, key, &[create(3, "MCP", None)])
        .unwrap();
    let undone = gateway
        .undo(mcp, session, scene, 2, key, created.undo_id)
        .unwrap();
    let delete = [Operation::Delete {
        entity_id: Uuid::from_u128(2),
    }];
    let delete_key = Uuid::from_u128(6101);
    let deleted = gateway
        .apply(mcp, session, scene, 3, delete_key, &delete)
        .unwrap();
    gateway.revoke(Grant::SceneDelete);
    assert_eq!(
        gateway.apply(mcp, session, scene, 3, delete_key, &delete),
        Err(GatewayError::PermissionDenied)
    );
    assert_eq!(
        gateway.undo(mcp, session, scene, 2, key, created.undo_id),
        Err(GatewayError::PermissionDenied)
    );
    assert_eq!(gateway.revision(), 4);
    gateway.grant(Grant::SceneDelete);
    assert_eq!(
        gateway
            .apply(mcp, session, scene, 3, delete_key, &delete)
            .unwrap(),
        deleted
    );
    assert_eq!(
        gateway
            .undo(mcp, session, scene, 2, key, created.undo_id)
            .unwrap(),
        undone
    );
    assert_eq!(gateway.revision(), 4);
}

#[test]
fn play_blocks_new_commands_but_not_receipt_replay() {
    let (mut gateway, session, scene) = gateway();
    let key = Uuid::from_u128(6200);
    let applied = gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            key,
            &[create(2, "Before play", None)],
        )
        .unwrap();
    gateway.set_play_active(true);
    assert_eq!(
        gateway.apply(
            Actor::Gui,
            session,
            scene,
            1,
            Uuid::from_u128(6201),
            &[create(3, "Blocked", None)]
        ),
        Err(GatewayError::PlayActive)
    );
    // The lost response can be reconciled without a second commit or leaving play.
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                0,
                key,
                &[create(2, "Before play", None)]
            )
            .unwrap(),
        applied
    );
    assert_eq!(gateway.revision(), 1);
    assert_eq!(gateway.undo_depth(), 1);
}

#[cfg(windows)]
#[test]
fn save_undo_redo_dirty_tracks_content_not_revision() {
    let root = std::env::temp_dir().join(format!(
        "luxury-gateway-dirty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json", "checker.png"] {
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples/sprite-project")
                .join(name),
            root.join(name),
        )
        .unwrap();
    }
    let session = Uuid::from_u128(6300);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene = gateway.scene_id();
    let original = gateway.scene().to_json(gateway.manifest()).unwrap();
    let entity = gateway.scene().entities[0].id;
    let applied = gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(6301),
            &[Operation::Rename {
                entity_id: entity,
                name: "Edited".to_owned(),
            }],
        )
        .unwrap();
    assert!(gateway.dirty());
    let saved = gateway
        .save(Actor::Gui, session, scene, 1, Uuid::from_u128(6302))
        .unwrap();
    assert!(!gateway.dirty());
    gateway
        .undo(
            Actor::Gui,
            session,
            scene,
            1,
            Uuid::from_u128(6303),
            applied.undo_id,
        )
        .unwrap();
    assert!(gateway.dirty());
    assert_eq!(
        gateway.scene().to_json(gateway.manifest()).unwrap(),
        original
    );
    gateway.redo(Actor::Gui, session, scene, 2).unwrap();
    assert!(
        !gateway.dirty(),
        "restoring the saved content clears dirty even at a new revision"
    );
    let replay = gateway
        .save(Actor::Gui, session, scene, 1, Uuid::from_u128(6302))
        .unwrap();
    assert_eq!(
        saved, replay,
        "a receipt stays bound to its original revision"
    );
    assert_eq!(gateway.persisted_revision(), 1);
}

#[test]
fn invalid_operation_in_batch_leaves_no_effect() {
    let (mut gateway, session, scene) = gateway();
    let before = gateway.scene().to_json(gateway.manifest()).unwrap();
    let result = gateway.apply(
        Actor::Gui,
        session,
        scene,
        0,
        Uuid::from_u128(1002),
        &[
            create(2, "Ok", None),
            Operation::Delete {
                entity_id: Uuid::from_u128(999),
            },
        ],
    );
    assert_eq!(result.unwrap_err(), GatewayError::NotFound);
    assert_eq!(gateway.revision(), 0);
    assert_eq!(gateway.undo_depth(), 0);
    assert_eq!(gateway.scene().to_json(gateway.manifest()).unwrap(), before);
    // A failed key can be retried with a corrected batch.
    assert!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                0,
                Uuid::from_u128(1002),
                &[create(2, "Ok", None)],
            )
            .is_ok()
    );
}

#[test]
fn revision_conflict_no_change_and_exhaustion() {
    let (mut gateway, session, scene) = gateway();
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                7,
                Uuid::from_u128(1003),
                &[create(2, "Child", None)],
            )
            .unwrap_err(),
        GatewayError::RevisionConflict
    );
    let receipt = gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(1004),
            &[create(2, "Child", None)],
        )
        .unwrap();
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                1,
                Uuid::from_u128(1005),
                &[Operation::Rename {
                    entity_id: Uuid::from_u128(2),
                    name: "Child".to_owned(),
                }],
            )
            .unwrap_err(),
        GatewayError::NoChange
    );
    gateway.revision = u64::MAX;
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                u64::MAX,
                Uuid::from_u128(1006),
                &[create(3, "Another", None)],
            )
            .unwrap_err(),
        GatewayError::RevisionExhausted
    );
    assert_eq!(gateway.revision(), u64::MAX);
    assert_eq!(receipt.revision_after, 1);
}

#[test]
fn idempotency_replays_receipt_and_rejects_payload_change() {
    let (mut gateway, session, scene) = gateway();
    let key = Uuid::from_u128(2000);
    let ops = [create(2, "Child", None)];
    let first = gateway
        .apply(Actor::Gui, session, scene, 0, key, &ops)
        .unwrap();
    let replayed = gateway
        .apply(Actor::Gui, session, scene, 0, key, &ops)
        .unwrap();
    assert_eq!(first, replayed);
    assert_eq!(gateway.revision(), 1);
    assert_eq!(gateway.undo_depth(), 1);
    let changed = [create(3, "Other", None)];
    assert_eq!(
        gateway
            .apply(Actor::Gui, session, scene, 0, key, &changed)
            .unwrap_err(),
        GatewayError::IdempotencyConflict
    );
}

#[test]
fn undo_rules_reject_foreign_and_non_top_entries() {
    let (mut gateway, session, scene) = gateway();
    gateway.grant(Grant::SceneWrite);
    let first = gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(3000),
            &[create(2, "A", None)],
        )
        .unwrap();
    let second = gateway
        .apply(
            Actor::Mcp,
            session,
            scene,
            1,
            Uuid::from_u128(3001),
            &[create(3, "B", None)],
        )
        .unwrap();
    assert_eq!(
        gateway
            .undo(
                Actor::Mcp,
                session,
                scene,
                2,
                Uuid::from_u128(3002),
                first.undo_id,
            )
            .unwrap_err(),
        GatewayError::UndoNotAllowed
    );
    assert_eq!(
        gateway
            .undo(
                Actor::Gui,
                session,
                scene,
                2,
                Uuid::from_u128(3003),
                Uuid::from_u128(7777),
            )
            .unwrap_err(),
        GatewayError::UndoExpired
    );
    assert!(
        gateway
            .undo(
                Actor::Gui,
                session,
                scene,
                2,
                Uuid::from_u128(3004),
                second.undo_id,
            )
            .is_ok()
    );
}

#[test]
fn grants_play_state_tombstones_and_leaf_delete() {
    let (mut gateway, session, scene) = gateway();
    gateway.grant(Grant::SceneWrite);
    gateway
        .apply(
            Actor::Mcp,
            session,
            scene,
            0,
            Uuid::from_u128(4000),
            &[create(2, "Child", Some(Uuid::from_u128(1)))],
        )
        .unwrap();
    assert_eq!(
        gateway
            .apply(
                Actor::Mcp,
                session,
                scene,
                1,
                Uuid::from_u128(4001),
                &[Operation::Delete {
                    entity_id: Uuid::from_u128(2),
                }],
            )
            .unwrap_err(),
        GatewayError::PermissionDenied
    );
    gateway.grant(Grant::SceneDelete);
    assert_eq!(
        gateway
            .apply(
                Actor::Mcp,
                session,
                scene,
                1,
                Uuid::from_u128(4002),
                &[Operation::Delete {
                    entity_id: Uuid::from_u128(1),
                }],
            )
            .unwrap_err(),
        GatewayError::Validation
    );
    let deleted = gateway
        .apply(
            Actor::Mcp,
            session,
            scene,
            1,
            Uuid::from_u128(4003),
            &[Operation::Delete {
                entity_id: Uuid::from_u128(2),
            }],
        )
        .unwrap();
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                2,
                Uuid::from_u128(4004),
                &[create(2, "Reused", None)],
            )
            .unwrap_err(),
        GatewayError::Validation
    );
    gateway.set_play_active(true);
    assert_eq!(
        gateway
            .apply(
                Actor::Gui,
                session,
                scene,
                2,
                Uuid::from_u128(4005),
                &[create(3, "DuringPlay", None)],
            )
            .unwrap_err(),
        GatewayError::PlayActive
    );
    gateway.set_play_active(false);
    assert!(
        gateway
            .undo(
                Actor::Mcp,
                session,
                scene,
                2,
                Uuid::from_u128(4006),
                deleted.undo_id,
            )
            .is_ok()
    );
    assert_eq!(gateway.scene().entities.len(), 2);
}

#[test]
fn set_body3d_edits_rotation_scale_and_shape_atomically() {
    let (mut gateway, session, scene) = gateway_blank();
    let gui = Actor::Gui;
    let player = Uuid::from_u128(10);
    let prop = Uuid::from_u128(11);
    gateway
        .apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(9001),
            &[
                Operation::SetScene3D {
                    character: Some(player),
                    speed: Some(5.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: player,
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    dynamic: true,
                    asset: None,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Capsule,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateBody3D(Body3DInput {
                    body_id: prop,
                    name: "Ramp".into(),
                    half_extents: [2.0, 0.25, 4.0],
                    center: [0.0, 0.5, 4.0],
                    dynamic: false,
                    asset: None,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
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

    let half_angle = 15.0_f32.to_radians() * 0.5;
    let rot = [half_angle.sin(), 0.0, 0.0, half_angle.cos()];
    let receipt = gateway
        .apply(
            gui,
            session,
            scene,
            1,
            Uuid::from_u128(9002),
            &[Operation::SetBody3D {
                body_id: prop,
                name: None,
                half_extents: None,
                center: None,
                dynamic: None,
                asset: None,
                rotation_xyzw: Some(rot),
                scale: Some([1.5, 1.0, 2.0]),
                shape: Some(crate::ColliderShape3D::Sphere),
                active: None,
                tags: None,
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }],
        )
        .unwrap();
    let updated = gateway
        .scene()
        .scene3d
        .as_ref()
        .unwrap()
        .bodies
        .iter()
        .find(|b| b.id == prop)
        .unwrap();
    assert_eq!(updated.rotation_xyzw, rot);
    assert_eq!(updated.scale, [1.5, 1.0, 2.0]);
    assert_eq!(updated.shape, crate::ColliderShape3D::Sphere);

    // Undo restores original identity rotation, unit scale, and Box shape.
    gateway
        .undo(
            gui,
            session,
            scene,
            2,
            Uuid::from_u128(9003),
            receipt.undo_id,
        )
        .unwrap();
    let reverted = gateway
        .scene()
        .scene3d
        .as_ref()
        .unwrap()
        .bodies
        .iter()
        .find(|b| b.id == prop)
        .unwrap();
    assert_eq!(reverted.rotation_xyzw, crate::default_identity_quat());
    assert_eq!(reverted.scale, crate::default_unit_scale());
    assert_eq!(reverted.shape, crate::ColliderShape3D::Box);
}

#[test]
fn set_body3d_and_trigger3d_edit_schema8_gameplay_fields_atomically() {
    let (mut gateway, session, scene) = gateway_blank();
    let gui = Actor::Gui;
    let player = Uuid::from_u128(1);
    let elevator = Uuid::from_u128(2);
    let switch = Uuid::from_u128(3);

    gateway
        .apply(
            gui,
            session,
            scene,
            0,
            Uuid::from_u128(9101),
            &[
                Operation::SetScene3D {
                    character: Some(player),
                    speed: Some(5.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: player,
                    name: "Player".into(),
                    half_extents: [0.5, 1.0, 0.5],
                    center: [0.0, 1.0, 0.0],
                    dynamic: true,
                    asset: None,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Capsule,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateBody3D(Body3DInput {
                    body_id: elevator,
                    name: "Elevator".into(),
                    half_extents: [2.0, 0.25, 2.0],
                    center: [0.0, 0.5, 4.0],
                    dynamic: false,
                    asset: None,
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    shape: crate::ColliderShape3D::Box,
                    active: true,
                    tags: vec!["lift".into()],
                    mover: Some(crate::Mover3DDocument::Linear {
                        delta: [0.0, 3.0, 0.0],
                        speed: 1.5,
                        ping_pong: true,
                    }),
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
                Operation::CreateTrigger3D(Trigger3DInput {
                    trigger_id: switch,
                    name: "Switch".into(),
                    kind: TriggerKind::Interactive,
                    half_extents: [1.0, 1.0, 1.0],
                    center: [0.0, 1.0, 2.0],
                    tags: vec!["use".into()],
                    action: Some(crate::TriggerActionDocument::TriggerMover {
                        target_body: elevator,
                    }),
                }),
            ],
        )
        .unwrap();

    let body = gateway
        .scene()
        .scene3d
        .as_ref()
        .unwrap()
        .bodies
        .iter()
        .find(|b| b.id == elevator)
        .unwrap();
    assert_eq!(body.tags, vec!["lift"]);
    assert!(body.mover.is_some());
    assert_eq!(gateway.scene().schema_version, crate::SCENE_SCHEMA_VERSION);
}

#[test]
fn set_terrain3d_applies_undoes_redoes_and_saves_atomically() {
    let (mut gateway, session, scene_id) = gateway_blank();
    let gui = Actor::Gui;
    let hero = Uuid::from_u128(0x9001);
    let terrain_id = Uuid::from_u128(0x9002);
    gateway
        .apply(
            gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(0x9100),
            &[
                Operation::SetScene3D {
                    character: Some(hero),
                    speed: Some(5.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: hero,
                    name: "Hero".into(),
                    dynamic: true,
                    shape: crate::ColliderShape3D::Capsule,
                    active: true,
                    half_extents: [0.4, 0.9, 0.4],
                    center: [0.0, 2.0, 0.0],
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    tags: Vec::new(),
                    mover: None,
                    asset: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
            ],
        )
        .unwrap();

    let terrain = crate::TerrainDocument {
        id: terrain_id,
        name: "Valley".into(),
        origin: [-16.0, 0.0, -16.0],
        grid_width: 8,
        grid_depth: 8,
        cell_size_m: 4.0,
        height_scale_m: 16.0,
        heights_u16: vec![1024; 64],
        splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 64],
        hole_mask: Vec::new(),
        layers: vec![crate::TerrainLayerMaterial {
            name: "Grass".into(),
            albedo: [0.22, 0.45, 0.18],
            roughness: 0.85,
            metallic: 0.0,
            uv_scale: 0.25,
            height_contrast: 2.5,
            slope_rock_weight: 0.0,
        }],
    };

    let receipt = gateway
        .apply(
            gui,
            session,
            scene_id,
            gateway.revision(),
            Uuid::from_u128(0x9101),
            &[Operation::SetTerrain3D(Some(Box::new(terrain.clone())))],
        )
        .unwrap();
    assert_eq!(
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .terrain
            .as_ref()
            .map(|t| t.id),
        Some(terrain_id)
    );
    assert_eq!(gateway.scene().schema_version, crate::SCENE_SCHEMA_VERSION);

    gateway
        .undo(
            gui,
            session,
            scene_id,
            gateway.revision(),
            Uuid::from_u128(0x9102),
            receipt.undo_id,
        )
        .unwrap();
    assert!(gateway.scene().scene3d.as_ref().unwrap().terrain.is_none());
    gateway
        .redo(gui, session, scene_id, gateway.revision())
        .unwrap();
    assert_eq!(
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .terrain
            .as_ref()
            .map(|t| t.heights_u16[0]),
        Some(1024)
    );

    let json = gateway.scene().to_json(gateway.manifest()).unwrap();
    let roundtrip = Scene::parse(&json, gateway.manifest()).unwrap();
    assert_eq!(
        roundtrip.scene3d.as_ref().unwrap().terrain.as_ref(),
        Some(&terrain)
    );
}

#[test]
fn set_terrain3d_undo_bytes_respects_max_undo_bytes_budget() {
    let (mut gateway, session, scene_id) = gateway_blank();
    let gui = Actor::Gui;
    let hero = Uuid::from_u128(0x9201);
    gateway
        .apply(
            gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(0x9300),
            &[
                Operation::SetScene3D {
                    character: Some(hero),
                    speed: Some(5.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                Operation::CreateBody3D(Body3DInput {
                    body_id: hero,
                    name: "Hero".into(),
                    dynamic: true,
                    shape: crate::ColliderShape3D::Capsule,
                    active: true,
                    half_extents: [0.4, 0.9, 0.4],
                    center: [0.0, 2.0, 0.0],
                    rotation_xyzw: crate::default_identity_quat(),
                    scale: crate::default_unit_scale(),
                    tags: Vec::new(),
                    mover: None,
                    asset: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
            ],
        )
        .unwrap();

    // 257x257 terrain: heights (132 KiB) + splats (528 KiB) => ~1.3 MiB per undo+forward entry.
    let count = 257usize * 257;
    for i in 0..20u16 {
        let terrain = crate::TerrainDocument {
            id: Uuid::from_u128(0x9400 + u128::from(i)),
            name: format!("Chunk_{i}"),
            origin: [-256.0, 0.0, -256.0],
            grid_width: 257,
            grid_depth: 257,
            cell_size_m: 2.0,
            height_scale_m: 64.0,
            heights_u16: vec![i; count],
            splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; count],
            hole_mask: Vec::new(),
            layers: vec![crate::TerrainLayerMaterial {
                name: "Grass".into(),
                albedo: [0.22, 0.45, 0.18],
                roughness: 0.85,
                metallic: 0.0,
                uv_scale: 0.25,
                height_contrast: 2.5,
                slope_rock_weight: 0.0,
            }],
        };
        gateway
            .apply(
                gui,
                session,
                scene_id,
                gateway.revision(),
                Uuid::from_u128(0x9500 + u128::from(i)),
                &[Operation::SetTerrain3D(Some(Box::new(terrain)))],
            )
            .unwrap();
    }
    assert!(
        gateway.undo_depth() < 16,
        "large SetTerrain3D undo entries must be evicted under MAX_UNDO_BYTES, depth={}",
        gateway.undo_depth()
    );
    assert!(gateway.undo_depth() >= 1);
}

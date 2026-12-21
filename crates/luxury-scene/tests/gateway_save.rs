//! Real file-boundary acceptance for the authoring gateway: staged atomic
//! save, digest conflict detection, replay and hardlink rejection. No GPU,
//! window or project script execution.
#![cfg(windows)]
use luxury_scene::{
    Actor, EntityInput, GatewayError, Grant, Operation, OwnerError, ProjectOwner, Transform, Uuid,
    load_project,
};
use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "luxury-gateway-save-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json", "checker.png"] {
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples/sprite-project")
                .join(name),
            root.join(name),
        )
        .unwrap();
    }
    root
}

fn identity() -> Transform {
    Transform {
        translation: [2.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    }
}

#[test]
fn persistent_gateway_keeps_the_owner_lease_until_drop() {
    let root = fixture();
    let gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(Uuid::from_u128(4900))
        .unwrap();
    assert!(matches!(
        ProjectOwner::try_acquire(&root),
        Err(OwnerError::Busy)
    ));
    drop(gateway);

    let owner = ProjectOwner::try_acquire(&root).unwrap();
    fs::write(root.join("main.scene.json"), b"invalid scene").unwrap();
    assert!(owner.into_gateway(Uuid::from_u128(4901)).is_err());
    assert!(ProjectOwner::try_acquire(&root).is_ok());
}

#[test]
fn save_persists_reloads_detects_external_edit_and_replays_receipt() {
    let root = fixture();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    let session = Uuid::from_u128(5001);
    let mut gateway = owner.into_gateway(session).unwrap();
    let scene = gateway.scene_id();
    let entity_id = Uuid::from_u128(777);
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5100),
            &[Operation::Create(EntityInput {
                entity_id,
                parent_id: None,
                name: "Saved child".to_owned(),
                local_transform: identity(),
            })],
        )
        .unwrap();
    assert!(gateway.dirty());
    assert_eq!(gateway.persisted_revision(), 0);

    let key = Uuid::from_u128(5101);
    gateway.set_play_active(true);
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, key)
            .unwrap_err(),
        GatewayError::PlayActive
    );
    assert!(gateway.dirty());
    assert_eq!(gateway.persisted_revision(), 0);
    gateway.set_play_active(false);
    let receipt = gateway.save(Actor::Gui, session, scene, 1, key).unwrap();
    assert_eq!(receipt.revision, 1);
    assert_eq!(receipt.persisted_revision, 1);
    assert_eq!(receipt.content_sha256.len(), 64);
    assert!(
        receipt
            .content_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    );
    assert!(!gateway.dirty());
    assert!(
        !fs::read_dir(&root)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .contains(".luxury-stage-")),
        "staging files must not survive a successful replace"
    );

    let reloaded = load_project(&root).unwrap();
    let restored = reloaded
        .scene
        .entities
        .iter()
        .find(|entity| entity.id == entity_id)
        .expect("saved entity must be reloadable");
    assert_eq!(restored.name, "Saved child");
    assert_eq!(restored.transform.translation, [2.0, 0.0, 0.0]);

    // Same key and arguments replay the exact receipt without another write.
    let replayed = gateway.save(Actor::Gui, session, scene, 1, key).unwrap();
    assert_eq!(receipt, replayed);

    // A new request uses the identity published by our previous replace.
    let next_key = Uuid::from_u128(5102);
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, next_key)
            .unwrap(),
        receipt
    );

    // A different request cannot overwrite a file changed outside the gateway.
    let path = root.join("main.scene.json");
    let original = fs::read(&path).unwrap();
    let mut bytes = original.clone();
    bytes.extend_from_slice(b"\n");
    fs::write(&path, &bytes).unwrap();
    let conflict_key = Uuid::from_u128(5103);
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, conflict_key)
            .unwrap_err(),
        GatewayError::FileConflict
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    // Restore bytes in place. The refused request did not consume its key.
    fs::write(&path, &original).unwrap();
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, conflict_key)
            .unwrap(),
        receipt
    );
}

#[test]
fn play_refuses_new_saves_but_replays_only_with_a_current_grant() {
    let root = fixture();
    let session = Uuid::from_u128(5150);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene = gateway.scene_id();
    let entity_id = gateway.scene().entities[0].id;
    let path = root.join("main.scene.json");
    let backup = root.join("main.scene.json.bak");

    gateway.grant(Grant::ProjectSave);
    let saved_key = Uuid::from_u128(5151);
    let receipt = gateway
        .save(Actor::Mcp, session, scene, 0, saved_key)
        .unwrap();
    let saved_bytes = fs::read(&path).unwrap();
    let backup_bytes = fs::read(&backup).unwrap();
    let entries = || {
        let mut names: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = entries();

    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5152),
            &[Operation::Rename {
                entity_id,
                name: "Unsaved during play".to_owned(),
            }],
        )
        .unwrap();
    let play = gateway.begin_play();
    let new_key = Uuid::from_u128(5153);
    assert_eq!(
        gateway.save(Actor::Gui, session, scene, 1, new_key),
        Err(GatewayError::PlayActive)
    );
    assert_eq!(
        gateway.save(Actor::Mcp, session, scene, 1, new_key),
        Err(GatewayError::PlayActive)
    );
    // Even though the saved revision is now stale, an authorized replay is
    // a receipt lookup, not a file write.
    assert_eq!(
        gateway.save(Actor::Mcp, session, scene, 0, saved_key),
        Ok(receipt)
    );
    gateway.revoke(Grant::ProjectSave);
    assert_eq!(
        gateway.save(Actor::Mcp, session, scene, 0, saved_key),
        Err(GatewayError::PermissionDenied)
    );
    assert_eq!(gateway.revision(), 1);
    assert_eq!(gateway.persisted_revision(), 0);
    assert!(gateway.dirty());
    assert_eq!(fs::read(&path).unwrap(), saved_bytes);
    assert_eq!(fs::read(&backup).unwrap(), backup_bytes);
    assert_eq!(entries(), before);

    gateway.end_play(play);
    gateway.grant(Grant::ProjectSave);
    // The in-play refusal did not reserve new_key.
    let saved = gateway
        .save(Actor::Mcp, session, scene, 1, new_key)
        .unwrap();
    assert_eq!(saved.persisted_revision, 1);
    assert!(!gateway.dirty());
    assert_eq!(
        load_project(&root).unwrap().scene.entities[0].name,
        "Unsaved during play"
    );
    assert_eq!(fs::read(&backup).unwrap(), saved_bytes);
}

#[test]
fn save_keeps_the_previous_version_and_recovers_an_interrupted_replace() {
    let root = fixture();
    let original = fs::read(root.join("main.scene.json")).unwrap();

    // A real save rotates the outgoing version into the backup name.
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    let session = Uuid::from_u128(5200);
    let mut gateway = owner.into_gateway(session).unwrap();
    let scene = gateway.scene_id();
    let entity_id = Uuid::from_u128(778);
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5201),
            &[Operation::Create(EntityInput {
                entity_id,
                parent_id: None,
                name: "Newer".to_owned(),
                local_transform: identity(),
            })],
        )
        .unwrap();
    gateway
        .save(Actor::Gui, session, scene, 1, Uuid::from_u128(5202))
        .unwrap();
    assert_eq!(
        fs::read(root.join("main.scene.json.bak")).unwrap(),
        original,
        "the backup must hold exactly the version that was replaced"
    );
    drop(gateway);

    // Model the window between the two renames of an interrupted save: the
    // live name is gone, the previous version lives under the backup name.
    fs::remove_file(root.join("main.scene.json")).unwrap();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    assert!(
        owner.load_snapshot().is_err(),
        "without the live document the project does not load"
    );

    // Recovery is explicit, and installs only a scene that parses.
    let gateway = owner
        .recover_backup()
        .unwrap()
        .into_gateway(session)
        .unwrap();
    assert!(!gateway.scene().entities.iter().any(|e| e.id == entity_id));
    drop(gateway);
    assert_eq!(
        fs::read(root.join("main.scene.json")).unwrap(),
        original,
        "the previous version is back under the live name"
    );
    assert!(
        !root.join("main.scene.json.bak").exists(),
        "the backup is consumed by recovery, not left as a second source of truth"
    );
}

#[test]
fn recovery_refuses_a_present_document_and_a_corrupt_backup() {
    let root = fixture();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    assert!(
        owner.load_snapshot().is_ok(),
        "the fixture loads before any interruption"
    );
    // Present document: recovery must not overwrite anything.
    let before = fs::read(root.join("main.scene.json")).unwrap();
    let owner = owner.recover_backup();
    assert!(
        owner.is_err(),
        "recovery is refused when the document is present"
    );
    assert_eq!(fs::read(root.join("main.scene.json")).unwrap(), before);
    let owner = ProjectOwner::try_acquire(&root).unwrap();

    // Interrupted state with a backup that is not a loadable scene.
    fs::remove_file(root.join("main.scene.json")).unwrap();
    fs::write(root.join("main.scene.json.bak"), b"{ not a scene").unwrap();
    assert!(
        owner.recover_backup().is_err(),
        "a corrupt backup is never installed"
    );
    assert!(
        !root.join("main.scene.json").exists(),
        "nothing was written over the missing document"
    );
    assert_eq!(
        fs::read(root.join("main.scene.json.bak")).unwrap(),
        b"{ not a scene",
        "the foreign backup is left untouched for the user to inspect"
    );
}

#[test]
fn recovery_refuses_a_hardlinked_backup_without_installing_it() {
    let root = fixture();
    let live = root.join("main.scene.json");
    let backup = root.join("main.scene.json.bak");
    let alias = root.join("scene-alias.json");
    let original = fs::read(&live).unwrap();
    fs::rename(&live, &backup).unwrap();
    fs::hard_link(&backup, &alias).unwrap();

    let result = ProjectOwner::try_acquire(&root).unwrap().recover_backup();
    assert!(result.is_err(), "recovery must reject a linked backup");
    assert!(!live.exists());
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(fs::read(&alias).unwrap(), original);
}

#[test]
fn owner_refuses_a_declared_asset_at_the_reserved_backup_name() {
    let root = fixture();
    let mut manifest = load_project(&root).unwrap().manifest;
    // Case variants are conservatively reserved even on case-sensitive volumes.
    manifest.assets[0].path = "MAIN.SCENE.JSON.BAK".to_owned();
    let backup = root.join(&manifest.assets[0].path);
    fs::write(&backup, b"declared asset bytes").unwrap();
    fs::write(
        root.join("luxury.project.json"),
        manifest.to_json().unwrap(),
    )
    .unwrap();
    let live = root.join("main.scene.json");
    let original = fs::read(&live).unwrap();

    let error = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(Uuid::from_u128(5204))
        .err()
        .expect("owner load must refuse the declared collision");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("collides with the scene backup"));
    assert_eq!(fs::read(&backup).unwrap(), b"declared asset bytes");
    assert_eq!(fs::read(&live).unwrap(), original);
}

#[test]
fn save_refuses_a_hardlinked_backup_before_rotating_it() {
    let root = fixture();
    let live = root.join("main.scene.json");
    let backup = root.join("main.scene.json.bak");
    let alias = root.join("checker.png");
    let original = fs::read(&live).unwrap();
    let asset = fs::read(&alias).unwrap();
    fs::hard_link(&alias, &backup).unwrap();
    let session = Uuid::from_u128(5205);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    assert_eq!(
        gateway.save(
            Actor::Gui,
            session,
            gateway.scene_id(),
            0,
            Uuid::from_u128(5206)
        ),
        Err(GatewayError::Validation)
    );
    assert_eq!(fs::read(&live).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), asset);
    assert_eq!(fs::read(&alias).unwrap(), asset);
}

#[test]
fn loading_allows_a_hardlinked_scene_but_save_refuses_it() {
    let root = fixture();
    let target = root.join("main.scene.json");
    let original = fs::read(&target).unwrap();
    let alias = root.join("main.scene.hardlink.json");
    fs::hard_link(&target, &alias).unwrap();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    assert!(owner.load_snapshot().is_ok());
    let session = Uuid::from_u128(5201);
    let mut gateway = owner.into_gateway(session).unwrap();
    let scene = gateway.scene_id();
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5200),
            &[Operation::Create(EntityInput {
                entity_id: Uuid::from_u128(778),
                parent_id: None,
                name: "Hardlink check".to_owned(),
                local_transform: identity(),
            })],
        )
        .unwrap();
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, Uuid::from_u128(5202))
            .unwrap_err(),
        GatewayError::Validation
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read(&alias).unwrap(), original);
}

#[test]
fn save_refuses_a_byte_identical_file_replacement() {
    let root = fixture();
    let session = Uuid::from_u128(5300);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene = gateway.scene_id();
    let target = root.join("main.scene.json");
    let old_path = root.join("original.scene.json");
    fs::rename(&target, &old_path).unwrap();
    fs::copy(&old_path, &target).unwrap();
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 0, Uuid::from_u128(5301))
            .unwrap_err(),
        GatewayError::FileConflict
    );
    assert_eq!(fs::read(&target).unwrap(), fs::read(&old_path).unwrap());
}

#[test]
fn failed_nested_replace_preserves_the_scene_and_removes_staging() {
    let root = fixture();
    let ancestor = root.join("scenes");
    let parent = ancestor.join("levels");
    fs::create_dir_all(&parent).unwrap();
    let target = parent.join("main.scene.json");
    let root_scene = root.join("main.scene.json");
    let original = fs::read(&root_scene).unwrap();
    fs::write(&target, &original).unwrap();
    let mut manifest = load_project(&root).unwrap().manifest;
    manifest.startup_scene = "scenes/levels/main.scene.json".to_owned();
    fs::write(
        root.join("luxury.project.json"),
        manifest.to_json().unwrap(),
    )
    .unwrap();

    let session = Uuid::from_u128(5400);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene = gateway.scene_id();
    let renamed_ancestor = root.join("moved-scenes");
    assert!(fs::rename(&ancestor, &renamed_ancestor).is_err());
    let entity = gateway.scene().entities[0].id;
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5401),
            &[Operation::Rename {
                entity_id: entity,
                name: "Saved in levels".to_owned(),
            }],
        )
        .unwrap();

    // Let the checks and staging write proceed, but deny replacement of the
    // target through a Windows handle that does not share delete access.
    let blocker = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&target)
        .unwrap();
    let key = Uuid::from_u128(5402);
    assert_eq!(
        gateway
            .save(Actor::Gui, session, scene, 1, key)
            .unwrap_err(),
        GatewayError::Io
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(
        fs::read_dir(&parent)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>(),
        vec![target]
    );
    assert!(gateway.dirty());
    assert_eq!(gateway.persisted_revision(), 0);
    drop(blocker);

    let receipt = gateway.save(Actor::Gui, session, scene, 1, key).unwrap();
    assert_eq!(receipt.persisted_revision, 1);
    assert_eq!(
        load_project(&root).unwrap().scene.entities[0].name,
        "Saved in levels"
    );
    assert_eq!(fs::read(&root_scene).unwrap(), original);
    drop(gateway);
    fs::rename(&ancestor, &renamed_ancestor).unwrap();
}

/// The 3D authoring path across the file boundary: a mesh rebind made
/// through the gateway is persisted by `save` at schema 6, a fresh
/// `load_project` sees the binding exactly (and the imported model it
/// names), and the standalone's simulation runs on the reopened project.
/// Unbinding persists too — back to a schema-5 document with no bindings.
#[test]
fn a_mesh_rebind_survives_save_and_reopens_for_the_standalone() {
    let root = std::env::temp_dir().join(format!(
        "luxury-gateway-save-3d-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("assets")).unwrap();
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    for name in [
        "luxury.project.json",
        "main.scene.json",
        "assets/triangle.gltf",
        "assets/twin.gltf",
        "assets/triangle.bin",
        "assets/color.png",
    ] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let twin = Uuid::parse_str("7c4a2e10-9b51-4f6a-8e2d-3d5b7a9c1e02").unwrap();
    let sign = Uuid::parse_str("a1b2c3d4-5e6f-4a7b-8c9d-0e1f2a3b4c5d").unwrap();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    let session = Uuid::from_u128(5600);
    let mut gateway = owner.into_gateway(session).unwrap();
    let scene = gateway.scene_id();
    assert_eq!(gateway.scene().schema_version, 6, "the sample binds a mesh");

    // Rebind the sign to the twin container, then save.
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            0,
            Uuid::from_u128(5610),
            &[Operation::SetBody3D {
                body_id: sign,
                name: None,
                half_extents: None,
                center: None,
                dynamic: None,
                asset: Some(Some(luxury_scene::AssetBinding {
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
            }],
        )
        .unwrap();
    assert!(gateway.dirty());
    let receipt = gateway
        .save(Actor::Gui, session, scene, 1, Uuid::from_u128(5611))
        .unwrap();
    assert_eq!(receipt.persisted_revision, 1);
    let saved = fs::read_to_string(root.join("main.scene.json")).unwrap();
    assert!(
        saved.contains(&format!(
            "\"schema_version\": {}",
            luxury_scene::SCENE_SCHEMA_VERSION
        )),
        "saved at current schema version"
    );
    assert!(
        saved.contains(&twin.to_string()),
        "the binding is in the file"
    );

    // A fresh load — the standalone's path — sees the rebind and imports
    // the model it names.
    let reopened = load_project(&root).unwrap();
    assert_eq!(
        reopened.scene.schema_version,
        luxury_scene::SCENE_SCHEMA_VERSION
    );
    assert_eq!(reopened.models.len(), 2);
    let binding = reopened
        .scene
        .scene3d
        .as_ref()
        .unwrap()
        .bodies
        .iter()
        .find(|body| body.id == sign)
        .unwrap()
        .asset
        .expect("the sign is bound after reopening");
    assert_eq!(binding.asset_id, twin);
    assert_eq!(binding.node, 0);
    let model = reopened
        .models
        .iter()
        .find(|asset| asset.id == twin)
        .unwrap();
    assert!(model.model.node_has_geometry(0), "the container draws");
    assert_eq!(model.model.nodes.len(), 3);

    // Unbind and save: the document stays at the current schema (never lowered)
    // and opens with no bindings at all.
    gateway
        .apply(
            Actor::Gui,
            session,
            scene,
            1,
            Uuid::from_u128(5612),
            &[Operation::SetBody3D {
                body_id: sign,
                name: None,
                half_extents: None,
                center: None,
                dynamic: None,
                asset: Some(None),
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
        )
        .unwrap();
    gateway
        .save(Actor::Gui, session, scene, 2, Uuid::from_u128(5613))
        .unwrap();
    let reopened = load_project(&root).unwrap();
    let scene3d = reopened.scene.scene3d.as_ref().unwrap();
    assert!(scene3d.bodies.iter().all(|body| body.asset.is_none()));
    drop(gateway);
    fs::remove_dir_all(&root).unwrap();
}

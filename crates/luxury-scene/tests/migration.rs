use luxury_scene::{
    CommandGateway, Entity, GatewayError, ProjectManifest, SCENE_SCHEMA_VERSION, Scene, Transform,
    Uuid, load_project, migrate_project_on_disk, migrate_scene_to,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).unwrap();
        }
    }
}

fn temp_project_dir(label: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "luxury_migrate_{label}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn migrates_real_samples_to_latest_with_backup_and_is_idempotent() {
    let samples = [
        ("cube3d-project", 5u32),
        ("gltf-walk-project", 6u32),
        ("polygon3d-project", 10u32),
    ];
    for (sample_name, expected_from) in samples {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples")
            .join(sample_name);
        let tmp = temp_project_dir(sample_name);
        copy_dir_recursive(&src, &tmp);

        let before = load_project(&tmp).unwrap();
        assert_eq!(before.scene.schema_version, expected_from);
        let scene_path = tmp.join(&before.manifest.startup_scene);
        let backup_path = tmp.join(format!("{}.bak", before.manifest.startup_scene));
        let original_bytes = fs::read(&scene_path).unwrap();

        let report = migrate_project_on_disk(&tmp, SCENE_SCHEMA_VERSION).unwrap();
        assert_eq!(report.from_version, expected_from);
        assert_eq!(report.to_version, SCENE_SCHEMA_VERSION);
        assert!(report.changed);
        assert!(report.backup_written);
        assert_eq!(
            report.changes.len(),
            (SCENE_SCHEMA_VERSION - expected_from) as usize
        );

        assert_eq!(fs::read(&backup_path).unwrap(), original_bytes);
        let after = load_project(&tmp).unwrap();
        assert_eq!(after.scene.schema_version, SCENE_SCHEMA_VERSION);
        assert_eq!(after.scene.id, before.scene.id);
        assert_eq!(after.scene.scene3d, before.scene.scene3d);

        // Idempotent second run writes no file or backup.
        let upgraded_bytes = fs::read(&scene_path).unwrap();
        let second = migrate_project_on_disk(&tmp, SCENE_SCHEMA_VERSION).unwrap();
        assert!(!second.changed);
        assert!(!second.backup_written);
        assert!(second.changes.is_empty());
        assert_eq!(fs::read(&scene_path).unwrap(), upgraded_bytes);
        assert_eq!(fs::read(&backup_path).unwrap(), original_bytes);

        let _ = fs::remove_dir_all(&tmp);
    }
}

#[test]
fn refuses_future_scene_and_manifest_versions_without_modifying_disk() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");

    // Future scene schema_version = 99
    let tmp_scene = temp_project_dir("future_scene");
    copy_dir_recursive(&src, &tmp_scene);
    let manifest_bytes = fs::read(tmp_scene.join("luxury.project.json")).unwrap();
    let manifest = ProjectManifest::parse(&manifest_bytes).unwrap();
    let scene_path = tmp_scene.join(&manifest.startup_scene);
    let raw_scene = fs::read_to_string(&scene_path).unwrap();
    let future_scene = raw_scene.replace("\"schema_version\": 5", "\"schema_version\": 99");
    assert!(future_scene.contains("\"schema_version\": 99"));
    fs::write(&scene_path, &future_scene).unwrap();
    let before_bytes = fs::read(&scene_path).unwrap();

    let err = migrate_project_on_disk(&tmp_scene, SCENE_SCHEMA_VERSION).unwrap_err();
    assert!(
        err.to_string().contains("future version 99"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read(&scene_path).unwrap(), before_bytes);
    assert!(
        !tmp_scene
            .join(format!("{}.bak", manifest.startup_scene))
            .exists()
    );
    let _ = fs::remove_dir_all(&tmp_scene);

    // Future manifest schema_version = 99
    let tmp_manifest = temp_project_dir("future_manifest");
    copy_dir_recursive(&src, &tmp_manifest);
    let manifest_path = tmp_manifest.join("luxury.project.json");
    let raw_manifest = fs::read_to_string(&manifest_path).unwrap();
    let future_manifest = raw_manifest.replace("\"schema_version\": 1", "\"schema_version\": 99");
    assert!(future_manifest.contains("\"schema_version\": 99"));
    fs::write(&manifest_path, &future_manifest).unwrap();
    let before_manifest = fs::read(&manifest_path).unwrap();

    let err = migrate_project_on_disk(&tmp_manifest, SCENE_SCHEMA_VERSION).unwrap_err();
    assert!(
        err.to_string().contains("future version 99"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read(&manifest_path).unwrap(), before_manifest);
    let _ = fs::remove_dir_all(&tmp_manifest);
}

#[test]
fn migrate_scene_to_refuses_downgrade_zero_future_and_invalid_mixed_scene() {
    let manifest = ProjectManifest {
        schema_version: 1,
        project_id: Uuid::from_u128(1),
        name: "Test".to_owned(),
        startup_scene: "scene.json".to_owned(),
        assets: Vec::new(),
    };
    let mut scene = Scene {
        schema_version: 6,
        id: Uuid::from_u128(2),
        name: "S".to_owned(),
        entities: vec![Entity {
            id: Uuid::from_u128(3),
            name: "E".to_owned(),
            parent: None,
            transform: Transform {
                translation: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
            },
            sprite: None,
            collider: None,
            trigger: None,
        }],
        gameplay: None,
        scene3d: None,
    };

    assert!(migrate_scene_to(&mut scene, &manifest, 5).is_err());
    assert_eq!(scene.schema_version, 6);
    assert!(migrate_scene_to(&mut scene, &manifest, 0).is_err());
    assert!(migrate_scene_to(&mut scene, &manifest, SCENE_SCHEMA_VERSION + 1).is_err());
    let ok = migrate_scene_to(&mut scene, &manifest, SCENE_SCHEMA_VERSION).unwrap();
    assert!(ok.changed);
    assert_eq!(scene.schema_version, SCENE_SCHEMA_VERSION);

    scene.schema_version = 99;
    let err = migrate_scene_to(&mut scene, &manifest, SCENE_SCHEMA_VERSION).unwrap_err();
    assert!(err.to_string().contains("future version 99"));
    assert_eq!(scene.schema_version, 99);
}

#[test]
fn gateway_migrate_schema_blocks_during_play_and_bumps_revision_once() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let loaded = load_project(&src).unwrap();
    assert_eq!(loaded.scene.schema_version, 5);
    let mut gw = CommandGateway::in_memory(loaded, Uuid::from_u128(77));
    gw.set_play_active(true);
    assert_eq!(
        gw.migrate_schema(SCENE_SCHEMA_VERSION).unwrap_err(),
        GatewayError::PlayActive
    );
    assert_eq!(gw.scene().schema_version, 5);

    gw.set_play_active(false);
    let rev_before = gw.revision();
    let report = gw.migrate_schema(SCENE_SCHEMA_VERSION).unwrap();
    assert!(report.changed);
    assert_eq!(gw.scene().schema_version, SCENE_SCHEMA_VERSION);
    assert_eq!(gw.revision(), rev_before + 1);
    assert!(gw.dirty());

    let second = gw.migrate_schema(SCENE_SCHEMA_VERSION).unwrap();
    assert!(!second.changed);
    assert_eq!(gw.revision(), rev_before + 1);
}

#[test]
fn undo_restores_schema_version_on_gltf_walk_project() {
    use luxury_scene::{Actor, Operation};

    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-walk-project");
    let loaded = load_project(&src).unwrap();
    let baseline = loaded.scene.clone();
    assert_eq!(baseline.schema_version, 6);
    let body_id = baseline.scene3d.as_ref().unwrap().bodies[0].id;
    let session = Uuid::from_u128(88);
    let scene_id = baseline.id;
    let mut gw = CommandGateway::in_memory(loaded, session);

    let applied = gw
        .apply(
            Actor::Gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(1001),
            &[Operation::SetBody3D {
                body_id,
                name: Some("Headless check".to_owned()),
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
        )
        .unwrap();
    assert!(gw.dirty());
    assert_eq!(gw.scene().schema_version, SCENE_SCHEMA_VERSION);

    gw.undo(
        Actor::Gui,
        session,
        scene_id,
        applied.revision_after,
        Uuid::from_u128(1002),
        applied.undo_id,
    )
    .unwrap();
    assert!(!gw.dirty());
    assert_eq!(gw.scene().schema_version, 6);
    assert_eq!(gw.scene(), &baseline);
}

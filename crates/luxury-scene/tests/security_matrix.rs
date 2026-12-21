use luxury_scene::{
    Actor, CommandGateway, Entity, EntityInput, GatewayError, Grant, Operation, ProjectManifest,
    Scene, Transform, Uuid, load_project, validate_relative_path,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn unique_temp(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "luxury_sec_scene_{label}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct TempGuard(PathBuf);
impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn identity_transform() -> Transform {
    Transform {
        translation: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
    }
}

fn base_gateway() -> (CommandGateway, Uuid, Uuid) {
    let manifest = ProjectManifest {
        schema_version: 1,
        project_id: Uuid::from_u128(1),
        name: "SecTest".to_owned(),
        startup_scene: "scene.json".to_owned(),
        assets: Vec::new(),
    };
    let scene_id = Uuid::from_u128(2);
    let root_id = Uuid::from_u128(3);
    let scene = Scene {
        schema_version: 4,
        id: scene_id,
        name: "Main".to_owned(),
        entities: vec![Entity {
            id: root_id,
            name: "Root".to_owned(),
            parent: None,
            transform: identity_transform(),
            sprite: None,
            collider: None,
            trigger: None,
        }],
        gameplay: None,
        scene3d: None,
    };
    let loaded = luxury_scene::LoadedProject {
        manifest,
        scene,
        models: Vec::new(),
        audio: Vec::new(),
    };
    let session = Uuid::from_u128(10);
    let mut gw = CommandGateway::in_memory(loaded, session);
    gw.grant(Grant::SceneWrite);
    gw.grant(Grant::SceneDelete);
    (gw, session, scene_id)
}

#[test]
fn path_validation_blocks_all_windows_escapes_and_ads() {
    let bad_paths = [
        "../secret.txt",
        "..\\secret.txt",
        "assets/../secret.txt",
        "assets/..\\secret.txt",
        "assets\\mesh.gltf",
        "C:\\Windows\\win.ini",
        "C:win.ini",
        "\\\\?\\C:\\Windows\\win.ini",
        "\\\\server\\share\\file.json",
        "/etc/passwd",
        "\\Windows\\win.ini",
        "CON",
        "NUL",
        "PRN.json",
        "AUX.png",
        "COM1",
        "COM9.gltf",
        "LPT1.bin",
        "CONIN$",
        "CONOUT$",
        "scene.json:stream",
        "manifest.json.",
        "manifest.json ",
        "dir./file.json",
        "dir /file.json",
        "a//b.json",
        "./scene.json",
        "scene\0.json",
    ];
    for p in bad_paths {
        assert!(
            validate_relative_path(p).is_err(),
            "validate_relative_path accepted dangerous path: {p:?}"
        );
    }
}

#[test]
fn gateway_enforces_atomic_batch_rollback_play_guard_revision_and_idempotency() {
    let (mut gw, session, scene_id) = base_gateway();
    let e1 = Uuid::from_u128(100);
    let e2 = Uuid::from_u128(101);
    let key1 = Uuid::from_u128(200);
    let key2 = Uuid::from_u128(201);
    let key3 = Uuid::from_u128(202);
    let key_play = Uuid::from_u128(203);

    let before_scene = gw.scene().clone();
    // Atomic batch: valid create followed by invalid NaN transform must fully roll back.
    let bad_batch = [
        Operation::Create(EntityInput {
            entity_id: e1,
            parent_id: None,
            name: "ShouldRollback".to_owned(),
            local_transform: identity_transform(),
        }),
        Operation::SetTransform {
            entity_id: e1,
            local_transform: Transform {
                translation: [f32::NAN, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
            },
        },
    ];
    assert!(
        gw.apply(Actor::Mcp, session, scene_id, 0, key1, &bad_batch)
            .is_err()
    );
    assert_eq!(gw.revision(), 0);
    assert!(!gw.dirty());
    assert_eq!(gw.scene(), &before_scene);

    // Valid commit once.
    let good_op = [Operation::Create(EntityInput {
        entity_id: e1,
        parent_id: None,
        name: "CreatedOnce".to_owned(),
        local_transform: identity_transform(),
    })];
    let r1 = gw
        .apply(Actor::Mcp, session, scene_id, 0, key2, &good_op)
        .unwrap();
    assert_eq!(r1.revision_after, 1);

    // Idempotent replay with same key & payload returns same receipt without bumping revision.
    let r1_replay = gw
        .apply(Actor::Mcp, session, scene_id, 0, key2, &good_op)
        .unwrap();
    assert_eq!(r1_replay, r1);
    assert_eq!(gw.revision(), 1);

    // Same key with DIFFERENT payload must be refused with IdempotencyConflict.
    let diff_op = [Operation::Create(EntityInput {
        entity_id: e2,
        parent_id: None,
        name: "DifferentPayload".to_owned(),
        local_transform: identity_transform(),
    })];
    assert_eq!(
        gw.apply(Actor::Mcp, session, scene_id, 0, key2, &diff_op),
        Err(GatewayError::IdempotencyConflict)
    );
    assert_eq!(gw.revision(), 1);

    // Stale revision rejected without mutation.
    assert_eq!(
        gw.apply(Actor::Mcp, session, scene_id, 0, key3, &diff_op),
        Err(GatewayError::RevisionConflict)
    );
    assert_eq!(gw.revision(), 1);

    // Play active refuses authoring writes.
    gw.set_play_active(true);
    assert_eq!(
        gw.apply(Actor::Mcp, session, scene_id, 1, key_play, &diff_op),
        Err(GatewayError::PlayActive)
    );
    assert_eq!(gw.revision(), 1);
}

#[test]
fn load_project_rejects_gltf_uri_symlink_escape_without_fs_fallback() {
    let guard = TempGuard(unique_temp("gltf_uri_escape"));
    let root = &guard.0;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let assets_dir = root.join("assets");
    fs::create_dir_all(&assets_dir).unwrap();
    fs::copy(
        src.join("luxury.project.json"),
        root.join("luxury.project.json"),
    )
    .unwrap();
    fs::copy(src.join("main.scene.json"), root.join("main.scene.json")).unwrap();
    fs::copy(src.join("assets/color.png"), assets_dir.join("color.png")).unwrap();
    fs::copy(src.join("assets/twin.gltf"), assets_dir.join("twin.gltf")).unwrap();
    fs::copy(
        src.join("assets/triangle.gltf"),
        assets_dir.join("triangle.gltf"),
    )
    .unwrap();

    // Place a secret file OUTSIDE the project root and attempt to reference it via ../
    let outside = unique_temp("outside_secret");
    let _outside_guard = TempGuard(outside.clone());
    let outside_bin = outside.join("secret.bin");
    fs::write(&outside_bin, [0u8; 128]).unwrap();

    let evil_gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "uri": "../../outside_secret/secret.bin", "byteLength": 102 }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": 3,
            "type": "VEC3",
            "min": [0, 0, 0],
            "max": [1, 1, 0]
        }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "nodes": [{ "mesh": 0 }],
        "scenes": [{ "nodes": [0] }],
        "scene": 0
    });
    fs::write(
        assets_dir.join("triangle.gltf"),
        serde_json::to_vec(&evil_gltf).unwrap(),
    )
    .unwrap();
    let err = load_project(root).unwrap_err();
    assert!(
        err.to_string().contains("uri")
            || err.to_string().contains("Unsupported")
            || err.to_string().contains("relative"),
        "expected URI rejection, got: {err}"
    );
}

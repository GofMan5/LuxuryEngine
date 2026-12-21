use super::*;

fn documents() -> (ProjectManifest, Scene) {
    let manifest = ProjectManifest {
        schema_version: 1,
        project_id: Uuid::from_u128(1),
        name: "Project".into(),
        startup_scene: "scenes/start.json".into(),
        assets: vec![AssetDefinition {
            id: Uuid::from_u128(2),
            path: "assets/цвет.png".into(),
        }],
    };
    let entity = Entity {
        id: Uuid::from_u128(3),
        name: "Sprite".into(),
        parent: None,
        transform: Transform {
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        },
        sprite: Some(Sprite {
            texture: Uuid::from_u128(2),
            size: [1.0, 1.0],
            tint: [1.0; 4],
        }),
        collider: None,
        trigger: None,
    };
    (
        manifest,
        Scene {
            schema_version: 1,
            id: Uuid::from_u128(4),
            name: "Start".into(),
            entities: vec![entity],
            gameplay: None,
            scene3d: None,
        },
    )
}

#[test]
fn roundtrip_and_closed_json_schema() {
    let (manifest, scene) = documents();
    assert_eq!(
        ProjectManifest::parse(&manifest.to_json().unwrap()).unwrap(),
        manifest
    );
    assert_eq!(
        Scene::parse(&scene.to_json(&manifest).unwrap(), &manifest).unwrap(),
        scene
    );
    let json = String::from_utf8(scene.to_json(&manifest).unwrap()).unwrap();
    for field in ["\"schema_version\":1,", "\"unknown_component\":{},"] {
        let changed = json.replacen('{', &format!("{{{field}"), 1);
        assert!(Scene::parse(changed.as_bytes(), &manifest).is_err());
    }
    let manifest_json = String::from_utf8(manifest.to_json().unwrap()).unwrap();
    for field in ["\"schema_version\":1,", "\"unknown\":true,"] {
        let changed = manifest_json.replacen('{', &format!("{{{field}"), 1);
        assert!(ProjectManifest::parse(changed.as_bytes()).is_err());
    }
    for malformed in [
        b"null".as_slice(),
        b"{",
        b"\xff",
        b"{\"schema_version\":1e999}",
    ] {
        assert!(Scene::parse(malformed, &manifest).is_err());
    }
    assert!(Scene::parse(&vec![b' '; MAX_SCENE_BYTES + 1], &manifest).is_err());
    assert!(ProjectManifest::parse(&vec![b' '; MAX_MANIFEST_BYTES + 1]).is_err());
}

#[test]
fn rejects_versions_ids_names_and_references() {
    let (mut manifest, mut scene) = documents();
    manifest.assets.push(manifest.assets[0].clone());
    assert!(manifest.validate().is_err());
    manifest.assets.pop();
    scene.schema_version = SCENE_SCHEMA_VERSION + 1;
    assert!(scene.validate(&manifest).is_err());
    // Schema 5 is additive: a 2D document without `scene3d` is valid.
    scene.schema_version = 5;
    assert!(scene.validate(&manifest).is_ok());
    scene.schema_version = 2;
    assert!(scene.validate(&manifest).is_ok());
    scene.gameplay = Some(Gameplay {
        player: Uuid::from_u128(3),
        move_speed: 3.0,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: Uuid::from_u128(3),
            vertical_span: 6.0,
        },
    });
    assert!(scene.validate(&manifest).is_ok());
    scene.schema_version = 1;
    assert!(scene.validate(&manifest).is_err());
    scene.schema_version = 2;
    scene.gameplay = None;
    assert!(scene.validate(&manifest).is_ok());
    scene.schema_version = 1;
    scene.entities.push(scene.entities[0].clone());
    assert!(scene.validate(&manifest).is_err());
    scene.entities[1].id = Uuid::from_u128(5);
    scene.entities[0].parent = Some(scene.entities[1].id);
    scene.entities[1].parent = Some(scene.entities[0].id);
    assert!(scene.validate(&manifest).is_err());
    scene.entities.pop();
    scene.entities[0].parent = Some(scene.entities[0].id);
    assert!(scene.validate(&manifest).is_err());
    scene.entities[0].parent = Some(Uuid::from_u128(99));
    assert!(scene.validate(&manifest).is_err());
    scene.entities[0].parent = None;
    manifest.assets.clear();
    assert!(scene.validate(&manifest).is_err());
    let (mut manifest, _) = documents();
    manifest.project_id = Uuid::nil();
    assert!(manifest.validate().is_err());
    for name in ["", "\n", &"a".repeat(129)] {
        assert!(validate_name(name).is_err());
    }
}

#[test]
fn collider_requires_schema_three_and_bounded_extents() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 3;
    scene.entities[0].collider = Some(Collider {
        half_extents: [0.5, 1.0],
    });
    assert!(scene.validate(&manifest).is_ok());
    scene.schema_version = 2;
    assert!(scene.validate(&manifest).is_err());
    scene.schema_version = 3;
    for half_extents in [
        [0.0, 1.0],
        [1.0, f32::NAN],
        [f32::INFINITY, 1.0],
        [1e7, 1.0],
    ] {
        scene.entities[0].collider = Some(Collider { half_extents });
        assert!(scene.validate(&manifest).is_err(), "{half_extents:?}");
    }
    scene.entities[0].collider = None;
    scene.schema_version = 1;
    assert!(scene.validate(&manifest).is_ok());
}

/// `sprint_multiplier` is an additive field: documents written before it
/// load unchanged (no sprint), the round trip is stable, and out-of-range
/// values are refused at load, not at the first tick.
#[test]
fn sprint_multiplier_is_additive_and_validated() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 2;
    scene.gameplay = Some(Gameplay {
        player: scene.entities[0].id,
        move_speed: 3.0,
        sprint_multiplier: 2.0,
        camera: GameplayCamera {
            entity: scene.entities[0].id,
            vertical_span: 6.0,
        },
    });
    assert!(scene.validate(&manifest).is_ok());

    // A pre-sprint document: the field is simply absent.
    let mut json = serde_json::to_value(&scene).unwrap();
    json["gameplay"]
        .as_object_mut()
        .unwrap()
        .remove("sprint_multiplier");
    let text = serde_json::to_vec(&json).unwrap();
    let loaded = Scene::parse(&text, &manifest).unwrap();
    assert_eq!(loaded.gameplay.as_ref().unwrap().sprint_multiplier, 1.0);
    // Round trip keeps the authored value exactly.
    let again = Scene::parse(&scene.to_json(&manifest).unwrap(), &manifest).unwrap();
    assert_eq!(again, scene);

    for invalid in [0.0, 0.99, 10.5, -1.0] {
        scene.gameplay.as_mut().unwrap().sprint_multiplier = invalid;
        let error = scene.validate(&manifest).unwrap_err().to_string();
        assert!(
            error.contains("sprint_multiplier"),
            "diagnostic must name the field: {error}"
        );
    }
}

/// Schema 5 `scene3d`: gated by version, never mixed with 2D content,
/// validated with the runtime's limits, and round-trips byte-stably.
#[test]
fn scene3d_is_versioned_exclusive_and_validated() {
    let (manifest, _) = documents();
    let player = Uuid::from_u128(1);
    let floor = Uuid::from_u128(2);
    let goal = Uuid::from_u128(3);
    let scene3d = Scene3D {
        bodies: vec![
            Body3DDocument {
                id: player,
                name: "Player".into(),
                half_extents: [0.5, 1.0, 0.5],
                center: [0.0, 1.0, 0.0],
                dynamic: true,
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
            },
            Body3DDocument {
                id: floor,
                name: "Floor".into(),
                half_extents: [50.0, 0.5, 50.0],
                center: [0.0, -0.5, 0.0],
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
            },
        ],
        triggers: vec![Trigger3DDocument {
            id: goal,
            name: "Goal".into(),
            kind: TriggerKind::Goal,
            half_extents: [0.5, 1.0, 0.5],
            center: [4.0, 1.0, 0.0],
            tags: Vec::new(),
            action: None,
        }],
        character: player,
        speed: 4.0,
        gravity: 9.81,
        camera: Some(Camera3DDocument {
            fov_y: 60.0,
            near: 0.1,
            far: 100.0,
            eye: [0.0, 3.0, 8.0],
            forward: [0.0, -0.2, -1.0],
            up: [0.0, 1.0, 0.0],
        }),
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
    let mut scene = Scene {
        schema_version: 5,
        id: Uuid::from_u128(100),
        name: "3D".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(scene3d.clone()),
    };
    assert!(scene.validate(&manifest).is_ok());
    let bytes = scene.to_json(&manifest).unwrap();
    assert_eq!(Scene::parse(&bytes, &manifest).unwrap(), scene);

    // Gated by version.
    scene.schema_version = 4;
    let error = scene.validate(&manifest).unwrap_err().to_string();
    assert!(error.contains("schema_version 5"), "{error}");
    scene.schema_version = 5;

    // Cannot be mixed with 2D entities or gameplay.
    let mut mixed = scene.clone();
    mixed.entities.push(Entity {
        id: Uuid::from_u128(50),
        name: "Sprite".into(),
        parent: None,
        transform: Transform {
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        },
        sprite: None,
        collider: None,
        trigger: None,
    });
    assert!(
        mixed
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("cannot be mixed")
    );

    // Each runtime limit is also a document error that names the field.
    let mut broken = scene3d.clone();
    broken.speed = f32::NAN;
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("speed")
    );
    broken = scene3d.clone();
    broken.gravity = -1.0;
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("gravity")
    );
    broken = scene3d.clone();
    broken.character = floor;
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("dynamic")
    );
    broken = scene3d.clone();
    broken.triggers[0].id = player;
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("Duplicate")
    );
    broken = scene3d.clone();
    broken.bodies[0].half_extents = [0.5, 0.0, 0.5];
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("half_extents")
    );
    broken = scene3d.clone();
    broken.camera.as_mut().unwrap().far = 0.05;
    scene.scene3d = Some(broken.clone());
    assert!(
        scene
            .validate(&manifest)
            .unwrap_err()
            .to_string()
            .contains("far")
    );
    scene.scene3d = Some(scene3d.clone());
    // Unknown fields inside scene3d are refused by the closed struct.
    let mut value: serde_json::Value =
        serde_json::from_slice(&scene.to_json(&manifest).unwrap()).unwrap();
    value["scene3d"]["cheat"] = serde_json::Value::Bool(true);
    let tampered = serde_json::to_vec(&value).unwrap();
    assert!(Scene::parse(&tampered, &manifest).is_err());
}

/// Scene schema 6: a body may bind a manifest glTF asset (visual only).
/// The binding is versioned, must name a declared `.gltf` asset, and
/// round-trips through JSON; older scenes stay valid without it.
#[test]
fn scene3d_body_asset_binding_is_versioned_and_checked_against_the_manifest() {
    let (manifest, _) = documents();
    let player = Uuid::from_u128(1);
    let mesh_asset = Uuid::from_u128(77);
    let binding = AssetBinding {
        asset_id: mesh_asset,
        node: 0,
    };
    let mut scene3d = Scene3D {
        bodies: vec![Body3DDocument {
            id: player,
            name: "Player".into(),
            half_extents: [0.5, 1.0, 0.5],
            center: [0.0, 1.0, 0.0],
            dynamic: true,
            asset: Some(binding),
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
        }],
        triggers: Vec::new(),
        character: player,
        speed: 3.0,
        gravity: 9.81,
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
    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(4),
        name: "Mesh".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(scene3d.clone()),
    };
    let mut mesh_manifest = manifest.clone();
    mesh_manifest.assets.push(AssetDefinition {
        id: mesh_asset,
        path: "assets/thing.gltf".into(),
    });
    scene
        .validate(&mesh_manifest)
        .expect("a declared glTF binds");
    let json = scene.to_json(&mesh_manifest).unwrap();
    assert_eq!(
        Scene::parse(&json, &mesh_manifest).unwrap(),
        scene,
        "binding round-trips"
    );

    // Not declared in the manifest.
    let error = scene
        .validate(&manifest)
        .unwrap_err()
        .to_string()
        .replace(['\n', '\r'], " ");
    assert!(
        error.contains("asset_id is not declared in the project manifest"),
        "{error}"
    );
    // Declared, but a texture: a drawable body needs a mesh.
    let png_binding = AssetBinding {
        asset_id: Uuid::from_u128(2),
        node: 0,
    };
    scene3d.bodies[0].asset = Some(png_binding);
    scene.scene3d = Some(scene3d.clone());
    let error = scene
        .validate(&manifest)
        .unwrap_err()
        .to_string()
        .replace(['\n', '\r'], " ");
    assert!(error.contains("must be a .gltf mesh asset"), "{error}");
    // The field is new in schema 6.
    scene.schema_version = 5;
    let error = scene
        .validate(&mesh_manifest)
        .unwrap_err()
        .to_string()
        .replace(['\n', '\r'], " ");
    assert!(
        error.contains("asset or light requires scene schema_version 6"),
        "{error}"
    );
    // Without a binding, schema 5 is still exactly what it was.
    scene3d.bodies[0].asset = None;
    scene.scene3d = Some(scene3d);
    scene.validate(&manifest).expect("schema 5 without binding");
    // And the field is optional on the wire.
    let mut value: serde_json::Value =
        serde_json::from_slice(&scene.to_json(&manifest).unwrap()).unwrap();
    assert!(value["scene3d"]["bodies"][0].get("asset").is_none());
    value["scene3d"]["bodies"][0]["asset"] = serde_json::json!({
        "asset_id": "not-a-uuid", "node": 0
    });
    assert!(Scene::parse(value.to_string().as_bytes(), &manifest).is_err());
}

#[test]
fn trigger_requires_schema_four_gameplay_player_collider_and_bounds() {
    let (manifest, mut scene) = documents();
    scene.schema_version = 4;
    scene.entities[0].collider = Some(Collider {
        half_extents: [0.5, 0.5],
    });
    scene.gameplay = Some(Gameplay {
        player: scene.entities[0].id,
        move_speed: 3.0,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: scene.entities[0].id,
            vertical_span: 6.0,
        },
    });
    scene.entities.push(Entity {
        id: Uuid::from_u128(5),
        name: "Goal".into(),
        parent: None,
        transform: Transform {
            translation: [2.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        },
        sprite: None,
        collider: None,
        trigger: Some(Trigger {
            kind: TriggerKind::Goal,
            half_extents: [0.5, 0.5],
        }),
    });
    assert!(scene.validate(&manifest).is_ok());
    scene.schema_version = 3;
    assert!(scene.validate(&manifest).is_err());
    scene.schema_version = 4;
    scene.gameplay = None;
    assert!(scene.validate(&manifest).is_err());
    scene.gameplay = Some(Gameplay {
        player: scene.entities[0].id,
        move_speed: 3.0,
        sprint_multiplier: 1.0,
        camera: GameplayCamera {
            entity: scene.entities[0].id,
            vertical_span: 6.0,
        },
    });
    scene.entities[0].trigger = Some(Trigger {
        kind: TriggerKind::Hazard,
        half_extents: [0.5, 0.5],
    });
    assert!(scene.validate(&manifest).is_err());
    scene.entities[0].trigger = None;
    scene.entities[0].collider = None;
    assert!(scene.validate(&manifest).is_err());
    scene.entities[0].collider = Some(Collider {
        half_extents: [0.5, 0.5],
    });
    for half_extents in [[0.0, 0.5], [f32::NAN, 0.5], [1e7, 0.5]] {
        scene.entities[1].trigger = Some(Trigger {
            kind: TriggerKind::Goal,
            half_extents,
        });
        assert!(scene.validate(&manifest).is_err(), "{half_extents:?}");
    }
    scene.entities[1].trigger = None;
    assert!(scene.validate(&manifest).is_ok());
}

#[test]
fn validates_deep_hierarchy_and_collection_limits() {
    let (manifest, mut scene) = documents();
    let template = scene.entities[0].clone();
    scene.entities = (0..4096)
        .map(|index| Entity {
            id: Uuid::from_u128(100 + index),
            parent: (index > 0).then(|| Uuid::from_u128(99 + index)),
            ..template.clone()
        })
        .collect();
    assert!(scene.validate(&manifest).is_ok());
    // Reverse array order so the first walk actually traverses all 4096 parents.
    scene.entities.reverse();
    assert!(scene.validate(&manifest).is_ok());
    scene.entities.push(template);
    assert!(scene.validate(&manifest).is_err());
    let mut excessive = manifest.clone();
    excessive.assets = (0..257)
        .map(|index| AssetDefinition {
            id: Uuid::from_u128(100 + index),
            path: format!("assets/{index}.png"),
        })
        .collect();
    assert!(excessive.validate().is_err());
}

#[test]
fn shared_name_semantics_preserve_utf8_and_spaces() {
    for unit in ["a", "я", "🙂"] {
        let exact = unit.repeat(128 / unit.len());
        assert_eq!(exact.len(), 128);
        assert!(validate_name(&exact).is_ok());
        assert!(validate_name(&(exact + unit)).is_err());
    }
    for name in ["", " ", "\u{2003}\u{a0}", "a\0b", "a\u{7f}b", "a\u{85}b"] {
        assert!(validate_name(name).is_err(), "{name:?}");
    }
    // Neither trim nor Unicode normalization is part of authoring validation.
    let name = " \u{2003}е\u{301}🙂 \u{a0}";
    let (mut manifest, mut scene) = documents();
    manifest.name = name.into();
    scene.name = name.into();
    scene.entities[0].name = name.into();
    assert!(validate_name(name).is_ok());
    let restored = ProjectManifest::parse(&manifest.to_json().unwrap()).unwrap();
    assert_eq!(restored.name.as_bytes(), name.as_bytes());
    let restored = Scene::parse(&scene.to_json(&manifest).unwrap(), &manifest).unwrap();
    assert_eq!(restored.name.as_bytes(), name.as_bytes());
    assert_eq!(restored.entities[0].name.as_bytes(), name.as_bytes());
    for invalid_name in ["\u{2003}", "я".repeat(65).as_str()] {
        let mut changed = manifest.clone();
        changed.name = invalid_name.into();
        assert!(changed.validate().is_err());
        let mut changed = scene.clone();
        changed.name = invalid_name.into();
        assert!(changed.validate(&manifest).is_err());
        let mut changed = scene.clone();
        changed.entities[0].name = invalid_name.into();
        assert!(changed.validate(&manifest).is_err());
    }
}

#[test]
fn shared_transform_semantics_match_scene_at_f32_boundaries() {
    let (manifest, scene) = documents();
    let template = scene.entities[0].transform.clone();
    let above_translation = f32::from_bits(1_000_000.0f32.to_bits() + 1);
    let above_scale = f32::from_bits(10_000.0f32.to_bits() + 1);
    for axis in 0..3 {
        for value in [-1e6, 1e6, -0.0, 0.0] {
            let mut transform = template.clone();
            transform.translation[axis] = value;
            assert!(transform.validate().is_ok());
        }
        for value in [
            above_translation,
            -above_translation,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let mut transform = template.clone();
            transform.translation[axis] = value;
            assert!(transform.validate().is_err());
        }
        for value in [f32::from_bits(1), 1e-7, 1e4] {
            let mut transform = template.clone();
            transform.scale[axis] = value;
            assert!(transform.validate().is_ok());
            let mut changed = scene.clone();
            changed.entities[0].transform = transform;
            assert!(changed.validate(&manifest).is_ok());
        }
        for value in [
            0.0,
            -0.0,
            -f32::from_bits(1),
            above_scale,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let mut transform = template.clone();
            transform.scale[axis] = value;
            assert!(transform.validate().is_err());
        }
    }
    // Adjacent representable w components straddle each norm tolerance edge.
    for (w, accepted) in [
        (0.999f32, true),
        (f32::from_bits(0.999f32.to_bits() - 1), false),
        (f32::from_bits(1.001f32.to_bits() - 1), true),
        (1.001f32, false),
        (1.0005f32, true), // Valid v1; deliberately not the old MCP 1e-5 rule.
        (0.0, false),
    ] {
        let mut transform = template.clone();
        transform.rotation[3] = w;
        let before = transform.clone();
        assert_eq!(transform.validate().is_ok(), accepted, "w={w}");
        assert_eq!(transform, before);
        let mut changed = scene.clone();
        changed.entities[0].transform = transform;
        assert_eq!(changed.validate(&manifest).is_ok(), accepted, "w={w}");
    }
    for axis in 0..4 {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
            let mut transform = template.clone();
            transform.rotation[axis] = value;
            assert!(transform.validate().is_err());
        }
    }
}

#[test]
fn document_numeric_decode_and_roundtrip_are_stored_f32_semantics() {
    let (manifest, mut scene) = documents();
    scene.entities[0].transform.scale[0] = f32::from_bits(1);
    scene.entities[0].transform.rotation[3] = 1.0005;
    let sprite = scene.entities[0].sprite.clone();
    let json = scene.to_json(&manifest).unwrap();
    let restored = Scene::parse(&json, &manifest).unwrap();
    assert_eq!(restored, scene);
    assert_eq!(restored.entities[0].sprite, sprite);
    assert_eq!(restored.entities[0].transform.scale[0].to_bits(), 1);
    for number in ["1e39", "1e999", "1e-100", "-1e-100"] {
        let mut changed = scene.clone();
        let transform_json =
            format!("{{\"translation\":[0,0,0],\"rotation\":[0,0,0,1],\"scale\":[{number},1,1]}}");
        // Direct f32 decode may overflow/underflow. Shared semantic validation
        // is still required; deserializing alone is not an acceptance check.
        match serde_json::from_str::<Transform>(&transform_json) {
            Ok(transform) => {
                assert!(transform.validate().is_err(), "{number}");
                changed.entities[0].transform = transform;
                assert!(changed.to_json(&manifest).is_err());
            }
            Err(_) => assert!(matches!(number, "1e39" | "1e999")),
        }
    }
    let mut transform: Transform = serde_json::from_str(
        r#"{"translation":[1e-100,-1e-100,1000000.01],"rotation":[0,0,0,1],"scale":[1,1,1]}"#,
    )
    .unwrap();
    // Document-v1 parses f32 directly: tiny translations round to zero and
    // 1000000.01 rounds to the representable 1e6. Do not silently change v1.
    assert_eq!(transform.translation, [0.0, -0.0, 1e6]);
    assert!(transform.validate().is_ok());
    transform.scale[0] = 0.0;
    assert!(transform.validate().is_err());
}

#[test]
fn rejects_invalid_numbers_and_paths() {
    let (manifest, scene) = documents();
    for value in [f32::NAN, f32::INFINITY, 1_000_001.0] {
        let mut changed = scene.clone();
        changed.entities[0].transform.translation[0] = value;
        assert!(changed.to_json(&manifest).is_err());
    }
    for value in [0.0, -1.0, 10_001.0, f32::NAN] {
        let mut changed = scene.clone();
        changed.entities[0].transform.scale[0] = value;
        assert!(changed.validate(&manifest).is_err());
    }
    let mut changed = scene.clone();
    changed.entities[0].transform.rotation = [0.0; 4];
    assert!(changed.validate(&manifest).is_err());
    for value in [0.0, -1.0, 10_001.0, f32::INFINITY] {
        let mut changed = scene.clone();
        changed.entities[0].sprite.as_mut().unwrap().size[0] = value;
        assert!(changed.validate(&manifest).is_err());
    }
    for value in [-0.1, 1.1, f32::NAN] {
        let mut changed = scene.clone();
        changed.entities[0].sprite.as_mut().unwrap().tint[0] = value;
        assert!(changed.validate(&manifest).is_err());
    }
    for path in [
        "",
        "/root",
        "a//b",
        "a/../b",
        "./a",
        "a\\b",
        "C:a",
        "a/CON.txt",
        "LPT¹.txt",
        "aux",
        "a.",
        "a ",
        "a?b",
        "a\0b",
    ] {
        assert!(validate_relative_path(path).is_err(), "{path:?}");
    }
    assert!(validate_relative_path(&"a".repeat(241)).is_err());
    assert!(validate_relative_path("assets/цвет.png").is_ok());
}

#[test]
fn schema7_rotation_scale_and_shape_validate_and_reject_old_schema() {
    let (manifest, _) = documents();
    let player = Uuid::from_u128(1);
    let ramp = Uuid::from_u128(2);
    let mut player_body =
        Body3DDocument::box_body(player, "Player", [0.5, 1.0, 0.5], [0.0, 1.0, 0.0], true);
    player_body.shape = ColliderShape3D::Capsule;
    let mut ramp_body =
        Body3DDocument::box_body(ramp, "Ramp", [2.0, 0.2, 4.0], [0.0, 1.0, 5.0], false);
    let angle = 18.0_f32.to_radians() * 0.5;
    ramp_body.rotation_xyzw = [angle.sin(), 0.0, 0.0, angle.cos()];
    ramp_body.scale = [1.0, 1.0, 1.25];

    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(44),
        name: "Schema7".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            bodies: vec![player_body.clone(), ramp_body],
            triggers: Vec::new(),
            character: player,
            speed: 5.0,
            gravity: 9.81,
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
        }),
    };
    assert!(scene.validate(&manifest).is_ok());
    let json = scene.to_json(&manifest).unwrap();
    let roundtrip = Scene::parse(&json, &manifest).unwrap();
    assert_eq!(roundtrip, scene);

    // Schema 6 rejects non-identity rotation/scale or non-Box shapes.
    scene.schema_version = 6;
    assert!(scene.validate(&manifest).is_err());

    // Schema 7 rejects unnormalized quaternion and non-positive scale.
    scene.schema_version = SCENE_SCHEMA_VERSION;
    scene.scene3d.as_mut().unwrap().bodies[1].rotation_xyzw = [0.0, 0.0, 0.0, 0.0];
    assert!(scene.validate(&manifest).is_err());
    scene.scene3d.as_mut().unwrap().bodies[1].rotation_xyzw = default_identity_quat();
    scene.scene3d.as_mut().unwrap().bodies[1].scale = [1.0, 0.0, 1.0];
    assert!(scene.validate(&manifest).is_err());
    scene.scene3d.as_mut().unwrap().bodies[1].scale = default_unit_scale();
    // Non-uniform scale also rejects Sphere collider when axes differ? No, allowed on Box/Capsule/Sphere with positive scale, validated here.
    assert!(scene.validate(&manifest).is_ok());
}

#[test]
fn schema8_movers_tags_active_and_trigger_actions_validate_and_reject_bad_inputs() {
    let (manifest, _) = documents();
    let player_id = Uuid::from_u128(1);
    let gate_id = Uuid::from_u128(2);
    let elevator_id = Uuid::from_u128(3);
    let switch_id = Uuid::from_u128(4);

    let mut elevator = Body3DDocument::box_body(
        elevator_id,
        "Elevator",
        [2.0, 0.25, 2.0],
        [0.0, 0.5, 4.0],
        false,
    );
    elevator.tags = vec!["platform".into(), "moving".into()];
    elevator.mover = Some(Mover3DDocument::Linear {
        delta: [0.0, 4.0, 0.0],
        speed: 1.5,
        ping_pong: true,
    });

    let mut gate =
        Body3DDocument::box_body(gate_id, "Gate", [1.5, 2.0, 0.25], [0.0, 2.0, 8.0], false);
    gate.active = true;
    gate.tags = vec!["door".into()];

    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(10),
        name: "schema8".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            bodies: vec![
                Body3DDocument::box_body(
                    player_id,
                    "Player",
                    [0.5, 1.0, 0.5],
                    [0.0, 1.0, 0.0],
                    true,
                ),
                elevator,
                gate,
            ],
            triggers: vec![Trigger3DDocument {
                id: switch_id,
                name: "GateSwitch".into(),
                kind: TriggerKind::Interactive,
                half_extents: [1.0, 1.0, 1.0],
                center: [-1.5, 1.0, 6.0],
                tags: vec!["switch".into()],
                action: Some(TriggerActionDocument::ToggleBodyActive {
                    target_body: gate_id,
                }),
            }],
            character: player_id,
            speed: 5.0,
            gravity: 9.81,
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
        }),
    };
    assert!(scene.validate(&manifest).is_ok());

    // Old schema version rejects schema-8 mover/trigger kind.
    scene.schema_version = 7;
    assert!(scene.validate(&manifest).is_err());
    scene.schema_version = SCENE_SCHEMA_VERSION;

    // Dynamic body cannot carry a mover.
    scene.scene3d.as_mut().unwrap().bodies[0].mover = Some(Mover3DDocument::Rotate {
        axis: [0.0, 1.0, 0.0],
        angular_speed_deg: 45.0,
    });
    assert!(scene.validate(&manifest).is_err());
    scene.scene3d.as_mut().unwrap().bodies[0].mover = None;

    // Action referencing unknown body is rejected.
    scene.scene3d.as_mut().unwrap().triggers[0].action =
        Some(TriggerActionDocument::TriggerMover {
            target_body: Uuid::from_u128(999),
        });
    assert!(scene.validate(&manifest).is_err());
}

#[test]
fn schema9_lights_atmosphere_particles_and_audio_emitters_validate() {
    let (mut manifest, _) = documents();
    let player_id = Uuid::from_u128(1);
    let wav_id = Uuid::from_u128(55);
    manifest.assets.push(AssetDefinition {
        id: wav_id,
        path: "assets/hum.wav".into(),
    });
    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(99),
        name: "schema9".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            bodies: vec![Body3DDocument::box_body(
                player_id,
                "Player",
                [0.5, 1.0, 0.5],
                [0.0, 1.0, 0.0],
                true,
            )],
            triggers: Vec::new(),
            character: player_id,
            speed: 5.0,
            gravity: 9.81,
            camera: None,
            light: None,
            lights: vec![SceneLight3DDocument {
                id: Uuid::from_u128(101),
                name: "KeySpot".into(),
                kind: SceneLightKind3D::Spot,
                position: [2.0, 4.0, 2.0],
                direction: [0.0, -1.0, 0.0],
                color: [1.0, 0.85, 0.6],
                intensity: 12.0,
                radius: 15.0,
                inner_cone_deg: 18.0,
                outer_cone_deg: 36.0,
            }],
            atmosphere: Some(Atmosphere3DDocument {
                fog_density: 0.015,
                fog_start: 6.0,
                fog_height_falloff: 0.12,
                ..Atmosphere3DDocument::default()
            }),
            audio_emitters: vec![AudioEmitter3DDocument {
                id: Uuid::from_u128(102),
                name: "Hum".into(),
                audio_asset: wav_id,
                center: [0.0, 1.0, 4.0],
                radius: 18.0,
                volume: 0.7,
                bus: AudioBus3D::AmbientMusic,
                looped: true,
                autoplay: true,
            }],
            particle_emitters: vec![ParticleEmitter3DDocument {
                id: Uuid::from_u128(103),
                name: "Sparks".into(),
                center: [0.0, 1.5, 2.0],
                rate: 24.0,
                lifetime: 1.4,
                speed: 2.5,
                spread: 0.6,
                size: 0.14,
                color_start: [1.0, 0.7, 0.2, 1.0],
                color_end: [1.0, 0.2, 0.05, 0.0],
                gravity: -3.0,
            }],
            air_density: None,
            world_origin: None,
            terrain: None,
            waters: Vec::new(),
        }),
    };
    assert!(scene.validate(&manifest).is_ok());

    scene.schema_version = 8;
    assert!(scene.validate(&manifest).is_err());
}

#[test]
fn schema10_si_physics_fields_validate_and_reject_invalid_values() {
    let (manifest, _) = documents();
    let player_id = Uuid::from_u128(1);
    let mut crate_body = Body3DDocument::box_body(
        Uuid::from_u128(2),
        "Crate",
        [0.5, 0.5, 0.5],
        [2.0, 0.5, 0.0],
        true,
    );
    crate_body.material = Some(PhysicsMaterialPreset::Steel);
    crate_body.mass_kg = Some(42.0);
    crate_body.restitution = Some(0.45);
    crate_body.friction = Some([0.5, 0.35]);

    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(10),
        name: "schema10".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            bodies: vec![
                Body3DDocument::box_body(
                    player_id,
                    "Player",
                    [0.5, 1.0, 0.5],
                    [0.0, 1.0, 0.0],
                    true,
                ),
                crate_body,
            ],
            triggers: Vec::new(),
            character: player_id,
            speed: 5.0,
            gravity: 9.80665,
            camera: None,
            light: None,
            lights: Vec::new(),
            atmosphere: None,
            audio_emitters: Vec::new(),
            particle_emitters: Vec::new(),
            air_density: Some(0.0),
            world_origin: None,
            terrain: None,
            waters: Vec::new(),
        }),
    };
    assert!(scene.validate(&manifest).is_ok());
    let json = scene.to_json(&manifest).unwrap();
    let parsed = Scene::parse(&json, &manifest).unwrap();
    assert_eq!(parsed, scene);

    scene.schema_version = 9;
    assert!(scene.validate(&manifest).is_err());
    scene.schema_version = SCENE_SCHEMA_VERSION;

    scene.scene3d.as_mut().unwrap().bodies[1].mass_kg = Some(0.0);
    assert!(scene.validate(&manifest).is_err());
    scene.scene3d.as_mut().unwrap().bodies[1].mass_kg = Some(42.0);

    scene.scene3d.as_mut().unwrap().bodies[1].friction = Some([0.2, 0.5]);
    assert!(scene.validate(&manifest).is_err());
    scene.scene3d.as_mut().unwrap().bodies[1].friction = Some([0.5, 0.35]);

    scene.scene3d.as_mut().unwrap().air_density = Some(-0.1);
    assert!(scene.validate(&manifest).is_err());
}

#[test]
fn schema11_world_origin_terrain_and_water_validate_and_roundtrip() {
    let (manifest, _) = documents();
    let player_id = Uuid::from_u128(1);
    let terrain_id = Uuid::from_u128(201);
    let water_id = Uuid::from_u128(202);
    let mut scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: Uuid::from_u128(11),
        name: "schema11".into(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            bodies: vec![Body3DDocument::box_body(
                player_id,
                "Player",
                [0.5, 1.0, 0.5],
                [0.0, 5.0, 0.0],
                true,
            )],
            triggers: Vec::new(),
            character: player_id,
            speed: 5.0,
            gravity: 9.80665,
            camera: None,
            light: None,
            lights: Vec::new(),
            atmosphere: None,
            audio_emitters: Vec::new(),
            particle_emitters: Vec::new(),
            air_density: None,
            world_origin: Some(WorldOrigin3DDocument {
                world_offset_m: [20_000.0, 0.0, -20_000.0],
                shift_threshold_m: 512.0,
            }),
            terrain: Some(TerrainDocument {
                id: terrain_id,
                name: "ValleyTerrain".into(),
                origin: [-64.0, 0.0, -64.0],
                grid_width: 17,
                grid_depth: 17,
                cell_size_m: 8.0,
                height_scale_m: 40.0,
                heights_u16: vec![1024; 17 * 17],
                splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 17 * 17],
                hole_mask: vec![0; 17 * 17],
                layers: vec![TerrainLayerMaterial {
                    name: "Grass".into(),
                    albedo: [0.25, 0.45, 0.18],
                    roughness: 0.85,
                    metallic: 0.0,
                    uv_scale: 0.2,
                    height_contrast: 2.0,
                    slope_rock_weight: 0.15,
                }],
            }),
            waters: vec![WaterVolumeDocument {
                id: water_id,
                name: "Ocean".into(),
                is_ocean: true,
                level_y: 2.0,
                center_xz: [0.0, 0.0],
                half_extents_xz: [4000.0, 4000.0],
                absorption: [0.35, 0.09, 0.05],
                deep_color: [0.02, 0.12, 0.22],
                shallow_color: [0.12, 0.48, 0.56],
                wave_amplitude: 0.35,
                wave_wavelength: 18.0,
                wave_speed: 3.2,
                foam_depth_m: 0.85,
            }],
        }),
    };
    assert!(scene.validate(&manifest).is_ok());
    let json = scene.to_json(&manifest).unwrap();
    let roundtrip = Scene::parse(&json, &manifest).unwrap();
    assert_eq!(roundtrip, scene);

    scene.schema_version = 10;
    assert!(scene.validate(&manifest).is_err());
}

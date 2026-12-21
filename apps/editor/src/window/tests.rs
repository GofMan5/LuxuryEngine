use super::*;
use luxury_render::{SpriteScene, SpriteTexture};
use luxury_runtime::{Move3D, World3D, scene3d_meshes::ModelRenderCache};
use luxury_scene::ProjectOwner;
use std::path::Path;
use winit::{
    event::ElementState,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

#[test]
fn sprite_scene_extraction_tracks_gateway_edits_without_window() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let root = std::env::temp_dir().join(format!("luxury-editor-2d-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    for file in ["luxury.project.json", "main.scene.json", "checker.png"] {
        std::fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let session = Uuid::from_u128(1);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let project = LoadedProject {
        manifest: gateway.manifest().clone(),
        scene: gateway.scene().clone(),
        models: Vec::new(),
        audio: Vec::new(),
    };
    let catalog = luxury_scene::texture_catalog(&project, &root).unwrap();
    let (scene, _camera) = {
        let (quads, camera) = extract_2d_quads_and_camera(&gateway, &catalog).unwrap();
        let textures = catalog
            .textures
            .iter()
            .map(|texture| SpriteTexture {
                width: texture.width,
                height: texture.height,
                rgba: texture.rgba.clone(),
            })
            .collect();
        (SpriteScene { textures, quads }, camera)
    };
    assert_eq!(scene.textures.len(), 1);
    assert!(!scene.quads.is_empty());

    let entity = gateway.scene().entities[0].clone();
    let mut moved = entity.transform;
    moved.translation[0] += 2.0;
    let scene_id = gateway.scene_id();
    gateway
        .apply(
            luxury_scene::Actor::Gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(99),
            &[luxury_scene::Operation::SetTransform {
                entity_id: entity.id,
                local_transform: moved,
            }],
        )
        .unwrap();
    let (updated_quads, _) = extract_2d_quads_and_camera(&gateway, &catalog).unwrap();
    assert_ne!(updated_quads[0].corners, scene.quads[0].corners);
}

#[test]
fn scene3d_editor_projection_builds_depth_quads_and_updates_on_body_edit() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!("luxury-editor-3d-proj-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    for file in ["luxury.project.json", "main.scene.json"] {
        std::fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let session = Uuid::from_u128(1);
    let mut gateway = ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene3d = gateway.scene().scene3d.as_ref().unwrap();
    let character_id = scene3d.character;
    let world = World3D::from_scene(scene3d).unwrap();
    let mut cache = ModelRenderCache::new();
    let before = build_3d_editor_frame(
        &mut cache,
        &world,
        gateway.models(),
        2.0,
        Some(character_id),
        None,
    )
    .unwrap();
    assert!(!before.boxes.quads.is_empty());

    let body = scene3d
        .bodies
        .iter()
        .find(|b| b.id == character_id)
        .unwrap()
        .clone();
    let mut moved = body.center;
    moved[0] += 1.5;
    let scene_id = gateway.scene_id();
    gateway
        .apply(
            luxury_scene::Actor::Gui,
            session,
            scene_id,
            0,
            Uuid::from_u128(100),
            &[luxury_scene::Operation::SetBody3D {
                body_id: body.id,
                name: None,
                half_extents: None,
                center: Some(moved),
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
    let updated_world = World3D::from_scene(gateway.scene().scene3d.as_ref().unwrap()).unwrap();
    let after = build_3d_editor_frame(
        &mut cache,
        &updated_world,
        gateway.models(),
        2.0,
        Some(character_id),
        None,
    )
    .unwrap();
    assert_ne!(before.boxes.quads, after.boxes.quads);
}

#[test]
fn play_3d_session_in_editor_drives_gltf_locomotion_and_reset() {
    let mut keys = EditorPlayKeys::default();
    assert!(keys.handle_key(
        PhysicalKey::Code(KeyCode::KeyD),
        &Key::Character("d".into()),
        ElementState::Pressed,
        false,
    ));
    assert!(keys.handle_key(
        PhysicalKey::Code(KeyCode::Space),
        &Key::Named(NamedKey::Space),
        ElementState::Pressed,
        false,
    ));
    let first = keys.take_move3d();
    assert_eq!(
        first,
        Move3D {
            right: true,
            jump: true,
            ..Move3D::default()
        }
    );
    assert_eq!(
        keys.take_move3d(),
        Move3D {
            right: true,
            jump: false,
            ..Move3D::default()
        }
    );

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-walk-project");
    let project = luxury_scene::load_project(&root).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let mut session = PlaySession3D::new(scene3d).unwrap();
    let initial = EditorFrame3D::from_play(session.frame(&project.models, 16.0 / 9.0).unwrap());
    assert!(!initial.meshes.is_empty());
    assert!(initial.lighting.is_some());
    assert!(initial.shadow.is_some());

    for _ in 0..20 {
        let input = keys.take_move3d();
        session
            .advance(luxury_runtime::play3d::STEP, input)
            .unwrap();
    }
    let walked = EditorFrame3D::from_play(session.frame(&project.models, 16.0 / 9.0).unwrap());
    assert_ne!(walked.meshes, initial.meshes);

    keys.clear();
    session.restart().unwrap();
    let restarted = EditorFrame3D::from_play(session.frame(&project.models, 16.0 / 9.0).unwrap());
    assert_eq!(restarted.meshes, initial.meshes);
    assert_eq!(restarted.shadow, initial.shadow);
}

#[test]
fn editor_frame3d_includes_schema11_terrain_water_and_lighting() {
    use crate::picking3d::GizmoMode;
    use luxury_scene::{
        Body3DDocument, Camera3DDocument, ColliderShape3D, Scene3D, TerrainDocument,
        TerrainLayerMaterial, WaterVolumeDocument,
    };

    let char_id = Uuid::from_u128(601);
    let scene3d = Scene3D {
        bodies: vec![Body3DDocument {
            id: char_id,
            name: "Player".into(),
            half_extents: [0.4, 0.9, 0.4],
            center: [0.0, 8.0, 0.0],
            dynamic: true,
            asset: None,
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            shape: ColliderShape3D::Capsule,
            active: true,
            tags: vec![],
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }],
        triggers: vec![],
        character: char_id,
        speed: 6.0,
        gravity: 9.80665,
        camera: Some(Camera3DDocument {
            fov_y: 1.0,
            near: 0.1,
            far: 500.0,
            eye: [0.0, 12.0, 14.0],
            forward: [0.0, -0.35, -0.94],
            up: [0.0, 1.0, 0.0],
        }),
        light: None,
        lights: vec![],
        atmosphere: None,
        audio_emitters: vec![],
        particle_emitters: vec![],
        air_density: None,
        world_origin: None,
        terrain: Some(TerrainDocument {
            id: Uuid::from_u128(602),
            name: "EditorTerrain".into(),
            origin: [-64.0, 0.0, -64.0],
            grid_width: 17,
            grid_depth: 17,
            cell_size_m: 8.0,
            height_scale_m: 32.0,
            heights_u16: vec![2048; 17 * 17],
            splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 17 * 17],
            hole_mask: vec![],
            layers: vec![TerrainLayerMaterial {
                name: "Grass".into(),
                albedo: [0.2, 0.5, 0.2],
                roughness: 0.85,
                metallic: 0.0,
                uv_scale: 1.0,
                height_contrast: 1.0,
                slope_rock_weight: 0.0,
            }],
        }),
        waters: vec![WaterVolumeDocument {
            id: Uuid::from_u128(603),
            name: "Ocean".into(),
            is_ocean: true,
            level_y: 0.0,
            center_xz: [0.0, 0.0],
            half_extents_xz: [256.0, 256.0],
            absorption: [0.45, 0.15, 0.1],
            deep_color: [0.02, 0.1, 0.2],
            shallow_color: [0.1, 0.4, 0.45],
            wave_amplitude: 0.35,
            wave_wavelength: 14.0,
            wave_speed: 2.0,
            foam_depth_m: 0.8,
        }],
    };

    let world = World3D::from_scene(&scene3d).unwrap();
    let mut cache = luxury_runtime::scene3d_meshes::ModelRenderCache::new();
    let authoring = super::frame3d::build_3d_editor_frame_with_world(
        &mut cache,
        &world,
        &[],
        16.0 / 9.0,
        Some(char_id),
        GizmoMode::Translate,
        None,
        None,
        &[],
        &[],
        false,
        scene3d.terrain.as_ref(),
        scene3d.waters.first(),
    )
    .unwrap();
    assert!(!authoring.terrain.as_ref().unwrap().nodes.is_empty());
    assert!(authoring.water.is_some());
    assert!(authoring.lighting.is_some());

    let session = PlaySession3D::new(&scene3d).unwrap();
    let from_play = EditorFrame3D::from_play(session.frame(&[], 16.0 / 9.0).unwrap());
    assert!(from_play.terrain.is_some());
    assert!(from_play.water.is_some());
    assert!(from_play.lighting.is_some());
}

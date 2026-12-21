use super::*;
use luxury_render::Backends;
fn parse(args: &[&str]) -> Result<Options, String> {
    Options::parse(args.iter().map(|s| (*s).to_owned()))
}
#[test]
fn held_input_at_a_wall_fades_to_idle() {
    use luxury_player::play3d::PlaySession3D;
    use luxury_runtime::Move3D;

    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let project = luxury_scene::load_project(&root).unwrap();
    let mut scene = project.scene.scene3d.unwrap();
    scene.triggers.clear();
    let mut session = PlaySession3D::new(&scene).unwrap();
    let initial_yaw = session.yaw();

    let right = Move3D {
        right: true,
        ..Move3D::default()
    };

    for _ in 0..25 {
        session.advance(play::STEP, right).unwrap();
    }
    assert_eq!(session.locomotion().walk_weight(), 1.0);
    for _ in 0..300 {
        session.advance(play::STEP, right).unwrap();
    }
    let blocked = session.world().body(scene.character).unwrap().aabb.center();
    assert!(blocked[0] > 0.0 && blocked[0] < 8.0);
    assert_eq!(session.locomotion().walk_weight(), 0.0);
    let jump = Move3D {
        jump: true,
        ..Move3D::default()
    };
    session.advance(play::STEP, jump).unwrap();
    assert!(session.world().body(scene.character).unwrap().aabb.center()[1] > blocked[1]);
    assert_eq!(session.locomotion().walk_weight(), 0.0);
    assert_ne!(session.yaw(), initial_yaw);
    session.restart().unwrap();
    assert_eq!(session.yaw(), initial_yaw);
    assert_eq!(session.world().hud().tick, 0);
    assert_eq!(session.locomotion().walk_weight(), 0.0);
}

#[test]
fn cli_accepts_only_explicit_supported_options() {
    assert_eq!(parse(&[]).unwrap(), Options::default());
    let options = parse(&["--smoke", "--backend", "vulkan"]).unwrap();
    assert!(options.smoke);
    assert_eq!(options.backends(), Backends::VULKAN);
    assert_eq!(
        parse(&["--quality", "ultra"]).unwrap().quality(),
        luxury_render::RenderQuality::ultra()
    );
    assert_eq!(
        parse(&["--quality", "standard"]).unwrap().quality(),
        luxury_render::RenderQuality::standard()
    );
    assert!(parse(&["--quality", "bogus"]).is_err());
    assert_eq!(
        parse(&["--project", "p", "--connect", "127.0.0.1:7777"])
            .unwrap()
            .connect
            .as_deref(),
        Some("127.0.0.1:7777")
    );
    assert!(parse(&["--connect", "127.0.0.1:7777"]).is_err());
    assert!(parse(&["--project", "p", "--connect", "badhost"]).is_err());
    assert_eq!(
        parse(&["--validate-project", "projects/Люкс demo"])
            .unwrap()
            .validate_project,
        Some("projects/Люкс demo".into())
    );
    assert_eq!(
        parse(&["--project", "Люкс", "--smoke"]).unwrap().project,
        Some("Люкс".into())
    );
    let options = parse(&["--mcp-stdio", "--project", "Люкс"]).unwrap();
    assert!(options.mcp_stdio);
    assert_eq!(options.project, Some("Люкс".into()));
    let options = parse(&["--runtime-smoke", "--project", "Люкс"]).unwrap();
    assert!(options.runtime_smoke);
    assert_eq!(options.project, Some("Люкс".into()));
    let options = parse(&["--simulate-game", "--project", "Люкс"]).unwrap();
    assert!(options.simulate_game);
    assert_eq!(options.project, Some("Люкс".into()));
    assert!(
        parse(&["--project", ".", "--smoke", "--no-audio"])
            .unwrap()
            .no_audio
    );
    for args in [
        vec!["--no-audio"],
        vec!["--project", ".", "--no-audio", "--no-audio"],
        vec!["--project", ".", "--simulate-game", "--no-audio"],
        vec!["--project", ".", "--mcp-stdio", "--no-audio"],
        vec!["--backend"],
        vec!["--backend", "bogus"],
        vec!["--smoke", "--smoke"],
        vec!["--backend", "auto", "--backend", "dx12"],
        vec!["--shell"],
        vec!["--project"],
        vec!["--project", ""],
        vec!["--project", "--smoke"],
        vec!["--project", ".", "--project", "."],
        vec!["--validate-project", ".", "--project", "."],
        vec!["--validate-project"],
        vec!["--validate-project", ""],
        vec!["--validate-project", "--smoke"],
        vec!["--validate-project", ".", "--smoke"],
        vec!["--backend", "auto", "--validate-project", "."],
        vec!["--validate-project", ".", "--validate-project", "."],
        vec!["--mcp-stdio"],
        vec!["--mcp-stdio", "--project"],
        vec!["--mcp-stdio", "--project", ""],
        vec!["--mcp-stdio", "--project", ".", "--smoke"],
        vec!["--mcp-stdio", "--project", ".", "--backend", "auto"],
        vec!["--mcp-stdio", "--project", ".", "--validate-project", "."],
        vec!["--mcp-stdio", "--mcp-stdio", "--project", "."],
        vec!["--runtime-smoke"],
        vec!["--runtime-smoke", "--project"],
        vec!["--runtime-smoke", "--project", ""],
        vec!["--runtime-smoke", "--project", ".", "--smoke"],
        vec!["--runtime-smoke", "--project", ".", "--backend", "auto"],
        vec![
            "--runtime-smoke",
            "--project",
            ".",
            "--validate-project",
            ".",
        ],
        vec!["--runtime-smoke", "--project", ".", "--mcp-stdio"],
        vec!["--runtime-smoke", "--runtime-smoke", "--project", "."],
        vec!["--simulate-game"],
        vec!["--simulate-game", "--project"],
        vec!["--simulate-game", "--project", ""],
        vec!["--simulate-game", "--project", ".", "--smoke"],
        vec!["--simulate-game", "--project", ".", "--backend", "auto"],
        vec![
            "--simulate-game",
            "--project",
            ".",
            "--validate-project",
            ".",
        ],
        vec!["--simulate-game", "--project", ".", "--runtime-smoke"],
        vec!["--simulate-game", "--project", ".", "--simulate-project"],
        vec!["--simulate-game", "--project", ".", "--mcp-stdio"],
        vec!["--simulate-game", "--simulate-game", "--project", "."],
    ] {
        assert!(parse(&args).is_err(), "{args:?}");
    }
}

#[test]
fn player_schema11_openworld_emits_terrain_water_and_profiler_trace() {
    use luxury_core::{ProfileCategory, ProfileSpan, ProfilerTimeline};
    use luxury_player::play3d::PlaySession3D;
    use luxury_scene::{
        Body3DDocument, Camera3DDocument, ColliderShape3D, Scene3D, TerrainDocument,
        TerrainLayerMaterial, WaterVolumeDocument,
    };

    let char_id = luxury_scene::Uuid::from_u128(501);
    let scene = Scene3D {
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
            fov_y: 60.0,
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
            id: luxury_scene::Uuid::from_u128(502),
            name: "PlayerTerrain".into(),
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
            id: luxury_scene::Uuid::from_u128(503),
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

    let session = PlaySession3D::new(&scene).unwrap();
    let frame = session.frame(&[], 16.0 / 9.0).unwrap();
    assert!(!frame.terrain.as_ref().unwrap().nodes.is_empty());
    assert!(frame.water.is_some());

    let timeline = ProfilerTimeline::default();
    timeline.record_span(ProfileSpan {
        name: "player.cpu_3d".to_owned(),
        category: ProfileCategory::CpuTask,
        thread_id: 1,
        start_us: 100,
        duration_us: 250,
    });
    let trace = timeline.export_chrome_trace_json();
    assert!(trace.contains("player.cpu_3d"));
}

#[test]
fn migrate_project_cli_requires_project_and_rejects_conflicts() {
    let parse = |args: &[&str]| crate::cli::Options::parse(args.iter().map(|s| (*s).to_owned()));
    let ok = parse(&["--migrate-project", "--project", "samples/cube3d-project"]).unwrap();
    assert!(ok.migrate_project);
    assert!(parse(&["--migrate-project"]).is_err());
    assert!(parse(&["--migrate-project", "--project", "p", "--smoke"]).is_err());
    assert!(parse(&["--migrate-project", "--project", "p", "--cook-cache"]).is_err());
    assert!(parse(&["--migrate-project", "--project", "p", "--mcp-stdio"]).is_err());
    assert!(parse(&["--migrate-project", "--project", "p", "--backend", "vulkan"]).is_err());
    assert!(parse(&["--migrate-project", "--project", "p", "--msaa", "1"]).is_err());
}

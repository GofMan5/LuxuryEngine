//! Real headless process check: CPU runtime projection never reaches GPU/content init.
mod common;
use std::{path::Path, process::Command};

/// Copy a sample project (files and subdirectories, no links) to `to`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn runtime_smoke_projects_sample_without_gpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--runtime-smoke")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("event=runtime_ready"), "{stdout}");
    assert!(stdout.contains("entities=1"), "{stdout}");
    assert!(stdout.contains("roots=1"), "{stdout}");
    assert!(stdout.contains("finite_world_transforms=1"), "{stdout}");
    assert!(stdout.contains("sprites=1"), "{stdout}");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert!(!stdout.contains("GPU:") && !stdout.contains("window_ready"));
}

#[test]
fn game_simulation_collects_goals_wins_and_restarts_without_gpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/collect-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("event=game_simulation_complete"),
        "{stdout}"
    );
    assert!(stdout.contains("schema=4"), "{stdout}");
    assert!(stdout.contains("status=won"), "{stdout}");
    assert!(stdout.contains("goals=2/2"), "{stdout}");
    assert!(stdout.contains("restart_status=playing"), "{stdout}");
    assert!(stdout.contains("restart_goals=0/2"), "{stdout}");
    assert!(stdout.contains("restart_ticks=0"), "{stdout}");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert!(!stdout.contains("GPU:") && !stdout.contains("window_ready"));
}

#[test]
fn game3d_simulation_walks_collides_wins_and_restarts_without_gpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("event=game3d_simulation_complete"),
        "{stdout}"
    );
    assert!(stdout.contains("schema=5"), "{stdout}");
    assert!(stdout.contains("status=won"), "{stdout}");
    assert!(stdout.contains("goals=1/1"), "{stdout}");
    assert!(stdout.contains("restart_status=playing"), "{stdout}");
    assert!(stdout.contains("restart_goals=0/1"), "{stdout}");
    assert!(stdout.contains("restart_ticks=0"), "{stdout}");
    // The character really walked: start at the authored x=0, won near the goal.
    assert!(stdout.contains("start_x=0.000000"), "{stdout}");
    assert!(
        stdout.contains("restart_x=0.000000"),
        "restart must restore the authored x: {stdout}"
    );
    let won_x = stdout
        .split("won_x=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse::<f32>().ok())
        .expect("won_x must be a number");
    assert!((2.5..=4.0).contains(&won_x), "won_x={won_x}");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert!(!stdout.contains("GPU:") && !stdout.contains("window_ready"));
}

/// The authoring-to-standalone closure for 3D: a document produced by the
/// engine-owned command gateway (the same serializer `scene.save` persists
/// with, and the path the MCP adapter drives) is written to a project on
/// disk and played to a win by the standalone CPU harness.
#[test]
fn a_gateway_authored_3d_project_plays_to_a_win_standalone() {
    use luxury_scene::{Actor, Body3DInput, CommandGateway, Operation, ProjectManifest};
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-gateway3d-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let manifest_bytes = std::fs::read(source.join("luxury.project.json")).unwrap();
    let manifest = ProjectManifest::parse(&manifest_bytes).unwrap();
    std::fs::write(root.join("luxury.project.json"), &manifest_bytes).unwrap();
    // Start from an empty 2D document, as the editor/MCP path would.
    let empty = format!(
        "{{\"schema_version\":{ver},\"id\":\"{id}\",\"name\":\"Authored\",\"entities\":[],\"gameplay\":null,\"scene3d\":null}}",
        ver = luxury_scene::SCENE_SCHEMA_VERSION,
        id = "6f7b8c9d-0e1f-4a62-b3c4-d5e6f7a80921"
    );
    let project = luxury_scene::LoadedProject {
        manifest: manifest.clone(),
        scene: luxury_scene::Scene::parse(empty.as_bytes(), &manifest).unwrap(),
        models: Vec::new(),
        audio: Vec::new(),
    };
    let session = luxury_scene::Uuid::from_u128(900);
    let scene_id = project.scene.id;
    let mut gateway = CommandGateway::in_memory(project, session);
    gateway.grant(luxury_scene::Grant::SceneWrite);
    let player = luxury_scene::Uuid::parse_str("7a8c9d0e-1f2a-4b73-c4d5-e6f7a8b90932").unwrap();
    let floor = luxury_scene::Uuid::parse_str("8b9d0e1f-2a3b-4c84-d5e6-f7a8b9c0a436").unwrap();
    let goal = luxury_scene::Uuid::parse_str("0d1f2a3b-4c5d-4ea6-f7a8-b9c0d1e2fa65").unwrap();
    let receipt = gateway
        .apply(
            Actor::Mcp,
            session,
            scene_id,
            0,
            luxury_scene::Uuid::from_u128(1000),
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
                    body_id: floor,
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
                Operation::CreateTrigger3D(luxury_scene::Trigger3DInput {
                    trigger_id: goal,
                    name: "Goal".into(),
                    kind: luxury_scene::TriggerKind::Goal,
                    half_extents: [0.5, 1.0, 0.5],
                    center: [4.0, 1.0, 0.0],
                    tags: Vec::new(),
                    action: None,
                }),
            ],
        )
        .unwrap_or_else(|error| panic!("granted MCP authoring must commit: {error:?}"));
    assert_eq!(receipt.revision_after, 1);
    let bytes = gateway.scene().to_json(gateway.manifest()).unwrap();
    std::fs::write(root.join("main.scene.json"), &bytes).unwrap();
    // The document opens at schema 5 and validates on its own.
    let reloaded = luxury_scene::Scene::parse(&bytes, &manifest).unwrap();
    assert_eq!(reloaded.schema_version, luxury_scene::SCENE_SCHEMA_VERSION);
    assert!(reloaded.scene3d.is_some());

    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("event=game3d_simulation_complete"),
        "{stdout}"
    );
    assert!(stdout.contains("status=won"), "{stdout}");
    assert!(stdout.contains("goals=1/1"), "{stdout}");
    assert!(stdout.contains("restart_x=0.000000"), "{stdout}");
    // Keep the bounded fixture as evidence; no computed-path deletion.
}

#[test]
fn game3d_simulation_refuses_a_2d_project_with_a_clear_message() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/collect-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&root),
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("requires scene3d; use schema_version 5"),
        "{stderr}"
    );
    assert!(output.stdout.is_empty(), "{:?}", output.stdout);
}

/// The project → standalone path for a mesh: the schema-6 sample binds a
/// glTF node to a body and authors a light. The standalone validates it,
/// plays it to a win, and resolves the binding to mesh data without a GPU.
#[test]
fn game3d_simulation_resolves_the_schema_6_sample_mesh_binding() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("schema=6"), "{stdout}");
    assert!(stdout.contains("status=won"), "{stdout}");
    // One bound body, one primitive, the sample's three vertices.
    assert!(
        stdout.contains("event=game3d_meshes frames=1 vertices=3"),
        "{stdout}"
    );
    // The authored light (0.3, −0.8, −0.5) travels with the scene,
    // normalised: 0.3 / √(0.09 + 0.64 + 0.25) ≈ 0.30305.
    assert!(stdout.contains("light=Some(Vec3(0.3030"), "{stdout}");
    // The simulation ended with a restart, which restores the authored
    // forward (+Z) — the facing a fresh standalone run starts with.
    assert!(stdout.contains("facing=Vec3(0.0, 0.0, 1.0)"), "{stdout}");
    // Under real Earth Coulomb traction, walking right to the goal takes
    // 102 ticks (1.02 s) plus 20 frozen ticks, so the presented yaw turns at
    // π/2 rad/s all the way to +X (1.5708 rad). (Restart restores facing
    // but not the presentation.)
    assert!(stdout.contains("yaw=1.5708"), "{stdout}");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
}

/// The standalone plays a document the authoring path produces: the sign
/// rebound to the twin container (what `set_body3d` writes, M7-24) draws
/// both children — two batches, six vertices — and the run still wins.
#[test]
fn standalone_plays_a_rebound_container_mesh() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let dir = std::env::temp_dir().join(format!(
        "luxury-rebound-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    copy_tree(&source, &dir);
    let scene_path = dir.join("main.scene.json");
    let scene = std::fs::read_to_string(&scene_path).unwrap();
    assert!(scene.contains("2f3f1346-2577-43b4-99cf-5e00da8171ad"));
    std::fs::write(
        &scene_path,
        scene.replace(
            "2f3f1346-2577-43b4-99cf-5e00da8171ad",
            "7c4a2e10-9b51-4f6a-8e2d-3d5b7a9c1e02",
        ),
    )
    .unwrap();
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&dir),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("status=won"), "{stdout}");
    assert!(
        stdout.contains("event=game3d_meshes frames=2 vertices=6"),
        "both children of the container: {stdout}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The project → standalone path walks the character's clip (M7-30): the
/// skinned asset's first animation is sampled inside the run's own loop
/// and cross-faded by the locomotion, resolved to vertices — the run
/// reports it walked (peak weight 1), stands idle after the win (the world
/// freezes, the pose fades back), and the posed frame reaches real
/// vertices. A project without a clip reports `clip=none` and still walks.
#[test]
fn standalone_walks_the_character_clip_and_idles_after_the_win() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-walk-project");
    let dir = std::env::temp_dir().join(format!(
        "luxury-walk-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    copy_tree(&source, &dir);
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&dir),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("status=won"), "{stdout}");
    assert!(
        stdout.contains("event=game3d_meshes frames=2 vertices=6"),
        "the skinned player and the rigid sign: {stdout}"
    );
    assert!(
        stdout.contains("event=game3d_locomotion state=idle walk=0.00 walk_peak=1.00 clip=Walk"),
        "walked during the run, idle after the win: {stdout}"
    );
    assert!(
        stdout.contains("clip_time=0.820 clip_vertices=6"),
        "the clip's pose resolved to the skinned vertices: {stdout}"
    );
    std::fs::remove_dir_all(&dir).unwrap();

    // The same run on a project whose character asset has no clip: the
    // locomotion still walks (the bind pose stands in for the clip), and
    // the report says so by name instead of inventing a clip.
    let plain = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let dir = std::env::temp_dir().join(format!(
        "luxury-nowalk-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    copy_tree(&plain, &dir);
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-game3d")
            .arg("--project")
            .arg(&dir),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("event=game3d_locomotion state=idle walk=0.00 walk_peak=1.00 clip=none"),
        "no clip by name, still walked: {stdout}"
    );
    assert!(stdout.contains("clip_vertices=0"), "{stdout}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A binding to a node the asset does not have is refused by name on the
/// project → standalone path; it is never replaced by an empty success.
#[test]
fn game3d_simulation_refuses_a_binding_to_a_missing_node_by_name() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let dir = std::env::temp_dir().join(format!(
        "luxury-badnode-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    copy_tree(&source, &dir);
    let scene_path = dir.join("main.scene.json");
    let scene = std::fs::read_to_string(&scene_path).unwrap();
    assert!(scene.contains("\"node\": 0"), "the sample binds node 0");
    std::fs::write(&scene_path, scene.replace("\"node\": 0", "\"node\": 7")).unwrap();
    // The project does not open at all: the node is checked against the
    // imported model when the project loads, so neither validation nor the
    // simulation reaches a frame — and the refusal names the node.
    for mode in ["--validate-project", "--simulate-game3d"] {
        // `--validate-project` takes its root in the same argument; the
        // simulation takes `--project <root>`.
        let mut command = Command::new(env!("CARGO_BIN_EXE_luxury-player"));
        if mode == "--validate-project" {
            command.arg(mode).arg(&dir);
        } else {
            command.arg(mode).arg("--project").arg(&dir);
        }
        let output = common::output(&mut command);
        assert!(!output.status.success(), "{mode}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("node 7") && stderr.contains(mode),
            "{mode} names the node: {stderr}"
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("game3d_meshes"),
            "{mode}: no mesh line on refusal"
        );
    }
}

#[test]
fn simulation_runs_authored_gameplay_without_gpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let output = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--simulate-project")
            .arg("--project")
            .arg(&root),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("event=simulation_complete"), "{stdout}");
    assert!(stdout.contains("schema=3"), "{stdout}");
    assert!(stdout.contains("ticks=120"), "{stdout}");
    assert!(stdout.contains("move_speed=3.000000"), "{stdout}");
    assert!(stdout.contains("expected_dx=3.600000"), "{stdout}");
    assert!(stdout.contains("player_x=3.599997"), "{stdout}");
    assert!(stdout.contains("camera_span=6.000000"), "{stdout}");
    assert!(stdout.contains("camera_x=3.599997"), "{stdout}");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert!(!stdout.contains("GPU:") && !stdout.contains("window_ready"));
}

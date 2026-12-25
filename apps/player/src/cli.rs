use crate::AppResult;
use luxury_player::play;
use luxury_render::{Backends, MsaaSamples, PresentModePreference, RenderQuality};
use std::time::Duration;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) smoke: bool,
    pub(crate) no_audio: bool,
    pub(crate) hot_reload: bool,
    pub(crate) backend: Option<String>,
    pub(crate) present_mode: Option<String>,
    pub(crate) msaa: Option<u32>,
    pub(crate) quality: Option<String>,
    pub(crate) validate_project: Option<std::path::PathBuf>,
    pub(crate) runtime_smoke: bool,
    pub(crate) simulate_project: bool,
    pub(crate) simulate_game: bool,
    pub(crate) simulate_game3d: bool,
    pub(crate) simulate_story: bool,
    pub(crate) project: Option<std::path::PathBuf>,
    pub(crate) cook_cache: bool,
    pub(crate) migrate_project: bool,
    pub(crate) mcp_stdio: bool,
    pub(crate) connect: Option<String>,
    pub(crate) benchmark_frames: Option<u32>,
}

impl Options {
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--smoke" if !options.smoke => options.smoke = true,
                "--no-audio" if !options.no_audio => options.no_audio = true,
                "--hot-reload" if !options.hot_reload => options.hot_reload = true,
                "--runtime-smoke" if !options.runtime_smoke => options.runtime_smoke = true,
                "--simulate-project" if !options.simulate_project => {
                    options.simulate_project = true;
                }
                "--simulate-game" if !options.simulate_game => options.simulate_game = true,
                "--simulate-game3d" if !options.simulate_game3d => options.simulate_game3d = true,
                "--simulate-story" if !options.simulate_story => options.simulate_story = true,
                "--cook-cache" if !options.cook_cache => options.cook_cache = true,
                "--migrate-project" if !options.migrate_project => {
                    options.migrate_project = true;
                }
                "--mcp-stdio" if !options.mcp_stdio => options.mcp_stdio = true,
                "--validate-project" if options.validate_project.is_none() => {
                    let path = args
                        .next()
                        .ok_or("--validate-project needs a project root")?;
                    if path.is_empty() || path.starts_with("--") {
                        return Err("--validate-project needs a project root".to_owned());
                    }
                    options.validate_project = Some(path.into());
                }
                "--project" if options.project.is_none() => {
                    let path = args.next().ok_or("--project needs a project root")?;
                    if path.is_empty() || path.starts_with("--") {
                        return Err("--project needs a project root".to_owned());
                    }
                    options.project = Some(path.into());
                }
                "--backend" if options.backend.is_none() => {
                    let backend = args.next().ok_or("--backend needs auto, dx12 or vulkan")?;
                    if !matches!(backend.as_str(), "auto" | "dx12" | "vulkan") {
                        return Err(format!("unsupported backend: {backend}"));
                    }
                    options.backend = Some(backend);
                }
                "--present-mode" if options.present_mode.is_none() => {
                    let mode = args
                        .next()
                        .ok_or("--present-mode needs fifo, mailbox or immediate")?;
                    if !matches!(mode.as_str(), "fifo" | "mailbox" | "immediate") {
                        return Err(format!("unsupported present mode: {mode}"));
                    }
                    options.present_mode = Some(mode);
                }
                "--msaa" if options.msaa.is_none() => {
                    let samples = args.next().ok_or("--msaa needs 1 or 4")?;
                    let parsed: u32 = samples
                        .parse()
                        .map_err(|_| format!("unsupported --msaa value: {samples}"))?;
                    if parsed != 1 && parsed != 4 {
                        return Err(format!("--msaa supports 1 or 4, got {parsed}"));
                    }
                    options.msaa = Some(parsed);
                }
                "--quality" if options.quality.is_none() => {
                    let quality = args
                        .next()
                        .ok_or("--quality needs standard, cinematic or ultra")?;
                    if !matches!(quality.as_str(), "standard" | "cinematic" | "ultra") {
                        return Err(format!("unsupported quality preset: {quality}"));
                    }
                    options.quality = Some(quality);
                }
                "--benchmark-frames" if options.benchmark_frames.is_none() => {
                    let count = args
                        .next()
                        .ok_or("--benchmark-frames needs a positive integer")?;
                    let parsed: u32 = count
                        .parse()
                        .map_err(|_| format!("invalid --benchmark-frames count: {count}"))?;
                    if parsed < 8 {
                        return Err("--benchmark-frames requires at least 8 frames".to_owned());
                    }
                    options.benchmark_frames = Some(parsed);
                }
                "--connect" if options.connect.is_none() => {
                    let addr = args.next().ok_or("--connect needs <host:port>")?;
                    if addr.is_empty() || addr.starts_with("--") || !addr.contains(':') {
                        return Err("--connect needs <host:port>".to_owned());
                    }
                    options.connect = Some(addr);
                }
                _ => return Err(format!("unknown or duplicate option: {arg}")),
            }
        }
        if (options.present_mode.is_some() || options.msaa.is_some())
            && (options.validate_project.is_some()
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.cook_cache
                || options.migrate_project
                || options.mcp_stdio)
        {
            return Err(
                "--present-mode/--msaa cannot be combined with headless options".to_owned(),
            );
        }
        if options.benchmark_frames.is_some()
            && (options.project.is_none()
                || options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.cook_cache
                || options.migrate_project
                || options.mcp_stdio
                || options.validate_project.is_some())
        {
            return Err("--benchmark-frames requires a windowed --project run".to_owned());
        }
        if options.hot_reload
            && (options.project.is_none()
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.cook_cache
                || options.migrate_project
                || options.mcp_stdio
                || options.validate_project.is_some())
        {
            return Err("--hot-reload requires a windowed --project run".to_owned());
        }
        if options.no_audio
            && (options.project.is_none()
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.cook_cache
                || options.migrate_project
                || options.mcp_stdio
                || options.validate_project.is_some())
        {
            return Err("--no-audio requires a windowed --project run".to_owned());
        }
        if options.connect.is_some()
            && (options.project.is_none()
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.cook_cache
                || options.migrate_project
                || options.mcp_stdio
                || options.validate_project.is_some())
        {
            return Err("--connect requires a windowed --project run".to_owned());
        }
        if options.validate_project.is_some()
            && (options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.project.is_some())
        {
            return Err("--validate-project cannot be combined with GPU options".to_owned());
        }
        if options.runtime_smoke {
            if options.project.is_none() {
                return Err("--runtime-smoke needs --project <root>".to_owned());
            }
            if options.smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
            {
                return Err("--runtime-smoke cannot be combined with GPU options".to_owned());
            }
        }
        if options.simulate_project {
            if options.project.is_none() {
                return Err("--simulate-project needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.mcp_stdio
            {
                return Err(
                    "--simulate-project cannot be combined with GPU, MCP or validation options"
                        .to_owned(),
                );
            }
        }
        if options.simulate_game {
            if options.project.is_none() {
                return Err("--simulate-game needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.mcp_stdio
            {
                return Err(
                    "--simulate-game cannot be combined with GPU, MCP or validation options"
                        .to_owned(),
                );
            }
        }
        if options.simulate_game3d {
            if options.project.is_none() {
                return Err("--simulate-game3d needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.mcp_stdio
            {
                return Err(
                    "--simulate-game3d cannot be combined with GPU, MCP or validation options"
                        .to_owned(),
                );
            }
        }
        if options.simulate_story {
            if options.project.is_none() {
                return Err("--simulate-story needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.mcp_stdio
            {
                return Err(
                    "--simulate-story cannot be combined with GPU, MCP or other simulate options"
                        .to_owned(),
                );
            }
        }
        if options.cook_cache {
            if options.project.is_none() {
                return Err("--cook-cache needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.migrate_project
                || options.mcp_stdio
            {
                return Err(
                    "--cook-cache cannot be combined with GPU, MCP or other headless options"
                        .to_owned(),
                );
            }
        }
        if options.migrate_project {
            if options.project.is_none() {
                return Err("--migrate-project needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.validate_project.is_some()
                || options.cook_cache
                || options.mcp_stdio
            {
                return Err(
                    "--migrate-project cannot be combined with GPU, MCP or other headless options"
                        .to_owned(),
                );
            }
        }
        if options.mcp_stdio {
            if options.project.is_none() {
                return Err("--mcp-stdio needs --project <root>".to_owned());
            }
            if options.smoke
                || options.runtime_smoke
                || options.simulate_project
                || options.simulate_game
                || options.simulate_game3d
                || options.backend.is_some()
                || options.validate_project.is_some()
            {
                return Err(
                    "--mcp-stdio cannot be combined with GPU, smoke or validate options".to_owned(),
                );
            }
        }
        Ok(options)
    }

    pub(crate) fn backends(&self) -> Backends {
        match self.backend.as_deref() {
            Some("dx12") => Backends::DX12,
            Some("vulkan") => Backends::VULKAN,
            _ => Backends::VULKAN | Backends::DX12,
        }
    }

    pub(crate) fn present_mode(&self) -> PresentModePreference {
        match self.present_mode.as_deref() {
            Some("mailbox") => PresentModePreference::Mailbox,
            Some("immediate") => PresentModePreference::Immediate,
            _ => PresentModePreference::Fifo,
        }
    }

    pub(crate) fn msaa(&self) -> MsaaSamples {
        match self.msaa {
            Some(1) => MsaaSamples::X1,
            _ => MsaaSamples::X4,
        }
    }

    pub(crate) fn quality(&self) -> RenderQuality {
        match self.quality.as_deref() {
            Some("standard") => RenderQuality::standard(),
            Some("ultra") => RenderQuality::ultra(),
            _ => RenderQuality::cinematic(),
        }
    }
}

// CPU-only authored-gameplay harness: no window, GPU, input device or filesystem writes.
pub(crate) fn simulate_project(root: &std::path::Path) -> AppResult<()> {
    const TICKS: u32 = 120;
    let step = Duration::from_millis(10);
    let project =
        luxury_scene::load_project(root).map_err(|e| format!("--simulate-project: {e}"))?;
    let gameplay = project
        .scene
        .gameplay
        .clone()
        .ok_or("--simulate-project requires scene gameplay; use schema_version 2")?;
    let runtime =
        luxury_runtime::RuntimeWorld::from_project(&project).map_err(|error| error.to_string())?;
    let start = runtime
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix")?;
    let start_x = start[3][0];
    let max_steps = std::num::NonZeroU32::new(8).ok_or("invalid fixed-step configuration")?;
    let mut runner =
        luxury_runtime::RuntimeRunner::new(runtime, step, Duration::from_millis(100), max_steps)
            .map_err(|error| error.to_string())?;
    runner
        .world_mut()
        .set_move_input(luxury_runtime::MoveInput::from_digital(
            false, true, false, false,
        ));
    for _ in 0..TICKS {
        runner.advance(step).map_err(|error| error.to_string())?;
    }
    if runner.tick() != u64::from(TICKS) {
        return Err(format!(
            "simulation committed {} ticks instead of {TICKS}",
            runner.tick()
        )
        .into());
    }
    let view = runner
        .world()
        .camera_view()
        .map_err(|error| error.to_string())?
        .ok_or("gameplay did not produce an active camera view")?;
    let end = runner
        .world()
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix after simulation")?;
    let end_x = end[3][0];
    let end_y = end[3][1];
    let expected_dx = gameplay.move_speed * TICKS as f32 * step.as_secs_f32();
    let actual_dx = end_x - start_x;
    if !end.iter().flatten().all(|value| value.is_finite())
        || (actual_dx - expected_dx).abs() > 1e-3
    {
        return Err(
            format!("player moved {actual_dx} m instead of expected {expected_dx} m").into(),
        );
    }
    if !view.center.iter().all(|value| value.is_finite())
        || (view.vertical_span - gameplay.camera.vertical_span).abs() > 1e-6
    {
        return Err("camera view is non-finite or has an unexpected span".into());
    }
    if view.entity_id == gameplay.player
        && ((view.center[0] - end_x).abs() > 1e-4 || (view.center[1] - end_y).abs() > 1e-4)
    {
        return Err("camera center does not follow the authored player entity".into());
    }
    println!(
        "event=simulation_complete schema={} project={} scene={} player={} ticks={} move_speed={:.6} player_x={:.6} player_y={:.6} expected_dx={:.6} camera_entity={} camera_span={:.6} camera_x={:.6} camera_y={:.6}",
        project.scene.schema_version,
        runner.world().project_id(),
        runner.world().scene_id(),
        gameplay.player,
        runner.tick(),
        gameplay.move_speed,
        end_x,
        end_y,
        expected_dx,
        view.entity_id,
        view.vertical_span,
        view.center[0],
        view.center[1]
    );
    Ok(())
}

pub(crate) fn status_label(status: luxury_runtime::GameStatus) -> &'static str {
    match status {
        luxury_runtime::GameStatus::Playing => "playing",
        luxury_runtime::GameStatus::Won => "won",
        luxury_runtime::GameStatus::Lost => "lost",
    }
}

// CPU-only acceptance for authored goals/hazards: no window, GPU, input device or writes.
pub(crate) fn simulate_game(root: &std::path::Path) -> AppResult<()> {
    const STEP_MILLIS: u64 = 10;
    const MAX_TICKS: u32 = 600;
    let step = Duration::from_millis(STEP_MILLIS);
    let project = luxury_scene::load_project(root).map_err(|e| format!("--simulate-game: {e}"))?;
    let gameplay = project
        .scene
        .gameplay
        .clone()
        .ok_or("--simulate-game requires scene gameplay; use schema_version 4")?;
    let runtime =
        luxury_runtime::RuntimeWorld::from_project(&project).map_err(|error| error.to_string())?;
    if runtime.goals_total() == 0 {
        return Err("--simulate-game requires at least one goal trigger".into());
    }
    let start = runtime
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix")?;
    let start_x = start[3][0];
    let max_steps = std::num::NonZeroU32::new(8).ok_or("invalid fixed-step configuration")?;
    let mut runner =
        luxury_runtime::RuntimeRunner::new(runtime, step, Duration::from_millis(100), max_steps)
            .map_err(|error| error.to_string())?;
    runner
        .world_mut()
        .set_move_input(luxury_runtime::MoveInput::from_digital(
            false, true, false, false,
        ));
    for _ in 0..MAX_TICKS {
        runner.advance(step).map_err(|error| error.to_string())?;
        if runner.world().game_status() != luxury_runtime::GameStatus::Playing {
            break;
        }
    }
    let status = runner.world().game_status();
    if status != luxury_runtime::GameStatus::Won {
        return Err(format!(
            "game did not win within {} ticks (status={}, goals={}/{})",
            MAX_TICKS,
            status_label(status),
            runner.world().goals_collected(),
            runner.world().goals_total()
        )
        .into());
    }
    if runner.world().goals_collected() != runner.world().goals_total() {
        return Err("won run did not collect every goal".into());
    }
    let won_tick = runner.tick();
    let won_goals = runner.world().goals_collected();
    let goals_total = runner.world().goals_total();
    let won = runner
        .world()
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix after a win")?;
    runner.advance(step).map_err(|error| error.to_string())?;
    let frozen = runner
        .world()
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix after a win")?;
    if runner.tick() != won_tick || frozen[3][0] != won[3][0] {
        return Err("won run did not freeze player and tick state".into());
    }
    runner.restart_game().map_err(|error| error.to_string())?;
    if runner.world().game_status() != luxury_runtime::GameStatus::Playing
        || runner.tick() != 0
        || runner.world().goals_collected() != 0
        || runner.world().move_input() != luxury_runtime::MoveInput::ZERO
    {
        return Err("restart did not restore playing, zero goals, tick and input".into());
    }
    let restarted = runner
        .world()
        .world_matrix(gameplay.player)
        .ok_or("gameplay player lost its world matrix after restart")?;
    if (restarted[3][0] - start_x).abs() > 1e-5 {
        return Err("restart did not restore the authored player position".into());
    }
    println!(
        "event=game_simulation_complete schema={} project={} scene={} player={} status={} ticks={} goals={}/{} player_x={:.6} restart_status=playing restart_goals=0/{} restart_ticks=0 restart_player_x={:.6}",
        project.scene.schema_version,
        runner.world().project_id(),
        runner.world().scene_id(),
        gameplay.player,
        status_label(status),
        won_tick,
        won_goals,
        goals_total,
        won[3][0],
        goals_total,
        restarted[3][0]
    );
    Ok(())
}

/// CPU-only acceptance for an authored 3D project: loads the document from
/// disk, projects `scene3d` into a `World3D`, walks the character toward +x
/// until the run ends, and checks win, freeze and restart like the 2D path.
pub(crate) fn simulate_game3d(root: &std::path::Path) -> AppResult<()> {
    const MAX_TICKS: u32 = 1200;
    let project =
        luxury_scene::load_project(root).map_err(|e| format!("--simulate-game3d: {e}"))?;
    let scene3d = project
        .scene
        .scene3d
        .clone()
        .ok_or("--simulate-game3d requires scene3d; use schema_version 5")?;
    if !scene3d
        .triggers
        .iter()
        .any(|t| t.kind == luxury_scene::TriggerKind::Goal)
    {
        return Err("--simulate-game3d requires at least one goal trigger".into());
    }
    let character = scene3d.character;
    let mut session = luxury_player::play3d::PlaySession3D::new(&scene3d)?;
    let hud = session.world().hud();
    if hud.goals_total == 0 {
        return Err("--simulate-game3d requires at least one goal trigger".into());
    }
    let start = session
        .world()
        .body(character)
        .ok_or("scene3d character body is missing after projection")?
        .aabb
        .center();
    let mut ticks = 0u32;
    let mut walk_peak = 0.0f32;
    while session.world().game_status() == luxury_runtime::GameStatus::Playing && ticks < MAX_TICKS
    {
        session.advance(
            play::STEP,
            luxury_runtime::Move3D {
                right: true,
                ..luxury_runtime::Move3D::default()
            },
        )?;
        walk_peak = walk_peak.max(session.locomotion().walk_weight());
        ticks += 1;
    }
    let status = session.world().game_status();
    if status != luxury_runtime::GameStatus::Won {
        return Err(format!(
            "3D game did not win within {MAX_TICKS} ticks (status={}, goals={}/{})",
            status_label(status),
            session.world().hud().goals_collected,
            hud.goals_total
        )
        .into());
    }
    if session.world().hud().goals_collected != hud.goals_total {
        return Err("won 3D run did not collect every goal".into());
    }
    let won_tick = session.world().hud().tick;
    let won = session
        .world()
        .body(character)
        .ok_or("character lost after a win")?
        .aabb;
    for _ in 0..20 {
        session.advance(
            play::STEP,
            luxury_runtime::Move3D {
                left: true,
                jump: true,
                ..luxury_runtime::Move3D::default()
            },
        )?;
    }
    let frozen = session
        .world()
        .body(character)
        .ok_or("character lost while frozen")?
        .aabb;
    if session.world().hud().tick != won_tick || frozen != won {
        return Err("won 3D run did not freeze character and tick state".into());
    }
    let locomotion = session.locomotion();
    let terminal_yaw = session.yaw();
    session.restart()?;
    let restarted = session
        .world()
        .body(character)
        .ok_or("character lost after restart")?
        .aabb;
    if session.world().game_status() != luxury_runtime::GameStatus::Playing
        || session.world().hud().tick != 0
        || session.world().hud().goals_collected != 0
        || restarted.center() != start
    {
        return Err(
            "restart did not restore playing, zero goals, tick and authored position".into(),
        );
    }
    println!(
        "event=game3d_simulation_complete schema={} project={} scene={} character={} status={} ticks={} goals={}/{} start_x={:.6} won_x={:.6} restart_status=playing restart_goals=0/{} restart_ticks=0 restart_x={:.6}",
        project.scene.schema_version,
        project.manifest.project_id,
        project.scene.id,
        character,
        status_label(status),
        won_tick,
        hud.goals_total,
        hud.goals_total,
        start[0],
        won.center()[0],
        hud.goals_total,
        restarted.center()[0]
    );
    // The project → mesh path, without a GPU: every asset binding in the
    // scene must resolve to mesh data (missing asset, node without mesh,
    // missing image are refused by name). The light travels with the scene.
    if let Some(view) = session.world().camera_view() {
        let meshes = luxury_player::scene3d_meshes::mesh_frames(
            session.world(),
            &project.models,
            &view,
            16.0 / 9.0,
        )
        .map_err(|e| format!("--simulate-game3d: {e}"))?;
        let vertices: usize = meshes.iter().map(|frame| frame.mesh.vertices.len()).sum();
        // The character's walk clip, when its asset carries one: sampled at
        // the won tick's time inside the loop, cross-faded by the walk
        // weight — resolved to vertices, so a broken clip fails the run.
        let character_asset = session
            .world()
            .body(character)
            .and_then(|body| body.asset.map(|binding| binding.asset_id));
        let walk_clip = character_asset.and_then(|asset| {
            project
                .models
                .iter()
                .find(|model| model.id == asset)
                .and_then(|model| model.model.animations.first())
        });
        let clip_time = play::STEP.as_secs_f32() * won_tick as f32;
        let clip_vertices = match (walk_clip, character_asset) {
            (Some(walk), Some(asset)) => {
                let model = &project
                    .models
                    .iter()
                    .find(|model| model.id == asset)
                    .ok_or("character asset vanished")?
                    .model;
                let pose = locomotion.pose(model, asset, None, walk, clip_time);
                let posed = luxury_player::scene3d_meshes::mesh_frames_posed(
                    session.world(),
                    &project.models,
                    &view,
                    16.0 / 9.0,
                    Some(terminal_yaw),
                    &pose,
                )
                .map_err(|e| format!("--simulate-game3d clip: {e}"))?;
                posed.iter().map(|frame| frame.mesh.vertices.len()).sum()
            }
            _ => 0,
        };
        println!(
            "event=game3d_meshes frames={} vertices={} light={:?} facing={:?} yaw={:.4}",
            meshes.len(),
            vertices,
            session.world().light(),
            session.world().character_facing(),
            terminal_yaw
        );
        println!(
            "event=game3d_locomotion state={} walk={:.2} walk_peak={:.2} clip={} clip_time={:.3} clip_vertices={}",
            if locomotion.is_walking() {
                "walk"
            } else {
                "idle"
            },
            locomotion.walk_weight(),
            walk_peak,
            walk_clip
                .and_then(|clip| clip.name.as_deref())
                .unwrap_or("none"),
            clip_time,
            clip_vertices
        );
    }
    Ok(())
}

// Separate from read-only queries: may create persistent OS lock metadata.
// This is a momentary diagnostic, not a long-running authoring/MCP host.
pub(crate) fn check_owner(args: &[String]) -> AppResult<()> {
    let [root] = args else {
        return Err("--check-owner needs exactly one project root".into());
    };
    if root.is_empty() || root.starts_with("--") {
        return Err("--check-owner needs a project root".into());
    }
    let owner =
        luxury_scene::ProjectOwner::try_acquire(std::path::Path::new(root)).map_err(|error| {
            match error {
                luxury_scene::OwnerError::Io(error) => {
                    format!("PROJECT_OWNER_IO: {:?}", error.kind())
                }
                error => error.to_string(),
            }
        })?;
    let snapshot = owner
        .load_snapshot()
        .map_err(|_| "PROJECT_LOAD_FAILED: metadata validation failed")?;
    println!(
        "event=owner_check_passed project={} scene={} entities={} ownership=momentary-check",
        snapshot.project_id(),
        snapshot.scene_id(),
        snapshot.entity_count()
    );
    Ok(())
}

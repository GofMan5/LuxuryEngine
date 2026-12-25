//! Native clear/sprite presentation with CPU-authored gameplay ticks.
mod app;
mod app_3d;
mod audio;
mod bench;
mod cli;
mod content;
mod hot_reload;
mod query_cli;
#[cfg(test)]
mod tests;

use app::{App, NativePlay3D};
use cli::{Options, check_owner, simulate_game, simulate_game3d, simulate_project};
use luxury_player::{hud, play};
use luxury_render::{SpriteCamera, SpriteQuad, SpriteScene, SpriteTexture};
use std::{error::Error, num::NonZeroU32, sync::Arc, time::Duration};
use winit::event_loop::EventLoop;

pub(crate) type AppResult<T> = Result<T, Box<dyn Error>>;
pub(crate) const FRAME_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const SMOKE_TIMEOUT: Duration = Duration::from_secs(20);

fn main() -> AppResult<()> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "CLI arguments must be Unicode")
        })
        .collect::<Result<_, _>>()?;
    if args == ["--help"] {
        println!(
            "luxury-player [--project <root>] [--smoke] [--backend auto|dx12|vulkan]\nAdd --no-audio to a windowed --project run to skip opening the audio device.\nluxury-player --cook-cache --project <root> (cooks binary .luxury/cache assets; no GPU)\nluxury-player --migrate-project --project <root> (upgrades scene schema to latest with .bak backup; refuses future versions; no GPU)\nluxury-player --mcp-stdio --project <root> (read-only MCP over stdin/stdout; no GPU or window)\nluxury-player --validate-project <root> (read-only; no GPU)\nluxury-player --runtime-smoke --project <root> (CPU ECS projection; no window/GPU)\nluxury-player --simulate-project --project <root> (CPU fixed-step gameplay simulation; no window/GPU)\nluxury-player --simulate-game --project <root> (CPU goal/hazard rules, win and restart; no window/GPU)\nluxury-player --simulate-game3d --project <root> (CPU 3D scene3d: walk, collide, goal, win, restart; no window/GPU)\nluxury-player --query-project <root> [--offset N --limit 1..200 | --entity UUID] (one-shot JSON; no GPU)\nluxury-player --check-owner <root> (Windows; momentary lock+metadata check; may create lock file)\nSeparate query invocations reload documents; offsets are not consistent cursors.\nEscape closes the window. --smoke requires presentation and a real resize event."
        );
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "--query-project") {
        return query_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "--check-owner") {
        return check_owner(&args[1..]);
    }
    let options = Options::parse(args)?;
    if options.cook_cache {
        let root = options
            .project
            .as_ref()
            .ok_or("--cook-cache needs --project <root>")?;
        let summary = luxury_scene::cook_project_cache(root)
            .map_err(|error| format!("--cook-cache: {error}"))?;
        println!(
            "event=cook_cache_done total_models={} cooked={} up_to_date={} cache_bytes={}",
            summary.total_models, summary.cooked, summary.up_to_date, summary.total_cache_bytes
        );
        return Ok(());
    }
    if options.migrate_project {
        let root = options
            .project
            .as_ref()
            .ok_or("--migrate-project needs --project <root>")?;
        let report =
            luxury_scene::migrate_project_on_disk(root, luxury_scene::SCENE_SCHEMA_VERSION)
                .map_err(|error| format!("--migrate-project: {error}"))?;
        println!(
            "event=project_migrated from={} to={} changed={} backup={} steps={}",
            report.from_version,
            report.to_version,
            report.changed,
            report.backup_written,
            report.changes.len()
        );
        return Ok(());
    }
    if options.mcp_stdio {
        let root = options
            .project
            .as_ref()
            .ok_or("--mcp-stdio needs --project <root>")?;
        luxury_mcp::serve_stdio(root)?;
        return Ok(());
    }
    if let Some(root) = &options.validate_project {
        let project =
            luxury_scene::load_project(root).map_err(|e| format!("--validate-project: {e}"))?;
        if let Some(scene) = &project.scene.scene3d {
            let story_doc = luxury_player::story::StoryDocument::load_optional(root)
                .map_err(|e| format!("--validate-project: {e}"))?;
            let reserved = story_doc
                .as_ref()
                .map(luxury_player::story::StoryDocument::owned_targets)
                .unwrap_or_default();
            luxury_scene::load_optional_rules(root, scene, &reserved)
                .map_err(|e| format!("--validate-project: {e}"))?;
        }
        // IDs/counts only: project labels are untrusted and not log instructions.
        println!(
            "event=project_valid schema={} project={} scene={} entities={} assets={}",
            project.scene.schema_version,
            project.manifest.project_id,
            project.scene.id,
            project.scene.entities.len(),
            project.manifest.assets.len()
        );
        return Ok(());
    }
    if options.simulate_project {
        let root = options
            .project
            .as_ref()
            .ok_or("--simulate-project needs --project <root>")?;
        return simulate_project(root);
    }
    if options.simulate_game {
        let root = options
            .project
            .as_ref()
            .ok_or("--simulate-game needs --project <root>")?;
        return simulate_game(root);
    }
    if options.simulate_game3d {
        let root = options
            .project
            .as_deref()
            .ok_or("--simulate-game3d needs --project <root>")?;
        return simulate_game3d(root);
    }
    if options.simulate_story {
        let root = options
            .project
            .as_deref()
            .ok_or("--simulate-story needs --project <root>")?;
        let summary = luxury_player::story::simulate_story_project(root)
            .map_err(|e| format!("--simulate-story: {e}"))?;
        println!("{summary}");
        return Ok(());
    }
    if options.runtime_smoke {
        let root = options
            .project
            .as_ref()
            .ok_or("--runtime-smoke needs --project <root>")?;
        let project =
            luxury_scene::load_project(root).map_err(|e| format!("--runtime-smoke: {e}"))?;
        let runtime = luxury_runtime::RuntimeWorld::from_project(&project)
            .map_err(|error| error.to_string())?;
        let mut finite = 0_usize;
        for id in runtime.ids() {
            let matrix = runtime
                .world_matrix(id)
                .ok_or("runtime entity lost its world matrix")?;
            if !matrix.iter().flatten().all(|value| value.is_finite()) {
                return Err("runtime produced a non-finite world matrix".into());
            }
            finite += 1;
        }
        if finite != runtime.entity_count() {
            return Err("runtime entity count mismatch".into());
        }
        let sprites = runtime
            .sprite_instances()
            .map_err(|error| error.to_string())?;
        // UUIDs/counts only: names and sprite labels are untrusted project data.
        println!(
            "event=runtime_ready schema={} project={} scene={} entities={} roots={} finite_world_transforms={} sprites={}",
            project.scene.schema_version,
            runtime.project_id(),
            runtime.scene_id(),
            runtime.entity_count(),
            runtime.root_ids().len(),
            finite,
            sprites.len()
        );
        return Ok(());
    }
    let mut native_3d = None;
    let (sprites, camera, play) = if let Some(root) = &options.project {
        let project = luxury_scene::load_project(root).map_err(|e| format!("--project: {e}"))?;
        if let Some(scene) = &project.scene.scene3d {
            let mut session = luxury_player::play3d::PlaySession3D::new(scene)?;
            let story_doc = luxury_player::story::StoryDocument::load_optional(root)?;
            let rules_reserved = story_doc
                .as_ref()
                .map(luxury_player::story::StoryDocument::owned_targets)
                .unwrap_or_default();
            let story = story_doc.map(luxury_player::story::StoryRuntime::new);
            let rules = luxury_scene::load_optional_rules(root, scene, &rules_reserved)?
                .map(luxury_runtime::RulesRuntime::new);
            let initial_rules_sha = if options.hot_reload {
                std::fs::read(root.join(luxury_scene::RULES_FILE_NAME))
                    .ok()
                    .map(|b| luxury_scene::rules_sha256(&b))
            } else {
                None
            };
            if let Some(r) = rules.as_ref() {
                eprintln!("event=rules_loaded count={}", r.rule_count());
            }
            let gym = luxury_player::gym::CharacterGymRuntime::load_optional(
                root,
                session.world(),
                &project.models,
            )?;
            if let Some(s) = story.as_ref() {
                session.set_hide_trigger_boxes(true);
                eprintln!(
                    "event=story_loaded title={:?} cells={} interactions={}",
                    s.title(),
                    s.cells_total(),
                    s.interactions().len()
                );
            }
            if let Some(g) = gym.as_ref() {
                session.set_hide_trigger_boxes(true);
                session.set_pose_override(
                    Some(g.rig.mesh_pose_for(g.asset_id)),
                    Some(g.rig.facing_yaw()),
                );
                eprintln!("event=gym_loaded title={:?}", g.title);
            }
            session.prewarm(&project.models);
            let initial = session.frame(&project.models, 16.0 / 9.0)?;
            eprintln!(
                "event=project_3d_ready meshes={} box_quads={}",
                initial.meshes.len(),
                initial.boxes.quads.len()
            );
            let hot_reload = crate::hot_reload::PlayerHotReload::try_new(
                options.hot_reload,
                root,
                project.manifest.clone(),
                &project.scene,
                rules_reserved,
                initial_rules_sha,
            );
            native_3d = Some(NativePlay3D {
                session,
                story,
                rules,
                gym,
                models: Arc::new(project.models),
                audio: project.audio,
                hud_scene: hud::initial_scene(),
                sound_scratch: Vec::with_capacity(luxury_runtime::MAX_SOUND_EVENTS),
                paused: false,
                hot_reload,
            });
            (SpriteScene::default(), SpriteCamera::default(), None)
        } else {
            let runtime = luxury_runtime::RuntimeWorld::from_project(&project)?;
            let catalog = luxury_scene::texture_catalog(&project, root)?;
            let instances = runtime.sprite_instances()?;
            let camera = runtime
                .camera_view()?
                .map(|view| SpriteCamera {
                    center: view.center,
                    vertical_span: view.vertical_span,
                })
                .unwrap_or_default();
            let quads = instances
                .into_iter()
                .map(|instance| {
                    let texture_index = catalog
                        .index(instance.texture_id)
                        .ok_or("Runtime sprite texture is missing from the presentation catalog")?;
                    Ok(SpriteQuad {
                        texture_index,
                        corners: instance.corners,
                        tint: instance.tint,
                    })
                })
                .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
            let max_steps = NonZeroU32::new(8).ok_or("maximum fixed steps must be nonzero")?;
            let runner = luxury_runtime::RuntimeRunner::new(
                runtime,
                play::STEP,
                play::MAX_FRAME,
                max_steps,
            )?;
            let play = play::PlaySession::new(runner, &catalog)?;
            let scene = SpriteScene {
                textures: play
                    .texture_table()
                    .iter()
                    .map(|texture| SpriteTexture {
                        width: texture.width,
                        height: texture.height,
                        rgba: texture.rgba.clone(),
                    })
                    .collect(),
                quads,
            };
            drop(catalog);
            scene.validate()?;
            eprintln!(
                "event=project_presentation_ready textures={} quads={}",
                scene.textures.len(),
                scene.quads.len()
            );
            (scene, camera, Some(play))
        }
    } else {
        (SpriteScene::default(), SpriteCamera::default(), None)
    };
    let color = content::load(&std::env::current_exe()?)?;
    eprintln!("event=content_ready format=luxury-clear-v1");
    let event_loop = EventLoop::new()?;
    let mut app = App::new(options, color, sprites, camera, play, native_3d);
    event_loop.run_app(&mut app)?;
    app.finish_report()
}

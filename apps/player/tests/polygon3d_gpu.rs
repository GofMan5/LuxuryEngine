//! Dedicated 3D testing & benchmark polygon suite (`samples/polygon3d-project`).
//! Pure 3D (zero 2D entities/gameplay): verifies PBR materials, textures, skinned
//! character locomotion, directional shadows, jumps onto 3D step platforms,
//! wall-slide barriers, multi-goal playthrough, hazard recovery, high mesh-count
//! budget stress, AVI video recording, and frame-time statistics (`avg`, `1% low`,
//! `0.1% low`, `min`, `max`, `p95`, `p99`, `stddev`).
use luxury_core::{FrameStats, JobPool};
use luxury_player::{
    hud,
    play3d::{PlaySession3D, STEP},
};
use luxury_render::{
    AviWriter, Backends, Depth, FrameRequest, FrameSize, MsaaSamples, NDC_CAMERA,
    OffscreenRenderer, RenderQuality, create_offscreen_device,
};
use luxury_runtime::{
    GameHooks3D, GameStatus, Move3D, TriggerEvent3D, TriggerEventKind3D, World3D,
};
use luxury_scene::{
    Actor, AssetBinding, CommandGateway, LightInput, Operation, ProjectOwner, Scene3D, Uuid,
    load_project,
};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

const POLYGON_DIR: &str = "samples/polygon3d-project";

fn polygon_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(POLYGON_DIR)
}

fn requested_backend() -> (Backends, &'static str) {
    match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
        Ok("dx12") => (Backends::DX12, "dx12"),
        Ok("vulkan") => (Backends::VULKAN, "vulkan"),
        _ => (Backends::VULKAN | Backends::DX12, "auto"),
    }
}

fn capture_dir() -> Option<PathBuf> {
    std::env::var_os("LUXURY_CAPTURE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn frame_scale() -> f32 {
    std::env::var("LUXURY_SUITE_FRAMES_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0)
}

fn scaled_frames(base: usize) -> usize {
    ((base as f32 * frame_scale()).round() as usize).max(8)
}

fn non_black_count(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] != 0 || px[1] != 0 || px[2] != 0)
        .count()
}

fn diff_pixels(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

#[derive(Clone, Copy, Default)]
struct PolygonStep {
    move3d: Move3D,
    ticks: u32,
    paused: bool,
    restart: bool,
    orbit_look: Option<(f32, f32)>,
}

struct PolygonOutcome {
    stats_all: FrameStats,
    stats_steady: FrameStats,
    first_pixels: Vec<u8>,
    mid_pixels: Vec<u8>,
    last_pixels: Vec<u8>,
    final_status: GameStatus,
    final_goals: (u32, u32),
    final_pos: [f32; 3],
    mesh_draws: usize,
    has_shadow: bool,
}

fn run_polygon_scenario(
    name: &str,
    size_px: (u32, u32),
    video_fps: u32,
    frames: usize,
    scene3d: &Scene3D,
    models: &[luxury_scene::ModelAsset],
    mut step_fn: impl FnMut(usize, &mut PlaySession3D) -> PolygonStep,
) -> PolygonOutcome {
    let (width, height) = size_px;
    let frame_size = FrameSize::new(width, height).expect("valid frame size");
    let aspect = width as f32 / height as f32;

    let (req_backends, backend_env_tag) = requested_backend();
    let (adapter, device, queue) =
        pollster::block_on(create_offscreen_device(req_backends)).expect("GPU device");
    let info = adapter.get_info();
    let backend_tag = format!("{:?}", info.backend).to_lowercase();
    let mut offscreen = OffscreenRenderer::new(device, queue);

    let dir = capture_dir().map(|base| base.join(&backend_tag));
    if let Some(d) = &dir {
        std::fs::create_dir_all(d).expect("create polygon capture dir");
    }
    let video_path = dir.as_ref().map(|d| d.join(format!("{name}.avi")));
    let mut avi = video_path
        .as_ref()
        .map(|p| AviWriter::create(p, width, height, video_fps).expect("create AVI capture"));

    let mut session = PlaySession3D::new(scene3d).expect("valid Polygon3D session");
    session.prewarm(models);
    let mut hud_scene = hud::initial_scene();
    {
        let warmup_frame = session
            .frame(models, aspect)
            .expect("warmup Polygon3D frame");
        let warmup_hud = hud::from_3d(&session.world().hud(), STEP, false);
        hud_scene.quads = hud::build_quads(&warmup_hud, false, width, height, 1.0);
        let mut req = FrameRequest::new(&warmup_frame.boxes, NDC_CAMERA, frame_size)
            .with_depth(Depth::Test)
            .with_msaa(MsaaSamples::X4)
            .with_quality(RenderQuality::cinematic())
            .with_mesh_instances(&warmup_frame.meshes)
            .with_mesh_lighting(warmup_frame.lighting)
            .with_shadow_cascade(warmup_frame.shadow_cascade)
            .with_local_lights(&warmup_frame.local_lights);
        if !hud_scene.quads.is_empty() {
            req = req.with_overlay(&hud_scene);
        }
        offscreen
            .warmup_3d(req, warmup_frame.shadow.as_ref())
            .expect("warmup Polygon3D GPU pipeline");
    }

    let mut cpu_ns = Vec::with_capacity(frames);
    let mut gpu_ns = Vec::with_capacity(frames);
    let mut gpu_render_ns = Vec::with_capacity(frames);
    let mut readback_ns = Vec::with_capacity(frames);
    let mut total_ns = Vec::with_capacity(frames);
    let mut frame_times_ms = Vec::with_capacity(frames);
    let mut capture_encode_ns: u128 = 0;

    let mut first_pixels = Vec::new();
    let mut mid_pixels = Vec::new();
    let mut last_pixels = Vec::new();
    let mut mesh_draws = 0usize;
    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;
    let mut quads = 0usize;
    let mut has_shadow = false;

    for idx in 0..frames {
        let t_cpu = Instant::now();
        let ctrl = step_fn(idx, &mut session);
        if let Some((dyaw, dpitch)) = ctrl.orbit_look {
            session.orbit_look(dyaw, dpitch);
        }
        if ctrl.restart {
            session.restart().expect("restart polygon session");
        } else if !ctrl.paused && idx > 0 {
            let sub_ticks = ctrl.ticks.clamp(1, 8);
            let mut input = ctrl.move3d;
            for t in 0..sub_ticks {
                if t > 0 {
                    input.jump = false;
                }
                session.advance(STEP, input).expect("advance polygon tick");
            }
        }
        let frame = session.frame(models, aspect).expect("build polygon frame");
        let play_hud = hud::from_3d(&session.world().hud(), STEP, ctrl.paused);
        hud_scene.quads = hud::build_quads(&play_hud, false, width, height, 1.0);
        let c_dur = t_cpu.elapsed();

        mesh_draws = frame.meshes.len();
        total_vertices = frame.meshes.iter().map(|m| m.mesh.vertices.len()).sum();
        total_indices = frame.meshes.iter().map(|m| m.mesh.indices.len()).sum();
        quads = frame.boxes.quads.len();
        has_shadow = frame.shadow.is_some();

        let mut quality = RenderQuality::cinematic();
        if let Some(atmo) = frame.atmosphere {
            quality.atmosphere = atmo;
        }
        let mut req = FrameRequest::new(&frame.boxes, NDC_CAMERA, frame_size)
            .with_depth(Depth::Test)
            .with_msaa(MsaaSamples::X4)
            .with_quality(quality)
            .with_mesh_instances(&frame.meshes)
            .with_mesh_lighting(frame.lighting)
            .with_shadow_cascade(frame.shadow_cascade)
            .with_local_lights(&frame.local_lights)
            .with_particles(&frame.particles);
        if !hud_scene.quads.is_empty() {
            req = req.with_overlay(&hud_scene);
        }

        let t_gpu = Instant::now();
        let (pixels, timings) = offscreen
            .render_to_buffer_with_overlay_timed(req, frame.shadow, |_| Ok(()))
            .expect("render Polygon3D GPU frame");
        let g_dur = t_gpu.elapsed();

        let c_ns = u64::try_from(c_dur.as_nanos()).unwrap_or(u64::MAX);
        let g_ns = u64::try_from(g_dur.as_nanos()).unwrap_or(u64::MAX);
        let tot_ns = c_ns.saturating_add(g_ns);
        cpu_ns.push(c_ns);
        gpu_ns.push(g_ns);
        gpu_render_ns.push(timings.gpu_render_ns);
        readback_ns.push(timings.readback_ns);
        total_ns.push(tot_ns);
        frame_times_ms.push(tot_ns as f64 / 1_000_000.0);

        if let Some(writer) = avi.as_mut() {
            let t_enc = Instant::now();
            writer
                .write_rgba_frame(&pixels)
                .expect("write polygon AVI frame");
            capture_encode_ns += t_enc.elapsed().as_nanos();
        }

        if idx == 0 {
            first_pixels = pixels.clone();
        }
        if idx == frames / 2 {
            mid_pixels = pixels.clone();
        }
        if idx + 1 == frames {
            last_pixels = pixels;
        }
    }

    let avi_summary = avi.map(|w| w.finish().expect("finish polygon AVI"));
    let stats_all = FrameStats::from_nanos(&total_ns).expect("stats_all");
    let steady_slice = if total_ns.len() > 4 {
        &total_ns[2..]
    } else {
        &total_ns[..]
    };
    let stats_steady = FrameStats::from_nanos(steady_slice).expect("steady frame stats");
    let cpu_stats = FrameStats::from_nanos(&cpu_ns).expect("cpu_stats");
    let gpu_stats = FrameStats::from_nanos(&gpu_ns).expect("gpu_stats");
    let gpu_render_stats = FrameStats::from_nanos(&gpu_render_ns).expect("gpu_render_stats");
    let readback_stats = FrameStats::from_nanos(&readback_ns).expect("readback_stats");

    let video_file_name = video_path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let video_bytes = avi_summary.map_or(0, |s| s.total_bytes);

    println!(
        "[POLYGON3D] scenario={name} backend={backend_tag} (req={backend_env_tag}) frames={frames} res={width}x{height} meshes={mesh_draws} verts={total_vertices} avg={:.2}ms ({:.1} FPS) 1%_low={:.1} FPS (worst1%={:.2}ms) 0.1%_low={:.1} FPS min={:.2}ms max={:.2}ms p95={:.2}ms p99={:.2}ms std={:.2}ms cpu={:.2}ms gpu_render={:.2}ms readback={:.2}ms video={}",
        stats_steady.avg_ms,
        stats_steady.fps_avg,
        stats_steady.fps_1pct_low,
        stats_steady.worst_1pct_ms,
        stats_steady.fps_0_1pct_low,
        stats_steady.min_ms,
        stats_steady.max_ms,
        stats_steady.p95_ms,
        stats_steady.p99_ms,
        stats_steady.stddev_ms,
        cpu_stats.avg_ms,
        gpu_render_stats.avg_ms,
        readback_stats.avg_ms,
        if video_file_name.is_empty() {
            "none"
        } else {
            &video_file_name
        }
    );

    if let Some(d) = &dir {
        let json_path = d.join(format!("{name}.json"));
        let report_json = format!(
            concat!(
                "{{\n",
                "  \"scenario\": {},\n",
                "  \"backend\": {},\n",
                "  \"adapter_name\": {},\n",
                "  \"driver\": {},\n",
                "  \"width\": {},\n",
                "  \"height\": {},\n",
                "  \"fps_target\": {},\n",
                "  \"frames\": {},\n",
                "  \"video_file\": {},\n",
                "  \"video_bytes\": {},\n",
                "  \"capture_encode_ms\": {:.2},\n",
                "  \"dropped_ticks\": 0,\n",
                "  \"mesh_draws\": {},\n",
                "  \"total_vertices\": {},\n",
                "  \"total_indices\": {},\n",
                "  \"quads\": {},\n",
                "  \"stats_all\": {},\n",
                "  \"stats_steady\": {},\n",
                "  \"cpu_stats\": {},\n",
                "  \"gpu_stats\": {},\n",
                "  \"gpu_render_stats\": {},\n",
                "  \"readback_stats\": {},\n",
                "  \"frame_times_ms\": {}\n",
                "}}\n"
            ),
            serde_json::to_string(name).unwrap(),
            serde_json::to_string(&backend_tag).unwrap(),
            serde_json::to_string(&info.name).unwrap(),
            serde_json::to_string(&info.driver_info).unwrap(),
            width,
            height,
            video_fps,
            frames,
            serde_json::to_string(&video_file_name).unwrap(),
            video_bytes,
            capture_encode_ns as f64 / 1_000_000.0,
            mesh_draws,
            total_vertices,
            total_indices,
            quads,
            stats_all.to_json_object(),
            stats_steady.to_json_object(),
            cpu_stats.to_json_object(),
            gpu_stats.to_json_object(),
            gpu_render_stats.to_json_object(),
            readback_stats.to_json_object(),
            serde_json::to_string(&frame_times_ms).unwrap(),
        );
        std::fs::write(json_path, report_json).expect("write polygon scenario JSON");
    }

    let hud = session.world().hud();
    let final_pos = session
        .world()
        .body(session.world().character_id().unwrap())
        .unwrap()
        .aabb
        .center();

    PolygonOutcome {
        stats_all,
        stats_steady,
        first_pixels,
        mid_pixels,
        last_pixels,
        final_status: hud.status,
        final_goals: (hud.goals_collected, hud.goals_total),
        final_pos,
        mesh_draws,
        has_shadow,
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn cpu_polygon3d_project_is_pure_3d_owns_gateway_and_completes_two_goal_route() {
    let project = load_project(&polygon_root()).unwrap();
    assert!(
        project.scene.entities.is_empty(),
        "Polygon3D must have zero 2D entities"
    );
    assert!(
        project.scene.gameplay.is_none(),
        "Polygon3D must have no 2D gameplay"
    );
    assert_eq!(project.models.len(), 8, "Polygon3D provides 8 glTF assets");
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    assert_eq!(scene3d.bodies.len(), 48);
    assert!(
        scene3d.bodies.iter().all(|b| b.asset.is_some()),
        "every Polygon3D body carries a textured glTF mesh (no bare box placeholders)"
    );
    let bot_model = project
        .models
        .iter()
        .find(|m| m.id == scene3d.bodies[0].asset.unwrap().asset_id)
        .unwrap();
    assert_eq!(bot_model.model.skins.len(), 1);
    assert_eq!(bot_model.model.skins[0].joints.len(), 6);
    assert_eq!(bot_model.model.animations.len(), 1);

    // Owner + CommandGateway round-trip on an isolated copy.
    let tmp = std::env::temp_dir().join(format!("luxury-polygon3d-gw-{}", Uuid::new_v4()));
    copy_dir_recursive(&polygon_root(), &tmp);
    let session_id = Uuid::from_u128(42);
    let mut gateway: CommandGateway = ProjectOwner::try_acquire(&tmp)
        .unwrap()
        .into_gateway(session_id)
        .unwrap();
    let scene_id = gateway.scene_id();
    let receipt = gateway
        .apply(
            Actor::Gui,
            session_id,
            scene_id,
            0,
            Uuid::from_u128(1),
            &[Operation::SetScene3D {
                character: None,
                speed: None,
                gravity: None,
                camera: None,
                light: Some(Some(LightInput {
                    direction: [0.2, -0.9, -0.3],
                })),
                air_density: None,
            }],
        )
        .unwrap();
    gateway
        .undo(
            Actor::Gui,
            session_id,
            scene_id,
            receipt.revision_after,
            Uuid::from_u128(2),
            receipt.undo_id,
        )
        .unwrap();
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().light,
        scene3d.light
    );
    drop(gateway);
    let _ = std::fs::remove_dir_all(&tmp);

    // Full 3D two-goal navigation tour on CPU:
    // Start [0, 4.0] -> South past barrier (z > 5.7) -> East to x=6.5 -> North to GoalAlpha [6.5, 1.25]
    // -> North to z=-6.5 -> West to GoalBeta [0.0, -6.5] => Won (2/2) -> Restart.
    let steer_toward = |pos: [f32; 3], vel: [f32; 3], tx: f32, tz: f32| -> Move3D {
        let lead_x = pos[0] + vel[0] * 0.28;
        let lead_z = pos[2] + vel[2] * 0.28;
        Move3D {
            right: lead_x < tx - 0.15,
            left: lead_x > tx + 0.15,
            forward: lead_z < tz - 0.15,
            back: lead_z > tz + 0.15,
            ..Move3D::default()
        }
    };
    let mut session = PlaySession3D::new(scene3d).unwrap();
    let mut won_at = None;
    for tick in 0..1100 {
        let body = session.world().body(scene3d.character).unwrap();
        let pos = body.aabb.center();
        let vel = body.velocity;
        let collected = session.world().hud().goals_collected;
        let move3d = if collected == 0 {
            if pos[0] < 4.5 && pos[2] < 5.7 {
                steer_toward(pos, vel, 0.0, 6.2)
            } else if pos[0] < 7.5 {
                steer_toward(pos, vel, 8.0, 6.2)
            } else {
                steer_toward(pos, vel, 8.0, 1.25)
            }
        } else if pos[2] > -6.15 {
            steer_toward(pos, vel, 8.0, -6.8)
        } else {
            steer_toward(pos, vel, 0.0, -6.5)
        };
        session.advance(STEP, move3d).unwrap();
        if session.world().hud().status == GameStatus::Won {
            won_at = Some(tick);
            break;
        }
    }
    let end_pos = session
        .world()
        .body(scene3d.character)
        .unwrap()
        .aabb
        .center();
    let end_hud = session.world().hud();
    assert!(
        won_at.is_some(),
        "Bot must reach both GoalAlpha and GoalBeta: status={:?} goals={} pos={end_pos:?}",
        end_hud.status,
        end_hud.goals_collected
    );
    assert_eq!(session.world().hud().goals_collected, 2);
    session.restart().unwrap();
    assert_eq!(session.world().hud().status, GameStatus::Playing);
    assert_eq!(session.world().hud().goals_collected, 0);
}

fn steer_polygon_xz(
    pos: [f32; 3],
    target_x: f32,
    target_z: f32,
    jump: bool,
    sprint: bool,
) -> Move3D {
    let dx = target_x - pos[0];
    let dz = target_z - pos[2];
    let len = (dx * dx + dz * dz).sqrt();
    if len <= 0.15 {
        return Move3D {
            jump,
            sprint,
            ..Move3D::default()
        };
    }
    Move3D::with_world_dir([dx / len, dz / len], sprint, jump, false)
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p01_polygon3d_full_tour_hd_720p_150f() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(150);
    let mut saw_won = false;

    let mut max_pos_seen = [0.0f32; 3];
    let mut min_z_seen = f32::INFINITY;
    let outcome = run_polygon_scenario(
        "p01_polygon3d_full_tour_720p",
        (1280, 720),
        30,
        frames,
        scene3d,
        &project.models,
        |idx, s| {
            if s.world().hud().status == GameStatus::Won {
                saw_won = true;
            }
            if idx == frames - 12 {
                return PolygonStep {
                    restart: true,
                    ..PolygonStep::default()
                };
            }
            if idx > frames - 12 {
                return PolygonStep::default();
            }
            let pos = s.world().body(scene3d.character).unwrap().aabb.center();
            max_pos_seen[0] = max_pos_seen[0].max(pos[0]);
            max_pos_seen[1] = max_pos_seen[1].max(pos[1]);
            max_pos_seen[2] = max_pos_seen[2].max(pos[2]);
            min_z_seen = min_z_seen.min(pos[2]);
            let collected = s.world().hud().goals_collected;
            let move3d = if collected == 0 {
                if pos[0] < 5.6 && pos[2] < 5.0 {
                    Move3D {
                        forward: true,
                        sprint: true,
                        ..Move3D::default()
                    }
                } else if pos[0] < 7.55 {
                    steer_polygon_xz(pos, 7.75, 5.7, false, true)
                } else {
                    steer_polygon_xz(pos, 7.65, 1.25, false, true)
                }
            } else if pos[2] > -6.8 {
                steer_polygon_xz(pos, 6.0, -7.0, idx == 75, true)
            } else {
                steer_polygon_xz(pos, 0.0, -6.5, false, true)
            };
            PolygonStep {
                move3d,
                ticks: 5,
                ..PolygonStep::default()
            }
        },
    );

    assert_eq!(outcome.mesh_draws, 48);
    assert!(outcome.has_shadow);
    assert!(
        saw_won,
        "HD tour must collect both beacons and reach Won (final_status={:?}, goals={:?}, max_pos={max_pos_seen:?}, min_z={min_z_seen:.2}, final_pos={:?})",
        outcome.final_status, outcome.final_goals, outcome.final_pos
    );
    assert_eq!(outcome.final_status, GameStatus::Playing);
    assert_eq!(outcome.final_goals, (0, 2));
    assert!(non_black_count(&outcome.first_pixels) > 200_000);
    assert!(non_black_count(&outcome.last_pixels) > 200_000);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.mid_pixels) > 5_000);
    assert!(diff_pixels(&outcome.mid_pixels, &outcome.last_pixels) > 5_000);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p02_polygon3d_pbr_materials_and_shadow_sweep() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(90);

    let outcome = run_polygon_scenario(
        "p02_polygon3d_pbr_shadows",
        (800, 450),
        30,
        frames,
        scene3d,
        &project.models,
        |idx, _| {
            let phase = idx % 60;
            PolygonStep {
                move3d: Move3D {
                    right: phase < 25,
                    left: (30..55).contains(&phase),
                    jump: idx == 15 || idx == 50,
                    ..Move3D::default()
                },
                ticks: 2,
                ..PolygonStep::default()
            }
        },
    );

    assert_eq!(outcome.mesh_draws, 48);
    assert!(outcome.has_shadow);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.mid_pixels) > 2_000);
    assert!(outcome.stats_steady.fps_1pct_low > 0.0);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p03_polygon3d_parkour_steps_and_wall_slide() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(110);
    let mut peak_y = 0.0f32;
    let mut slid_along_barrier = false;
    let mut max_x_at_wall = 0.0f32;

    let outcome = run_polygon_scenario(
        "p03_polygon3d_parkour_slide",
        (640, 360),
        30,
        frames,
        scene3d,
        &project.models,
        |idx, s| {
            let pos = s.world().body(scene3d.character).unwrap().aabb.center();
            peak_y = peak_y.max(pos[1]);
            // SlideBarrier east wall spans z in [-2.50, 5.00], left face x = 2.50 -> bot center x <= 2.04.
            if pos[2] >= -2.40 {
                max_x_at_wall = max_x_at_wall.max(pos[0]);
            }
            if idx > 45 && pos[0] > 1.9 && pos[2] < 2.0 {
                slid_along_barrier = true;
            }
            PolygonStep {
                move3d: if idx < 45 {
                    Move3D {
                        back: true,
                        right: idx >= 12,
                        jump: idx == 12,
                        sprint: true,
                        ..Move3D::default()
                    }
                } else {
                    Move3D {
                        right: true,
                        back: true,
                        sprint: true,
                        ..Move3D::default()
                    }
                },
                ticks: 3,
                ..PolygonStep::default()
            }
        },
    );

    assert!(
        peak_y > 1.4,
        "Bot must jump cleanly above 0.9m step height: {peak_y}"
    );
    assert!(
        slid_along_barrier,
        "Bot must slide north along SlideBarrier wall (max_x_at_wall={max_x_at_wall:.2}, peak_y={peak_y:.2}, final_pos={:?})",
        outcome.final_pos
    );
    assert!(
        max_x_at_wall <= 2.05,
        "Bot cannot penetrate SlideBarrier while alongside wall: {max_x_at_wall}"
    );
    assert!(
        outcome.final_pos[2] < -2.40,
        "Wall slide progresses cleanly north: final_pos={:?}",
        outcome.final_pos
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p04_polygon3d_hazard_reactor_loss_and_restart() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(90);
    let mut saw_lost = false;
    let mut lost_pos_x = 0.0f32;
    let mut stayed_frozen = false;

    let outcome = run_polygon_scenario(
        "p04_polygon3d_hazard_recovery",
        (640, 360),
        30,
        frames,
        scene3d,
        &project.models,
        |idx, s| {
            let pos = s.world().body(scene3d.character).unwrap().aabb.center();
            if s.world().hud().status == GameStatus::Lost {
                if !saw_lost {
                    saw_lost = true;
                    lost_pos_x = pos[0];
                } else if (pos[0] - lost_pos_x).abs() < 1e-5 {
                    stayed_frozen = true;
                }
            }
            if idx == frames - 12 {
                PolygonStep {
                    restart: true,
                    ..PolygonStep::default()
                }
            } else if idx > frames - 12 {
                PolygonStep::default()
            } else {
                PolygonStep {
                    move3d: Move3D {
                        left: true,
                        ..Move3D::default()
                    },
                    ticks: 2,
                    ..PolygonStep::default()
                }
            }
        },
    );

    assert!(
        saw_lost,
        "Moving left to [-4.2, 4.0] must trigger HazardWest"
    );
    assert!(stayed_frozen, "Lost state must freeze character position");
    assert_eq!(outcome.final_status, GameStatus::Playing);
    assert_eq!(outcome.final_pos[0], 0.0);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p05_polygon3d_stress_58_mesh_draws_120_frames() {
    let project = load_project(&polygon_root()).unwrap();
    let mut stress_scene = project.scene.scene3d.as_ref().unwrap().clone();
    let step_asset = project.models[3].id; // step_platform.gltf
    let pillar_asset = project.models[2].id; // pillar_chrome.gltf

    // Add 23 outer east/west flank PBR props along x = ±15.5 (clear of x=±11,half=2 pillars).
    for i in 0..23usize {
        let east = i >= 11;
        let lane = if east { i - 11 } else { i };
        let x = if east { 15.5 } else { -15.5 };
        let z = -15.0 + lane as f32 * 2.75;
        let is_pillar = i % 2 == 0;
        stress_scene.bodies.push(luxury_scene::Body3DDocument {
            id: Uuid::from_u128(990_000 + i as u128),
            name: format!("OuterProp_{i}"),
            half_extents: if is_pillar {
                [1.25, 1.25, 1.25]
            } else {
                [0.45, 0.45, 0.45]
            },
            center: [x, if is_pillar { 1.25 } else { 0.45 }, z],
            dynamic: false,
            asset: Some(AssetBinding {
                asset_id: if is_pillar { pillar_asset } else { step_asset },
                node: 0,
            }),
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
        });
    }

    let frames = scaled_frames(120);
    let outcome = run_polygon_scenario(
        "p05_polygon3d_stress_58_meshes",
        (800, 450),
        60,
        frames,
        &stress_scene,
        &project.models,
        |idx, _| PolygonStep {
            move3d: Move3D {
                forward: idx % 80 < 20,
                back: (20..40).contains(&(idx % 80)),
                left: (40..60).contains(&(idx % 80)),
                right: idx % 80 >= 60,
                jump: idx % 35 == 0,
                ..Move3D::default()
            },
            ticks: 1,
            ..PolygonStep::default()
        },
    );

    assert_eq!(outcome.mesh_draws, 71);
    assert!(outcome.stats_steady.max_ms >= outcome.stats_steady.avg_ms);
    assert!(outcome.stats_all.fps_1pct_low > 0.0);
}

const PHYSICS_CRATE_1: Uuid = Uuid::from_u128(0x220a_0000_0000_4000_8000_0000_0000_0001);
const PHYSICS_CRATE_2: Uuid = Uuid::from_u128(0x220a_0000_0000_4000_8000_0000_0000_0002);
const PHYSICS_CRATE_3: Uuid = Uuid::from_u128(0x220a_0000_0000_4000_8000_0000_0000_0003);

#[test]
fn cpu_polygon3d_physics_push_gravity_and_raycast_with_multicore_verify() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let workers = JobPool::global().worker_count();
    assert!(workers >= 1, "engine JobPool must expose active CPU lanes");

    let mut session = PlaySession3D::new(scene3d).unwrap();
    let initial_crate1 = session.world().body(PHYSICS_CRATE_1).unwrap().aabb;
    assert!((initial_crate1.center()[0] - (-2.2)).abs() < 1e-4);

    // Phase 1: walk South from z=4.0 to z=6.2 aligned with PhysicsCrate_1 (braking for momentum), then push West (-X).
    for _ in 0..220 {
        let body = session.world().body(scene3d.character).unwrap();
        let pos = body.aabb.center();
        let vel = body.velocity;
        let crate1_z = session.world().body(PHYSICS_CRATE_1).unwrap().aabb.center()[2];
        let lead_z = pos[2] + vel[2] * 0.10;
        let aligned_at_crate = (crate1_z - pos[2]).abs() <= 0.02 && vel[2].abs() <= 0.15;
        let move3d = if pos[0] > -0.9 && !aligned_at_crate {
            let dz = (crate1_z - lead_z).clamp(-1.0, 1.0);
            Move3D::with_world_dir([0.0, dz], false, false, false)
        } else {
            let dz = ((crate1_z - lead_z) * 3.0).clamp(-0.35, 0.35);
            Move3D::with_world_dir([-1.0, dz], false, false, false)
        };
        session.advance(STEP, move3d).unwrap();
    }

    let moved_crate1 = session.world().body(PHYSICS_CRATE_1).unwrap();
    let bot_final = session
        .world()
        .body(scene3d.character)
        .unwrap()
        .aabb
        .center();
    assert!(
        moved_crate1.aabb.center()[0] < initial_crate1.center()[0] - 1.5,
        "TestBot must push dynamic PhysicsCrate_1 along -X: start={} now={} bot={bot_final:?}",
        initial_crate1.center()[0],
        moved_crate1.aabb.center()[0]
    );
    assert!(
        !session
            .world()
            .bodies_overlap(scene3d.character, PHYSICS_CRATE_1)
            .expect("character and PhysicsCrate_1 exist"),
        "character capsule and pushed rotated crate must never penetrate (bot={:?} crate={:?})",
        session.world().body(scene3d.character).unwrap().aabb,
        moved_crate1.aabb
    );

    let landed_crate2 = session.world().body(PHYSICS_CRATE_2).unwrap();
    assert!(
        (landed_crate2.aabb.min[1] - 0.0).abs() < 1e-3 && landed_crate2.grounded,
        "elevated PhysicsCrate_2 must fall under gravity to y=0 floor: min_y={} grounded={}",
        landed_crate2.aabb.min[1],
        landed_crate2.grounded
    );

    let rested_crate3 = session.world().body(PHYSICS_CRATE_3).unwrap();
    assert!(
        (rested_crate3.aabb.min[1] - 0.90).abs() < 1e-3 && rested_crate3.grounded,
        "PhysicsCrate_3 must settle cleanly onto StepPlatform_5 (y=0.90): min_y={}",
        rested_crate3.aabb.min[1]
    );

    // Verify 3D raycast hits the newly displaced PhysicsCrate_1 with outward +X face normal.
    let hit = session
        .world()
        .raycast(
            [1.0, 0.55, moved_crate1.aabb.center()[2]],
            [-1.0, 0.0, 0.0],
            25.0,
            Some(scene3d.character),
        )
        .expect("3D raycast must hit displaced PhysicsCrate_1");
    assert_eq!(hit.body_id, PHYSICS_CRATE_1);
    assert!(
        hit.normal[0] > 0.99 && hit.normal[1].abs() < 0.02 && hit.normal[2].abs() < 0.05,
        "expected outward +X face normal (allowing physical slight yaw), got {:?}",
        hit.normal
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p06_polygon3d_dynamic_crates_physics_and_raycast() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(90);
    let mut max_push_dx = 0.0f32;
    let mut crate2_grounded = false;
    let mut crate1_hit_verified = false;

    let outcome = run_polygon_scenario(
        "p06_polygon3d_physics_crates",
        (800, 450),
        30,
        frames,
        scene3d,
        &project.models,
        |idx, s| {
            let body = s.world().body(scene3d.character).unwrap();
            let bot_pos = body.aabb.center();
            let bot_vel = body.velocity;
            let crate1 = s.world().body(PHYSICS_CRATE_1).unwrap();
            let crate2 = s.world().body(PHYSICS_CRATE_2).unwrap();
            max_push_dx = max_push_dx.max(-2.2 - crate1.aabb.center()[0]);
            if crate2.grounded && crate2.aabb.min[1].abs() < 0.01 {
                crate2_grounded = true;
            }
            if idx > 20
                && max_push_dx > 0.5
                && s.world()
                    .raycast(
                        [bot_pos[0], 0.55, crate1.aabb.center()[2]],
                        [-1.0, 0.0, 0.0],
                        15.0,
                        Some(scene3d.character),
                    )
                    .is_some_and(|hit| hit.body_id == PHYSICS_CRATE_1)
            {
                crate1_hit_verified = true;
            }
            let lead_z = bot_pos[2] + bot_vel[2] * 0.08;
            let move3d = if bot_pos[2] < 6.05 && lead_z < 6.2 {
                Move3D {
                    forward: true,
                    ..Move3D::default()
                }
            } else {
                Move3D {
                    left: true,
                    forward: lead_z < 6.10,
                    back: lead_z > 6.30,
                    ..Move3D::default()
                }
            };
            PolygonStep {
                move3d,
                ticks: 3,
                ..PolygonStep::default()
            }
        },
    );

    assert_eq!(outcome.mesh_draws, 48);
    assert!(outcome.has_shadow);
    assert!(
        max_push_dx > 1.2,
        "Bot must physically push PhysicsCrate_1 during live render: dx={max_push_dx}"
    );
    assert!(
        crate2_grounded,
        "PhysicsCrate_2 must fall and land on floor"
    );
    assert!(crate1_hit_verified, "3D raycast must track pushed crate");
    assert!(non_black_count(&outcome.first_pixels) > 100_000);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.last_pixels) > 3_000);
    assert!(outcome.stats_steady.fps_1pct_low > 0.0);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p07_stage2_cinematic_pbr_bloom_ssao_and_csm_gpu() {
    let project = load_project(&polygon_root()).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let session = PlaySession3D::new(scene3d).unwrap();
    session.prewarm(&project.models);
    let (backends, _) = requested_backend();
    let (_, device, queue) = pollster::block_on(create_offscreen_device(backends)).unwrap();
    let mut offscreen = OffscreenRenderer::new(device, queue);
    let size = FrameSize::new(640, 360).unwrap();
    let aspect = 640.0 / 360.0;
    let frame = session.frame(&project.models, aspect).unwrap();
    assert!(frame.meshes.iter().any(|m| m.material.is_some()));
    assert!(frame.shadow_cascade.is_some());
    assert!(!frame.local_lights.is_empty());

    let standard_req = FrameRequest::new(&frame.boxes, NDC_CAMERA, size)
        .with_depth(Depth::Test)
        .with_msaa(MsaaSamples::X4)
        .with_quality(RenderQuality::standard())
        .with_mesh_instances(&frame.meshes)
        .with_mesh_lighting(frame.lighting);
    let standard_px = offscreen
        .render_to_buffer_with_overlay(standard_req, frame.shadow, |_| Ok(()))
        .unwrap();

    let cinematic_req = FrameRequest::new(&frame.boxes, NDC_CAMERA, size)
        .with_depth(Depth::Test)
        .with_msaa(MsaaSamples::X4)
        .with_quality(RenderQuality::cinematic())
        .with_mesh_instances(&frame.meshes)
        .with_mesh_lighting(frame.lighting)
        .with_shadow_cascade(frame.shadow_cascade)
        .with_local_lights(&frame.local_lights);
    let cinematic_px = offscreen
        .render_to_buffer_with_overlay(cinematic_req, frame.shadow, |_| Ok(()))
        .unwrap();

    // Standard clear is black, whereas cinematic procedural skybox illuminates the sky background.
    assert_eq!(standard_px[0..3], [0, 0, 0]);
    let sky_luma =
        u16::from(cinematic_px[0]) + u16::from(cinematic_px[1]) + u16::from(cinematic_px[2]);
    assert!(
        sky_luma > 40,
        "Skybox should light top pixel: {:?}",
        &cinematic_px[0..4]
    );
    assert!(
        diff_pixels(&standard_px, &cinematic_px) > 50_000,
        "Stage 2 cinematic PBR/IBL/SSAO/HDR+Bloom should substantially enrich rendered pixels"
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p08_polygon3d_schema7_ramps_stairs_and_orbit_cam() {
    let project = load_project(&polygon_root()).unwrap();
    let mut scene3d = project.scene.scene3d.as_ref().unwrap().clone();
    assert!(
        (10..=luxury_scene::SCENE_SCHEMA_VERSION).contains(&project.scene.schema_version),
        "unexpected schema_version {}",
        project.scene.schema_version
    );
    assert_eq!(scene3d.bodies.len(), 48);
    assert!(scene3d.bodies.iter().any(|b| b.name == "RampWest"));
    assert!(
        scene3d.bodies.iter().any(
            |b| b.name == "ChromePillar_1" && b.shape == luxury_scene::ColliderShape3D::Capsule
        )
    );

    // Phase A: spawn in front of RampWest at (-8.4, 1.0, -0.8) and walk +Z up the 18 deg ramp
    // while orbiting the 3D camera around the character.
    scene3d.bodies[0].center = [-8.4, 1.0, -0.8];
    let frames = scaled_frames(90);
    let mut max_ramp_y = 0.0_f32;
    let mut saw_orbited = false;
    let outcome = run_polygon_scenario(
        "p08_polygon3d_schema7_ramps_stairs_orbit",
        (800, 450),
        30,
        frames,
        &scene3d,
        &project.models,
        |idx, s| {
            let pos = s.world().body(scene3d.character).unwrap().aabb.center();
            max_ramp_y = max_ramp_y.max(pos[1]);
            if s.orbit_camera().is_some_and(|c| c.is_user_orbited()) {
                saw_orbited = true;
            }
            PolygonStep {
                move3d: Move3D {
                    forward: idx < frames / 2,
                    back: idx >= frames / 2 + 8 && idx < frames - 8,
                    ..Move3D::default()
                },
                ticks: 2,
                orbit_look: (idx % 2 == 0).then_some((0.03, 0.0)),
                ..PolygonStep::default()
            }
        },
    );

    assert_eq!(outcome.mesh_draws, 48);
    assert!(outcome.has_shadow);
    assert!(
        max_ramp_y > 1.75,
        "Bot must walk up 18 deg RampWest on GPU: max_y={max_ramp_y}"
    );
    assert!(saw_orbited, "OrbitCamera3D must activate during orbit_look");
    assert!(diff_pixels(&outcome.first_pixels, &outcome.last_pixels) > 15_000);
    assert!(outcome.stats_steady.fps_1pct_low > 0.0);

    // Phase B: verify 4-step StairStep_1..4 auto climb on the East lane.
    scene3d.bodies[0].center = [4.0, 1.0, 8.4];
    let mut stair_session = PlaySession3D::new(&scene3d).unwrap();
    let mut max_stair_y = 0.0_f32;
    for _ in 0..130 {
        stair_session
            .advance(
                STEP,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let pos = stair_session
            .world()
            .body(scene3d.character)
            .unwrap()
            .aabb
            .center();
        max_stair_y = max_stair_y.max(pos[1]);
    }
    assert!(
        max_stair_y >= 1.95,
        "Bot must step smoothly up 4-step StairStep_1..4 without jumping: max_y={max_stair_y}"
    );
}

#[test]
#[ignore = "requires GPU + window presentation; run via cargo test -p luxury-player --test polygon3d_gpu -- --ignored"]
fn p09_polygon3d_movers_triggers_and_hooks() {
    let project = load_project(&polygon_root()).unwrap();
    let mut scene3d = project.scene.scene3d.clone().unwrap();
    assert_eq!(scene3d.bodies.len(), 48);

    // Place character in front of GateSwitch at [2.2, 1.0, -11.6] and press [E], then step onto ElevatorPlatform [0.0, 0.2, -13.5].
    scene3d.bodies[0].center = [2.2, 1.0, -11.6];

    struct ProbeHooks {
        saw_interact: bool,
        ticks: usize,
    }
    impl GameHooks3D for ProbeHooks {
        fn on_trigger(&mut self, _world: &mut World3D, event: TriggerEvent3D) {
            if event.event == TriggerEventKind3D::OnInteract {
                self.saw_interact = true;
            }
        }
        fn on_tick(&mut self, _world: &mut World3D, _events: &[TriggerEvent3D], _dt: f32) {
            self.ticks += 1;
        }
    }

    let mut hooks_session = PlaySession3D::new(&scene3d).unwrap();
    let mut hooks = ProbeHooks {
        saw_interact: false,
        ticks: 0,
    };
    hooks_session
        .advance_with_hooks(
            STEP,
            Move3D {
                interact: true,
                ..Move3D::default()
            },
            &mut hooks,
        )
        .unwrap();
    assert!(
        hooks.saw_interact,
        "GameHooks3D must observe OnInteract event"
    );
    assert_eq!(hooks.ticks, 1);

    let gate_id = hooks_session.world().bodies_with_tag("gate")[0];
    assert!(
        !hooks_session.world().body(gate_id).unwrap().active,
        "GateSwitch [E] must deactivate SlidingGate"
    );
    let gated_frame = hooks_session.frame(&project.models, 16.0 / 9.0).unwrap();
    assert_eq!(
        gated_frame.meshes.len(),
        47,
        "deactivated SlidingGate must be omitted from rendered mesh instances"
    );

    // GPU scenario on ElevatorPlatform + PatrolDrone motion.
    scene3d.bodies[0].center = [0.0, 1.45, -13.5];
    if let Some(cam) = scene3d.camera.as_mut() {
        cam.eye = [0.0, 6.0, -6.5];
        cam.forward = [0.0, -0.35, -1.0];
    }
    let frames = scaled_frames(90);
    let mut max_elev_y = 0.0_f32;
    let outcome = run_polygon_scenario(
        "p09_polygon3d_movers_triggers_and_hooks",
        (800, 450),
        60,
        frames,
        &scene3d,
        &project.models,
        |_, s| {
            let y = s.world().body(scene3d.character).unwrap().aabb.center()[1];
            max_elev_y = max_elev_y.max(y);
            PolygonStep {
                move3d: Move3D::default(),
                ticks: 2,
                ..PolygonStep::default()
            }
        },
    );
    assert_eq!(outcome.mesh_draws, 48);
    assert!(
        max_elev_y > 2.2,
        "Bot must ride ElevatorPlatform upward in GPU run: max_y={max_elev_y}"
    );
    assert!(diff_pixels(&outcome.first_pixels, &outcome.last_pixels) > 8_000);

    // 2000-tick polygon3d soak check (zero NaNs/panics under kinematic movers).
    let mut soak_world = World3D::from_scene(project.scene.scene3d.as_ref().unwrap()).unwrap();
    for i in 0..2000usize {
        soak_world
            .step(
                STEP,
                Move3D {
                    forward: (i / 100) % 2 == 0,
                    back: (i / 100) % 2 == 1,
                    interact: i % 150 == 0,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let final_p = soak_world.body(scene3d.character).unwrap().aabb.center();
    assert!(final_p.iter().all(|v| v.is_finite()));
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn p10_polygon3d_particles_fog_atmosphere() {
    let project = load_project(&polygon_root()).unwrap();
    assert!(
        !project.audio.is_empty(),
        "polygon3d must declare and load .wav audio asset"
    );
    let mut scene3d = project.scene.scene3d.clone().unwrap();
    assert!(!scene3d.particle_emitters.is_empty());
    assert!(!scene3d.lights.is_empty());
    assert!(scene3d.atmosphere.is_some());

    // Position camera looking across GoalBeta's particle embers + atmosphere fog + Spot light.
    if let Some(cam) = scene3d.camera.as_mut() {
        cam.eye = [0.0, 4.2, 2.5];
        cam.forward = [0.0, -0.22, -1.0];
    }

    let frames = scaled_frames(64);
    let outcome = run_polygon_scenario(
        "p10_polygon3d_particles_fog_atmosphere",
        (800, 450),
        60,
        frames,
        &scene3d,
        &project.models,
        |idx, _| PolygonStep {
            move3d: Move3D {
                left: idx % 40 < 20,
                right: idx % 40 >= 20,
                ..Move3D::default()
            },
            ticks: 2,
            ..PolygonStep::default()
        },
    );
    assert_eq!(outcome.mesh_draws, 48);
    assert!(outcome.has_shadow);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.last_pixels) > 5_000);
}

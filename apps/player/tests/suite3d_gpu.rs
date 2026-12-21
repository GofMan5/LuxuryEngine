//! Comprehensive 3D engine integration, stress, video-capture, and frame-time
//! benchmark suite (`avg`, `min`, `max`, `p50`, `p95`, `p99`, `1% low`, `0.1% low`).
//!
//! CPU regression tests run in standard `cargo test` / `./tools/build.ps1 -Action verify`.
//! GPU scenarios (`#[ignore]`) run serially via `--ignored --test-threads=1` with
//! `LUXURY_TEST_BACKEND=vulkan|dx12|auto` and optionally write `.avi` video + `.json`
//! telemetry reports to `LUXURY_CAPTURE_DIR`.
use luxury_core::FrameStats;
use luxury_player::{
    hud,
    play3d::{PlayFrame3D, PlaySession3D, STEP},
};
use luxury_render::{
    AviWriter, Backends, Depth, FrameRequest, FrameSize, MsaaSamples, NDC_CAMERA,
    OffscreenRenderer, create_offscreen_device,
};
use luxury_runtime::{GameStatus, Move3D};
use luxury_scene::{
    AssetBinding, Body3DDocument, Camera3DDocument, LightDocument, ModelAsset, Scene3D,
    Trigger3DDocument, TriggerKind, Uuid,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const DEFAULT_W: u32 = 512;
const DEFAULT_H: u32 = 288;
const DEFAULT_FPS: u32 = 60;

#[derive(Clone, Copy, Default)]
struct StepControl {
    move3d: Move3D,
    paused: bool,
    restart: bool,
}

struct ScenarioOutcome {
    backend_name: String,
    adapter_name: String,
    stats_all: FrameStats,
    stats_steady: FrameStats,
    first_pixels: Vec<u8>,
    mid_pixels: Vec<u8>,
    last_pixels: Vec<u8>,
    final_frame: PlayFrame3D,
    final_status: GameStatus,
    final_goals: (u32, u32),
    final_pos: [f32; 3],
    max_camera_lag: f32,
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
    ((base as f32 * frame_scale()).round() as usize).max(6)
}

fn sample_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("samples")
        .join(name)
}

fn pixel_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = (y as usize * width as usize + x as usize) * 4;
    [
        pixels[idx],
        pixels[idx + 1],
        pixels[idx + 2],
        pixels[idx + 3],
    ]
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
struct RunFlags {
    reduced_motion: bool,
    with_hud: bool,
}

fn run_3d_scenario(
    name: &str,
    size_px: (u32, u32),
    frames: usize,
    scene3d: &Scene3D,
    models: &[ModelAsset],
    flags: RunFlags,
    mut step_fn: impl FnMut(usize, &mut PlaySession3D) -> StepControl,
) -> ScenarioOutcome {
    let (width, height) = size_px;
    let frame_size = FrameSize::new(width, height).expect("valid frame size");
    let aspect = width as f32 / height as f32;

    let (req_backends, backend_env_tag) = requested_backend();
    let (adapter, device, queue) =
        pollster::block_on(create_offscreen_device(req_backends)).expect("GPU offscreen device");
    let info = adapter.get_info();
    let backend_tag = format!("{:?}", info.backend).to_lowercase();
    let mut offscreen = OffscreenRenderer::new(device, queue);

    let dir = capture_dir().map(|base| base.join(&backend_tag));
    if let Some(d) = &dir {
        std::fs::create_dir_all(d).expect("create capture backend directory");
    }
    let video_path = dir.as_ref().map(|d| d.join(format!("{name}.avi")));
    let mut avi = video_path
        .as_ref()
        .map(|p| AviWriter::create(p, width, height, DEFAULT_FPS).expect("create AVI capture"));

    let mut session = PlaySession3D::with_reduced_motion(scene3d, flags.reduced_motion)
        .expect("valid 3D session");
    let mut hud_scene = flags.with_hud.then(hud::initial_scene);

    let mut cpu_ns = Vec::with_capacity(frames);
    let mut gpu_ns = Vec::with_capacity(frames);
    let mut total_ns = Vec::with_capacity(frames);
    let mut frame_times_ms = Vec::with_capacity(frames);
    let mut dropped_ticks: u64 = 0;
    let mut max_camera_lag: f32 = 0.0;

    let mut first_pixels = Vec::new();
    let mut mid_pixels = Vec::new();
    let mut last_pixels = Vec::new();
    let mut last_frame = None;
    let mut last_mesh_draws = 0usize;
    let mut last_vertices = 0usize;
    let mut last_indices = 0usize;
    let mut last_quads = 0usize;
    let mut capture_encode_ns: u128 = 0;

    for idx in 0..frames {
        let t_cpu_start = Instant::now();
        let ctrl = step_fn(idx, &mut session);
        if ctrl.restart {
            session.restart().expect("restart 3D session");
        } else if !ctrl.paused && idx > 0 {
            let plan = session.advance(STEP, ctrl.move3d).expect("advance 3D tick");
            dropped_ticks += plan.dropped.as_millis() as u64;
        }
        if let Some(lag) = session.camera_lag() {
            max_camera_lag = max_camera_lag.max(lag);
        }
        let frame = session.frame(models, aspect).expect("build 3D frame");
        if let Some(overlay) = hud_scene.as_mut() {
            let play_hud = hud::from_3d(&session.world().hud(), STEP, ctrl.paused);
            overlay.quads = hud::build_quads(&play_hud, false, width, height, 1.0);
        }
        let c_dur = t_cpu_start.elapsed();

        let mut req = FrameRequest::new(&frame.boxes, NDC_CAMERA, frame_size)
            .with_depth(Depth::Test)
            .with_msaa(MsaaSamples::X4);
        if !frame.meshes.is_empty() {
            req = req
                .with_mesh_instances(&frame.meshes)
                .with_mesh_lighting(frame.lighting);
        }
        if let Some(overlay) = hud_scene.as_ref()
            && !overlay.quads.is_empty()
        {
            req = req.with_overlay(overlay);
        }

        last_mesh_draws = frame.meshes.len();
        last_vertices = frame.meshes.iter().map(|m| m.mesh.vertices.len()).sum();
        last_indices = frame.meshes.iter().map(|m| m.mesh.indices.len()).sum();
        last_quads = frame.boxes.quads.len();

        let t_gpu_start = Instant::now();
        let pixels = offscreen
            .render_to_buffer_with_overlay(req, frame.shadow, |_| Ok(()))
            .expect("GPU offscreen 3D frame");
        let g_dur = t_gpu_start.elapsed();

        let c_ns = u64::try_from(c_dur.as_nanos()).unwrap_or(u64::MAX);
        let g_ns = u64::try_from(g_dur.as_nanos()).unwrap_or(u64::MAX);
        let tot_ns = c_ns.saturating_add(g_ns);
        cpu_ns.push(c_ns);
        gpu_ns.push(g_ns);
        total_ns.push(tot_ns);
        frame_times_ms.push(tot_ns as f64 / 1_000_000.0);

        if let Some(writer) = avi.as_mut() {
            let t_enc = Instant::now();
            writer.write_rgba_frame(&pixels).expect("write AVI frame");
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
            last_frame = Some(frame);
        }
    }

    let avi_summary = avi.map(|w| w.finish().expect("finalize AVI file"));
    let stats_all = FrameStats::from_nanos(&total_ns).expect("non-empty frame stats");
    let steady_slice = if total_ns.len() > 4 {
        &total_ns[2..]
    } else {
        &total_ns[..]
    };
    let stats_steady = FrameStats::from_nanos(steady_slice).expect("steady frame stats");
    let cpu_stats = FrameStats::from_nanos(&cpu_ns).expect("cpu stats");
    let gpu_stats = FrameStats::from_nanos(&gpu_ns).expect("gpu stats");

    let video_file_name = video_path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let video_bytes = avi_summary.map_or(0, |s| s.total_bytes);

    println!(
        "[3D SUITE] scenario={name} backend={backend_tag} (req={backend_env_tag}) frames={frames} res={width}x{height} avg={:.2}ms ({:.1} FPS) 1%_low={:.1} FPS (worst1%={:.2}ms) 0.1%_low={:.1} FPS min={:.2}ms max={:.2}ms p95={:.2}ms p99={:.2}ms std={:.2}ms video={}",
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
                "  \"dropped_ticks\": {},\n",
                "  \"mesh_draws\": {},\n",
                "  \"total_vertices\": {},\n",
                "  \"total_indices\": {},\n",
                "  \"quads\": {},\n",
                "  \"stats_all\": {},\n",
                "  \"stats_steady\": {},\n",
                "  \"cpu_stats\": {},\n",
                "  \"gpu_stats\": {},\n",
                "  \"frame_times_ms\": {}\n",
                "}}\n"
            ),
            serde_json::to_string(name).unwrap(),
            serde_json::to_string(&backend_tag).unwrap(),
            serde_json::to_string(&info.name).unwrap(),
            serde_json::to_string(&info.driver_info).unwrap(),
            width,
            height,
            DEFAULT_FPS,
            frames,
            serde_json::to_string(&video_file_name).unwrap(),
            video_bytes,
            capture_encode_ns as f64 / 1_000_000.0,
            dropped_ticks,
            last_mesh_draws,
            last_vertices,
            last_indices,
            last_quads,
            stats_all.to_json_object(),
            stats_steady.to_json_object(),
            cpu_stats.to_json_object(),
            gpu_stats.to_json_object(),
            serde_json::to_string(&frame_times_ms).unwrap(),
        );
        std::fs::write(json_path, report_json).expect("write scenario JSON metrics");
    }

    let hud_state = session.world().hud();
    let char_pos = session
        .world()
        .body(session.world().character_id().unwrap())
        .unwrap()
        .aabb
        .center();

    ScenarioOutcome {
        backend_name: backend_tag,
        adapter_name: info.name,
        stats_all,
        stats_steady,
        first_pixels,
        mid_pixels,
        last_pixels,
        final_frame: last_frame.expect("at least one frame rendered"),
        final_status: hud_state.status,
        final_goals: (hud_state.goals_collected, hud_state.goals_total),
        final_pos: char_pos,
        max_camera_lag,
    }
}

fn synthetic_arena_scene(
    character_asset: Option<AssetBinding>,
    bodies_extra: Vec<Body3DDocument>,
) -> Scene3D {
    let char_id = Uuid::from_u128(1001);
    let floor_id = Uuid::from_u128(1002);
    let wall_id = Uuid::from_u128(1003);
    let mut bodies = vec![
        Body3DDocument {
            id: char_id,
            name: "Player".into(),
            half_extents: [0.5, 1.0, 0.5],
            center: [0.0, 1.0, 0.0],
            dynamic: true,
            asset: character_asset,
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
        },
        Body3DDocument {
            id: floor_id,
            name: "Floor".into(),
            half_extents: [60.0, 0.5, 60.0],
            center: [0.0, -0.5, 0.0],
            dynamic: false,
            asset: None,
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
        },
        Body3DDocument {
            id: wall_id,
            name: "SlideWall".into(),
            half_extents: [0.5, 2.0, 6.0],
            center: [2.2, 2.0, 0.0],
            dynamic: false,
            asset: None,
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
        },
    ];
    bodies.extend(bodies_extra);
    Scene3D {
        bodies,
        triggers: vec![
            Trigger3DDocument {
                id: Uuid::from_u128(2001),
                name: "GoalNorth".into(),
                kind: TriggerKind::Goal,
                half_extents: [0.6, 1.0, 0.6],
                center: [1.1, 1.0, -3.0],
                tags: Vec::new(),
                action: None,
            },
            Trigger3DDocument {
                id: Uuid::from_u128(2002),
                name: "HazardLeft".into(),
                kind: TriggerKind::Hazard,
                half_extents: [0.6, 1.0, 0.6],
                center: [-2.5, 1.0, 0.0],
                tags: Vec::new(),
                action: None,
            },
        ],
        character: char_id,
        speed: 4.5,
        gravity: 9.81,
        camera: Some(Camera3DDocument {
            fov_y: 60.0,
            near: 0.1,
            far: 120.0,
            eye: [0.0, 4.0, 9.0],
            forward: [0.0, -0.25, -1.0],
            up: [0.0, 1.0, 0.0],
        }),
        light: Some(LightDocument {
            direction: [0.35, -0.82, -0.45],
        }),
        lights: Vec::new(),
        atmosphere: None,
        audio_emitters: Vec::new(),
        particle_emitters: Vec::new(),
        air_density: None,
        world_origin: None,
        terrain: None,
        waters: Vec::new(),
    }
}

#[test]
fn cpu_3d_stress_1000_ticks_multi_body_collision_and_triggers_stays_finite() {
    let scene3d = synthetic_arena_scene(None, Vec::new());
    let mut session = PlaySession3D::new(&scene3d).unwrap();
    let mut tick_ns = Vec::with_capacity(1000);
    for tick in 0..1000 {
        let t0 = Instant::now();
        let input = match tick {
            0..=300 => Move3D {
                right: true,
                forward: true,
                jump: tick == 5 || tick == 120,
                ..Move3D::default()
            },
            301..=650 => Move3D {
                forward: true,
                ..Move3D::default()
            },
            _ => Move3D {
                left: true,
                back: true,
                ..Move3D::default()
            },
        };
        session.advance(STEP, input).unwrap();
        tick_ns.push(u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
    let stats = FrameStats::from_nanos(&tick_ns).unwrap();
    assert_eq!(stats.frames, 1000);
    assert!(
        stats.avg_ms < 5.0,
        "CPU 1000-tick average too slow: {:.3}ms",
        stats.avg_ms
    );
    let pos = session
        .world()
        .body(scene3d.character)
        .unwrap()
        .aabb
        .center();
    assert!(pos.iter().all(|v| v.is_finite()));
    // Restart returns to exact spawn coordinates.
    session.restart().unwrap();
    let reset_pos = session
        .world()
        .body(scene3d.character)
        .unwrap()
        .aabb
        .center();
    assert_eq!(reset_pos, [0.0, 1.0, 0.0]);
}

#[test]
fn cpu_3d_stats_and_avi_capture_pipeline_smoke() {
    let dir = std::env::temp_dir().join(format!("luxury-suite3d-cpu-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let avi_path = dir.join("smoke.avi");
    let mut writer = AviWriter::create(&avi_path, 32, 18, 60).unwrap();
    let mut durations = Vec::new();
    for f in 0..5u8 {
        let rgba = vec![f.saturating_mul(40); 32 * 18 * 4];
        durations.push(Duration::from_micros(500 + u64::from(f) * 100));
        writer.write_rgba_frame(&rgba).unwrap();
    }
    let summary = writer.finish().unwrap();
    assert_eq!(summary.frames, 5);
    assert!(summary.total_bytes > 224);

    let stats = FrameStats::from_durations(&durations).unwrap();
    assert_eq!(stats.frames, 5);
    assert!(stats.fps_1pct_low <= stats.fps_avg);
    assert!(stats.worst_1pct_ms >= stats.avg_ms);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s01_walk3d_full_playthrough_win_and_restart() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(110);
    // Walk right to Goal at x=4.0 (0..82), freeze in Won briefly, then restart at frame 95.
    let outcome = run_3d_scenario(
        "s01_walk3d_playthrough_win_restart",
        (DEFAULT_W, DEFAULT_H),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, _s| {
            if idx == frames - 15 {
                StepControl {
                    restart: true,
                    ..StepControl::default()
                }
            } else if idx < frames - 15 {
                StepControl {
                    move3d: Move3D {
                        right: true,
                        jump: idx == 10,
                        ..Move3D::default()
                    },
                    ..StepControl::default()
                }
            } else {
                StepControl::default()
            }
        },
    );
    assert!(non_black_count(&outcome.first_pixels) > 500);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.mid_pixels) > 200);
    assert_eq!(outcome.final_status, GameStatus::Playing);
    assert_eq!(outcome.final_goals, (0, 1));
    assert_eq!(outcome.final_pos[0], 0.0);
    assert!(!outcome.backend_name.is_empty());
    assert!(!outcome.adapter_name.is_empty());
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s02_hazard_loss_freeze_and_recovery() {
    let project = luxury_scene::load_project(&sample_path("gltf-triangle-project")).unwrap();
    let mut scene3d = synthetic_arena_scene(
        Some(AssetBinding {
            asset_id: project.models[0].id,
            node: 0,
        }),
        Vec::new(),
    );
    scene3d.light = project.scene.scene3d.as_ref().and_then(|s| s.light.clone());
    let frames = scaled_frames(90);
    let mut saw_lost = false;
    let outcome = run_3d_scenario(
        "s02_hazard_loss_and_restart",
        (DEFAULT_W, DEFAULT_H),
        frames,
        &scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, s| {
            if s.world().hud().status == GameStatus::Lost {
                saw_lost = true;
            }
            if idx == frames - 15 {
                StepControl {
                    restart: true,
                    ..StepControl::default()
                }
            } else {
                StepControl {
                    move3d: Move3D {
                        left: true,
                        ..Move3D::default()
                    },
                    ..StepControl::default()
                }
            }
        },
    );
    assert!(saw_lost, "moving left must hit HazardLeft at x=-2.5");
    assert_eq!(outcome.final_status, GameStatus::Playing);
    assert!(
        outcome.final_pos[0] > -1.0,
        "restart restores origin before further steps"
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s03_jump_gravity_and_wall_slide_physics() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let asset = project.scene.scene3d.as_ref().unwrap().bodies[0].asset;
    let scene3d = synthetic_arena_scene(asset, Vec::new());
    let frames = scaled_frames(140);
    let mut peak_y = 0.0f32;
    let mut landed_again = false;
    let mut max_z = 0.0f32;
    let outcome = run_3d_scenario(
        "s03_jump_gravity_and_wall_slide",
        (DEFAULT_W, DEFAULT_H),
        frames,
        &scene3d,
        &project.models,
        RunFlags::default(),
        |idx, s| {
            let pos = s.world().body(scene3d.character).unwrap().aabb.center();
            peak_y = peak_y.max(pos[1]);
            max_z = max_z.max(pos[2]);
            if idx > 30 && peak_y > 1.2 && (pos[1] - 1.0).abs() < 0.02 {
                landed_again = true;
            }
            StepControl {
                move3d: Move3D {
                    right: true,
                    forward: true,
                    jump: idx == 2,
                    ..Move3D::default()
                },
                ..StepControl::default()
            }
        },
    );
    assert!(peak_y > 1.4, "jump must lift character off floor: {peak_y}");
    assert!(landed_again, "gravity must land character cleanly");
    assert!(
        max_z > 1.0,
        "wall slide along X=2.2 must continue forward along +Z: {max_z}"
    );
    assert!(
        outcome.final_pos[0] <= 1.25,
        "SlideWall at x=2.2 blocks X penetration"
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s04_directional_shadow_orbit_sweep() {
    let project = luxury_scene::load_project(&sample_path("gltf-triangle-project")).unwrap();
    let base = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(64);
    let mut scene3d = base.clone();
    scene3d.triggers.clear();
    let outcome = run_3d_scenario(
        "s04_directional_shadow_sweep",
        (DEFAULT_W, DEFAULT_H),
        frames,
        &scene3d,
        &project.models,
        RunFlags::default(),
        |idx, _| {
            let forward = idx < frames / 2;
            StepControl {
                move3d: Move3D {
                    forward,
                    back: !forward,
                    right: idx % 3 == 0,
                    ..Move3D::default()
                },
                ..StepControl::default()
            }
        },
    );
    assert!(outcome.final_frame.shadow.is_some());
    assert!(diff_pixels(&outcome.first_pixels, &outcome.mid_pixels) > 150);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s05_follow_camera_smoothing_vs_reduced_motion() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(45);

    let eased = run_3d_scenario(
        "s05a_follow_camera_eased",
        (DEFAULT_W, DEFAULT_H),
        frames,
        scene3d,
        &project.models,
        RunFlags::default(),
        |_, _| StepControl {
            move3d: Move3D {
                right: true,
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );
    let snap = run_3d_scenario(
        "s05b_follow_camera_reduced_motion",
        (DEFAULT_W, DEFAULT_H),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: true,
            with_hud: false,
        },
        |_, _| StepControl {
            move3d: Move3D {
                right: true,
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );

    assert!(
        eased.max_camera_lag > 0.0,
        "default follow camera eases smoothly"
    );
    assert_eq!(
        snap.max_camera_lag, 0.0,
        "reduced_motion eliminates camera lag"
    );
    assert!(diff_pixels(&eased.last_pixels, &snap.last_pixels) > 50);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s06_skinned_idle_walk_locomotion_blend() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(75);
    let outcome = run_3d_scenario(
        "s06_skinned_locomotion_blend",
        (DEFAULT_W, DEFAULT_H),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, _| {
            let walking = (10..50).contains(&idx);
            StepControl {
                move3d: Move3D {
                    right: walking && idx < 30,
                    left: walking && idx >= 30,
                    ..Move3D::default()
                },
                ..StepControl::default()
            }
        },
    );
    assert!(outcome.final_frame.meshes.len() >= 2);
    assert!(diff_pixels(&outcome.first_pixels, &outcome.mid_pixels) > 150);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s07_pbr_lighting_and_headlight_fallback() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let mut no_light = project.scene.scene3d.as_ref().unwrap().clone();
    no_light.light = None;
    let frames = scaled_frames(30);
    let outcome = run_3d_scenario(
        "s07_headlight_fallback",
        (DEFAULT_W, DEFAULT_H),
        frames,
        &no_light,
        &project.models,
        RunFlags::default(),
        |_, _| StepControl {
            move3d: Move3D {
                forward: true,
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );
    assert!(outcome.final_frame.shadow.is_none());
    assert!(non_black_count(&outcome.last_pixels) > 500);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s08_near_plane_clipping_and_backface_culling() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let mut scene3d = project.scene.scene3d.as_ref().unwrap().clone();
    // Move character toward the camera so its box and bound mesh cross near-plane gracefully.
    let frames = scaled_frames(60);
    if let Some(cam) = scene3d.camera.as_mut() {
        cam.eye = [0.0, 1.5, 4.5];
    }
    let outcome = run_3d_scenario(
        "s08_near_plane_clipping",
        (DEFAULT_W, DEFAULT_H),
        frames,
        &scene3d,
        &project.models,
        RunFlags {
            reduced_motion: true,
            with_hud: false,
        },
        |_, _| StepControl {
            move3d: Move3D {
                back: true,
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );
    assert!(non_black_count(&outcome.last_pixels) > 100);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s09_hud_overlay_pause_and_win_over_depth_pass() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(75);
    let outcome = run_3d_scenario(
        "s09_hud_overlay_pause_win",
        (DEFAULT_W, DEFAULT_H),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, _| StepControl {
            paused: (20..40).contains(&idx),
            move3d: Move3D {
                right: !(20..40).contains(&idx),
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );
    // Top-left HUD strip must contain non-black pixels over the 3D scene.
    let last_pixels = &outcome.last_pixels;
    let top_hud_lit = (10..200)
        .flat_map(|x| (8..28).map(move |y| pixel_at(last_pixels, DEFAULT_W, x, y)))
        .filter(|px| *px != [0, 0, 0, 255])
        .count();
    assert!(
        top_hud_lit > 100,
        "HUD overlay must render over 3D depth pass"
    );
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s10_stress_multi_body_48_instances_120_frames() {
    let project = luxury_scene::load_project(&sample_path("gltf-triangle-project")).unwrap();
    let asset = AssetBinding {
        asset_id: project.models[0].id,
        node: 0,
    };
    let mut extras = Vec::with_capacity(45);
    for i in 0..45u128 {
        let row = (i / 9) as f32;
        let col = (i % 9) as f32;
        extras.push(Body3DDocument {
            id: Uuid::from_u128(5000 + i),
            name: format!("Prop{i}"),
            half_extents: [0.35, 0.45, 0.35],
            center: [
                (col - 4.0) * 1.8,
                0.55 + (i % 3) as f32 * 0.4,
                -7.5 - row * 1.6,
            ],
            dynamic: false,
            asset: Some(asset),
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
    let scene3d = synthetic_arena_scene(Some(asset), extras);
    let frames = scaled_frames(120);
    let outcome = run_3d_scenario(
        "s10_stress_48_meshes_120f",
        (640, 360),
        frames,
        &scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, _| {
            let phase = idx % 80;
            StepControl {
                move3d: Move3D {
                    left: phase < 40,
                    right: phase >= 40,
                    forward: idx % 50 < 25,
                    jump: idx % 45 == 0,
                    ..Move3D::default()
                },
                ..StepControl::default()
            }
        },
    );
    assert_eq!(outcome.final_frame.meshes.len(), 46);
    assert!(outcome.stats_steady.frames >= 1);
    assert!(outcome.stats_steady.fps_avg > 0.0);
    assert!(outcome.stats_steady.fps_1pct_low > 0.0);
    assert!(outcome.stats_steady.max_ms >= outcome.stats_steady.avg_ms);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s11_resolution_scaling_hd_1280x720_3d_benchmark() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(60);
    let outcome = run_3d_scenario(
        "s11_hd_1280x720_walk3d",
        (1280, 720),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        |idx, _| StepControl {
            move3d: Move3D {
                right: idx < frames - 10,
                jump: idx == 8,
                ..Move3D::default()
            },
            ..StepControl::default()
        },
    );
    assert!(non_black_count(&outcome.last_pixels) > 2000);
    assert!(outcome.stats_all.fps_1pct_low <= outcome.stats_all.fps_avg + 1e-6);
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn s12_reproducible_trajectory_pixel_determinism_3d() {
    let project = luxury_scene::load_project(&sample_path("gltf-walk-project")).unwrap();
    let scene3d = project.scene.scene3d.as_ref().unwrap();
    let frames = scaled_frames(36);
    let drive = |idx: usize, _s: &mut PlaySession3D| StepControl {
        move3d: Move3D {
            right: idx < 24,
            forward: (8..28).contains(&idx),
            jump: idx == 6,
            ..Move3D::default()
        },
        ..StepControl::default()
    };

    let run_a = run_3d_scenario(
        "s12a_determinism_pass_a",
        (320, 180),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        drive,
    );
    let run_b = run_3d_scenario(
        "s12b_determinism_pass_b",
        (320, 180),
        frames,
        scene3d,
        &project.models,
        RunFlags {
            reduced_motion: false,
            with_hud: true,
        },
        drive,
    );

    assert_eq!(run_a.final_pos, run_b.final_pos);
    assert_eq!(run_a.first_pixels, run_b.first_pixels);
    assert_eq!(run_a.last_pixels, run_b.last_pixels);
}

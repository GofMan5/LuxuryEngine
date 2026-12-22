//! Offscreen GPU verification & visual capture for the AAA Character Stack + Test Gym:
//! - Loads games/character-gym (real Blender 5.3.1 rigged humanoid + 4 clips + Schema 11 gym)
//! - Verifies BoneMat3x4 SSBO skinning on Vulkan / DX12 (`LUXURY_TEST_BACKEND`)
//! - Saves 6 PNG screenshots to %TEMP%\luxury_char_gym_shots\ (optional `LUXURY_GYM_SHOTS=1`)
//! - Benchmarks CPU cost of 1 vs 20 simultaneous Foot-IK characters

use luxury_player::{
    gym::CharacterGymRuntime,
    hud,
    play3d::{PlaySession3D, STEP},
};
use luxury_render::{
    Backends, Depth, FrameRequest, FrameSize, MsaaSamples, NDC_CAMERA, OffscreenRenderer,
    RenderQuality, create_offscreen_device,
};
use luxury_runtime::{CharacterLocomotionRig, Move3D, OrbitCamera3D, Quat, Vec3};
use std::{path::PathBuf, time::Instant};

fn backend_from_env() -> (Backends, &'static str) {
    match std::env::var("LUXURY_TEST_BACKEND")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "dx12" => (Backends::DX12, "dx12"),
        _ => (Backends::VULKAN, "vulkan"),
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut buf = Vec::with_capacity(4 + data.len());
    buf.extend_from_slice(tag);
    buf.extend_from_slice(data);
    out.extend_from_slice(&crc32(&buf).to_be_bytes());
}

fn write_rgba_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) {
    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64 + (raw.len() / 65535) * 5);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, ch) in chunks.iter().enumerate() {
        let is_last = u8::from(i + 1 == chunks.len());
        zlib.push(is_last);
        let len = ch.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png).expect("write png");
}

fn render_shot(
    renderer: &mut OffscreenRenderer,
    session: &PlaySession3D,
    gym: &CharacterGymRuntime,
    models: &[luxury_scene::ModelAsset],
    size: FrameSize,
    shot_path: Option<&std::path::Path>,
) {
    let frame = session
        .frame(models, size.width as f32 / size.height as f32)
        .expect("build gym play frame");
    let mut hud_scene = hud::initial_scene();
    hud::push_gym_panel(
        &mut hud_scene.quads,
        &gym.hud_view(),
        size.width,
        size.height,
        1.0,
    );
    let mut quality = RenderQuality::cinematic();
    quality.taa = false;
    quality.atmosphere = frame.atmosphere.unwrap_or_default();
    let req = FrameRequest::new(&frame.boxes, NDC_CAMERA, size)
        .with_depth(Depth::Test)
        .with_msaa(MsaaSamples::X4)
        .with_quality(quality)
        .with_mesh_instances(&frame.meshes)
        .with_mesh_lighting(frame.lighting)
        .with_shadow_cascade(frame.shadow_cascade)
        .with_local_lights(&frame.local_lights)
        .with_particles(&frame.particles)
        .with_overlay(&hud_scene);
    let pixels = renderer
        .render_to_buffer_with_overlay(req, frame.shadow, |_| Ok(()))
        .expect("offscreen render");
    assert_eq!(pixels.len(), (size.width * size.height * 4) as usize);
    let mut distinct = std::collections::HashSet::new();
    for px in pixels.as_chunks::<4>().0.iter().step_by(19) {
        distinct.insert((px[0] / 8, px[1] / 8, px[2] / 8));
    }
    assert!(
        distinct.len() >= 8,
        "rendered gym shot looks flat/empty: {} buckets",
        distinct.len()
    );
    if let Some(path) = shot_path {
        write_rgba_png(path, size.width, size.height, &pixels);
        eprintln!("event=gym_shot_saved path={}", path.display());
    }
}

fn set_close_cam(session: &mut PlaySession3D, target: Vec3, offset: Vec3) {
    let eye = target + offset;
    let forward = (target - eye).normalize();
    let view = luxury_runtime::CameraView3D {
        pose: luxury_runtime::CameraPose3D {
            eye,
            forward,
            up: Vec3::Y,
        },
        camera: luxury_runtime::Camera3D::new(48.0, 0.1, 150.0).expect("valid camera"),
    };
    session.set_orbit_camera(Some(OrbitCamera3D::from_authored(&view, target, true)));
}

#[test]
#[ignore = "requires GPU adapter; run with --ignored --test-threads=1"]
fn character_gym_renders_humanoid_ik_ramps_run_ragdoll_and_benches_20_chars() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games/character-gym");
    let project = luxury_scene::load_project(&root).expect("load character-gym");
    let scene = project.scene.scene3d.as_ref().expect("scene3d");
    let mut session = PlaySession3D::new(scene).expect("play session");
    session.set_hide_trigger_boxes(true);
    let mut gym = CharacterGymRuntime::load_optional(&root, session.world(), &project.models)
        .expect("load gym")
        .expect("character_gym.json present");
    let char_id = session.world().character_id().expect("char id");
    let humanoid_asset = project
        .models
        .iter()
        .find(|m| m.id == gym.asset_id)
        .expect("humanoid model");
    assert_eq!(humanoid_asset.model.skins.len(), 1);
    assert_eq!(humanoid_asset.model.skins[0].joints.len(), 20);
    assert_eq!(humanoid_asset.model.animations.len(), 4);

    let (backend, backend_name) = backend_from_env();
    let (_adapter, device, queue) =
        pollster::block_on(create_offscreen_device(backend)).expect("create offscreen device");
    let mut renderer = OffscreenRenderer::new(device, queue);
    let size = FrameSize {
        width: 1280,
        height: 720,
    };
    let save_shots = std::env::var("LUXURY_GYM_SHOTS").is_ok_and(|v| v == "1");
    let shot_dir = std::env::temp_dir().join("luxury_char_gym_shots");
    if save_shots {
        std::fs::create_dir_all(&shot_dir).expect("create shot dir");
    }
    let path_for = |name: &str| save_shots.then(|| shot_dir.join(format!("{backend_name}_{name}")));

    // --- Shot 1 & 2: Standing on stair edge (IK OFF vs IK ON) ---
    let stair_pos = [0.0, 1.25, -1.95];
    session
        .world_mut()
        .set_body_pose_and_velocity(char_id, stair_pos, Quat::IDENTITY, [0.0; 3])
        .unwrap();
    gym.rig.config_mut().foot_ik.enabled = false;
    gym.show_gizmos = false;
    for _ in 0..35 {
        gym.advance(&mut session, &project.models, STEP, Move3D::default())
            .unwrap();
    }
    let p_stair = Vec3::from(session.world().body(char_id).unwrap().position);
    set_close_cam(
        &mut session,
        p_stair - Vec3::Y * 0.25,
        Vec3::new(2.3, 0.45, -1.9),
    );
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("01_stairs_ik_off.png").as_deref(),
    );

    gym.rig.config_mut().foot_ik.enabled = true;
    gym.show_gizmos = true;
    for _ in 0..45 {
        gym.advance(&mut session, &project.models, STEP, Move3D::default())
            .unwrap();
    }
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("02_stairs_ik_on.png").as_deref(),
    );

    // --- Shot 3 & 4: Standing on 30° ramp (IK OFF vs IK ON) ---
    let ramp_pos = [7.8, 1.75, -0.35];
    gym.rig.config_mut().foot_ik.enabled = false;
    gym.show_gizmos = false;
    session
        .world_mut()
        .set_body_pose_and_velocity(char_id, ramp_pos, Quat::IDENTITY, [0.0; 3])
        .unwrap();
    for _ in 0..35 {
        gym.advance(&mut session, &project.models, STEP, Move3D::default())
            .unwrap();
    }
    let p_ramp = Vec3::from(session.world().body(char_id).unwrap().position);
    set_close_cam(
        &mut session,
        p_ramp - Vec3::Y * 0.25,
        Vec3::new(2.6, 0.55, -0.8),
    );
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("03_ramp30_ik_off.png").as_deref(),
    );

    gym.rig.config_mut().foot_ik.enabled = true;
    gym.show_gizmos = true;
    for _ in 0..45 {
        gym.advance(&mut session, &project.models, STEP, Move3D::default())
            .unwrap();
    }
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("04_ramp30_ik_on.png").as_deref(),
    );

    // --- Shot 5: Mid-stride Run ---
    gym.reset(&mut session, &project.models).unwrap();
    gym.rig.config_mut().foot_ik.enabled = true;
    gym.show_gizmos = false;
    let run_in = Move3D {
        forward: true,
        sprint: true,
        ..Move3D::default()
    };
    for _ in 0..45 {
        gym.advance(&mut session, &project.models, STEP, run_in)
            .unwrap();
    }
    let p_run = Vec3::from(session.world().body(char_id).unwrap().position);
    set_close_cam(&mut session, p_run, Vec3::new(2.9, 0.95, -2.4));
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("05_run_stride.png").as_deref(),
    );

    // --- Shot 6: Active Ragdoll (on flat floor clear of the stairs so every joint reads crisply!) ---
    gym.reset(&mut session, &project.models).unwrap();
    session
        .world_mut()
        .set_body_pose_and_velocity(char_id, [1.8, 1.05, -5.8], Quat::IDENTITY, [0.0; 3])
        .unwrap();
    gym.advance(&mut session, &project.models, STEP, Move3D::default())
        .unwrap();
    gym.toggle_ragdoll(session.world_mut()).unwrap();
    for _ in 0..85 {
        gym.advance(&mut session, &project.models, STEP, Move3D::default())
            .unwrap();
    }
    let rag_pelvis = gym
        .rig
        .ragdoll_instance()
        .and_then(|r| session.world().body(r.bones[0].1))
        .map(|b| Vec3::from(b.position))
        .unwrap_or(Vec3::new(1.8, 0.35, -5.8));
    set_close_cam(&mut session, rag_pelvis, Vec3::new(2.3, 1.35, -2.3));
    render_shot(
        &mut renderer,
        &session,
        &gym,
        &project.models,
        size,
        path_for("06_ragdoll.png").as_deref(),
    );
    assert!(
        gym.rig
            .skin_palette
            .iter()
            .flatten()
            .flatten()
            .all(|v| v.is_finite()),
        "ragdoll GPU skin palette must be finite"
    );

    // --- CPU Perf Benchmark: 1 vs 20 simultaneous IK characters (anim + RM + FK + Foot IK + palette) ---
    gym.reset(&mut session, &project.models).unwrap();
    let cfg = gym.rig.config().clone();
    let model = &humanoid_asset.model;
    let world = session.world();
    let body_to_world = gym.rig.body_to_world(world);
    let ticks = 120;

    let mut poses: Vec<luxury_runtime::CharacterPoseBuffer> = (0..20)
        .map(|_| luxury_runtime::CharacterPoseBuffer::from_model(model))
        .collect();
    let mut locos: Vec<luxury_runtime::LocomotionRig> = (0..20)
        .map(|_| luxury_runtime::LocomotionRig::new(cfg.clips))
        .collect();
    let mut rms: Vec<luxury_runtime::RootMotionExtractor> = (0..20)
        .map(|_| luxury_runtime::RootMotionExtractor::new(cfg.root_motion))
        .collect();
    let mut iks: Vec<luxury_runtime::FootIkState> = (0..20)
        .map(|_| luxury_runtime::FootIkState::default())
        .collect();
    let mut palettes: Vec<[[[f32; 4]; 4]; 64]> =
        vec![[luxury_runtime::Mat4::IDENTITY.to_cols_array_2d(); 64]; 20];

    let t1 = Instant::now();
    for _ in 0..ticks {
        let ev = locos[0].evaluate_into(model, &mut poses[0], 3.2, 0.0, true, false, 0.01);
        if let Some(clip) = model.animations.get(ev.primary_clip) {
            let _ = rms[0].extract_and_consume(
                ev.primary_clip,
                clip,
                ev.primary_time,
                ev.primary_looping,
                poses[0].rest[cfg.root_motion.root_bone],
                &mut poses[0].local,
            );
        }
        poses[0].compute_world_mats(model);
        let _ = iks[0].solve_and_apply(
            world,
            model,
            &cfg.foot_ik,
            &mut poses[0],
            body_to_world,
            Some(char_id),
            ev.foot_ik_weight_hint,
            ev.left_contact,
            ev.right_contact,
            0.01,
        );
        poses[0].write_skin_palette(model, 0, &mut palettes[0]);
    }
    let ms_1 = t1.elapsed().as_secs_f64() * 1000.0 / (ticks as f64);

    let t20 = Instant::now();
    for _ in 0..ticks {
        for i in 0..20 {
            let ev = locos[i].evaluate_into(model, &mut poses[i], 3.2, 0.0, true, false, 0.01);
            if let Some(clip) = model.animations.get(ev.primary_clip) {
                let _ = rms[i].extract_and_consume(
                    ev.primary_clip,
                    clip,
                    ev.primary_time,
                    ev.primary_looping,
                    poses[i].rest[cfg.root_motion.root_bone],
                    &mut poses[i].local,
                );
            }
            poses[i].compute_world_mats(model);
            let _ = iks[i].solve_and_apply(
                world,
                model,
                &cfg.foot_ik,
                &mut poses[i],
                body_to_world,
                Some(char_id),
                ev.foot_ik_weight_hint,
                ev.left_contact,
                ev.right_contact,
                0.01,
            );
            poses[i].write_skin_palette(model, 0, &mut palettes[i]);
        }
    }
    let ms_20 = t20.elapsed().as_secs_f64() * 1000.0 / (ticks as f64);
    eprintln!(
        "event=gym_perf backend={backend_name} chars_1_ms={ms_1:.4} chars_20_ms={ms_20:.4} per_char_us={:.2}",
        (ms_20 * 1000.0) / 20.0
    );
    let _ = CharacterLocomotionRig::new(cfg, model);
}

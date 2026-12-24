//! Headless integration tests & Vulkan/DX12 offscreen GPU verification for `first_fps_slice`.

use super::{
    arena::{FIXED_DT, FpsSlice, MAG_SIZE, MAX_HP, PLAYER_ID, ShotResult},
    enemies::{ENEMY_MAX_HP, EnemyState, HEADSHOT_OFFSET_Y},
    sfx::{SFX_DEATH_ID, SFX_HIT_ID, SFX_HURT_ID, SFX_SHOT_ID, SFX_WAVE_ID},
    waves::INTER_WAVE_BREATHER_SECS,
};
use luxury_render::{
    Backends, Depth, FrameRequest, FrameSize, MsaaSamples, NDC_CAMERA, OffscreenRenderer,
    create_offscreen_device,
};
use luxury_runtime::{CursorGrabRequest, GameStatus, Quat, Vec3, nav::find_path};

fn aim_at(game: &mut FpsSlice, target: Vec3) {
    let to = target - game.camera.eye;
    game.camera.yaw_rad = to.x.atan2(-to.z);
    let horiz = (to.x * to.x + to.z * to.z).sqrt().max(1e-4);
    game.camera.pitch_rad = to.y.atan2(horiz);
}

fn kill_all_living(game: &mut FpsSlice, use_headshots: bool) -> bool {
    let mut saw_death = false;
    for _ in 0..40 {
        let Some(pos) = game
            .enemies
            .enemies
            .iter()
            .find(|e| e.state != EnemyState::Dead)
            .map(|e| e.position)
        else {
            break;
        };
        let target = if use_headshots {
            Vec3::new(pos.x, pos.y + HEADSHOT_OFFSET_Y + 0.16, pos.z)
        } else {
            pos
        };
        aim_at(game, target);
        game.fire_cooldown = 0.0;
        if game.mag == 0 {
            game.mag = MAG_SIZE;
        }
        if let ShotResult::HitEnemy { killed, .. } = game.fire_weapon() {
            saw_death |= killed;
        }
    }
    saw_death
}

#[test]
fn full_fps_loop_navmesh_waves_death_sfx_and_3x_restart() {
    let mut game = FpsSlice::new().expect("init arena");
    let baseline_bodies = game.world.bodies().count();
    assert_eq!(game.waves.current_wave, 1);
    assert_eq!(game.enemies.living_count(), 3);
    assert_eq!(game.cursor_request, CursorGrabRequest::Locked);

    // 1. NavMesh obstacle detour proof around right pillar [2.2, 1.4, -4.0] (half [0.68, 1.4, 0.68]).
    assert!(
        !game.nav.is_world_walkable(Vec3::new(2.2, 0.0, -4.0)),
        "pillar cell must be unwalkable in ChunkedNavMesh"
    );
    let detour = find_path(
        &game.nav,
        Vec3::new(2.2, 0.92, -6.5),
        Vec3::new(2.2, 0.95, 2.0),
    )
    .expect("NavMesh must find detour path around pillar");
    assert!(
        detour.iter().any(|p| (p.x - 2.2).abs() > 0.7),
        "path must detour laterally around cover pillar: {detour:?}"
    );
    assert!(
        detour
            .iter()
            .all(|p| !((1.55..=2.85).contains(&p.x) && (-4.65..=-3.35).contains(&p.z))),
        "path waypoints must not clip inside pillar AABB: {detour:?}"
    );

    // Place enemy 0 behind pillar and verify stepped motion moves toward player without clipping.
    let e0_id = game.enemies.enemies[0].id;
    game.enemies.enemies[0].position = Vec3::new(2.2, 0.90, -6.5);
    game.enemies.enemies[0].wp_len = 0;
    let _ =
        game.world
            .set_body_pose_and_velocity(e0_id, [2.2, 0.90, -6.5], Quat::IDENTITY, [0.0; 3]);
    let _ = game.world.set_body_pose_and_velocity(
        PLAYER_ID,
        [2.2, 0.95, 2.0],
        Quat::IDENTITY,
        [0.0; 3],
    );
    for _ in 0..90 {
        game.hp = MAX_HP;
        game.step(FIXED_DT).expect("step nav detour");
    }
    let e0 = &game.enemies.enemies[0];
    assert!(
        e0.position.z > -6.0,
        "enemy must advance around pillar toward player, z={}",
        e0.position.z
    );
    assert!(
        !((1.6..=2.8).contains(&e0.position.x) && (-4.6..=-3.4).contains(&e0.position.z)),
        "enemy clipped inside pillar: {:?}",
        e0.position
    );

    // 2. Restart clean, verify headshot combat, decals, particles, SFX, and Wave 1 -> 2 -> 3 -> Victory.
    game.restart().expect("clean restart");
    assert_eq!(game.world.bodies().count(), baseline_bodies);

    // Headshot first enemy to verify crit damage & SFX.
    let head_pos = game.enemies.enemies[0].position + Vec3::new(0.0, HEADSHOT_OFFSET_Y + 0.16, 0.0);
    aim_at(&mut game, head_pos);
    let shot = game.fire_weapon();
    assert!(
        matches!(shot, ShotResult::HitEnemy { headshot: true, .. }),
        "expected headshot, got {shot:?}"
    );
    assert!(game.enemies.enemies[0].hp < ENEMY_MAX_HP);
    assert!(!game.decals.is_empty());
    assert!(game.particles.active_count() > 0);
    let mut sfx_buf = Vec::new();
    game.drain_sounds_into(&mut sfx_buf);
    assert!(sfx_buf.iter().any(|s| s.asset_id == SFX_SHOT_ID));
    assert!(sfx_buf.iter().any(|s| s.asset_id == SFX_HIT_ID));

    // Finish Wave 1 -> breather -> Wave 2 (4 enemies).
    assert!(kill_all_living(&mut game, true));
    assert_eq!(game.enemies.living_count(), 0);
    game.drain_sounds_into(&mut sfx_buf);
    assert!(sfx_buf.iter().any(|s| s.asset_id == SFX_DEATH_ID));
    for _ in 0..((INTER_WAVE_BREATHER_SECS / FIXED_DT) as usize + 5) {
        game.step(FIXED_DT).expect("wave 1->2 breather");
    }
    assert_eq!(game.waves.current_wave, 2);
    assert_eq!(game.enemies.living_count(), 4);
    assert!(
        game.medkit_id.is_some(),
        "medkit must respawn between waves"
    );
    game.drain_sounds_into(&mut sfx_buf);
    assert!(sfx_buf.iter().any(|s| s.asset_id == SFX_WAVE_ID));

    // Clear Wave 2 -> Wave 3 (5 enemies) -> Victory.
    assert!(kill_all_living(&mut game, true));
    for _ in 0..((INTER_WAVE_BREATHER_SECS / FIXED_DT) as usize + 5) {
        game.step(FIXED_DT).expect("wave 2->3 breather");
    }
    assert_eq!(game.waves.current_wave, 3);
    assert_eq!(game.enemies.living_count(), 5);
    assert!(kill_all_living(&mut game, true));
    game.step(FIXED_DT).expect("victory step");
    assert_eq!(game.status, GameStatus::Won);
    assert_eq!(game.cursor_request, CursorGrabRequest::Free);
    assert_eq!(game.waves.enemies_killed_total, 12);

    // Validate HUD scene (100% ASCII check).
    let quads = game.build_hud_quads(1280, 720);
    let mut hud_scene = FpsSlice::initial_hud_scene();
    hud_scene.quads = quads;
    hud_scene.validate().expect("Victory HUD valid");

    // 3. Verify GameOver + 3x spotless restart without body/entity leaks.
    game.restart().expect("restart before loss");
    game.apply_damage(120.0);
    assert_eq!(game.status, GameStatus::Lost);
    assert_eq!(game.cursor_request, CursorGrabRequest::Free);
    game.drain_sounds_into(&mut sfx_buf);
    assert!(sfx_buf.iter().any(|s| s.asset_id == SFX_HURT_ID));

    for _ in 0..3 {
        game.restart().expect("clean restart");
        assert_eq!(game.waves.current_wave, 1);
        assert_eq!(game.enemies.living_count(), 3);
        assert_eq!(game.hp, MAX_HP);
        assert_eq!(game.mag, MAG_SIZE);
        assert_eq!(game.score, 0);
        assert_eq!(game.decals.len(), 0);
        assert_eq!(game.particles.active_count(), 0);
        game.drain_sounds_into(&mut sfx_buf);
        assert!(sfx_buf.is_empty());
        assert_eq!(game.world.bodies().count(), baseline_bodies);
    }
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn fps_slice_renders_arena_and_hud_offscreen() {
    let mut game = FpsSlice::new().expect("init arena");
    // Frame 3 rigged enemies clearly across the tactical arena lane behind/between Sculta props.
    let showcase_positions = [[0.0, 0.90, 1.2], [-3.2, 0.90, -0.6], [3.5, 0.90, -0.8]];
    for (enemy, pos) in game.enemies.enemies.iter_mut().zip(showcase_positions) {
        enemy.position = Vec3::from_array(pos);
        enemy.yaw = 0.0;
        enemy.wp_len = 0;
        let _ = game
            .world
            .set_body_pose_and_velocity(enemy.id, pos, Quat::IDENTITY, [0.0; 3]);
    }
    // Step 22 ticks so skeletal Walk/Run animations are mid-stride (never T-pose).
    for _ in 0..22 {
        game.hp = MAX_HP;
        let _ = game.step(FIXED_DT);
    }
    // Aim at center enemy chest and fire one shot so muzzle flash, sparks, and hitmarker show.
    if let Some(target) = game.enemies.enemies.first().map(|e| e.position) {
        aim_at(&mut game, target + Vec3::new(0.0, 0.15, 0.0));
        let _ = game.fire_weapon();
    }

    let width = 1280_u32;
    let height = 720_u32;
    let frame = game.build_render_frame(width, height);
    let mut hud_scene = FpsSlice::initial_hud_scene();
    hud_scene.quads = game.build_hud_quads(width, height);
    hud_scene.validate().expect("HUD OverlayScene valid");

    let backends = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
        Ok("dx12") => Backends::DX12,
        Ok("vulkan") => Backends::VULKAN,
        _ => Backends::VULKAN | Backends::DX12,
    };
    let (_adapter, device, queue) =
        pollster::block_on(create_offscreen_device(backends)).expect("GPU device");
    let mut renderer = OffscreenRenderer::new(device, queue);
    let mut request = FrameRequest::new(
        &frame.scene,
        NDC_CAMERA,
        FrameSize::new(width, height).expect("size"),
    )
    .with_depth(Depth::Test)
    .with_msaa(MsaaSamples::X4)
    .with_quality(FpsSlice::render_quality())
    .with_mesh_instances(&frame.mesh_instances)
    .with_mesh_lighting(frame.lighting)
    .with_shadow_cascade(frame.shadow_cascade)
    .with_local_lights(&frame.local_lights)
    .with_overlay(&hud_scene);
    request.clear = wgpu::Color {
        r: 0.14,
        g: 0.19,
        b: 0.28,
        a: 1.0,
    };
    if !frame.particles.is_empty() {
        request = request.with_particles(&frame.particles);
    }
    let pixels = renderer
        .render_to_buffer_with_overlay(request, frame.shadow, |_| Ok(()))
        .expect("offscreen render");
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    let non_black = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
        .count();
    assert!(non_black > 50_000, "frame must not be black: {non_black}");

    if let Some(out_path) = std::env::var_os("LUXURY_DUMP_FPS_SHOT") {
        let mut ppm = Vec::with_capacity(32 + (width * height * 3) as usize);
        ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
        for px in pixels.as_chunks::<4>().0 {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(out_path, ppm).expect("write ppm");
    }
}

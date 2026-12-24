//! Playable FPS vertical slice built strictly on `luxury-runtime` + `luxury-render` SDK APIs.
//!
//! Features:
//! - NavMesh-guided rigged humanoid enemies (`humanoid.gltf`, instanced `BoneMat3x4` SSBO)
//! - 3-wave spawner (`3 -> 4 -> 5`) with inter-wave breather and medkit respawn
//! - Watertight Sculta cover props (`barricade.gltf`, `pillar.gltf`) + 4-cascade CSM shadows
//! - Spatial `.wav` SFX queue (`SFX_SHOT_ID`..`SFX_WAVE_ID`)
//! - Recoil kick, camera shake, muzzle flash, sparks, bullet decals, and 100% ASCII HUD

use crate::{
    enemies::{EnemyAssets, EnemyRoster, EnemyState},
    props::{ArenaAssets, BARRICADE_HALF_EXTENTS, PILLAR_HALF_EXTENTS},
    sfx::{
        SFX_DEATH_ID, SFX_HEAL_ID, SFX_HIT_ID, SFX_HURT_ID, SFX_RELOAD_ID, SFX_SHOT_ID,
        SFX_STEP_ID, SFX_WAVE_ID,
    },
    waves::{TOTAL_WAVES, WaveAction, WaveSpawner},
};
use luxury_player::font_atlas::{GLYPH_H, GLYPH_STEP, build_atlas_texture, glyph_uv};
use luxury_render::{
    AtmosphereParams, Backfaces, DirectionalShadow, LocalLight, LocalLightKind, MeshInstance,
    MeshLighting, OrientedBox3, OverlayQuad, OverlayScene, ParticleInstance, RenderQuality,
    ShadowCascade, SpriteScene, SpriteTexture, scene3d_oriented_quads_clipped,
};
use luxury_runtime::{
    Camera3D, CameraPose3D, CameraView3D, CollisionFilter, ContactEdgeTracker, CursorGrabRequest,
    DecalKind, DecalRing3D, FirstPersonCamera3D, GameStatus, HudBannerKind, HudOverlay3D,
    InputActionMap, Material3D, Move3D, ParticleBurstConfig, ParticleSystem3D, Prefab3D, Quat,
    SoundEvent3D, SoundEventQueue3D, Vec3, World3D, despawn_entity, nav::ChunkedNavMesh,
    project_clip, raycast_masked, scene3d_meshes::fit_instance_shadow_cascades, spawn_prefab,
};
use luxury_scene::Uuid;
use std::time::Duration;

pub const FIXED_DT: f32 = 1.0 / 60.0;
pub const PLAYER_ID: Uuid = Uuid::from_u128(0xF100_0001);
pub const MEDKIT_ID: Uuid = Uuid::from_u128(0xF100_0200);

pub const MAX_HP: f32 = 100.0;
pub const MAG_SIZE: u32 = 12;
pub const START_RESERVE: u32 = 48;
const RELOAD_SECS: f32 = 0.75;
const FIRE_COOLDOWN_SECS: f32 = 0.14;
const HITMARKER_SECS: f32 = 0.18;
const TEXT_ATLAS_INDEX: usize = 1;
const MEDKIT_POS: [f32; 3] = [-3.2, 0.30, 3.6];
const SUN_DIR: [f32; 3] = [0.48, 0.78, 0.40];
const NAV_TILES: [(i32, i32); 4] = [(-1, -1), (0, -1), (-1, 0), (0, 0)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotResult {
    Missed,
    HitEnemy {
        id: Uuid,
        killed: bool,
        headshot: bool,
    },
    BlockedWorld,
    EmptyMag,
    Cooldown,
}

pub struct RenderFrameData {
    pub scene: SpriteScene,
    pub mesh_instances: Vec<MeshInstance>,
    pub lighting: MeshLighting,
    pub shadow: Option<DirectionalShadow>,
    pub shadow_cascade: Option<ShadowCascade>,
    pub local_lights: Vec<LocalLight>,
    pub particles: Vec<ParticleInstance>,
    pub atmosphere: AtmosphereParams,
}

pub struct FpsSlice {
    pub world: World3D,
    pub nav: ChunkedNavMesh,
    pub enemy_assets: EnemyAssets,
    pub arena_assets: ArenaAssets,
    pub enemies: EnemyRoster,
    pub waves: WaveSpawner,
    pub camera: FirstPersonCamera3D,
    pub input: InputActionMap,
    pub cursor_request: CursorGrabRequest,
    pub particles: ParticleSystem3D,
    pub decals: DecalRing3D,
    pub sounds: SoundEventQueue3D,
    pub edges: ContactEdgeTracker,
    pub status: GameStatus,
    pub paused: bool,
    pub hp: f32,
    pub mag: u32,
    pub reserve: u32,
    pub score: u32,
    pub reload_timer: f32,
    pub fire_cooldown: f32,
    pub hitmarker_timer: f32,
    pub hitmarker_kill: bool,
    pub hitmarker_headshot: bool,
    pub wave_banner_timer: f32,
    pub wave_banner_num: u32,
    pub recoil_pitch: f32,
    pub shake_timer: f32,
    pub step_timer: f32,
    pub elapsed_secs: f32,
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub medkit_id: Option<Uuid>,
    pub restart_count: u32,
    ray_scratch: Vec<u32>,
    decal_boxes_buf: Vec<OrientedBox3>,
    local_lights_buf: Vec<LocalLight>,
}

impl FpsSlice {
    pub fn new() -> Result<Self, String> {
        let enemy_assets = EnemyAssets::load_humanoid()?;
        let arena_assets = ArenaAssets::load()?;
        let world = World3D::with_gravity(9.81).map_err(|e| format!("world init: {e}"))?;
        let mut slice = Self {
            world,
            nav: ChunkedNavMesh::default(),
            enemy_assets,
            arena_assets,
            enemies: EnemyRoster::new(),
            waves: WaveSpawner::new(),
            camera: FirstPersonCamera3D::new(
                Vec3::new(0.0, 0.0, 7.5),
                Vec3::new(0.0, 1.65, 0.0),
                74.0,
            ),
            input: InputActionMap::new(),
            cursor_request: CursorGrabRequest::Locked,
            particles: ParticleSystem3D::default(),
            decals: DecalRing3D::default(),
            sounds: SoundEventQueue3D::default(),
            edges: ContactEdgeTracker::with_capacity(32, 8),
            status: GameStatus::Playing,
            paused: false,
            hp: MAX_HP,
            mag: MAG_SIZE,
            reserve: START_RESERVE,
            score: 0,
            reload_timer: 0.0,
            fire_cooldown: 0.0,
            hitmarker_timer: 0.0,
            hitmarker_kill: false,
            hitmarker_headshot: false,
            wave_banner_timer: 2.2,
            wave_banner_num: 1,
            recoil_pitch: 0.0,
            shake_timer: 0.0,
            step_timer: 0.0,
            elapsed_secs: 0.0,
            shots_fired: 0,
            shots_hit: 0,
            medkit_id: None,
            restart_count: 0,
            ray_scratch: Vec::with_capacity(32),
            decal_boxes_buf: Vec::with_capacity(32),
            local_lights_buf: Vec::with_capacity(4),
        };
        slice.setup_actions();
        slice.rebuild_world().map_err(|e| format!("rebuild: {e}"))?;
        Ok(slice)
    }

    fn setup_actions(&mut self) {
        for name in [
            "forward", "back", "left", "right", "jump", "sprint", "fire", "reload",
        ] {
            self.input.register_action(name);
        }
    }

    pub fn arena_atmosphere() -> AtmosphereParams {
        AtmosphereParams {
            sky_zenith: [0.16, 0.28, 0.54],
            fog_density: 0.0085,
            sky_horizon: [0.54, 0.62, 0.76],
            fog_height_falloff: 0.06,
            sky_ground: [0.12, 0.14, 0.18],
            fog_color: [0.42, 0.49, 0.60],
            fog_start: 18.0,
        }
    }

    pub fn render_quality() -> RenderQuality {
        let mut quality = RenderQuality::cinematic();
        quality.atmosphere = Self::arena_atmosphere();
        quality.exposure = 1.05;
        quality
    }

    pub fn restart(&mut self) -> Result<(), luxury_runtime::World3DError> {
        self.restart_count = self.restart_count.saturating_add(1);
        self.particles.reset();
        self.decals.clear();
        self.sounds.clear();
        self.edges.reset();
        self.waves.reset();
        self.status = GameStatus::Playing;
        self.paused = false;
        self.cursor_request = CursorGrabRequest::Locked;
        self.hp = MAX_HP;
        self.mag = MAG_SIZE;
        self.reserve = START_RESERVE;
        self.score = 0;
        self.reload_timer = 0.0;
        self.fire_cooldown = 0.0;
        self.hitmarker_timer = 0.0;
        self.hitmarker_kill = false;
        self.hitmarker_headshot = false;
        self.wave_banner_timer = 2.0;
        self.wave_banner_num = 1;
        self.recoil_pitch = 0.0;
        self.shake_timer = 0.0;
        self.step_timer = 0.0;
        self.elapsed_secs = 0.0;
        self.shots_fired = 0;
        self.shots_hit = 0;
        self.rebuild_world()
    }

    fn spawn_medkit(&mut self) -> Result<(), luxury_runtime::World3DError> {
        if self.medkit_id.is_some() {
            return Ok(());
        }
        let medkit_prefab = Prefab3D {
            half_extents: [0.35, 0.28, 0.35],
            dynamic: false,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_DEBRIS,
                mask: 0,
            },
            ..Prefab3D::default()
        };
        spawn_prefab(
            &mut self.world,
            &medkit_prefab,
            MEDKIT_POS,
            Quat::IDENTITY,
            Some(MEDKIT_ID),
        )?;
        self.medkit_id = Some(MEDKIT_ID);
        Ok(())
    }

    fn spawn_wave(&mut self, wave: u32, count: usize) -> Result<(), luxury_runtime::World3DError> {
        let player_pos = self
            .world
            .body(PLAYER_ID)
            .map(|b| Vec3::from_array(b.position))
            .unwrap_or(Vec3::new(0.0, 0.95, 7.5));
        for slot in 0..count {
            let pos = self.waves.next_spawn_pos(player_pos, slot);
            self.enemies
                .spawn_enemy(&mut self.world, &self.enemy_assets, pos, wave)?;
        }
        self.wave_banner_num = wave;
        self.wave_banner_timer = 2.2;
        Ok(())
    }

    fn rebuild_world(&mut self) -> Result<(), luxury_runtime::World3DError> {
        self.world = World3D::with_gravity(9.81)?;
        self.enemies = EnemyRoster::new();
        self.medkit_id = None;

        let static_world = Prefab3D {
            dynamic: false,
            material: Material3D::CONCRETE,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_WORLD,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };

        // 1. Spawn static floor, perimeter walls, and Sculta cover props FIRST for NavMesh baking.
        let floor = Prefab3D {
            half_extents: [12.0, 0.5, 12.0],
            ..static_world.clone()
        };
        spawn_prefab(
            &mut self.world,
            &floor,
            [0.0, -0.5, 0.0],
            Quat::IDENTITY,
            None,
        )?;
        let covers: [([f32; 3], [f32; 3]); 8] = [
            ([0.0, 2.5, -12.0], [12.5, 2.5, 0.5]),
            ([0.0, 2.5, 12.0], [12.5, 2.5, 0.5]),
            ([-12.0, 2.5, 0.0], [0.5, 2.5, 12.0]),
            ([12.0, 2.5, 0.0], [0.5, 2.5, 12.0]),
            (
                [-6.8, BARRICADE_HALF_EXTENTS[1], 2.5],
                BARRICADE_HALF_EXTENTS,
            ),
            (
                [6.8, BARRICADE_HALF_EXTENTS[1], 2.5],
                BARRICADE_HALF_EXTENTS,
            ),
            ([-2.2, PILLAR_HALF_EXTENTS[1], -4.0], PILLAR_HALF_EXTENTS),
            ([2.2, PILLAR_HALF_EXTENTS[1], -4.0], PILLAR_HALF_EXTENTS),
        ];
        for (pos, he) in covers {
            let p = Prefab3D {
                half_extents: he,
                ..static_world.clone()
            };
            spawn_prefab(&mut self.world, &p, pos, Quat::IDENTITY, None)?;
        }

        // 2. Bake 4 ChunkedNavMesh tiles covering arena bounds [-12..12] x [-12..12].
        self.nav = ChunkedNavMesh::default();
        for (tx, tz) in NAV_TILES {
            self.nav.build_tile(tx, tz, &self.world, 12.0, 45.0);
        }

        // 3. Spawn player capsule, Wave 1 enemies, and medkit AFTER NavMesh baking.
        let player_prefab = Prefab3D {
            half_extents: [0.4, 0.9, 0.4],
            shape: luxury_scene::ColliderShape3D::Capsule,
            dynamic: true,
            material: Material3D::CHARACTER,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_PLAYER,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        spawn_prefab(
            &mut self.world,
            &player_prefab,
            [0.0, 0.95, 7.5],
            Quat::IDENTITY,
            Some(PLAYER_ID),
        )?;
        self.world.set_character(PLAYER_ID, 6.2)?;
        self.camera =
            FirstPersonCamera3D::new(Vec3::new(0.0, 0.0, 7.5), Vec3::new(0.0, 1.65, 0.0), 74.0);
        self.spawn_wave(1, WaveSpawner::enemy_count_for_wave(1))?;
        self.spawn_medkit()?;
        Ok(())
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.cursor_request = if paused || self.status != GameStatus::Playing {
            CursorGrabRequest::Free
        } else {
            CursorGrabRequest::Locked
        };
    }

    pub fn look(&mut self, delta_yaw_rad: f32, delta_pitch_rad: f32) {
        if !self.paused && self.status == GameStatus::Playing {
            self.camera.look(delta_yaw_rad, delta_pitch_rad);
        }
    }

    pub fn trigger_reload(&mut self) {
        if self.paused || self.status != GameStatus::Playing {
            return;
        }
        if self.reload_timer <= 0.0 && self.mag < MAG_SIZE && self.reserve > 0 {
            self.reload_timer = RELOAD_SECS;
            self.sounds
                .play_sound_at(self.camera.eye.to_array(), SFX_RELOAD_ID, 0.7, 1.0);
        }
    }

    pub fn fire_weapon(&mut self) -> ShotResult {
        if self.paused || self.status != GameStatus::Playing {
            return ShotResult::Cooldown;
        }
        if self.fire_cooldown > 0.0 || self.reload_timer > 0.0 {
            return ShotResult::Cooldown;
        }
        if self.mag == 0 {
            self.trigger_reload();
            return ShotResult::EmptyMag;
        }

        self.mag -= 1;
        self.shots_fired = self.shots_fired.saturating_add(1);
        self.fire_cooldown = FIRE_COOLDOWN_SECS;
        self.recoil_pitch = (self.recoil_pitch + 0.022).min(0.085);
        self.shake_timer = self.shake_timer.max(0.075);

        let origin = self.camera.eye.to_array();
        let fwd = self.camera.forward();
        let forward = fwd.to_array();
        let right = fwd.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
        let muzzle = (self.camera.eye + fwd * 1.15 + right * 0.24 - Vec3::Y * 0.16).to_array();
        let mut flash = ParticleBurstConfig::muzzle_flash(muzzle, forward);
        flash.size = 0.085;
        flash.count = 5;
        flash.color_start = [1.0, 0.88, 0.42, 0.95];
        flash.color_end = [1.0, 0.38, 0.06, 0.0];
        self.particles.spawn_burst(flash);
        self.sounds.play_sound_at(muzzle, SFX_SHOT_ID, 0.9, 1.0);

        let enemy_hit = raycast_masked(
            &self.world,
            origin,
            forward,
            60.0,
            CollisionFilter::LAYER_DYNAMIC,
            Some(PLAYER_ID),
            &mut self.ray_scratch,
        );
        let world_hit = raycast_masked(
            &self.world,
            origin,
            forward,
            60.0,
            CollisionFilter::LAYER_WORLD,
            Some(PLAYER_ID),
            &mut self.ray_scratch,
        );

        let hit_opt = match (enemy_hit, world_hit) {
            (Some(e), Some(w)) if e.distance <= w.distance => Some(e),
            (Some(e), None) => Some(e),
            _ => None,
        };
        if let Some(hit) = hit_opt {
            self.shots_hit = self.shots_hit.saturating_add(1);
            self.hitmarker_timer = HITMARKER_SECS;
            self.particles
                .spawn_burst(ParticleBurstConfig::sparks(hit.point, hit.normal));
            self.decals
                .spawn(hit.point, hit.normal, 0.11, DecalKind::BulletImpact, 12.0);
            if let Some(outcome) = self
                .enemies
                .apply_hit(&mut self.world, hit.body_id, hit.point)
            {
                self.hitmarker_kill = outcome.killed;
                self.hitmarker_headshot = outcome.headshot;
                let pitch = if outcome.headshot { 1.45 } else { 1.08 };
                self.sounds
                    .play_sound_at(hit.point, SFX_HIT_ID, 0.95, pitch);
                if outcome.killed {
                    self.score =
                        self.score
                            .saturating_add(if outcome.headshot { 200 } else { 100 });
                    self.waves.record_kill();
                    self.sounds
                        .play_sound_at(hit.point, SFX_DEATH_ID, 0.95, 1.0);
                    self.particles
                        .spawn_burst(ParticleBurstConfig::sparks(hit.point, [0.0, 1.0, 0.0]));
                }
                return ShotResult::HitEnemy {
                    id: outcome.enemy_id,
                    killed: outcome.killed,
                    headshot: outcome.headshot,
                };
            }
            ShotResult::Missed
        } else if let Some(wall) = world_hit {
            self.particles
                .spawn_burst(ParticleBurstConfig::sparks(wall.point, wall.normal));
            self.decals
                .spawn(wall.point, wall.normal, 0.10, DecalKind::BulletImpact, 14.0);
            ShotResult::BlockedWorld
        } else {
            ShotResult::Missed
        }
    }

    pub fn apply_damage(&mut self, amount: f32) {
        if self.status != GameStatus::Playing || amount <= 0.0 {
            return;
        }
        self.hp = (self.hp - amount).max(0.0);
        self.shake_timer = self.shake_timer.max(0.16);
        self.sounds
            .play_sound_at(self.camera.eye.to_array(), SFX_HURT_ID, 0.92, 0.92);
        if self.hp <= 0.0 {
            self.status = GameStatus::Lost;
            self.cursor_request = CursorGrabRequest::Free;
        }
    }

    pub fn step(&mut self, dt_secs: f32) -> Result<(), luxury_runtime::World3DError> {
        let dt = dt_secs.clamp(0.0, 0.05);
        self.particles.step(dt);
        self.decals.step(dt);
        if self.paused || self.status != GameStatus::Playing {
            return Ok(());
        }
        self.elapsed_secs += dt;
        self.fire_cooldown = (self.fire_cooldown - dt).max(0.0);
        self.hitmarker_timer = (self.hitmarker_timer - dt).max(0.0);
        self.wave_banner_timer = (self.wave_banner_timer - dt).max(0.0);
        self.recoil_pitch = (self.recoil_pitch - dt * 0.22).max(0.0);
        self.shake_timer = (self.shake_timer - dt).max(0.0);

        if self.reload_timer > 0.0 {
            self.reload_timer -= dt;
            if self.reload_timer <= 0.0 {
                let need = MAG_SIZE.saturating_sub(self.mag);
                let taken = need.min(self.reserve);
                self.mag += taken;
                self.reserve -= taken;
            }
        }
        if self.input.just_pressed("reload") {
            self.trigger_reload();
        }
        if self.input.is_pressed("fire") && self.fire_cooldown <= 0.0 && self.reload_timer <= 0.0 {
            let _ = self.fire_weapon();
        }

        let fwd_h = Vec3::new(self.camera.yaw_rad.sin(), 0.0, -self.camera.yaw_rad.cos());
        let right_h = Vec3::new(-fwd_h.z, 0.0, fwd_h.x);
        let mut wish = Vec3::ZERO;
        if self.input.is_pressed("forward") {
            wish += fwd_h;
        }
        if self.input.is_pressed("back") {
            wish -= fwd_h;
        }
        if self.input.is_pressed("right") {
            wish += right_h;
        }
        if self.input.is_pressed("left") {
            wish -= right_h;
        }
        let moving = wish.length_squared() > 1e-5;
        let sprinting = self.input.is_pressed("sprint");
        let move_xz_milli = if moving {
            let w = wish.normalize();
            [(w.x * 1000.0).round() as i16, (w.z * 1000.0).round() as i16]
        } else {
            [0, 0]
        };
        let mv = Move3D {
            move_xz_milli,
            jump: self.input.just_pressed("jump"),
            sprint: sprinting,
            ..Move3D::default()
        };
        self.world.step(Duration::from_secs_f32(dt), mv)?;
        self.input.begin_tick();

        let _edges = self.edges.update_contacts(self.world.contact_events());

        let mut player_pos = Vec3::new(0.0, 0.95, 7.5);
        if let Some(player) = self.world.body(PLAYER_ID) {
            player_pos = Vec3::from_array(player.position);
            let anchor = Vec3::new(player_pos.x, player_pos.y - 0.9, player_pos.z);
            self.camera.update(anchor, dt);
            let grounded = player_pos.y <= 1.08;
            if moving && grounded {
                self.step_timer -= dt;
                if self.step_timer <= 0.0 {
                    self.step_timer = if sprinting { 0.30 } else { 0.44 };
                    let pitch = 0.92 + ((self.elapsed_secs * 13.0).sin() * 0.08);
                    self.sounds
                        .play_sound_at(anchor.to_array(), SFX_STEP_ID, 0.42, pitch);
                }
            } else {
                self.step_timer = 0.12;
            }
            if let Some(mk_id) = self.medkit_id
                && self.hp < MAX_HP
                && let Some(mk) = self.world.body(mk_id)
                && (player_pos - Vec3::from_array(mk.position)).length() < 1.25
            {
                self.hp = (self.hp + 40.0).min(MAX_HP);
                let _ = despawn_entity(&mut self.world, mk_id);
                self.medkit_id = None;
                self.sounds
                    .play_sound_at(mk.position, SFX_HEAL_ID, 0.85, 1.15);
            }
        }

        let enemy_ev = self.enemies.step(
            &mut self.world,
            &self.nav,
            &self.enemy_assets,
            player_pos,
            dt,
        );
        if enemy_ev.player_damage > 0.0 {
            self.apply_damage(enemy_ev.player_damage);
        }

        match self.waves.tick(dt, self.enemies.living_count()) {
            WaveAction::None => {}
            WaveAction::SpawnWave { wave, count } => {
                if self.waves.pending_medkit {
                    self.waves.pending_medkit = false;
                    let _ = self.spawn_medkit();
                    self.reserve = self.reserve.saturating_add(16);
                }
                self.spawn_wave(wave, count)?;
                self.sounds
                    .play_sound_at(player_pos.to_array(), SFX_WAVE_ID, 0.9, 1.0);
            }
            WaveAction::Victory => {
                self.status = GameStatus::Won;
                self.cursor_request = CursorGrabRequest::Free;
                self.sounds
                    .play_sound_at(player_pos.to_array(), SFX_WAVE_ID, 0.95, 1.18);
            }
        }
        Ok(())
    }

    pub fn drain_sounds_into(&mut self, out: &mut Vec<SoundEvent3D>) {
        self.sounds.drain_into(out);
    }

    fn effective_view(&self) -> CameraView3D {
        let shake_amp = self.shake_timer * 0.14;
        let shake_x = (self.elapsed_secs * 95.0).sin() * shake_amp;
        let shake_y = (self.elapsed_secs * 112.0).cos() * shake_amp;
        let yaw = self.camera.yaw_rad + shake_x * 0.15;
        let pitch = (self.camera.pitch_rad + self.recoil_pitch + shake_y * 0.15).clamp(-1.45, 1.45);
        let forward = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
        .normalize_or_zero();
        CameraView3D {
            camera: Camera3D {
                fov_y: self.camera.fov_y,
                near: 0.08,
                far: 180.0,
            },
            pose: CameraPose3D {
                eye: self.camera.eye + Vec3::new(shake_x * 0.18, shake_y * 0.12, 0.0),
                forward,
                up: Vec3::Y,
            },
        }
    }

    pub fn build_render_frame(&mut self, width: u32, height: u32) -> RenderFrameData {
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let view = self.effective_view();
        let vp = view.view_projection(aspect).unwrap_or_default();
        let project = |p: [f32; 3]| project_clip(vp, Vec3::from_array(p));

        self.decal_boxes_buf.clear();
        self.decal_boxes_buf.extend(self.decals.emit_boxes());
        let quads = scene3d_oriented_quads_clipped(
            &self.decal_boxes_buf,
            aspect,
            project,
            Backfaces::Cull {
                eye: view.pose.eye.to_array(),
            },
        );
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            }],
            quads,
        };

        let mut mesh_instances = Vec::with_capacity(
            self.arena_assets.static_instances.len() + 1 + self.enemies.enemies.len() * 8,
        );
        mesh_instances.extend(self.arena_assets.static_instances.iter().cloned());
        if self.medkit_id.is_some() {
            self.arena_assets
                .push_medkit(MEDKIT_POS, self.elapsed_secs, &mut mesh_instances);
        }
        self.enemies
            .emit_mesh_instances(&self.enemy_assets, &mut mesh_instances);

        let sun = Vec3::from_array(SUN_DIR).normalize_or_zero();
        let lighting = MeshLighting {
            view_projection: vp,
            camera_position: view.pose.eye.to_array(),
            light_direction: sun.to_array(),
            light_color: [1.0, 0.94, 0.84],
            ambient: 0.24,
        };
        let (shadow, shadow_cascade) = match fit_instance_shadow_cascades(
            &mesh_instances,
            sun,
            view.pose.eye,
            view.pose.forward,
        ) {
            Some((near, cascade)) => (Some(near), Some(cascade)),
            None => (None, None),
        };
        self.local_lights_buf.clear();
        if self.medkit_id.is_some() {
            self.local_lights_buf.push(LocalLight {
                position: [MEDKIT_POS[0], MEDKIT_POS[1] + 0.55, MEDKIT_POS[2]],
                radius: 5.5,
                color: [0.20, 0.95, 0.45],
                intensity: 2.2,
                kind: LocalLightKind::Point,
            });
        }
        if self.shake_timer > 0.05 && self.fire_cooldown > FIRE_COOLDOWN_SECS * 0.55 {
            let muzzle = (view.pose.eye + view.pose.forward * 0.9 - Vec3::Y * 0.14).to_array();
            self.local_lights_buf.push(LocalLight {
                position: muzzle,
                radius: 7.0,
                color: [1.0, 0.78, 0.35],
                intensity: 6.0,
                kind: LocalLightKind::Point,
            });
        }
        let particles = self.particles.emit_instances(view.pose.eye.to_array());
        RenderFrameData {
            scene,
            mesh_instances,
            lighting,
            shadow,
            shadow_cascade,
            local_lights: self.local_lights_buf.clone(),
            particles,
            atmosphere: Self::arena_atmosphere(),
        }
    }

    pub fn initial_hud_scene() -> OverlayScene {
        OverlayScene {
            textures: vec![
                SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255, 255, 255, 255],
                },
                build_atlas_texture(),
            ],
            quads: Vec::new(),
        }
    }

    pub fn build_hud_quads(&self, width: u32, height: u32) -> Vec<OverlayQuad> {
        let mut hud = HudOverlay3D::new(width, height);
        let w = width as f32;
        let h = height as f32;
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);

        if self.status == GameStatus::Playing && !self.paused {
            hud.crosshair(5.0, 10.0, 2.0, true, [0.95, 0.98, 1.0, 0.95]);
            if self.hitmarker_timer > 0.0 {
                let (arm, color) = if self.hitmarker_kill {
                    (11.0, [1.0, 0.18, 0.18, 0.98])
                } else if self.hitmarker_headshot {
                    (9.5, [1.0, 0.84, 0.18, 0.98])
                } else {
                    (7.0, [1.0, 0.48, 0.25, 0.98])
                };
                hud.hitmarker(7.0, arm, 2.2, color);
            }
            let view = self.effective_view();
            if let Ok(vp) = view.view_projection(aspect) {
                // Show floating HP readout above nearest living enemy in front of camera.
                let mut best: Option<(f32, &crate::enemies::Enemy)> = None;
                for e in &self.enemies.enemies {
                    if e.state == EnemyState::Dead {
                        continue;
                    }
                    let d = (e.position - view.pose.eye).length_squared();
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, e));
                    }
                }
                if let Some((_, e)) = best {
                    let top = [e.position.x, e.position.y + 1.25, e.position.z];
                    let _ = hud.world_prompt(
                        top,
                        view.pose.eye.to_array(),
                        vp,
                        format!("ENEMY {} HP", e.hp.max(0)),
                        [0.92, 0.22, 0.20, 0.92],
                        [1.0, 0.96, 0.92, 1.0],
                        36.0,
                    );
                }
            }
        }

        // Top-left status bar (100% ASCII glyphs).
        let secs = self.elapsed_secs as u32;
        hud.push_solid_rect(18.0, 16.0, 476.0, 36.0, [0.06, 0.08, 0.12, 0.78]);
        hud.push_label(
            30.0,
            24.0,
            format!(
                "WAVE {}/{}  ALIVE {}  SCORE {:04}  {:02}:{:02}",
                self.waves.current_wave,
                TOTAL_WAVES,
                self.enemies.living_count(),
                self.score,
                secs / 60,
                secs % 60
            ),
            [0.95, 0.97, 1.0, 1.0],
            false,
        );

        // Bottom-left HP bar + label.
        let hp_ratio = (self.hp / MAX_HP).clamp(0.0, 1.0);
        let hp_color = if hp_ratio > 0.5 {
            [0.24, 0.84, 0.44, 1.0]
        } else if hp_ratio > 0.25 {
            [0.95, 0.72, 0.22, 1.0]
        } else {
            [0.92, 0.24, 0.22, 1.0]
        };
        hud.meter_bar(
            22.0,
            h - 44.0,
            230.0,
            24.0,
            hp_ratio,
            hp_color,
            [0.06, 0.08, 0.12, 0.84],
            2.0,
        );
        hud.push_label(
            32.0,
            h - 68.0,
            format!("HP {:03}", self.hp.round() as u32),
            [0.96, 0.98, 1.0, 1.0],
            false,
        );

        // Bottom-right ammo readout.
        hud.push_solid_rect(w - 152.0, h - 50.0, 134.0, 34.0, [0.06, 0.08, 0.12, 0.80]);
        if self.reload_timer > 0.0 {
            hud.push_label(
                w - 160.0,
                h - 41.0,
                "RELOADING",
                [0.98, 0.82, 0.30, 1.0],
                false,
            );
        } else {
            hud.ammo_counter(self.mag, self.reserve, [0.96, 0.98, 1.0, 1.0]);
        }

        // Contextual inter-wave / start / end banners.
        if self.paused {
            hud.banner(HudBannerKind::Paused, None, Some("ESC RESUME   R RESTART"));
        } else if self.status == GameStatus::Won {
            let sub = format!("SCORE {}   R TO RESTART", self.score);
            hud.banner(HudBannerKind::Victory, Some("ARENA CLEARED"), Some(&sub));
        } else if self.status == GameStatus::Lost {
            let sub = format!(
                "WAVE {}  SCORE {}  R RESTART",
                self.waves.current_wave, self.score
            );
            hud.banner(HudBannerKind::GameOver, None, Some(&sub));
        } else if self.waves.between_timer > 0.0 {
            let msg = format!("NEXT WAVE IN {:.1}S", self.waves.between_timer);
            hud.push_solid_rect(w * 0.5 - 165.0, 74.0, 330.0, 40.0, [0.06, 0.08, 0.12, 0.82]);
            hud.push_label(w * 0.5, 84.0, msg, [1.0, 0.82, 0.32, 1.0], true);
        } else if self.wave_banner_timer > 0.0 {
            let msg = format!("WAVE {}/{} INCOMING", self.wave_banner_num, TOTAL_WAVES);
            hud.push_solid_rect(w * 0.5 - 160.0, 74.0, 320.0, 40.0, [0.06, 0.08, 0.12, 0.78]);
            hud.push_label(w * 0.5, 84.0, msg, [0.96, 0.42, 0.30, 1.0], true);
        }

        let (mut quads, labels) = hud.into_parts();
        let text_scale = (h / 360.0).clamp(1.25, 2.25);
        for label in labels {
            let char_w = GLYPH_STEP as f32 * text_scale;
            let char_h = GLYPH_H as f32 * text_scale;
            let total_w = label.text.len() as f32 * char_w;
            let start_x = if label.centered {
                label.x - total_w * 0.5
            } else if label.x > w * 0.75 {
                w - 30.0 - total_w
            } else {
                label.x
            };
            let y = if label.y > h - 42.0 && !label.centered {
                h - 42.0
            } else {
                label.y
            };
            for (idx, ch) in label.text.chars().enumerate() {
                if !ch.is_ascii() {
                    continue;
                }
                let uv = glyph_uv(ch as u8);
                let gx = start_x + idx as f32 * char_w;
                quads.push(OverlayQuad {
                    texture_index: TEXT_ATLAS_INDEX,
                    rect: [gx, y, gx + char_w, y + char_h],
                    uv,
                    tint: label.color,
                });
            }
        }
        quads
    }
}

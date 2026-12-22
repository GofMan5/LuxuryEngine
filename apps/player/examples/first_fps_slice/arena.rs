//! Headless FPS vertical slice built strictly on `luxury-runtime`'s new SDK APIs:
//! `Prefab3D`/`spawn_prefab`/`despawn_entity`, `raycast_masked`, `ContactEdgeTracker`,
//! `InputActionMap`, `FirstPersonCamera3D`, `CursorGrabRequest`, `ParticleBurstConfig`,
//! `DecalRing3D`, `SoundEventQueue3D`, and `HudOverlay3D`.

use luxury_player::font_atlas::{GLYPH_H, GLYPH_STEP, build_atlas_texture, glyph_uv};
use luxury_render::{
    AtmosphereParams, Backfaces, Box3, DirectionalShadow, LocalLight, OrientedBox3, OverlayQuad,
    OverlayScene, ParticleInstance, SpriteScene, SpriteTexture, scene3d_oriented_quads_clipped,
};
use luxury_runtime::{
    CollisionFilter, ContactEdgeTracker, ContactEvent3D, CursorGrabRequest, DecalKind, DecalRing3D,
    FirstPersonCamera3D, GameStatus, HudBannerKind, HudOverlay3D, InputActionMap, Material3D,
    Move3D, ParticleBurstConfig, ParticleSystem3D, Prefab3D, Quat, SoundEvent3D, SoundEventQueue3D,
    Vec3, World3D, despawn_entity, project_clip, raycast_masked, spawn_prefab,
};
use luxury_scene::Uuid;
use std::time::Duration;

pub const FIXED_DT: f32 = 1.0 / 60.0;
pub const PLAYER_ID: Uuid = Uuid::from_u128(0xF100_0001);
pub const SFX_SHOT_ID: Uuid = Uuid::from_u128(0xF200_0001);
pub const SFX_HIT_ID: Uuid = Uuid::from_u128(0xF200_0002);
pub const SFX_HURT_ID: Uuid = Uuid::from_u128(0xF200_0003);
pub const SFX_HEAL_ID: Uuid = Uuid::from_u128(0xF200_0004);
pub const SFX_RELOAD_ID: Uuid = Uuid::from_u128(0xF200_0005);

const MAX_HP: f32 = 100.0;
const MAG_SIZE: u32 = 12;
const START_RESERVE: u32 = 48;
const RELOAD_SECS: f32 = 0.75;
const FIRE_COOLDOWN_SECS: f32 = 0.14;
const HITMARKER_SECS: f32 = 0.16;
const TARGET_MAX_HP: u8 = 3;
const HAZARD_ID: Uuid = Uuid::from_u128(0xF100_0100);
const MEDKIT_ID: Uuid = Uuid::from_u128(0xF100_0200);
const TEXT_ATLAS_INDEX: usize = 1;

const TARGET_SPAWNS: [[f32; 3]; 6] = [
    [-5.0, 1.0, -7.0],
    [0.0, 1.0, -9.0],
    [5.0, 1.0, -7.0],
    [-7.0, 1.0, -1.0],
    [7.0, 1.0, -1.0],
    [0.0, 1.0, -4.5],
];

#[derive(Debug, Clone, Copy)]
pub struct TargetState {
    pub id: Uuid,
    pub hp: u8,
    pub flash_timer: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotResult {
    Missed,
    HitTarget { id: Uuid, destroyed: bool },
    BlockedWorld,
    EmptyMag,
    Cooldown,
}

pub struct FpsSlice {
    pub world: World3D,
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
    pub reload_timer: f32,
    pub fire_cooldown: f32,
    pub hitmarker_timer: f32,
    pub elapsed_secs: f32,
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub targets: Vec<TargetState>,
    pub hazard_active: bool,
    pub hazard_phase: f32,
    pub hazard_cooldown: f32,
    pub medkit_id: Option<Uuid>,
    pub restart_count: u32,
    ray_scratch: Vec<u32>,
    sound_drain_buf: Vec<SoundEvent3D>,
    arena_boxes: Vec<(Uuid, [f32; 4])>,
}

impl FpsSlice {
    pub fn new() -> Result<Self, luxury_runtime::World3DError> {
        let mut slice = Self {
            world: World3D::with_gravity(9.81)?,
            camera: FirstPersonCamera3D::new(
                Vec3::new(0.0, 0.0, 7.0),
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
            reload_timer: 0.0,
            fire_cooldown: 0.0,
            hitmarker_timer: 0.0,
            elapsed_secs: 0.0,
            shots_fired: 0,
            shots_hit: 0,
            targets: Vec::with_capacity(TARGET_SPAWNS.len()),
            hazard_active: true,
            hazard_phase: 0.0,
            hazard_cooldown: 0.0,
            medkit_id: None,
            restart_count: 0,
            ray_scratch: Vec::with_capacity(32),
            sound_drain_buf: Vec::with_capacity(16),
            arena_boxes: Vec::with_capacity(32),
        };
        slice.setup_actions();
        slice.rebuild_world()?;
        Ok(slice)
    }

    fn setup_actions(&mut self) {
        for name in [
            "forward", "back", "left", "right", "jump", "sprint", "fire", "reload",
        ] {
            self.input.register_action(name);
        }
    }

    pub fn restart(&mut self) -> Result<(), luxury_runtime::World3DError> {
        self.restart_count = self.restart_count.saturating_add(1);
        self.particles.reset();
        self.decals.clear();
        self.sounds.clear();
        self.edges.reset();
        self.status = GameStatus::Playing;
        self.paused = false;
        self.cursor_request = CursorGrabRequest::Locked;
        self.hp = MAX_HP;
        self.mag = MAG_SIZE;
        self.reserve = START_RESERVE;
        self.reload_timer = 0.0;
        self.fire_cooldown = 0.0;
        self.hitmarker_timer = 0.0;
        self.elapsed_secs = 0.0;
        self.shots_fired = 0;
        self.shots_hit = 0;
        self.hazard_phase = 0.0;
        self.hazard_cooldown = 0.0;
        self.rebuild_world()
    }

    fn rebuild_world(&mut self) -> Result<(), luxury_runtime::World3DError> {
        self.world = World3D::with_gravity(9.81)?;
        self.targets.clear();
        self.arena_boxes.clear();

        let static_world = Prefab3D {
            dynamic: false,
            material: Material3D::CONCRETE,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_WORLD,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };

        // Floor (24x24 m) + 4 perimeter walls + 4 cover pillars.
        let floor = Prefab3D {
            half_extents: [12.0, 0.5, 12.0],
            ..static_world.clone()
        };
        let floor_id = spawn_prefab(
            &mut self.world,
            &floor,
            [0.0, -0.5, 0.0],
            Quat::IDENTITY,
            None,
        )?;
        self.arena_boxes.push((floor_id, [0.20, 0.23, 0.28, 1.0]));

        let walls: [([f32; 3], [f32; 3], [f32; 4]); 8] = [
            ([0.0, 2.5, -12.0], [12.5, 2.5, 0.5], [0.32, 0.36, 0.42, 1.0]),
            ([0.0, 2.5, 12.0], [12.5, 2.5, 0.5], [0.32, 0.36, 0.42, 1.0]),
            ([-12.0, 2.5, 0.0], [0.5, 2.5, 12.0], [0.29, 0.33, 0.40, 1.0]),
            ([12.0, 2.5, 0.0], [0.5, 2.5, 12.0], [0.29, 0.33, 0.40, 1.0]),
            ([-6.8, 0.9, 2.5], [1.2, 0.9, 0.5], [0.46, 0.44, 0.40, 1.0]),
            ([6.8, 0.9, 2.5], [1.2, 0.9, 0.5], [0.46, 0.44, 0.40, 1.0]),
            (
                [-2.2, 1.4, -4.0],
                [0.65, 1.4, 0.65],
                [0.42, 0.45, 0.50, 1.0],
            ),
            ([2.2, 1.4, -4.0], [0.65, 1.4, 0.65], [0.42, 0.45, 0.50, 1.0]),
        ];
        for (pos, he, color) in walls {
            let p = Prefab3D {
                half_extents: he,
                ..static_world.clone()
            };
            let id = spawn_prefab(&mut self.world, &p, pos, Quat::IDENTITY, None)?;
            self.arena_boxes.push((id, color));
        }

        // Player capsule (LAYER_PLAYER, excluded from shooting self).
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
        self.world.set_character(PLAYER_ID, 6.0)?;
        self.camera =
            FirstPersonCamera3D::new(Vec3::new(0.0, 0.0, 7.5), Vec3::new(0.0, 1.65, 0.0), 74.0);

        // 6 destructible dynamic target cubes on LAYER_DYNAMIC.
        let target_prefab = Prefab3D {
            half_extents: [0.65, 0.65, 0.65],
            dynamic: true,
            material: Material3D::WOOD,
            mass_kg: Some(12.0),
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_DYNAMIC,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        for (idx, pos) in TARGET_SPAWNS.into_iter().enumerate() {
            let id = Uuid::from_u128(0xF100_1000 + idx as u128);
            spawn_prefab(
                &mut self.world,
                &target_prefab,
                pos,
                Quat::IDENTITY,
                Some(id),
            )?;
            self.targets.push(TargetState {
                id,
                hp: TARGET_MAX_HP,
                flash_timer: 0.0,
            });
        }

        // Patrolling red hazard drone cube.
        let hazard_prefab = Prefab3D {
            half_extents: [0.6, 0.6, 0.6],
            dynamic: false,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_WORLD,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        spawn_prefab(
            &mut self.world,
            &hazard_prefab,
            [4.2, 0.8, 5.0],
            Quat::IDENTITY,
            Some(HAZARD_ID),
        )?;
        self.hazard_active = true;

        // Medkit pickup cube.
        let medkit_prefab = Prefab3D {
            half_extents: [0.35, 0.35, 0.35],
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
            [-3.8, 0.45, 4.8],
            Quat::IDENTITY,
            Some(MEDKIT_ID),
        )?;
        self.medkit_id = Some(MEDKIT_ID);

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
        let origin = self.camera.eye.to_array();
        let forward = self.camera.forward().to_array();
        let muzzle = (self.camera.eye + self.camera.forward() * 0.65 - Vec3::Y * 0.14).to_array();
        self.particles
            .spawn_burst(ParticleBurstConfig::muzzle_flash(muzzle, forward));
        self.sounds.play_sound_at(muzzle, SFX_SHOT_ID, 0.85, 1.0);

        // First test targets (LAYER_DYNAMIC) vs world walls (LAYER_WORLD), excluding PLAYER_ID.
        let target_hit = raycast_masked(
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

        let hit_opt = match (target_hit, world_hit) {
            (Some(t), Some(w)) if t.distance <= w.distance => Some(t),
            (Some(t), None) => Some(t),
            _ => None,
        };
        if let Some(hit) = hit_opt {
            self.shots_hit = self.shots_hit.saturating_add(1);
            self.hitmarker_timer = HITMARKER_SECS;
            self.particles
                .spawn_burst(ParticleBurstConfig::sparks(hit.point, hit.normal));
            self.decals
                .spawn(hit.point, hit.normal, 0.11, DecalKind::BulletImpact, 12.0);
            self.sounds.play_sound_at(hit.point, SFX_HIT_ID, 0.9, 1.15);

            let imp = Vec3::from_array(forward) * 95.0;
            let _ = self
                .world
                .apply_impulse_at_point_ns(hit.body_id, imp.to_array(), hit.point);

            let mut destroyed = false;
            if let Some(pos) = self.targets.iter().position(|t| t.id == hit.body_id) {
                self.targets[pos].hp = self.targets[pos].hp.saturating_sub(1);
                self.targets[pos].flash_timer = 0.14;
                if self.targets[pos].hp == 0 {
                    let dead_id = self.targets.remove(pos).id;
                    let _ = despawn_entity(&mut self.world, dead_id);
                    self.particles
                        .spawn_burst(ParticleBurstConfig::sparks(hit.point, [0.0, 1.0, 0.0]));
                    destroyed = true;
                }
            }
            if self.targets.is_empty() {
                self.status = GameStatus::Won;
                self.cursor_request = CursorGrabRequest::Free;
            }
            ShotResult::HitTarget {
                id: hit.body_id,
                destroyed,
            }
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
        self.sounds
            .play_sound_at(self.camera.eye.to_array(), SFX_HURT_ID, 0.9, 0.9);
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
        self.hazard_cooldown = (self.hazard_cooldown - dt).max(0.0);
        for t in &mut self.targets {
            t.flash_timer = (t.flash_timer - dt).max(0.0);
        }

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

        // Convert FPS yaw-relative movement into World3D Move3D.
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
        let move_xz_milli = if wish.length_squared() > 1e-5 {
            let w = wish.normalize();
            [(w.x * 1000.0).round() as i16, (w.z * 1000.0).round() as i16]
        } else {
            [0, 0]
        };
        let mv = Move3D {
            move_xz_milli,
            jump: self.input.just_pressed("jump"),
            sprint: self.input.is_pressed("sprint"),
            ..Move3D::default()
        };
        self.world.step(Duration::from_secs_f32(dt), mv)?;
        self.input.begin_tick();

        // Update patrolling hazard cube position.
        if self.hazard_active {
            self.hazard_phase += dt * 1.6;
            let hx = self.hazard_phase.cos() * 4.2;
            let _ = self.world.set_body_pose_and_velocity(
                HAZARD_ID,
                [hx, 0.8, 5.0],
                Quat::IDENTITY,
                [0.0; 3],
            );
        }

        // ContactEdgeTracker checks contact transitions cleanly without duplicate spam.
        let contacts = self.world.contact_events();
        let _edges = self.edges.update_contacts(contacts);

        // Sync FPS eye to player body and evaluate hazard/medkit proximity.
        if let Some(player) = self.world.body(PLAYER_ID) {
            let anchor = Vec3::new(
                player.position[0],
                player.position[1] - 0.9,
                player.position[2],
            );
            self.camera.update(anchor, dt);
            let ppos = Vec3::from_array(player.position);

            if self.hazard_active
                && self.hazard_cooldown <= 0.0
                && let Some(haz) = self.world.body(HAZARD_ID)
                && (ppos - Vec3::from_array(haz.position)).length() < 1.35
            {
                self.hazard_cooldown = 0.65;
                self.apply_damage(25.0);
                // Also surface synthetic edge event for downstream audio/FX hooks.
                let _ = self.edges.update_contacts(&[ContactEvent3D {
                    body_a: PLAYER_ID,
                    body_b: HAZARD_ID,
                    impact_speed: 6.0,
                    point: haz.position,
                    normal: [0.0, 1.0, 0.0],
                }]);
            }

            if let Some(mk_id) = self.medkit_id
                && self.hp < MAX_HP
                && let Some(mk) = self.world.body(mk_id)
                && (ppos - Vec3::from_array(mk.position)).length() < 1.15
            {
                self.hp = (self.hp + 35.0).min(MAX_HP);
                let _ = despawn_entity(&mut self.world, mk_id);
                self.medkit_id = None;
                self.sounds
                    .play_sound_at(mk.position, SFX_HEAL_ID, 0.85, 1.25);
            }
        }
        Ok(())
    }

    pub fn drain_sounds(&mut self) -> Vec<SoundEvent3D> {
        self.sounds.drain_into(&mut self.sound_drain_buf);
        self.sound_drain_buf.clone()
    }

    pub fn build_render_frame(
        &self,
        width: u32,
        height: u32,
    ) -> (
        SpriteScene,
        Vec<ParticleInstance>,
        Option<DirectionalShadow>,
        Vec<LocalLight>,
        AtmosphereParams,
    ) {
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let view = self
            .camera
            .view()
            .unwrap_or_else(|_| luxury_runtime::CameraView3D {
                camera: luxury_runtime::Camera3D::DEFAULT,
                pose: luxury_runtime::CameraPose3D {
                    eye: self.camera.eye,
                    forward: self.camera.forward(),
                    up: Vec3::Y,
                },
            });
        let vp = view.view_projection(aspect).unwrap_or_default();
        let project = |p: [f32; 3]| project_clip(vp, Vec3::from_array(p));

        let mut boxes = Vec::with_capacity(48 + self.decals.len());
        for &(id, tint) in &self.arena_boxes {
            if let Some(body) = self.world.body(id) {
                boxes.push(OrientedBox3 {
                    center: body.position,
                    half_extents: body.effective_half_extents(),
                    rotation_xyzw: body.rotation.to_array(),
                    tint,
                });
            }
        }
        // Subtle 2m grid strips on the arena floor for crisp spatial speed sensation.
        for g in (-5..=5).step_by(1) {
            let offset = g as f32 * 2.0;
            boxes.push(OrientedBox3::from(Box3 {
                min: [offset - 0.025, 0.002, -11.5],
                max: [offset + 0.025, 0.008, 11.5],
                tint: [0.32, 0.37, 0.44, 1.0],
            }));
            boxes.push(OrientedBox3::from(Box3 {
                min: [-11.5, 0.002, offset - 0.025],
                max: [11.5, 0.008, offset + 0.025],
                tint: [0.32, 0.37, 0.44, 1.0],
            }));
        }
        for t in &self.targets {
            if let Some(body) = self.world.body(t.id) {
                let tint = if t.flash_timer > 0.0 {
                    [1.0, 0.96, 0.72, 1.0]
                } else {
                    match t.hp {
                        3 => [0.95, 0.56, 0.16, 1.0],
                        2 => [0.96, 0.36, 0.14, 1.0],
                        _ => [0.92, 0.16, 0.14, 1.0],
                    }
                };
                boxes.push(OrientedBox3 {
                    center: body.position,
                    half_extents: body.effective_half_extents(),
                    rotation_xyzw: body.rotation.to_array(),
                    tint,
                });
            }
        }
        if self.hazard_active
            && let Some(haz) = self.world.body(HAZARD_ID)
        {
            boxes.push(OrientedBox3 {
                center: haz.position,
                half_extents: haz.effective_half_extents(),
                rotation_xyzw: haz.rotation.to_array(),
                tint: [0.88, 0.14, 0.24, 1.0],
            });
        }
        if let Some(mk_id) = self.medkit_id
            && let Some(mk) = self.world.body(mk_id)
        {
            boxes.push(OrientedBox3 {
                center: mk.position,
                half_extents: mk.effective_half_extents(),
                rotation_xyzw: mk.rotation.to_array(),
                tint: [0.22, 0.88, 0.42, 1.0],
            });
        }
        boxes.extend(self.decals.emit_boxes());

        let quads = scene3d_oriented_quads_clipped(
            &boxes,
            aspect,
            project,
            Backfaces::Cull {
                eye: view.pose.eye.to_array(),
            },
        );
        let sprite_scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            }],
            quads,
        };
        let particles = self.particles.emit_instances(view.pose.eye.to_array());
        let atmo = AtmosphereParams {
            sky_zenith: [0.16, 0.28, 0.52],
            fog_density: 0.012,
            sky_horizon: [0.46, 0.56, 0.72],
            fog_height_falloff: 0.08,
            sky_ground: [0.12, 0.14, 0.18],
            fog_color: [0.36, 0.44, 0.56],
            fog_start: 14.0,
        };
        (sprite_scene, particles, None, Vec::new(), atmo)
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
            hud.crosshair(5.0, 9.0, 2.0, true, [0.95, 0.98, 1.0, 0.95]);
            if self.hitmarker_timer > 0.0 {
                hud.hitmarker(7.0, 7.0, 2.0, [1.0, 0.42, 0.25, 0.98]);
            }
            if let Ok(view) = self.camera.view()
                && let Ok(vp) = view.view_projection(aspect)
                && let Some(first_t) = self.targets.first()
                && let Some(tb) = self.world.body(first_t.id)
            {
                let top = [tb.position[0], tb.position[1] + 1.05, tb.position[2]];
                let _ = hud.world_prompt(
                    top,
                    view.pose.eye.to_array(),
                    vp,
                    format!("TARGET {}HP", first_t.hp),
                    [1.0, 0.65, 0.18, 0.95],
                    [1.0, 0.96, 0.85, 1.0],
                    35.0,
                );
            }
        }

        // HP bar (bottom-left) + objective line (top-left) + ammo readout (bottom-right).
        let hp_ratio = self.hp / MAX_HP;
        let hp_color = if hp_ratio > 0.5 {
            [0.24, 0.82, 0.42, 1.0]
        } else if hp_ratio > 0.25 {
            [0.95, 0.72, 0.22, 1.0]
        } else {
            [0.92, 0.24, 0.22, 1.0]
        };
        hud.push_solid_rect(18.0, 16.0, 290.0, 34.0, [0.06, 0.08, 0.12, 0.76]);
        hud.push_label(
            28.0,
            24.0,
            format!(
                "TARGETS {}/{}  HP {:03}",
                TARGET_SPAWNS.len() - self.targets.len(),
                TARGET_SPAWNS.len(),
                self.hp.round() as u32
            ),
            [0.95, 0.97, 1.0, 1.0],
            false,
        );
        hud.meter_bar(
            22.0,
            h - 42.0,
            220.0,
            22.0,
            hp_ratio,
            hp_color,
            [0.06, 0.08, 0.12, 0.82],
            2.0,
        );
        hud.push_solid_rect(w - 154.0, h - 46.0, 136.0, 28.0, [0.06, 0.08, 0.12, 0.78]);
        if self.reload_timer > 0.0 {
            hud.push_label(
                w - 140.0,
                h - 39.0,
                "RELOADING",
                [0.98, 0.82, 0.30, 1.0],
                false,
            );
        } else {
            hud.ammo_counter(self.mag, self.reserve, [0.96, 0.98, 1.0, 1.0]);
        }

        if self.paused {
            hud.banner(HudBannerKind::Paused, None, Some("ESC RESUME   R RESTART"));
        } else if self.status == GameStatus::Won {
            hud.banner(
                HudBannerKind::Victory,
                Some("ARENA CLEARED"),
                Some("PRESS R TO RESTART"),
            );
        } else if self.status == GameStatus::Lost {
            hud.banner(HudBannerKind::GameOver, None, Some("PRESS R TO RESTART"));
        }

        let (mut quads, labels) = hud.into_parts();
        let text_scale = (h / 360.0).clamp(1.25, 2.5);
        for label in labels {
            let char_w = GLYPH_STEP as f32 * text_scale;
            let char_h = GLYPH_H as f32 * text_scale;
            let total_w = label.text.len() as f32 * char_w;
            let start_x = if label.centered {
                label.x - total_w * 0.5
            } else if label.x > w * 0.75 {
                w - 28.0 - total_w
            } else {
                label.x
            };
            let y = if label.y > h - 40.0 && !label.centered {
                h - 40.0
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_fps_loop_shoot_decal_burst_sound_victory_defeat_and_3x_restart() {
        let mut game = FpsSlice::new().expect("init arena");
        assert_eq!(game.targets.len(), 6);
        assert_eq!(game.cursor_request, CursorGrabRequest::Locked);

        // Move slightly & aim directly at each target and destroy all 6.
        for cycle in 0..3 {
            assert_eq!(game.status, GameStatus::Playing);
            assert_eq!(game.hp, MAX_HP);
            assert_eq!(game.mag, MAG_SIZE);
            assert_eq!(game.decals.len(), 0);
            assert_eq!(game.particles.active_count(), 0);

            if cycle == 1 {
                // Verify defeat path: hazard damage drops HP to 0 -> GameOver.
                game.apply_damage(120.0);
                assert_eq!(game.status, GameStatus::Lost);
                assert_eq!(game.cursor_request, CursorGrabRequest::Free);
            } else {
                while let Some(target) = game.targets.last().copied() {
                    let body = game.world.body(target.id).expect("target exists");
                    let to = Vec3::from_array(body.position) - game.camera.eye;
                    game.camera.yaw_rad = to.x.atan2(-to.z);
                    let horiz = (to.x * to.x + to.z * to.z).sqrt().max(1e-4);
                    game.camera.pitch_rad = to.y.atan2(horiz);
                    game.fire_cooldown = 0.0;
                    if game.mag == 0 {
                        game.mag = MAG_SIZE;
                    }
                    let res = game.fire_weapon();
                    assert!(
                        matches!(res, ShotResult::HitTarget { id, .. } if id == target.id),
                        "expected hit on target, got {res:?}"
                    );
                }
                assert_eq!(game.status, GameStatus::Won);
                assert_eq!(game.cursor_request, CursorGrabRequest::Free);
                assert!(!game.decals.is_empty());
                assert!(game.particles.active_count() > 0);
                let drained = game.drain_sounds();
                assert!(drained.iter().any(|s| s.asset_id == SFX_SHOT_ID));
                assert!(drained.iter().any(|s| s.asset_id == SFX_HIT_ID));
            }

            let quads = game.build_hud_quads(1280, 720);
            let mut scene = FpsSlice::initial_hud_scene();
            scene.quads = quads;
            scene.validate().expect("HUD OverlayScene valid");

            game.restart().expect("clean restart");
            assert_eq!(game.targets.len(), 6);
            assert!(game.drain_sounds().is_empty());
        }
        assert_eq!(game.restart_count, 3);
    }

    #[test]
    #[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
    fn fps_slice_renders_arena_and_hud_offscreen() {
        let mut game = FpsSlice::new().expect("init arena");
        // Aim at center target and fire one shot so sparks, hitmarker, and decal appear!
        let center_target = game.targets[5];
        let tb = game.world.body(center_target.id).expect("target exists");
        let to = Vec3::from_array(tb.position) - game.camera.eye;
        game.camera.yaw_rad = to.x.atan2(-to.z);
        let horiz = (to.x * to.x + to.z * to.z).sqrt().max(1e-4);
        game.camera.pitch_rad = to.y.atan2(horiz);
        let res = game.fire_weapon();
        assert!(matches!(res, ShotResult::HitTarget { .. }));
        let _ = game.step(FIXED_DT);

        let width = 1280_u32;
        let height = 720_u32;
        let (scene, particles, _shadow, _local_lights, _atmo) =
            game.build_render_frame(width, height);
        let mut hud_scene = FpsSlice::initial_hud_scene();
        hud_scene.quads = game.build_hud_quads(width, height);
        hud_scene.validate().expect("HUD valid");

        let backends = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => luxury_render::Backends::DX12,
            Ok("vulkan") => luxury_render::Backends::VULKAN,
            _ => luxury_render::Backends::VULKAN | luxury_render::Backends::DX12,
        };
        let (_adapter, device, queue) =
            pollster::block_on(luxury_render::create_offscreen_device(backends))
                .expect("GPU device");
        let mut request = luxury_render::FrameRequest::new(
            &scene,
            luxury_render::NDC_CAMERA,
            luxury_render::FrameSize::new(width, height).expect("size"),
        )
        .with_depth(luxury_render::Depth::Test)
        .with_overlay(&hud_scene);
        request.clear = wgpu::Color {
            r: 0.14,
            g: 0.19,
            b: 0.28,
            a: 1.0,
        };
        if !particles.is_empty() {
            request = request.with_particles(&particles);
        }
        let pixels =
            luxury_render::render_to_buffer(&device, &queue, request).expect("offscreen render");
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
}

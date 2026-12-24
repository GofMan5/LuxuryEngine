//! NavMesh-guided rigged humanoid enemies rendered via instanced `BoneMat3x4` SSBO skinning.
//!
//! Reuses `games/character-gym/assets/humanoid.gltf` (20 bones, 4 clips: `Idle`/`Walk`/`Run`/`Jump`).
//! Enemies navigate around arena cover via `ChunkedNavMesh` + A* (`find_path`) + ORCA crowd
//! separation (`step_crowd_orca`), run a compact FSM (`Chase -> Attack -> HitReact -> Dead`),
//! expose body/headshot hitboxes via `LAYER_DYNAMIC`, and despawn cleanly after falling dead.

use luxury_render::{
    IDENTITY_SKIN_PALETTE, MAX_SKIN_JOINTS, MeshDraw, MeshInstance, MeshVertex, SkinVertex,
    SpriteTexture,
};
use luxury_runtime::{
    CharacterPoseBuffer, CollisionFilter, CrowdAgent, Mat4, Material3D, Prefab3D, Quat, Vec3,
    World3D, despawn_entity,
    nav::{ChunkedNavMesh, find_path, step_crowd_orca},
    spawn_prefab,
};
use luxury_scene::{StaticModel, Uuid, load_gltf};
use std::{fs, path::Path, sync::Arc};

pub const ENEMY_HALF_EXTENTS: [f32; 3] = [0.36, 0.90, 0.36];
pub const ENEMY_MAX_HP: i32 = 100;
pub const HEADSHOT_OFFSET_Y: f32 = 0.42;
pub const ENEMY_BODY_DAMAGE: i32 = 34;
pub const ENEMY_HEADSHOT_DAMAGE: i32 = 75;
pub const ENEMY_ATTACK_RANGE_M: f32 = 1.95;
pub const ENEMY_ATTACK_DAMAGE: f32 = 14.0;
pub const ENEMY_ATTACK_COOLDOWN_SECS: f32 = 0.95;
const CORPSE_DESPAWN_SECS: f32 = 1.6;
const REPATH_INTERVAL_SECS: f32 = 0.42;
const MAX_WAYPOINTS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyState {
    Chase,
    Attack,
    HitReact,
    Dead,
}

#[derive(Debug, Clone)]
pub struct CachedSkinnedPrim {
    pub geometry_id: u64,
    pub texture_id: u64,
    pub mesh: Arc<MeshDraw>,
    pub texture: Arc<SpriteTexture>,
    pub skin_vertices: Arc<Vec<SkinVertex>>,
    pub local_bounds: [[f32; 3]; 2],
}

pub struct EnemyAssets {
    pub model: StaticModel,
    pub prims: Vec<CachedSkinnedPrim>,
    pub idle_clip: usize,
    pub walk_clip: usize,
    pub run_clip: usize,
    pub root_bone: usize,
    pub spine_bone: Option<usize>,
    pub chest_bone: Option<usize>,
    pub model_min_y: f32,
    pub model_scale: f32,
}

impl EnemyAssets {
    /// Loads `games/character-gym/assets/humanoid.gltf` once and prepares shared
    /// GPU-instanced primitive buffers tinted for hostile arena silhouettes.
    pub fn load_humanoid() -> Result<Self, String> {
        let base_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("games")
            .join("character-gym")
            .join("assets");
        let gltf_path = base_dir.join("humanoid.gltf");
        let bytes = fs::read(&gltf_path)
            .map_err(|e| format!("failed to read {}: {e}", gltf_path.display()))?;
        let model = load_gltf(&bytes, &base_dir)
            .map_err(|e| format!("failed to parse humanoid.gltf: {e}"))?;

        let find_node = |name: &str| -> Option<usize> {
            model
                .nodes
                .iter()
                .position(|n| n.name.as_deref() == Some(name))
        };
        let find_anim = |name: &str, fb: usize| -> usize {
            model
                .animations
                .iter()
                .position(|a| {
                    a.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .unwrap_or(fb)
        };
        let idle_clip = find_anim("Idle", 0);
        let walk_clip = find_anim("Walk", idle_clip);
        let run_clip = find_anim("Run", walk_clip);
        let root_bone = find_node("Root").unwrap_or(0);
        let spine_bone = find_node("Spine");
        let chest_bone = find_node("Chest");

        let white_tex = Arc::new(SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        });
        let mut prims = Vec::new();
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for (node_idx, node) in model.nodes.iter().enumerate() {
            let Some(mesh_idx) = node.mesh else { continue };
            let Some(_skin_idx) = model.node_skins.get(node_idx).copied().flatten() else {
                continue;
            };
            let mesh_def = &model.meshes[mesh_idx];
            for (prim_idx, p) in mesh_def.primitives.iter().enumerate() {
                let Some(sw) = p.skin.as_ref() else { continue };
                let mut lmin = Vec3::splat(f32::INFINITY);
                let mut lmax = Vec3::splat(f32::NEG_INFINITY);
                // Recolor hostile tactical silhouette: dark slate suit + crimson chest/head accents.
                let enemy_tint = match prim_idx {
                    0 => [0.22, 0.24, 0.28, 1.0],
                    1 => [0.76, 0.16, 0.18, 1.0],
                    2 => [0.88, 0.22, 0.20, 1.0],
                    3 => [0.96, 0.62, 0.18, 1.0],
                    _ => [0.30, 0.32, 0.36, 1.0],
                };
                let vertices: Vec<MeshVertex> = p
                    .positions
                    .iter()
                    .zip(&p.normals)
                    .zip(&p.tangents)
                    .zip(&p.uvs)
                    .map(|(((pos, nrm), tan), uv)| {
                        lmin = lmin.min(*pos);
                        lmax = lmax.max(*pos);
                        min_y = min_y.min(pos.y);
                        max_y = max_y.max(pos.y);
                        MeshVertex {
                            world: pos.to_array(),
                            normal: nrm.to_array(),
                            tangent: *tan,
                            uv: *uv,
                            base_color: enemy_tint,
                            metallic: if prim_idx == 3 { 0.65 } else { 0.28 },
                            roughness: if prim_idx == 3 { 0.28 } else { 0.58 },
                        }
                    })
                    .collect();
                let draw = MeshDraw {
                    vertices,
                    indices: p.indices.clone(),
                };
                draw.validate()
                    .map_err(|e| format!("invalid enemy mesh primitive {prim_idx}: {e}"))?;
                let skin_verts: Vec<SkinVertex> = sw
                    .joints
                    .iter()
                    .zip(&sw.weights)
                    .map(|(&joints, &weights)| SkinVertex { joints, weights })
                    .collect();
                let pad = 0.35_f32;
                prims.push(CachedSkinnedPrim {
                    geometry_id: 0xE000_0000_u64 + prim_idx as u64,
                    texture_id: 1,
                    mesh: Arc::new(draw),
                    texture: Arc::clone(&white_tex),
                    skin_vertices: Arc::new(skin_verts),
                    local_bounds: [
                        [lmin.x - pad, lmin.y - pad, lmin.z - pad],
                        [lmax.x + pad, lmax.y + pad, lmax.z + pad],
                    ],
                });
            }
        }
        if prims.is_empty() {
            return Err("humanoid.gltf had no skinned mesh primitives".to_owned());
        }
        let height = (max_y - min_y).max(0.5);
        let model_scale = 1.80 / height;
        Ok(Self {
            model,
            prims,
            idle_clip,
            walk_clip,
            run_clip,
            root_bone,
            spine_bone,
            chest_bone,
            model_min_y: min_y,
            model_scale,
        })
    }
}

pub struct Enemy {
    pub id: Uuid,
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub hp: i32,
    pub state: EnemyState,
    pub speed: f32,
    pub anim_time: f32,
    pub state_timer: f32,
    pub attack_cooldown: f32,
    pub hit_flash: f32,
    pub death_pitch: f32,
    pub repath_timer: f32,
    pub waypoints: [Vec3; MAX_WAYPOINTS],
    pub wp_len: usize,
    pub wp_idx: usize,
    pub pose: CharacterPoseBuffer,
    pub skin_palette: [[[f32; 4]; 4]; MAX_SKIN_JOINTS],
}

pub struct EnemyHitOutcome {
    pub enemy_id: Uuid,
    pub killed: bool,
    pub headshot: bool,
}

pub struct EnemyTickEvents {
    pub player_damage: f32,
    pub attack_origin: Option<[f32; 3]>,
}

pub struct EnemyRoster {
    pub enemies: Vec<Enemy>,
    next_id: u128,
    crowd_scratch: Vec<CrowdAgent>,
}

impl Default for EnemyRoster {
    fn default() -> Self {
        Self::new()
    }
}

impl EnemyRoster {
    pub fn new() -> Self {
        Self {
            enemies: Vec::with_capacity(12),
            next_id: 0xF100_2000,
            crowd_scratch: Vec::with_capacity(12),
        }
    }

    pub fn living_count(&self) -> usize {
        self.enemies
            .iter()
            .filter(|e| e.state != EnemyState::Dead)
            .count()
    }

    pub fn spawn_enemy(
        &mut self,
        world: &mut World3D,
        assets: &EnemyAssets,
        pos: [f32; 3],
        wave: u32,
    ) -> Result<Uuid, luxury_runtime::World3DError> {
        let id = Uuid::from_u128(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let prefab = Prefab3D {
            half_extents: ENEMY_HALF_EXTENTS,
            shape: luxury_scene::ColliderShape3D::Capsule,
            dynamic: false,
            material: Material3D::CHARACTER,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_DYNAMIC,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        spawn_prefab(world, &prefab, pos, Quat::IDENTITY, Some(id))?;
        let mut pose = CharacterPoseBuffer::from_model(&assets.model);
        pose.compute_world_mats(&assets.model);
        let mut palette = IDENTITY_SKIN_PALETTE;
        pose.write_skin_palette(&assets.model, 0, &mut palette);
        let speed = 2.65 + (wave.saturating_sub(1) as f32) * 0.42;
        self.enemies.push(Enemy {
            id,
            position: Vec3::from_array(pos),
            velocity: Vec3::ZERO,
            yaw: 0.0,
            hp: ENEMY_MAX_HP,
            state: EnemyState::Chase,
            speed,
            anim_time: (self.next_id % 7) as f32 * 0.13,
            state_timer: 0.0,
            attack_cooldown: 0.4,
            hit_flash: 0.0,
            death_pitch: 0.0,
            repath_timer: 0.0,
            waypoints: [Vec3::ZERO; MAX_WAYPOINTS],
            wp_len: 0,
            wp_idx: 0,
            pose,
            skin_palette: palette,
        });
        Ok(id)
    }

    pub fn apply_hit(
        &mut self,
        world: &mut World3D,
        body_id: Uuid,
        hit_point: [f32; 3],
    ) -> Option<EnemyHitOutcome> {
        let enemy = self
            .enemies
            .iter_mut()
            .find(|e| e.id == body_id && e.state != EnemyState::Dead)?;
        let headshot = hit_point[1] >= enemy.position.y + HEADSHOT_OFFSET_Y;
        let dmg = if headshot {
            ENEMY_HEADSHOT_DAMAGE
        } else {
            ENEMY_BODY_DAMAGE
        };
        enemy.hp = (enemy.hp - dmg).max(0);
        enemy.hit_flash = 0.15;
        let killed = enemy.hp <= 0;
        if killed {
            enemy.state = EnemyState::Dead;
            enemy.state_timer = CORPSE_DESPAWN_SECS;
            enemy.velocity = Vec3::ZERO;
            let _ = despawn_entity(world, enemy.id);
        } else {
            enemy.state = EnemyState::HitReact;
            enemy.state_timer = 0.22;
        }
        Some(EnemyHitOutcome {
            enemy_id: enemy.id,
            killed,
            headshot,
        })
    }

    /// Steps NavMesh pathing, ORCA crowd separation, FSM states, kinematic bodies, and poses.
    pub fn step(
        &mut self,
        world: &mut World3D,
        nav: &ChunkedNavMesh,
        assets: &EnemyAssets,
        player_pos: Vec3,
        dt: f32,
    ) -> EnemyTickEvents {
        let mut events = EnemyTickEvents {
            player_damage: 0.0,
            attack_origin: None,
        };

        // 1. Update timers, repath via NavMesh A*, build ORCA crowd buffer.
        self.crowd_scratch.clear();
        for (idx, e) in self.enemies.iter_mut().enumerate() {
            e.hit_flash = (e.hit_flash - dt).max(0.0);
            e.attack_cooldown = (e.attack_cooldown - dt).max(0.0);
            if e.state == EnemyState::Dead {
                e.state_timer -= dt;
                e.death_pitch = (e.death_pitch + dt * 3.8).min(std::f32::consts::FRAC_PI_2);
                continue;
            }
            if matches!(e.state, EnemyState::HitReact | EnemyState::Attack) {
                e.state_timer -= dt;
                if e.state_timer <= 0.0 {
                    e.state = EnemyState::Chase;
                }
            }

            let to_player = Vec3::new(
                player_pos.x - e.position.x,
                0.0,
                player_pos.z - e.position.z,
            );
            let dist_player = to_player.length();

            let mut pref_vel = Vec3::ZERO;
            if e.state == EnemyState::Chase {
                if dist_player <= ENEMY_ATTACK_RANGE_M && e.attack_cooldown <= 0.0 {
                    e.state = EnemyState::Attack;
                    e.state_timer = 0.34;
                    e.attack_cooldown = ENEMY_ATTACK_COOLDOWN_SECS;
                    events.player_damage += ENEMY_ATTACK_DAMAGE;
                    events.attack_origin = Some(e.position.to_array());
                } else {
                    e.repath_timer -= dt;
                    if e.repath_timer <= 0.0 || e.wp_idx >= e.wp_len {
                        e.repath_timer = REPATH_INTERVAL_SECS + (idx % 3) as f32 * 0.06;
                        if let Some(path) = find_path(nav, e.position, player_pos) {
                            let mut count = 0usize;
                            for pt in path.into_iter().skip(1).take(MAX_WAYPOINTS) {
                                e.waypoints[count] = pt;
                                count += 1;
                            }
                            e.wp_len = count;
                            e.wp_idx = 0;
                        }
                    }
                    let goal = if e.wp_idx < e.wp_len {
                        let wp = e.waypoints[e.wp_idx];
                        let d_wp =
                            Vec3::new(wp.x - e.position.x, 0.0, wp.z - e.position.z).length();
                        if d_wp < 0.55 && e.wp_idx + 1 < e.wp_len {
                            e.wp_idx += 1;
                            e.waypoints[e.wp_idx]
                        } else {
                            wp
                        }
                    } else {
                        player_pos
                    };
                    let dir = Vec3::new(goal.x - e.position.x, 0.0, goal.z - e.position.z);
                    if dir.length_squared() > 1e-4 {
                        pref_vel = dir.normalize() * e.speed;
                    }
                }
            }
            self.crowd_scratch.push(CrowdAgent {
                id: idx as u64,
                position: e.position,
                velocity: e.velocity,
                preferred_velocity: pref_vel,
                radius: 0.42,
                max_speed: e.speed,
            });
        }

        // 2. ORCA reciprocal crowd separation.
        if !self.crowd_scratch.is_empty() {
            step_crowd_orca(&mut self.crowd_scratch, dt, 3.0);
            for ag in &self.crowd_scratch {
                let idx = ag.id as usize;
                let Some(e) = self.enemies.get_mut(idx) else {
                    continue;
                };
                if e.state == EnemyState::Dead {
                    continue;
                }
                let mut next = Vec3::new(
                    ag.position.x.clamp(-10.8, 10.8),
                    ENEMY_HALF_EXTENTS[1],
                    ag.position.z.clamp(-10.8, 10.8),
                );
                // Keep agents on walkable NavMesh cells so they slide along pillars rather than clipping.
                if !nav.is_world_walkable(next) {
                    let try_x = Vec3::new(next.x, next.y, e.position.z);
                    let try_z = Vec3::new(e.position.x, next.y, next.z);
                    if nav.is_world_walkable(try_x) {
                        next = try_x;
                    } else if nav.is_world_walkable(try_z) {
                        next = try_z;
                    } else {
                        next = e.position;
                    }
                }
                e.position = next;
                e.velocity = ag.velocity;
                let look = if e.velocity.length_squared() > 0.08 {
                    e.velocity
                } else {
                    player_pos - e.position
                };
                if look.x.abs() + look.z.abs() > 1e-4 {
                    let target_yaw = look.x.atan2(look.z);
                    let mut diff = (target_yaw - e.yaw) % std::f32::consts::TAU;
                    if diff > std::f32::consts::PI {
                        diff -= std::f32::consts::TAU;
                    } else if diff < -std::f32::consts::PI {
                        diff += std::f32::consts::TAU;
                    }
                    e.yaw += diff.clamp(-9.0 * dt, 9.0 * dt);
                }
                let _ = world.set_body_pose_and_velocity(
                    e.id,
                    e.position.to_array(),
                    Quat::from_rotation_y(e.yaw),
                    [0.0; 3],
                );
            }
        }

        // 3. Evaluate skeletal animations & BoneMat3x4 skin palettes (zero allocations).
        for e in &mut self.enemies {
            let speed = (e.velocity.x * e.velocity.x + e.velocity.z * e.velocity.z).sqrt();
            let clip_idx = if e.state == EnemyState::Dead {
                assets.idle_clip
            } else if speed > 2.2 {
                assets.run_clip
            } else if speed > 0.25 {
                assets.walk_clip
            } else {
                assets.idle_clip
            };
            if let Some(clip) = assets.model.animations.get(clip_idx) {
                let dur = clip.duration().max(0.05);
                if e.state != EnemyState::Dead {
                    let rate = if speed > 0.25 {
                        (speed / 2.8).clamp(0.75, 1.6)
                    } else {
                        1.0
                    };
                    e.anim_time = (e.anim_time + dt * rate) % dur;
                }
                CharacterPoseBuffer::sample_clip_into(
                    clip,
                    e.anim_time,
                    &e.pose.rest,
                    &mut e.pose.local,
                    &mut e.pose.cursors_a,
                );
                // Strip root X/Z translation so NavMesh controls position exclusively.
                if let (Some(root), Some(rest_root)) = (
                    e.pose.local.get_mut(assets.root_bone),
                    e.pose.rest.get(assets.root_bone),
                ) {
                    root.translation.x = rest_root.translation.x;
                    root.translation.z = rest_root.translation.z;
                }
                // Expressive upper-body Attack lunge & HitReact recoil.
                if e.state == EnemyState::Attack
                    && let Some(chest) = assets.chest_bone.and_then(|i| e.pose.local.get_mut(i))
                {
                    let lunge = (e.state_timer / 0.34).sin() * 0.48;
                    chest.rotation *= Quat::from_rotation_x(lunge);
                } else if e.state == EnemyState::HitReact
                    && let Some(spine) = assets.spine_bone.and_then(|i| e.pose.local.get_mut(i))
                {
                    let recoil = -(e.state_timer / 0.22) * 0.42;
                    spine.rotation *= Quat::from_rotation_x(recoil);
                }
            }
            e.pose.compute_world_mats(&assets.model);
            e.pose
                .write_skin_palette(&assets.model, 0, &mut e.skin_palette);
        }

        // 4. Despawn finished corpses cleanly.
        self.enemies
            .retain(|e| e.state != EnemyState::Dead || e.state_timer > 0.0);

        events
    }

    /// Appends instanced `BoneMat3x4` skinned draw items for every enemy.
    pub fn emit_mesh_instances(&self, assets: &EnemyAssets, out: &mut Vec<MeshInstance>) {
        for e in &self.enemies {
            let rot = Quat::from_rotation_y(e.yaw) * Quat::from_rotation_x(-e.death_pitch);
            let foot_y = if e.state == EnemyState::Dead {
                0.18
            } else {
                e.position.y - ENEMY_HALF_EXTENTS[1]
            };
            let world_pos = Vec3::new(
                e.position.x,
                foot_y - assets.model_min_y * assets.model_scale,
                e.position.z,
            );
            let model_mat = Mat4::from_scale_rotation_translation(
                Vec3::splat(assets.model_scale),
                rot,
                world_pos,
            );
            let r_cols = Mat4::from_quat(rot).to_cols_array_2d();
            let normal_mat = [
                [r_cols[0][0], r_cols[0][1], r_cols[0][2]],
                [r_cols[1][0], r_cols[1][1], r_cols[1][2]],
                [r_cols[2][0], r_cols[2][1], r_cols[2][2]],
            ];
            let palette_arc = Arc::new(e.skin_palette);
            for prim in &assets.prims {
                out.push(MeshInstance {
                    geometry_id: prim.geometry_id,
                    texture_id: prim.texture_id,
                    mesh: Arc::clone(&prim.mesh),
                    texture: Arc::clone(&prim.texture),
                    texture_mips: None,
                    model_matrix: model_mat.to_cols_array_2d(),
                    normal_matrix: normal_mat,
                    dynamic_geometry: false,
                    local_bounds: Some(prim.local_bounds),
                    visible_in_camera: true,
                    skin_vertices: Some(Arc::clone(&prim.skin_vertices)),
                    skin_matrices: Some(Arc::clone(&palette_arc)),
                    material: None,
                });
            }
        }
    }
}

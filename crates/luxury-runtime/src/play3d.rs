//! Fixed-tick 3D play session. The host supplies elapsed time and input; simulation
//! owns the bodies, while yaw and walk weight are presentation-only state.
use crate::{
    Aabb3, AnimBridge, AnimBridgeError, AnimEvalResult, AnimGraph, Body3D, ContactEvent3D,
    DecalKind, DecalRing3D, Move3D, OrbitCamera3D, ParticleBurstConfig, ParticleSystem3D,
    SoundEvent3D, SoundEventQueue3D, TriggerEvent3D, TriggerKind3D, Vec3, World3D, World3DError,
    build_foliage_draw_data, build_terrain_draw_data, build_water_draw_data, project_clip,
    scene3d_meshes::{
        FacingYaw, Locomotion, MeshBindError, MeshPose, ModelRenderCache,
        build_instances_for_bodies, derive_local_lights_with_scene, fit_instance_shadow_cascades,
        mesh_lighting,
    },
};
use luxury_core::{FixedClock, JobPool, StepPlan, TaskHandle};
use luxury_render::{
    AtmosphereParams, Backfaces, Box3, DayNightParams, DirectionalShadow, FoliageDrawData,
    LocalLight, MAX_FOLIAGE_BENDERS, MeshInstance, MeshLighting, OrientedBox3, ParticleInstance,
    ShadowCascade, SpriteScene, SpriteTexture, TerrainDrawData, WaterDrawData,
    evaluate_day_night_sky, scene3d_oriented_quads_clipped, scene3d_quads_clipped,
};
use luxury_scene::{
    ModelAsset, Scene3D, SceneLight3DDocument, TerrainDocument, Uuid, WaterVolumeDocument,
};
use std::{
    num::NonZeroU32,
    sync::{Arc, Mutex},
    time::Duration,
};

pub const STEP: Duration = Duration::from_millis(10);
pub const MAX_FRAME: Duration = Duration::from_millis(100);

pub struct PlayFrame3D {
    pub boxes: SpriteScene,
    pub meshes: Vec<MeshInstance>,
    pub lighting: MeshLighting,
    pub shadow: Option<DirectionalShadow>,
    pub shadow_cascade: Option<ShadowCascade>,
    pub local_lights: Vec<LocalLight>,
    pub particles: Vec<ParticleInstance>,
    pub atmosphere: Option<AtmosphereParams>,
    pub terrain: Option<TerrainDrawData>,
    pub foliage: Option<FoliageDrawData>,
    pub water: Option<WaterDrawData>,
}

const TURN_RATE: f32 = 4.0 * std::f32::consts::PI;
const WALK_FADE_SECONDS: f32 = 0.2;

/// Callback interface implemented by games built on `luxury-runtime` to react
/// cleanly to fixed-step simulation ticks, trigger events, and restarts.
pub trait GameHooks3D {
    fn on_trigger(&mut self, _world: &mut World3D, _event: TriggerEvent3D) {}
    fn on_impact(&mut self, _world: &mut World3D, _event: ContactEvent3D) {}
    fn on_tick(&mut self, _world: &mut World3D, _events: &[TriggerEvent3D], _dt_secs: f32) {}
    fn on_restart(&mut self, _world: &mut World3D) {}
}

struct NoopHooks3D;
impl GameHooks3D for NoopHooks3D {}

pub struct PlaySession3D {
    world: World3D,
    character: Uuid,
    yaw: FacingYaw,
    locomotion: Locomotion,
    follow: Option<OrbitCamera3D>,
    reduced_motion: bool,
    clock: FixedClock,
    jump_pending: bool,
    interact_pending: bool,
    particles: ParticleSystem3D,
    decals: DecalRing3D,
    sound_queue: SoundEventQueue3D,
    anim_bridge: Option<AnimBridge>,
    terrain_doc: Option<Arc<TerrainDocument>>,
    primary_water: Option<WaterVolumeDocument>,
    day_night: Option<DayNightParams>,
    hide_trigger_boxes: bool,
    pose_override: Option<(MeshPose, Option<f32>)>,
    extra_debug_boxes: Vec<OrientedBox3>,
    render_cache: Arc<Mutex<ModelRenderCache>>,
}

impl PlaySession3D {
    pub fn new(scene: &Scene3D) -> Result<Self, World3DError> {
        Self::with_reduced_motion(scene, false)
    }

    pub fn with_reduced_motion(
        scene: &Scene3D,
        reduced_motion: bool,
    ) -> Result<Self, World3DError> {
        let world = World3D::from_scene(scene)?;
        let yaw = FacingYaw::facing(world.character_facing());
        let follow = world.body(scene.character).and_then(|body| {
            let target = Vec3::from_array(body.aabb.center());
            world
                .camera_view()
                .map(|view| OrbitCamera3D::from_authored(&view, target, reduced_motion))
        });
        Ok(Self {
            world,
            character: scene.character,
            yaw,
            locomotion: Locomotion::idle(WALK_FADE_SECONDS),
            follow,
            reduced_motion,
            // STEP is nonzero and MAX_FRAME covers at least one step.
            clock: FixedClock::new(
                STEP,
                MAX_FRAME,
                NonZeroU32::new(8).expect("eight is nonzero"),
            )
            .expect("valid player clock constants"),
            jump_pending: false,
            interact_pending: false,
            particles: ParticleSystem3D::from_emitters(&scene.particle_emitters),
            decals: DecalRing3D::default(),
            sound_queue: SoundEventQueue3D::default(),
            anim_bridge: None,
            terrain_doc: scene.terrain.clone().map(Arc::new),
            primary_water: scene.waters.first().cloned(),
            day_night: None,
            hide_trigger_boxes: false,
            pose_override: None,
            extra_debug_boxes: Vec::new(),
            render_cache: Arc::new(Mutex::new(ModelRenderCache::new())),
        })
    }

    /// Overrides the character's presented pose & yaw (used by `CharacterLocomotionRig` / Ragdoll).
    pub fn set_pose_override(&mut self, pose: Option<MeshPose>, yaw: Option<f32>) {
        self.pose_override = pose.map(|p| (p, yaw));
    }

    /// Supplies extra world-space debug gizmo boxes (foot IK rays, hit normals, root motion arrow).
    pub fn set_extra_debug_boxes(&mut self, boxes: Vec<OrientedBox3>) {
        self.extra_debug_boxes = boxes;
    }

    /// Advances world physics with a caller-supplied step without advancing internal `Locomotion`.
    pub fn step_physics_only(&mut self, elapsed: Duration, input: Move3D) -> StepPlan {
        self.jump_pending |= input.jump;
        self.interact_pending |= input.interact;
        self.clock.advance(elapsed)
    }

    /// Consumes a queued jump edge if pending.
    pub fn take_jump_pending(&mut self) -> bool {
        std::mem::take(&mut self.jump_pending)
    }

    /// Updates orbit camera smoothly onto the given target point (e.g. character or ragdoll pelvis).
    pub fn update_orbit_target(&mut self, target: Vec3, dt: Duration) {
        if let Some(follow) = &mut self.follow {
            let char_id = self.character;
            let world = &self.world;
            follow.update_with_occlusion(target, dt, |origin, dir, max_dist| {
                world
                    .raycast(origin.to_array(), dir.to_array(), max_dist, Some(char_id))
                    .map(|hit| hit.distance)
            });
        }
    }

    /// Replaces the orbit camera directly (used by offscreen verification captures).
    pub fn set_orbit_camera(&mut self, camera: Option<OrbitCamera3D>) {
        self.follow = camera;
    }

    pub fn set_day_night_cycle(&mut self, params: Option<DayNightParams>) {
        self.day_night = params;
    }

    pub fn advance_time_of_day(&mut self, delta_hours: f32) -> DayNightParams {
        let mut params = self.day_night.unwrap_or_default();
        params.time_of_day_hours = (params.time_of_day_hours + delta_hours).rem_euclid(24.0);
        self.day_night = Some(params);
        params
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if let Some(follow) = &mut self.follow {
            follow.set_reduced_motion(reduced_motion);
        }
    }

    pub fn set_hide_trigger_boxes(&mut self, hide: bool) {
        self.hide_trigger_boxes = hide;
    }

    pub fn camera_lag(&self) -> Option<f32> {
        let target = self.position().ok()?;
        self.follow.as_ref().map(|follow| follow.lag(target))
    }

    pub fn world(&self) -> &World3D {
        &self.world
    }
    pub fn world_mut(&mut self) -> &mut World3D {
        &mut self.world
    }
    pub fn yaw(&self) -> f32 {
        self.yaw.get()
    }
    /// Pre-computes sRGB mipmap chains for all textures in `models` in parallel
    /// via the core worker pool so frame 0 incurs no mipmap generation work.
    pub fn prewarm(&self, models: &[ModelAsset]) {
        let mut cache = self
            .render_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.prewarm(models);
    }

    /// Invalidates cached CPU primitives/textures for `asset_id` after hot-reload and
    /// returns the affected GPU `(geometry_ids, texture_ids)` for renderer eviction.
    pub fn invalidate_model_asset(&self, asset_id: Uuid) -> (Vec<u64>, Vec<u64>) {
        let mut cache = self
            .render_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.invalidate_asset(asset_id)
    }

    pub fn locomotion(&self) -> Locomotion {
        self.locomotion
    }

    pub fn orbit_look(&mut self, delta_yaw_rad: f32, delta_pitch_rad: f32) {
        if let Some(follow) = &mut self.follow {
            follow.look(delta_yaw_rad, delta_pitch_rad);
            let char_id = self.character;
            let world = &self.world;
            if let Some(body) = world.body(char_id) {
                follow.update_with_occlusion(
                    Vec3::from_array(body.aabb.center()),
                    Duration::ZERO,
                    |origin, dir, max_dist| {
                        world
                            .raycast(origin.to_array(), dir.to_array(), max_dist, Some(char_id))
                            .map(|h| h.distance)
                    },
                );
            }
        }
    }

    pub fn orbit_zoom(&mut self, delta_distance: f32) {
        if let Some(follow) = &mut self.follow {
            follow.zoom(delta_distance);
            let char_id = self.character;
            let world = &self.world;
            if let Some(body) = world.body(char_id) {
                follow.update_with_occlusion(
                    Vec3::from_array(body.aabb.center()),
                    Duration::ZERO,
                    |origin, dir, max_dist| {
                        world
                            .raycast(origin.to_array(), dir.to_array(), max_dist, Some(char_id))
                            .map(|h| h.distance)
                    },
                );
            }
        }
    }

    pub fn orbit_camera(&self) -> Option<&OrbitCamera3D> {
        self.follow.as_ref()
    }

    /// Emits a one-shot particle burst (sparks, muzzle flash, dust) capped at `MAX_PARTICLES`.
    pub fn spawn_particle_burst(&mut self, config: ParticleBurstConfig) -> usize {
        self.particles.spawn_burst(config)
    }

    /// Enqueues a spatial one-shot sound event for the host audio backend to drain.
    pub fn play_sound_at(
        &mut self,
        position: [f32; 3],
        asset_id: Uuid,
        gain: f32,
        pitch: f32,
    ) -> bool {
        self.sound_queue
            .play_sound_at(position, asset_id, gain, pitch)
    }

    /// Drains queued 3D one-shot sound events into `out` (reusing buffer capacity).
    pub fn drain_sound_events(&mut self, out: &mut Vec<SoundEvent3D>) {
        self.sound_queue.drain_into(out);
    }

    /// Attaches an [`AnimGraph`] state machine controlled safely via [`AnimBridge`].
    pub fn attach_anim_graph(&mut self, graph: AnimGraph) {
        self.anim_bridge = Some(AnimBridge::new(graph));
    }

    pub fn set_anim_param_bool(&mut self, name: &str, value: bool) -> Result<(), AnimBridgeError> {
        self.anim_bridge
            .as_mut()
            .ok_or_else(|| AnimBridgeError::UnknownParam(name.to_owned()))?
            .set_bool(name, value)
    }

    pub fn set_anim_param_float(&mut self, name: &str, value: f32) -> Result<(), AnimBridgeError> {
        self.anim_bridge
            .as_mut()
            .ok_or_else(|| AnimBridgeError::UnknownParam(name.to_owned()))?
            .set_float(name, value)
    }

    pub fn fire_anim_trigger(&mut self, name: &str) -> Result<(), AnimBridgeError> {
        self.anim_bridge
            .as_mut()
            .ok_or_else(|| AnimBridgeError::UnknownTrigger(name.to_owned()))?
            .fire_trigger(name)
    }

    pub fn last_anim_step(&mut self, dt_secs: f32) -> Option<AnimEvalResult> {
        self.anim_bridge.as_mut().map(|b| b.step(dt_secs))
    }
}

struct FrameSnapshot3D {
    bodies: Vec<(Uuid, Body3D)>,
    volumes: Vec<Box3>,
    trigger_lights: Vec<(Aabb3, TriggerKind3D)>,
    scene_lights: Vec<SceneLight3DDocument>,
    particles: Vec<ParticleInstance>,
    decal_boxes: Vec<OrientedBox3>,
    atmosphere: Option<AtmosphereParams>,
    terrain: Option<TerrainDrawData>,
    foliage: Option<FoliageDrawData>,
    water: Option<WaterDrawData>,
    character: Uuid,
    character_facing: Vec3,
    view: crate::CameraView3D,
    lighting: MeshLighting,
    aspect: f32,
    yaw: f32,
    pose: Option<MeshPose>,
    has_light: bool,
    debug_bounds: bool,
}

fn assemble_play_frame(
    snapshot: FrameSnapshot3D,
    models: &[ModelAsset],
    cache: &Arc<Mutex<ModelRenderCache>>,
) -> Result<PlayFrame3D, MeshBindError> {
    let project = |point| project_clip(snapshot.lighting.view_projection, Vec3::from_array(point));
    let mut boxes_vec: Vec<OrientedBox3> = snapshot
        .bodies
        .iter()
        .filter(|(_, body)| {
            if snapshot.debug_bounds {
                true
            } else {
                // Hide untextured ragdoll capsule placeholders during normal play so the skinned mesh shines.
                body.asset.is_none() && body.collision_filter.layer != (1 << 8)
            }
        })
        .map(|&(id, body)| OrientedBox3 {
            center: body.position,
            half_extents: body.effective_half_extents(),
            rotation_xyzw: body.rotation.to_array(),
            tint: if id == snapshot.character {
                [1.0, 0.25, 0.1, 1.0]
            } else if body.asset.is_some() {
                [0.25, 0.85, 0.95, 0.28]
            } else {
                [0.55, 0.6, 0.7, 1.0]
            },
        })
        .collect();
    if snapshot.debug_bounds {
        for light in &snapshot.scene_lights {
            let p = light.position;
            boxes_vec.push(OrientedBox3::from(Box3 {
                min: [p[0] - 0.18, p[1] - 0.18, p[2] - 0.18],
                max: [p[0] + 0.18, p[1] + 0.18, p[2] + 0.18],
                tint: [light.color[0], light.color[1], light.color[2], 0.9],
            }));
        }
    }
    let mut quads = scene3d_oriented_quads_clipped(
        &boxes_vec,
        snapshot.aspect,
        project,
        Backfaces::Cull {
            eye: snapshot.view.pose.eye.to_array(),
        },
    );
    quads.extend(scene3d_quads_clipped(
        &snapshot.volumes,
        snapshot.aspect,
        project,
        Backfaces::Draw,
    ));
    quads.extend(scene3d_oriented_quads_clipped(
        &snapshot.decal_boxes,
        snapshot.aspect,
        project,
        Backfaces::Cull {
            eye: snapshot.view.pose.eye.to_array(),
        },
    ));
    let mut cache_guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let meshes = build_instances_for_bodies(
        &mut cache_guard,
        Some(snapshot.character),
        snapshot.character_facing,
        snapshot.bodies.iter().copied(),
        models,
        &snapshot.view,
        snapshot.aspect,
        Some(snapshot.yaw),
        snapshot.pose.as_ref(),
    )?;
    let (shadow, shadow_cascade) = if snapshot.has_light {
        match fit_instance_shadow_cascades(
            &meshes,
            Vec3::from_array(snapshot.lighting.light_direction),
            snapshot.view.pose.eye,
            snapshot.view.pose.forward,
        ) {
            Some((near, cascade)) => (Some(near), Some(cascade)),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let focus = snapshot.view.pose.eye + snapshot.view.pose.forward * 6.0;
    let local_lights = derive_local_lights_with_scene(
        &snapshot.scene_lights,
        &meshes,
        &snapshot.trigger_lights,
        focus,
    );
    Ok(PlayFrame3D {
        boxes: SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads,
        },
        meshes,
        lighting: snapshot.lighting,
        shadow,
        shadow_cascade,
        local_lights,
        particles: snapshot.particles,
        atmosphere: snapshot.atmosphere,
        terrain: snapshot.terrain,
        foliage: snapshot.foliage,
        water: snapshot.water,
    })
}

impl PlaySession3D {
    fn snapshot_frame(
        &self,
        models: &[ModelAsset],
        aspect: f32,
        debug_bounds: bool,
    ) -> Result<FrameSnapshot3D, MeshBindError> {
        let view = self
            .follow
            .as_ref()
            .map(OrbitCamera3D::view)
            .or_else(|| self.world.camera_view())
            .ok_or(MeshBindError::MissingCamera)?;
        let mut lighting = mesh_lighting(&self.world, &view, aspect)?;
        let bodies: Vec<(Uuid, Body3D)> = self
            .world
            .bodies()
            .filter(|(id, body)| {
                body.active || (self.pose_override.is_some() && *id == self.character)
            })
            .collect();
        let active_triggers: Vec<(Aabb3, TriggerKind3D)> = self
            .world
            .triggers()
            .filter(|(_, trigger)| trigger.active)
            .map(|(_, trigger)| (trigger.aabb, trigger.kind))
            .collect();
        let volumes: Vec<Box3> = if self.hide_trigger_boxes && !debug_bounds {
            Vec::new()
        } else {
            active_triggers
                .iter()
                .map(|&(aabb, kind)| Box3 {
                    min: aabb.min,
                    max: aabb.max,
                    tint: match kind {
                        TriggerKind3D::Goal => [1.0, 0.85, 0.0, 0.65],
                        TriggerKind3D::Hazard => [1.0, 0.0, 0.7, 0.65],
                        TriggerKind3D::Interactive => [0.15, 0.85, 1.0, 0.65],
                        TriggerKind3D::Zone => [0.45, 0.85, 0.35, 0.35],
                    },
                })
                .collect()
        };
        let (pose, yaw) = if let Some((override_pose, override_yaw)) = self.pose_override.as_ref() {
            (
                Some(override_pose.clone()),
                override_yaw.unwrap_or_else(|| self.yaw()),
            )
        } else {
            let walk = self
                .world
                .body(self.character)
                .and_then(|body| body.asset)
                .and_then(|binding| models.iter().find(|asset| asset.id == binding.asset_id))
                .and_then(|asset| asset.model.animations.first().map(|clip| (asset, clip)));
            let p = walk.map(|(asset, clip)| {
                self.locomotion.pose(
                    &asset.model,
                    asset.id,
                    None,
                    clip,
                    self.world.hud().tick as f32 * STEP.as_secs_f32(),
                )
            });
            (p, self.yaw())
        };
        let mut atmosphere = self.world.atmosphere().map(|a| AtmosphereParams {
            sky_zenith: a.sky_zenith,
            sky_horizon: a.sky_horizon,
            sky_ground: a.sky_ground,
            fog_color: a.fog_color,
            fog_density: a.fog_density,
            fog_start: a.fog_start,
            fog_height_falloff: a.fog_height_falloff,
        });
        let mut has_light = self.world.light().is_some();
        if let Some(params) = self.day_night {
            let sky = evaluate_day_night_sky(&params);
            lighting.light_direction = sky.sun_direction;
            lighting.light_color = sky.sun_color;
            lighting.ambient = sky.ambient;
            has_light = true;
            let mut atmo = atmosphere.unwrap_or_default();
            atmo.sky_zenith = sky.sky_zenith;
            atmo.sky_horizon = sky.sky_horizon;
            atmo.sky_ground = sky.sky_ground;
            atmo.fog_color = sky.fog_color;
            atmosphere = Some(atmo);
        }
        let particles = self.particles.emit_instances(view.pose.eye.to_array());
        let terrain = self.terrain_doc.as_deref().map(|doc| {
            build_terrain_draw_data(doc, self.world.terrain(), view.pose.eye.to_array())
        });
        let foliage = self.terrain_doc.as_deref().map(|doc| {
            let focus = self
                .world
                .body(self.character)
                .map_or([view.pose.eye.x, view.pose.eye.z], |b| {
                    [b.position[0], b.position[2]]
                });
            let benders: Vec<[f32; 4]> = bodies
                .iter()
                .filter(|(id, b)| *id == self.character || b.dynamic)
                .take(MAX_FOLIAGE_BENDERS)
                .map(|(_, b)| {
                    [
                        b.position[0],
                        b.position[1],
                        b.position[2],
                        b.effective_half_extents()[0].max(0.45),
                    ]
                })
                .collect();
            build_foliage_draw_data(doc, focus, self.world.water_time_secs(), benders)
        });
        let water = self
            .primary_water
            .as_ref()
            .map(|w| build_water_draw_data(w, self.world.water_time_secs()));
        Ok(FrameSnapshot3D {
            bodies,
            volumes,
            trigger_lights: active_triggers,
            scene_lights: self.world.scene_lights().to_vec(),
            particles,
            decal_boxes: if self.extra_debug_boxes.is_empty() {
                self.decals.emit_boxes()
            } else {
                let mut combined = self.decals.emit_boxes();
                combined.extend(self.extra_debug_boxes.iter().copied());
                combined
            },
            atmosphere,
            terrain,
            foliage,
            water,
            character: self.character,
            character_facing: self.world.character_facing(),
            view,
            lighting,
            aspect,
            yaw,
            pose,
            has_light,
            debug_bounds,
        })
    }

    /// Build one frame using the authored camera and current presentation pose.
    /// Project collision boxes only for bodies without a mesh binding.
    pub fn frame(&self, models: &[ModelAsset], aspect: f32) -> Result<PlayFrame3D, MeshBindError> {
        let snapshot = self.snapshot_frame(models, aspect, false)?;
        assemble_play_frame(snapshot, models, &self.render_cache)
    }

    /// Snapshots simulation state on the caller thread and dispatches CPU frame
    /// assembly (quad clipping, instancing, parallel frustum culling, shadow fit)
    /// asynchronously onto [`JobPool::global`] so UI/overlay work overlaps cleanly.
    pub fn spawn_frame(
        &self,
        models: Arc<Vec<ModelAsset>>,
        aspect: f32,
    ) -> Result<TaskHandle<Result<PlayFrame3D, MeshBindError>>, MeshBindError> {
        self.spawn_frame_with_debug(models, aspect, false)
    }

    /// Variant of [`PlaySession3D::spawn_frame`] supporting optional `debug_bounds` (`F3`).
    pub fn spawn_frame_with_debug(
        &self,
        models: Arc<Vec<ModelAsset>>,
        aspect: f32,
        debug_bounds: bool,
    ) -> Result<TaskHandle<Result<PlayFrame3D, MeshBindError>>, MeshBindError> {
        let snapshot = self.snapshot_frame(&models, aspect, debug_bounds)?;
        let cache = Arc::clone(&self.render_cache);
        Ok(JobPool::global().spawn(move || assemble_play_frame(snapshot, &models, &cache)))
    }

    fn position(&self) -> Result<Vec3, World3DError> {
        self.world
            .body(self.character)
            .map(|body| Vec3::from_array(body.aabb.center()))
            .ok_or(World3DError::UnknownBody(self.character))
    }

    /// A fixed 10 ms tick with optional game logic hooks. A terminal world stays
    /// frozen, but its presentation blend can still ease back to idle.
    fn tick_with_hooks(
        &mut self,
        input: Move3D,
        hooks: &mut impl GameHooks3D,
    ) -> Result<(), World3DError> {
        let before = self.position()?;
        self.world.step(STEP, input)?;
        self.particles.step(STEP.as_secs_f32());
        self.decals.step(STEP.as_secs_f32());
        let events = self.world.events().to_vec();
        for &ev in &events {
            hooks.on_trigger(&mut self.world, ev);
        }
        let impacts = self.world.contact_events().to_vec();
        for &impact in &impacts {
            if impact.impact_speed > 2.0 {
                self.decals.spawn(
                    impact.point,
                    impact.normal,
                    0.12,
                    DecalKind::BulletImpact,
                    12.0,
                );
            }
            hooks.on_impact(&mut self.world, impact);
        }
        hooks.on_tick(&mut self.world, &events, STEP.as_secs_f32());
        let after = self.position()?;
        self.locomotion.advance(
            before.x != after.x || before.z != after.z,
            STEP.as_secs_f32(),
        );
        self.yaw
            .advance(self.world.character_facing(), STEP.as_secs_f32(), TURN_RATE);
        if let Some(follow) = &mut self.follow {
            let char_id = self.character;
            let world = &self.world;
            follow.update_with_occlusion(after, STEP, |origin, dir, max_dist| {
                world
                    .raycast(origin.to_array(), dir.to_array(), max_dist, Some(char_id))
                    .map(|hit| hit.distance)
            });
        }
        Ok(())
    }

    #[cfg(test)]
    fn tick(&mut self, input: Move3D) -> Result<(), World3DError> {
        let mut noop = NoopHooks3D;
        self.tick_with_hooks(input, &mut noop)
    }

    /// `input.jump` and `input.interact` are edges, not held keys.
    pub fn advance(&mut self, elapsed: Duration, input: Move3D) -> Result<StepPlan, World3DError> {
        let mut noop = NoopHooks3D;
        self.advance_with_hooks(elapsed, input, &mut noop)
    }

    /// Advances the fixed-step simulation while driving custom [`GameHooks3D`].
    pub fn advance_with_hooks(
        &mut self,
        elapsed: Duration,
        mut input: Move3D,
        hooks: &mut impl GameHooks3D,
    ) -> Result<StepPlan, World3DError> {
        self.jump_pending |= input.jump;
        self.interact_pending |= input.interact;
        let plan = self.clock.advance(elapsed);
        for _ in 0..plan.steps {
            input.jump = std::mem::take(&mut self.jump_pending);
            input.interact = std::mem::take(&mut self.interact_pending);
            self.tick_with_hooks(input, hooks)?;
        }
        Ok(plan)
    }

    /// Drop fractional time and queued edges when the host pauses or loses focus.
    pub fn reset_frame_input(&mut self) {
        self.clock.reset();
        self.jump_pending = false;
        self.interact_pending = false;
    }

    pub fn restart(&mut self) -> Result<(), World3DError> {
        let mut noop = NoopHooks3D;
        self.restart_with_hooks(&mut noop)
    }

    pub fn restart_with_hooks(&mut self, hooks: &mut impl GameHooks3D) -> Result<(), World3DError> {
        self.world.restart_game()?;
        self.particles.reset();
        self.decals.clear();
        self.sound_queue.clear();
        self.yaw = FacingYaw::facing(self.world.character_facing());
        self.locomotion = Locomotion::idle(WALK_FADE_SECONDS);
        let target = self.position()?;
        self.follow = self
            .world
            .camera_view()
            .map(|view| OrbitCamera3D::from_authored(&view, target, self.reduced_motion));
        self.reset_frame_input();
        hooks.on_restart(&mut self.world);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> PlaySession3D {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
        let project = luxury_scene::load_project(&root).unwrap();
        PlaySession3D::new(project.scene.scene3d.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn authored_frame_tracks_animated_mesh_and_resets() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/gltf-walk-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let mut session = PlaySession3D::new(project.scene.scene3d.as_ref().unwrap()).unwrap();
        let initial = session.frame(&project.models, 16.0 / 9.0).unwrap();
        assert!(!initial.boxes.quads.is_empty());
        assert_eq!(initial.meshes.len(), 2);
        assert!(initial.shadow.is_some());
        for _ in 0..25 {
            session
                .advance(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        let walked = session.frame(&project.models, 16.0 / 9.0).unwrap();
        assert_ne!(walked.meshes, initial.meshes);
        session.restart().unwrap();
        let restarted = session.frame(&project.models, 16.0 / 9.0).unwrap();
        assert_eq!(restarted.meshes, initial.meshes);
        assert_eq!(restarted.boxes.quads.len(), initial.boxes.quads.len());
        assert_eq!(restarted.shadow, initial.shadow);
        assert!(session.frame(&project.models, 0.0).is_err());
    }

    #[test]
    fn fractional_frame_preserves_jump_and_catchup_matches_one_edge() {
        let mut frames = session();
        let mut reference = session();
        let none = Move3D::default();
        let jump = Move3D { jump: true, ..none };
        // Establish grounded state before asking to jump.
        frames.tick(none).unwrap();
        reference.tick(none).unwrap();
        assert_eq!(
            frames
                .advance(Duration::from_millis(4), jump)
                .unwrap()
                .steps,
            0
        );
        let plan = frames.advance(Duration::from_millis(36), none).unwrap();
        assert_eq!(plan.steps, 4);
        reference.tick(jump).unwrap();
        for _ in 0..3 {
            reference.tick(none).unwrap();
        }
        assert!(frames.position().unwrap().y > 1.0);
        assert_eq!(frames.position().unwrap(), reference.position().unwrap());
        assert!(!frames.jump_pending);
        for _ in 0..25 {
            frames.advance(Duration::from_millis(80), none).unwrap();
            for _ in 0..8 {
                reference.tick(none).unwrap();
            }
            assert_eq!(frames.position().unwrap(), reference.position().unwrap());
        }
    }

    #[test]
    fn catchup_reports_discarded_time_and_reset_clears_time_and_edge() {
        let mut session = session();
        let none = Move3D::default();
        let overloaded = session.advance(Duration::from_millis(250), none).unwrap();
        assert_eq!(overloaded.steps, 8);
        assert_eq!(overloaded.dropped, Duration::from_millis(170));
        let jump = Move3D { jump: true, ..none };
        for restart in [false, true] {
            assert_eq!(
                session
                    .advance(Duration::from_millis(9), jump)
                    .unwrap()
                    .steps,
                0
            );
            if restart {
                session.restart().unwrap();
            } else {
                session.reset_frame_input();
            }
            assert!(!session.jump_pending);
            assert_eq!(
                session
                    .advance(Duration::from_millis(1), none)
                    .unwrap()
                    .steps,
                0
            );
            session.reset_frame_input();
        }
    }

    #[test]
    fn follow_camera_respects_reduced_motion_and_resets_on_restart() {
        let mut eased = session();
        let right = Move3D {
            right: true,
            ..Move3D::default()
        };
        eased.advance(Duration::from_millis(50), right).unwrap();
        assert!(
            eased.camera_lag().unwrap() > 0.0,
            "default follow camera eases toward the player"
        );

        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let mut snap =
            PlaySession3D::with_reduced_motion(project.scene.scene3d.as_ref().unwrap(), true)
                .unwrap();
        snap.advance(Duration::from_millis(50), right).unwrap();
        assert_eq!(
            snap.camera_lag().unwrap(),
            0.0,
            "reduced_motion snaps camera without drift"
        );

        // Live toggle also stops easing immediately on subsequent ticks.
        eased.set_reduced_motion(true);
        eased.advance(STEP, right).unwrap();
        assert_eq!(eased.camera_lag().unwrap(), 0.0);

        eased.restart().unwrap();
        assert_eq!(eased.camera_lag().unwrap(), 0.0);
    }

    #[test]
    fn spawn_frame_matches_synchronous_frame_on_gltf_walk_project() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/gltf-walk-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let session = PlaySession3D::new(project.scene.scene3d.as_ref().unwrap()).unwrap();
        let models = Arc::new(project.models);
        session.prewarm(&models);

        let sync_frame = session.frame(&models, 16.0 / 9.0).unwrap();
        let async_frame = session
            .spawn_frame(Arc::clone(&models), 16.0 / 9.0)
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(sync_frame.meshes.len(), async_frame.meshes.len());
        assert_eq!(sync_frame.lighting, async_frame.lighting);
        assert_eq!(sync_frame.shadow, async_frame.shadow);
        assert_eq!(sync_frame.boxes.quads.len(), async_frame.boxes.quads.len());
    }

    #[test]
    fn play_session_game_hooks_receive_ticks_triggers_and_restart() {
        #[derive(Default)]
        struct CounterHooks {
            ticks: usize,
            triggers: usize,
            impacts: usize,
            restarts: usize,
        }
        impl GameHooks3D for CounterHooks {
            fn on_trigger(&mut self, _world: &mut World3D, _event: TriggerEvent3D) {
                self.triggers += 1;
            }
            fn on_impact(&mut self, _world: &mut World3D, _event: ContactEvent3D) {
                self.impacts += 1;
            }
            fn on_tick(&mut self, _world: &mut World3D, _events: &[TriggerEvent3D], _dt: f32) {
                self.ticks += 1;
            }
            fn on_restart(&mut self, _world: &mut World3D) {
                self.restarts += 1;
            }
        }

        let mut session = session();
        let mut hooks = CounterHooks::default();
        session
            .advance_with_hooks(Duration::from_millis(10), Move3D::default(), &mut hooks)
            .unwrap();
        session
            .advance_with_hooks(
                Duration::from_millis(40),
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
                &mut hooks,
            )
            .unwrap();
        assert_eq!(hooks.ticks, 5);
        for _ in 0..25 {
            session
                .advance_with_hooks(Duration::from_millis(50), Move3D::default(), &mut hooks)
                .unwrap();
        }
        assert!(
            hooks.impacts >= 1,
            "landing must invoke GameHooks3D::on_impact"
        );
        session.restart_with_hooks(&mut hooks).unwrap();
        assert_eq!(hooks.restarts, 1);
    }

    #[test]
    fn play3d_schema11_emits_cdlod_terrain_and_advancing_gerstner_water() {
        use luxury_scene::{
            Body3DDocument, Camera3DDocument, ColliderShape3D, Scene3D, TerrainDocument,
            TerrainLayerMaterial, WaterVolumeDocument,
        };

        let char_id = Uuid::from_u128(101);
        let scene = Scene3D {
            bodies: vec![Body3DDocument {
                id: char_id,
                name: "Player".into(),
                half_extents: [0.4, 0.9, 0.4],
                center: [0.0, 8.0, 0.0],
                dynamic: true,
                asset: None,
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
                shape: ColliderShape3D::Capsule,
                active: true,
                tags: vec![],
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }],
            triggers: vec![],
            character: char_id,
            speed: 5.0,
            gravity: 9.80665,
            camera: Some(Camera3DDocument {
                fov_y: 1.0,
                near: 0.1,
                far: 500.0,
                eye: [0.0, 12.0, 14.0],
                forward: [0.0, -0.35, -0.94],
                up: [0.0, 1.0, 0.0],
            }),
            light: None,
            lights: vec![],
            atmosphere: None,
            audio_emitters: vec![],
            particle_emitters: vec![],
            air_density: None,
            world_origin: None,
            terrain: Some(TerrainDocument {
                id: Uuid::from_u128(102),
                name: "PlayTerrain".into(),
                origin: [-64.0, 0.0, -64.0],
                grid_width: 17,
                grid_depth: 17,
                cell_size_m: 8.0,
                height_scale_m: 32.0,
                heights_u16: vec![2048; 17 * 17],
                splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 17 * 17],
                hole_mask: vec![],
                layers: vec![TerrainLayerMaterial {
                    name: "Grass".into(),
                    albedo: [0.2, 0.5, 0.2],
                    roughness: 0.85,
                    metallic: 0.0,
                    uv_scale: 1.0,
                    height_contrast: 1.0,
                    slope_rock_weight: 0.0,
                }],
            }),
            waters: vec![WaterVolumeDocument {
                id: Uuid::from_u128(103),
                name: "Ocean".into(),
                is_ocean: true,
                level_y: 0.0,
                center_xz: [0.0, 0.0],
                half_extents_xz: [256.0, 256.0],
                absorption: [0.45, 0.15, 0.1],
                deep_color: [0.02, 0.1, 0.2],
                shallow_color: [0.1, 0.4, 0.45],
                wave_amplitude: 0.35,
                wave_wavelength: 14.0,
                wave_speed: 2.0,
                foam_depth_m: 0.8,
            }],
        };

        let mut session = PlaySession3D::new(&scene).unwrap();
        let f1 = session.frame(&[], 16.0 / 9.0).unwrap();
        let t1 = f1.terrain.as_ref().expect("terrain draw data present");
        assert!(!t1.nodes.is_empty(), "CDLOD nodes selected");
        let fg1 = f1.foliage.as_ref().expect("foliage draw data present");
        assert!(
            !fg1.benders.is_empty(),
            "character registered as grass bender"
        );
        let w1 = f1.water.as_ref().expect("water draw data present");

        session
            .advance(Duration::from_millis(50), Move3D::default())
            .unwrap();
        session.advance_time_of_day(6.0);
        let f2 = session.frame(&[], 16.0 / 9.0).unwrap();
        let w2 = f2.water.as_ref().unwrap();
        assert!(
            w2.time_secs > w1.time_secs,
            "water clock advances across fixed steps"
        );
        assert_ne!(f2.lighting.light_direction, f1.lighting.light_direction);
        assert!(f2.atmosphere.is_some());
    }

    #[test]
    fn day_night_cycle_updates_sun_color_and_ambient_between_noon_and_midnight() {
        let mut session = session();
        session.set_day_night_cycle(Some(DayNightParams {
            time_of_day_hours: 12.0,
            ..Default::default()
        }));
        let noon = session.frame(&[], 16.0 / 9.0).unwrap();

        session.set_day_night_cycle(Some(DayNightParams {
            time_of_day_hours: 0.0,
            ..Default::default()
        }));
        let midnight = session.frame(&[], 16.0 / 9.0).unwrap();

        let noon_luma = noon.lighting.light_color.iter().sum::<f32>();
        let night_luma = midnight.lighting.light_color.iter().sum::<f32>();
        assert!(
            noon_luma > night_luma * 2.0,
            "noon sunlight ({noon_luma}) should be brighter than midnight ({night_luma})"
        );
        assert!(noon.lighting.ambient > midnight.lighting.ambient);
    }
}

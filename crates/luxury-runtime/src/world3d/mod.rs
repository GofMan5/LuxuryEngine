//! 3D SI physics and collision runtime (`meters`, `kilograms`, `seconds`, `newtons`).
//!
//! Conventions: right-handed, `+Y` up. Canonical body pose is `(position, rotation)`;
//! `aabb` is derived strictly as a broadphase and trigger wrapper.
//! Persistent authoring UUIDs identify bodies and triggers cleanly across resets.

use crate::{Camera3D, CameraPose3D, CameraView3D, GameStatus, Quat, Vec3};
use luxury_scene::{
    Atmosphere3DDocument, AudioEmitter3DDocument, PhysicsMaterialPreset, Scene3D,
    SceneLight3DDocument, TriggerActionDocument, TriggerKind, Uuid,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub mod ballistics;
pub mod body;
mod body_table;
pub mod buoyancy;
pub mod bvh;
pub mod character;
pub mod character_moves;
pub mod collision;
pub mod compound;
pub mod earth;
mod gameplay3d;
pub mod gjk;
pub mod heightfield;
pub mod islands;
pub mod joints;
pub mod materials;
pub mod obb;
pub mod origin;
mod queries;
pub mod ragdoll;
pub mod solver;
mod solver_broadphase;
mod solver_pgs;
pub mod trimesh;
pub mod vehicle;

#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod tests;

pub use ballistics::{BallisticHit, BallisticSystem, ProjectileSpec, ProjectileState};
pub use body::{Aabb3, Body3D};
pub use buoyancy::{WaterVolumeRuntime, eval_gerstner_wave_height};
pub use bvh::CollisionFilter;
pub use character::JUMP_SPEED;
pub use character_moves::{CharacterActionState, CharacterStance, LadderVolume3D};
pub use compound::{CompoundChild, CompoundCollider};
pub use earth::{AIR_DENSITY_SEA_LEVEL, DEFAULT_CHARACTER_MASS_KG, EARTH_GRAVITY};
pub use gameplay3d::{TriggerEvent3D, TriggerEventKind3D};
pub use gjk::ConvexHullCollider;
pub use heightfield::HeightfieldCollider;
pub use joints::{Joint3D, JointId, JointKind, StructuralGraph, StructuralNode};
pub use materials::Material3D;
pub use origin::FloatingOrigin;
pub use ragdoll::{RagdollBoneDef, RagdollInstance, RagdollLimits};
pub use solver::MAX_FALL_SPEED;
pub use trimesh::StaticTriangleMeshCollider;
pub use vehicle::{
    DriveType, VehicleConfig, VehicleController3D, VehicleInput, WheelRuntime, WheelSpec,
};

fn material_from_preset(preset: PhysicsMaterialPreset) -> Material3D {
    match preset {
        PhysicsMaterialPreset::Concrete => Material3D::CONCRETE,
        PhysicsMaterialPreset::Wood => Material3D::WOOD,
        PhysicsMaterialPreset::Steel => Material3D::STEEL,
        PhysicsMaterialPreset::Rubber => Material3D::RUBBER,
        PhysicsMaterialPreset::Ice => Material3D::ICE,
        PhysicsMaterialPreset::Soil => Material3D::SOIL,
        PhysicsMaterialPreset::Character => Material3D::CHARACTER,
    }
}

/// Physical rigid/character impact event emitted when a closing collision speed exceeds
/// the audible threshold (m/s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactEvent3D {
    pub body_a: Uuid,
    pub body_b: Uuid,
    pub impact_speed: f32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

/// Largest accepted coordinate magnitude in meters.
pub const WORLD_BOUND: f32 = 1e9;
/// Per-axis speed ceiling in m/s.
pub const MAX_SPEED: f32 = 1e6;

/// Closest hit returned by [`World3D::raycast`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaycastHit3D {
    pub body_id: Uuid,
    pub distance: f32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

/// Role of a non-blocking gameplay trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind3D {
    Goal,
    Hazard,
    Interactive,
    Zone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trigger3D {
    pub kind: TriggerKind3D,
    pub aabb: Aabb3,
    pub active: bool,
}

impl Trigger3D {
    pub fn new(kind: TriggerKind3D, center: [f32; 3], half_extents: [f32; 3]) -> Self {
        Self {
            kind,
            aabb: Aabb3::centered(center, half_extents),
            active: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum World3DError {
    InvalidExtents,
    WorldOutOfBounds,
    InvalidSpeed,
    InvalidDelta,
    UnknownBody(Uuid),
    InvalidCamera,
    InvalidLight,
    DuplicateBody(Uuid),
    InitialOverlap(Uuid, Uuid),
}

impl std::fmt::Display for World3DError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidExtents => f.write_str("WORLD3D_INVALID_EXTENTS"),
            Self::WorldOutOfBounds => f.write_str("WORLD3D_OUT_OF_BOUNDS"),
            Self::InvalidSpeed => f.write_str("WORLD3D_INVALID_SPEED"),
            Self::InvalidDelta => f.write_str("WORLD3D_INVALID_DELTA"),
            Self::UnknownBody(id) => write!(f, "WORLD3D_UNKNOWN_BODY {id}"),
            Self::InvalidCamera => f.write_str("WORLD3D_INVALID_CAMERA"),
            Self::InvalidLight => f.write_str("WORLD3D_INVALID_LIGHT"),
            Self::DuplicateBody(id) => write!(f, "WORLD3D_DUPLICATE_BODY {id}"),
            Self::InitialOverlap(a, b) => write!(f, "WORLD3D_INITIAL_OVERLAP {a} {b}"),
        }
    }
}

impl std::error::Error for World3DError {}

pub(super) fn bounded(values: impl IntoIterator<Item = f32>) -> bool {
    values
        .into_iter()
        .all(|value| value.is_finite() && value.abs() <= WORLD_BOUND)
}

#[derive(Debug, Clone, Default)]
pub(super) struct SpatialIndex {
    pub solver_scratch: solver::SolverScratch,
    pub dirty: bool,
}

impl PartialEq for SpatialIndex {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl SpatialIndex {
    #[inline]
    pub fn invalidate(&mut self) {
        self.dirty = true;
        self.solver_scratch.bvh_valid = false;
    }

    #[inline]
    pub fn query_bvh(&self, body_count: usize) -> Option<&bvh::DynamicBvh> {
        (!self.dirty
            && self.solver_scratch.bvh_valid
            && self.solver_scratch.bvh_leaf_by_idx.len() == body_count)
            .then_some(&self.solver_scratch.bvh)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Character3D {
    pub id: Uuid,
    pub speed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Move3D {
    pub right: bool,
    pub left: bool,
    pub forward: bool,
    pub back: bool,
    pub sprint: bool,
    pub jump: bool,
    pub interact: bool,
    /// Optional normalized horizontal XZ direction in fixed-point milli-units (`[-1000, 1000]`).
    /// When non-zero, overrides the world-axis `right`/`left`/`forward`/`back` flags so
    /// hosts can feed camera-relative or analog directional input without losing `Eq`.
    pub move_xz_milli: [i16; 2],
}

impl Move3D {
    /// Constructs a directional input from a horizontal XZ vector (e.g. camera-relative WASD).
    pub fn with_world_dir(dir_xz: [f32; 2], sprint: bool, jump: bool, interact: bool) -> Self {
        let len_sq = dir_xz[0] * dir_xz[0] + dir_xz[1] * dir_xz[1];
        let move_xz_milli = if len_sq > 1e-6 && len_sq.is_finite() {
            let inv = len_sq.sqrt().recip();
            [
                (dir_xz[0] * inv * 1000.0).round().clamp(-1000.0, 1000.0) as i16,
                (dir_xz[1] * inv * 1000.0).round().clamp(-1000.0, 1000.0) as i16,
            ]
        } else {
            [0, 0]
        };
        Self {
            right: false,
            left: false,
            forward: false,
            back: false,
            sprint,
            jump,
            interact,
            move_xz_milli,
        }
    }
}

/// Read-only run snapshot for a HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameHud3D {
    pub status: GameStatus,
    pub goals_total: u32,
    pub goals_collected: u32,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct World3D {
    pub(super) bodies: body_table::BodyTable,
    triggers: BTreeMap<Uuid, Trigger3D>,
    pub(super) character: Option<Character3D>,
    pub(super) gravity: f32,
    pub(super) air_density: f32,
    pub(super) vertical_velocity: f32,
    pub(super) grounded: bool,
    pub(super) last_landing_impact_speed: f32,
    pub(super) coyote_timer: f32,
    pub(super) jump_buffer_timer: f32,
    status: GameStatus,
    goals_collected: u32,
    tick: u64,
    camera: Option<CameraView3D>,
    light: Option<Vec3>,
    pub(super) facing: Vec3,
    body_tags: BTreeMap<Uuid, Vec<String>>,
    trigger_tags: BTreeMap<Uuid, Vec<String>>,
    trigger_actions: BTreeMap<Uuid, TriggerActionDocument>,
    movers: BTreeMap<Uuid, gameplay3d::MoverState3D>,
    previous_overlaps: BTreeSet<Uuid>,
    events: Vec<TriggerEvent3D>,
    contact_events: Vec<ContactEvent3D>,
    spawned_ids: Vec<Uuid>,
    spawn_counter: u64,
    scene_lights: Vec<SceneLight3DDocument>,
    authored_scene_lights: Vec<SceneLight3DDocument>,
    atmosphere: Option<Atmosphere3DDocument>,
    authored_atmosphere: Option<Atmosphere3DDocument>,
    authored_light: Option<Vec3>,
    audio_emitters: Vec<AudioEmitter3DDocument>,
    contact_cache: BTreeMap<(Uuid, Uuid), solver::CachedManifoldImpulses>,
    pub(super) spatial: SpatialIndex,
    pub(super) floating_origin: FloatingOrigin,
    pub(super) terrain: Option<HeightfieldCollider>,
    pub(super) waters: Vec<WaterVolumeRuntime>,
    pub(super) water_time_secs: f32,
    pub(super) convex_hulls: HashMap<Uuid, ConvexHullCollider>,
    pub(super) compounds: HashMap<Uuid, CompoundCollider>,
    pub(super) static_meshes: Vec<(Uuid, StaticTriangleMeshCollider)>,
    pub(super) joints: Vec<Joint3D>,
    pub(super) ladders: Vec<LadderVolume3D>,
    pub(super) char_stance: CharacterStance,
    pub(super) char_swimming: bool,
    pub(super) char_ladder: Option<Uuid>,
}

impl Default for World3D {
    fn default() -> Self {
        Self {
            bodies: body_table::BodyTable::default(),
            triggers: BTreeMap::new(),
            character: None,
            gravity: EARTH_GRAVITY,
            air_density: AIR_DENSITY_SEA_LEVEL,
            vertical_velocity: 0.0,
            grounded: false,
            last_landing_impact_speed: 0.0,
            coyote_timer: 0.0,
            jump_buffer_timer: 0.0,
            status: GameStatus::Playing,
            goals_collected: 0,
            tick: 0,
            camera: None,
            light: None,
            facing: Vec3::new(0.0, 0.0, 1.0),
            body_tags: BTreeMap::new(),
            trigger_tags: BTreeMap::new(),
            trigger_actions: BTreeMap::new(),
            movers: BTreeMap::new(),
            previous_overlaps: BTreeSet::new(),
            events: Vec::new(),
            contact_events: Vec::new(),
            spawned_ids: Vec::new(),
            spawn_counter: 0,
            scene_lights: Vec::new(),
            authored_scene_lights: Vec::new(),
            atmosphere: None,
            authored_atmosphere: None,
            authored_light: None,
            audio_emitters: Vec::new(),
            contact_cache: BTreeMap::new(),
            spatial: SpatialIndex::default(),
            floating_origin: FloatingOrigin::default(),
            terrain: None,
            waters: Vec::new(),
            water_time_secs: 0.0,
            convex_hulls: HashMap::new(),
            compounds: HashMap::new(),
            static_meshes: Vec::new(),
            joints: Vec::new(),
            ladders: Vec::new(),
            char_stance: CharacterStance::Stand,
            char_swimming: false,
            char_ladder: None,
        }
    }
}

impl World3D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_gravity(gravity: f32) -> Result<Self, World3DError> {
        if !gravity.is_finite() || gravity < 0.0 || gravity > MAX_SPEED {
            return Err(World3DError::InvalidSpeed);
        }
        Ok(Self {
            gravity,
            ..Self::default()
        })
    }

    /// Configures air density $\rho_{\text{air}}$ in kg/m³ (`0.0` for vacuum, `1.225` Earth sea level).
    pub fn with_air_density(mut self, air_density: f32) -> Result<Self, World3DError> {
        self.set_air_density(air_density)?;
        Ok(self)
    }

    pub fn set_air_density(&mut self, air_density: f32) -> Result<(), World3DError> {
        if !air_density.is_finite() || air_density < 0.0 || air_density > MAX_SPEED {
            return Err(World3DError::InvalidSpeed);
        }
        self.air_density = air_density;
        Ok(())
    }

    pub fn gravity(&self) -> f32 {
        self.gravity
    }

    pub fn air_density(&self) -> f32 {
        self.air_density
    }

    pub fn last_landing_impact_speed(&self) -> f32 {
        self.last_landing_impact_speed
    }

    /// Physical impact contacts detected during the most recent `step` call.
    pub fn contact_events(&self) -> &[ContactEvent3D] {
        &self.contact_events
    }

    /// Builds a world from an authored `Scene3D`, honoring authored `gravity`,
    /// `air_density`, collider shapes/rotations/scales, movers, and SI physics materials/overrides.
    pub fn from_scene(scene: &Scene3D) -> Result<Self, World3DError> {
        let mut world = Self::with_gravity(scene.gravity)?;
        if let Some(rho) = scene.air_density {
            world.set_air_density(rho)?;
        }
        for body in &scene.bodies {
            let rotation = Quat::from_xyzw(
                body.rotation_xyzw[0],
                body.rotation_xyzw[1],
                body.rotation_xyzw[2],
                body.rotation_xyzw[3],
            )
            .normalize();
            let mut runtime_body = if body.dynamic {
                Body3D::dynamic_box(body.center, body.half_extents)
            } else {
                Body3D::static_box(body.center, body.half_extents)
            };
            if let Some(preset) = body.material {
                runtime_body = runtime_body.with_material(material_from_preset(preset));
            } else if let Some(mat) = Material3D::from_tags(&body.tags) {
                runtime_body = runtime_body.with_material(mat);
            }
            runtime_body = runtime_body
                .with_rotation(rotation)
                .with_scale(body.scale)
                .with_shape(body.shape)
                .with_asset(body.asset)
                .with_active(body.active);
            if let Some(mass_kg) = body.mass_kg {
                runtime_body = runtime_body.with_mass_kg(mass_kg);
            }
            if let Some(restitution) = body.restitution {
                runtime_body = runtime_body.with_restitution(restitution);
            }
            if let Some([mu_s, mu_k]) = body.friction {
                runtime_body = runtime_body.with_friction_coefficients(mu_s, mu_k);
            }
            world.insert(body.id, runtime_body)?;
            if !body.tags.is_empty() {
                world.body_tags.insert(body.id, body.tags.clone());
            }
            if let Some(mover) = &body.mover {
                world.movers.insert(
                    body.id,
                    gameplay3d::MoverState3D::from_doc(mover.clone(), body.center, rotation),
                );
            }
        }
        for trigger in &scene.triggers {
            let kind = match trigger.kind {
                TriggerKind::Goal => TriggerKind3D::Goal,
                TriggerKind::Hazard => TriggerKind3D::Hazard,
                TriggerKind::Interactive => TriggerKind3D::Interactive,
                TriggerKind::Zone => TriggerKind3D::Zone,
            };
            world.insert_trigger(
                trigger.id,
                Trigger3D::new(kind, trigger.center, trigger.half_extents),
            )?;
            if !trigger.tags.is_empty() {
                world.trigger_tags.insert(trigger.id, trigger.tags.clone());
            }
            if let Some(action) = &trigger.action {
                world.trigger_actions.insert(trigger.id, action.clone());
            }
        }
        world.set_character(scene.character, scene.speed)?;
        if let Some(camera) = &scene.camera {
            world.camera = Some(CameraView3D {
                camera: Camera3D::new(camera.fov_y, camera.near, camera.far)
                    .map_err(|_| World3DError::InvalidCamera)?,
                pose: CameraPose3D::new(
                    Vec3::from(camera.eye),
                    Vec3::from(camera.forward),
                    Vec3::from(camera.up),
                )
                .map_err(|_| World3DError::InvalidCamera)?,
            });
        }
        if let Some(light) = &scene.light {
            let direction = Vec3::from(light.direction);
            if !direction.is_finite() || direction.length_squared() == 0.0 {
                return Err(World3DError::InvalidLight);
            }
            world.light = Some(direction.normalize());
        }
        world.authored_light = world.light;
        world.scene_lights = scene.lights.clone();
        world.authored_scene_lights = scene.lights.clone();
        world.atmosphere = scene.atmosphere;
        world.authored_atmosphere = scene.atmosphere;
        world.audio_emitters = scene.audio_emitters.clone();
        if let Some(origin) = scene.world_origin {
            world.floating_origin =
                FloatingOrigin::enabled(origin.world_offset_m, origin.shift_threshold_m);
        }
        if let Some(terrain_doc) = &scene.terrain {
            world.terrain = Some(HeightfieldCollider::from_document(
                terrain_doc,
                world.floating_origin.world_offset_m,
            ));
        }
        world.waters = scene
            .waters
            .iter()
            .map(|w| WaterVolumeRuntime::from_document(w, world.floating_origin.world_offset_m))
            .collect();
        Ok(world)
    }

    /// Advances the world by `delta` seconds across kinematic movers, SI character
    /// controller, CCD/6-DOF rigid-body solver, and trigger evaluation.
    pub fn step(&mut self, delta: std::time::Duration, input: Move3D) -> Result<(), World3DError> {
        if self.status != GameStatus::Playing {
            return Ok(());
        }
        let has_other_dynamic = self.bodies.iter().any(|(id, body)| {
            body.active && body.dynamic && self.character.is_none_or(|c| c.id != *id)
        });
        if self.character.is_none() && !has_other_dynamic && self.movers.is_empty() {
            return Ok(());
        }
        let seconds = delta.as_secs_f32();
        if !seconds.is_finite() || seconds < 0.0 || seconds > 1.0 {
            return Err(World3DError::InvalidDelta);
        }
        self.contact_events.clear();

        self.advance_movers_and_carry(seconds)?;
        self.step_character(seconds, input)?;
        self.step_world_post_character(seconds, input)
    }

    pub(super) fn step_world_post_character(
        &mut self,
        seconds: f32,
        input: Move3D,
    ) -> Result<(), World3DError> {
        if self.status != GameStatus::Playing {
            return Ok(());
        }
        if !seconds.is_finite() || seconds < 0.0 || seconds > 1.0 {
            return Err(World3DError::InvalidDelta);
        }
        let char_id = self.character.map(|c| c.id);
        self.water_time_secs += seconds;
        if self.spatial.dirty {
            self.spatial.solver_scratch.bvh_valid = false;
            self.spatial.dirty = false;
        }
        let entries = self.bodies.entries_mut();
        buoyancy::apply_buoyancy_forces(
            entries,
            char_id,
            &self.waters,
            self.water_time_secs,
            self.gravity,
            seconds,
        );
        let mut solver_scratch = std::mem::take(&mut self.spatial.solver_scratch);
        solver::step_rigid_bodies_with_scratch(
            entries,
            char_id,
            trimesh::SolverExtras {
                terrain: self.terrain.as_ref(),
                convex_hulls: &self.convex_hulls,
                compounds: &self.compounds,
                static_meshes: &self.static_meshes,
            },
            &mut self.joints,
            self.gravity,
            self.air_density,
            seconds,
            &mut self.contact_cache,
            &mut self.contact_events,
            &mut solver_scratch,
        );
        self.spatial.solver_scratch = solver_scratch;
        if entries
            .iter()
            .any(|(_, body)| body.active && !bounded(body.position))
        {
            return Err(World3DError::WorldOutOfBounds);
        }
        if let Some(cid) = char_id
            && let Some(body) = self.bodies.get(&cid)
        {
            self.vertical_velocity = body.velocity[1];
        }

        self.tick += 1;
        self.evaluate_gameplay_triggers(input.interact);
        self.maybe_recenter_floating_origin();
        Ok(())
    }

    pub fn scene_lights(&self) -> &[SceneLight3DDocument] {
        &self.scene_lights
    }

    pub fn scene_lights_mut(&mut self) -> &mut Vec<SceneLight3DDocument> {
        &mut self.scene_lights
    }

    pub fn set_light(&mut self, direction: Option<Vec3>) {
        self.light = direction.and_then(|d| {
            let n = d.normalize_or_zero();
            (n.is_finite() && n.length_squared() > 0.5).then_some(n)
        });
    }

    pub fn atmosphere(&self) -> Option<Atmosphere3DDocument> {
        self.atmosphere
    }

    pub fn set_atmosphere(&mut self, atmosphere: Option<Atmosphere3DDocument>) {
        self.atmosphere = atmosphere;
    }

    pub fn set_status(&mut self, status: GameStatus) {
        self.status = status;
    }

    pub fn set_goals_collected(&mut self, collected: u32) {
        self.goals_collected = collected;
    }

    pub fn audio_emitters(&self) -> &[AudioEmitter3DDocument] {
        &self.audio_emitters
    }

    pub fn set_terrain(&mut self, terrain: Option<HeightfieldCollider>) {
        self.terrain = terrain;
    }

    pub fn terrain(&self) -> Option<&HeightfieldCollider> {
        self.terrain.as_ref()
    }

    pub fn set_waters(&mut self, waters: Vec<WaterVolumeRuntime>) {
        self.waters = waters;
    }

    pub fn waters(&self) -> &[WaterVolumeRuntime] {
        &self.waters
    }

    pub fn water_time_secs(&self) -> f32 {
        self.water_time_secs
    }

    pub fn attach_convex_hull(
        &mut self,
        id: Uuid,
        hull: ConvexHullCollider,
    ) -> Result<(), World3DError> {
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        let hx = ((hull.local_aabb.max[0] - hull.local_aabb.min[0]) * 0.5).max(0.05);
        let hy = ((hull.local_aabb.max[1] - hull.local_aabb.min[1]) * 0.5).max(0.05);
        let hz = ((hull.local_aabb.max[2] - hull.local_aabb.min[2]) * 0.5).max(0.05);
        body.half_extents = [hx, hy, hz];
        body.sync_aabb();
        body.recompute_mass_properties();
        self.convex_hulls.insert(id, hull);
        self.spatial.dirty = true;
        Ok(())
    }

    pub fn add_static_mesh(&mut self, id: Uuid, mesh: StaticTriangleMeshCollider) {
        self.static_meshes.push((id, mesh));
    }

    pub fn static_meshes(&self) -> &[(Uuid, StaticTriangleMeshCollider)] {
        &self.static_meshes
    }

    pub fn attach_compound(
        &mut self,
        id: Uuid,
        compound: CompoundCollider,
    ) -> Result<(), World3DError> {
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        let hx = ((compound.local_aabb.max[0] - compound.local_aabb.min[0]) * 0.5).max(0.05);
        let hy = ((compound.local_aabb.max[1] - compound.local_aabb.min[1]) * 0.5).max(0.05);
        let hz = ((compound.local_aabb.max[2] - compound.local_aabb.min[2]) * 0.5).max(0.05);
        body.half_extents = [hx, hy, hz];
        body.sync_aabb();
        body.recompute_mass_properties();
        self.compounds.insert(id, compound);
        self.spatial.dirty = true;
        Ok(())
    }

    pub fn add_joint(&mut self, joint: Joint3D) -> JointId {
        let id = joint.id;
        self.joints.push(joint);
        id
    }

    pub fn remove_joint(&mut self, id: JointId) {
        self.joints.retain(|j| j.id != id);
    }

    pub fn joints(&self) -> &[Joint3D] {
        &self.joints
    }

    pub fn joints_mut(&mut self) -> &mut [Joint3D] {
        &mut self.joints
    }

    pub fn light(&self) -> Option<Vec3> {
        self.light
    }

    pub fn character_facing(&self) -> Vec3 {
        self.facing
    }

    pub fn camera_view(&self) -> Option<CameraView3D> {
        self.camera
    }

    /// Inserts a body after verifying finite bounds and zero initial penetration.
    pub fn insert(&mut self, id: Uuid, mut body: Body3D) -> Result<(), World3DError> {
        if self.bodies.contains_key(&id) {
            return Err(World3DError::DuplicateBody(id));
        }
        if body
            .half_extents
            .iter()
            .any(|h| !h.is_finite() || *h <= 0.0)
            || !bounded(body.position)
            || !bounded(body.aabb.min)
            || !bounded(body.aabb.max)
        {
            return Err(World3DError::InvalidExtents);
        }
        body.sync_aabb();
        body.authored_position = body.position;
        body.authored = body.aabb;
        body.recompute_mass_properties();

        for (other_id, other) in &self.bodies {
            if body.active
                && other.active
                && (body.dynamic || other.dynamic)
                && body.collision_filter.interacts(other.collision_filter)
                && obb::bodies_overlap(&body, other)
            {
                return Err(World3DError::InitialOverlap(id, *other_id));
            }
        }
        self.bodies.insert(id, body);
        self.spatial.dirty = true;
        Ok(())
    }

    pub fn body(&self, id: Uuid) -> Option<Body3D> {
        self.bodies.get(&id).copied()
    }

    /// Returns exact 3D narrowphase overlap between bodies `a` and `b` (`Box`/OBB, `Capsule`, `Sphere`).
    pub fn bodies_overlap(&self, a: Uuid, b: Uuid) -> Option<bool> {
        self.bodies
            .get(&a)
            .zip(self.bodies.get(&b))
            .map(|(ba, bb)| obb::bodies_overlap(ba, bb))
    }

    pub fn bodies(&self) -> impl Iterator<Item = (Uuid, Body3D)> + '_ {
        self.bodies.iter().map(|(id, body)| (*id, *body))
    }

    /// Makes an existing dynamic body the character controller (`speed` in m/s).
    pub fn set_character(&mut self, id: Uuid, speed: f32) -> Result<(), World3DError> {
        if !speed.is_finite() || speed <= 0.0 || speed > MAX_SPEED {
            return Err(World3DError::InvalidSpeed);
        }
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        if !body.dynamic {
            return Err(World3DError::UnknownBody(id));
        }
        body.angular_locked = true;
        if body.material == Material3D::WOOD {
            body.material = Material3D::CHARACTER;
            body.friction = Material3D::CHARACTER.kinetic_friction;
            body.restitution = Material3D::CHARACTER.restitution;
        }
        if !body.explicit_mass {
            body.mass_kg = DEFAULT_CHARACTER_MASS_KG;
            body.explicit_mass = true;
        }
        body.recompute_mass_properties();
        self.character = Some(Character3D { id, speed });
        Ok(())
    }

    pub fn character_id(&self) -> Option<Uuid> {
        self.character.map(|character| character.id)
    }

    pub fn character_speed(&self) -> Option<f32> {
        self.character.map(|character| character.speed)
    }

    /// Removes a body directly without touching authored spawn lists (used for ragdoll despawn).
    pub fn remove_body_raw(&mut self, id: Uuid) -> Option<Body3D> {
        let removed = self.bodies.remove(&id);
        if removed.is_some() {
            self.spatial.invalidate();
        }
        removed
    }

    /// Sets a body's canonical pose and linear/angular velocity (e.g. ragdoll exit / reset).
    pub fn set_body_pose_and_velocity(
        &mut self,
        id: Uuid,
        position: [f32; 3],
        rotation: Quat,
        velocity: [f32; 3],
    ) -> Result<(), World3DError> {
        if !bounded(position)
            || !rotation.is_finite()
            || velocity
                .iter()
                .any(|v| !v.is_finite() || v.abs() > MAX_SPEED)
        {
            return Err(World3DError::InvalidSpeed);
        }
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        let rot = if rotation.length_squared() > 1e-12 {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        body.set_pose(Vec3::from(position), rot);
        body.velocity = velocity;
        body.angular_velocity = [0.0; 3];
        body.wake();
        self.spatial.invalidate();
        if self.character.is_some_and(|c| c.id == id) {
            self.vertical_velocity = velocity[1];
        }
        Ok(())
    }

    /// Sets the character's logical facing direction in the horizontal XZ plane.
    pub fn set_character_facing(&mut self, dir: Vec3) {
        let xz = Vec3::new(dir.x, 0.0, dir.z);
        if xz.is_finite() && xz.length_squared() > 1e-8 {
            self.facing = xz.normalize();
        }
    }

    pub fn is_grounded(&self) -> bool {
        self.grounded
    }

    pub fn vertical_velocity(&self) -> f32 {
        self.vertical_velocity
    }

    pub fn insert_trigger(&mut self, id: Uuid, trigger: Trigger3D) -> Result<(), World3DError> {
        if self.triggers.contains_key(&id) || self.bodies.contains_key(&id) {
            return Err(World3DError::DuplicateBody(id));
        }
        if trigger
            .aabb
            .min
            .iter()
            .chain(trigger.aabb.max.iter())
            .any(|value| !value.is_finite() || value.abs() > WORLD_BOUND)
        {
            return Err(World3DError::InvalidExtents);
        }
        self.triggers.insert(id, trigger);
        Ok(())
    }

    pub fn trigger(&self, id: Uuid) -> Option<Trigger3D> {
        self.triggers.get(&id).copied()
    }

    pub fn triggers(&self) -> impl Iterator<Item = (Uuid, Trigger3D)> + '_ {
        self.triggers.iter().map(|(id, trigger)| (*id, *trigger))
    }

    pub fn game_status(&self) -> GameStatus {
        self.status
    }

    pub fn hud(&self) -> GameHud3D {
        GameHud3D {
            status: self.status,
            goals_total: self
                .triggers
                .values()
                .filter(|trigger| trigger.kind == TriggerKind3D::Goal)
                .count() as u32,
            goals_collected: self.goals_collected,
            tick: self.tick,
        }
    }

    /// Restores authored body positions, rotations, and velocities, resets triggers and caches.
    pub fn restart_game(&mut self) -> Result<(), World3DError> {
        for spawned_id in self.spawned_ids.drain(..) {
            self.bodies.remove(&spawned_id);
        }
        self.spatial.invalidate();
        self.spawn_counter = 0;
        for body in self.bodies.values_mut() {
            body.set_pose(Vec3::from(body.authored_position), body.authored_rotation);
            body.authored = body.aabb;
            body.active = body.authored_active;
            body.velocity = [0.0; 3];
            body.angular_velocity = [0.0; 3];
            body.grounded = false;
            body.wake();
        }
        for mover in self.movers.values_mut() {
            mover.reset();
        }
        for trigger in self.triggers.values_mut() {
            trigger.active = true;
        }
        self.previous_overlaps.clear();
        self.events.clear();
        self.contact_events.clear();
        self.contact_cache.clear();
        self.vertical_velocity = 0.0;
        self.grounded = false;
        self.last_landing_impact_speed = 0.0;
        self.coyote_timer = 0.0;
        self.jump_buffer_timer = 0.0;
        self.facing = Vec3::new(0.0, 0.0, 1.0);
        self.status = GameStatus::Playing;
        self.goals_collected = 0;
        self.tick = 0;
        self.light = self.authored_light;
        self.scene_lights = self.authored_scene_lights.clone();
        self.atmosphere = self.authored_atmosphere;
        self.spatial.dirty = true;
        Ok(())
    }
}

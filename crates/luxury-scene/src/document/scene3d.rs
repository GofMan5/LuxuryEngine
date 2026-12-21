//! Scene 3D document schema (`schema 5..=8`) and structural validators.
use super::{
    PhysicsMaterialPreset, TriggerKind, Uuid, WORLD_BOUND, invalid, validate_air_density,
    validate_body_physics, validate_id, validate_name,
};
use serde::{Deserialize, Serialize};
use std::io;

pub const MAX_BODY_TAGS: usize = 8;
pub const MAX_TAG_BYTES: usize = 32;
pub const MAX_PATROL_WAYPOINTS: usize = 64;

/// Collision primitive shape for a 3D body (introduced in scene schema 7).
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColliderShape3D {
    #[default]
    Box,
    Capsule,
    Sphere,
}

pub fn default_identity_quat() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

pub fn default_unit_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

pub fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_identity_quat(q: &[f32; 4]) -> bool {
    *q == [0.0, 0.0, 0.0, 1.0]
}

fn is_unit_scale(s: &[f32; 3]) -> bool {
    *s == [1.0, 1.0, 1.0]
}

fn is_default_shape(shape: &ColliderShape3D) -> bool {
    *shape == ColliderShape3D::Box
}

/// Kinematic mover attached to a non-dynamic 3D body (scene schema 8).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mover3DDocument {
    Linear {
        delta: [f32; 3],
        speed: f32,
        #[serde(default = "default_true")]
        ping_pong: bool,
    },
    Patrol {
        waypoints: Vec<[f32; 3]>,
        speed: f32,
        #[serde(default = "default_true")]
        ping_pong: bool,
    },
    Rotate {
        axis: [f32; 3],
        angular_speed_deg: f32,
    },
}

/// Optional data-driven action invoked when a 3D trigger activates (scene schema 8).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TriggerActionDocument {
    ToggleBodyActive {
        target_body: Uuid,
    },
    TriggerMover {
        target_body: Uuid,
    },
    SpawnBody {
        template_body: Uuid,
        offset: [f32; 3],
    },
}

pub const MAX_SCENE_LIGHTS: usize = 64;
pub const MAX_AUDIO_EMITTERS: usize = 256;
pub const MAX_PARTICLE_EMITTERS: usize = 128;

fn default_spot_dir() -> [f32; 3] {
    [0.0, -1.0, 0.0]
}
fn default_inner_cone() -> f32 {
    20.0
}
fn default_outer_cone() -> f32 {
    35.0
}
fn default_one() -> f32 {
    1.0
}
fn default_sky_zenith() -> [f32; 3] {
    [0.11, 0.27, 0.62]
}
fn default_sky_horizon() -> [f32; 3] {
    [0.55, 0.71, 0.90]
}
fn default_sky_ground() -> [f32; 3] {
    [0.10, 0.11, 0.13]
}
fn default_fog_color() -> [f32; 3] {
    [0.52, 0.66, 0.84]
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum SceneLightKind3D {
    #[default]
    Point,
    Spot,
}

/// Explicit scene local light (scene schema 9).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct SceneLight3DDocument {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub kind: SceneLightKind3D,
    pub position: [f32; 3],
    #[serde(default = "default_spot_dir")]
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    #[serde(default = "default_inner_cone")]
    pub inner_cone_deg: f32,
    #[serde(default = "default_outer_cone")]
    pub outer_cone_deg: f32,
}

/// Procedural skybox colors and exponential height fog parameters (scene schema 9).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Atmosphere3DDocument {
    #[serde(default = "default_sky_zenith")]
    pub sky_zenith: [f32; 3],
    #[serde(default = "default_sky_horizon")]
    pub sky_horizon: [f32; 3],
    #[serde(default = "default_sky_ground")]
    pub sky_ground: [f32; 3],
    #[serde(default = "default_fog_color")]
    pub fog_color: [f32; 3],
    #[serde(default)]
    pub fog_density: f32,
    #[serde(default)]
    pub fog_start: f32,
    #[serde(default)]
    pub fog_height_falloff: f32,
}

impl Default for Atmosphere3DDocument {
    fn default() -> Self {
        Self {
            sky_zenith: default_sky_zenith(),
            sky_horizon: default_sky_horizon(),
            sky_ground: default_sky_ground(),
            fog_color: default_fog_color(),
            fog_density: 0.0,
            fog_start: 0.0,
            fog_height_falloff: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioBus3D {
    #[default]
    Sfx,
    AmbientMusic,
}

/// Authored spatial audio source referencing a `.wav` manifest asset (scene schema 9).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AudioEmitter3DDocument {
    pub id: Uuid,
    pub name: String,
    pub audio_asset: Uuid,
    pub center: [f32; 3],
    pub radius: f32,
    #[serde(default = "default_one")]
    pub volume: f32,
    #[serde(default)]
    pub bus: AudioBus3D,
    #[serde(default = "default_true")]
    pub looped: bool,
    #[serde(default = "default_true")]
    pub autoplay: bool,
}

/// Authored 3D GPU billboard particle emitter (scene schema 9).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ParticleEmitter3DDocument {
    pub id: Uuid,
    pub name: String,
    pub center: [f32; 3],
    pub rate: f32,
    pub lifetime: f32,
    pub speed: f32,
    pub spread: f32,
    pub size: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
    #[serde(default)]
    pub gravity: f32,
}

/// Authored 3D world (`scene3d`). Collision uses OBB/Capsule/Sphere math; a body
/// may bind an imported glTF asset while keeping collider truth in `Body3DDocument`.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Scene3D {
    pub bodies: Vec<Body3DDocument>,
    #[serde(default)]
    pub triggers: Vec<Trigger3DDocument>,
    pub character: Uuid,
    pub speed: f32,
    pub gravity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera3DDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<LightDocument>,
    /// Authored Point/Spot lights (scene schema 9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<SceneLight3DDocument>,
    /// Sky gradient and exponential height fog (scene schema 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atmosphere: Option<Atmosphere3DDocument>,
    /// Spatial audio emitters bound to `.wav` assets (scene schema 9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_emitters: Vec<AudioEmitter3DDocument>,
    /// 3D billboard particle emitters (scene schema 9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub particle_emitters: Vec<ParticleEmitter3DDocument>,
    /// Optional atmospheric air density in kg/m³ (`None` = Earth sea-level `1.225`, scene schema 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air_density: Option<f32>,
    /// Optional f64 world origin offset and recentering threshold (scene schema 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_origin: Option<super::WorldOrigin3DDocument>,
    /// Optional heightfield CDLOD terrain (scene schema 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<super::TerrainDocument>,
    /// Optional Gerstner water volumes (scene schema 11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waters: Vec<super::WaterVolumeDocument>,
}

/// Directional sun light in world space (scene schema 6).
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct LightDocument {
    pub direction: [f32; 3],
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Body3DDocument {
    pub id: Uuid,
    pub name: String,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<AssetBinding>,
    #[serde(
        default = "default_identity_quat",
        skip_serializing_if = "is_identity_quat"
    )]
    pub rotation_xyzw: [f32; 4],
    #[serde(default = "default_unit_scale", skip_serializing_if = "is_unit_scale")]
    pub scale: [f32; 3],
    #[serde(default, skip_serializing_if = "is_default_shape")]
    pub shape: ColliderShape3D,
    /// Whether this body starts active in simulation and raycasts (scene schema 8).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub active: bool,
    /// Gameplay filter tags (scene schema 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Optional kinematic mover (scene schema 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mover: Option<Mover3DDocument>,
    /// Optional SI physical surface material preset (scene schema 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<PhysicsMaterialPreset>,
    /// Optional explicit mass override in kilograms (scene schema 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f32>,
    /// Optional coefficient of restitution `[0.0, 1.0]` override (scene schema 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restitution: Option<f32>,
    /// Optional Coulomb friction `[static_mu, kinetic_mu]` override (scene schema 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<[f32; 2]>,
}

impl Body3DDocument {
    /// Creates an unrotated, unit-scale, active box body without optional metadata.
    pub fn box_body(
        id: Uuid,
        name: impl Into<String>,
        half_extents: [f32; 3],
        center: [f32; 3],
        dynamic: bool,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            half_extents,
            center,
            dynamic,
            asset: None,
            rotation_xyzw: default_identity_quat(),
            scale: default_unit_scale(),
            shape: ColliderShape3D::Box,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }
    }

    /// Returns true if any schema-7 transform/shape extension is non-default.
    pub fn uses_schema7_features(&self) -> bool {
        !is_identity_quat(&self.rotation_xyzw)
            || !is_unit_scale(&self.scale)
            || !is_default_shape(&self.shape)
    }

    /// Returns true if any schema-8 gameplay extension (`active`, `tags`, `mover`) is used.
    pub fn uses_schema8_features(&self) -> bool {
        !self.active || !self.tags.is_empty() || self.mover.is_some()
    }

    /// Returns true if any schema-10 SI physics property (`material`, `mass_kg`, `restitution`, `friction`) is set.
    pub fn uses_schema10_features(&self) -> bool {
        self.material.is_some()
            || self.mass_kg.is_some()
            || self.restitution.is_some()
            || self.friction.is_some()
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct AssetBinding {
    pub asset_id: Uuid,
    pub node: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Trigger3DDocument {
    pub id: Uuid,
    pub name: String,
    pub kind: TriggerKind,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    /// Gameplay tags on this trigger volume (scene schema 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Optional built-in trigger action (scene schema 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<TriggerActionDocument>,
}

impl Trigger3DDocument {
    pub fn uses_schema8_features(&self) -> bool {
        matches!(self.kind, TriggerKind::Interactive | TriggerKind::Zone)
            || !self.tags.is_empty()
            || self.action.is_some()
    }
}

/// Perspective camera for the 3D scene; mirrors the runtime `Camera3D`.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Camera3DDocument {
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

pub fn validate_extents(half_extents: [f32; 3]) -> io::Result<()> {
    if half_extents
        .iter()
        .any(|v| !v.is_finite() || !(1e-3..=1e6).contains(v))
    {
        return Err(invalid("scene3d half_extents must be finite in [1e-3,1e6]"));
    }
    Ok(())
}

pub fn validate_point(point: [f32; 3]) -> io::Result<()> {
    if point
        .iter()
        .any(|v| !v.is_finite() || v.abs() > WORLD_BOUND)
    {
        return Err(invalid("scene3d center must be finite within world bound"));
    }
    Ok(())
}

pub fn validate_body3d_rotation(rotation: [f32; 4]) -> io::Result<()> {
    if rotation.iter().any(|v| !v.is_finite()) {
        return Err(invalid("scene3d rotation_xyzw must be finite"));
    }
    let len = rotation
        .iter()
        .map(|v| f64::from(*v).powi(2))
        .sum::<f64>()
        .sqrt();
    if (len - 1.0).abs() > 1e-3 {
        return Err(invalid("scene3d rotation_xyzw must be unit length"));
    }
    Ok(())
}

pub fn validate_body3d_scale(scale: [f32; 3]) -> io::Result<()> {
    if scale
        .iter()
        .any(|v| !v.is_finite() || *v <= 0.0 || *v > 1e4)
    {
        return Err(invalid("scene3d scale must be finite in (0, 1e4]"));
    }
    Ok(())
}

pub fn validate_tags(tags: &[String]) -> io::Result<()> {
    if tags.len() > MAX_BODY_TAGS {
        return Err(invalid("scene3d tags must contain at most 8 tags"));
    }
    for tag in tags {
        if tag.trim().is_empty() || tag.len() > MAX_TAG_BYTES || tag.chars().any(char::is_control) {
            return Err(invalid("scene3d tag must be 1..32 non-control UTF-8 bytes"));
        }
    }
    Ok(())
}

pub fn validate_mover(mover: &Mover3DDocument) -> io::Result<()> {
    match mover {
        Mover3DDocument::Linear { delta, speed, .. } => {
            if delta.iter().any(|v| !v.is_finite() || v.abs() > 1e6)
                || delta.iter().map(|v| v * v).sum::<f32>() <= 1e-12
            {
                return Err(invalid(
                    "scene3d linear mover delta must be finite and non-zero",
                ));
            }
            if !speed.is_finite() || *speed <= 0.0 || *speed > 1e6 {
                return Err(invalid("scene3d mover speed must be finite in (0,1e6]"));
            }
        }
        Mover3DDocument::Patrol {
            waypoints, speed, ..
        } => {
            if !(2..=MAX_PATROL_WAYPOINTS).contains(&waypoints.len()) {
                return Err(invalid("scene3d patrol mover needs 2..=64 waypoints"));
            }
            for wp in waypoints {
                validate_point(*wp)?;
            }
            if !speed.is_finite() || *speed <= 0.0 || *speed > 1e6 {
                return Err(invalid("scene3d mover speed must be finite in (0,1e6]"));
            }
        }
        Mover3DDocument::Rotate {
            axis,
            angular_speed_deg,
        } => {
            if axis.iter().any(|v| !v.is_finite())
                || axis.iter().map(|v| v * v).sum::<f32>() <= 1e-12
            {
                return Err(invalid(
                    "scene3d rotate mover axis must be finite and non-zero",
                ));
            }
            if !angular_speed_deg.is_finite() || angular_speed_deg.abs() > 36_000.0 {
                return Err(invalid(
                    "scene3d rotate mover angular_speed_deg out of range",
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_light(light: &LightDocument) -> io::Result<()> {
    if light
        .direction
        .iter()
        .any(|value| !value.is_finite() || value.abs() > WORLD_BOUND)
    {
        return Err(invalid("scene3d light direction must be finite in ±1e9"));
    }
    if light
        .direction
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        <= 1e-12
    {
        return Err(invalid("scene3d light direction must be non-zero"));
    }
    Ok(())
}

impl Scene3D {
    pub fn uses_schema8_features(&self) -> bool {
        self.bodies
            .iter()
            .any(Body3DDocument::uses_schema8_features)
            || self
                .triggers
                .iter()
                .any(Trigger3DDocument::uses_schema8_features)
    }

    pub fn uses_schema9_features(&self) -> bool {
        !self.lights.is_empty()
            || self.atmosphere.is_some()
            || !self.audio_emitters.is_empty()
            || !self.particle_emitters.is_empty()
    }

    pub fn uses_schema10_features(&self) -> bool {
        self.air_density.is_some()
            || self
                .bodies
                .iter()
                .any(Body3DDocument::uses_schema10_features)
    }

    pub fn uses_schema11_features(&self) -> bool {
        self.world_origin.is_some() || self.terrain.is_some() || !self.waters.is_empty()
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.bodies.is_empty() || self.bodies.len() > 4096 {
            return Err(invalid("scene3d must contain 1..=4096 bodies"));
        }
        if self.triggers.len() > 4096 {
            return Err(invalid("scene3d must contain at most 4096 triggers"));
        }
        let mut ids = std::collections::HashSet::new();
        let mut body_ids = std::collections::HashSet::new();
        for body in &self.bodies {
            validate_id(body.id)?;
            validate_name(&body.name)?;
            if !ids.insert(body.id) {
                return Err(invalid("Duplicate UUID in scene3d"));
            }
            body_ids.insert(body.id);
            validate_extents(body.half_extents)?;
            validate_point(body.center)?;
            validate_body3d_rotation(body.rotation_xyzw)?;
            validate_body3d_scale(body.scale)?;
            validate_tags(&body.tags)?;
            validate_body_physics(body.mass_kg, body.restitution, body.friction)?;
            if let Some(mover) = &body.mover {
                if body.dynamic {
                    return Err(invalid(
                        "scene3d dynamic bodies cannot carry a kinematic mover",
                    ));
                }
                validate_mover(mover)?;
            }
        }
        for trigger in &self.triggers {
            validate_id(trigger.id)?;
            validate_name(&trigger.name)?;
            if !ids.insert(trigger.id) {
                return Err(invalid("Duplicate UUID in scene3d"));
            }
            validate_extents(trigger.half_extents)?;
            validate_point(trigger.center)?;
            validate_tags(&trigger.tags)?;
            if let Some(action) = &trigger.action {
                match action {
                    TriggerActionDocument::ToggleBodyActive { target_body }
                    | TriggerActionDocument::TriggerMover { target_body } => {
                        if !body_ids.contains(target_body) || *target_body == self.character {
                            return Err(invalid(
                                "scene3d trigger action references unknown/character body",
                            ));
                        }
                    }
                    TriggerActionDocument::SpawnBody {
                        template_body,
                        offset,
                    } => {
                        if !body_ids.contains(template_body) || *template_body == self.character {
                            return Err(invalid(
                                "scene3d spawn action references unknown/character body",
                            ));
                        }
                        if offset.iter().any(|v| !v.is_finite() || v.abs() > 1000.0) {
                            return Err(invalid(
                                "scene3d spawn action offset must be finite in [-1000,1000]",
                            ));
                        }
                    }
                }
            }
        }
        let character = self
            .bodies
            .iter()
            .find(|body| body.id == self.character)
            .ok_or_else(|| invalid("scene3d character references an unknown body UUID"))?;
        if !character.dynamic || !character.active {
            return Err(invalid("scene3d character must be an active dynamic body"));
        }
        if !self.speed.is_finite() || self.speed <= 0.0 || self.speed > 1e6 {
            return Err(invalid("scene3d speed must be finite in (0,1e6]"));
        }
        if !self.gravity.is_finite() || !(0.0..=1e6).contains(&self.gravity) {
            return Err(invalid("scene3d gravity must be finite in [0,1e6]"));
        }
        validate_air_density(self.air_density)?;
        if let Some(camera) = &self.camera {
            if !camera.fov_y.is_finite() || camera.fov_y <= 0.0 || camera.fov_y >= 179.0 {
                return Err(invalid("scene3d camera fov_y must be finite in (0,179)"));
            }
            if !camera.near.is_finite() || camera.near <= 0.0 || camera.near > 1e6 {
                return Err(invalid("scene3d camera near must be finite in (0,1e6]"));
            }
            if !camera.far.is_finite() || camera.far <= camera.near || camera.far > 1e9 {
                return Err(invalid("scene3d camera far must be finite in (near,1e9]"));
            }
            for vec in [camera.eye, camera.forward, camera.up] {
                if vec.iter().any(|v| !v.is_finite() || v.abs() > WORLD_BOUND) {
                    return Err(invalid(
                        "scene3d camera vectors must be finite within world bound",
                    ));
                }
            }
            let fwd_sq: f32 = camera.forward.iter().map(|v| v * v).sum();
            let up_sq: f32 = camera.up.iter().map(|v| v * v).sum();
            if fwd_sq == 0.0 || up_sq == 0.0 {
                return Err(invalid("scene3d camera forward and up must be non-zero"));
            }
            let fwd = [
                camera.forward[0] / fwd_sq.sqrt(),
                camera.forward[1] / fwd_sq.sqrt(),
                camera.forward[2] / fwd_sq.sqrt(),
            ];
            let up = [
                camera.up[0] / up_sq.sqrt(),
                camera.up[1] / up_sq.sqrt(),
                camera.up[2] / up_sq.sqrt(),
            ];
            let cross = [
                fwd[1] * up[2] - fwd[2] * up[1],
                fwd[2] * up[0] - fwd[0] * up[2],
                fwd[0] * up[1] - fwd[1] * up[0],
            ];
            let cross_sq: f32 = cross.iter().map(|v| v * v).sum();
            if cross_sq <= 1e-12 {
                return Err(invalid("scene3d camera forward and up cannot be parallel"));
            }
        }
        if let Some(light) = &self.light {
            validate_light(light)?;
        }
        validate_schema9(self, &mut ids)?;
        Ok(())
    }
}

fn validate_color3(c: [f32; 3], label: &'static str) -> io::Result<()> {
    if c.iter().any(|v| !v.is_finite() || *v < 0.0 || *v > 100.0) {
        return Err(invalid(label));
    }
    Ok(())
}

fn validate_schema9(scene: &Scene3D, ids: &mut std::collections::HashSet<Uuid>) -> io::Result<()> {
    if scene.lights.len() > MAX_SCENE_LIGHTS {
        return Err(invalid("scene3d exceeds MAX_SCENE_LIGHTS (64)"));
    }
    if scene.audio_emitters.len() > MAX_AUDIO_EMITTERS {
        return Err(invalid("scene3d exceeds MAX_AUDIO_EMITTERS (256)"));
    }
    if scene.particle_emitters.len() > MAX_PARTICLE_EMITTERS {
        return Err(invalid("scene3d exceeds MAX_PARTICLE_EMITTERS (128)"));
    }
    for lt in &scene.lights {
        validate_id(lt.id)?;
        validate_name(&lt.name)?;
        if !ids.insert(lt.id) {
            return Err(invalid("Duplicate UUID in scene3d"));
        }
        validate_point(lt.position)?;
        validate_color3(lt.color, "scene3d light color must be finite in [0,100]")?;
        if !lt.intensity.is_finite() || !(0.0..=1_000_000.0).contains(&lt.intensity) {
            return Err(invalid("scene3d light intensity out of range"));
        }
        if !lt.radius.is_finite() || !(1e-3..=1e6).contains(&lt.radius) {
            return Err(invalid("scene3d light radius must be in [1e-3,1e6]"));
        }
        if lt.kind == SceneLightKind3D::Spot {
            let dsq: f32 = lt.direction.iter().map(|v| v * v).sum();
            if lt.direction.iter().any(|v| !v.is_finite()) || dsq <= 1e-12 {
                return Err(invalid("scene3d spot light direction must be non-zero"));
            }
            if !lt.inner_cone_deg.is_finite()
                || !lt.outer_cone_deg.is_finite()
                || !(0.0..=89.0).contains(&lt.inner_cone_deg)
                || !(lt.inner_cone_deg..=89.5).contains(&lt.outer_cone_deg)
            {
                return Err(invalid("scene3d spot light cone angles invalid"));
            }
        }
    }
    if let Some(atmo) = &scene.atmosphere {
        for color in [
            atmo.sky_zenith,
            atmo.sky_horizon,
            atmo.sky_ground,
            atmo.fog_color,
        ] {
            validate_color3(color, "scene3d atmosphere color must be finite in [0,100]")?;
        }
        if !atmo.fog_density.is_finite()
            || !(0.0..=1.0).contains(&atmo.fog_density)
            || !atmo.fog_start.is_finite()
            || !(0.0..=100_000.0).contains(&atmo.fog_start)
            || !atmo.fog_height_falloff.is_finite()
            || !(0.0..=10.0).contains(&atmo.fog_height_falloff)
        {
            return Err(invalid("scene3d atmosphere fog parameters invalid"));
        }
    }
    for emitter in &scene.audio_emitters {
        validate_id(emitter.id)?;
        validate_name(&emitter.name)?;
        validate_id(emitter.audio_asset)?;
        if !ids.insert(emitter.id) {
            return Err(invalid("Duplicate UUID in scene3d"));
        }
        validate_point(emitter.center)?;
        if !emitter.radius.is_finite()
            || !(0.1..=1e5).contains(&emitter.radius)
            || !emitter.volume.is_finite()
            || !(0.0..=2.0).contains(&emitter.volume)
        {
            return Err(invalid("scene3d audio emitter radius or volume invalid"));
        }
    }
    for part in &scene.particle_emitters {
        validate_id(part.id)?;
        validate_name(&part.name)?;
        if !ids.insert(part.id) {
            return Err(invalid("Duplicate UUID in scene3d"));
        }
        validate_point(part.center)?;
        if !part.rate.is_finite()
            || !(0.0..=500.0).contains(&part.rate)
            || !part.lifetime.is_finite()
            || !(0.05..=30.0).contains(&part.lifetime)
            || !part.speed.is_finite()
            || !(0.0..=200.0).contains(&part.speed)
            || !part.spread.is_finite()
            || !(0.0..=10.0).contains(&part.spread)
            || !part.size.is_finite()
            || !(1e-3..=50.0).contains(&part.size)
            || !part.gravity.is_finite()
            || part.gravity.abs() > 200.0
        {
            return Err(invalid(
                "scene3d particle emitter numeric field out of range",
            ));
        }
        for c in part.color_start.iter().chain(part.color_end.iter()) {
            if !c.is_finite() || !(0.0..=100.0).contains(c) {
                return Err(invalid("scene3d particle color must be finite in [0,100]"));
            }
        }
    }
    if let Some(origin) = &scene.world_origin {
        super::validate_world_origin(origin)?;
    }
    if let Some(terrain) = &scene.terrain {
        super::validate_terrain(terrain, ids)?;
    }
    super::validate_waters(&scene.waters, ids)?;
    Ok(())
}

//! Versioned authoring documents, independent of ECS, filesystem and GPU state.
//! Public fields permit editing; call `validate` before consuming edited data.
//! Scene schema 1 remains readable; schema 2 adds optional authored gameplay; schema 3 adds
//! optional per-entity AABB colliders; schema 4 adds optional goal/hazard trigger volumes.
//! Writers emit the version carried by the document, so migration must set
//! `schema_version` explicitly.

mod physics3d;
mod scene3d;
mod world;
pub use physics3d::{PhysicsMaterialPreset, validate_air_density, validate_body_physics};
pub use scene3d::{
    AssetBinding, Atmosphere3DDocument, AudioBus3D, AudioEmitter3DDocument, Body3DDocument,
    Camera3DDocument, ColliderShape3D, LightDocument, MAX_AUDIO_EMITTERS, MAX_BODY_TAGS,
    MAX_PARTICLE_EMITTERS, MAX_PATROL_WAYPOINTS, MAX_SCENE_LIGHTS, MAX_TAG_BYTES, Mover3DDocument,
    ParticleEmitter3DDocument, Scene3D, SceneLight3DDocument, SceneLightKind3D, Trigger3DDocument,
    TriggerActionDocument, default_identity_quat, default_true, default_unit_scale,
    validate_body3d_rotation, validate_body3d_scale, validate_extents, validate_light,
    validate_mover, validate_point, validate_tags,
};
pub use world::{
    DEFAULT_ORIGIN_SHIFT_THRESHOLD_M, MAX_TERRAIN_GRID_DIM, MAX_TERRAIN_LAYERS, MAX_WATER_VOLUMES,
    TerrainDocument, TerrainLayerMaterial, WaterVolumeDocument, WorldOrigin3DDocument,
};
pub(crate) use world::{validate_terrain, validate_waters, validate_world_origin};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    io,
};
pub use uuid::Uuid;

pub const MAX_MANIFEST_BYTES: usize = 65_536;
pub const MAX_SCENE_BYTES: usize = 8 * 1024 * 1024;
/// Latest scene schema; earlier versions remain readable with feature gates.
pub const SCENE_SCHEMA_VERSION: u32 = 11;

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    pub schema_version: u32,
    pub project_id: Uuid,
    pub name: String,
    pub startup_scene: String,
    pub assets: Vec<AssetDefinition>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AssetDefinition {
    pub id: Uuid,
    pub path: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub schema_version: u32,
    pub id: Uuid,
    pub name: String,
    pub entities: Vec<Entity>,
    /// Authored gameplay wiring, introduced in scene schema 2.
    #[serde(default)]
    pub gameplay: Option<Gameplay>,
    /// Authored 3D world, introduced in scene schema 5. A document is either
    /// 2D (`entities`) or 3D (`scene3d`); mixing both is rejected so there is
    /// never a second physics truth in one file.
    #[serde(default)]
    pub scene3d: Option<Scene3D>,
}

/// Minimal authored gameplay wiring for the first playable slice. Not a general component map.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Gameplay {
    /// Entity controlled by the host movement input snapshot.
    pub player: Uuid,
    /// Local XY movement speed in meters per second.
    pub move_speed: f32,
    /// Speed multiplier while the sprint input is held. Defaults to `1.0`
    /// (no sprint), so documents authored before this field load unchanged.
    #[serde(default = "default_sprint_multiplier")]
    pub sprint_multiplier: f32,
    pub camera: GameplayCamera,
}

fn default_sprint_multiplier() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct GameplayCamera {
    /// Entity whose world translation is the camera center; may equal `player`.
    pub entity: Uuid,
    /// Vertical orthographic extent in meters.
    pub vertical_span: f32,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub id: Uuid,
    pub name: String,
    pub parent: Option<Uuid>,
    pub transform: Transform,
    pub sprite: Option<Sprite>,
    /// Optional axis-aligned collision box, introduced in scene schema 3.
    #[serde(default)]
    pub collider: Option<Collider>,
    /// Optional non-blocking gameplay trigger volume, introduced in scene schema 4.
    #[serde(default)]
    pub trigger: Option<Trigger>,
}

/// Local transform: meters, right-handed +Y up; quaternion is xyzw.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Sprite {
    pub texture: Uuid,
    pub size: [f32; 2],
    pub tint: [f32; 4],
}

/// Axis-aligned local collision box centered on the entity origin. World bounds are derived
/// conservatively from the transformed box, so rotation/scale can enlarge the AABB.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Collider {
    pub half_extents: [f32; 2],
}

/// Non-blocking gameplay trigger volume centered on the entity origin. Overlap uses the same
/// conservative transformed AABB as [`Collider`]; triggers never participate in collision
/// response.
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub half_extents: [f32; 2],
}

/// Trigger volume role. Goals are collected; hazards end the run; Interactive
/// and Zone triggers emit gameplay events / trigger actions (scene schema 8).
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    Goal,
    Hazard,
    Interactive,
    Zone,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn parse_bounded<T: DeserializeOwned>(bytes: &[u8], maximum: usize) -> io::Result<T> {
    if bytes.len() > maximum {
        return Err(invalid(format!("Document exceeds {maximum} bytes")));
    }
    // Deserialize directly: no Value intermediate that would hide duplicate fields.
    serde_json::from_slice(bytes)
        .map_err(|error| invalid(format!("Invalid document JSON: {error}")))
}

fn json_bounded(value: &impl Serialize, maximum: usize) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| invalid(error.to_string()))?;
    if bytes.len() > maximum {
        return Err(invalid(format!(
            "Serialized document exceeds {maximum} bytes"
        )));
    }
    Ok(bytes)
}

/// Shared authoring-name validation: 1..128 UTF-8 bytes, not whitespace-only,
/// and no Unicode control characters. Does not trim or normalize the input.
/// Returns InvalidData on a semantic violation.
pub fn validate_name(name: &str) -> io::Result<()> {
    if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(invalid(
            "Name must contain 1..128 UTF-8 bytes without control characters",
        ));
    }
    Ok(())
}

fn validate_id(id: Uuid) -> io::Result<()> {
    if id.is_nil() {
        return Err(invalid("Nil UUID is not allowed"));
    }
    Ok(())
}

/// World bound shared with the runtime so a document never passes what the
/// runtime would refuse at the first tick.
const WORLD_BOUND: f32 = 1e9;

/// Validates a portable project-relative path, with '/' between components.
/// This is lexical validation, NOT filesystem containment or symlink protection.
pub fn validate_relative_path(path: &str) -> io::Result<()> {
    if path.is_empty()
        || path.len() > 240
        || path
            .chars()
            .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
    {
        return Err(invalid(
            "Path must contain 1..240 UTF-8 bytes and no forbidden characters",
        ));
    }
    for component in path.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with(['.', ' '])
        {
            return Err(invalid(
                "Path has an empty, dot, traversal or trailing-dot/space component",
            ));
        }
        let stem = component
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(*prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
        if reserved {
            return Err(invalid("Reserved Windows device name in path"));
        }
    }
    Ok(())
}

impl Transform {
    /// Validates stored f32 authoring values without modifying them.
    /// Translation is finite and within +/-1e6 meters; scale is finite in
    /// (0, 1e4], including positive subnormals. Quaternion norm is computed in
    /// f64 and must be within 1e-3 of one. Returns InvalidData on violation.
    pub fn validate(&self) -> io::Result<()> {
        if self
            .translation
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
            || self
                .scale
                .iter()
                .any(|v| !v.is_finite() || *v <= 0.0 || *v > 1e4)
            || self.rotation.iter().any(|v| !v.is_finite())
        {
            return Err(invalid("Invalid transform numeric range"));
        }
        // f64 avoids overflow when checking arbitrary finite f32 quaternion values.
        let length = self
            .rotation
            .iter()
            .map(|v| f64::from(*v).powi(2))
            .sum::<f64>()
            .sqrt();
        if (length - 1.0).abs() > 1e-3 {
            return Err(invalid("Quaternion must have unit length within 1e-3"));
        }
        Ok(())
    }
}

impl ProjectManifest {
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        let document: Self = parse_bounded(bytes, MAX_MANIFEST_BYTES)?;
        document.validate()?;
        Ok(document)
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.schema_version > 1 {
            return Err(invalid(format!(
                "Unsupported project schema_version: future version {} exceeds max supported 1",
                self.schema_version
            )));
        }
        if self.schema_version != 1 {
            return Err(invalid("Unsupported project schema_version"));
        }
        validate_id(self.project_id)?;
        validate_name(&self.name)?;
        validate_relative_path(&self.startup_scene)?;
        if self.assets.len() > 256 {
            return Err(invalid("Project exceeds 256 assets"));
        }
        let mut ids = HashSet::new();
        for asset in &self.assets {
            validate_id(asset.id)?;
            if !ids.insert(asset.id) {
                return Err(invalid("Duplicate asset UUID"));
            }
            validate_relative_path(&asset.path)?;
        }
        Ok(())
    }

    pub fn to_json(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        json_bounded(self, MAX_MANIFEST_BYTES)
    }
}

impl Scene {
    pub fn parse(bytes: &[u8], manifest: &ProjectManifest) -> io::Result<Self> {
        let document: Self = parse_bounded(bytes, MAX_SCENE_BYTES)?;
        document.validate(manifest)?;
        Ok(document)
    }

    pub fn validate(&self, manifest: &ProjectManifest) -> io::Result<()> {
        manifest.validate()?;
        if self.schema_version > SCENE_SCHEMA_VERSION {
            return Err(invalid(format!(
                "Unsupported scene schema_version: future version {} exceeds max supported {SCENE_SCHEMA_VERSION}",
                self.schema_version
            )));
        }
        if !matches!(self.schema_version, 1..=SCENE_SCHEMA_VERSION) {
            return Err(invalid("Unsupported scene schema_version"));
        }
        if self.schema_version < 2 && self.gameplay.is_some() {
            return Err(invalid("gameplay requires scene schema_version 2"));
        }
        if self.schema_version < 3 && self.entities.iter().any(|entity| entity.collider.is_some()) {
            return Err(invalid("collider requires scene schema_version 3"));
        }
        if self.schema_version < 4 && self.entities.iter().any(|entity| entity.trigger.is_some()) {
            return Err(invalid("trigger requires scene schema_version 4"));
        }
        if self.schema_version < 5 && self.scene3d.is_some() {
            return Err(invalid("scene3d requires scene schema_version 5"));
        }
        if self.schema_version < 6
            && self
                .scene3d
                .as_ref()
                .is_some_and(|s| s.bodies.iter().any(|b| b.asset.is_some()) || s.light.is_some())
        {
            return Err(invalid(
                "scene3d body asset or light requires scene schema_version 6",
            ));
        }
        if self.schema_version < 7
            && self
                .scene3d
                .as_ref()
                .is_some_and(|s| s.bodies.iter().any(Body3DDocument::uses_schema7_features))
        {
            return Err(invalid(
                "scene3d body rotation, scale or shape requires scene schema_version 7",
            ));
        }
        if self.schema_version < 8
            && self
                .scene3d
                .as_ref()
                .is_some_and(Scene3D::uses_schema8_features)
        {
            return Err(invalid(
                "scene3d tags, active state, movers or interactive/zone triggers require scene schema_version 8",
            ));
        }
        if self.schema_version < 9
            && self
                .scene3d
                .as_ref()
                .is_some_and(Scene3D::uses_schema9_features)
        {
            return Err(invalid(
                "scene3d local lights, atmosphere, audio_emitters or particle_emitters require scene schema_version 9",
            ));
        }
        if self.schema_version < 10
            && self
                .scene3d
                .as_ref()
                .is_some_and(Scene3D::uses_schema10_features)
        {
            return Err(invalid(
                "scene3d material, mass_kg, restitution, friction or air_density require scene schema_version 10",
            ));
        }
        if self.schema_version < 11
            && self
                .scene3d
                .as_ref()
                .is_some_and(Scene3D::uses_schema11_features)
        {
            return Err(invalid(
                "scene3d world_origin, terrain or waters require scene schema_version 11",
            ));
        }
        if let Some(scene3d) = &self.scene3d {
            if !self.entities.is_empty() || self.gameplay.is_some() {
                return Err(invalid(
                    "scene3d cannot be mixed with 2D entities or gameplay in one document",
                ));
            }
            scene3d.validate()?;
            // A binding names a manifest asset that is a glTF file: anything
            // else would draw nothing while the box keeps colliding.
            let assets: HashMap<Uuid, &str> = manifest
                .assets
                .iter()
                .map(|asset| (asset.id, asset.path.as_str()))
                .collect();
            for body in scene3d.bodies.iter().filter_map(|b| b.asset.as_ref()) {
                match assets.get(&body.asset_id) {
                    None => {
                        return Err(invalid(
                            "scene3d body asset_id is not declared in the project manifest",
                        ));
                    }
                    Some(path)
                        if !path
                            .rsplit('.')
                            .next()
                            .is_some_and(|e| e.eq_ignore_ascii_case("gltf")) =>
                    {
                        return Err(invalid(
                            "scene3d body asset must be a .gltf mesh asset (textures are not drawable bodies)",
                        ));
                    }
                    Some(_) => {}
                }
            }
            for emitter in &scene3d.audio_emitters {
                match assets.get(&emitter.audio_asset) {
                    None => {
                        return Err(invalid(
                            "scene3d audio_emitter asset_id is not declared in the project manifest",
                        ));
                    }
                    Some(path)
                        if !path
                            .rsplit('.')
                            .next()
                            .is_some_and(|e| e.eq_ignore_ascii_case("wav")) =>
                    {
                        return Err(invalid("scene3d audio_emitter asset must be a .wav file"));
                    }
                    Some(_) => {}
                }
            }
        }
        validate_id(self.id)?;
        validate_name(&self.name)?;
        if self.entities.len() > 4096 {
            return Err(invalid("Scene exceeds 4096 entities"));
        }
        let assets: HashSet<_> = manifest.assets.iter().map(|asset| asset.id).collect();
        let mut ids = HashMap::new();
        for (index, entity) in self.entities.iter().enumerate() {
            validate_id(entity.id)?;
            validate_name(&entity.name)?;
            if ids.insert(entity.id, index).is_some() {
                return Err(invalid("Duplicate entity UUID"));
            }
            entity.transform.validate()?;
            if let Some(collider) = &entity.collider
                && collider
                    .half_extents
                    .iter()
                    .any(|v| !v.is_finite() || !(1e-3..=1e6).contains(v))
            {
                return Err(invalid(
                    "Collider half_extents must be finite in [1e-3,1e6]",
                ));
            }
            if let Some(trigger) = &entity.trigger {
                if !matches!(trigger.kind, TriggerKind::Goal | TriggerKind::Hazard) {
                    return Err(invalid("2D entities only support goal and hazard triggers"));
                }
                if trigger
                    .half_extents
                    .iter()
                    .any(|v| !v.is_finite() || !(1e-3..=1e6).contains(v))
                {
                    return Err(invalid("Trigger half_extents must be finite in [1e-3,1e6]"));
                }
            }
            if let Some(sprite) = &entity.sprite {
                if !assets.contains(&sprite.texture) {
                    return Err(invalid("Sprite references an unknown asset UUID"));
                }
                if sprite
                    .size
                    .iter()
                    .any(|v| !v.is_finite() || *v <= 0.0 || *v > 1e4)
                    || sprite
                        .tint
                        .iter()
                        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                {
                    return Err(invalid("Invalid sprite size or tint"));
                }
            }
        }
        let parents: Vec<Option<usize>> = self
            .entities
            .iter()
            .map(|entity| {
                entity
                    .parent
                    .map(|parent| {
                        ids.get(&parent)
                            .copied()
                            .ok_or_else(|| invalid("Unknown parent UUID"))
                    })
                    .transpose()
            })
            .collect::<io::Result<_>>()?;
        // Iterative three-color walk is O(n), including deep chains; no stack recursion.
        let mut colors = vec![0u8; parents.len()];
        for start in 0..parents.len() {
            if colors[start] != 0 {
                continue;
            }
            let mut chain = Vec::new();
            let mut current = Some(start);
            while let Some(index) = current {
                if colors[index] == 1 {
                    return Err(invalid("Parent cycle (including self-parent)"));
                }
                if colors[index] == 2 {
                    break;
                }
                colors[index] = 1;
                chain.push(index);
                current = parents[index];
            }
            for index in chain {
                colors[index] = 2;
            }
        }
        if let Some(gameplay) = &self.gameplay {
            if !ids.contains_key(&gameplay.player) {
                return Err(invalid("Gameplay player references an unknown entity UUID"));
            }
            if !ids.contains_key(&gameplay.camera.entity) {
                return Err(invalid("Gameplay camera references an unknown entity UUID"));
            }
            if !gameplay.move_speed.is_finite()
                || gameplay.move_speed <= 0.0
                || gameplay.move_speed > 1e6
            {
                return Err(invalid("Gameplay move_speed must be finite in (0,1e6]"));
            }
            if !gameplay.sprint_multiplier.is_finite()
                || !(1.0..=10.0).contains(&gameplay.sprint_multiplier)
            {
                return Err(invalid(
                    "Gameplay sprint_multiplier must be finite in [1,10]",
                ));
            }
            if !gameplay.camera.vertical_span.is_finite()
                || !(0.1..=1000.0).contains(&gameplay.camera.vertical_span)
            {
                return Err(invalid(
                    "Gameplay camera vertical_span must be finite in [0.1,1000]",
                ));
            }
        }
        let any_trigger = self.entities.iter().any(|entity| entity.trigger.is_some());
        if any_trigger {
            let gameplay = self
                .gameplay
                .as_ref()
                .ok_or_else(|| invalid("trigger requires authored gameplay"))?;
            let player = self
                .entities
                .iter()
                .find(|entity| entity.id == gameplay.player)
                .ok_or_else(|| invalid("Gameplay player references an unknown entity UUID"))?;
            if player.trigger.is_some() {
                return Err(invalid("Gameplay player cannot carry a trigger"));
            }
            if player.collider.is_none() {
                return Err(invalid("trigger requires a player collider"));
            }
        }
        Ok(())
    }

    pub fn to_json(&self, manifest: &ProjectManifest) -> io::Result<Vec<u8>> {
        self.validate(manifest)?;
        json_bounded(self, MAX_SCENE_BYTES)
    }
}

#[cfg(test)]
mod tests;

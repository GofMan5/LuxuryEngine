use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HostInfoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SceneListArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    /// Absent = all, null = roots, Id = direct children. The custom
    /// deserializer preserves the absent-vs-null distinction.
    #[serde(default, deserialize_with = "deserialize_nullable_id")]
    pub(crate) parent_id: Option<Option<String>>,
    #[serde(default)]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) limit: Option<u64>,
}

/// A wire shape that is an object on the wire — a binding, a light, a
/// camera — must arrive as a JSON object. serde's derived struct
/// deserializer would also accept a *sequence* (`["id", 0]`) as a struct,
/// which the contract's JSON schema forbids; this closes that gap so a
/// bare array is a `VALIDATION_ERROR` instead of a silently valid shape.
fn object_only<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if !value.is_object() {
        return Err(serde::de::Error::custom(
            "expected an object, not an array or a scalar",
        ));
    }
    T::deserialize(value).map_err(serde::de::Error::custom)
}

/// A field that is "absent — keep, JSON null — clear, object — set":
/// `#[serde(default)]` yields `None` when the key is missing, and this
/// maps an explicit `null` to `Some(None)` and an object to `Some(Some(v))`.
/// `Option::<Option<T>>::deserialize` cannot do this: it turns `null` into
/// `None` and loses the distinction. The value must be an object (see
/// `object_only`).
fn deserialize_nullable<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    match Option::<Value>::deserialize(deserializer)? {
        // JSON null — clear.
        None => Ok(Some(None)),
        Some(value) => object_only(value)
            .map_err(<D::Error as serde::de::Error>::custom)
            .map(|inner| Some(Some(inner))),
    }
}

fn deserialize_nullable_id<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_nullable(deserializer)
}

/// Like [`deserialize_nullable`], but accepts non-object values (scalars, enums, arrays).
fn deserialize_nullable_value<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Some(Option::<T>::deserialize(deserializer)?))
}

/// An optional object field (absent or null — `None`); a sequence is not
/// an object.
fn deserialize_option_object<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(value) => object_only(value)
            .map_err(<D::Error as serde::de::Error>::custom)
            .map(Some),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntityGetArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) entity_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scene3DListArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) kind: Scene3DKindWire,
    #[serde(default)]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) limit: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scene3DKindWire {
    Bodies,
    Triggers,
    Summary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetsListArgs {
    pub(crate) session_id: String,
    #[serde(default)]
    pub(crate) kind: Option<AssetKindWire>,
    #[serde(default)]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) limit: Option<u64>,
}

/// Kinds this host catalogues; the contract's other kinds are refused by
/// the closed enum rather than silently accepted.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AssetKindWire {
    Texture,
    Mesh,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiagnosticsStartArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) expected_revision: String,
    pub(crate) request_key: String,
    pub(crate) checks: Vec<DiagnosticCheckWire>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DiagnosticCheckWire {
    SceneIntegrity,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JobsGetArgs {
    pub(crate) session_id: String,
    pub(crate) job_id: String,
    #[serde(default)]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JobsCancelArgs {
    pub(crate) session_id: String,
    pub(crate) job_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SceneAuditArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerrainSampleHeightArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) x: f32,
    pub(crate) z: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlaytestAuditArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) waypoints: Vec<[f32; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApplyArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) expected_revision: String,
    pub(crate) request_key: String,
    pub(crate) operations: Vec<WireOperation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UndoArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) expected_revision: String,
    pub(crate) request_key: String,
    pub(crate) undo_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveArgs {
    pub(crate) session_id: String,
    pub(crate) scene_id: String,
    pub(crate) expected_revision: String,
    pub(crate) request_key: String,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireColliderShape3D {
    Box,
    Capsule,
    Sphere,
}

impl From<WireColliderShape3D> for luxury_scene::ColliderShape3D {
    fn from(shape: WireColliderShape3D) -> Self {
        match shape {
            WireColliderShape3D::Box => Self::Box,
            WireColliderShape3D::Capsule => Self::Capsule,
            WireColliderShape3D::Sphere => Self::Sphere,
        }
    }
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WirePhysicsMaterialPreset {
    Concrete,
    Wood,
    Steel,
    Rubber,
    Ice,
    Soil,
    Character,
}

impl From<WirePhysicsMaterialPreset> for luxury_scene::PhysicsMaterialPreset {
    fn from(p: WirePhysicsMaterialPreset) -> Self {
        match p {
            WirePhysicsMaterialPreset::Concrete => Self::Concrete,
            WirePhysicsMaterialPreset::Wood => Self::Wood,
            WirePhysicsMaterialPreset::Steel => Self::Steel,
            WirePhysicsMaterialPreset::Rubber => Self::Rubber,
            WirePhysicsMaterialPreset::Ice => Self::Ice,
            WirePhysicsMaterialPreset::Soil => Self::Soil,
            WirePhysicsMaterialPreset::Character => Self::Character,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WireOperation {
    Create {
        entity: WireEntityInput,
    },
    Rename {
        entity_id: String,
        name: String,
    },
    SetTransform {
        entity_id: String,
        local_transform: WireTransformInput,
    },
    Delete {
        entity_id: String,
    },
    CreateBody3d {
        body: WireBody3DInput,
    },
    SetBody3d {
        body_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        half_extents: Option<[f32; 3]>,
        #[serde(default)]
        center: Option<[f32; 3]>,
        #[serde(default)]
        dynamic: Option<bool>,
        /// Absent keeps the mesh binding, JSON null unbinds, an object binds.
        #[serde(default, deserialize_with = "deserialize_nullable")]
        asset: Option<Option<WireAssetBinding>>,
        #[serde(default)]
        rotation_xyzw: Option<[f32; 4]>,
        #[serde(default)]
        scale: Option<[f32; 3]>,
        #[serde(default)]
        shape: Option<WireColliderShape3D>,
        #[serde(default)]
        active: Option<bool>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        /// Absent keeps the mover, JSON null clears it, an object sets it (schema 8).
        #[serde(default, deserialize_with = "deserialize_nullable")]
        mover: Option<Option<WireMover3D>>,
        #[serde(default, deserialize_with = "deserialize_nullable_value")]
        material: Option<Option<WirePhysicsMaterialPreset>>,
        #[serde(default, deserialize_with = "deserialize_nullable_value")]
        mass_kg: Option<Option<f32>>,
        #[serde(default, deserialize_with = "deserialize_nullable_value")]
        restitution: Option<Option<f32>>,
        #[serde(default, deserialize_with = "deserialize_nullable_value")]
        friction: Option<Option<[f32; 2]>>,
    },
    DeleteBody3d {
        body_id: String,
    },
    CreateTrigger3d {
        trigger: WireTrigger3DInput,
    },
    SetTrigger3d {
        trigger_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        kind: Option<WireTriggerKind>,
        #[serde(default)]
        half_extents: Option<[f32; 3]>,
        #[serde(default)]
        center: Option<[f32; 3]>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        /// Absent keeps the action, JSON null clears it, an object sets it (schema 8).
        #[serde(default, deserialize_with = "deserialize_nullable")]
        action: Option<Option<WireTriggerAction>>,
    },
    DeleteTrigger3d {
        trigger_id: String,
    },
    SetScene3d {
        #[serde(default)]
        character: Option<String>,
        #[serde(default)]
        speed: Option<f32>,
        #[serde(default)]
        gravity: Option<f32>,
        /// Absent keeps the camera, JSON null clears it, an object sets it.
        #[serde(default, deserialize_with = "deserialize_nullable")]
        camera: Option<Option<WireCamera3DInput>>,
        /// Absent keeps the light, JSON null clears it, an object sets it
        /// (scene schema 6).
        #[serde(default, deserialize_with = "deserialize_nullable")]
        light: Option<Option<WireLightInput>>,
        #[serde(default, deserialize_with = "deserialize_nullable_value")]
        air_density: Option<Option<f32>>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireBody3DInput {
    pub(crate) body_id: String,
    pub(crate) name: String,
    pub(crate) half_extents: [f32; 3],
    pub(crate) center: [f32; 3],
    pub(crate) dynamic: bool,
    /// Optional mesh binding; the gateway validates the asset id against the
    /// manifest exactly as a document would.
    #[serde(default, deserialize_with = "deserialize_option_object")]
    pub(crate) asset: Option<WireAssetBinding>,
    #[serde(default = "luxury_scene::default_identity_quat")]
    pub(crate) rotation_xyzw: [f32; 4],
    #[serde(default = "luxury_scene::default_unit_scale")]
    pub(crate) scale: [f32; 3],
    #[serde(default)]
    pub(crate) shape: Option<WireColliderShape3D>,
    #[serde(default = "luxury_scene::default_true")]
    pub(crate) active: bool,
    #[serde(default)]
    pub(crate) tags: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_option_object")]
    pub(crate) mover: Option<WireMover3D>,
    #[serde(default)]
    pub(crate) material: Option<WirePhysicsMaterialPreset>,
    #[serde(default)]
    pub(crate) mass_kg: Option<f32>,
    #[serde(default)]
    pub(crate) restitution: Option<f32>,
    #[serde(default)]
    pub(crate) friction: Option<[f32; 2]>,
}

/// Wire form of a body's mesh binding.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireAssetBinding {
    pub(crate) asset_id: String,
    pub(crate) node: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireTrigger3DInput {
    pub(crate) trigger_id: String,
    pub(crate) name: String,
    pub(crate) kind: WireTriggerKind,
    pub(crate) half_extents: [f32; 3],
    pub(crate) center: [f32; 3],
    #[serde(default)]
    pub(crate) tags: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_option_object")]
    pub(crate) action: Option<WireTriggerAction>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum WireTriggerKind {
    Goal,
    Hazard,
    Interactive,
    Zone,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WireMover3D {
    Linear {
        delta: [f32; 3],
        speed: f32,
        #[serde(default = "luxury_scene::default_true")]
        ping_pong: bool,
    },
    Patrol {
        waypoints: Vec<[f32; 3]>,
        speed: f32,
        #[serde(default = "luxury_scene::default_true")]
        ping_pong: bool,
    },
    Rotate {
        axis: [f32; 3],
        angular_speed_deg: f32,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WireTriggerAction {
    ToggleBodyActive {
        target_body: String,
    },
    TriggerMover {
        target_body: String,
    },
    SpawnBody {
        template_body: String,
        offset: [f32; 3],
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireCamera3DInput {
    pub(crate) fov_y: f32,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) eye: [f32; 3],
    pub(crate) forward: [f32; 3],
    pub(crate) up: [f32; 3],
}

/// Wire form of the scene's directional light.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireLightInput {
    pub(crate) direction: [f32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireEntityInput {
    pub(crate) entity_id: String,
    /// Required by the contract; JSON null selects a root entity.
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    pub(crate) parent_id: Option<String>,
    pub(crate) name: String,
    pub(crate) local_transform: WireTransformInput,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireTransformInput {
    pub(crate) translation: [f64; 3],
    pub(crate) rotation_xyzw: [f64; 4],
    pub(crate) scale: [f64; 3],
}

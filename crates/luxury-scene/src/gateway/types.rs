use crate::{
    AssetBinding, Camera3DDocument, ColliderShape3D, Entity, LoadedProject, Mover3DDocument,
    PhysicsMaterialPreset, Scene3D, Transform, TriggerActionDocument, TriggerKind, Uuid,
    capability::SaveError,
};
use serde::Serialize;
use std::io;

/// Who issued a command. GUI is the trusted human path; MCP is grant-checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Actor {
    Gui,
    Mcp,
}

/// Host-issued capability. Never derived from tool text or project contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Grant {
    SceneWrite,
    SceneDelete,
    ProjectSave,
}

/// Allowlisted create payload. `sprite`/asset paths are deliberately absent:
/// project text must never become a write instruction.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EntityInput {
    pub entity_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub local_transform: Transform,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Operation {
    Create(EntityInput),
    Rename {
        entity_id: Uuid,
        name: String,
    },
    SetTransform {
        entity_id: Uuid,
        local_transform: Transform,
    },
    Delete {
        entity_id: Uuid,
    },
    Reparent {
        entity_id: Uuid,
        parent_id: Option<Uuid>,
    },
    /// Schema 5 `scene3d` authoring. A 2D document has no `scene3d`; the
    /// first 3D create on such a document is `Validation` unless the caller
    /// first sets the 3D block with `SetScene3D` (which needs a character).
    CreateBody3D(Body3DInput),
    /// Partial update; `None` leaves the field untouched. `dynamic` cannot
    /// be cleared on the character body (the scene validator refuses it).
    /// `asset` is like `SetScene3D::camera`: absent — keep, `Some(None)` —
    /// unbind, `Some(Some)` — bind to a mesh (scene schema 6; a schema-5
    /// document that gains a binding is written at 6).
    SetBody3D {
        body_id: Uuid,
        name: Option<String>,
        half_extents: Option<[f32; 3]>,
        center: Option<[f32; 3]>,
        dynamic: Option<bool>,
        asset: Option<Option<AssetBinding>>,
        rotation_xyzw: Option<[f32; 4]>,
        scale: Option<[f32; 3]>,
        shape: Option<ColliderShape3D>,
        active: Option<bool>,
        tags: Option<Vec<String>>,
        mover: Option<Option<Mover3DDocument>>,
        material: Option<Option<PhysicsMaterialPreset>>,
        mass_kg: Option<Option<f32>>,
        restitution: Option<Option<f32>>,
        friction: Option<Option<[f32; 2]>>,
    },
    DeleteBody3D {
        body_id: Uuid,
    },
    CreateTrigger3D(Trigger3DInput),
    SetTrigger3D {
        trigger_id: Uuid,
        name: Option<String>,
        kind: Option<TriggerKind>,
        half_extents: Option<[f32; 3]>,
        center: Option<[f32; 3]>,
        tags: Option<Vec<String>>,
        action: Option<Option<TriggerActionDocument>>,
    },
    DeleteTrigger3D {
        trigger_id: Uuid,
    },
    /// Partial update of the scalar 3D block. `None` leaves a field as is;
    /// `camera: Some(None)` clears the authored camera. All constraints of
    /// `Scene3D::validate` hold after the batch (character must be dynamic
    /// and exist, speed/gravity bounded, camera well-formed).
    SetScene3D {
        character: Option<Uuid>,
        speed: Option<f32>,
        gravity: Option<f32>,
        camera: Option<Option<Camera3DInput>>,
        /// Like `camera`: absent — keep, `Some(None)` — remove, `Some(Some)`
        /// — set the directional light (scene schema 6).
        light: Option<Option<LightInput>>,
        /// Atmospheric air density in kg/m³ (schema 10: `Some(None)` resets to 1.225).
        air_density: Option<Option<f32>>,
    },
    /// Replace or clear (`None`) the scene3d heightfield terrain document (schema 11).
    SetTerrain3D(Option<Box<crate::TerrainDocument>>),
}

/// Allowlisted directional-light payload; mirrors `LightDocument`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LightInput {
    pub direction: [f32; 3],
}

/// Every body binding names an imported asset and a node whose subtree has
/// geometry. The document validator already requires the asset to be a
/// declared `.gltf`; a document that has not loaded its models yet (the
/// validator is called without them) relies on the gateway for the node.
///
/// Allowlisted 3D body create payload; mirrors `Body3DDocument`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Body3DInput {
    pub body_id: Uuid,
    pub name: String,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    pub dynamic: bool,
    /// Optional mesh binding (scene schema 6); validated like the document's.
    pub asset: Option<AssetBinding>,
    /// Orientation quaternion `[x, y, z, w]` (scene schema 7).
    #[serde(default = "crate::default_identity_quat")]
    pub rotation_xyzw: [f32; 4],
    /// Scale `[x, y, z]` (scene schema 7).
    #[serde(default = "crate::default_unit_scale")]
    pub scale: [f32; 3],
    /// Collider primitive shape (scene schema 7).
    #[serde(default)]
    pub shape: ColliderShape3D,
    /// Active state (scene schema 8).
    #[serde(default = "crate::default_true")]
    pub active: bool,
    /// Gameplay filter tags (scene schema 8).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional kinematic mover (scene schema 8).
    #[serde(default)]
    pub mover: Option<Mover3DDocument>,
    /// Optional SI physical surface material preset (scene schema 10).
    #[serde(default)]
    pub material: Option<PhysicsMaterialPreset>,
    /// Optional explicit mass override in kilograms (scene schema 10).
    #[serde(default)]
    pub mass_kg: Option<f32>,
    /// Optional coefficient of restitution `[0.0, 1.0]` (scene schema 10).
    #[serde(default)]
    pub restitution: Option<f32>,
    /// Optional Coulomb friction `[static_mu, kinetic_mu]` (scene schema 10).
    #[serde(default)]
    pub friction: Option<[f32; 2]>,
}

/// Allowlisted 3D trigger create payload; mirrors `Trigger3DDocument`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Trigger3DInput {
    pub trigger_id: Uuid,
    pub name: String,
    pub kind: TriggerKind,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub action: Option<TriggerActionDocument>,
}

/// Allowlisted authored camera payload; mirrors `Camera3DDocument`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Camera3DInput {
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}
impl From<&Camera3DInput> for Camera3DDocument {
    fn from(input: &Camera3DInput) -> Self {
        Self {
            fov_y: input.fov_y,
            near: input.near,
            far: input.far,
            eye: input.eye,
            forward: input.forward,
            up: input.up,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayError {
    Validation,
    NotFound,
    NoChange,
    RevisionConflict,
    RevisionExhausted,
    PlayActive,
    PermissionDenied,
    UndoNotAllowed,
    UndoExpired,
    IdempotencyConflict,
    IdempotencyCapacity,
    RequestInprogress,
    /// The caller observed cancellation after admission and before the commit.
    /// Nothing changed and the request key was not consumed.
    Cancelled,
    ResourceLimit,
    FileConflict,
    /// The new live scene was installed, but the directory flush did not succeed.
    /// The request key is consumed; replay returns the same outcome without I/O.
    SaveDurabilityUnconfirmed,
    Unsupported,
    Io,
}
impl GatewayError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Validation => "VALIDATION_ERROR",
            Self::NotFound => "NOT_FOUND",
            Self::NoChange => "NO_CHANGE",
            Self::RevisionConflict => "REVISION_CONFLICT",
            Self::RevisionExhausted => "REVISION_EXHAUSTED",
            Self::PlayActive => "PLAY_ACTIVE",
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::UndoNotAllowed => "UNDO_NOT_ALLOWED",
            Self::UndoExpired => "UNDO_EXPIRED",
            Self::IdempotencyConflict => "IDEMPOTENCY_CONFLICT",
            Self::IdempotencyCapacity => "IDEMPOTENCY_CAPACITY",
            Self::RequestInprogress => "REQUEST_IN_PROGRESS",
            Self::Cancelled => "CANCELLED",
            Self::ResourceLimit => "RESOURCE_LIMIT",
            Self::FileConflict => "FILE_CONFLICT",
            Self::SaveDurabilityUnconfirmed => "SAVE_DURABILITY_UNCONFIRMED",
            Self::Unsupported => "UNSUPPORTED",
            Self::Io => "IO_ERROR",
        }
    }
}
impl From<io::Error> for GatewayError {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}
impl From<SaveError> for GatewayError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Conflict => Self::FileConflict,
            SaveError::UnsafeTarget => Self::Validation,
            SaveError::Io(_) => Self::Io,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyReceipt {
    pub revision_before: u64,
    pub revision_after: u64,
    pub undo_id: Uuid,
    pub affected_ids: Vec<Uuid>,
}

/// Documents handed to the runtime for one play session. It is an owned copy:
/// the runtime may read it freely, and nothing it does can reach the authoring
/// gateway. End the session with [`CommandGateway::end_play`].
#[derive(Debug)]
#[must_use = "Drop does not end play; pass the session to CommandGateway::end_play"]
pub struct PlaySession {
    pub(super) documents: LoadedProject,
}

impl PlaySession {
    /// The frozen authoring documents the runtime builds its world from.
    pub fn documents(&self) -> &LoadedProject {
        &self.documents
    }

    /// Consumes the session and returns the documents, for callers that keep
    /// the runtime alive after authoring was already reopened.
    pub fn into_documents(self) -> LoadedProject {
        self.documents
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoReceipt {
    pub revision_before: u64,
    pub revision_after: u64,
    pub reverted_undo_id: Uuid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveReceipt {
    pub revision: u64,
    pub persisted_revision: u64,
    pub content_sha256: String,
}

#[derive(Debug)]
pub(super) enum UndoOp {
    /// Reinsert the full entity at its original painter position.
    Restore { index: usize, entity: Entity },
    /// Remove an entity that did not exist before the batch.
    Remove(Uuid),
    /// Put the whole authored 3D block back exactly as it was (`None` = the
    /// document was 2D before the batch). The block is bounded (≤4096 bodies
    /// and triggers) and has no painter-order semantics, so a whole-block
    /// restore is both exact and simpler than per-record inverses.
    RestoreScene3D {
        before: Option<Box<Scene3D>>,
        before_schema_version: u32,
    },
}

#[derive(Debug)]
pub(super) struct UndoEntry {
    pub(super) undo_id: Uuid,
    pub(super) actor: Actor,
    pub(super) inverse: Vec<UndoOp>,
    pub(super) forward: Vec<Operation>,
    pub(super) bytes: usize,
}

#[derive(Clone, Debug)]
pub(super) enum ReceiptKind {
    Apply(ApplyReceipt, bool), // whether the batch requested deletion
    Undo(UndoReceipt, bool),   // whether the inverse removed a live entity
    Save(Result<SaveReceipt, GatewayError>),
}

#[derive(Clone, Debug)]
pub(super) enum ReceiptState {
    InProgress,
    Done(ReceiptKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CommandKind {
    Apply,
    Undo,
    Save,
}

// A gateway is already scoped to one session and one scene.
pub(super) type ReceiptKey = (Actor, CommandKind, Uuid);

#[derive(Debug)]
pub(super) struct ReceiptEntry {
    pub(super) fingerprint: [u8; 32],
    pub(super) state: ReceiptState,
}

/// Identity of one command: who issues it, in which authoring scope, against
/// which revision, and under which idempotency key. Passed as one value so the
/// cancellable entry points stay within a readable argument list.
#[derive(Clone, Copy, Debug)]
pub struct CommandScope {
    pub actor: Actor,
    pub session_id: Uuid,
    pub scene_id: Uuid,
    pub expected_revision: u64,
    pub request_key: Uuid,
}

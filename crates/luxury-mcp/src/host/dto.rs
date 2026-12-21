use super::*;

#[derive(Debug)]
pub enum HostError {
    Busy,
    Unsupported,
    Load,
    Runtime,
}
impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => "PROJECT_BUSY: project owner lock is held",
            Self::Unsupported => "PROJECT_OWNER_UNSUPPORTED: project ownership is unavailable",
            Self::Load => "PROJECT_LOAD_FAILED: project could not be loaded",
            Self::Runtime => "MCP_HOST_RUNTIME: host runtime failed",
        })
    }
}
impl std::error::Error for HostError {}
impl HostError {
    pub(super) fn owner(error: OwnerError) -> Self {
        match error {
            OwnerError::Busy => Self::Busy,
            OwnerError::Unsupported => Self::Unsupported,
            OwnerError::Io(_) => Self::Load,
        }
    }
}

/// Host-issued launch policy. It is supplied by the process launcher outside
/// the project, never by a tool argument or project text.
#[derive(Clone, Debug, Default)]
pub(crate) struct HostPolicy {
    grants: BTreeSet<Grant>,
}
impl HostPolicy {
    pub(crate) fn from_write_grants(write: crate::stdio::McpWriteGrants) -> Self {
        Self {
            grants: write.into_set(),
        }
    }
    #[cfg(all(test, windows))]
    pub(super) fn read_only() -> Self {
        Self::default()
    }
    #[cfg(all(test, windows))]
    pub(super) fn with_grants(grants: impl IntoIterator<Item = Grant>) -> Self {
        Self {
            grants: grants.into_iter().collect(),
        }
    }
    pub fn grants(&self) -> &BTreeSet<Grant> {
        &self.grants
    }
}

/// A cursor is bound to exactly one collection: a 2D entity filter or a 3D
/// kind. Using a cursor against the other tool, another filter/kind, another
/// limit or another revision is `cursor_expired`, never a different page.
pub(super) struct CursorEntry {
    pub(super) filter: Option<EntityFilter>,
    pub(super) scene3d: Option<tools::Scene3DKindWire>,
    /// Set for `assets.list` pages so a cursor cannot be replayed against
    /// another list or another asset kind.
    pub(super) assets: Option<tools::AssetKindWire>,
    /// Set for `jobs.get` pages so a cursor belongs strictly to one job.
    pub(super) job: Option<Uuid>,
    pub(super) limit: usize,
    pub(super) offset: usize,
    pub(super) revision: u64,
}
#[derive(Default)]
pub(super) struct CursorStore {
    pub(super) map: HashMap<Uuid, CursorEntry>,
    pub(super) order: VecDeque<Uuid>,
}
impl CursorStore {
    pub(super) fn insert(&mut self, entry: CursorEntry) -> Uuid {
        let mut token = Uuid::new_v4();
        while self.map.contains_key(&token) {
            token = Uuid::new_v4();
        }
        self.map.insert(token, entry);
        self.order.push_back(token);
        if self.order.len() > MAX_CURSORS
            && let Some(oldest) = self.order.pop_front()
        {
            self.map.remove(&oldest);
        }
        token
    }
    pub(super) fn take(&mut self, token: Uuid) -> Option<CursorEntry> {
        let entry = self.map.remove(&token)?;
        self.order.retain(|candidate| *candidate != token);
        Some(entry)
    }
}

pub(super) fn grant_name(grant: Grant) -> &'static str {
    match grant {
        Grant::SceneWrite => "scene.write",
        Grant::SceneDelete => "scene.delete",
        Grant::ProjectSave => "project.save",
    }
}

pub(super) fn parse_rev(value: &str) -> Result<u64, ToolError> {
    if value.is_empty()
        || value.len() > 20
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ToolError::validation(
            "expected_revision must be canonical unsigned decimal",
        ));
    }
    value
        .parse::<u64>()
        .map_err(|_| ToolError::validation("expected_revision is out of range"))
}

pub(super) fn map_operation(operation: &WireOperation) -> Result<Operation, ToolError> {
    match operation {
        WireOperation::Create { entity } => Ok(Operation::Create(EntityInput {
            entity_id: wire::parse_id(&entity.entity_id, "entity_id")?,
            parent_id: entity
                .parent_id
                .as_deref()
                .map(|id| wire::parse_id(id, "parent_id"))
                .transpose()?,
            name: entity.name.clone(),
            local_transform: map_transform(&entity.local_transform)?,
        })),
        WireOperation::Rename { entity_id, name } => Ok(Operation::Rename {
            entity_id: wire::parse_id(entity_id, "entity_id")?,
            name: name.clone(),
        }),
        WireOperation::SetTransform {
            entity_id,
            local_transform,
        } => Ok(Operation::SetTransform {
            entity_id: wire::parse_id(entity_id, "entity_id")?,
            local_transform: map_transform(local_transform)?,
        }),
        WireOperation::Delete { entity_id } => Ok(Operation::Delete {
            entity_id: wire::parse_id(entity_id, "entity_id")?,
        }),
        WireOperation::CreateBody3d { body } => Ok(Operation::CreateBody3D(Body3DInput {
            body_id: wire::parse_id(&body.body_id, "body_id")?,
            name: body.name.clone(),
            half_extents: body.half_extents,
            center: body.center,
            dynamic: body.dynamic,
            asset: body
                .asset
                .as_ref()
                .map(|binding| {
                    Ok(luxury_scene::AssetBinding {
                        asset_id: wire::parse_id(&binding.asset_id, "asset_id")?,
                        node: binding.node,
                    })
                })
                .transpose()?,
            rotation_xyzw: body.rotation_xyzw,
            scale: body.scale,
            shape: body.shape.map(Into::into).unwrap_or_default(),
            active: body.active,
            tags: body.tags.clone(),
            mover: body.mover.as_ref().map(map_mover3d),
            material: body.material.map(Into::into),
            mass_kg: body.mass_kg,
            restitution: body.restitution,
            friction: body.friction,
        })),
        WireOperation::SetBody3d {
            body_id,
            name,
            half_extents,
            center,
            dynamic,
            asset,
            rotation_xyzw,
            scale,
            shape,
            active,
            tags,
            mover,
            material,
            mass_kg,
            restitution,
            friction,
        } => Ok(Operation::SetBody3D {
            body_id: wire::parse_id(body_id, "body_id")?,
            name: name.clone(),
            half_extents: *half_extents,
            center: *center,
            dynamic: *dynamic,
            asset: asset
                .as_ref()
                .map(|binding| {
                    binding
                        .as_ref()
                        .map(|b| {
                            wire::parse_id(&b.asset_id, "asset_id").map(|asset_id| {
                                luxury_scene::AssetBinding {
                                    asset_id,
                                    node: b.node,
                                }
                            })
                        })
                        .transpose()
                })
                .transpose()?,
            rotation_xyzw: *rotation_xyzw,
            scale: *scale,
            shape: shape.map(Into::into),
            active: *active,
            tags: tags.clone(),
            mover: mover.as_ref().map(|m| m.as_ref().map(map_mover3d)),
            material: material.map(|m| m.map(Into::into)),
            mass_kg: *mass_kg,
            restitution: *restitution,
            friction: *friction,
        }),
        WireOperation::DeleteBody3d { body_id } => Ok(Operation::DeleteBody3D {
            body_id: wire::parse_id(body_id, "body_id")?,
        }),
        WireOperation::CreateTrigger3d { trigger } => {
            Ok(Operation::CreateTrigger3D(Trigger3DInput {
                trigger_id: wire::parse_id(&trigger.trigger_id, "trigger_id")?,
                name: trigger.name.clone(),
                kind: map_trigger_kind(trigger.kind)?,
                half_extents: trigger.half_extents,
                center: trigger.center,
                tags: trigger.tags.clone(),
                action: trigger
                    .action
                    .as_ref()
                    .map(map_trigger_action)
                    .transpose()?,
            }))
        }
        WireOperation::SetTrigger3d {
            trigger_id,
            name,
            kind,
            half_extents,
            center,
            tags,
            action,
        } => Ok(Operation::SetTrigger3D {
            trigger_id: wire::parse_id(trigger_id, "trigger_id")?,
            name: name.clone(),
            kind: kind.map(map_trigger_kind).transpose()?,
            half_extents: *half_extents,
            center: *center,
            tags: tags.clone(),
            action: action
                .as_ref()
                .map(|a| a.as_ref().map(map_trigger_action).transpose())
                .transpose()?,
        }),
        WireOperation::DeleteTrigger3d { trigger_id } => Ok(Operation::DeleteTrigger3D {
            trigger_id: wire::parse_id(trigger_id, "trigger_id")?,
        }),
        WireOperation::SetScene3d {
            character,
            speed,
            gravity,
            camera,
            light,
            air_density,
        } => Ok(Operation::SetScene3D {
            character: character
                .as_deref()
                .map(|id| wire::parse_id(id, "character"))
                .transpose()?,
            speed: *speed,
            gravity: *gravity,
            camera: camera
                .as_ref()
                .map(|camera| camera.as_ref().map(map_camera3d).transpose())
                .transpose()?,
            light: light.as_ref().map(|light| {
                light.as_ref().map(|l| LightInput {
                    direction: l.direction,
                })
            }),
            air_density: *air_density,
        }),
    }
}

fn map_trigger_kind(kind: tools::WireTriggerKind) -> Result<TriggerKind, ToolError> {
    match kind {
        tools::WireTriggerKind::Goal => Ok(TriggerKind::Goal),
        tools::WireTriggerKind::Hazard => Ok(TriggerKind::Hazard),
        tools::WireTriggerKind::Interactive => Ok(TriggerKind::Interactive),
        tools::WireTriggerKind::Zone => Ok(TriggerKind::Zone),
    }
}

fn map_mover3d(mover: &tools::WireMover3D) -> luxury_scene::Mover3DDocument {
    match mover {
        tools::WireMover3D::Linear {
            delta,
            speed,
            ping_pong,
        } => luxury_scene::Mover3DDocument::Linear {
            delta: *delta,
            speed: *speed,
            ping_pong: *ping_pong,
        },
        tools::WireMover3D::Patrol {
            waypoints,
            speed,
            ping_pong,
        } => luxury_scene::Mover3DDocument::Patrol {
            waypoints: waypoints.clone(),
            speed: *speed,
            ping_pong: *ping_pong,
        },
        tools::WireMover3D::Rotate {
            axis,
            angular_speed_deg,
        } => luxury_scene::Mover3DDocument::Rotate {
            axis: *axis,
            angular_speed_deg: *angular_speed_deg,
        },
    }
}

fn map_trigger_action(
    action: &tools::WireTriggerAction,
) -> Result<luxury_scene::TriggerActionDocument, ToolError> {
    match action {
        tools::WireTriggerAction::ToggleBodyActive { target_body } => {
            Ok(luxury_scene::TriggerActionDocument::ToggleBodyActive {
                target_body: wire::parse_id(target_body, "target_body")?,
            })
        }
        tools::WireTriggerAction::TriggerMover { target_body } => {
            Ok(luxury_scene::TriggerActionDocument::TriggerMover {
                target_body: wire::parse_id(target_body, "target_body")?,
            })
        }
        tools::WireTriggerAction::SpawnBody {
            template_body,
            offset,
        } => Ok(luxury_scene::TriggerActionDocument::SpawnBody {
            template_body: wire::parse_id(template_body, "template_body")?,
            offset: *offset,
        }),
    }
}

fn map_camera3d(camera: &tools::WireCamera3DInput) -> Result<Camera3DInput, ToolError> {
    Ok(Camera3DInput {
        fov_y: camera.fov_y,
        near: camera.near,
        far: camera.far,
        eye: camera.eye,
        forward: camera.forward,
        up: camera.up,
    })
}

pub(super) fn map_transform(
    value: &crate::tools::WireTransformInput,
) -> Result<Transform, ToolError> {
    let invalid = || ToolError::validation("invalid local_transform");
    if value.translation.iter().any(|v| !(-1e6..=1e6).contains(v))
        || value.scale.iter().any(|v| !(*v > 0.0 && *v <= 1e4))
        || value.rotation_xyzw.iter().any(|v| !v.is_finite())
    {
        return Err(invalid());
    }
    let transform = Transform {
        translation: value.translation.map(|v| v as f32),
        rotation: value.rotation_xyzw.map(|v| v as f32),
        scale: value.scale.map(|v| v as f32),
    };
    transform.validate().map_err(|_| invalid())?;
    Ok(transform)
}

#[derive(Serialize)]
pub(super) struct HostInfoData {
    pub(super) contract_version: &'static str,
    pub(super) session_id: Uuid,
    pub(super) project_id: Uuid,
    pub(super) scene_id: Uuid,
    pub(super) owner_mode: &'static str,
    pub(super) world: &'static str,
    pub(super) revision: String,
    pub(super) persisted_revision: Option<String>,
    pub(super) dirty: bool,
    pub(super) grants: Vec<String>,
    pub(super) features: Vec<String>,
    pub(super) limits: Limits,
}
#[derive(Serialize)]
pub(super) struct Limits {
    pub(super) request_bytes: usize,
    pub(super) json_depth: usize,
    pub(super) page_items: usize,
    pub(super) response_bytes: usize,
    pub(super) artifact_bytes: u64,
    pub(super) batch_operations: usize,
    pub(super) queued_commands: u64,
    pub(super) active_jobs: u64,
    pub(super) queued_jobs: u64,
    pub(super) undo_entries: usize,
    pub(super) undo_bytes: usize,
    pub(super) idempotency_entries: usize,
}
#[derive(Serialize)]
pub(super) struct SceneListData {
    pub(super) revision: String,
    pub(super) items: Vec<WireEntity>,
    pub(super) next_cursor: Option<String>,
}
#[derive(Serialize)]
pub(super) struct Scene3DListData {
    pub(super) revision: String,
    pub(super) kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) summary: Option<WireScene3DSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) items: Vec<WireScene3DItem>,
    pub(super) next_cursor: Option<String>,
}
/// Contract `assets.list` page. Assets are project-scoped, so the revision
/// reported is the gateway's (the catalog changes only with a save).
#[derive(Serialize)]
pub(super) struct AssetsListData {
    pub(super) catalog_revision: String,
    pub(super) items: Vec<WireAsset>,
    pub(super) next_cursor: Option<String>,
}
#[derive(Serialize)]
pub(super) struct DiagnosticsStartData {
    pub(super) job_id: Uuid,
    pub(super) source_revision: String,
    pub(super) state: JobState,
}
#[derive(Serialize)]
pub(super) struct JobsGetData {
    pub(super) job_id: Uuid,
    pub(super) source_revision: String,
    pub(super) state: JobState,
    pub(super) progress: Option<u8>,
    pub(super) items: Vec<Diagnostic>,
    pub(super) next_cursor: Option<String>,
    pub(super) error: Option<JobFailure>,
}
#[derive(Serialize)]
pub(super) struct JobsCancelData {
    pub(super) job_id: Uuid,
    pub(super) state: JobState,
    pub(super) cancel_requested: bool,
}
/// Allowlisted asset item; mirrors the assets.list output schema. Paths are
/// never returned, only the manifest asset id, its kind and import status.
#[derive(Serialize)]
pub(super) struct WireAsset {
    pub(super) asset_id: Uuid,
    pub(super) kind: &'static str,
    /// The asset's file stem (never a directory or extension).
    pub(super) name: String,
    pub(super) status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) mesh: Option<WireMeshSummary>,
}
#[derive(Serialize)]
pub(super) struct WireMeshSummary {
    pub(super) format: &'static str,
    pub(super) root_count: usize,
    pub(super) node_count: usize,
    pub(super) mesh_count: usize,
    pub(super) vertex_count: usize,
    pub(super) triangle_count: usize,
    pub(super) image_count: usize,
}
impl WireMeshSummary {
    pub(super) fn of(model: &luxury_scene::StaticModel) -> Self {
        let mut vertex_count = 0usize;
        let mut triangle_count = 0usize;
        for mesh in &model.meshes {
            for primitive in &mesh.primitives {
                vertex_count += primitive.positions.len();
                triangle_count += primitive.indices.len() / 3;
            }
        }
        Self {
            format: "gltf-2.0-static",
            root_count: model.roots.len(),
            node_count: model.nodes.len(),
            mesh_count: model.meshes.len(),
            vertex_count,
            triangle_count,
            image_count: model.images.len(),
        }
    }
}
/// Allowlisted 3D body wire shape; mirrors the scene3d.list output schema.
#[derive(Serialize)]
pub(super) struct WireBody3D {
    pub(super) body_id: Uuid,
    pub(super) name: String,
    pub(super) half_extents: [f32; 3],
    pub(super) center: [f32; 3],
    pub(super) dynamic: bool,
    /// The mesh binding, so a read-only client can see which asset a body
    /// shows (and that an unbound body has none).
    pub(super) asset: Option<WireAssetBindingRead>,
    pub(super) rotation_xyzw: [f32; 4],
    pub(super) scale: [f32; 3],
    pub(super) shape: &'static str,
    pub(super) active: bool,
    pub(super) tags: Vec<String>,
    pub(super) material: Option<&'static str>,
    pub(super) mass_kg: Option<f32>,
    pub(super) restitution: Option<f32>,
    pub(super) friction: Option<[f32; 2]>,
}
#[derive(Serialize)]
pub(super) struct WireAssetBindingRead {
    pub(super) asset_id: Uuid,
    pub(super) node: usize,
}
impl From<&luxury_scene::Body3DDocument> for WireBody3D {
    fn from(body: &luxury_scene::Body3DDocument) -> Self {
        Self {
            body_id: body.id,
            name: body.name.clone(),
            half_extents: body.half_extents,
            center: body.center,
            dynamic: body.dynamic,
            asset: body.asset.as_ref().map(|binding| WireAssetBindingRead {
                asset_id: binding.asset_id,
                node: binding.node,
            }),
            rotation_xyzw: body.rotation_xyzw,
            scale: body.scale,
            shape: match body.shape {
                luxury_scene::ColliderShape3D::Box => "box",
                luxury_scene::ColliderShape3D::Capsule => "capsule",
                luxury_scene::ColliderShape3D::Sphere => "sphere",
            },
            active: body.active,
            tags: body.tags.clone(),
            material: body.material.map(|m| m.as_str()),
            mass_kg: body.mass_kg,
            restitution: body.restitution,
            friction: body.friction,
        }
    }
}
/// Allowlisted 3D trigger wire shape.
#[derive(Serialize)]
pub(super) struct WireTrigger3D {
    pub(super) trigger_id: Uuid,
    pub(super) name: String,
    pub(super) kind: &'static str,
    pub(super) half_extents: [f32; 3],
    pub(super) center: [f32; 3],
    pub(super) tags: Vec<String>,
}
impl From<&luxury_scene::Trigger3DDocument> for WireTrigger3D {
    fn from(trigger: &luxury_scene::Trigger3DDocument) -> Self {
        Self {
            trigger_id: trigger.id,
            name: trigger.name.clone(),
            kind: match trigger.kind {
                luxury_scene::TriggerKind::Goal => "goal",
                luxury_scene::TriggerKind::Hazard => "hazard",
                luxury_scene::TriggerKind::Interactive => "interactive",
                luxury_scene::TriggerKind::Zone => "zone",
            },
            half_extents: trigger.half_extents,
            center: trigger.center,
            tags: trigger.tags.clone(),
        }
    }
}
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum WireScene3DItem {
    Body(WireBody3D),
    Trigger(WireTrigger3D),
}
#[derive(Serialize)]
pub(super) struct WireScene3DSummary {
    pub(super) character: Uuid,
    pub(super) speed: f32,
    pub(super) gravity: f32,
    pub(super) body_count: usize,
    pub(super) trigger_count: usize,
    pub(super) camera: Option<WireCamera3D>,
    pub(super) light: Option<WireLight>,
}
#[derive(Serialize)]
pub(super) struct WireCamera3D {
    pub(super) fov_y: f32,
    pub(super) near: f32,
    pub(super) far: f32,
    pub(super) eye: [f32; 3],
    pub(super) forward: [f32; 3],
    pub(super) up: [f32; 3],
}
/// Read-back form of the scene's directional light.
#[derive(Serialize)]
pub(super) struct WireLight {
    pub(super) direction: [f32; 3],
}
impl From<&luxury_scene::Scene3D> for WireScene3DSummary {
    fn from(scene3d: &luxury_scene::Scene3D) -> Self {
        Self {
            character: scene3d.character,
            speed: scene3d.speed,
            gravity: scene3d.gravity,
            body_count: scene3d.bodies.len(),
            trigger_count: scene3d.triggers.len(),
            camera: scene3d.camera.as_ref().map(|camera| WireCamera3D {
                fov_y: camera.fov_y,
                near: camera.near,
                far: camera.far,
                eye: camera.eye,
                forward: camera.forward,
                up: camera.up,
            }),
            light: scene3d.light.as_ref().map(|light| WireLight {
                direction: light.direction,
            }),
        }
    }
}
#[derive(Serialize)]
pub(super) struct EntityGetData {
    pub(super) revision: String,
    pub(super) entity: WireEntity,
}
#[derive(Serialize)]
pub(super) struct ApplyData {
    pub(super) revision_before: String,
    pub(super) revision_after: String,
    pub(super) undo_id: Uuid,
    pub(super) affected_ids: Vec<Uuid>,
}
impl From<luxury_scene::ApplyReceipt> for ApplyData {
    fn from(receipt: luxury_scene::ApplyReceipt) -> Self {
        Self {
            revision_before: receipt.revision_before.to_string(),
            revision_after: receipt.revision_after.to_string(),
            undo_id: receipt.undo_id,
            affected_ids: receipt.affected_ids,
        }
    }
}
#[derive(Serialize)]
pub(super) struct UndoData {
    pub(super) revision_before: String,
    pub(super) revision_after: String,
    pub(super) reverted_undo_id: Uuid,
}
impl From<luxury_scene::UndoReceipt> for UndoData {
    fn from(receipt: luxury_scene::UndoReceipt) -> Self {
        Self {
            revision_before: receipt.revision_before.to_string(),
            revision_after: receipt.revision_after.to_string(),
            reverted_undo_id: receipt.reverted_undo_id,
        }
    }
}
#[derive(Serialize)]
pub(super) struct SaveData {
    pub(super) revision: String,
    pub(super) persisted_revision: String,
    pub(super) content_sha256: String,
}
impl From<luxury_scene::SaveReceipt> for SaveData {
    fn from(receipt: luxury_scene::SaveReceipt) -> Self {
        Self {
            revision: receipt.revision.to_string(),
            persisted_revision: receipt.persisted_revision.to_string(),
            content_sha256: receipt.content_sha256,
        }
    }
}

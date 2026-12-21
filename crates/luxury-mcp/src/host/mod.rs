//! MCP stdio host bound to one project owner and one engine command gateway.
//! GUI and MCP share that gateway; the adapter owns no second editing logic.
//! stdout carries MCP framing only; diagnostics go to stderr.
use crate::jobs::{
    self, Diagnostic, DiagnosticCheck, DiagnosticSnapshot, DiagnosticsStartDigest, JobFailure,
    JobManager, JobState,
};
use crate::tools::{
    self, ApplyArgs, DiagnosticCheckWire, DiagnosticsStartArgs, EntityGetArgs, HostInfoArgs,
    JobsCancelArgs, JobsGetArgs, SaveArgs, SceneListArgs, UndoArgs, WireOperation,
};
use crate::wire::{self, ToolError, WireEntity};
use luxury_scene::{
    Actor, Body3DInput, Camera3DInput, CommandGateway, CommandScope, DEFAULT_PAGE_ITEMS, Entity,
    EntityFilter, EntityInput, GatewayError, Grant, LightInput, MAX_PAGE_ITEMS, Operation,
    OwnerError, ProjectOwner, Transform, Trigger3DInput, TriggerKind, Uuid,
};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorData as McpError, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities,
    ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

const RESPONSE_LIMIT_BYTES: usize = 1_048_576;
const MAX_CURSORS: usize = 256;
const MAX_CURSOR_CHARS: usize = 512;

mod audit_handlers;
mod dto;
#[cfg(all(test, windows))]
mod tests;

pub use dto::HostError;
pub(crate) use dto::HostPolicy;
use dto::*;

/// One MCP host bound to one project root and one session. The owner lock and
/// the mutable authoring gateway are retained for the whole session.
pub(crate) struct McpHost {
    // Drop jobs before gateway so diagnostic workers exit before releasing ProjectOwner.
    jobs: JobManager,
    gateway: Arc<Mutex<CommandGateway>>,
    session_id: Uuid,
    scene_id: Uuid,
    policy: HostPolicy,
    owner_mode: &'static str,
    on_commit: Option<Arc<dyn Fn() + Send + Sync>>,
    cursors: Mutex<CursorStore>,
}
impl McpHost {
    pub(crate) fn new(root: &Path, policy: HostPolicy) -> Result<Self, HostError> {
        let owner = ProjectOwner::try_acquire(root).map_err(HostError::owner)?;
        let session_id = Uuid::new_v4();
        let mut gateway = owner
            .into_gateway(session_id)
            .map_err(|_| HostError::Load)?;
        for grant in policy.grants() {
            gateway.grant(*grant);
        }
        let scene_id = gateway.scene_id();
        Ok(Self {
            jobs: JobManager::new(),
            gateway: Arc::new(Mutex::new(gateway)),
            session_id,
            scene_id,
            policy,
            owner_mode: "headless",
            on_commit: None,
            cursors: Mutex::new(CursorStore::default()),
        })
    }

    pub(crate) fn from_shared_gateway(
        gateway: Arc<Mutex<CommandGateway>>,
        session_id: Uuid,
        policy: HostPolicy,
        owner_mode: &'static str,
        on_commit: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, HostError> {
        let scene_id = {
            let mut guard = gateway.lock().map_err(|_| HostError::Runtime)?;
            for grant in policy.grants() {
                guard.grant(*grant);
            }
            guard.scene_id()
        };
        Ok(Self {
            jobs: JobManager::new(),
            gateway,
            session_id,
            scene_id,
            policy,
            owner_mode,
            on_commit,
            cursors: Mutex::new(CursorStore::default()),
        })
    }

    pub(crate) fn policy_grants(&self) -> &BTreeSet<Grant> {
        self.policy.grants()
    }

    pub(crate) fn owner_mode(&self) -> &'static str {
        self.owner_mode
    }

    fn notify_commit(&self) {
        if let Some(cb) = &self.on_commit {
            cb();
        }
    }

    #[cfg(all(test, windows))]
    fn session_id(&self) -> Uuid {
        self.session_id
    }

    fn gateway(&self) -> Result<MutexGuard<'_, CommandGateway>, ToolError> {
        self.gateway.lock().map_err(|_| ToolError::internal())
    }
    fn cursors(&self) -> Result<MutexGuard<'_, CursorStore>, ToolError> {
        self.cursors.lock().map_err(|_| ToolError::internal())
    }
    #[cfg(all(test, windows))]
    fn revision(&self) -> u64 {
        self.gateway().unwrap().revision()
    }

    /// Runs one authoring command under the single gateway lock. Cancellation
    /// is decided inside the gateway: after admission (so a replayed or
    /// in-flight receipt is still answered) and strictly before the commit.
    fn command<T>(
        &self,
        run: impl FnOnce(&mut CommandGateway) -> Result<T, GatewayError>,
    ) -> Result<T, ToolError> {
        let mut gateway = self.gateway()?;
        run(&mut gateway).map_err(|error| ToolError::gateway(error, gateway.revision()))
    }

    fn require_grant(&self, grant: Grant) -> Result<(), ToolError> {
        if self.policy.grants().contains(&grant) {
            Ok(())
        } else {
            Err(ToolError::permission())
        }
    }

    fn check_scope(&self, session_id: &str, scene_id: &str) -> Result<(), ToolError> {
        let session = wire::parse_id(session_id, "session_id")?;
        if session != self.session_id {
            return Err(ToolError::wrong_session());
        }
        let scene = wire::parse_id(scene_id, "scene_id")?;
        if scene != self.scene_id {
            return Err(ToolError::not_found("scene is not active in this host"));
        }
        Ok(())
    }

    fn host_info(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.host_info_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn host_info_inner(&self, arguments: Option<JsonObject>) -> Result<HostInfoData, ToolError> {
        if wire::decode::<HostInfoArgs>(arguments).is_err() {
            return Err(ToolError::validation("arguments must be an empty object"));
        }
        let gateway = self.gateway()?;
        let mut grants = vec!["project.read".to_owned()];
        let mut features = vec![
            "scene.read".to_owned(),
            "entity.read".to_owned(),
            "scene3d.read".to_owned(),
            "diagnostics.read".to_owned(),
            "jobs.read".to_owned(),
            "scene.audit".to_owned(),
        ];
        for grant in self.policy.grants() {
            grants.push(grant_name(*grant).to_owned());
            if *grant == Grant::SceneWrite {
                features.push("scene.apply".to_owned());
                features.push("scene.undo".to_owned());
            }
            if *grant == Grant::ProjectSave {
                features.push("scene.save".to_owned());
            }
        }
        let can_edit = self.policy.grants().contains(&Grant::SceneWrite);
        let can_mutate = can_edit || self.policy.grants().contains(&Grant::ProjectSave);
        Ok(HostInfoData {
            contract_version: wire::CONTRACT_VERSION,
            session_id: self.session_id,
            project_id: gateway.project_id(),
            scene_id: self.scene_id,
            owner_mode: self.owner_mode,
            world: "authoring",
            revision: gateway.revision().to_string(),
            persisted_revision: Some(gateway.persisted_revision().to_string()),
            dirty: gateway.dirty(),
            grants,
            features,
            limits: Limits {
                // Both are enforced by raw-frame admission before the SDK parses.
                request_bytes: crate::admission::MAX_REQUEST_BYTES,
                json_depth: crate::admission::MAX_JSON_DEPTH,
                page_items: MAX_PAGE_ITEMS,
                response_bytes: RESPONSE_LIMIT_BYTES,
                artifact_bytes: 0,
                batch_operations: usize::from(can_edit) * luxury_scene::MAX_BATCH_OPERATIONS,
                queued_commands: 0,
                active_jobs: jobs::MAX_ACTIVE_JOBS as u64,
                queued_jobs: jobs::MAX_QUEUED_JOBS as u64,
                undo_entries: usize::from(can_edit) * luxury_scene::MAX_UNDO_ENTRIES,
                undo_bytes: usize::from(can_edit) * luxury_scene::MAX_UNDO_BYTES,
                idempotency_entries: usize::from(can_mutate)
                    * luxury_scene::MAX_IDEMPOTENCY_ENTRIES,
            },
        })
    }

    fn scene_list(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.scene_list_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene_list_inner(&self, arguments: Option<JsonObject>) -> Result<SceneListData, ToolError> {
        let args = wire::decode::<SceneListArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        let filter = match args.parent_id {
            None => None,
            Some(None) => Some(EntityFilter::Roots),
            Some(Some(id)) => Some(EntityFilter::Children(wire::parse_id(&id, "parent_id")?)),
        };
        // Always lock gateway before cursor registry. Keep revision and page
        // contents under one guard, not two independently timed reads.
        let gateway = self.gateway()?;
        let revision = gateway.revision();
        let mut store = self.cursors()?;
        let (filter, limit, offset) = if let Some(cursor) = args.cursor {
            if cursor.is_empty() || cursor.chars().count() > MAX_CURSOR_CHARS {
                return Err(ToolError::validation(format!(
                    "cursor must be 1..={MAX_CURSOR_CHARS} characters"
                )));
            }
            let token = Uuid::parse_str(&cursor).map_err(|_| ToolError::cursor_expired())?;
            let entry = store.take(token).ok_or_else(ToolError::cursor_expired)?;
            if entry.revision != revision
                || entry.scene3d.is_some()
                || entry.assets.is_some()
                || entry.job.is_some()
                || entry
                    .filter
                    .is_some_and(|entry_filter| Some(entry_filter) != filter)
            {
                return Err(ToolError::cursor_expired());
            }
            (
                entry.filter.ok_or_else(ToolError::cursor_expired)?,
                entry.limit,
                entry.offset,
            )
        } else {
            let limit = args.limit.unwrap_or(DEFAULT_PAGE_ITEMS as u64);
            if !(1..=MAX_PAGE_ITEMS as u64).contains(&limit) {
                return Err(ToolError::validation(format!(
                    "limit must be in 1..={MAX_PAGE_ITEMS}"
                )));
            }
            (filter.unwrap_or(EntityFilter::All), limit as usize, 0)
        };
        let (items, next_offset) = Self::page(gateway.scene(), filter, limit, offset)?;
        let next_cursor = next_offset.map(|offset| {
            store
                .insert(CursorEntry {
                    filter: Some(filter),
                    scene3d: None,
                    assets: None,
                    job: None,
                    limit,
                    offset,
                    revision,
                })
                .to_string()
        });
        Ok(SceneListData {
            revision: revision.to_string(),
            items,
            next_cursor,
        })
    }

    /// Paging over one gateway boundary, in stable persistent-ID order.
    fn page(
        scene: &luxury_scene::Scene,
        filter: EntityFilter,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<WireEntity>, Option<usize>), ToolError> {
        let mut sorted: Vec<&Entity> = scene.entities.iter().collect();
        sorted.sort_unstable_by_key(|entity| entity.id);
        let selected: Vec<&Entity> = match filter {
            EntityFilter::All => sorted,
            EntityFilter::Roots => sorted
                .into_iter()
                .filter(|entity| entity.parent.is_none())
                .collect(),
            EntityFilter::Children(id) => {
                if !scene.entities.iter().any(|entity| entity.id == id) {
                    return Err(ToolError::not_found(
                        "parent is not present in the active scene",
                    ));
                }
                sorted
                    .into_iter()
                    .filter(|entity| entity.parent == Some(id))
                    .collect()
            }
        };
        if offset > selected.len() {
            return Err(ToolError::cursor_expired());
        }
        let end = offset.saturating_add(limit).min(selected.len());
        let items = selected[offset..end]
            .iter()
            .map(|entity| WireEntity::from(*entity))
            .collect();
        Ok((items, (end < selected.len()).then_some(end)))
    }

    fn entity_get(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.entity_get_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    /// Read-only 3D pages over the same gateway boundary and cursor store as
    /// `scene.list`. A 2D document has no 3D collection: `not_found`, not an
    /// empty page that would read as "a 3D scene with nothing in it".
    fn scene3d_list(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.scene3d_list_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene3d_list_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<Scene3DListData, ToolError> {
        let args = wire::decode::<tools::Scene3DListArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        let gateway = self.gateway()?;
        let revision = gateway.revision();
        let mut store = self.cursors()?;
        let (limit, offset) = if let Some(cursor) = args.cursor {
            if cursor.is_empty() || cursor.chars().count() > MAX_CURSOR_CHARS {
                return Err(ToolError::validation(format!(
                    "cursor must be 1..={MAX_CURSOR_CHARS} characters"
                )));
            }
            let token = Uuid::parse_str(&cursor).map_err(|_| ToolError::cursor_expired())?;
            let entry = store.take(token).ok_or_else(ToolError::cursor_expired)?;
            if entry.revision != revision
                || entry.filter.is_some()
                || entry.assets.is_some()
                || entry.job.is_some()
                || entry.scene3d != Some(args.kind)
                || args.limit.is_some_and(|limit| limit != entry.limit as u64)
            {
                return Err(ToolError::cursor_expired());
            }
            (entry.limit, entry.offset)
        } else {
            let limit = args.limit.unwrap_or(DEFAULT_PAGE_ITEMS as u64);
            if !(1..=MAX_PAGE_ITEMS as u64).contains(&limit) {
                return Err(ToolError::validation(format!(
                    "limit must be in 1..={MAX_PAGE_ITEMS}"
                )));
            }
            (limit as usize, 0)
        };
        let scene3d = gateway
            .scene()
            .scene3d
            .as_ref()
            .ok_or_else(|| ToolError::not_found("active scene has no scene3d"))?;
        let (summary, items, next_offset) = match args.kind {
            tools::Scene3DKindWire::Summary => {
                let summary = WireScene3DSummary::from(scene3d);
                (Some(summary), Vec::new(), None)
            }
            tools::Scene3DKindWire::Bodies => {
                let (items, next_offset) = Self::page_bodies(scene3d, limit, offset);
                (None, items, next_offset)
            }
            tools::Scene3DKindWire::Triggers => {
                let (items, next_offset) = Self::page_triggers(scene3d, limit, offset);
                (None, items, next_offset)
            }
        };
        let next_cursor = next_offset.map(|offset| {
            store
                .insert(CursorEntry {
                    filter: None,
                    scene3d: Some(args.kind),
                    assets: None,
                    job: None,
                    limit,
                    offset,
                    revision,
                })
                .to_string()
        });
        Ok(Scene3DListData {
            revision: revision.to_string(),
            kind: match args.kind {
                tools::Scene3DKindWire::Bodies => "bodies",
                tools::Scene3DKindWire::Triggers => "triggers",
                tools::Scene3DKindWire::Summary => "summary",
            },
            summary,
            items,
            next_cursor,
        })
    }

    fn assets_list(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.assets_list_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    /// Contract `assets.list`: project assets in manifest order. Assets are
    /// project-scoped, so only the session is checked; `project.read` is the
    /// baseline grant every host has. A `.gltf` asset that failed to import
    /// never reaches this host (project loading fails), so mesh items are
    /// always `ready` here; the status field exists for hosts that tolerate
    /// missing assets.
    fn assets_list_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<AssetsListData, ToolError> {
        let args = wire::decode::<tools::AssetsListArgs>(arguments)?;
        let session = wire::parse_id(&args.session_id, "session_id")?;
        if session != self.session_id {
            return Err(ToolError::wrong_session());
        }
        let gateway = self.gateway()?;
        let revision = gateway.revision();
        let mut store = self.cursors()?;
        let (limit, offset) = if let Some(cursor) = args.cursor {
            if cursor.is_empty() || cursor.chars().count() > MAX_CURSOR_CHARS {
                return Err(ToolError::validation(format!(
                    "cursor must be 1..={MAX_CURSOR_CHARS} characters"
                )));
            }
            let token = Uuid::parse_str(&cursor).map_err(|_| ToolError::cursor_expired())?;
            let entry = store.take(token).ok_or_else(ToolError::cursor_expired)?;
            if entry.revision != revision
                || entry.filter.is_some()
                || entry.scene3d.is_some()
                || entry.job.is_some()
                || entry.assets != args.kind
                || args.limit.is_some_and(|limit| limit != entry.limit as u64)
            {
                return Err(ToolError::cursor_expired());
            }
            (entry.limit, entry.offset)
        } else {
            let limit = args.limit.unwrap_or(DEFAULT_PAGE_ITEMS as u64);
            if !(1..=MAX_PAGE_ITEMS as u64).contains(&limit) {
                return Err(ToolError::validation(format!(
                    "limit must be in 1..={MAX_PAGE_ITEMS}"
                )));
            }
            (limit as usize, 0)
        };
        // Manifest order, filtered by kind: a `.gltf` asset is a mesh and a
        // `.png` a texture; other extensions are not catalogued by this host.
        let models: Vec<&luxury_scene::ModelAsset> = gateway.models().iter().collect();
        let kind_of = |path: &str| {
            let extension = std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            match extension.as_deref() {
                Some("gltf") => Some(tools::AssetKindWire::Mesh),
                Some("png") => Some(tools::AssetKindWire::Texture),
                _ => None,
            }
        };
        let matches = |asset: &luxury_scene::AssetDefinition| {
            kind_of(&asset.path).is_some_and(|kind| args.kind.is_none_or(|wanted| wanted == kind))
        };
        let total = gateway
            .manifest_assets()
            .iter()
            .filter(|asset| matches(asset))
            .count();
        let end = offset.saturating_add(limit).min(total);
        let items: Vec<WireAsset> = gateway
            .manifest_assets()
            .iter()
            .filter(|asset| matches(asset))
            .skip(offset)
            .take(end - offset)
            .map(|asset| {
                let kind = kind_of(&asset.path).expect("filtered to a catalogued kind");
                // File stem only: no directory and no extension leak.
                let stem = asset
                    .path
                    .rsplit(['/', '\\'])
                    .next()
                    .and_then(|file| file.split('.').next())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("asset");
                let mesh = models
                    .iter()
                    .find(|model| model.id == asset.id)
                    .map(|model| WireMeshSummary::of(&model.model));
                WireAsset {
                    asset_id: asset.id,
                    kind: match kind {
                        tools::AssetKindWire::Mesh => "mesh",
                        tools::AssetKindWire::Texture => "texture",
                    },
                    name: stem.chars().take(128).collect(),
                    status: "ready",
                    mesh,
                }
            })
            .collect();
        let next_cursor = (end < total).then(|| {
            store
                .insert(CursorEntry {
                    filter: None,
                    scene3d: None,
                    assets: args.kind,
                    job: None,
                    limit,
                    offset: end,
                    revision,
                })
                .to_string()
        });
        Ok(AssetsListData {
            catalog_revision: revision.to_string(),
            items,
            next_cursor,
        })
    }

    /// Stable persistent-ID order over authored 3D bodies.
    fn page_bodies(
        scene3d: &luxury_scene::Scene3D,
        limit: usize,
        offset: usize,
    ) -> (Vec<WireScene3DItem>, Option<usize>) {
        let mut sorted: Vec<&luxury_scene::Body3DDocument> = scene3d.bodies.iter().collect();
        sorted.sort_unstable_by_key(|body| body.id);
        let end = offset.saturating_add(limit).min(sorted.len());
        let items = sorted[offset..end]
            .iter()
            .map(|body| WireScene3DItem::Body(WireBody3D::from(*body)))
            .collect();
        (items, (end < sorted.len()).then_some(end))
    }

    /// Stable persistent-ID order over authored 3D triggers.
    fn page_triggers(
        scene3d: &luxury_scene::Scene3D,
        limit: usize,
        offset: usize,
    ) -> (Vec<WireScene3DItem>, Option<usize>) {
        let mut sorted: Vec<&luxury_scene::Trigger3DDocument> = scene3d.triggers.iter().collect();
        sorted.sort_unstable_by_key(|trigger| trigger.id);
        let end = offset.saturating_add(limit).min(sorted.len());
        let items = sorted[offset..end]
            .iter()
            .map(|trigger| WireScene3DItem::Trigger(WireTrigger3D::from(*trigger)))
            .collect();
        (items, (end < sorted.len()).then_some(end))
    }

    fn entity_get_inner(&self, arguments: Option<JsonObject>) -> Result<EntityGetData, ToolError> {
        let args = wire::decode::<EntityGetArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        let entity_id = wire::parse_id(&args.entity_id, "entity_id")?;
        let gateway = self.gateway()?;
        let entity = gateway
            .scene()
            .entities
            .iter()
            .find(|entity| entity.id == entity_id)
            .ok_or_else(|| ToolError::not_found("entity is not present in the active scene"))?;
        Ok(EntityGetData {
            revision: gateway.revision().to_string(),
            entity: WireEntity::from(entity),
        })
    }

    fn scene_apply(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> CallToolResult {
        match self.scene_apply_inner(arguments, cancelled) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene_apply_inner(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ApplyData, ToolError> {
        let args = wire::decode::<ApplyArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        self.require_grant(Grant::SceneWrite)?;
        let expected = parse_rev(&args.expected_revision)?;
        let key = wire::parse_id(&args.request_key, "request_key")?;
        if !(1..=luxury_scene::MAX_BATCH_OPERATIONS).contains(&args.operations.len()) {
            return Err(ToolError::validation("invalid operation count"));
        }
        let operations = args
            .operations
            .iter()
            .map(map_operation)
            .collect::<Result<Vec<_>, _>>()?;
        let receipt = self.command(|gateway| {
            gateway.apply_cancellable(
                CommandScope {
                    actor: Actor::Mcp,
                    session_id: self.session_id,
                    scene_id: self.scene_id,
                    expected_revision: expected,
                    request_key: key,
                },
                &operations,
                cancelled,
            )
        })?;
        self.notify_commit();
        Ok(ApplyData::from(receipt))
    }

    fn scene_undo(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> CallToolResult {
        match self.scene_undo_inner(arguments, cancelled) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene_undo_inner(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<UndoData, ToolError> {
        let args = wire::decode::<UndoArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        self.require_grant(Grant::SceneWrite)?;
        let expected = parse_rev(&args.expected_revision)?;
        let key = wire::parse_id(&args.request_key, "request_key")?;
        let undo_id = wire::parse_id(&args.undo_id, "undo_id")?;
        let receipt = self.command(|gateway| {
            gateway.undo_cancellable(
                CommandScope {
                    actor: Actor::Mcp,
                    session_id: self.session_id,
                    scene_id: self.scene_id,
                    expected_revision: expected,
                    request_key: key,
                },
                undo_id,
                cancelled,
            )
        })?;
        self.notify_commit();
        Ok(UndoData::from(receipt))
    }

    fn scene_save(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> CallToolResult {
        match self.scene_save_inner(arguments, cancelled) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene_save_inner(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SaveData, ToolError> {
        let args = wire::decode::<SaveArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        self.require_grant(Grant::ProjectSave)?;
        let expected = parse_rev(&args.expected_revision)?;
        let key = wire::parse_id(&args.request_key, "request_key")?;
        let receipt = self.command(|gateway| {
            gateway.save_cancellable(
                CommandScope {
                    actor: Actor::Mcp,
                    session_id: self.session_id,
                    scene_id: self.scene_id,
                    expected_revision: expected,
                    request_key: key,
                },
                cancelled,
            )
        })?;
        self.notify_commit();
        Ok(SaveData::from(receipt))
    }

    fn diagnostics_start(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> CallToolResult {
        match self.diagnostics_start_inner(arguments, cancelled) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn diagnostics_start_inner(
        &self,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DiagnosticsStartData, ToolError> {
        let args = wire::decode::<DiagnosticsStartArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        let expected_revision = parse_rev(&args.expected_revision)?;
        let request_key = wire::parse_id(&args.request_key, "request_key")?;
        if args.checks.is_empty() {
            return Err(ToolError::validation(
                "checks must contain at least one check",
            ));
        }
        let mut checks = Vec::with_capacity(args.checks.len());
        for check in args.checks {
            let mapped = match check {
                DiagnosticCheckWire::SceneIntegrity => DiagnosticCheck::SceneIntegrity,
            };
            if checks.contains(&mapped) {
                return Err(ToolError::validation("checks must not contain duplicates"));
            }
            checks.push(mapped);
        }
        if cancelled() {
            return Err(ToolError::new(
                wire::ErrorCode::Cancelled,
                "request cancelled before job admission",
            ));
        }
        let (snapshot, current_revision) = {
            let gateway = self.gateway()?;
            (DiagnosticSnapshot::capture(&gateway), gateway.revision())
        };
        if cancelled() {
            return Err(ToolError::new(
                wire::ErrorCode::Cancelled,
                "request cancelled before job enqueue",
            ));
        }
        let scene_id = wire::parse_id(&args.scene_id, "scene_id")?;
        let receipt = self.jobs.start_diagnostics(
            request_key,
            DiagnosticsStartDigest {
                scene_id,
                expected_revision,
                checks,
            },
            snapshot,
            current_revision,
        )?;
        Ok(DiagnosticsStartData {
            job_id: receipt.job_id,
            source_revision: receipt.source_revision.to_string(),
            state: receipt.state,
        })
    }

    fn jobs_get(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.jobs_get_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn jobs_get_inner(&self, arguments: Option<JsonObject>) -> Result<JobsGetData, ToolError> {
        let args = wire::decode::<JobsGetArgs>(arguments)?;
        let session = wire::parse_id(&args.session_id, "session_id")?;
        if session != self.session_id {
            return Err(ToolError::wrong_session());
        }
        let job_id = wire::parse_id(&args.job_id, "job_id")?;
        let job = self.jobs.job_snapshot(job_id)?;
        let mut store = self.cursors()?;
        let (limit, offset) = if let Some(cursor) = args.cursor {
            if cursor.is_empty() || cursor.chars().count() > MAX_CURSOR_CHARS {
                return Err(ToolError::validation(format!(
                    "cursor must be 1..={MAX_CURSOR_CHARS} characters"
                )));
            }
            let token = Uuid::parse_str(&cursor).map_err(|_| ToolError::cursor_expired())?;
            let entry = store.take(token).ok_or_else(ToolError::cursor_expired)?;
            if entry.job != Some(job_id)
                || entry.revision != job.source_revision
                || entry.filter.is_some()
                || entry.scene3d.is_some()
                || entry.assets.is_some()
                || args.limit.is_some_and(|limit| limit != entry.limit as u64)
            {
                return Err(ToolError::cursor_expired());
            }
            (entry.limit, entry.offset)
        } else {
            let limit = args.limit.unwrap_or(DEFAULT_PAGE_ITEMS as u64);
            if !(1..=MAX_PAGE_ITEMS as u64).contains(&limit) {
                return Err(ToolError::validation(format!(
                    "limit must be in 1..={MAX_PAGE_ITEMS}"
                )));
            }
            (limit as usize, 0)
        };
        let (snapshot, items, next_offset) = self.jobs.job_page(job_id, offset, limit)?;
        let next_cursor = next_offset.map(|offset| {
            store
                .insert(CursorEntry {
                    filter: None,
                    scene3d: None,
                    assets: None,
                    job: Some(job_id),
                    limit,
                    offset,
                    revision: snapshot.source_revision,
                })
                .to_string()
        });
        Ok(JobsGetData {
            job_id: snapshot.job_id,
            source_revision: snapshot.source_revision.to_string(),
            state: snapshot.state,
            progress: snapshot.progress,
            items,
            next_cursor,
            error: snapshot.error,
        })
    }

    fn jobs_cancel(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.jobs_cancel_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn jobs_cancel_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<JobsCancelData, ToolError> {
        let args = wire::decode::<JobsCancelArgs>(arguments)?;
        let session = wire::parse_id(&args.session_id, "session_id")?;
        if session != self.session_id {
            return Err(ToolError::wrong_session());
        }
        let job_id = wire::parse_id(&args.job_id, "job_id")?;
        let receipt = self.jobs.cancel_job(job_id)?;
        Ok(JobsCancelData {
            job_id: receipt.job_id,
            state: receipt.state,
            cancel_requested: receipt.cancel_requested,
        })
    }

    fn dispatch(
        &self,
        name: &str,
        arguments: Option<JsonObject>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CallToolResult, McpError> {
        match name {
            tools::HOST_INFO => Ok(self.host_info(arguments)),
            tools::SCENE_LIST => Ok(self.scene_list(arguments)),
            tools::SCENE3D_LIST => Ok(self.scene3d_list(arguments)),
            tools::ASSETS_LIST => Ok(self.assets_list(arguments)),
            tools::ENTITY_GET => Ok(self.entity_get(arguments)),
            tools::DIAGNOSTICS_START => Ok(self.diagnostics_start(arguments, cancelled)),
            tools::JOBS_GET => Ok(self.jobs_get(arguments)),
            tools::JOBS_CANCEL => Ok(self.jobs_cancel(arguments)),
            tools::SCENE_AUDIT => Ok(self.scene_audit(arguments)),
            tools::TERRAIN_SAMPLE_HEIGHT => Ok(self.terrain_sample_height(arguments)),
            tools::PLAYTEST_AUDIT => Ok(self.playtest_audit(arguments)),
            tools::SCENE_APPLY => {
                self.require_grant(Grant::SceneWrite)
                    .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
                Ok(self.scene_apply(arguments, cancelled))
            }
            tools::SCENE_UNDO => {
                self.require_grant(Grant::SceneWrite)
                    .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
                Ok(self.scene_undo(arguments, cancelled))
            }
            tools::SCENE_SAVE => {
                self.require_grant(Grant::ProjectSave)
                    .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
                Ok(self.scene_save(arguments, cancelled))
            }
            _ => Err(McpError::invalid_params(
                format!("unknown tool: {name}"),
                None,
            )),
        }
    }
}

impl ServerHandler for McpHost {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_tool_list_changed()
            .build();
        ServerConfig::new(capabilities)
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .with_server_info(Implementation::new(
                "luxury-engine",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Read-only authoring metadata. stdout carries MCP framing only; diagnostics go to stderr.",
            )
    }

    fn supported_protocol_versions(&self) -> std::borrow::Cow<'static, [ProtocolVersion]> {
        std::borrow::Cow::Borrowed(&[ProtocolVersion::V_2025_11_25])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools::catalog_with(
            self.policy.grants(),
        )))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        // The SDK cancels this token when `notifications/cancelled` names this
        // request. It is only observed, never awaited, so dispatch stays sync.
        let token = context.ct.clone();
        self.dispatch(&request.name, request.arguments, &|| token.is_cancelled())
            .map(Into::into)
    }
}

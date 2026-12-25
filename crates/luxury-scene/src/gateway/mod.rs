//! Engine-owned single-writer command gateway for the authoring world.
//!
//! Both the editor and MCP call this one gateway; there is no second editing
//! implementation. Every mutation validates a proposed scene in full before a
//! commit, carries an optimistic revision, produces one bounded undo entry and
//! records an idempotency receipt. This slice operates on authoring DTOs only:
//! no ECS, window, GPU or project code execution is involved.
use crate::{
    AudioAsset, LoadedProject, ModelAsset, ProjectManifest, ProjectOwner, Scene, Uuid,
    capability::SceneSaver,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

mod ops;
#[cfg(test)]
mod tests;
mod types;

use ops::*;
pub use types::{
    Actor, ApplyReceipt, Body3DInput, Camera3DInput, CommandScope, EntityInput, GatewayError,
    Grant, LightInput, Operation, PlaySession, SaveReceipt, Trigger3DInput, UndoReceipt,
};
use types::{CommandKind, ReceiptEntry, ReceiptKey, ReceiptKind, ReceiptState, UndoEntry, UndoOp};

pub const MAX_BATCH_OPERATIONS: usize = 128;
pub const MAX_UNDO_ENTRIES: usize = 100;
pub const MAX_UNDO_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_IDEMPOTENCY_ENTRIES: usize = 1024;
const MAX_SESSION_ENTITY_IDS: usize = 65_536;

/// The single authoritative authoring world. A persistent gateway retains the
/// project owner lease until it is dropped.
pub struct CommandGateway {
    manifest: ProjectManifest,
    scene: Scene,
    session_id: Uuid,
    scene_id: Uuid,
    project_id: Uuid,
    revision: u64,
    persisted_revision: u64,
    persisted_digest: Option<[u8; 32]>, // canonical document, not the on-disk formatting
    dirty: bool,
    play_active: bool,
    grants: BTreeSet<Grant>,
    tombstones: HashSet<Uuid>,
    undo: VecDeque<UndoEntry>,
    redo: VecDeque<UndoEntry>,
    receipts: HashMap<ReceiptKey, ReceiptEntry>,
    /// Imported glTF assets, read-only: assets are not edited through the
    /// gateway and take no part in revisions or undo.
    models: Vec<ModelAsset>,
    /// Imported WAV audio assets, read-only.
    audio: Vec<AudioAsset>,
    persistence: Option<Persistence>,
}

struct Persistence {
    saver: SceneSaver,
    // Drop the save handles before releasing the owner lease.
    _owner: ProjectOwner,
}

impl CommandGateway {
    pub fn in_memory(loaded: LoadedProject, session_id: Uuid) -> Self {
        let LoadedProject {
            manifest,
            scene,
            models,
            audio,
        } = loaded;
        let scene_id = scene.id;
        let project_id = manifest.project_id;
        let persisted_digest = canonical_scene(&scene, &manifest)
            .ok()
            .map(|bytes| Sha256::digest(bytes).into());
        Self {
            manifest,
            scene,
            session_id,
            scene_id,
            project_id,
            revision: 0,
            persisted_revision: 0,
            persisted_digest,
            dirty: false,
            play_active: false,
            grants: BTreeSet::new(),
            tombstones: HashSet::new(),
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            receipts: HashMap::new(),
            models,
            audio,
            persistence: None,
        }
    }

    /// Imported glTF assets in manifest order (read-only).
    pub fn models(&self) -> &[ModelAsset] {
        &self.models
    }

    /// Imported WAV audio assets in manifest order (read-only).
    pub fn audio(&self) -> &[AudioAsset] {
        &self.audio
    }

    /// Replaces one imported glTF model asset in-place after validated hot-reload.
    /// Does not modify scene revision, dirty flag, or undo history.
    pub fn replace_model_asset(&mut self, updated: ModelAsset) -> bool {
        if let Some(slot) = self.models.iter_mut().find(|m| m.id == updated.id) {
            *slot = updated;
            return true;
        }
        false
    }

    /// Evaluates whether an externally updated `main.scene.json` can be applied safely
    /// or must wait behind a non-destructive conflict banner (`dirty` or `play_active`).
    pub fn check_external_scene_conflict(
        &self,
        incoming_scene: &Scene,
        incoming_manifest: &ProjectManifest,
    ) -> crate::SceneReloadAction {
        let incoming_digest = canonical_scene(incoming_scene, incoming_manifest)
            .ok()
            .map(|b| <[u8; 32]>::from(Sha256::digest(b)));
        if incoming_digest.is_some() && incoming_digest == self.persisted_digest {
            return crate::SceneReloadAction::NoChange;
        }
        if self.play_active {
            return crate::SceneReloadAction::ConflictPlayActive;
        }
        if self.dirty {
            return crate::SceneReloadAction::ConflictDirty;
        }
        crate::SceneReloadAction::ApplySafe
    }

    /// Atomically installs a validated external scene + manifest from disk.
    /// Refuses with `GatewayError::PlayActive` while Play mode is running.
    pub fn reload_scene_from_disk(
        &mut self,
        scene: Scene,
        manifest: ProjectManifest,
    ) -> Result<(), GatewayError> {
        if self.play_active {
            return Err(GatewayError::PlayActive);
        }
        self.persisted_digest = canonical_scene(&scene, &manifest)
            .ok()
            .map(|b| Sha256::digest(b).into());
        self.scene_id = scene.id;
        self.project_id = manifest.project_id;
        self.manifest = manifest;
        self.scene = scene;
        self.revision = self.revision.saturating_add(1);
        self.persisted_revision = self.revision;
        self.dirty = false;
        self.undo.clear();
        self.redo.clear();
        Ok(())
    }

    /// The manifest's asset declarations (id and project-relative path), for
    /// hosts that list the asset catalog. Paths are host-side data; the MCP
    /// wire never forwards them.
    pub fn manifest_assets(&self) -> &[crate::AssetDefinition] {
        &self.manifest.assets
    }

    pub(crate) fn from_owner(
        loaded: LoadedProject,
        session_id: Uuid,
        saver: SceneSaver,
        owner: ProjectOwner,
    ) -> Self {
        let mut gateway = Self::in_memory(loaded, session_id);
        gateway.persistence = Some(Persistence {
            saver,
            _owner: owner,
        });
        gateway
    }

    pub fn session_id(&self) -> Uuid {
        self.session_id
    }
    pub fn scene_id(&self) -> Uuid {
        self.scene_id
    }
    pub fn project_id(&self) -> Uuid {
        self.project_id
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn persisted_revision(&self) -> u64 {
        self.persisted_revision
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn play_active(&self) -> bool {
        self.play_active
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Identity of the current top undo entry, independent of scene revision.
    /// Commands still validate revision, actor permissions and play state.
    pub fn top_undo_id(&self) -> Option<Uuid> {
        self.undo.back().map(|entry| entry.undo_id)
    }

    pub fn grant(&mut self, grant: Grant) {
        self.grants.insert(grant);
    }
    pub fn revoke(&mut self, grant: Grant) {
        self.grants.remove(&grant);
    }
    pub fn set_play_active(&mut self, active: bool) {
        self.play_active = active;
    }

    /// Starts a play session from the current authoring state. The returned
    /// [`PlaySession`] owns a complete copy of the documents for the runtime;
    /// while it is alive, new commands are refused with
    /// [`GatewayError::PlayActive`] and the authoring scene is never touched
    /// by play. End it with [`Self::end_play`]: the editor continues at the
    /// same revision with the same dirty state. There is no path from play
    /// back into authoring except an ordinary undoable command after stop.
    pub fn begin_play(&mut self) -> PlaySession {
        self.play_active = true;
        PlaySession {
            documents: LoadedProject {
                manifest: self.manifest.clone(),
                scene: self.scene.clone(),
                models: Vec::new(),
                audio: Vec::new(),
            },
        }
    }

    /// Ends a play session and reopens authoring commands. Authoring state is
    /// exactly what it was at `begin_play`: play never writes back.
    pub fn end_play(&mut self, session: PlaySession) -> LoadedProject {
        let documents = session.documents;
        self.play_active = false;
        documents
    }

    /// Applies one validated batch and creates exactly one undo entry.
    pub fn apply(
        &mut self,
        actor: Actor,
        session_id: Uuid,
        scene_id: Uuid,
        expected_revision: u64,
        request_key: Uuid,
        operations: &[Operation],
    ) -> Result<ApplyReceipt, GatewayError> {
        self.apply_cancellable(
            CommandScope {
                actor,
                session_id,
                scene_id,
                expected_revision,
                request_key,
            },
            operations,
            &|| false,
        )
    }

    /// [`Self::apply`] that additionally observes `cancelled` after admission
    /// (grants, replay and in-flight lookups) and strictly before the commit.
    /// A cancellation observed there returns [`GatewayError::Cancelled`],
    /// changes nothing and leaves the request key unused.
    pub fn apply_cancellable(
        &mut self,
        scope: CommandScope,
        operations: &[Operation],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ApplyReceipt, GatewayError> {
        let CommandScope {
            actor,
            session_id,
            scene_id,
            expected_revision,
            request_key,
        } = scope;
        self.check_scope(session_id, scene_id)?;
        if operations.is_empty() || operations.len() > MAX_BATCH_OPERATIONS {
            return Err(GatewayError::Validation);
        }
        if actor == Actor::Mcp {
            if !self.grants.contains(&Grant::SceneWrite) {
                return Err(GatewayError::PermissionDenied);
            }
            self.check_delete_grant(
                actor,
                operations.iter().any(|op| {
                    matches!(
                        op,
                        Operation::Delete { .. }
                            | Operation::DeleteBody3D { .. }
                            | Operation::DeleteTrigger3D { .. }
                    )
                }),
            )?;
            if operations
                .iter()
                .any(|op| matches!(op, Operation::Reparent { .. }))
            {
                return Err(GatewayError::Unsupported);
            }
        }
        for operation in operations {
            validate_operation(operation)?;
        }
        let key = (actor, CommandKind::Apply, request_key);
        if let Some(kind) = self.begin(key, fingerprint(&(expected_revision, operations))?)? {
            return match kind {
                ReceiptKind::Apply(receipt, _) => Ok(receipt),
                _ => Err(GatewayError::IdempotencyConflict),
            };
        }
        // Past this point the request is new: a replay or an in-flight duplicate
        // already returned above. Cancellation is observed as late as possible,
        // after grants and admission, and strictly before any state changes.
        if cancelled() {
            self.abort(key);
            return Err(GatewayError::Cancelled);
        }
        let result = self.apply_committed(actor, expected_revision, operations, key);
        if result.is_err() {
            self.abort(key);
        }
        result
    }

    fn apply_committed(
        &mut self,
        actor: Actor,
        expected_revision: u64,
        operations: &[Operation],
        key: ReceiptKey,
    ) -> Result<ApplyReceipt, GatewayError> {
        self.check_revision(expected_revision)?;
        let mut proposed = self.scene.clone();
        let mut tombstones = self.tombstones.clone();
        apply_operations(&mut proposed, operations, &mut tombstones)?;
        if proposed.entities.len() + tombstones.len() > MAX_SESSION_ENTITY_IDS {
            return Err(GatewayError::ResourceLimit);
        }
        let bytes = canonical_scene(&proposed, &self.manifest)?;
        // A binding must name an imported node that draws something: the
        // document validator checks the asset against the manifest, this
        // checks the node against the imported model — so a saved scene
        // never carries a binding the standalone would refuse to draw.
        check_bindings(&proposed, &self.models)?;
        if canonical_scene(&self.scene, &self.manifest)? == bytes {
            return Err(GatewayError::NoChange);
        }
        let touched = touched_ids(operations);
        let mut inverse = Vec::with_capacity(touched.len());
        // Restore records are in original painter order, not request order.
        for (index, entity) in self.scene.entities.iter().enumerate() {
            if touched.contains(&entity.id) {
                inverse.push(UndoOp::Restore {
                    index,
                    entity: entity.clone(),
                });
            }
        }
        for &id in &touched {
            if find_entity(&self.scene, id).is_err() && find_entity(&proposed, id).is_ok() {
                inverse.push(UndoOp::Remove(id));
            }
        }
        // The 3D block is restored whole; only recorded when the batch
        // actually touched it, so 2D-only batches carry no 3D payload.
        if operations.iter().any(is_scene3d_operation) {
            inverse.push(UndoOp::RestoreScene3D {
                before: self.scene.scene3d.clone().map(Box::new),
                before_schema_version: self.scene.schema_version,
            });
        }
        let mut entry = UndoEntry {
            // Only a new apply allocates an ID, and revisions strictly increase.
            undo_id: Uuid::from_u128(u128::from(self.revision + 1)),
            actor,
            inverse,
            forward: operations.to_vec(),
            bytes: 0,
        };
        entry.bytes = undo_bytes(&entry);
        if entry.bytes > MAX_UNDO_BYTES {
            return Err(GatewayError::ResourceLimit);
        }
        let revision_before = self.revision;
        self.commit_scene(proposed, &bytes);
        self.tombstones = tombstones;
        self.redo.clear();
        self.evict_undo(entry.bytes);
        let undo_id = entry.undo_id;
        self.undo.push_back(entry);
        let receipt = ApplyReceipt {
            revision_before,
            revision_after: self.revision,
            undo_id,
            affected_ids: touched,
        };
        let deletes = operations
            .iter()
            .any(|op| matches!(op, Operation::Delete { .. }));
        self.finish(key, ReceiptKind::Apply(receipt.clone(), deletes));
        Ok(receipt)
    }

    /// Reverts the caller's own most recent entry. A foreign or non-top entry
    /// is refused; an expired entry never produces a partial rollback.
    pub fn undo(
        &mut self,
        actor: Actor,
        session_id: Uuid,
        scene_id: Uuid,
        expected_revision: u64,
        request_key: Uuid,
        undo_id: Uuid,
    ) -> Result<UndoReceipt, GatewayError> {
        self.undo_cancellable(
            CommandScope {
                actor,
                session_id,
                scene_id,
                expected_revision,
                request_key,
            },
            undo_id,
            &|| false,
        )
    }

    /// [`Self::undo`] observing `cancelled` after admission and strictly
    /// before the rollback; see [`Self::apply_cancellable`].
    pub fn undo_cancellable(
        &mut self,
        scope: CommandScope,
        undo_id: Uuid,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<UndoReceipt, GatewayError> {
        let CommandScope {
            actor,
            session_id,
            scene_id,
            expected_revision,
            request_key,
        } = scope;
        self.check_scope(session_id, scene_id)?;
        if actor == Actor::Mcp && !self.grants.contains(&Grant::SceneWrite) {
            return Err(GatewayError::PermissionDenied);
        }
        let key = (actor, CommandKind::Undo, request_key);
        if let Some(kind) = self.begin(key, fingerprint(&(expected_revision, undo_id))?)? {
            return match kind {
                ReceiptKind::Undo(receipt, _) => Ok(receipt),
                _ => Err(GatewayError::IdempotencyConflict),
            };
        }
        // Past this point the request is new: a replay or an in-flight duplicate
        // already returned above. Cancellation is observed as late as possible,
        // after grants and admission, and strictly before any state changes.
        if cancelled() {
            self.abort(key);
            return Err(GatewayError::Cancelled);
        }
        let result = self.undo_committed(actor, expected_revision, undo_id, key);
        if result.is_err() {
            self.abort(key);
        }
        result
    }

    fn undo_committed(
        &mut self,
        actor: Actor,
        expected_revision: u64,
        undo_id: Uuid,
        key: ReceiptKey,
    ) -> Result<UndoReceipt, GatewayError> {
        self.check_revision(expected_revision)?;
        let position = self
            .undo
            .iter()
            .position(|entry| entry.undo_id == undo_id)
            .ok_or(GatewayError::UndoExpired)?;
        if position + 1 != self.undo.len() {
            return Err(GatewayError::UndoNotAllowed);
        }
        let entry = self.undo.back().expect("position implies a back entry");
        if actor == Actor::Mcp && entry.actor != Actor::Mcp {
            return Err(GatewayError::UndoNotAllowed);
        }
        let removes = entry
            .inverse
            .iter()
            .any(|op| matches!(op, UndoOp::Remove(_)));
        self.check_delete_grant(actor, removes)?;
        let mut proposed = self.scene.clone();
        apply_inverse(&mut proposed, &entry.inverse)?;
        let bytes = canonical_scene(&proposed, &self.manifest)?;
        let revision_before = self.revision;
        let entry = self.undo.pop_back().expect("checked above");
        self.commit_scene(proposed, &bytes);
        for op in &entry.inverse {
            match op {
                UndoOp::Restore { entity, .. } => {
                    self.tombstones.remove(&entity.id);
                }
                UndoOp::Remove(id) => {
                    self.tombstones.insert(*id);
                }
                // Bodies/triggers absent before the batch were never live IDs;
                // records the batch deleted were tombstoned by the forward
                // direction and must be released again so the restored block
                // is exactly as authorable as before.
                UndoOp::RestoreScene3D { before, .. } => {
                    if let Some(before) = before {
                        for body in &before.bodies {
                            self.tombstones.remove(&body.id);
                        }
                        for trigger in &before.triggers {
                            self.tombstones.remove(&trigger.id);
                        }
                    }
                }
            }
        }
        self.redo.push_back(entry);
        let receipt = UndoReceipt {
            revision_before,
            revision_after: self.revision,
            reverted_undo_id: undo_id,
        };
        self.finish(key, ReceiptKind::Undo(receipt.clone(), removes));
        Ok(receipt)
    }

    /// Editor-only redo. MCP has no redo tool in v0.
    pub fn redo(
        &mut self,
        actor: Actor,
        session_id: Uuid,
        scene_id: Uuid,
        expected_revision: u64,
    ) -> Result<UndoReceipt, GatewayError> {
        self.check_scope(session_id, scene_id)?;
        if actor == Actor::Mcp {
            return Err(GatewayError::PermissionDenied);
        }
        if self.play_active {
            return Err(GatewayError::PlayActive);
        }
        self.check_revision(expected_revision)?;
        let entry = self.redo.back().ok_or(GatewayError::UndoExpired)?;
        let mut tombstones = self.tombstones.clone();
        for operation in &entry.forward {
            if let Operation::Create(input) = operation {
                tombstones.remove(&input.entity_id);
            }
        }
        let mut proposed = self.scene.clone();
        apply_operations(&mut proposed, &entry.forward, &mut tombstones)?;
        let bytes = canonical_scene(&proposed, &self.manifest)?;
        let revision_before = self.revision;
        self.commit_scene(proposed, &bytes);
        self.tombstones = tombstones;
        // Redo moves an already-budgeted entry; no new payload is retained.
        let entry = self.redo.pop_back().expect("checked above");
        let undo_id = entry.undo_id;
        self.undo.push_back(entry);
        Ok(UndoReceipt {
            revision_before,
            revision_after: self.revision,
            reverted_undo_id: undo_id,
        })
    }

    /// Validates and upgrades the authoring scene's `schema_version` to `target_version`
    /// (`1..=SCENE_SCHEMA_VERSION`). Refuses execution during active play and refuses
    /// downgrades or future versions without mutating state.
    pub fn migrate_schema(
        &mut self,
        target_version: u32,
    ) -> Result<crate::MigrationReport, GatewayError> {
        if self.play_active {
            return Err(GatewayError::PlayActive);
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or(GatewayError::RevisionExhausted)?;
        let report = crate::migrate_scene_to(&mut self.scene, &self.manifest, target_version)
            .map_err(|_| GatewayError::Validation)?;
        if report.changed {
            self.revision = next_revision;
            self.dirty = true;
            self.redo.clear();
        }
        Ok(report)
    }

    /// Serializes, checks the stored digest, stages and atomically replaces the
    /// single scene document. Save does not raise the document revision.
    /// During play, new saves return [`GatewayError::PlayActive`] without using
    /// the request key; authorized retries can still return a completed receipt.
    pub fn save(
        &mut self,
        actor: Actor,
        session_id: Uuid,
        scene_id: Uuid,
        expected_revision: u64,
        request_key: Uuid,
    ) -> Result<SaveReceipt, GatewayError> {
        self.save_cancellable(
            CommandScope {
                actor,
                session_id,
                scene_id,
                expected_revision,
                request_key,
            },
            &|| false,
        )
    }

    /// [`Self::save`] observing `cancelled` after admission and strictly
    /// before the file is replaced; see [`Self::apply_cancellable`].
    pub fn save_cancellable(
        &mut self,
        scope: CommandScope,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SaveReceipt, GatewayError> {
        let CommandScope {
            actor,
            session_id,
            scene_id,
            expected_revision,
            request_key,
        } = scope;
        self.check_scope(session_id, scene_id)?;
        if actor == Actor::Mcp && !self.grants.contains(&Grant::ProjectSave) {
            return Err(GatewayError::PermissionDenied);
        }
        let key = (actor, CommandKind::Save, request_key);
        if let Some(kind) = self.begin(key, fingerprint(&expected_revision)?)? {
            return match kind {
                ReceiptKind::Save(outcome) => outcome,
                _ => Err(GatewayError::IdempotencyConflict),
            };
        }
        // Past this point the request is new: a replay or an in-flight duplicate
        // already returned above. Cancellation is observed as late as possible,
        // after grants and admission, and strictly before any state changes.
        if cancelled() {
            self.abort(key);
            return Err(GatewayError::Cancelled);
        }
        let result = self.save_committed(expected_revision, key);
        if result.is_err() {
            // Only releases InProgress keys; an installed outcome is terminal.
            self.abort(key);
        }
        result
    }

    fn save_committed(
        &mut self,
        expected_revision: u64,
        key: ReceiptKey,
    ) -> Result<SaveReceipt, GatewayError> {
        if expected_revision != self.revision {
            return Err(GatewayError::RevisionConflict);
        }
        let bytes = self
            .scene
            .to_json(&self.manifest)
            .map_err(|_| GatewayError::Validation)?;
        let baseline = Sha256::digest(canonical_scene(&self.scene, &self.manifest)?).into();
        let persistence = self.persistence.as_mut().ok_or(GatewayError::Unsupported)?;
        let installed = persistence.saver.save(&bytes)?;
        self.persisted_revision = self.revision;
        self.persisted_digest = Some(baseline);
        self.dirty = false;
        let outcome = if installed.durability_confirmed {
            Ok(SaveReceipt {
                revision: self.revision,
                persisted_revision: self.persisted_revision,
                content_sha256: hex(&installed.digest),
            })
        } else {
            Err(GatewayError::SaveDurabilityUnconfirmed)
        };
        self.finish(key, ReceiptKind::Save(outcome.clone()));
        outcome
    }

    fn check_scope(&self, session_id: Uuid, scene_id: Uuid) -> Result<(), GatewayError> {
        if session_id != self.session_id {
            return Err(GatewayError::NotFound);
        }
        if scene_id != self.scene_id {
            return Err(GatewayError::NotFound);
        }
        Ok(())
    }

    fn check_revision(&self, expected: u64) -> Result<(), GatewayError> {
        if expected != self.revision {
            return Err(GatewayError::RevisionConflict);
        }
        if self.revision == u64::MAX {
            return Err(GatewayError::RevisionExhausted);
        }
        Ok(())
    }

    fn check_delete_grant(&self, actor: Actor, deletes: bool) -> Result<(), GatewayError> {
        if actor == Actor::Mcp && deletes && !self.grants.contains(&Grant::SceneDelete) {
            return Err(GatewayError::PermissionDenied);
        }
        Ok(())
    }

    fn commit_scene(&mut self, proposed: Scene, bytes: &[u8]) {
        self.scene = proposed;
        self.revision += 1;
        self.dirty = self.persisted_digest != Some(Sha256::digest(bytes).into());
    }

    fn begin(
        &mut self,
        key: ReceiptKey,
        fingerprint: [u8; 32],
    ) -> Result<Option<ReceiptKind>, GatewayError> {
        if let Some(entry) = self.receipts.get(&key) {
            self.check_delete_grant(
                key.0,
                matches!(
                    &entry.state,
                    ReceiptState::Done(ReceiptKind::Apply(_, true) | ReceiptKind::Undo(_, true))
                ),
            )?;
            if entry.fingerprint != fingerprint {
                return Err(GatewayError::IdempotencyConflict);
            }
            return match &entry.state {
                ReceiptState::InProgress => Err(GatewayError::RequestInprogress),
                ReceiptState::Done(kind) => Ok(Some(kind.clone())),
            };
        }
        if self.play_active {
            return Err(GatewayError::PlayActive);
        }
        if self.receipts.len() >= MAX_IDEMPOTENCY_ENTRIES {
            return Err(GatewayError::IdempotencyCapacity);
        }
        self.receipts.insert(
            key,
            ReceiptEntry {
                fingerprint,
                state: ReceiptState::InProgress,
            },
        );
        Ok(None)
    }

    fn abort(&mut self, key: ReceiptKey) {
        if self
            .receipts
            .get(&key)
            .is_some_and(|entry| matches!(entry.state, ReceiptState::InProgress))
        {
            self.receipts.remove(&key);
        }
    }

    fn finish(&mut self, key: ReceiptKey, kind: ReceiptKind) {
        if let Some(entry) = self.receipts.get_mut(&key) {
            entry.state = ReceiptState::Done(kind);
        }
    }

    /// Bounds both the entry count and the aggregate retained snapshot bytes.
    /// The check is performed before commit, so an individual batch that cannot
    /// fit is rejected rather than silently evicting newer history.
    fn evict_undo(&mut self, incoming_bytes: usize) {
        while self.undo.len() >= MAX_UNDO_ENTRIES
            || self.undo.iter().map(|entry| entry.bytes).sum::<usize>() + incoming_bytes
                > MAX_UNDO_BYTES
        {
            if self.undo.pop_front().is_none() {
                break;
            }
        }
    }
}

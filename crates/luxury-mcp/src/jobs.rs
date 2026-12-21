//! Bounded cooperative background job manager for read-only diagnostics.
//! Jobs inspect only an immutable snapshot taken from `CommandGateway` and
//! never touch files, run project scripts, or mutate authoring state.
//! Dropping `JobManager` signals cancellation and joins every worker before the
//! host releases the `ProjectOwner` lease.
use crate::wire::{ErrorCode, ToolError};
use luxury_scene::{CommandGateway, TriggerKind, Uuid};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

pub(crate) const MAX_ACTIVE_JOBS: usize = 2;
pub(crate) const MAX_QUEUED_JOBS: usize = 8;
pub(crate) const MAX_RETAINED_JOBS: usize = 32;
pub(crate) const MAX_RETAINED_JOB_BYTES: usize = 33_554_432;
pub(crate) const MAX_JOB_RESULT_BYTES: usize = 8_388_608;
pub(crate) const MAX_JOB_IDEMPOTENCY_ENTRIES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiagnosticCheck {
    SceneIntegrity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum JobState {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Diagnostic {
    pub(crate) code: String,
    pub(crate) severity: DiagnosticSeverity,
    pub(crate) entity_id: Option<Uuid>,
    pub(crate) message: String,
}

impl Diagnostic {
    fn new(
        code: &'static str,
        severity: DiagnosticSeverity,
        entity_id: Option<Uuid>,
        message: impl Into<String>,
    ) -> Self {
        let mut message = message.into();
        if message.chars().count() > 512 {
            message = message.chars().take(512).collect();
        }
        Self {
            code: code.to_owned(),
            severity,
            entity_id,
            message,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct JobFailure {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) current_revision: Option<String>,
    pub(crate) retryable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiagnosticsStartDigest {
    pub(crate) scene_id: Uuid,
    pub(crate) expected_revision: u64,
    pub(crate) checks: Vec<DiagnosticCheck>,
}

#[derive(Clone, Debug)]
pub(crate) struct DiagnosticsStartReceipt {
    pub(crate) job_id: Uuid,
    pub(crate) source_revision: u64,
    pub(crate) state: JobState,
}

#[derive(Clone, Debug)]
pub(crate) struct JobSnapshot {
    pub(crate) job_id: Uuid,
    pub(crate) source_revision: u64,
    pub(crate) state: JobState,
    pub(crate) progress: Option<u8>,
    pub(crate) error: Option<JobFailure>,
}

#[derive(Clone, Debug)]
pub(crate) struct JobCancelReceipt {
    pub(crate) job_id: Uuid,
    pub(crate) state: JobState,
    pub(crate) cancel_requested: bool,
}

pub(crate) struct DiagnosticSnapshot {
    revision: u64,
    asset_ids: BTreeSet<Uuid>,
    entities: Vec<DiagnosticEntity>,
    has_gameplay: bool,
    goal_count_2d: usize,
    scene3d: Option<DiagnosticScene3D>,
}

struct DiagnosticEntity {
    id: Uuid,
    parent: Option<Uuid>,
    sprite_asset_id: Option<Uuid>,
}

struct DiagnosticScene3D {
    character: Uuid,
    bodies: Vec<DiagnosticBody3D>,
    has_camera: bool,
    has_light: bool,
    goal_count_3d: usize,
}

struct DiagnosticBody3D {
    id: Uuid,
    has_asset_binding: bool,
    binding_valid: bool,
}

impl DiagnosticSnapshot {
    pub(crate) fn capture(gateway: &CommandGateway) -> Self {
        let scene = gateway.scene();
        let asset_ids: BTreeSet<Uuid> = gateway
            .manifest_assets()
            .iter()
            .map(|asset| asset.id)
            .collect();
        let entities = scene
            .entities
            .iter()
            .map(|entity| DiagnosticEntity {
                id: entity.id,
                parent: entity.parent,
                sprite_asset_id: entity.sprite.as_ref().map(|sprite| sprite.texture),
            })
            .collect();
        let goal_count_2d = scene
            .entities
            .iter()
            .filter(|entity| {
                entity
                    .trigger
                    .as_ref()
                    .is_some_and(|trigger| trigger.kind == TriggerKind::Goal)
            })
            .count();
        let models = gateway.models();
        let scene3d = scene.scene3d.as_ref().map(|s3d| {
            let bodies = s3d
                .bodies
                .iter()
                .map(|body| {
                    let (has_asset_binding, binding_valid) = match &body.asset {
                        None => (false, true),
                        Some(binding) => {
                            let valid = asset_ids.contains(&binding.asset_id)
                                && models
                                    .iter()
                                    .find(|m| m.id == binding.asset_id)
                                    .is_some_and(|model| {
                                        model.model.node_has_geometry(binding.node)
                                    });
                            (true, valid)
                        }
                    };
                    DiagnosticBody3D {
                        id: body.id,
                        has_asset_binding,
                        binding_valid,
                    }
                })
                .collect();
            let goal_count_3d = s3d
                .triggers
                .iter()
                .filter(|trigger| trigger.kind == TriggerKind::Goal)
                .count();
            DiagnosticScene3D {
                character: s3d.character,
                bodies,
                has_camera: s3d.camera.is_some(),
                has_light: s3d.light.is_some(),
                goal_count_3d,
            }
        });
        Self {
            revision: gateway.revision(),
            asset_ids,
            entities,
            has_gameplay: scene.gameplay.is_some(),
            goal_count_2d,
            scene3d,
        }
    }
}

struct JobRecord {
    source_revision: u64,
    state: JobState,
    progress: Option<u8>,
    cancel_requested: bool,
    items: Vec<Diagnostic>,
    error: Option<JobFailure>,
    result_bytes: usize,
}

struct IdempotencyEntry {
    digest: DiagnosticsStartDigest,
    receipt: DiagnosticsStartReceipt,
}

struct PendingJob {
    job_id: Uuid,
    snapshot: DiagnosticSnapshot,
}

#[derive(Default)]
struct JobStore {
    jobs: HashMap<Uuid, JobRecord>,
    queue: VecDeque<PendingJob>,
    active_jobs: usize,
    retained_bytes: usize,
    idempotency: HashMap<Uuid, IdempotencyEntry>,
    shutdown: bool,
    workers_started: bool,
    #[cfg(test)]
    hold_workers: bool,
}

struct SharedJobs {
    store: Mutex<JobStore>,
    wake: Condvar,
}

/// Bounded worker pool + retained diagnostic job store.
pub(crate) struct JobManager {
    shared: Arc<SharedJobs>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl JobManager {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new(SharedJobs {
                store: Mutex::new(JobStore::default()),
                wake: Condvar::new(),
            }),
            workers: Mutex::new(Vec::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn active_and_queued(&self) -> (usize, usize) {
        let store = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let queued = store
            .queue
            .iter()
            .filter(|pending| {
                store
                    .jobs
                    .get(&pending.job_id)
                    .is_some_and(|job| job.state == JobState::Queued)
            })
            .count();
        (store.active_jobs, queued)
    }

    fn ensure_workers(&self) -> Result<(), ToolError> {
        let mut workers = self.workers.lock().map_err(|_| ToolError::internal())?;
        let mut store = self
            .shared
            .store
            .lock()
            .map_err(|_| ToolError::internal())?;
        if store.workers_started || store.shutdown {
            return Ok(());
        }
        store.workers_started = true;
        drop(store);
        for index in 0..MAX_ACTIVE_JOBS {
            let shared = Arc::clone(&self.shared);
            let handle = thread::Builder::new()
                .name(format!("luxury-mcp-diag-{index}"))
                .spawn(move || worker_loop(shared))
                .map_err(|_| ToolError::internal())?;
            workers.push(handle);
        }
        Ok(())
    }

    pub(crate) fn start_diagnostics(
        &self,
        request_key: Uuid,
        digest: DiagnosticsStartDigest,
        snapshot: DiagnosticSnapshot,
        current_revision: u64,
    ) -> Result<DiagnosticsStartReceipt, ToolError> {
        self.ensure_workers()?;
        let mut store = self
            .shared
            .store
            .lock()
            .map_err(|_| ToolError::internal())?;
        if let Some(existing) = store.idempotency.get(&request_key) {
            if existing.digest == digest {
                return Ok(existing.receipt.clone());
            }
            return Err(ToolError::new(
                ErrorCode::IdempotencyConflict,
                "request_key was already used with different arguments",
            ));
        }
        if digest.expected_revision != current_revision {
            return Err(ToolError::new(
                ErrorCode::RevisionConflict,
                "expected_revision does not match current scene revision",
            )
            .with_revision(current_revision));
        }
        if store.jobs.len() >= MAX_RETAINED_JOBS || store.retained_bytes >= MAX_RETAINED_JOB_BYTES {
            return Err(ToolError::new(
                ErrorCode::ResourceLimit,
                "retained diagnostic job capacity reached",
            ));
        }
        let queued_count = store
            .queue
            .iter()
            .filter(|pending| {
                store
                    .jobs
                    .get(&pending.job_id)
                    .is_some_and(|job| job.state == JobState::Queued)
            })
            .count();
        if queued_count >= MAX_QUEUED_JOBS {
            return Err(ToolError::new(
                ErrorCode::QueueFull,
                "diagnostic job queue is full",
            ));
        }
        if store.idempotency.len() >= MAX_JOB_IDEMPOTENCY_ENTRIES {
            return Err(ToolError::new(
                ErrorCode::IdempotencyCapacity,
                "diagnostic idempotency capacity reached",
            ));
        }
        let mut job_id = Uuid::new_v4();
        while store.jobs.contains_key(&job_id) {
            job_id = Uuid::new_v4();
        }
        let source_revision = snapshot.revision;
        store.jobs.insert(
            job_id,
            JobRecord {
                source_revision,
                state: JobState::Queued,
                progress: Some(0),
                cancel_requested: false,
                items: Vec::new(),
                error: None,
                result_bytes: 0,
            },
        );
        store.queue.push_back(PendingJob { job_id, snapshot });
        let receipt = DiagnosticsStartReceipt {
            job_id,
            source_revision,
            state: JobState::Queued,
        };
        store.idempotency.insert(
            request_key,
            IdempotencyEntry {
                digest,
                receipt: receipt.clone(),
            },
        );
        self.shared.wake.notify_all();
        Ok(receipt)
    }

    pub(crate) fn job_snapshot(&self, job_id: Uuid) -> Result<JobSnapshot, ToolError> {
        let store = self
            .shared
            .store
            .lock()
            .map_err(|_| ToolError::internal())?;
        let job = store
            .jobs
            .get(&job_id)
            .ok_or_else(|| ToolError::not_found("job_id does not exist in this session"))?;
        Ok(JobSnapshot {
            job_id,
            source_revision: job.source_revision,
            state: job.state,
            progress: job.progress,
            error: job.error.clone(),
        })
    }

    pub(crate) fn job_page(
        &self,
        job_id: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<(JobSnapshot, Vec<Diagnostic>, Option<usize>), ToolError> {
        let store = self
            .shared
            .store
            .lock()
            .map_err(|_| ToolError::internal())?;
        let job = store
            .jobs
            .get(&job_id)
            .ok_or_else(|| ToolError::not_found("job_id does not exist in this session"))?;
        let snapshot = JobSnapshot {
            job_id,
            source_revision: job.source_revision,
            state: job.state,
            progress: job.progress,
            error: job.error.clone(),
        };
        if job.state != JobState::Succeeded {
            return Ok((snapshot, Vec::new(), None));
        }
        let end = offset.saturating_add(limit).min(job.items.len());
        let items = if offset < end {
            job.items[offset..end].to_vec()
        } else {
            Vec::new()
        };
        let next = (end < job.items.len()).then_some(end);
        Ok((snapshot, items, next))
    }

    pub(crate) fn cancel_job(&self, job_id: Uuid) -> Result<JobCancelReceipt, ToolError> {
        let mut store = self
            .shared
            .store
            .lock()
            .map_err(|_| ToolError::internal())?;
        let job = store
            .jobs
            .get_mut(&job_id)
            .ok_or_else(|| ToolError::not_found("job_id does not exist in this session"))?;
        match job.state {
            JobState::Queued => {
                job.cancel_requested = true;
                job.state = JobState::Cancelled;
            }
            JobState::Running => {
                job.cancel_requested = true;
                job.state = JobState::Cancelling;
            }
            JobState::Cancelling => {
                job.cancel_requested = true;
            }
            JobState::Succeeded | JobState::Failed | JobState::Cancelled => {}
        }
        let receipt = JobCancelReceipt {
            job_id,
            state: job.state,
            cancel_requested: job.cancel_requested,
        };
        self.shared.wake.notify_all();
        Ok(receipt)
    }

    #[cfg(test)]
    pub(crate) fn set_hold_workers(&self, hold: bool) {
        let mut store = self.shared.store.lock().unwrap();
        store.hold_workers = hold;
        self.shared.wake.notify_all();
    }
}

impl Drop for JobManager {
    fn drop(&mut self) {
        {
            let mut store = self
                .shared
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            store.shutdown = true;
            #[cfg(test)]
            {
                store.hold_workers = false;
            }
            for job in store.jobs.values_mut() {
                match job.state {
                    JobState::Queued => {
                        job.cancel_requested = true;
                        job.state = JobState::Cancelled;
                    }
                    JobState::Running => {
                        job.cancel_requested = true;
                        job.state = JobState::Cancelling;
                    }
                    JobState::Cancelling => {
                        job.cancel_requested = true;
                    }
                    JobState::Succeeded | JobState::Failed | JobState::Cancelled => {}
                }
            }
            self.shared.wake.notify_all();
        }
        let handles = {
            let mut workers = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *workers)
        };
        for handle in handles {
            let _ = handle.join();
        }
    }
}

fn worker_loop(shared: Arc<SharedJobs>) {
    loop {
        let pending = {
            let mut store = shared
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                if store.shutdown {
                    return;
                }
                if let Some(item) = store.queue.pop_front() {
                    if let Some(job) = store.jobs.get_mut(&item.job_id)
                        && job.state == JobState::Queued
                        && !job.cancel_requested
                    {
                        job.state = JobState::Running;
                        store.active_jobs += 1;
                        break item;
                    }
                    continue;
                }
                store = shared
                    .wake
                    .wait(store)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };

        #[cfg(test)]
        {
            let mut store = shared
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while store.hold_workers
                && !store.shutdown
                && !store
                    .jobs
                    .get(&pending.job_id)
                    .is_some_and(|job| job.cancel_requested)
            {
                store = shared
                    .wake
                    .wait(store)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }

        let is_cancelled = || -> bool {
            let store = shared
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            store.shutdown
                || store
                    .jobs
                    .get(&pending.job_id)
                    .is_some_and(|job| job.cancel_requested)
        };
        let update_progress = |pct: u8| {
            let mut store = shared
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(job) = store.jobs.get_mut(&pending.job_id)
                && matches!(job.state, JobState::Running | JobState::Cancelling)
            {
                job.progress = Some(pct);
            }
        };

        let outcome = run_scene_integrity(&pending.snapshot, &is_cancelled, &update_progress);

        let mut store = shared
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        store.active_jobs = store.active_jobs.saturating_sub(1);
        let retained_bytes = store.retained_bytes;
        let shutdown = store.shutdown;
        if let Some(job) = store.jobs.get_mut(&pending.job_id) {
            match outcome {
                None => {
                    job.state = JobState::Cancelled;
                }
                Some(items) => {
                    if job.cancel_requested || shutdown {
                        job.state = JobState::Cancelled;
                    } else {
                        let bytes = serde_json::to_vec(&items)
                            .map(|encoded| encoded.len())
                            .unwrap_or(usize::MAX);
                        if bytes > MAX_JOB_RESULT_BYTES
                            || retained_bytes.saturating_add(bytes) > MAX_RETAINED_JOB_BYTES
                        {
                            job.state = JobState::Failed;
                            job.error = Some(JobFailure {
                                code: "RESOURCE_LIMIT",
                                message: "diagnostic findings exceed job result budget".to_owned(),
                                current_revision: None,
                                retryable: false,
                            });
                        } else {
                            job.items = items;
                            job.result_bytes = bytes;
                            job.progress = Some(100);
                            job.state = JobState::Succeeded;
                            store.retained_bytes = retained_bytes.saturating_add(bytes);
                        }
                    }
                }
            }
        }
    }
}

fn run_scene_integrity(
    snapshot: &DiagnosticSnapshot,
    is_cancelled: &dyn Fn() -> bool,
    update_progress: &dyn Fn(u8),
) -> Option<Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let entity_ids: BTreeSet<Uuid> = snapshot.entities.iter().map(|e| e.id).collect();
    for entity in &snapshot.entities {
        if is_cancelled() {
            return None;
        }
        if let Some(parent) = entity.parent
            && !entity_ids.contains(&parent)
        {
            diagnostics.push(Diagnostic::new(
                "MISSING_PARENT",
                DiagnosticSeverity::Error,
                Some(entity.id),
                format!("entity parent {parent} is missing from scene"),
            ));
        }
        if let Some(asset_id) = entity.sprite_asset_id
            && !snapshot.asset_ids.contains(&asset_id)
        {
            diagnostics.push(Diagnostic::new(
                "MISSING_SPRITE_ASSET",
                DiagnosticSeverity::Error,
                Some(entity.id),
                format!("sprite references undeclared asset {asset_id}"),
            ));
        }
    }
    update_progress(35);
    if is_cancelled() {
        return None;
    }
    if snapshot.has_gameplay && snapshot.goal_count_2d == 0 {
        diagnostics.push(Diagnostic::new(
            "NO_GAMEPLAY_GOALS",
            DiagnosticSeverity::Warning,
            None,
            "2D gameplay is enabled but no goal entity is authored",
        ));
    }
    update_progress(60);
    if let Some(scene3d) = &snapshot.scene3d {
        if is_cancelled() {
            return None;
        }
        let body_ids: BTreeSet<Uuid> = scene3d.bodies.iter().map(|b| b.id).collect();
        if !body_ids.contains(&scene3d.character) {
            diagnostics.push(Diagnostic::new(
                "MISSING_CHARACTER_BODY",
                DiagnosticSeverity::Error,
                Some(scene3d.character),
                "scene3d character does not match any body",
            ));
        }
        for body in &scene3d.bodies {
            if is_cancelled() {
                return None;
            }
            if body.has_asset_binding && !body.binding_valid {
                diagnostics.push(Diagnostic::new(
                    "INVALID_MESH_BINDING",
                    DiagnosticSeverity::Error,
                    Some(body.id),
                    "scene3d body binds a missing asset or empty node",
                ));
            }
        }
        if !scene3d.has_camera {
            diagnostics.push(Diagnostic::new(
                "DEFAULT_CAMERA_USED",
                DiagnosticSeverity::Info,
                None,
                "scene3d uses the default runtime camera",
            ));
        }
        if !scene3d.has_light {
            diagnostics.push(Diagnostic::new(
                "DEFAULT_LIGHT_USED",
                DiagnosticSeverity::Info,
                None,
                "scene3d uses the default directional light",
            ));
        }
        if scene3d.goal_count_3d == 0 {
            diagnostics.push(Diagnostic::new(
                "NO_3D_GOALS",
                DiagnosticSeverity::Warning,
                None,
                "scene3d has no goal trigger authored",
            ));
        }
    }
    update_progress(90);
    if is_cancelled() {
        return None;
    }
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Warning)
        .count();
    if errors == 0 && warnings == 0 {
        diagnostics.push(Diagnostic::new(
            "SCENE_INTEGRITY_OK",
            DiagnosticSeverity::Info,
            None,
            format!(
                "scene integrity check passed: {} 2D entities, {} 3D bodies, {} assets",
                snapshot.entities.len(),
                snapshot.scene3d.as_ref().map_or(0, |s| s.bodies.len()),
                snapshot.asset_ids.len()
            ),
        ));
    } else {
        diagnostics.push(Diagnostic::new(
            "SCENE_INTEGRITY_SUMMARY",
            DiagnosticSeverity::Info,
            None,
            format!("scene integrity check finished: {errors} error(s), {warnings} warning(s)"),
        ));
    }
    Some(diagnostics)
}

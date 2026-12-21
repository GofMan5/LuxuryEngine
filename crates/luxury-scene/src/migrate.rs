//! Explicit, backup-safe scene schema migration (`1..=SCENE_SCHEMA_VERSION`).
//!
//! Never downgrades, never silently rewrites future versions (`> SCENE_SCHEMA_VERSION`),
//! and validates both before and after migrating. Disk upgrades run through
//! [`ProjectOwner`] and [`CommandGateway::save`], preserving the previous file as `.bak`.

use crate::{
    Actor, CommandGateway, GatewayError, OwnerError, ProjectManifest, ProjectOwner,
    SCENE_SCHEMA_VERSION, Scene, Uuid,
};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Outcome of inspecting or upgrading a scene's `schema_version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub from_version: u32,
    pub to_version: u32,
    pub changed: bool,
    pub backup_written: bool,
    pub changes: Vec<String>,
}

fn step_description(from: u32, to: u32) -> &'static str {
    match (from, to) {
        (1, 2) => "enabled optional 2D gameplay wiring",
        (2, 3) => "enabled optional 2D entity colliders",
        (3, 4) => "enabled optional 2D goal/hazard triggers",
        (4, 5) => "enabled optional 3D scene3d world block",
        (5, 6) => "enabled glTF body asset bindings and directional light",
        (6, 7) => "enabled body rotation_xyzw, scale, and capsule/sphere collider shapes",
        (7, 8) => "enabled tags, active state, movers, and interactive/zone triggers",
        (8, 9) => "enabled local point/spot lights, atmosphere, audio and particle emitters",
        (9, 10) => "enabled SI physics material, mass_kg, restitution, friction, and air_density",
        (10, 11) => "enabled open-world world_origin, terrain, and water volumes",
        _ => "advanced schema version",
    }
}

/// Validates and upgrades `scene` in place from its current version (`1..=target_version`)
/// to `target_version` (`1..=SCENE_SCHEMA_VERSION`).
///
/// Refuses zero, future (`> SCENE_SCHEMA_VERSION`), invalid, and downgrade requests
/// without modifying `scene`.
pub fn migrate_scene_to(
    scene: &mut Scene,
    manifest: &ProjectManifest,
    target_version: u32,
) -> io::Result<MigrationReport> {
    manifest.validate()?;
    let from = scene.schema_version;
    if from == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported scene schema_version: 0",
        ));
    }
    if from > SCENE_SCHEMA_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Unsupported scene schema_version: future version {from} exceeds max supported {SCENE_SCHEMA_VERSION}"
            ),
        ));
    }
    if !(1..=SCENE_SCHEMA_VERSION).contains(&target_version) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Invalid target schema_version {target_version}; expected 1..={SCENE_SCHEMA_VERSION}"
            ),
        ));
    }
    if target_version < from {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Refusing scene schema downgrade from {from} to {target_version}"),
        ));
    }

    scene.validate(manifest)?;
    if from == target_version {
        return Ok(MigrationReport {
            from_version: from,
            to_version: target_version,
            changed: false,
            backup_written: false,
            changes: Vec::new(),
        });
    }

    let original = scene.clone();
    let mut changes = Vec::with_capacity((target_version - from) as usize);
    while scene.schema_version < target_version {
        let cur = scene.schema_version;
        let next = cur + 1;
        scene.schema_version = next;
        changes.push(format!("{cur} -> {next}: {}", step_description(cur, next)));
    }
    if let Err(err) = scene.validate(manifest) {
        *scene = original;
        return Err(err);
    }

    Ok(MigrationReport {
        from_version: from,
        to_version: target_version,
        changed: true,
        backup_written: false,
        changes,
    })
}

fn derive_uuid(tag: &[u8], parts: &[&[u8]]) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(tag);
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

/// Acquires the project owner lock, validates the project and startup scene through
/// checked capability handles, migrates to `target_version`, and saves via the
/// owner's atomic `.bak` replace path.
///
/// No files or backups are written when the scene is already at `target_version`
/// or when validation fails (including future `schema_version > SCENE_SCHEMA_VERSION`).
pub fn migrate_project_on_disk(root: &Path, target_version: u32) -> io::Result<MigrationReport> {
    if !(1..=SCENE_SCHEMA_VERSION).contains(&target_version) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Invalid target schema_version {target_version}; expected 1..={SCENE_SCHEMA_VERSION}"
            ),
        ));
    }
    let owner = ProjectOwner::try_acquire(root).map_err(|err| match err {
        OwnerError::Io(io_err) => io_err,
        other => io::Error::other(other.to_string()),
    })?;
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_le_bytes();
    let pid_bytes = std::process::id().to_le_bytes();
    let session_id = derive_uuid(
        b"luxury-migrate-session",
        &[
            root.to_string_lossy().as_bytes(),
            &now_nanos,
            &pid_bytes,
            &target_version.to_le_bytes(),
        ],
    );
    let mut gateway: CommandGateway = owner.into_gateway(session_id)?;
    let mut report = gateway.migrate_schema(target_version).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Migration failed: {}", err.code()),
        )
    })?;
    if !report.changed {
        return Ok(report);
    }
    let scene_id = gateway.scene_id();
    let revision = gateway.revision();
    let request_key = derive_uuid(
        b"luxury-migrate-save",
        &[
            scene_id.as_bytes(),
            &report.from_version.to_le_bytes(),
            &report.to_version.to_le_bytes(),
            &revision.to_le_bytes(),
        ],
    );
    let receipt = gateway
        .save(Actor::Gui, session_id, scene_id, revision, request_key)
        .map_err(|err| match err {
            GatewayError::Io => io::Error::other("Migration save I/O error"),
            GatewayError::FileConflict => io::Error::other("Migration save file conflict"),
            other => io::Error::other(format!("Migration save failed: {}", other.code())),
        })?;
    report.backup_written = true;
    let _ = receipt;
    Ok(report)
}

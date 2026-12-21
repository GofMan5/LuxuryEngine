use super::*;
use crate::{
    Body3DDocument, Camera3DDocument, Entity, LightDocument, ModelAsset, ProjectManifest, Scene,
    Scene3D, Trigger3DDocument,
    document::{
        validate_air_density, validate_body_physics, validate_body3d_rotation,
        validate_body3d_scale, validate_name,
    },
};

pub(super) fn check_bindings(scene: &Scene, models: &[ModelAsset]) -> Result<(), GatewayError> {
    let Some(scene3d) = &scene.scene3d else {
        return Ok(());
    };
    for body in &scene3d.bodies {
        let Some(binding) = &body.asset else {
            continue;
        };
        let draws = models
            .iter()
            .find(|asset| asset.id == binding.asset_id)
            .is_some_and(|asset| asset.model.node_has_geometry(binding.node));
        if !draws {
            return Err(GatewayError::Validation);
        }
    }
    Ok(())
}

// History compares validated DTOs, not the pretty file representation or its limit.
pub(super) fn canonical_scene(
    scene: &Scene,
    manifest: &ProjectManifest,
) -> Result<Vec<u8>, GatewayError> {
    scene
        .validate(manifest)
        .map_err(|_| GatewayError::Validation)?;
    serde_json::to_vec(scene).map_err(|_| GatewayError::Validation)
}

pub(super) fn fingerprint(value: &impl Serialize) -> Result<[u8; 32], GatewayError> {
    let bytes = serde_json::to_vec(value).map_err(|_| GatewayError::Validation)?;
    Ok(Sha256::digest(bytes).into())
}

pub(super) fn hex(bytes: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 0xf) as usize] as char);
    }
    text
}

fn terrain_bytes(terrain: &crate::TerrainDocument) -> usize {
    terrain.name.capacity()
        + (terrain.heights_u16.capacity() * size_of::<u16>())
        + (terrain.splat_weights.capacity() * size_of::<[u8; 8]>())
        + (terrain.hole_mask.capacity() * size_of::<u8>())
        + (terrain.layers.capacity() * size_of::<crate::TerrainLayerMaterial>())
        + terrain
            .layers
            .iter()
            .map(|l| l.name.capacity())
            .sum::<usize>()
}

/// Retained payload of both directions, including Vec storage and owned names.
/// Allocator rounding and deque spare capacity are not part of this budget.
pub(super) fn undo_bytes(entry: &UndoEntry) -> usize {
    size_of::<UndoEntry>()
        + entry.inverse.capacity() * size_of::<UndoOp>()
        + entry.forward.capacity() * size_of::<Operation>()
        + entry
            .inverse
            .iter()
            .map(|op| match op {
                UndoOp::Restore { entity, .. } => entity.name.capacity(),
                // Upper bound: every record's owned name plus the Vec storage.
                UndoOp::RestoreScene3D { before, .. } => before
                    .as_ref()
                    .map(|scene3d| {
                        scene3d
                            .bodies
                            .iter()
                            .map(|b| b.name.capacity())
                            .sum::<usize>()
                            + scene3d
                                .triggers
                                .iter()
                                .map(|t| t.name.capacity())
                                .sum::<usize>()
                            + (scene3d.bodies.capacity() * size_of::<Body3DDocument>())
                            + (scene3d.triggers.capacity() * size_of::<Trigger3DDocument>())
                            + scene3d.terrain.as_ref().map_or(0, terrain_bytes)
                    })
                    .unwrap_or(0),
                _ => 0,
            })
            .sum::<usize>()
        + entry
            .forward
            .iter()
            .map(|op| match op {
                Operation::Create(input) => input.name.capacity(),
                Operation::Rename { name, .. } => name.capacity(),
                Operation::CreateBody3D(input) => input.name.capacity(),
                Operation::CreateTrigger3D(input) => input.name.capacity(),
                Operation::SetBody3D { name, .. } | Operation::SetTrigger3D { name, .. } => {
                    name.as_ref().map_or(0, |name| name.capacity())
                }
                Operation::SetTerrain3D(Some(terrain)) => terrain_bytes(terrain),
                _ => 0,
            })
            .sum::<usize>()
}

pub(super) fn touched_ids(operations: &[Operation]) -> Vec<Uuid> {
    let mut ids = Vec::new();
    for operation in operations {
        let id = match operation {
            Operation::Create(input) => input.entity_id,
            Operation::Rename { entity_id, .. }
            | Operation::SetTransform { entity_id, .. }
            | Operation::Delete { entity_id }
            | Operation::Reparent { entity_id, .. }
            | Operation::SetBody3D {
                body_id: entity_id, ..
            }
            | Operation::DeleteBody3D { body_id: entity_id }
            | Operation::SetTrigger3D {
                trigger_id: entity_id,
                ..
            }
            | Operation::DeleteTrigger3D {
                trigger_id: entity_id,
            } => *entity_id,
            Operation::CreateBody3D(input) => input.body_id,
            Operation::CreateTrigger3D(input) => input.trigger_id,
            Operation::SetScene3D { character, .. } => match character {
                Some(character) => *character,
                None => continue,
            },
            Operation::SetTerrain3D(Some(terrain)) => terrain.id,
            Operation::SetTerrain3D(None) => continue,
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

pub(super) fn find_entity(scene: &Scene, id: Uuid) -> Result<usize, GatewayError> {
    scene
        .entities
        .iter()
        .position(|entity| entity.id == id)
        .ok_or(GatewayError::NotFound)
}

// Validate before hashing to keep fingerprints bounded for direct callers too.
pub(super) fn validate_operation(operation: &Operation) -> Result<(), GatewayError> {
    match operation {
        Operation::Create(input) => {
            if input.entity_id.is_nil() {
                return Err(GatewayError::Validation);
            }
            validate_name(&input.name).map_err(|_| GatewayError::Validation)?;
            input
                .local_transform
                .validate()
                .map_err(|_| GatewayError::Validation)?;
        }
        Operation::Rename { name, .. } => {
            validate_name(name).map_err(|_| GatewayError::Validation)?
        }
        Operation::SetTransform {
            local_transform, ..
        } => local_transform
            .validate()
            .map_err(|_| GatewayError::Validation)?,
        Operation::CreateBody3D(input) => {
            if input.body_id.is_nil() {
                return Err(GatewayError::Validation);
            }
            validate_name(&input.name).map_err(|_| GatewayError::Validation)?;
            validate_extents3d(input.half_extents)?;
            validate_point3d(input.center)?;
            validate_body3d_rotation(input.rotation_xyzw).map_err(|_| GatewayError::Validation)?;
            validate_body3d_scale(input.scale).map_err(|_| GatewayError::Validation)?;
            crate::validate_tags(&input.tags).map_err(|_| GatewayError::Validation)?;
            if let Some(mover) = &input.mover {
                crate::validate_mover(mover).map_err(|_| GatewayError::Validation)?;
            }
            validate_body_physics(input.mass_kg, input.restitution, input.friction)
                .map_err(|_| GatewayError::Validation)?;
        }
        Operation::CreateTrigger3D(input) => {
            if input.trigger_id.is_nil() {
                return Err(GatewayError::Validation);
            }
            validate_name(&input.name).map_err(|_| GatewayError::Validation)?;
            validate_extents3d(input.half_extents)?;
            validate_point3d(input.center)?;
            crate::validate_tags(&input.tags).map_err(|_| GatewayError::Validation)?;
        }
        Operation::SetBody3D {
            name,
            half_extents,
            center,
            asset,
            rotation_xyzw,
            scale,
            tags,
            mover,
            mass_kg,
            restitution,
            friction,
            ..
        } => {
            if let Some(name) = name {
                validate_name(name).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(half_extents) = half_extents {
                validate_extents3d(*half_extents)?;
            }
            if let Some(center) = center {
                validate_point3d(*center)?;
            }
            if let Some(rot) = rotation_xyzw {
                validate_body3d_rotation(*rot).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(s) = scale {
                validate_body3d_scale(*s).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(tags) = tags {
                crate::validate_tags(tags).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(Some(mover)) = mover {
                crate::validate_mover(mover).map_err(|_| GatewayError::Validation)?;
            }
            validate_body_physics(
                mass_kg.and_then(|v| v),
                restitution.and_then(|v| v),
                friction.and_then(|v| v),
            )
            .map_err(|_| GatewayError::Validation)?;
            // The asset must be a real id; whether the manifest declares it
            // is the scene validator's check (it needs the manifest).
            if let Some(Some(binding)) = asset
                && binding.asset_id.is_nil()
            {
                return Err(GatewayError::Validation);
            }
        }
        Operation::SetTrigger3D {
            name,
            half_extents,
            center,
            tags,
            ..
        } => {
            if let Some(name) = name {
                validate_name(name).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(half_extents) = half_extents {
                validate_extents3d(*half_extents)?;
            }
            if let Some(center) = center {
                validate_point3d(*center)?;
            }
            if let Some(tags) = tags {
                crate::validate_tags(tags).map_err(|_| GatewayError::Validation)?;
            }
        }
        Operation::SetScene3D {
            speed,
            gravity,
            camera,
            light,
            air_density,
            ..
        } => {
            if let Some(speed) = speed
                && (!speed.is_finite() || *speed <= 0.0 || *speed > 1e6)
            {
                return Err(GatewayError::Validation);
            }
            if let Some(gravity) = gravity
                && (!gravity.is_finite() || !(0.0..=1e6).contains(gravity))
            {
                return Err(GatewayError::Validation);
            }
            if let Some(rho) = air_density {
                validate_air_density(*rho).map_err(|_| GatewayError::Validation)?;
            }
            if let Some(Some(camera)) = camera {
                let document = Camera3DDocument::from(camera);
                validate_camera3d(&document)?;
            }
            if let Some(Some(light)) = light
                && (light
                    .direction
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > 1e9)
                    || light.direction == [0.0; 3])
            {
                return Err(GatewayError::Validation);
            }
        }
        Operation::SetTerrain3D(Some(terrain)) => {
            let mut ids = std::collections::HashSet::new();
            crate::document::validate_terrain(terrain, &mut ids)
                .map_err(|_| GatewayError::Validation)?;
        }
        _ => {}
    }
    Ok(())
}

/// Same limits as `Scene3D::validate`, so an operation can never carry a
/// value the document would reject; cross-record rules (unique IDs, dynamic
/// character) are enforced by the whole-scene validation before commit.
fn validate_extents3d(half_extents: [f32; 3]) -> Result<(), GatewayError> {
    if half_extents.iter().any(|h| !h.is_finite() || *h <= 0.0) {
        return Err(GatewayError::Validation);
    }
    Ok(())
}

fn validate_point3d(point: [f32; 3]) -> Result<(), GatewayError> {
    if point.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
        return Err(GatewayError::Validation);
    }
    Ok(())
}

fn validate_camera3d(camera: &Camera3DDocument) -> Result<(), GatewayError> {
    if !camera.fov_y.is_finite()
        || camera.fov_y <= 0.0
        || camera.fov_y >= 179.0
        || !camera.near.is_finite()
        || camera.near <= 0.0
        || camera.near > 1e6
        || !camera.far.is_finite()
        || camera.far <= camera.near
        || camera.far > 1e9
        || camera.forward == [0.0; 3]
        || camera.up == [0.0; 3]
    {
        return Err(GatewayError::Validation);
    }
    validate_point3d(camera.eye)?;
    validate_point3d(camera.forward)?;
    validate_point3d(camera.up)
}

pub(super) fn is_scene3d_operation(operation: &Operation) -> bool {
    matches!(
        operation,
        Operation::CreateBody3D(_)
            | Operation::SetBody3D { .. }
            | Operation::DeleteBody3D { .. }
            | Operation::CreateTrigger3D(_)
            | Operation::SetTrigger3D { .. }
            | Operation::DeleteTrigger3D { .. }
            | Operation::SetScene3D { .. }
            | Operation::SetTerrain3D(_)
    )
}

/// The authored 3D block a create/update needs. A 2D document has none, and
/// creating a body in it would produce a scene without a character; the
/// caller must open the block with `SetScene3D` first.
fn scene3d_mut(scene: &mut Scene) -> Result<&mut Scene3D, GatewayError> {
    scene.scene3d.as_mut().ok_or(GatewayError::Validation)
}

fn find_body3d(scene3d: &Scene3D, id: Uuid) -> Result<usize, GatewayError> {
    scene3d
        .bodies
        .iter()
        .position(|body| body.id == id)
        .ok_or(GatewayError::NotFound)
}

fn find_trigger3d(scene3d: &Scene3D, id: Uuid) -> Result<usize, GatewayError> {
    scene3d
        .triggers
        .iter()
        .position(|trigger| trigger.id == id)
        .ok_or(GatewayError::NotFound)
}

pub(super) fn apply_operations(
    scene: &mut Scene,
    operations: &[Operation],
    tombstones: &mut HashSet<Uuid>,
) -> Result<(), GatewayError> {
    for operation in operations {
        apply_operation(scene, operation, tombstones)?;
        match operation {
            Operation::Delete { entity_id }
            | Operation::DeleteBody3D { body_id: entity_id }
            | Operation::DeleteTrigger3D {
                trigger_id: entity_id,
            } => {
                tombstones.insert(*entity_id);
            }
            Operation::SetTerrain3D(Some(terrain)) => {
                let mut ids = std::collections::HashSet::new();
                crate::document::validate_terrain(terrain, &mut ids)
                    .map_err(|_| GatewayError::Validation)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn apply_operation(
    scene: &mut Scene,
    operation: &Operation,
    tombstones: &HashSet<Uuid>,
) -> Result<(), GatewayError> {
    match operation {
        Operation::Create(input) => {
            if tombstones.contains(&input.entity_id) {
                return Err(GatewayError::Validation);
            }
            if scene
                .entities
                .iter()
                .any(|entity| entity.id == input.entity_id)
            {
                return Err(GatewayError::Validation);
            }
            if let Some(parent) = input.parent_id
                && find_entity(scene, parent).is_err()
            {
                return Err(GatewayError::Validation);
            }
            scene.entities.push(Entity {
                id: input.entity_id,
                name: input.name.clone(),
                parent: input.parent_id,
                transform: input.local_transform.clone(),
                sprite: None,
                collider: None,
                trigger: None,
            });
        }
        Operation::Rename { entity_id, name } => {
            let index = find_entity(scene, *entity_id)?;
            scene.entities[index].name = name.clone();
        }
        Operation::SetTransform {
            entity_id,
            local_transform,
        } => {
            let index = find_entity(scene, *entity_id)?;
            scene.entities[index].transform = local_transform.clone();
        }
        Operation::Delete { entity_id } => {
            let index = find_entity(scene, *entity_id)?;
            if scene
                .entities
                .iter()
                .any(|entity| entity.parent == Some(*entity_id))
            {
                return Err(GatewayError::Validation);
            }
            scene.entities.remove(index);
        }
        Operation::Reparent {
            entity_id,
            parent_id,
        } => {
            let index = find_entity(scene, *entity_id)?;
            if *parent_id == Some(*entity_id) {
                return Err(GatewayError::Validation);
            }
            if let Some(parent) = parent_id
                && find_entity(scene, *parent).is_err()
            {
                return Err(GatewayError::Validation);
            }
            scene.entities[index].parent = *parent_id;
        }
        Operation::CreateBody3D(input) => {
            let scene3d = scene3d_mut(scene)?;
            if tombstones.contains(&input.body_id)
                || find_body3d(scene3d, input.body_id).is_ok()
                || find_trigger3d(scene3d, input.body_id).is_ok()
            {
                return Err(GatewayError::Validation);
            }
            let created = Body3DDocument {
                id: input.body_id,
                name: input.name.clone(),
                half_extents: input.half_extents,
                center: input.center,
                dynamic: input.dynamic,
                asset: input.asset,
                rotation_xyzw: input.rotation_xyzw,
                scale: input.scale,
                shape: input.shape,
                active: input.active,
                tags: input.tags.clone(),
                mover: input.mover.clone(),
                material: input.material,
                mass_kg: input.mass_kg,
                restitution: input.restitution,
                friction: input.friction,
            };
            let bump = created.uses_schema7_features()
                || created.uses_schema8_features()
                || created.uses_schema10_features()
                || scene3d.bodies.iter().any(|body| body.asset.is_some());
            scene3d.bodies.push(created);
            if bump {
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        }
        Operation::SetBody3D {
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
        } => {
            let scene3d = scene3d_mut(scene)?;
            let index = find_body3d(scene3d, *body_id)?;
            let body = &mut scene3d.bodies[index];
            if let Some(name) = name {
                body.name = name.clone();
            }
            if let Some(half_extents) = half_extents {
                body.half_extents = *half_extents;
            }
            if let Some(center) = center {
                body.center = *center;
            }
            if let Some(dynamic) = dynamic {
                body.dynamic = *dynamic;
            }
            if let Some(rot) = rotation_xyzw {
                body.rotation_xyzw = *rot;
            }
            if let Some(s) = scale {
                body.scale = *s;
            }
            if let Some(sh) = shape {
                body.shape = *sh;
            }
            if let Some(binding) = asset {
                body.asset = *binding;
            }
            if let Some(active) = active {
                body.active = *active;
            }
            if let Some(tags) = tags {
                body.tags = tags.clone();
            }
            if let Some(mover) = mover {
                body.mover = mover.clone();
            }
            if let Some(mat) = material {
                body.material = *mat;
            }
            if let Some(m) = mass_kg {
                body.mass_kg = *m;
            }
            if let Some(e) = restitution {
                body.restitution = *e;
            }
            if let Some(f) = friction {
                body.friction = *f;
            }
            if scene3d.bodies.iter().any(|b| {
                b.asset.is_some()
                    || b.uses_schema7_features()
                    || b.uses_schema8_features()
                    || b.uses_schema10_features()
            }) {
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        }
        Operation::DeleteBody3D { body_id } => {
            let scene3d = scene3d_mut(scene)?;
            let index = find_body3d(scene3d, *body_id)?;
            // The character must stay a present dynamic body; deleting it
            // would need a replacement in the same batch, which the
            // validator would accept but no authoring flow needs.
            if scene3d.character == *body_id {
                return Err(GatewayError::Validation);
            }
            scene3d.bodies.remove(index);
        }
        Operation::CreateTrigger3D(input) => {
            let scene3d = scene3d_mut(scene)?;
            if tombstones.contains(&input.trigger_id)
                || find_trigger3d(scene3d, input.trigger_id).is_ok()
                || find_body3d(scene3d, input.trigger_id).is_ok()
            {
                return Err(GatewayError::Validation);
            }
            let trigger = Trigger3DDocument {
                id: input.trigger_id,
                name: input.name.clone(),
                kind: input.kind,
                half_extents: input.half_extents,
                center: input.center,
                tags: input.tags.clone(),
                action: input.action.clone(),
            };
            let bump = trigger.uses_schema8_features();
            scene3d.triggers.push(trigger);
            if bump {
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        }
        Operation::SetTrigger3D {
            trigger_id,
            name,
            kind,
            half_extents,
            center,
            tags,
            action,
        } => {
            let scene3d = scene3d_mut(scene)?;
            let index = find_trigger3d(scene3d, *trigger_id)?;
            let trigger = &mut scene3d.triggers[index];
            if let Some(name) = name {
                trigger.name = name.clone();
            }
            if let Some(kind) = kind {
                trigger.kind = *kind;
            }
            if let Some(half_extents) = half_extents {
                trigger.half_extents = *half_extents;
            }
            if let Some(center) = center {
                trigger.center = *center;
            }
            if let Some(tags) = tags {
                trigger.tags = tags.clone();
            }
            if let Some(action) = action {
                trigger.action = action.clone();
            }
            if trigger.uses_schema8_features() {
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        }
        Operation::DeleteTrigger3D { trigger_id } => {
            let scene3d = scene3d_mut(scene)?;
            let index = find_trigger3d(scene3d, *trigger_id)?;
            scene3d.triggers.remove(index);
        }
        Operation::SetScene3D {
            character,
            speed,
            gravity,
            camera,
            light,
            air_density,
        } => match scene.scene3d.as_mut() {
            Some(scene3d) => {
                if let Some(character) = character {
                    scene3d.character = *character;
                }
                if let Some(speed) = speed {
                    scene3d.speed = *speed;
                }
                if let Some(gravity) = gravity {
                    scene3d.gravity = *gravity;
                }
                if let Some(camera) = camera {
                    scene3d.camera = camera.as_ref().map(Camera3DDocument::from);
                }
                if let Some(light) = light {
                    scene3d.light = light.as_ref().map(|input| LightDocument {
                        direction: input.direction,
                    });
                }
                if let Some(rho) = air_density {
                    scene3d.air_density = *rho;
                }
                // A light is defined by schema 6; air_density by schema 10.
                if scene3d.light.is_some() || scene3d.air_density.is_some() {
                    scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
                }
            }
            // Opening the 3D block on a 2D document: no hidden defaults. The
            // caller states the character, speed and gravity explicitly, and
            // the dynamic character body must arrive in the same batch.
            None => {
                let (Some(character), Some(speed), Some(gravity)) = (character, speed, gravity)
                else {
                    return Err(GatewayError::Validation);
                };
                scene.scene3d = Some(Scene3D {
                    bodies: Vec::new(),
                    triggers: Vec::new(),
                    character: *character,
                    speed: *speed,
                    gravity: *gravity,
                    camera: match camera {
                        Some(Some(input)) => Some(Camera3DDocument::from(input)),
                        _ => None,
                    },
                    light: match light {
                        Some(Some(input)) => Some(LightDocument {
                            direction: input.direction,
                        }),
                        _ => None,
                    },
                    lights: Vec::new(),
                    atmosphere: None,
                    audio_emitters: Vec::new(),
                    particle_emitters: Vec::new(),
                    air_density: air_density.and_then(|v| v),
                    world_origin: None,
                    terrain: None,
                    waters: Vec::new(),
                });
                // `scene3d` is gated by schema 5; an older document that gains
                // a 3D block must be written at the version that defines it,
                // or the persisted file would fail its own validation.
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        },
        Operation::SetTerrain3D(terrain_opt) => {
            let scene3d = scene3d_mut(scene)?;
            scene3d.terrain = terrain_opt.as_deref().cloned();
            if scene3d.terrain.is_some() {
                scene.schema_version = scene.schema_version.max(crate::SCENE_SCHEMA_VERSION);
            }
        }
    }
    Ok(())
}

pub(super) fn apply_inverse(scene: &mut Scene, ops: &[UndoOp]) -> Result<(), GatewayError> {
    // Clear changed entries first, then restore in ascending original order.
    for op in ops {
        match op {
            UndoOp::Restore { entity, .. } => {
                if let Ok(index) = find_entity(scene, entity.id) {
                    scene.entities.remove(index);
                }
            }
            UndoOp::Remove(id) => {
                let index = find_entity(scene, *id)?;
                scene.entities.remove(index);
            }
            UndoOp::RestoreScene3D { .. } => {}
        }
    }
    for op in ops {
        match op {
            UndoOp::Restore { index, entity } => {
                if *index > scene.entities.len() {
                    return Err(GatewayError::Validation);
                }
                scene.entities.insert(*index, entity.clone());
            }
            UndoOp::RestoreScene3D {
                before,
                before_schema_version,
            } => {
                scene.scene3d = before.as_deref().cloned();
                scene.schema_version = *before_schema_version;
            }
            UndoOp::Remove(_) => {}
        }
    }
    Ok(())
}

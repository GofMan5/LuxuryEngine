//! Gateway mutation execution (`UiModel::apply`) — keeps scene edits atomic,
//! idempotent, and strictly gated by `CommandGateway`.

use crate::ui::{SAVE_CONFLICT_MESSAGE, UiAction, UiModel};
use luxury_scene::{
    Actor, CommandGateway, EntityInput, GatewayError, LightInput, Operation, Transform, Uuid,
};

impl UiModel {
    /// Applies UI actions through the gateway and retains save conflict feedback.
    pub fn apply(
        &mut self,
        gateway: &mut CommandGateway,
        session: Uuid,
        scene: Uuid,
        actions: &[(u64, UiAction)],
    ) -> Result<(), GatewayError> {
        for (key, action) in actions {
            let revision = gateway.revision();
            let key = Uuid::from_u128(0xEE00_0000_0000_0000_u128 | u128::from(*key));
            match action {
                UiAction::Create { entity_id, name } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::Create(EntityInput {
                            entity_id: *entity_id,
                            parent_id: None,
                            name: name.clone(),
                            local_transform: Transform {
                                translation: [0.0; 3],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                                scale: [1.0; 3],
                            },
                        })],
                    )?;
                    self.load_entity(gateway, *entity_id);
                }
                UiAction::Delete { entity } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::Delete { entity_id: *entity }],
                    )?;
                    if self.selected == Some(*entity) {
                        self.load_entity(gateway, *entity);
                    }
                }
                UiAction::Rename { entity, name } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::Rename {
                            entity_id: *entity,
                            name: name.clone(),
                        }],
                    )?;
                }
                UiAction::SetTransform {
                    entity,
                    translation,
                } => {
                    let current = gateway
                        .scene()
                        .entities
                        .iter()
                        .find(|e| e.id == *entity)
                        .ok_or(GatewayError::NotFound)?;
                    let mut transform = current.transform.clone();
                    transform.translation = *translation;
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetTransform {
                            entity_id: *entity,
                            local_transform: transform,
                        }],
                    )?;
                }
                UiAction::Undo { id, revision } => {
                    gateway.undo(Actor::Gui, session, scene, *revision, key, *id)?;
                    self.refresh_selection(gateway);
                }
                UiAction::Redo { revision } => {
                    gateway.redo(Actor::Gui, session, scene, *revision)?;
                    self.refresh_selection(gateway);
                }
                UiAction::CreateBody3D(input) => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::CreateBody3D(input.clone())],
                    )?;
                    self.load_body3d(gateway, input.body_id);
                }
                UiAction::SetBody3D {
                    body_id,
                    name,
                    center,
                    half_extents,
                    dynamic,
                    rotation_xyzw,
                    scale,
                    shape,
                } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetBody3D {
                            body_id: *body_id,
                            name: name.clone(),
                            half_extents: *half_extents,
                            center: *center,
                            dynamic: *dynamic,
                            asset: None,
                            rotation_xyzw: *rotation_xyzw,
                            scale: *scale,
                            shape: *shape,
                            active: None,
                            tags: None,
                            mover: None,
                            material: None,
                            mass_kg: None,
                            restitution: None,
                            friction: None,
                        }],
                    )?;
                    if self.selected_body3d == Some(*body_id) {
                        self.load_body3d(gateway, *body_id);
                    }
                }
                UiAction::SetBody3DPhysics {
                    body_id,
                    material,
                    mass_kg,
                    restitution,
                    friction,
                } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetBody3D {
                            body_id: *body_id,
                            name: None,
                            half_extents: None,
                            center: None,
                            dynamic: None,
                            asset: None,
                            rotation_xyzw: None,
                            scale: None,
                            shape: None,
                            active: None,
                            tags: None,
                            mover: None,
                            material: *material,
                            mass_kg: *mass_kg,
                            restitution: *restitution,
                            friction: *friction,
                        }],
                    )?;
                    if self.selected_body3d == Some(*body_id) {
                        self.load_body3d(gateway, *body_id);
                    }
                }
                UiAction::SetLight3D { enabled } => {
                    let light = if *enabled {
                        Some(Some(LightInput {
                            direction: [0.3, -1.0, -0.4],
                        }))
                    } else {
                        Some(None)
                    };
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetScene3D {
                            character: None,
                            speed: None,
                            gravity: None,
                            camera: None,
                            light,
                            air_density: None,
                        }],
                    )?;
                }
                UiAction::SetScene3DPhysics {
                    gravity,
                    air_density,
                } => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetScene3D {
                            character: None,
                            speed: None,
                            gravity: *gravity,
                            camera: None,
                            light: None,
                            air_density: *air_density,
                        }],
                    )?;
                    if let Some(scene3d) = gateway.scene().scene3d.as_ref() {
                        self.physics3d.load_scene(scene3d);
                    }
                }
                UiAction::SetPlay { active } => {
                    gateway.set_play_active(*active);
                    self.play_paused = false;
                    self.pending_step = false;
                    self.console.info(if *active {
                        "Play mode started"
                    } else {
                        "Play mode stopped"
                    });
                }
                UiAction::SetTerrain3D(terrain_opt) => {
                    gateway.apply(
                        Actor::Gui,
                        session,
                        scene,
                        revision,
                        key,
                        &[Operation::SetTerrain3D(terrain_opt.clone())],
                    )?;
                }
                UiAction::MigrateSchema => {
                    let report = gateway.migrate_schema(luxury_scene::SCENE_SCHEMA_VERSION)?;
                    let msg = if report.changed {
                        format!(
                            "Schema upgraded v{} -> v{} (Save to write .bak + scene)",
                            report.from_version, report.to_version
                        )
                    } else {
                        format!("Schema already v{}", report.to_version)
                    };
                    self.console.info(msg.clone());
                    self.status_note = Some(msg);
                }
                UiAction::CookCache
                | UiAction::ReloadAssets
                | UiAction::AcceptExternalScene
                | UiAction::KeepLocalScene
                | UiAction::NewEmpty3dProject
                | UiAction::ExportStandaloneZip => {
                    // Handled by host window with access to project root.
                }
                UiAction::Save => match gateway.save(Actor::Gui, session, scene, revision, key) {
                    Ok(_) => {
                        self.save_conflict = false;
                        self.console.info("Scene saved");
                    }
                    Err(error) => {
                        if error == GatewayError::FileConflict {
                            self.save_conflict = true;
                            self.console.warn(SAVE_CONFLICT_MESSAGE);
                        } else {
                            self.console.error(format!("Save error: {error:?}"));
                        }
                        return Err(error);
                    }
                },
            }
        }
        Ok(())
    }
}

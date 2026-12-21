//! Editor UI model, inspector/hierarchy panels, and command-gateway actions.
use crate::picking3d::GizmoMode;
use crate::viewport_cam::GridSnap;
use egui::{Context, FullOutput, RawInput};
use luxury_scene::{
    Actor, Body3DInput, ColliderShape3D, CommandGateway, EntityInput, GatewayError, LightInput,
    Operation, PhysicsMaterialPreset, Transform, Uuid,
};

/// What the UI asks the host to do. The host owns the gateway; the UI never
/// touches the scene directly, keeping GUI and MCP on the same gateway boundary.
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    Create {
        entity_id: Uuid,
        name: String,
    },
    Delete {
        entity: Uuid,
    },
    Rename {
        entity: Uuid,
        name: String,
    },
    Undo {
        id: Uuid,
        revision: u64,
    },
    Redo {
        revision: u64,
    },
    SetTransform {
        entity: Uuid,
        translation: [f32; 3],
    },
    CreateBody3D(Body3DInput),
    SetBody3D {
        body_id: Uuid,
        name: Option<String>,
        center: Option<[f32; 3]>,
        half_extents: Option<[f32; 3]>,
        dynamic: Option<bool>,
        rotation_xyzw: Option<[f32; 4]>,
        scale: Option<[f32; 3]>,
        shape: Option<ColliderShape3D>,
    },
    SetLight3D {
        enabled: bool,
    },
    SetBody3DPhysics {
        body_id: Uuid,
        material: Option<Option<PhysicsMaterialPreset>>,
        mass_kg: Option<Option<f32>>,
        restitution: Option<Option<f32>>,
        friction: Option<Option<[f32; 2]>>,
    },
    SetScene3DPhysics {
        gravity: Option<f32>,
        air_density: Option<Option<f32>>,
    },
    SetPlay {
        active: bool,
    },
    CookCache,
    /// Upgrade the authoring scene schema in memory via `CommandGateway::migrate_schema`.
    MigrateSchema,
    NewEmpty3dProject,
    ExportStandaloneZip,
    /// Apply or clear the scene3d heightfield terrain atomically.
    SetTerrain3D(Option<Box<luxury_scene::TerrainDocument>>),
    /// Persist the authoring document through the gateway-bound saver.
    Save,
}

#[derive(Debug)]
pub struct UiModel {
    pub selected: Option<Uuid>,
    pub selected_body3d: Option<Uuid>,
    pub gizmo_mode: GizmoMode,
    pub snap: GridSnap,
    pub show_debug_visuals: bool,
    pub name_buffer: String,
    pub translation_buffer: [String; 3],
    pub extents_buffer: [String; 3],
    pub rotation_deg_buffer: [String; 3],
    pub scale_buffer: [String; 3],
    pub ui_scale: f32,
    pub physics3d: crate::ui_physics3d::Physics3dBuffers,
    pub world_brush: crate::world_tools::WorldBrushState,
    pub status_note: Option<String>,
    key_counter: u64,
    entity_counter: u64,
    save_conflict: bool,
}

impl Default for UiModel {
    fn default() -> Self {
        Self {
            selected: None,
            selected_body3d: None,
            gizmo_mode: GizmoMode::Translate,
            snap: GridSnap::default(),
            show_debug_visuals: false,
            name_buffer: String::new(),
            translation_buffer: Default::default(),
            extents_buffer: Default::default(),
            rotation_deg_buffer: Default::default(),
            scale_buffer: Default::default(),
            ui_scale: 1.0,
            physics3d: Default::default(),
            world_brush: Default::default(),
            status_note: None,
            key_counter: 0,
            entity_counter: 0,
            save_conflict: false,
        }
    }
}

pub fn quat_to_euler_deg(q: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let sinr_cosp = 2.0 * (w * x + y * z);
    let cosr_cosp = 1.0 - 2.0 * (x * x + y * y);
    let rx = sinr_cosp.atan2(cosr_cosp).to_degrees();
    let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
    let ry = sinp.asin().to_degrees();
    let siny_cosp = 2.0 * (w * z + x * y);
    let cosy_cosp = 1.0 - 2.0 * (y * y + z * z);
    let rz = siny_cosp.atan2(cosy_cosp).to_degrees();
    [rx, ry, rz]
}

pub fn euler_deg_to_quat(deg: [f32; 3]) -> [f32; 4] {
    let (rx, ry, rz) = (
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    );
    (luxury_runtime::Quat::from_rotation_z(rz)
        * luxury_runtime::Quat::from_rotation_y(ry)
        * luxury_runtime::Quat::from_rotation_x(rx))
    .normalize()
    .to_array()
}

pub const SAVE_CONFLICT_MESSAGE: &str = "Scene changed on disk. Your edits are still unsaved.";
pub const UNSAVED_CHANGES_MESSAGE: &str = "Unsaved changes.";
pub const PLAY_ACTIVE_MESSAGE: &str = "Play active (read-only).";
const UI_SCALE_STEPS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

impl UiModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_entity(&mut self, gateway: &CommandGateway, id: Uuid) {
        self.selected_body3d = None;
        self.extents_buffer.iter_mut().for_each(String::clear);
        self.rotation_deg_buffer.iter_mut().for_each(String::clear);
        self.scale_buffer.iter_mut().for_each(String::clear);
        if let Some(entity) = gateway.scene().entities.iter().find(|e| e.id == id) {
            self.selected = Some(id);
            self.name_buffer = entity.name.clone();
            self.translation_buffer = entity.transform.translation.map(|v| v.to_string());
        } else {
            self.selected = None;
            self.name_buffer.clear();
            self.translation_buffer.iter_mut().for_each(String::clear);
        }
    }

    pub fn load_body3d(&mut self, gateway: &CommandGateway, id: Uuid) {
        self.selected = None;
        if let Some(body) = gateway
            .scene()
            .scene3d
            .as_ref()
            .and_then(|s| s.bodies.iter().find(|b| b.id == id))
        {
            self.selected_body3d = Some(id);
            self.name_buffer = body.name.clone();
            self.translation_buffer = body.center.map(|v| v.to_string());
            self.extents_buffer = body.half_extents.map(|v| v.to_string());
            self.rotation_deg_buffer =
                quat_to_euler_deg(body.rotation_xyzw).map(|v| format!("{v:.1}"));
            self.scale_buffer = body.scale.map(|v| format!("{v:.3}"));
            self.physics3d.load_body(body);
        } else {
            self.selected_body3d = None;
            self.name_buffer.clear();
            self.translation_buffer.iter_mut().for_each(String::clear);
            self.extents_buffer.iter_mut().for_each(String::clear);
            self.rotation_deg_buffer.iter_mut().for_each(String::clear);
            self.scale_buffer.iter_mut().for_each(String::clear);
            self.physics3d.clear_body();
        }
    }

    pub fn refresh_selection(&mut self, gateway: &CommandGateway) {
        if let Some(id) = self.selected {
            self.load_entity(gateway, id);
        } else if let Some(id) = self.selected_body3d {
            self.load_body3d(gateway, id);
        }
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn next_key_id(&mut self) -> u64 {
        self.key_counter += 1;
        self.key_counter
    }

    /// One UI frame. Returns the actions the host must apply plus the drawn
    /// shapes (`egui::FullOutput`).
    pub fn frame(
        &mut self,
        ctx: &Context,
        input: RawInput,
        gateway: &CommandGateway,
    ) -> (Vec<(u64, UiAction)>, FullOutput) {
        let mut actions = Vec::new();
        let entities: Vec<(Uuid, String)> = gateway
            .scene()
            .entities
            .iter()
            .map(|e| (e.id, e.name.clone()))
            .collect();
        let bodies3d: Vec<(Uuid, String)> = gateway
            .scene()
            .scene3d
            .as_ref()
            .map(|s| s.bodies.iter().map(|b| (b.id, b.name.clone())).collect())
            .unwrap_or_default();
        let scene3d_light_enabled = gateway.scene().scene3d.as_ref().map(|s| s.light.is_some());
        let has_scene3d = scene3d_light_enabled.is_some();
        let revision = gateway.revision();
        let play_active = gateway.play_active();
        let undo_id = gateway.top_undo_id().filter(|_| !play_active);
        let can_undo = undo_id.is_some();
        let can_redo = gateway.redo_depth() > 0 && !play_active;
        let can_save = gateway.dirty() && !play_active;
        let selected = self.selected;
        let selected_body3d = self.selected_body3d;
        let mut next_key = self.key_counter;
        let mut next_entity = self.entity_counter;
        let mut key = || {
            next_key += 1;
            next_key
        };
        ctx.set_zoom_factor(self.ui_scale);
        ctx.options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);
        let output = ctx.run_ui(input, |ui| {
            let wants_kb = ui.ctx().egui_wants_keyboard_input();
            let (ctrl_z, ctrl_y, ctrl_s, ctrl_d) = ui.input(|i| {
                (
                    i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                    i.modifiers.command
                        && (i.key_pressed(egui::Key::Y)
                            || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                    i.modifiers.command && i.key_pressed(egui::Key::S),
                    i.modifiers.command && i.key_pressed(egui::Key::D),
                )
            });
            if !wants_kb {
                if ctrl_z && let Some(id) = undo_id {
                    actions.push((key(), UiAction::Undo { id, revision }));
                }
                if ctrl_y && can_redo {
                    actions.push((key(), UiAction::Redo { revision }));
                }
                if ctrl_d
                    && !play_active
                    && let Some(sel_id) = selected_body3d
                    && let Some(scene3d) = gateway.scene().scene3d.as_ref()
                    && let Some(body) = scene3d.bodies.iter().find(|b| b.id == sel_id)
                {
                    actions.push((
                        key(),
                        UiAction::CreateBody3D(crate::ui_panels::duplicate_body_input(
                            body,
                            scene3d.character == sel_id,
                        )),
                    ));
                }
            }
            if ctrl_s && can_save {
                actions.push((key(), UiAction::Save));
            }
            egui::Panel::left("hierarchy")
                .resizable(false)
                .show(ui, |ui| {
                    ui.heading("Hierarchy");
                    if ui
                        .add_enabled(!play_active && !has_scene3d, egui::Button::new("+ New Entity"))
                        .clicked()
                    {
                        let entity_id = loop {
                            next_entity += 1;
                            let candidate = Uuid::from_u128(
                                0xEC00_0000_0000_0000_u128 | u128::from(next_entity),
                            );
                            if !entities.iter().any(|(id, _)| *id == candidate) {
                                break candidate;
                            }
                        };
                        actions.push((
                            key(),
                            UiAction::Create {
                                entity_id,
                                name: format!("Entity {next_entity}"),
                            },
                        ));
                    }
                    for (id, name) in &entities {
                        if ui
                            .selectable_label(Some(*id) == selected, name.as_str())
                            .clicked()
                        {
                            self.load_entity(gateway, *id);
                        }
                    }
                    if !bodies3d.is_empty() {
                        ui.separator();
                        ui.heading("3D Bodies");
                        for (id, name) in &bodies3d {
                            if ui
                                .selectable_label(Some(*id) == selected_body3d, name.as_str())
                                .clicked()
                            {
                                self.load_body3d(gateway, *id);
                            }
                        }
                    }
                    crate::ui_panels::draw_asset_browser(
                        ui,
                        gateway,
                        selected_body3d,
                        play_active,
                        has_scene3d,
                        &mut self.world_brush,
                        &mut next_entity,
                        &mut key,
                        &mut actions,
                    );
                });
            egui::Panel::right("inspector")
                .resizable(false)
                .exact_size(320.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Inspector");
                    ui.label(format!(
                        "revision {revision}  can_undo {can_undo}  can_redo {can_redo}  scale {:.2}",
                        self.ui_scale
                    ));
                    if gateway.dirty() {
                        ui.label(UNSAVED_CHANGES_MESSAGE);
                    }
                    if play_active {
                        ui.label(PLAY_ACTIVE_MESSAGE);
                    }
                    if self.save_conflict {
                        ui.label(SAVE_CONFLICT_MESSAGE);
                    }
                    if let Some(note) = &self.status_note {
                        ui.label(note);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(can_undo, egui::Button::new("Undo"))
                            .clicked()
                            && let Some(id) = undo_id
                        {
                            actions.push((key(), UiAction::Undo { id, revision }));
                        }
                        if ui
                            .add_enabled(can_redo, egui::Button::new("Redo"))
                            .clicked()
                        {
                            actions.push((key(), UiAction::Redo { revision }));
                        }
                        if ui
                            .add_enabled(can_save, egui::Button::new("Save"))
                            .clicked()
                        {
                            actions.push((key(), UiAction::Save));
                        }
                        let play_label = if play_active { "Stop" } else { "Play" };
                        if ui.button(play_label).clicked() {
                            actions.push((key(), UiAction::SetPlay { active: !play_active }));
                        }
                    });
                    crate::ui_panels::draw_schema_status_row(
                        ui,
                        gateway.scene().schema_version,
                        play_active,
                        &mut key,
                        &mut actions,
                    );
                    crate::ui_panels::draw_zoom_cook_light_row(
                        ui,
                        &mut self.ui_scale,
                        &UI_SCALE_STEPS,
                        play_active,
                        scene3d_light_enabled,
                        &mut key,
                        &mut actions,
                    );
                    crate::ui_panels::draw_toolbar_extras(
                        ui,
                        &mut self.snap.enabled,
                        &mut self.show_debug_visuals,
                        play_active,
                        &mut key,
                        &mut actions,
                    );
                    if let Some(scene3d) = gateway.scene().scene3d.as_ref() {
                        crate::ui_physics3d::draw_scene_physics_controls(
                            ui,
                            scene3d,
                            &mut self.physics3d,
                            play_active,
                            &mut key,
                            &mut actions,
                        );
                    }
                    if let Some(body_id) = selected_body3d {
                        let Some(scene3d) = gateway.scene().scene3d.as_ref() else {
                            ui.label("nothing selected");
                            return;
                        };
                        let Some(body) = scene3d.bodies.iter().find(|b| b.id == body_id) else {
                            ui.label("nothing selected");
                            return;
                        };
                        let is_character = scene3d.character == body_id;
                        ui.add_enabled_ui(!play_active, |ui| {
                            ui.horizontal(|ui| {
                                for mode in [
                                    GizmoMode::Translate,
                                    GizmoMode::Rotate,
                                    GizmoMode::Scale,
                                ] {
                                    if ui
                                        .selectable_label(self.gizmo_mode == mode, mode.label())
                                        .clicked()
                                    {
                                        self.gizmo_mode = mode;
                                    }
                                }
                            });
                            let response = ui.add(egui::TextEdit::singleline(&mut self.name_buffer));
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (response.has_focus() || response.lost_focus())
                                && enter
                                && self.name_buffer != body.name
                            {
                                actions.push((
                                    key(),
                                    UiAction::SetBody3D {
                                        body_id,
                                        name: Some(self.name_buffer.clone()),
                                        center: None,
                                        half_extents: None,
                                        dynamic: None,
                                        rotation_xyzw: None,
                                        scale: None,
                                        shape: None,
                                    },
                                ));
                            }
                            ui.label("center");
                            let mut center = body.center;
                            for (axis, buffer) in self.translation_buffer.iter_mut().enumerate() {
                                let response = ui
                                    .add(egui::TextEdit::singleline(buffer).desired_width(80.0));
                                if response.lost_focus()
                                    && enter
                                    && let Ok(value) = buffer.parse::<f32>()
                                    && value.is_finite()
                                {
                                    center[axis] = value;
                                    actions.push((
                                        key(),
                                        UiAction::SetBody3D {
                                            body_id,
                                            name: None,
                                            center: Some(center),
                                            half_extents: None,
                                            dynamic: None,
                                            rotation_xyzw: None,
                                            scale: None,
                                            shape: None,
                                        },
                                    ));
                                }
                            }
                            ui.label("half_extents");
                            let mut extents = body.half_extents;
                            for (axis, buffer) in self.extents_buffer.iter_mut().enumerate() {
                                let response = ui
                                    .add(egui::TextEdit::singleline(buffer).desired_width(80.0));
                                if response.lost_focus()
                                    && enter
                                    && let Ok(value) = buffer.parse::<f32>()
                                    && value.is_finite()
                                    && value > 0.0
                                {
                                    extents[axis] = value;
                                    actions.push((
                                        key(),
                                        UiAction::SetBody3D {
                                            body_id,
                                            name: None,
                                            center: None,
                                            half_extents: Some(extents),
                                            dynamic: None,
                                            rotation_xyzw: None,
                                            scale: None,
                                            shape: None,
                                        },
                                    ));
                                }
                            }
                            ui.label("rotation (deg)");
                            let mut euler = quat_to_euler_deg(body.rotation_xyzw);
                            for (axis, buffer) in self.rotation_deg_buffer.iter_mut().enumerate() {
                                let response = ui
                                    .add(egui::TextEdit::singleline(buffer).desired_width(80.0));
                                if response.lost_focus()
                                    && enter
                                    && let Ok(value) = buffer.parse::<f32>()
                                    && value.is_finite()
                                {
                                    euler[axis] = value;
                                    actions.push((
                                        key(),
                                        UiAction::SetBody3D {
                                            body_id,
                                            name: None,
                                            center: None,
                                            half_extents: None,
                                            dynamic: None,
                                            rotation_xyzw: Some(euler_deg_to_quat(euler)),
                                            scale: None,
                                            shape: None,
                                        },
                                    ));
                                }
                            }
                            ui.label("scale");
                            let mut scale = body.scale;
                            for (axis, buffer) in self.scale_buffer.iter_mut().enumerate() {
                                let response = ui
                                    .add(egui::TextEdit::singleline(buffer).desired_width(80.0));
                                if response.lost_focus()
                                    && enter
                                    && let Ok(value) = buffer.parse::<f32>()
                                    && value.is_finite()
                                    && value > 0.0
                                {
                                    scale[axis] = value;
                                    actions.push((
                                        key(),
                                        UiAction::SetBody3D {
                                            body_id,
                                            name: None,
                                            center: None,
                                            half_extents: None,
                                            dynamic: None,
                                            rotation_xyzw: None,
                                            scale: Some(scale),
                                            shape: None,
                                        },
                                    ));
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.label("shape");
                                for (shape_opt, label) in [
                                    (ColliderShape3D::Box, "Box"),
                                    (ColliderShape3D::Capsule, "Capsule"),
                                    (ColliderShape3D::Sphere, "Sphere"),
                                ] {
                                    if ui.selectable_label(body.shape == shape_opt, label).clicked()
                                        && body.shape != shape_opt
                                    {
                                        actions.push((
                                            key(),
                                            UiAction::SetBody3D {
                                                body_id,
                                                name: None,
                                                center: None,
                                                half_extents: None,
                                                dynamic: None,
                                                rotation_xyzw: None,
                                                scale: None,
                                                shape: Some(shape_opt),
                                            },
                                        ));
                                    }
                                }
                            });
                            let mut dynamic = body.dynamic;
                            if ui
                                .add_enabled(!is_character, egui::Checkbox::new(&mut dynamic, "Dynamic"))
                                .changed()
                            {
                                actions.push((
                                    key(),
                                    UiAction::SetBody3D {
                                        body_id,
                                        name: None,
                                        center: None,
                                        half_extents: None,
                                        dynamic: Some(dynamic),
                                        rotation_xyzw: None,
                                        scale: None,
                                        shape: None,
                                    },
                                ));
                            }
                            if ui.button("Duplicate [Ctrl+D]").clicked() {
                                actions.push((
                                    key(),
                                    UiAction::CreateBody3D(crate::ui_panels::duplicate_body_input(
                                        body,
                                        is_character,
                                    )),
                                ));
                            }
                            crate::ui_physics3d::draw_body_physics_inspector(
                                ui,
                                body_id,
                                body,
                                &mut self.physics3d,
                                &mut key,
                                &mut actions,
                            );
                        });
                        return;
                    }
                    let Some(id) = selected else {
                        ui.label("nothing selected");
                        return;
                    };
                    ui.add_enabled_ui(!play_active, |ui| {
                        let response = ui.add(egui::TextEdit::singleline(&mut self.name_buffer));
                        let current = gateway
                            .scene()
                            .entities
                            .iter()
                            .find(|e| e.id == id)
                            .map(|e| e.name.clone())
                            .unwrap_or_default();
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (response.has_focus() || response.lost_focus())
                            && enter
                            && self.name_buffer != current
                        {
                            actions.push((
                                key(),
                                UiAction::Rename {
                                    entity: id,
                                    name: self.name_buffer.clone(),
                                },
                            ));
                        }
                        ui.label("translation");
                        let mut translation = gateway
                            .scene()
                            .entities
                            .iter()
                            .find(|e| e.id == id)
                            .map(|e| e.transform.translation)
                            .unwrap_or([0.0; 3]);
                        for (axis, buffer) in self.translation_buffer.iter_mut().enumerate() {
                            let response =
                                ui.add(egui::TextEdit::singleline(buffer).desired_width(80.0));
                            if response.lost_focus()
                                && enter
                                && let Ok(value) = buffer.parse::<f32>()
                                && value.is_finite()
                            {
                                translation[axis] = value;
                                actions.push((
                                    key(),
                                    UiAction::SetTransform {
                                        entity: id,
                                        translation,
                                    },
                                ));
                            }
                        }
                        if ui.button("Delete").clicked() {
                            actions.push((key(), UiAction::Delete { entity: id }));
                        }
                    });
                    });
                });
        });
        self.key_counter = next_key;
        self.entity_counter = next_entity;
        (actions, output)
    }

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
                    self.status_note = Some(if report.changed {
                        format!(
                            "Schema upgraded v{} → v{} (Save to write .bak + scene)",
                            report.from_version, report.to_version
                        )
                    } else {
                        format!("Schema already v{}", report.to_version)
                    });
                }
                UiAction::CookCache
                | UiAction::NewEmpty3dProject
                | UiAction::ExportStandaloneZip => {
                    // Handled by host window with access to project root.
                }
                UiAction::Save => match gateway.save(Actor::Gui, session, scene, revision, key) {
                    Ok(_) => self.save_conflict = false,
                    Err(error) => {
                        if error == GatewayError::FileConflict {
                            self.save_conflict = true;
                        }
                        return Err(error);
                    }
                },
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) use crate::ui_harness as harness;

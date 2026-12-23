//! Right dockable Inspector panel with colored X/Y/Z `DragValue` chips,
//! Undo coalescing on drag, reset buttons, collapsible sections, and SI physics.

use crate::ui::drag_undo::{DragField, DragUndoCoalescer};
use crate::ui::theme::{axis_color, axis_letter, colors, panel_frame};
use crate::ui::{
    PLAY_ACTIVE_MESSAGE, SAVE_CONFLICT_MESSAGE, UNSAVED_CHANGES_MESSAGE, UiAction,
    euler_deg_to_quat, quat_to_euler_deg,
};
use luxury_scene::{Body3DDocument, ColliderShape3D, CommandGateway, Uuid};

pub const UI_SCALE_STEPS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

pub struct InspectorState<'a> {
    pub selected_entity: Option<Uuid>,
    pub selected_body3d: Option<Uuid>,
    pub snap_enabled: &'a mut bool,
    pub show_debug_visuals: &'a mut bool,
    pub ui_scale: &'a mut f32,
    pub name_buffer: &'a mut String,
    pub translation_buffer: &'a mut [String; 3],
    pub extents_buffer: &'a mut [String; 3],
    pub rotation_deg_buffer: &'a mut [String; 3],
    pub scale_buffer: &'a mut [String; 3],
    pub physics3d: &'a mut crate::ui_physics3d::Physics3dBuffers,
    pub drag_undo: &'a mut DragUndoCoalescer,
    pub status_note: Option<&'a str>,
    pub save_conflict: bool,
    pub panel_width: f32,
}

/// Draws a single colored X/Y/Z `DragValue` row with Reset button and Undo coalescing.
///
/// While dragging, deltas update the live `DragUndoCoalescer` preview without pushing
/// intermediate commands to `CommandGateway`. When released, a single `UiAction` is emitted.
/// Keyboard text entry + `Enter` commits directly as one `UiAction`.
#[allow(clippy::too_many_arguments)]
fn draw_vec3_row(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    target_id: Uuid,
    field: DragField,
    base_value: [f32; 3],
    default_reset: [f32; 3],
    speed: f32,
    min_value: Option<f32>,
    drag_undo: &mut DragUndoCoalescer,
    buffers: &mut [String; 3],
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let mut working = drag_undo.preview(target_id, field).unwrap_or(base_value);
    let mut any_drag_started = false;
    let mut any_dragged = false;
    let mut any_drag_stopped = false;
    let mut typed_commit = false;
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .small()
                .color(colors::TEXT_SECONDARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("Reset")
                .on_hover_text(format!("Reset {label}"))
                .clicked()
                && base_value != default_reset
            {
                emit_vec3_action(target_id, field, default_reset, key, actions);
            }
        });
    });

    let chip_w = ((ui.available_width() - 56.0) / 3.0).clamp(40.0, 90.0);
    ui.horizontal(|ui| {
        for (axis, slot) in working.iter_mut().enumerate() {
            let chip_color = axis_color(axis);
            ui.label(
                egui::RichText::new(axis_letter(axis))
                    .small()
                    .strong()
                    .color(chip_color),
            );
            let mut dv = egui::DragValue::new(slot)
                .speed(speed)
                .custom_formatter(|n, _| {
                    if n.abs() < 1e-6 {
                        "0".to_owned()
                    } else {
                        let s = format!("{n:.3}");
                        s.trim_end_matches('0').trim_end_matches('.').to_owned()
                    }
                });
            if let Some(min_v) = min_value {
                dv = dv.range(min_v..=1_000_000.0);
            }
            let resp = ui
                .push_id((id_salt, axis), |ui| ui.add_sized([chip_w, 22.0], dv))
                .inner;
            if resp.drag_started() {
                any_drag_started = true;
            }
            if resp.dragged() {
                any_dragged = true;
            }
            if resp.drag_stopped() {
                any_drag_stopped = true;
            }
            if resp.changed() {
                changed = true;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                typed_commit = true;
            }
        }
    });

    if any_drag_started {
        drag_undo.begin(target_id, field, base_value);
    }
    if any_dragged || (changed && drag_undo.matches(target_id, field)) {
        if !drag_undo.matches(target_id, field) {
            drag_undo.begin(target_id, field, base_value);
        }
        drag_undo.update(target_id, field, working);
        for (i, v) in working.iter().enumerate() {
            buffers[i] = v.to_string();
        }
    }
    if any_drag_stopped {
        if let Some(action) = drag_undo.commit() {
            actions.push((key(), action));
        }
    } else if (typed_commit || (changed && !drag_undo.matches(target_id, field)))
        && working.iter().all(|v| v.is_finite())
        && working != base_value
    {
        emit_vec3_action(target_id, field, working, key, actions);
        for (i, v) in working.iter().enumerate() {
            buffers[i] = v.to_string();
        }
    }
}

fn emit_vec3_action(
    target_id: Uuid,
    field: DragField,
    value: [f32; 3],
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let action = match field {
        DragField::BodyCenter => UiAction::SetBody3D {
            body_id: target_id,
            name: None,
            center: Some(value),
            half_extents: None,
            dynamic: None,
            rotation_xyzw: None,
            scale: None,
            shape: None,
        },
        DragField::BodyHalfExtents => UiAction::SetBody3D {
            body_id: target_id,
            name: None,
            center: None,
            half_extents: Some(value.map(|v| v.max(0.01))),
            dynamic: None,
            rotation_xyzw: None,
            scale: None,
            shape: None,
        },
        DragField::BodyRotationDeg => UiAction::SetBody3D {
            body_id: target_id,
            name: None,
            center: None,
            half_extents: None,
            dynamic: None,
            rotation_xyzw: Some(euler_deg_to_quat(value)),
            scale: None,
            shape: None,
        },
        DragField::BodyScale => UiAction::SetBody3D {
            body_id: target_id,
            name: None,
            center: None,
            half_extents: None,
            dynamic: None,
            rotation_xyzw: None,
            scale: Some(value.map(|v| v.max(0.01))),
            shape: None,
        },
        DragField::EntityTranslation => UiAction::SetTransform {
            entity: target_id,
            translation: value,
        },
    };
    actions.push((key(), action));
}

pub fn draw_inspector_panel(
    ui: &mut egui::Ui,
    gateway: &CommandGateway,
    s: InspectorState<'_>,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let screen_w = ui.ctx().content_rect().width();
    let effective_default = if screen_w < 960.0 {
        s.panel_width.min(268.0)
    } else {
        s.panel_width
    };
    let play_active = gateway.play_active();
    let revision = gateway.revision();
    let can_undo = gateway.top_undo_id().is_some() && !play_active;
    let can_redo = gateway.redo_depth() > 0 && !play_active;
    let scene3d_light_enabled = gateway
        .scene()
        .scene3d
        .as_ref()
        .map(|sc| sc.light.is_some());

    egui::Panel::right("inspector")
        .resizable(true)
        .default_size(effective_default)
        .min_size(240.0)
        .max_size(500.0)
        .frame(panel_frame())
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("inspector_scroll")
                .show(ui, |ui| {
                    ui.heading("Inspector");
                    ui.label(
                        egui::RichText::new(format!(
                            "rev {revision}  undo {can_undo}  redo {can_redo}  scale {:.2}",
                            *s.ui_scale
                        ))
                        .small()
                        .monospace()
                        .color(colors::TEXT_MUTED),
                    );
                    if gateway.dirty() {
                        ui.label(
                            egui::RichText::new(UNSAVED_CHANGES_MESSAGE)
                                .small()
                                .color(colors::DIRTY_DOT),
                        );
                    }
                    if play_active {
                        ui.label(
                            egui::RichText::new(PLAY_ACTIVE_MESSAGE)
                                .small()
                                .strong()
                                .color(colors::WARN),
                        );
                    }
                    if s.save_conflict {
                        ui.label(
                            egui::RichText::new(SAVE_CONFLICT_MESSAGE)
                                .small()
                                .color(colors::ERROR),
                        );
                    }
                    if let Some(note) = s.status_note {
                        ui.label(
                            egui::RichText::new(note)
                                .small()
                                .color(colors::TEXT_SECONDARY),
                        );
                    }

                    crate::ui_panels::draw_schema_status_row(
                        ui,
                        gateway.scene().schema_version,
                        play_active,
                        key,
                        actions,
                    );
                    crate::ui_panels::draw_zoom_cook_light_row(
                        ui,
                        s.ui_scale,
                        &UI_SCALE_STEPS,
                        play_active,
                        scene3d_light_enabled,
                        key,
                        actions,
                    );
                    crate::ui_panels::draw_toolbar_extras(
                        ui,
                        s.snap_enabled,
                        s.show_debug_visuals,
                        play_active,
                        key,
                        actions,
                    );

                    if let Some(scene3d) = gateway.scene().scene3d.as_ref() {
                        crate::ui_physics3d::draw_scene_physics_controls(
                            ui,
                            scene3d,
                            s.physics3d,
                            play_active,
                            key,
                            actions,
                        );
                    }

                    ui.separator();

                    if let Some(body_id) = s.selected_body3d {
                        let Some(scene3d) = gateway.scene().scene3d.as_ref() else {
                            ui.label("nothing selected");
                            return;
                        };
                        let Some(body) = scene3d.bodies.iter().find(|b| b.id == body_id) else {
                            ui.label("nothing selected");
                            return;
                        };
                        draw_body3d_inspector(
                            ui,
                            body_id,
                            body,
                            scene3d.character == body_id,
                            play_active,
                            s,
                            key,
                            actions,
                        );
                        return;
                    }

                    if let Some(id) = s.selected_entity {
                        draw_entity_inspector(ui, gateway, id, play_active, s, key, actions);
                        return;
                    }

                    ui.label(
                        egui::RichText::new("nothing selected")
                            .color(colors::TEXT_MUTED)
                            .italics(),
                    );
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_body3d_inspector(
    ui: &mut egui::Ui,
    body_id: Uuid,
    body: &Body3DDocument,
    is_character: bool,
    play_active: bool,
    s: InspectorState<'_>,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_enabled_ui(!play_active, |ui| {
        let name_resp = ui.add(
            egui::TextEdit::singleline(s.name_buffer)
                .desired_width(f32::INFINITY)
                .hint_text("Body name"),
        );
        if (name_resp.has_focus() || name_resp.lost_focus()) && enter && *s.name_buffer != body.name
        {
            actions.push((
                key(),
                UiAction::SetBody3D {
                    body_id,
                    name: Some(s.name_buffer.clone()),
                    center: None,
                    half_extents: None,
                    dynamic: None,
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                },
            ));
        }

        egui::CollapsingHeader::new(
            egui::RichText::new("Transform")
                .strong()
                .color(colors::TEXT_PRIMARY),
        )
        .default_open(true)
        .show(ui, |ui| {
            draw_vec3_row(
                ui,
                "body_center",
                "center",
                body_id,
                DragField::BodyCenter,
                body.center,
                [0.0, 0.0, 0.0],
                0.05,
                None,
                s.drag_undo,
                s.translation_buffer,
                key,
                actions,
            );
            draw_vec3_row(
                ui,
                "body_extents",
                "half_extents",
                body_id,
                DragField::BodyHalfExtents,
                body.half_extents,
                [0.5, 0.5, 0.5],
                0.02,
                Some(0.01),
                s.drag_undo,
                s.extents_buffer,
                key,
                actions,
            );
            let euler = quat_to_euler_deg(body.rotation_xyzw);
            draw_vec3_row(
                ui,
                "body_rot",
                "rotation (deg)",
                body_id,
                DragField::BodyRotationDeg,
                euler,
                [0.0, 0.0, 0.0],
                0.5,
                None,
                s.drag_undo,
                s.rotation_deg_buffer,
                key,
                actions,
            );
            draw_vec3_row(
                ui,
                "body_scale",
                "scale",
                body_id,
                DragField::BodyScale,
                body.scale,
                [1.0, 1.0, 1.0],
                0.02,
                Some(0.01),
                s.drag_undo,
                s.scale_buffer,
                key,
                actions,
            );
        });

        egui::CollapsingHeader::new(
            egui::RichText::new("Collider & Body")
                .strong()
                .color(colors::TEXT_PRIMARY),
        )
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("shape");
                for (shape_opt, label) in [
                    (ColliderShape3D::Box, "Box"),
                    (ColliderShape3D::Capsule, "Capsule"),
                    (ColliderShape3D::Sphere, "Sphere"),
                ] {
                    if ui
                        .selectable_label(body.shape == shape_opt, label)
                        .clicked()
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
            ui.horizontal(|ui| {
                if ui.button("Duplicate [Ctrl+D]").clicked() {
                    actions.push((
                        key(),
                        UiAction::CreateBody3D(crate::ui_panels::duplicate_body_input(
                            body,
                            is_character,
                        )),
                    ));
                }
            });
        });

        crate::ui_physics3d::draw_body_physics_inspector(
            ui,
            body_id,
            body,
            s.physics3d,
            key,
            actions,
        );
    });
}

fn draw_entity_inspector(
    ui: &mut egui::Ui,
    gateway: &CommandGateway,
    id: Uuid,
    play_active: bool,
    s: InspectorState<'_>,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    ui.add_enabled_ui(!play_active, |ui| {
        let response = ui.add(
            egui::TextEdit::singleline(s.name_buffer)
                .desired_width(f32::INFINITY)
                .hint_text("Entity name"),
        );
        let current = gateway
            .scene()
            .entities
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (response.has_focus() || response.lost_focus()) && enter && *s.name_buffer != current {
            actions.push((
                key(),
                UiAction::Rename {
                    entity: id,
                    name: s.name_buffer.clone(),
                },
            ));
        }
        let translation = gateway
            .scene()
            .entities
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.transform.translation)
            .unwrap_or([0.0; 3]);
        draw_vec3_row(
            ui,
            "ent_trans",
            "translation",
            id,
            DragField::EntityTranslation,
            translation,
            [0.0, 0.0, 0.0],
            0.25,
            None,
            s.drag_undo,
            s.translation_buffer,
            key,
            actions,
        );
        ui.add_space(6.0);
        if ui.button("Delete").clicked() {
            actions.push((key(), UiAction::Delete { entity: id }));
        }
    });
}

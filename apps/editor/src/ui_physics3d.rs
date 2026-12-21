//! SI Physics Inspector helpers for 3D bodies and atmospheric/gravity controls (Schema 10).
use crate::ui::UiAction;
use luxury_scene::{Body3DDocument, PhysicsMaterialPreset, Scene3D, Uuid};

#[derive(Debug, Default)]
pub struct Physics3dBuffers {
    pub mass_buffer: String,
    pub restitution_buffer: String,
    pub friction_static_buffer: String,
    pub friction_kinetic_buffer: String,
    pub gravity_buffer: String,
    pub air_density_buffer: String,
}

impl Physics3dBuffers {
    pub fn load_body(&mut self, body: &Body3DDocument) {
        self.mass_buffer = body.mass_kg.map(|m| format!("{m:.3}")).unwrap_or_default();
        self.restitution_buffer = body
            .restitution
            .map(|e| format!("{e:.3}"))
            .unwrap_or_default();
        if let Some([mu_s, mu_k]) = body.friction {
            self.friction_static_buffer = format!("{mu_s:.3}");
            self.friction_kinetic_buffer = format!("{mu_k:.3}");
        } else {
            self.friction_static_buffer.clear();
            self.friction_kinetic_buffer.clear();
        }
    }

    pub fn load_scene(&mut self, scene3d: &Scene3D) {
        self.gravity_buffer = format!("{:.5}", scene3d.gravity);
        self.air_density_buffer = scene3d
            .air_density
            .map(|rho| format!("{rho:.3}"))
            .unwrap_or_default();
    }

    pub fn clear_body(&mut self) {
        self.mass_buffer.clear();
        self.restitution_buffer.clear();
        self.friction_static_buffer.clear();
        self.friction_kinetic_buffer.clear();
    }
}

/// Draws scene-wide Earth SI environment controls (`gravity` m/s², `air_density` kg/m³).
pub fn draw_scene_physics_controls(
    ui: &mut egui::Ui,
    scene3d: &Scene3D,
    buffers: &mut Physics3dBuffers,
    play_active: bool,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    if buffers.gravity_buffer.is_empty() {
        buffers.load_scene(scene3d);
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_enabled_ui(!play_active, |ui| {
        ui.horizontal(|ui| {
            ui.label("g (m/s^2)");
            let resp =
                ui.add(egui::TextEdit::singleline(&mut buffers.gravity_buffer).desired_width(64.0));
            if resp.lost_focus()
                && enter
                && let Ok(g) = buffers.gravity_buffer.trim().parse::<f32>()
                && g.is_finite()
                && (0.0..=1e6).contains(&g)
            {
                actions.push((
                    key(),
                    UiAction::SetScene3DPhysics {
                        gravity: Some(g),
                        air_density: None,
                    },
                ));
            }
            if ui.small_button("Earth").clicked() {
                actions.push((
                    key(),
                    UiAction::SetScene3DPhysics {
                        gravity: Some(9.80665),
                        air_density: None,
                    },
                ));
            }
        });
        ui.horizontal(|ui| {
            ui.label("air (kg/m^3)");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut buffers.air_density_buffer).desired_width(56.0),
            );
            if resp.lost_focus()
                && enter
                && let Ok(rho) = buffers.air_density_buffer.trim().parse::<f32>()
                && rho.is_finite()
                && (0.0..=1e4).contains(&rho)
            {
                actions.push((
                    key(),
                    UiAction::SetScene3DPhysics {
                        gravity: None,
                        air_density: Some(Some(rho)),
                    },
                ));
            }
            if ui.small_button("1.225").clicked() {
                actions.push((
                    key(),
                    UiAction::SetScene3DPhysics {
                        gravity: None,
                        air_density: Some(None),
                    },
                ));
            }
            if ui.small_button("Vacuum").clicked() {
                actions.push((
                    key(),
                    UiAction::SetScene3DPhysics {
                        gravity: None,
                        air_density: Some(Some(0.0)),
                    },
                ));
            }
        });
    });
}

/// Draws per-body Schema 10 SI material preset, mass (kg), restitution, and Coulomb friction.
pub fn draw_body_physics_inspector(
    ui: &mut egui::Ui,
    body_id: Uuid,
    body: &Body3DDocument,
    buffers: &mut Physics3dBuffers,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.separator();
    ui.label("Physics (SI)");
    ui.horizontal_wrapped(|ui| {
        ui.label("material");
        if ui
            .selectable_label(body.material.is_none(), "Auto")
            .clicked()
            && body.material.is_some()
        {
            actions.push((
                key(),
                UiAction::SetBody3DPhysics {
                    body_id,
                    material: Some(None),
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
            ));
        }
        for preset in PhysicsMaterialPreset::ALL {
            if ui
                .selectable_label(body.material == Some(preset), preset.label())
                .clicked()
                && body.material != Some(preset)
            {
                actions.push((
                    key(),
                    UiAction::SetBody3DPhysics {
                        body_id,
                        material: Some(Some(preset)),
                        mass_kg: None,
                        restitution: None,
                        friction: None,
                    },
                ));
            }
        }
    });

    ui.horizontal(|ui| {
        ui.label("mass_kg");
        let resp = ui.add(egui::TextEdit::singleline(&mut buffers.mass_buffer).desired_width(68.0));
        if resp.lost_focus() && enter {
            let trimmed = buffers.mass_buffer.trim();
            if trimmed.is_empty() && body.mass_kg.is_some() {
                actions.push((
                    key(),
                    UiAction::SetBody3DPhysics {
                        body_id,
                        material: None,
                        mass_kg: Some(None),
                        restitution: None,
                        friction: None,
                    },
                ));
            } else if let Ok(m) = trimmed.parse::<f32>()
                && m.is_finite()
                && (1e-3..=1e9).contains(&m)
            {
                actions.push((
                    key(),
                    UiAction::SetBody3DPhysics {
                        body_id,
                        material: None,
                        mass_kg: Some(Some(m)),
                        restitution: None,
                        friction: None,
                    },
                ));
            }
        }
        if body.mass_kg.is_some() && ui.small_button("Auto").clicked() {
            actions.push((
                key(),
                UiAction::SetBody3DPhysics {
                    body_id,
                    material: None,
                    mass_kg: Some(None),
                    restitution: None,
                    friction: None,
                },
            ));
        }
    });

    ui.horizontal(|ui| {
        ui.label("restitution");
        let resp =
            ui.add(egui::TextEdit::singleline(&mut buffers.restitution_buffer).desired_width(60.0));
        if resp.lost_focus() && enter {
            let trimmed = buffers.restitution_buffer.trim();
            if trimmed.is_empty() && body.restitution.is_some() {
                actions.push((
                    key(),
                    UiAction::SetBody3DPhysics {
                        body_id,
                        material: None,
                        mass_kg: None,
                        restitution: Some(None),
                        friction: None,
                    },
                ));
            } else if let Ok(e) = trimmed.parse::<f32>()
                && e.is_finite()
                && (0.0..=1.0).contains(&e)
            {
                actions.push((
                    key(),
                    UiAction::SetBody3DPhysics {
                        body_id,
                        material: None,
                        mass_kg: None,
                        restitution: Some(Some(e)),
                        friction: None,
                    },
                ));
            }
        }
        if body.restitution.is_some() && ui.small_button("Auto").clicked() {
            actions.push((
                key(),
                UiAction::SetBody3DPhysics {
                    body_id,
                    material: None,
                    mass_kg: None,
                    restitution: Some(None),
                    friction: None,
                },
            ));
        }
    });

    ui.horizontal(|ui| {
        ui.label("mu_s / mu_k");
        let r_s = ui.add(
            egui::TextEdit::singleline(&mut buffers.friction_static_buffer).desired_width(48.0),
        );
        let r_k = ui.add(
            egui::TextEdit::singleline(&mut buffers.friction_kinetic_buffer).desired_width(48.0),
        );
        if (r_s.lost_focus() || r_k.lost_focus())
            && enter
            && let (Ok(mu_s), Ok(mu_k)) = (
                buffers.friction_static_buffer.trim().parse::<f32>(),
                buffers.friction_kinetic_buffer.trim().parse::<f32>(),
            )
            && mu_s.is_finite()
            && mu_k.is_finite()
            && mu_k >= 0.0
            && mu_s >= mu_k
            && mu_s <= 10.0
        {
            actions.push((
                key(),
                UiAction::SetBody3DPhysics {
                    body_id,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: Some(Some([mu_s, mu_k])),
                },
            ));
        }
        if body.friction.is_some() && ui.small_button("Auto").clicked() {
            actions.push((
                key(),
                UiAction::SetBody3DPhysics {
                    body_id,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: Some(None),
                },
            ));
        }
    });
}

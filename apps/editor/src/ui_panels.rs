//! Compact UI panel helpers for Asset Browser (`.gltf` / `.wav` inspection &
//! drag/click placement), grid snap / debug toggles, and project/export toolbar.
use crate::ui::UiAction;
use luxury_scene::{
    AssetBinding, Body3DDocument, Body3DInput, ColliderShape3D, CommandGateway, Uuid,
};

/// Builds a valid duplicated `Body3DInput` shifted along `+X` with a fresh ID.
pub fn duplicate_body_input(body: &Body3DDocument, is_character: bool) -> Body3DInput {
    Body3DInput {
        body_id: Uuid::new_v4(),
        name: format!("{} Copy", body.name),
        half_extents: body.half_extents,
        center: [body.center[0] + 1.25, body.center[1], body.center[2]],
        dynamic: if is_character { false } else { body.dynamic },
        asset: body.asset,
        rotation_xyzw: body.rotation_xyzw,
        scale: body.scale,
        shape: body.shape,
        active: body.active,
        tags: body.tags.clone(),
        mover: body.mover.clone(),
        material: body.material,
        mass_kg: body.mass_kg,
        restitution: body.restitution,
        friction: body.friction,
    }
}

/// Renders editor toolbar controls for Grid Snap, Debug Visualizers (`F3`),
/// `New 3D Project`, and `Export ZIP`.
pub fn draw_toolbar_extras(
    ui: &mut egui::Ui,
    snap_enabled: &mut bool,
    show_debug_visuals: &mut bool,
    play_active: bool,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    ui.horizontal(|ui| {
        ui.checkbox(snap_enabled, "Snap");
        ui.checkbox(show_debug_visuals, "Debug [F3]");
        if ui
            .add_enabled(!play_active, egui::Button::new("New 3D"))
            .clicked()
        {
            actions.push((key(), UiAction::NewEmpty3dProject));
        }
        if ui
            .add_enabled(!play_active, egui::Button::new("Export ZIP"))
            .clicked()
        {
            actions.push((key(), UiAction::ExportStandaloneZip));
        }
    });
}

/// Renders the current scene schema version badge and an explicit upgrade
/// button when the loaded scene uses an older supported schema (`< SCENE_SCHEMA_VERSION`).
pub fn draw_schema_status_row(
    ui: &mut egui::Ui,
    schema_version: u32,
    play_active: bool,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let latest = luxury_scene::SCENE_SCHEMA_VERSION;
    ui.horizontal(|ui| {
        ui.label(format!("Schema v{schema_version}"));
        if schema_version < latest
            && ui
                .add_enabled(
                    !play_active,
                    egui::Button::new(format!("Upgrade -> v{latest}")),
                )
                .clicked()
        {
            actions.push((key(), UiAction::MigrateSchema));
        }
    });
}

/// Renders zoom, cache cook, and global 3D directional light controls.
pub fn draw_zoom_cook_light_row(
    ui: &mut egui::Ui,
    ui_scale: &mut f32,
    scale_steps: &[f32],
    play_active: bool,
    scene3d_light_enabled: Option<bool>,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    ui.horizontal(|ui| {
        if ui.button("Zoom -").clicked() {
            let idx = scale_steps
                .iter()
                .position(|&s| (s - *ui_scale).abs() < 0.01)
                .unwrap_or(1);
            *ui_scale = scale_steps[idx.saturating_sub(1)];
            ui.ctx().set_zoom_factor(*ui_scale);
        }
        if ui.button("Zoom +").clicked() {
            let idx = scale_steps
                .iter()
                .position(|&s| (s - *ui_scale).abs() < 0.01)
                .unwrap_or(1);
            *ui_scale = scale_steps[(idx + 1).min(scale_steps.len() - 1)];
            ui.ctx().set_zoom_factor(*ui_scale);
        }
        if ui
            .add_enabled(!play_active, egui::Button::new("Cook Cache"))
            .clicked()
        {
            actions.push((key(), UiAction::CookCache));
        }
        if let Some(mut light_on) = scene3d_light_enabled {
            let response =
                ui.add_enabled(!play_active, egui::Checkbox::new(&mut light_on, "3D Light"));
            if response.changed() {
                actions.push((key(), UiAction::SetLight3D { enabled: light_on }));
            }
        }
    });
}

/// Renders the project's `.gltf` and `.wav` assets in the Hierarchy panel with
/// one-click placement into the active 3D scene, plus live scene budget audit and Snap-to-Terrain.
#[allow(clippy::too_many_arguments)]
pub fn draw_asset_browser(
    ui: &mut egui::Ui,
    gateway: &CommandGateway,
    selected_body3d: Option<Uuid>,
    play_active: bool,
    has_scene3d: bool,
    world_brush: &mut crate::world_tools::WorldBrushState,
    next_id_counter: &mut u64,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    if !has_scene3d {
        return;
    }
    ui.separator();
    ui.heading("Assets & Create");
    if ui
        .add_enabled(!play_active, egui::Button::new("+ Box Body"))
        .clicked()
    {
        *next_id_counter += 1;
        actions.push((
            key(),
            UiAction::CreateBody3D(Body3DInput {
                body_id: Uuid::new_v4(),
                name: format!("Box {}", *next_id_counter),
                half_extents: [0.5, 0.5, 0.5],
                center: [0.0, 1.5, 0.0],
                dynamic: false,
                asset: None,
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                shape: ColliderShape3D::Box,
                active: true,
                tags: Vec::new(),
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }),
        ));
    }
    for model in gateway.models() {
        let Some((node_idx, _)) = model
            .model
            .nodes
            .iter()
            .enumerate()
            .find(|(_, n)| n.mesh.is_some())
            .or_else(|| model.model.nodes.iter().enumerate().next())
        else {
            continue;
        };
        ui.horizontal(|ui| {
            ui.label(format!("[glTF] {}", model.path));
            if ui
                .add_enabled(!play_active, egui::Button::new("+ Place"))
                .clicked()
            {
                *next_id_counter += 1;
                actions.push((
                    key(),
                    UiAction::CreateBody3D(Body3DInput {
                        body_id: Uuid::new_v4(),
                        name: format!("Mesh_{}", *next_id_counter),
                        half_extents: [0.5, 0.5, 0.5],
                        center: [0.0, 1.5, 0.0],
                        dynamic: false,
                        asset: Some(AssetBinding {
                            asset_id: model.id,
                            node: node_idx,
                        }),
                        rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                        scale: [1.0, 1.0, 1.0],
                        shape: ColliderShape3D::Box,
                        active: true,
                        tags: Vec::new(),
                        mover: None,
                        material: None,
                        mass_kg: None,
                        restitution: None,
                        friction: None,
                    }),
                ));
            }
        });
    }
    for audio in gateway.audio() {
        ui.label(format!(
            "[WAV] {} ({}Hz {}ch)",
            audio.id, audio.wav.sample_rate, audio.wav.channels
        ));
    }
    ui.separator();
    ui.small(format!(
        "World Brushes ({}): {}",
        crate::world_tools::TerrainBrushKind::ALL_LABELS.len(),
        crate::world_tools::supported_brushes_summary()
    ));
    if let Some(s3d) = gateway.scene().scene3d.as_ref() {
        let audit = luxury_mcp::audit_scene_budgets(s3d);
        let status = if audit.passed { "PASS" } else { "WARN" };
        ui.small(format!(
            "Budget {status}: bodies={} dyn={} lights={} terrain={} water={}",
            audit.body_count,
            audit.dynamic_count,
            audit.light_count,
            audit.has_terrain,
            audit.water_count
        ));
        if let Some(terrain) = s3d.terrain.as_ref() {
            let focus_xz = selected_body3d
                .and_then(|id| s3d.bodies.iter().find(|b| b.id == id))
                .map(|b| [b.center[0], b.center[2]])
                .unwrap_or_else(|| {
                    [
                        terrain.origin[0] + (terrain.grid_width as f32 * terrain.cell_size_m) * 0.5,
                        terrain.origin[2] + (terrain.grid_depth as f32 * terrain.cell_size_m) * 0.5,
                    ]
                });
            let focus_y = crate::world_tools::sample_terrain_y(terrain, focus_xz[0], focus_xz[1]);

            ui.horizontal_wrapped(|ui| {
                for (idx, label) in crate::world_tools::TerrainBrushKind::ALL_LABELS
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut world_brush.brush_idx, idx, *label);
                }
            });
            ui.horizontal(|ui| {
                ui.label("R");
                ui.add(
                    egui::DragValue::new(&mut world_brush.radius_m)
                        .speed(0.5)
                        .range(2.0..=64.0)
                        .suffix("m"),
                );
                ui.label("Str");
                ui.add(
                    egui::DragValue::new(&mut world_brush.strength)
                        .speed(0.1)
                        .range(0.1..=10.0),
                );
                ui.label("Splat");
                ui.add(egui::DragValue::new(&mut world_brush.splat_layer).range(0..=7));
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!play_active, egui::Button::new("Apply Brush"))
                    .clicked()
                {
                    let mut next = terrain.clone();
                    let kind = world_brush.brush_kind(focus_y - terrain.origin[1]);
                    crate::world_tools::apply_terrain_brush(
                        &mut next,
                        focus_xz,
                        world_brush.radius_m,
                        world_brush.strength,
                        kind,
                    );
                    actions.push((key(), UiAction::SetTerrain3D(Some(Box::new(next)))));
                }
                if ui
                    .add_enabled(!play_active, egui::Button::new("Paint Splat"))
                    .clicked()
                {
                    let mut next = terrain.clone();
                    let expected = (next.grid_width * next.grid_depth) as usize;
                    if next.splat_weights.len() < expected {
                        next.splat_weights
                            .resize(expected, [255, 0, 0, 0, 0, 0, 0, 0]);
                    }
                    crate::world_tools::paint_terrain_splat(
                        &mut next,
                        focus_xz,
                        world_brush.radius_m,
                        world_brush.splat_layer.min(7),
                        (world_brush.strength * 0.25).clamp(0.05, 1.0),
                    );
                    actions.push((key(), UiAction::SetTerrain3D(Some(Box::new(next)))));
                }
                if ui
                    .add_enabled(!play_active, egui::Button::new("Carve Road"))
                    .clicked()
                {
                    let mut next = terrain.clone();
                    let r = world_brush.radius_m.max(4.0);
                    let spline = crate::world_tools::SplineCurve {
                        kind: crate::world_tools::SplineKind::Road,
                        control_points: vec![
                            [focus_xz[0] - r, focus_y, focus_xz[1]],
                            [focus_xz[0], focus_y, focus_xz[1]],
                            [focus_xz[0] + r, focus_y, focus_xz[1]],
                        ],
                        width_m: (r * 0.45).clamp(2.5, 12.0),
                    };
                    crate::world_tools::carve_spline_into_terrain(&mut next, &spline);
                    actions.push((key(), UiAction::SetTerrain3D(Some(Box::new(next)))));
                }
                if ui.button("Scatter Foliage").clicked() {
                    let placements = crate::world_tools::scatter_foliage_brush(
                        terrain,
                        focus_xz,
                        world_brush.radius_m,
                        24,
                        38.0,
                        0xA4A4_0001_u64.wrapping_add(*next_id_counter),
                    );
                    world_brush.last_scattered = placements.len();
                }
            });
            if world_brush.last_scattered > 0 {
                ui.small(format!(
                    "Foliage scatter preview: {} stems",
                    world_brush.last_scattered
                ));
            }
            if let Some(body_id) = selected_body3d
                && let Some(body) = s3d.bodies.iter().find(|b| b.id == body_id)
                && ui
                    .add_enabled(!play_active, egui::Button::new("Snap Selected to Terrain"))
                    .clicked()
            {
                let mut snapped = body.clone();
                crate::world_tools::snap_body_to_terrain(&mut snapped, terrain);
                actions.push((
                    key(),
                    UiAction::SetBody3D {
                        body_id,
                        name: None,
                        center: Some(snapped.center),
                        half_extents: None,
                        dynamic: None,
                        rotation_xyzw: None,
                        scale: None,
                        shape: None,
                    },
                ));
            }
        }
    }
}

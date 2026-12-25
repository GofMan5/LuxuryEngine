//! Editor UI coordinator, `UiAction` gateway boundary, and panel wiring.

mod apply;
pub mod browser;
pub mod command_palette;
pub mod console;
pub mod drag_undo;
pub mod inspector;
pub mod layout;
pub mod outliner;
pub mod shortcuts;
pub mod theme;
pub mod toolbar;
pub mod viewport_hud;

use crate::picking3d::{GizmoMode, GizmoSpace};
use crate::viewport_cam::GridSnap;
use egui::{Context, FullOutput, RawInput};
use luxury_scene::{Body3DInput, ColliderShape3D, CommandGateway, PhysicsMaterialPreset, Uuid};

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
    /// Trigger immediate hot-reload check of project assets and scene files.
    ReloadAssets,
    /// Accept an externally modified `main.scene.json` after conflict confirmation.
    AcceptExternalScene,
    /// Dismiss external scene change banner and keep local edits.
    KeepLocalScene,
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
    pub gizmo_space: GizmoSpace,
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
    pub layout: layout::EditorLayout,
    pub outliner: outliner::OutlinerState,
    pub browser: browser::BrowserState,
    pub console: console::ConsoleLog,
    pub telemetry: console::EditorTelemetry,
    pub palette: command_palette::PaletteState,
    pub drag_undo: drag_undo::DragUndoCoalescer,
    pub play_paused: bool,
    pub pending_step: bool,
    pub pending_focus: bool,
    pub external_scene_conflict: Option<String>,
    theme_initialized: bool,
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
            gizmo_space: GizmoSpace::World,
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
            layout: layout::EditorLayout::default(),
            outliner: Default::default(),
            browser: Default::default(),
            console: Default::default(),
            telemetry: Default::default(),
            palette: Default::default(),
            drag_undo: Default::default(),
            play_paused: false,
            pending_step: false,
            pending_focus: false,
            external_scene_conflict: None,
            theme_initialized: false,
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

impl UiModel {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn load_user_layout(&mut self) {
        self.layout = layout::EditorLayout::load_user_default();
        self.ui_scale = self.layout.ui_scale;
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn save_user_layout(&mut self) {
        self.layout.ui_scale = self.ui_scale;
        self.layout.save_user_default();
    }

    pub fn load_entity(&mut self, gateway: &CommandGateway, id: Uuid) {
        self.selected_body3d = None;
        self.drag_undo.cancel();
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
        self.drag_undo.cancel();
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

    /// One UI frame. Returns the actions the host must apply plus the drawn shapes.
    pub fn frame(
        &mut self,
        ctx: &Context,
        input: RawInput,
        gateway: &CommandGateway,
    ) -> (Vec<(u64, UiAction)>, FullOutput) {
        let mut actions = Vec::new();
        if !self.theme_initialized {
            theme::apply_theme(ctx, self.ui_scale);
            self.theme_initialized = true;
        } else {
            ctx.set_zoom_factor(self.ui_scale);
        }
        ctx.options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);

        let has_scene3d = gateway.scene().scene3d.is_some();
        let revision = gateway.revision();
        let play_active = gateway.play_active();
        let dirty = gateway.dirty();
        let undo_id = gateway.top_undo_id().filter(|_| !play_active);
        let can_undo = undo_id.is_some();
        let can_redo = gateway.redo_depth() > 0 && !play_active;
        let can_save = dirty && !play_active;
        let mut next_key = self.key_counter;
        let mut next_entity = self.entity_counter;
        let mut key = || {
            next_key += 1;
            next_key
        };
        let mut picked_selection = None;
        let mut console_jump = None;
        let mut palette_target = None;
        let mut open_palette_req = false;
        let mut toggle_pause_req = false;
        let mut step_req = false;

        let project_label = gateway.manifest().name.clone();
        let selection_label = if let Some(id) = self.selected_body3d {
            gateway
                .scene()
                .scene3d
                .as_ref()
                .and_then(|s| s.bodies.iter().find(|b| b.id == id))
                .map(|b| b.name.clone())
        } else if let Some(id) = self.selected {
            gateway
                .scene()
                .entities
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.name.clone())
        } else {
            None
        };
        let backend_label = self.telemetry.backend_label;

        let output = ctx.run_ui(input, |ui| {
            let wants_kb = ui.ctx().egui_wants_keyboard_input() || self.palette.open;
            let sc = ui.input(|i| shortcuts::dispatch_shortcuts(i, wants_kb));
            if sc.toggle_palette {
                self.palette.toggle();
            }
            if sc.save && can_save {
                actions.push((key(), UiAction::Save));
            }
            if sc.undo
                && let Some(id) = undo_id
            {
                actions.push((key(), UiAction::Undo { id, revision }));
            }
            if sc.redo && can_redo {
                actions.push((key(), UiAction::Redo { revision }));
            }
            if let Some(mode) = sc.set_gizmo {
                self.gizmo_mode = mode;
            }
            if sc.focus {
                self.pending_focus = true;
            }
            if sc.rename && !play_active {
                if let Some(id) = self.selected_body3d {
                    self.outliner.start_rename(id, &self.name_buffer);
                } else if let Some(id) = self.selected {
                    self.outliner.start_rename(id, &self.name_buffer);
                }
            }
            if sc.delete
                && !play_active
                && let Some(id) = self.selected
            {
                actions.push((key(), UiAction::Delete { entity: id }));
            }
            if sc.duplicate
                && !play_active
                && let Some(sel_id) = self.selected_body3d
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

            toolbar::draw_toolbar(
                ui,
                toolbar::ToolbarParams {
                    project_label: &project_label,
                    schema_version: gateway.scene().schema_version,
                    dirty,
                    can_undo,
                    can_redo,
                    can_save,
                    undo_id,
                    revision,
                    play_active,
                    play_paused: self.play_paused,
                    gizmo_mode: &mut self.gizmo_mode,
                    gizmo_space: &mut self.gizmo_space,
                    snap: &mut self.snap,
                    backend_label,
                    left_collapsed: &mut self.layout.left_collapsed,
                    right_collapsed: &mut self.layout.right_collapsed,
                    bottom_collapsed: &mut self.layout.bottom_collapsed,
                    open_palette: &mut open_palette_req,
                    request_step: &mut step_req,
                    request_toggle_pause: &mut toggle_pause_req,
                },
                &mut key,
                &mut actions,
            );

            viewport_hud::draw_status_bar(
                ui,
                viewport_hud::StatusBarParams {
                    selection_label: selection_label.as_deref(),
                    gizmo_mode: self.gizmo_mode,
                    gizmo_space: self.gizmo_space,
                    snap: self.snap,
                    camera_speed: self.layout.camera_speed,
                    dirty,
                    play_active,
                    backend_label,
                },
            );

            if let Some(conflict_msg) = self.external_scene_conflict.as_deref() {
                egui::Panel::top("external_scene_conflict_banner")
                    .resizable(false)
                    .frame(theme::bar_frame(theme::colors::CONTROL))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(conflict_msg)
                                    .small()
                                    .strong()
                                    .color(theme::colors::WARN),
                            );
                            if ui
                                .add_enabled(!play_active, egui::Button::new("Reload").small())
                                .clicked()
                            {
                                actions.push((key(), UiAction::AcceptExternalScene));
                            }
                            if ui.small_button("Keep").clicked() {
                                actions.push((key(), UiAction::KeepLocalScene));
                            }
                        });
                    });
            }

            if !self.layout.left_collapsed {
                picked_selection = outliner::draw_outliner_panel(
                    ui,
                    gateway,
                    &mut self.outliner,
                    self.layout.left_width,
                    self.selected,
                    self.selected_body3d,
                    play_active,
                    has_scene3d,
                    &mut next_entity,
                    &mut key,
                    &mut actions,
                );
            }

            if !self.layout.right_collapsed {
                inspector::draw_inspector_panel(
                    ui,
                    gateway,
                    inspector::InspectorState {
                        selected_entity: self.selected,
                        selected_body3d: self.selected_body3d,
                        snap_enabled: &mut self.snap.enabled,
                        show_debug_visuals: &mut self.show_debug_visuals,
                        ui_scale: &mut self.ui_scale,
                        name_buffer: &mut self.name_buffer,
                        translation_buffer: &mut self.translation_buffer,
                        extents_buffer: &mut self.extents_buffer,
                        rotation_deg_buffer: &mut self.rotation_deg_buffer,
                        scale_buffer: &mut self.scale_buffer,
                        physics3d: &mut self.physics3d,
                        drag_undo: &mut self.drag_undo,
                        status_note: self.status_note.as_deref(),
                        save_conflict: self.save_conflict,
                        panel_width: self.layout.right_width,
                    },
                    &mut key,
                    &mut actions,
                );
            }

            console_jump = browser::draw_bottom_drawer(
                ui,
                gateway,
                self.selected_body3d,
                play_active,
                has_scene3d,
                self.layout.bottom_height,
                &mut self.layout.bottom_tab,
                &mut self.layout.bottom_collapsed,
                &mut self.browser,
                &mut self.console,
                &self.telemetry,
                &mut self.world_brush,
                &mut next_entity,
                &mut key,
                &mut actions,
            );

            let vp_rect = ui.available_rect_before_wrap();
            viewport_hud::draw_viewport_hud(
                ui.ctx(),
                vp_rect,
                &self.telemetry,
                self.layout.show_stats_hud,
                play_active,
                self.layout.camera_speed,
            );

            palette_target = command_palette::draw_command_palette(
                ui.ctx(),
                &mut self.palette,
                gateway,
                play_active,
                &mut key,
                &mut actions,
            );
        });

        self.key_counter = next_key;
        self.entity_counter = next_entity;

        if open_palette_req {
            self.palette.toggle();
        }
        if toggle_pause_req {
            self.play_paused = !self.play_paused;
        }
        if step_req {
            self.pending_step = true;
        }
        if let Some(picked) = picked_selection {
            match picked {
                outliner::OutlinerSelection::Entity(id) => self.load_entity(gateway, id),
                outliner::OutlinerSelection::Body3D(id) => self.load_body3d(gateway, id),
            }
        }
        if let Some(id) = console_jump {
            if gateway
                .scene()
                .scene3d
                .as_ref()
                .is_some_and(|s| s.bodies.iter().any(|b| b.id == id))
            {
                self.load_body3d(gateway, id);
            } else {
                self.load_entity(gateway, id);
            }
        }
        if let Some(target) = palette_target {
            match target {
                command_palette::PaletteTarget::SelectEntity(id) => self.load_entity(gateway, id),
                command_palette::PaletteTarget::SelectBody3D(id) => self.load_body3d(gateway, id),
                command_palette::PaletteTarget::Gizmo(mode) => self.gizmo_mode = mode,
                command_palette::PaletteTarget::ToggleDebug => {
                    self.show_debug_visuals = !self.show_debug_visuals;
                }
                command_palette::PaletteTarget::ResetLayout => {
                    self.layout = layout::EditorLayout::default();
                    self.ui_scale = self.layout.ui_scale;
                    self.console.info("Editor layout reset to defaults");
                }
                _ => {}
            }
        }
        self.layout.ui_scale = self.ui_scale;
        (actions, output)
    }
}

#[cfg(test)]
pub(crate) use crate::ui_harness as harness;
#[cfg(test)]
mod tests;

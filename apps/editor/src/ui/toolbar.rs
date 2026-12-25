//! Top editor toolbar: schema/dirty badge, Undo/Redo/Save, Play/Pause/Step/Stop,
//! gizmo tools (`Q/W/E/R`), space (`World`/`Local`), snap, backend badge, and Command Palette.

use crate::picking3d::{GizmoMode, GizmoSpace};
use crate::ui::UiAction;
use crate::ui::theme::{TOOLBAR_HEIGHT, bar_frame, colors};
use crate::viewport_cam::GridSnap;

pub struct ToolbarParams<'a> {
    pub project_label: &'a str,
    pub schema_version: u32,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_save: bool,
    pub undo_id: Option<luxury_scene::Uuid>,
    pub revision: u64,
    pub play_active: bool,
    pub play_paused: bool,
    pub gizmo_mode: &'a mut GizmoMode,
    pub gizmo_space: &'a mut GizmoSpace,
    pub snap: &'a mut GridSnap,
    pub backend_label: &'a str,
    pub left_collapsed: &'a mut bool,
    pub right_collapsed: &'a mut bool,
    pub bottom_collapsed: &'a mut bool,
    pub open_palette: &'a mut bool,
    pub request_step: &'a mut bool,
    pub request_toggle_pause: &'a mut bool,
}

/// Renders the slim top toolbar. Keeps core button labels (`Undo`, `Redo`, `Save`,
/// `Play`, `Stop`) exact for workflow clarity and automated harness tests.
pub fn draw_toolbar(
    ui: &mut egui::Ui,
    p: ToolbarParams<'_>,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) {
    let screen_w = ui.ctx().content_rect().width();
    let wide = screen_w >= 960.0;
    let bg = if p.play_active {
        colors::PLAY_BANNER
    } else {
        colors::PANEL
    };

    egui::Panel::top("editor_toolbar")
        .resizable(false)
        .show_separator_line(true)
        .frame(bar_frame(bg))
        .exact_size(TOOLBAR_HEIGHT)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if wide {
                    let l_btn = ui
                        .selectable_label(!*p.left_collapsed, "Out")
                        .on_hover_text("Toggle Outliner panel");
                    if l_btn.clicked() {
                        *p.left_collapsed = !*p.left_collapsed;
                    }
                    ui.label(egui::RichText::new(p.project_label).strong().size(12.0));
                    ui.label(
                        egui::RichText::new(format!("Schema v{}", p.schema_version))
                            .small()
                            .color(colors::TEXT_SECONDARY),
                    );
                    if p.dirty {
                        ui.label(egui::RichText::new("●").color(colors::DIRTY_DOT))
                            .on_hover_text("Unsaved changes");
                    }
                    ui.separator();
                }

                if ui
                    .add_enabled(p.can_undo, egui::Button::new("Undo"))
                    .on_hover_text("Undo [Ctrl+Z]")
                    .clicked()
                    && let Some(id) = p.undo_id
                {
                    actions.push((
                        key(),
                        UiAction::Undo {
                            id,
                            revision: p.revision,
                        },
                    ));
                }
                if ui
                    .add_enabled(p.can_redo, egui::Button::new("Redo"))
                    .on_hover_text("Redo [Ctrl+Y]")
                    .clicked()
                {
                    actions.push((
                        key(),
                        UiAction::Redo {
                            revision: p.revision,
                        },
                    ));
                }
                if ui
                    .add_enabled(p.can_save, egui::Button::new("Save"))
                    .on_hover_text("Save Scene [Ctrl+S]")
                    .clicked()
                {
                    actions.push((key(), UiAction::Save));
                }

                ui.separator();

                let play_label = if p.play_active { "Stop" } else { "Play" };
                let play_btn = egui::Button::new(egui::RichText::new(play_label).strong().color(
                    if p.play_active {
                        colors::WARN
                    } else {
                        colors::OK
                    },
                ));
                if ui.add(play_btn).on_hover_text("Toggle Play Mode").clicked() {
                    actions.push((
                        key(),
                        UiAction::SetPlay {
                            active: !p.play_active,
                        },
                    ));
                }
                if p.play_active {
                    let pause_label = if p.play_paused { "Resume" } else { "Pause" };
                    if ui.small_button(pause_label).clicked() {
                        *p.request_toggle_pause = true;
                    }
                    if ui
                        .add_enabled(p.play_paused, egui::Button::new("Step").small())
                        .on_hover_text("Advance one fixed simulation tick")
                        .clicked()
                    {
                        *p.request_step = true;
                    }
                }

                ui.separator();

                for (mode, chip) in [
                    (GizmoMode::Select, "Q"),
                    (GizmoMode::Translate, "W"),
                    (GizmoMode::Rotate, "E"),
                    (GizmoMode::Scale, "R"),
                ] {
                    let selected = *p.gizmo_mode == mode;
                    let text = if wide { mode.short_label() } else { chip };
                    if ui
                        .selectable_label(selected, text)
                        .on_hover_text(mode.label())
                        .clicked()
                    {
                        *p.gizmo_mode = mode;
                    }
                }

                if ui
                    .small_button(p.gizmo_space.label())
                    .on_hover_text("Toggle World / Local gizmo space")
                    .clicked()
                {
                    *p.gizmo_space = p.gizmo_space.toggle();
                }

                let snap_btn = ui
                    .selectable_label(p.snap.enabled, "Snap")
                    .on_hover_text(format!(
                        "Grid snap: {:.2}m / {:.0}° / {:.2}x",
                        p.snap.move_step, p.snap.angle_step_deg, p.snap.scale_step
                    ));
                if snap_btn.clicked() {
                    p.snap.enabled = !p.snap.enabled;
                }

                if wide {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(p.backend_label)
                            .small()
                            .monospace()
                            .color(colors::TEXT_SECONDARY),
                    );
                    if ui
                        .small_button("Ctrl+K")
                        .on_hover_text("Open Command Palette [Ctrl+K / Ctrl+P]")
                        .clicked()
                    {
                        *p.open_palette = true;
                    }
                    if ui
                        .small_button("Reload")
                        .on_hover_text("Reload modified assets & check scene on disk")
                        .clicked()
                    {
                        actions.push((key(), UiAction::ReloadAssets));
                    }
                    if ui
                        .selectable_label(!*p.bottom_collapsed, "Log")
                        .on_hover_text("Toggle Bottom Drawer")
                        .clicked()
                    {
                        *p.bottom_collapsed = !*p.bottom_collapsed;
                    }
                    if ui
                        .selectable_label(!*p.right_collapsed, "Insp")
                        .on_hover_text("Toggle Inspector panel")
                        .clicked()
                    {
                        *p.right_collapsed = !*p.right_collapsed;
                    }
                }
            });
        });
}

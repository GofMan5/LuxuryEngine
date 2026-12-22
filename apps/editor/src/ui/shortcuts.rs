//! Pure keyboard shortcut dispatcher for the editor UI.
//!
//! Suppresses single-key and authoring shortcuts while a text input owns keyboard
//! focus, while still allowing `Ctrl+S` save and `Ctrl+K`/`Ctrl+P` palette toggle.

use crate::picking3d::GizmoMode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShortcutEvents {
    pub undo: bool,
    pub redo: bool,
    pub save: bool,
    pub duplicate: bool,
    pub delete: bool,
    pub focus: bool,
    pub rename: bool,
    pub toggle_palette: bool,
    pub set_gizmo: Option<GizmoMode>,
    pub toggle_play_pause: bool,
}

/// Evaluates frame keyboard input using pure `egui::InputState` data.
pub fn dispatch_shortcuts(input: &egui::InputState, text_has_focus: bool) -> ShortcutEvents {
    let cmd = input.modifiers.command;
    let shift = input.modifiers.shift;

    let mut out = ShortcutEvents::default();
    if cmd && !shift && (input.key_pressed(egui::Key::K) || input.key_pressed(egui::Key::P)) {
        out.toggle_palette = true;
    }
    if cmd && !shift && input.key_pressed(egui::Key::S) {
        out.save = true;
    }

    if text_has_focus {
        return out;
    }

    if cmd && !shift && input.key_pressed(egui::Key::Z) {
        out.undo = true;
    }
    if cmd && (input.key_pressed(egui::Key::Y) || (shift && input.key_pressed(egui::Key::Z))) {
        out.redo = true;
    }
    if cmd && !shift && input.key_pressed(egui::Key::D) {
        out.duplicate = true;
    }
    if !cmd && !input.modifiers.alt {
        if input.key_pressed(egui::Key::Delete) {
            out.delete = true;
        }
        if input.key_pressed(egui::Key::F) {
            out.focus = true;
        }
        if input.key_pressed(egui::Key::F2) {
            out.rename = true;
        }
        if input.key_pressed(egui::Key::Q) {
            out.set_gizmo = Some(GizmoMode::Select);
        } else if input.key_pressed(egui::Key::W) {
            out.set_gizmo = Some(GizmoMode::Translate);
        } else if input.key_pressed(egui::Key::E) {
            out.set_gizmo = Some(GizmoMode::Rotate);
        } else if input.key_pressed(egui::Key::R) {
            out.set_gizmo = Some(GizmoMode::Scale);
        }
    }
    if cmd && shift && input.key_pressed(egui::Key::P) {
        out.toggle_play_pause = true;
    }
    out
}

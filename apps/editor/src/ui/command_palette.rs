//! `Ctrl+K` / `Ctrl+P` fuzzy Command Palette over editor actions, scene objects, and assets.

use crate::picking3d::GizmoMode;
use crate::ui::UiAction;
use crate::ui::theme::colors;
use luxury_scene::{CommandGateway, Uuid};

#[derive(Debug, Default)]
pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub focus_next: bool,
    pub selected_idx: usize,
}

impl PaletteState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.query.clear();
            self.selected_idx = 0;
            self.focus_next = true;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.focus_next = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteTarget {
    SelectEntity(Uuid),
    SelectBody3D(Uuid),
    Gizmo(GizmoMode),
    Save,
    TogglePlay,
    CookCache,
    ToggleDebug,
    ResetLayout,
    ExportZip,
    MigrateSchema,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub category: &'static str,
    pub label: String,
    pub target: PaletteTarget,
}

/// Simple case-insensitive subsequence fuzzy scorer (higher is better; `None` = no match).
pub fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    let q = needle.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let h = haystack.to_lowercase();
    if let Some(pos) = h.find(&q) {
        return Some(100 - (pos as i32).min(60) - (h.len() as i32 - q.len() as i32).min(30));
    }
    let mut hi = h.chars();
    let mut score = 0_i32;
    for nc in q.chars() {
        let mut found = false;
        for hc in hi.by_ref() {
            if hc == nc {
                found = true;
                score += 5;
                break;
            }
            score -= 1;
        }
        if !found {
            return None;
        }
    }
    Some(score)
}

pub fn build_palette_items(gateway: &CommandGateway, query: &str) -> Vec<PaletteItem> {
    let mut candidates = vec![
        PaletteItem {
            category: "Tool",
            label: "Select Tool [Q]".into(),
            target: PaletteTarget::Gizmo(GizmoMode::Select),
        },
        PaletteItem {
            category: "Tool",
            label: "Move Tool [W]".into(),
            target: PaletteTarget::Gizmo(GizmoMode::Translate),
        },
        PaletteItem {
            category: "Tool",
            label: "Rotate Tool [E]".into(),
            target: PaletteTarget::Gizmo(GizmoMode::Rotate),
        },
        PaletteItem {
            category: "Tool",
            label: "Scale Tool [R]".into(),
            target: PaletteTarget::Gizmo(GizmoMode::Scale),
        },
        PaletteItem {
            category: "Cmd",
            label: "Save Scene [Ctrl+S]".into(),
            target: PaletteTarget::Save,
        },
        PaletteItem {
            category: "Cmd",
            label: "Toggle Play / Stop".into(),
            target: PaletteTarget::TogglePlay,
        },
        PaletteItem {
            category: "Cmd",
            label: "Cook Cache".into(),
            target: PaletteTarget::CookCache,
        },
        PaletteItem {
            category: "Cmd",
            label: "Toggle Debug Visuals [F3]".into(),
            target: PaletteTarget::ToggleDebug,
        },
        PaletteItem {
            category: "Cmd",
            label: "Export Standalone ZIP".into(),
            target: PaletteTarget::ExportZip,
        },
        PaletteItem {
            category: "Cmd",
            label: "Reset Editor Layout".into(),
            target: PaletteTarget::ResetLayout,
        },
    ];
    if gateway.scene().schema_version < luxury_scene::SCENE_SCHEMA_VERSION {
        candidates.push(PaletteItem {
            category: "Cmd",
            label: format!("Upgrade Schema -> v{}", luxury_scene::SCENE_SCHEMA_VERSION),
            target: PaletteTarget::MigrateSchema,
        });
    }
    for entity in &gateway.scene().entities {
        candidates.push(PaletteItem {
            category: "Entity",
            label: entity.name.clone(),
            target: PaletteTarget::SelectEntity(entity.id),
        });
    }
    if let Some(s3d) = gateway.scene().scene3d.as_ref() {
        for body in &s3d.bodies {
            candidates.push(PaletteItem {
                category: "Body3D",
                label: body.name.clone(),
                target: PaletteTarget::SelectBody3D(body.id),
            });
        }
    }

    let mut scored: Vec<(i32, PaletteItem)> = candidates
        .into_iter()
        .filter_map(|item| {
            let full = format!("{} {}", item.category, item.label);
            fuzzy_score(&full, query).map(|s| (s, item))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
    scored.into_iter().take(24).map(|(_, item)| item).collect()
}

pub fn draw_command_palette(
    ctx: &egui::Context,
    state: &mut PaletteState,
    gateway: &CommandGateway,
    play_active: bool,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) -> Option<PaletteTarget> {
    if !state.open {
        return None;
    }
    let mut chosen = None;
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if esc {
        state.close();
        return None;
    }

    let items = build_palette_items(gateway, &state.query);
    if !items.is_empty() {
        let down = ctx.input(|i| i.key_pressed(egui::Key::ArrowDown));
        let up = ctx.input(|i| i.key_pressed(egui::Key::ArrowUp));
        if down {
            state.selected_idx = (state.selected_idx + 1).min(items.len() - 1);
        }
        if up {
            state.selected_idx = state.selected_idx.saturating_sub(1);
        }
        state.selected_idx = state.selected_idx.min(items.len() - 1);
    } else {
        state.selected_idx = 0;
    }

    let screen = ctx.content_rect();
    let width = (screen.width() * 0.45).clamp(300.0, 520.0);
    egui::Window::new("Command Palette")
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .fixed_pos(egui::pos2(
            screen.center().x - width * 0.5,
            screen.min.y + 64.0,
        ))
        .fixed_size(egui::vec2(width, 280.0))
        .show(ctx, |ui| {
            let input_resp = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text("Type a command, object, or tool...")
                    .desired_width(f32::INFINITY),
            );
            if state.focus_next {
                input_resp.request_focus();
                state.focus_next = false;
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    if items.is_empty() {
                        ui.label(
                            egui::RichText::new("No matches")
                                .small()
                                .color(colors::TEXT_MUTED),
                        );
                        return;
                    }
                    for (idx, item) in items.iter().enumerate() {
                        let selected = idx == state.selected_idx;
                        let clicked = ui
                            .horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("[{}]", item.category))
                                        .small()
                                        .monospace()
                                        .color(colors::ACCENT),
                                );
                                ui.selectable_label(selected, &item.label).clicked()
                            })
                            .inner;
                        if clicked || (enter && selected) {
                            chosen = Some(item.target.clone());
                        }
                    }
                });
        });

    if let Some(target) = &chosen {
        match target {
            PaletteTarget::Save if gateway.dirty() && !play_active => {
                actions.push((key(), UiAction::Save));
            }
            PaletteTarget::TogglePlay => {
                actions.push((
                    key(),
                    UiAction::SetPlay {
                        active: !play_active,
                    },
                ));
            }
            PaletteTarget::CookCache if !play_active => {
                actions.push((key(), UiAction::CookCache));
            }
            PaletteTarget::ExportZip if !play_active => {
                actions.push((key(), UiAction::ExportStandaloneZip));
            }
            PaletteTarget::MigrateSchema if !play_active => {
                actions.push((key(), UiAction::MigrateSchema));
            }
            _ => {}
        }
        state.close();
    }
    chosen
}

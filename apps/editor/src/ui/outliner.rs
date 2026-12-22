//! Left dockable Outliner panel with live search, type filtering, readable
//! badges, 2D parent tree indentation, and inline `F2` rename.

use crate::ui::UiAction;
use crate::ui::theme::{colors, panel_frame};
use luxury_scene::{CommandGateway, Uuid};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutlinerFilter {
    #[default]
    All,
    Bodies,
    Entities,
}

impl OutlinerFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Bodies => "3D",
            Self::Entities => "2D",
        }
    }
}

#[derive(Debug, Default)]
pub struct OutlinerState {
    pub search: String,
    pub filter: OutlinerFilter,
    pub renaming_id: Option<Uuid>,
    pub rename_buffer: String,
    pub focus_rename_next: bool,
}

impl OutlinerState {
    pub fn start_rename(&mut self, id: Uuid, current_name: &str) {
        self.renaming_id = Some(id);
        self.rename_buffer = current_name.to_owned();
        self.focus_rename_next = true;
    }

    pub fn cancel_rename(&mut self) {
        self.renaming_id = None;
        self.rename_buffer.clear();
        self.focus_rename_next = false;
    }
}

pub fn matches_query(name: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    name.to_lowercase().contains(&q.to_lowercase())
}

#[derive(Debug, Clone)]
pub struct OutlinerEntry {
    pub id: Uuid,
    pub name: String,
    pub is_body3d: bool,
    pub depth: usize,
    pub badge: &'static str,
}

/// Flattens 2D entities (preserving parent-child depth) and 3D bodies for filtered rendering.
pub fn collect_entries(
    gateway: &CommandGateway,
    search: &str,
    filter: OutlinerFilter,
) -> Vec<OutlinerEntry> {
    let mut out = Vec::new();
    let scene = gateway.scene();

    if matches!(filter, OutlinerFilter::All | OutlinerFilter::Entities) {
        let mut by_parent: Vec<(Option<Uuid>, usize)> = scene
            .entities
            .iter()
            .enumerate()
            .map(|(i, e)| (e.parent, i))
            .collect();
        let mut visited = vec![false; scene.entities.len()];
        let mut stack: Vec<(usize, usize)> = Vec::new();

        for (idx, entity) in scene.entities.iter().enumerate() {
            let has_parent_in_scene = entity
                .parent
                .is_some_and(|pid| scene.entities.iter().any(|e| e.id == pid));
            if !has_parent_in_scene {
                stack.push((idx, 0));
            }
        }
        stack.reverse();

        while let Some((idx, depth)) = stack.pop() {
            if visited[idx] {
                continue;
            }
            visited[idx] = true;
            let entity = &scene.entities[idx];
            if matches_query(&entity.name, search) {
                out.push(OutlinerEntry {
                    id: entity.id,
                    name: entity.name.clone(),
                    is_body3d: false,
                    depth,
                    badge: "[E]",
                });
            }
            let children: Vec<usize> = by_parent
                .iter()
                .filter_map(|&(parent, ci)| {
                    (parent == Some(entity.id) && !visited[ci]).then_some(ci)
                })
                .collect();
            for ci in children.into_iter().rev() {
                stack.push((ci, depth + 1));
            }
        }
        by_parent.clear();
        for (idx, entity) in scene.entities.iter().enumerate() {
            if !visited[idx] && matches_query(&entity.name, search) {
                out.push(OutlinerEntry {
                    id: entity.id,
                    name: entity.name.clone(),
                    is_body3d: false,
                    depth: 0,
                    badge: "[E]",
                });
            }
        }
    }

    if matches!(filter, OutlinerFilter::All | OutlinerFilter::Bodies)
        && let Some(scene3d) = scene.scene3d.as_ref()
    {
        for body in &scene3d.bodies {
            if !matches_query(&body.name, search) {
                continue;
            }
            let badge = if scene3d.character == body.id {
                "[CHR]"
            } else if body.asset.is_some() {
                "[MSH]"
            } else if body.dynamic {
                "[DYN]"
            } else {
                "[BOX]"
            };
            out.push(OutlinerEntry {
                id: body.id,
                name: body.name.clone(),
                is_body3d: true,
                depth: 0,
                badge,
            });
        }
    }
    out
}

pub enum OutlinerSelection {
    Entity(Uuid),
    Body3D(Uuid),
}

#[allow(clippy::too_many_arguments)]
pub fn draw_outliner_panel(
    ui: &mut egui::Ui,
    gateway: &CommandGateway,
    state: &mut OutlinerState,
    width: f32,
    selected_entity: Option<Uuid>,
    selected_body3d: Option<Uuid>,
    play_active: bool,
    has_scene3d: bool,
    next_entity: &mut u64,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) -> Option<OutlinerSelection> {
    let mut picked = None;
    let screen_w = ui.ctx().content_rect().width();
    let effective_default = if screen_w < 960.0 {
        width.min(180.0)
    } else {
        width
    };
    egui::Panel::left("hierarchy")
        .resizable(true)
        .default_size(effective_default)
        .min_size(150.0)
        .max_size(400.0)
        .frame(panel_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Hierarchy");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !play_active && !has_scene3d,
                            egui::Button::new("+ New Entity").small(),
                        )
                        .clicked()
                    {
                        let entity_id = loop {
                            *next_entity += 1;
                            let candidate = Uuid::from_u128(
                                0xEC00_0000_0000_0000_u128 | u128::from(*next_entity),
                            );
                            if !gateway.scene().entities.iter().any(|e| e.id == candidate) {
                                break candidate;
                            }
                        };
                        actions.push((
                            key(),
                            UiAction::Create {
                                entity_id,
                                name: format!("Entity {}", *next_entity),
                            },
                        ));
                    }
                });
            });

            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.search)
                        .hint_text("Search...")
                        .desired_width((ui.available_width() - 4.0).max(60.0)),
                );
            });
            ui.horizontal(|ui| {
                for f in [
                    OutlinerFilter::All,
                    OutlinerFilter::Bodies,
                    OutlinerFilter::Entities,
                ] {
                    ui.selectable_value(&mut state.filter, f, f.label());
                }
            });
            ui.separator();

            let entries = collect_entries(gateway, &state.search, state.filter);
            let has_bodies = entries.iter().any(|e| e.is_body3d);
            let mut drew_body_header = false;

            egui::ScrollArea::vertical()
                .id_salt("outliner_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if entries.is_empty() {
                        ui.label(
                            egui::RichText::new("No matching objects")
                                .small()
                                .color(colors::TEXT_MUTED),
                        );
                        return;
                    }
                    for entry in entries {
                        if entry.is_body3d && !drew_body_header && has_bodies {
                            drew_body_header = true;
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("3D Bodies")
                                    .small()
                                    .strong()
                                    .color(colors::TEXT_SECONDARY),
                            );
                        }
                        let is_selected = if entry.is_body3d {
                            selected_body3d == Some(entry.id)
                        } else {
                            selected_entity == Some(entry.id)
                        };
                        ui.horizontal(|ui| {
                            if entry.depth > 0 {
                                ui.add_space((entry.depth as f32 * 10.0).min(40.0));
                            }
                            if state.renaming_id == Some(entry.id) && !play_active {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.rename_buffer)
                                        .desired_width(ui.available_width().max(60.0)),
                                );
                                if state.focus_rename_next {
                                    resp.request_focus();
                                    state.focus_rename_next = false;
                                }
                                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                if esc {
                                    state.cancel_rename();
                                } else if (enter || resp.lost_focus())
                                    && !state.rename_buffer.trim().is_empty()
                                {
                                    let new_name = state.rename_buffer.trim().to_owned();
                                    if new_name != entry.name {
                                        if entry.is_body3d {
                                            actions.push((
                                                key(),
                                                UiAction::SetBody3D {
                                                    body_id: entry.id,
                                                    name: Some(new_name),
                                                    center: None,
                                                    half_extents: None,
                                                    dynamic: None,
                                                    rotation_xyzw: None,
                                                    scale: None,
                                                    shape: None,
                                                },
                                            ));
                                        } else {
                                            actions.push((
                                                key(),
                                                UiAction::Rename {
                                                    entity: entry.id,
                                                    name: new_name,
                                                },
                                            ));
                                        }
                                    }
                                    state.cancel_rename();
                                }
                            } else {
                                let badge_color = match entry.badge {
                                    "[CHR]" => colors::WARN,
                                    "[MSH]" => colors::ACCENT,
                                    "[DYN]" => colors::OK,
                                    _ => colors::TEXT_MUTED,
                                };
                                ui.label(
                                    egui::RichText::new(entry.badge)
                                        .small()
                                        .monospace()
                                        .color(badge_color),
                                );
                                let row = ui.selectable_label(is_selected, entry.name.as_str());
                                if row.clicked() {
                                    picked = Some(if entry.is_body3d {
                                        OutlinerSelection::Body3D(entry.id)
                                    } else {
                                        OutlinerSelection::Entity(entry.id)
                                    });
                                }
                                if row.double_clicked() && !play_active {
                                    state.start_rename(entry.id, &entry.name);
                                }
                            }
                        });
                    }
                });
        });
    picked
}

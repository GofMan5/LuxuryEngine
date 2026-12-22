//! Bottom dockable drawer hosting `Content Browser`, `Console`, and `Stats`.

use crate::ui::UiAction;
use crate::ui::console::{ConsoleLog, EditorTelemetry, draw_console_tab, draw_stats_tab};
use crate::ui::layout::BottomTab;
use crate::ui::theme::{colors, panel_frame};
use luxury_scene::{CommandGateway, Uuid};

#[derive(Debug, Default)]
pub struct BrowserState {
    pub filter: String,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_bottom_drawer(
    ui: &mut egui::Ui,
    gateway: &CommandGateway,
    selected_body3d: Option<Uuid>,
    play_active: bool,
    has_scene3d: bool,
    height: f32,
    active_tab: &mut BottomTab,
    collapsed: &mut bool,
    browser_state: &mut BrowserState,
    console: &mut ConsoleLog,
    telemetry: &EditorTelemetry,
    world_brush: &mut crate::world_tools::WorldBrushState,
    next_id_counter: &mut u64,
    key: &mut dyn FnMut() -> u64,
    actions: &mut Vec<(u64, UiAction)>,
) -> Option<Uuid> {
    let mut jump_to = None;
    let screen_h = ui.ctx().content_rect().height();
    // Auto-hide the bottom drawer on compact viewports (e.g. 800x400 harnesses)
    // so the central 3D viewport stays uncluttered.
    if *collapsed || screen_h < 520.0 {
        return None;
    }
    let warn_err_count = console.count_by_level(crate::ui::console::LogLevel::Warn)
        + console.count_by_level(crate::ui::console::LogLevel::Error);

    egui::Panel::bottom("editor_bottom_drawer")
        .resizable(true)
        .default_size(height.min(screen_h * 0.34))
        .min_size(110.0)
        .max_size(340.0)
        .frame(panel_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for tab in [BottomTab::Browser, BottomTab::Console, BottomTab::Stats] {
                    let label = if tab == BottomTab::Console && warn_err_count > 0 {
                        format!("Console ({warn_err_count})")
                    } else {
                        tab.label().to_owned()
                    };
                    ui.selectable_value(active_tab, tab, label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text("Collapse drawer")
                        .clicked()
                    {
                        *collapsed = true;
                    }
                    if *active_tab == BottomTab::Browser {
                        ui.add(
                            egui::TextEdit::singleline(&mut browser_state.filter)
                                .hint_text("Filter assets...")
                                .desired_width(140.0),
                        );
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("bottom_drawer_scroll")
                .show(ui, |ui| match *active_tab {
                    BottomTab::Browser => {
                        if has_scene3d {
                            crate::ui_panels::draw_asset_browser(
                                ui,
                                gateway,
                                selected_body3d,
                                play_active,
                                has_scene3d,
                                world_brush,
                                next_id_counter,
                                key,
                                actions,
                            );
                        } else {
                            let q = browser_state.filter.trim().to_lowercase();
                            let textures = &gateway.manifest().assets;
                            if textures.is_empty() {
                                ui.label(
                                    egui::RichText::new("No 3D scene assets loaded")
                                        .small()
                                        .color(colors::TEXT_MUTED),
                                );
                            } else {
                                for asset in textures {
                                    if !q.is_empty() && !asset.path.to_lowercase().contains(&q) {
                                        continue;
                                    }
                                    ui.label(
                                        egui::RichText::new(format!("[ASSET] {}", asset.path))
                                            .small()
                                            .monospace(),
                                    );
                                }
                            }
                        }
                    }
                    BottomTab::Console => {
                        jump_to = draw_console_tab(ui, console);
                    }
                    BottomTab::Stats => {
                        draw_stats_tab(ui, telemetry, gateway);
                    }
                });
        });
    jump_to
}

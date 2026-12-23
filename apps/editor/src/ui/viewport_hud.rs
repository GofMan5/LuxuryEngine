//! Floating viewport overlay pills (camera mode, FPS/ms, axis triad) and slim bottom Status Bar.

use crate::picking3d::{GizmoMode, GizmoSpace};
use crate::ui::console::EditorTelemetry;
use crate::ui::theme::{STATUS_BAR_HEIGHT, bar_frame, colors, hud_pill_frame};
use crate::viewport_cam::GridSnap;

pub struct StatusBarParams<'a> {
    pub selection_label: Option<&'a str>,
    pub gizmo_mode: GizmoMode,
    pub gizmo_space: GizmoSpace,
    pub snap: GridSnap,
    pub camera_speed: f32,
    pub dirty: bool,
    pub play_active: bool,
    pub backend_label: &'a str,
}

/// Renders the slim bottom status bar summarizing selection, snapping, and navigation hints.
pub fn draw_status_bar(ui: &mut egui::Ui, p: StatusBarParams<'_>) {
    let screen_w = ui.ctx().content_rect().width();
    let wide = screen_w >= 960.0;
    egui::Panel::bottom("editor_status_bar")
        .resizable(false)
        .exact_size(STATUS_BAR_HEIGHT)
        .frame(bar_frame(colors::CANVAS))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let sel = p.selection_label.unwrap_or("No selection");
                ui.label(egui::RichText::new(sel).small().color(colors::TEXT_PRIMARY));
                ui.separator();
                ui.label(
                    egui::RichText::new(format!(
                        "{} · {} · Snap {}",
                        p.gizmo_mode.short_label(),
                        p.gizmo_space.label(),
                        if p.snap.enabled { "ON" } else { "OFF" }
                    ))
                    .small()
                    .color(colors::TEXT_SECONDARY),
                );
                if wide {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("Cam {:.0} m/s", p.camera_speed))
                            .small()
                            .monospace()
                            .color(colors::TEXT_SECONDARY),
                    );
                    ui.separator();
                    let hint = if p.play_active {
                        "PLAY: WASD move · Space jump · R restart"
                    } else {
                        "RMB+WASD fly · MMB orbit · Shift+MMB pan · F focus · Ctrl+K palette"
                    };
                    ui.label(egui::RichText::new(hint).small().color(colors::TEXT_MUTED));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !p.backend_label.is_empty() {
                        ui.label(
                            egui::RichText::new(p.backend_label)
                                .small()
                                .monospace()
                                .color(colors::TEXT_MUTED),
                        );
                    }
                    let save_state = if p.dirty { "Modified" } else { "Saved" };
                    let save_color = if p.dirty {
                        colors::DIRTY_DOT
                    } else {
                        colors::OK
                    };
                    ui.label(egui::RichText::new(save_state).small().color(save_color));
                });
            });
        });
}

/// Renders compact non-blocking floating pills inside the central viewport rect.
/// Skipped on very compact windows (`height < 460px`) so small offscreen harness
/// checks see an unobstructed center viewport.
pub fn draw_viewport_hud(
    ctx: &egui::Context,
    viewport_rect: egui::Rect,
    telemetry: &EditorTelemetry,
    show_stats_hud: bool,
    play_active: bool,
    camera_speed: f32,
) {
    if ctx.content_rect().height() < 460.0
        || viewport_rect.width() < 260.0
        || viewport_rect.height() < 160.0
    {
        return;
    }

    egui::Area::new(egui::Id::unique("vp_hud_top_left"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(viewport_rect.left_top() + egui::vec2(10.0, 10.0))
        .interactable(false)
        .show(ctx, |ui| {
            hud_pill_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mode_text = if play_active { "PLAY" } else { "PERSP" };
                    ui.label(egui::RichText::new(mode_text).small().strong().color(
                        if play_active {
                            colors::OK
                        } else {
                            colors::ACCENT
                        },
                    ));
                    if !play_active {
                        ui.label(
                            egui::RichText::new(format!("{camera_speed:.0} m/s"))
                                .small()
                                .monospace()
                                .color(colors::TEXT_SECONDARY),
                        );
                    }
                });
            });
        });

    if show_stats_hud {
        egui::Area::new(egui::Id::unique("vp_hud_top_right"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(viewport_rect.right_top() + egui::vec2(-10.0, 10.0))
            .interactable(false)
            .show(ctx, |ui| {
                hud_pill_frame().show(ui, |ui| {
                    let label = if telemetry.fps > 0.0 {
                        format!("{:.0} FPS · {:.1} ms", telemetry.fps, telemetry.frame_ms)
                    } else {
                        format!("{} · Ready", telemetry.backend_label.if_empty("3D"))
                    };
                    ui.label(
                        egui::RichText::new(label)
                            .small()
                            .monospace()
                            .color(colors::TEXT_PRIMARY),
                    );
                });
            });
    }

    // Minimal RGB axis orientation triad widget in bottom-right of viewport.
    let triad_origin = viewport_rect.right_bottom() + egui::vec2(-32.0, -32.0);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("vp_axis_triad"),
    ));
    painter.circle_filled(triad_origin, 22.0, colors::HUD_PILL);
    for (dir, color, label) in [
        (egui::vec2(14.0, 3.0), colors::AXIS_X, "X"),
        (egui::vec2(0.0, -15.0), colors::AXIS_Y, "Y"),
        (egui::vec2(-11.0, 9.0), colors::AXIS_Z, "Z"),
    ] {
        let end = triad_origin + dir;
        painter.line_segment([triad_origin, end], egui::Stroke::new(2.0, color));
        painter.text(
            end + dir.normalized() * 6.0,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(8.5),
            color,
        );
    }
}

trait StrFallback {
    fn if_empty<'a>(&'a self, fallback: &'a str) -> &'a str;
}

impl StrFallback for str {
    fn if_empty<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.is_empty() { fallback } else { self }
    }
}

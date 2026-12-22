//! Console ring buffer (`Info`/`Warn`/`Error`) and Stats/Profiler tab renderer.

use crate::ui::theme::colors;
use luxury_scene::{CommandGateway, Uuid};
use std::collections::VecDeque;

const MAX_LOG_ENTRIES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERR",
        }
    }

    pub fn color(self) -> egui::Color32 {
        match self {
            Self::Info => colors::TEXT_SECONDARY,
            Self::Warn => colors::WARN,
            Self::Error => colors::ERROR,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConsoleEntry {
    pub level: LogLevel,
    pub message: String,
    pub target_id: Option<Uuid>,
}

/// Bounded log ring with level filters.
#[derive(Debug)]
pub struct ConsoleLog {
    entries: VecDeque<ConsoleEntry>,
    pub show_info: bool,
    pub show_warn: bool,
    pub show_error: bool,
}

impl Default for ConsoleLog {
    fn default() -> Self {
        Self {
            entries: VecDeque::with_capacity(64),
            show_info: true,
            show_warn: true,
            show_error: true,
        }
    }
}

impl ConsoleLog {
    pub fn push(&mut self, level: LogLevel, message: impl Into<String>, target_id: Option<Uuid>) {
        if self.entries.len() >= MAX_LOG_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(ConsoleEntry {
            level,
            message: message.into(),
            target_id,
        });
    }

    pub fn info(&mut self, message: impl Into<String>) {
        self.push(LogLevel::Info, message, None);
    }

    pub fn warn(&mut self, message: impl Into<String>) {
        self.push(LogLevel::Warn, message, None);
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.push(LogLevel::Error, message, None);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn count_by_level(&self, level: LogLevel) -> usize {
        self.entries.iter().filter(|e| e.level == level).count()
    }

    pub fn all_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            out.push('[');
            out.push_str(entry.level.tag());
            out.push_str("] ");
            out.push_str(&entry.message);
            out.push('\n');
        }
        out
    }

    pub fn iter(&self) -> impl Iterator<Item = &ConsoleEntry> {
        self.entries.iter()
    }
}

/// Live read-only telemetry displayed in the Stats tab and viewport HUD pill.
#[derive(Debug, Clone, Default)]
pub struct EditorTelemetry {
    pub fps: f32,
    pub frame_ms: f32,
    pub backend_label: &'static str,
    pub mesh_instances: usize,
    pub local_lights: usize,
    pub dynamic_bodies: usize,
    pub total_bodies: usize,
}

pub fn draw_console_tab(ui: &mut egui::Ui, log: &mut ConsoleLog) -> Option<Uuid> {
    let mut jump_to = None;
    ui.horizontal(|ui| {
        let info_n = log.count_by_level(LogLevel::Info);
        let warn_n = log.count_by_level(LogLevel::Warn);
        let err_n = log.count_by_level(LogLevel::Error);
        ui.selectable_label(log.show_info, format!("Info ({info_n})"))
            .clicked()
            .then(|| log.show_info = !log.show_info);
        ui.selectable_label(log.show_warn, format!("Warn ({warn_n})"))
            .clicked()
            .then(|| log.show_warn = !log.show_warn);
        ui.selectable_label(log.show_error, format!("Error ({err_n})"))
            .clicked()
            .then(|| log.show_error = !log.show_error);
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(log.all_text());
        }
        if ui.small_button("Clear").clicked() {
            log.clear();
        }
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("console_scroll")
        .stick_to_bottom(true)
        .show(ui, |ui| {
            let mut any = false;
            for entry in log.iter() {
                let visible = match entry.level {
                    LogLevel::Info => log.show_info,
                    LogLevel::Warn => log.show_warn,
                    LogLevel::Error => log.show_error,
                };
                if !visible {
                    continue;
                }
                any = true;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(entry.level.tag())
                            .small()
                            .monospace()
                            .strong()
                            .color(entry.level.color()),
                    );
                    if let Some(target) = entry.target_id {
                        if ui
                            .link(egui::RichText::new(&entry.message).small().monospace())
                            .clicked()
                        {
                            jump_to = Some(target);
                        }
                    } else {
                        ui.label(
                            egui::RichText::new(&entry.message)
                                .small()
                                .monospace()
                                .color(colors::TEXT_PRIMARY),
                        );
                    }
                });
            }
            if !any {
                ui.label(
                    egui::RichText::new("Console is empty")
                        .small()
                        .color(colors::TEXT_MUTED),
                );
            }
        });
    jump_to
}

pub fn draw_stats_tab(ui: &mut egui::Ui, telemetry: &EditorTelemetry, gateway: &CommandGateway) {
    let backend = if telemetry.backend_label.is_empty() {
        "n/a"
    } else {
        telemetry.backend_label
    };
    egui::Grid::new("editor_stats_grid")
        .num_columns(4)
        .spacing([20.0, 4.0])
        .show(ui, |ui| {
            ui.label(egui::RichText::new("FPS").small().color(colors::TEXT_MUTED));
            ui.label(
                egui::RichText::new(format!("{:.1}", telemetry.fps))
                    .monospace()
                    .strong(),
            );
            ui.label(
                egui::RichText::new("Frame time")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(
                egui::RichText::new(format!("{:.2} ms", telemetry.frame_ms))
                    .monospace()
                    .strong(),
            );
            ui.end_row();

            ui.label(
                egui::RichText::new("Backend")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(egui::RichText::new(backend).monospace());
            ui.label(
                egui::RichText::new("Meshes")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(egui::RichText::new(format!("{}", telemetry.mesh_instances)).monospace());
            ui.end_row();

            ui.label(
                egui::RichText::new("Lights")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(egui::RichText::new(format!("{}", telemetry.local_lights)).monospace());
            ui.label(
                egui::RichText::new("Bodies")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} ({} dyn)",
                    telemetry.total_bodies, telemetry.dynamic_bodies
                ))
                .monospace(),
            );
            ui.end_row();

            ui.label(
                egui::RichText::new("Revision")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(egui::RichText::new(format!("{}", gateway.revision())).monospace());
            ui.label(
                egui::RichText::new("Undo / Redo")
                    .small()
                    .color(colors::TEXT_MUTED),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} / {}",
                    gateway.undo_depth(),
                    gateway.redo_depth()
                ))
                .monospace(),
            );
            ui.end_row();
        });
}

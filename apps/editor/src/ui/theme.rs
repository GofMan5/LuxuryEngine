//! Neutral graphite editor theme, axis color palette, and shared sizing tokens.
//!
//! Built strictly on `egui 0.35.0` defaults (`Ubuntu-Light` + `Hack-Regular`,
//! both of which cover Latin and Cyrillic glyphs).

use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Visuals,
};

/// Four-tier neutral graphite surfaces (canvas / panel / control / hover).
pub mod colors {
    use egui::Color32;

    pub const CANVAS: Color32 = Color32::from_rgb(20, 22, 26);
    pub const PANEL: Color32 = Color32::from_rgb(28, 31, 37);
    pub const PANEL_ALT: Color32 = Color32::from_rgb(33, 37, 44);
    pub const CONTROL: Color32 = Color32::from_rgb(42, 47, 56);
    pub const CONTROL_HOVER: Color32 = Color32::from_rgb(54, 61, 73);
    pub const CONTROL_ACTIVE: Color32 = Color32::from_rgb(63, 76, 96);

    pub const BORDER: Color32 = Color32::from_rgb(52, 58, 69);
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(40, 45, 54);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(228, 232, 239);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(164, 173, 188);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(116, 125, 140);

    /// Single restrained slate-blue accent for active selections and primary actions.
    pub const ACCENT: Color32 = Color32::from_rgb(76, 141, 255);
    pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(28, 52, 92, 220);

    /// Semantic status colors.
    pub const OK: Color32 = Color32::from_rgb(92, 194, 90);
    pub const WARN: Color32 = Color32::from_rgb(232, 180, 68);
    pub const ERROR: Color32 = Color32::from_rgb(224, 82, 82);
    pub const PLAY_BANNER: Color32 = Color32::from_rgb(56, 86, 46);
    pub const DIRTY_DOT: Color32 = Color32::from_rgb(238, 176, 64);

    /// Unified RGB axis colors used across gizmos, inspector chips, and orientation HUD.
    pub const AXIS_X: Color32 = Color32::from_rgb(224, 82, 82);
    pub const AXIS_Y: Color32 = Color32::from_rgb(92, 194, 90);
    pub const AXIS_Z: Color32 = Color32::from_rgb(76, 141, 255);

    /// Semi-transparent viewport overlay pill surface.
    pub const HUD_PILL: Color32 = Color32::from_rgba_premultiplied(18, 20, 24, 210);
}

pub const INTERACT_HEIGHT: f32 = 24.0;
pub const TOOLBAR_HEIGHT: f32 = 34.0;
pub const STATUS_BAR_HEIGHT: f32 = 22.0;

pub fn axis_color(axis: usize) -> Color32 {
    match axis {
        0 => colors::AXIS_X,
        1 => colors::AXIS_Y,
        _ => colors::AXIS_Z,
    }
}

pub fn axis_letter(axis: usize) -> &'static str {
    match axis {
        0 => "X",
        1 => "Y",
        _ => "Z",
    }
}

/// Applies the neutral graphite theme and readable DPI-aware typography to `ctx`.
pub fn apply_theme(ctx: &Context, ui_scale: f32) {
    let clamped_scale = if ui_scale.is_finite() {
        ui_scale.clamp(0.75, 2.0)
    } else {
        1.0
    };
    ctx.set_zoom_factor(clamped_scale);

    let mut style = (*ctx.global_style()).clone();
    let mut visuals = Visuals::dark();

    visuals.override_text_color = Some(colors::TEXT_PRIMARY);
    visuals.panel_fill = colors::PANEL;
    visuals.window_fill = colors::PANEL_ALT;
    visuals.faint_bg_color = colors::PANEL_ALT;
    visuals.extreme_bg_color = colors::CANVAS;
    visuals.code.bg_color = colors::CANVAS;
    visuals.warn_fg_color = colors::WARN;
    visuals.error_fg_color = colors::ERROR;
    visuals.hyperlink_color = colors::ACCENT;
    visuals.selection.bg_fill = colors::ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, colors::ACCENT);
    visuals.window_stroke = Stroke::new(1.0, colors::BORDER);
    visuals.window_corner_radius = CornerRadius::same(6);

    visuals.widgets.noninteractive.bg_fill = colors::PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = colors::PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors::BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, colors::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = colors::CONTROL;
    visuals.widgets.inactive.weak_bg_fill = colors::CONTROL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors::BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, colors::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = colors::CONTROL_HOVER;
    visuals.widgets.hovered.weak_bg_fill = colors::CONTROL_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors::ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = colors::CONTROL_ACTIVE;
    visuals.widgets.active.weak_bg_fill = colors::CONTROL_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, colors::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    visuals.widgets.open.bg_fill = colors::CONTROL_HOVER;
    visuals.widgets.open.weak_bg_fill = colors::CONTROL_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, colors::BORDER);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(4);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.interact_size = egui::vec2(32.0, INTERACT_HEIGHT);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.indent = 14.0;
    style.spacing.combo_height = 200.0;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(12.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(10.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(11.0, FontFamily::Monospace),
    );

    ctx.set_global_style(style);
}

/// Framed chrome container for docked editor side panels.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(colors::PANEL)
        .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE))
        .inner_margin(Margin::symmetric(8, 6))
}

/// Compact frame for top toolbar and slim bottom status bar.
pub fn bar_frame(bg: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE))
        .inner_margin(Margin::symmetric(8, 4))
}

/// Floating pill frame used over the 3D viewport.
pub fn hud_pill_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(colors::HUD_PILL)
        .stroke(Stroke::new(1.0, colors::BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 3))
}

//! Lightweight, `egui`-independent In-Game HUD builder for 3D games.
//!
//! Emits validated [`OverlayQuad`] geometry directly consumable by
//! `luxury_render::OverlayScene` (texture `0` = 1×1 solid white) alongside
//! structured text labels (ammo counter, `[E]` interact prompts, pause/game-over
//! banners) that any font-atlas backend can rasterize.

use crate::ui::world_to_screen;
use glam::{Mat4, Vec3};
use luxury_render::{OverlayQuad, OverlayScene, SpriteTexture};

const SOLID_WHITE_TEX: usize = 0;

/// Banner overlay states supported out of the box by [`HudOverlay3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudBannerKind {
    Paused,
    GameOver,
    Victory,
}

impl HudBannerKind {
    pub const fn default_title(self) -> &'static str {
        match self {
            Self::Paused => "PAUSED",
            Self::GameOver => "GAME OVER",
            Self::Victory => "VICTORY",
        }
    }

    pub const fn tint(self) -> [f32; 4] {
        match self {
            Self::Paused => [0.08, 0.12, 0.20, 0.72],
            Self::GameOver => [0.28, 0.06, 0.06, 0.78],
            Self::Victory => [0.06, 0.22, 0.11, 0.76],
        }
    }
}

/// Anchored screen-space text descriptor emitted alongside solid HUD quads.
#[derive(Debug, Clone, PartialEq)]
pub struct HudTextLabel {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub color: [f32; 4],
    pub centered: bool,
}

/// Result of projecting a 3D world-space marker (interact prompt, objective pip, enemy tag).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenMarker3D {
    pub x: f32,
    pub y: f32,
    pub on_screen: bool,
    pub distance_m: f32,
}

/// Projects a 3D point onto viewport pixel space with optional edge-clamping for offscreen markers.
pub fn project_hud_marker(
    world_pos: [f32; 3],
    camera_eye: [f32; 3],
    view_proj: [[f32; 4]; 4],
    viewport_w: u32,
    viewport_h: u32,
    edge_margin_px: f32,
) -> Option<ScreenMarker3D> {
    if viewport_w == 0 || viewport_h == 0 {
        return None;
    }
    let w = viewport_w as f32;
    let h = viewport_h as f32;
    let margin = edge_margin_px.clamp(0.0, (w.min(h) * 0.45).max(0.0));
    let wp = Vec3::from_array(world_pos);
    let eye = Vec3::from_array(camera_eye);
    let distance_m = (wp - eye).length();
    if !distance_m.is_finite() {
        return None;
    }
    let mat = Mat4::from_cols_array_2d(&view_proj);
    let projected = world_to_screen(wp, mat, w, h)?;
    let on_screen = projected[0] >= margin
        && projected[0] <= w - margin
        && projected[1] >= margin
        && projected[1] <= h - margin;
    let x = projected[0].clamp(margin, (w - margin).max(margin));
    let y = projected[1].clamp(margin, (h - margin).max(margin));
    Some(ScreenMarker3D {
        x,
        y,
        on_screen,
        distance_m,
    })
}

/// Per-frame immediate-mode HUD builder producing `OverlayQuad` batches and text descriptors.
#[derive(Debug, Clone)]
pub struct HudOverlay3D {
    viewport_w: f32,
    viewport_h: f32,
    quads: Vec<OverlayQuad>,
    labels: Vec<HudTextLabel>,
}

impl HudOverlay3D {
    pub fn new(viewport_w: u32, viewport_h: u32) -> Self {
        Self {
            viewport_w: viewport_w as f32,
            viewport_h: viewport_h as f32,
            quads: Vec::with_capacity(64),
            labels: Vec::with_capacity(16),
        }
    }

    /// Creates a minimal [`OverlayScene`] containing the 1×1 solid-white texture required by [`OverlayQuad`].
    pub fn initial_scene() -> OverlayScene {
        OverlayScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            }],
            quads: Vec::new(),
        }
    }

    pub fn clear(&mut self, viewport_w: u32, viewport_h: u32) {
        self.viewport_w = viewport_w as f32;
        self.viewport_h = viewport_h as f32;
        self.quads.clear();
        self.labels.clear();
    }

    pub fn push_solid_rect(&mut self, x: f32, y: f32, w: f32, h: f32, tint: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 || !x.is_finite() || !y.is_finite() {
            return;
        }
        let tint = sanitize_tint(tint);
        self.quads.push(OverlayQuad {
            texture_index: SOLID_WHITE_TEX,
            rect: [x, y, x + w, y + h],
            uv: [0.0, 0.0, 1.0, 1.0],
            tint,
        });
    }

    pub fn push_label(
        &mut self,
        x: f32,
        y: f32,
        text: impl Into<String>,
        color: [f32; 4],
        centered: bool,
    ) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.labels.push(HudTextLabel {
            x,
            y,
            text: text.into(),
            color: sanitize_tint(color),
            centered,
        });
    }

    /// Draws a centered 4-arm crosshair with optional center dot.
    pub fn crosshair(
        &mut self,
        gap_px: f32,
        arm_len_px: f32,
        thickness_px: f32,
        center_dot: bool,
        color: [f32; 4],
    ) {
        if self.viewport_w <= 0.0 || self.viewport_h <= 0.0 {
            return;
        }
        let cx = self.viewport_w * 0.5;
        let cy = self.viewport_h * 0.5;
        let g = gap_px.max(0.0);
        let l = arm_len_px.max(1.0);
        let t = thickness_px.max(1.0);
        let half_t = t * 0.5;
        // Left, right, top, bottom arms
        self.push_solid_rect(cx - g - l, cy - half_t, l, t, color);
        self.push_solid_rect(cx + g, cy - half_t, l, t, color);
        self.push_solid_rect(cx - half_t, cy - g - l, t, l, color);
        self.push_solid_rect(cx - half_t, cy + g, t, l, color);
        if center_dot {
            self.push_solid_rect(cx - half_t, cy - half_t, t, t, color);
        }
    }

    /// Draws a compact hit-confirmation cross around the screen center.
    pub fn hitmarker(&mut self, spread_px: f32, tick_px: f32, thickness_px: f32, color: [f32; 4]) {
        if self.viewport_w <= 0.0 || self.viewport_h <= 0.0 {
            return;
        }
        let cx = self.viewport_w * 0.5;
        let cy = self.viewport_h * 0.5;
        let s = spread_px.max(2.0);
        let l = tick_px.max(2.0);
        let t = thickness_px.max(1.0);
        self.push_solid_rect(cx - s - l, cy - s - t * 0.5, l, t, color);
        self.push_solid_rect(cx + s, cy - s - t * 0.5, l, t, color);
        self.push_solid_rect(cx - s - l, cy + s - t * 0.5, l, t, color);
        self.push_solid_rect(cx + s, cy + s - t * 0.5, l, t, color);
    }

    /// Draws a horizontal status bar (HP / stamina / shield) with background and optional border.
    #[allow(clippy::too_many_arguments)]
    pub fn meter_bar(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ratio: f32,
        fill_color: [f32; 4],
        bg_color: [f32; 4],
        border_px: f32,
    ) {
        let clamped = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let b = border_px.max(0.0);
        self.push_solid_rect(x, y, w, h, bg_color);
        let inner_w = (w - b * 2.0).max(0.0);
        let inner_h = (h - b * 2.0).max(0.0);
        if clamped > 0.0 && inner_w > 0.0 && inner_h > 0.0 {
            self.push_solid_rect(x + b, y + b, inner_w * clamped, inner_h, fill_color);
        }
    }

    /// Emits a bottom-right ammo readout descriptor (`mag / reserve`).
    pub fn ammo_counter(&mut self, mag: u32, reserve: u32, color: [f32; 4]) {
        if self.viewport_w <= 0.0 || self.viewport_h <= 0.0 {
            return;
        }
        let text = format!("{mag} / {reserve}");
        self.push_label(
            self.viewport_w - 28.0,
            self.viewport_h - 32.0,
            text,
            color,
            false,
        );
    }

    /// Projects a world-space interact prompt (e.g. `"PRESS E"`) and renders a pip + text label.
    #[allow(clippy::too_many_arguments)]
    pub fn world_prompt(
        &mut self,
        world_pos: [f32; 3],
        camera_eye: [f32; 3],
        view_proj: [[f32; 4]; 4],
        text: impl Into<String>,
        marker_color: [f32; 4],
        text_color: [f32; 4],
        max_distance_m: f32,
    ) -> Option<ScreenMarker3D> {
        let marker = project_hud_marker(
            world_pos,
            camera_eye,
            view_proj,
            self.viewport_w as u32,
            self.viewport_h as u32,
            24.0,
        )?;
        if max_distance_m > 0.0 && marker.distance_m > max_distance_m {
            return None;
        }
        let size = if marker.on_screen { 8.0 } else { 6.0 };
        self.push_solid_rect(
            marker.x - size * 0.5,
            marker.y - size * 0.5,
            size,
            size,
            marker_color,
        );
        if marker.on_screen {
            self.push_label(marker.x, marker.y - 16.0, text, text_color, true);
        }
        Some(marker)
    }

    /// Draws a centered modal banner overlay for pause, game-over, or victory states.
    pub fn banner(&mut self, kind: HudBannerKind, title: Option<&str>, subtitle: Option<&str>) {
        if self.viewport_w <= 0.0 || self.viewport_h <= 0.0 {
            return;
        }
        self.push_solid_rect(
            0.0,
            0.0,
            self.viewport_w,
            self.viewport_h,
            [0.0, 0.0, 0.0, 0.35],
        );
        let bw = (self.viewport_w * 0.42).clamp(240.0, 520.0);
        let bh = 110.0;
        let bx = (self.viewport_w - bw) * 0.5;
        let by = (self.viewport_h - bh) * 0.5;
        self.push_solid_rect(bx, by, bw, bh, kind.tint());
        let heading = title.unwrap_or(kind.default_title());
        self.push_label(
            self.viewport_w * 0.5,
            by + 34.0,
            heading,
            [0.97, 0.98, 1.0, 1.0],
            true,
        );
        if let Some(sub) = subtitle {
            self.push_label(
                self.viewport_w * 0.5,
                by + 68.0,
                sub,
                [0.80, 0.85, 0.92, 1.0],
                true,
            );
        }
    }

    pub fn quads(&self) -> &[OverlayQuad] {
        &self.quads
    }

    pub fn labels(&self) -> &[HudTextLabel] {
        &self.labels
    }

    pub fn into_parts(self) -> (Vec<OverlayQuad>, Vec<HudTextLabel>) {
        (self.quads, self.labels)
    }
}

fn sanitize_tint(tint: [f32; 4]) -> [f32; 4] {
    tint.map(|c| {
        if c.is_finite() {
            c.clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera3D, CameraPose3D, CameraView3D};

    #[test]
    fn hud_overlay_emits_valid_quads_bars_markers_and_banners() {
        let mut hud = HudOverlay3D::new(1280, 720);
        hud.crosshair(4.0, 8.0, 2.0, true, [1.0, 1.0, 1.0, 0.9]);
        assert_eq!(hud.quads().len(), 5);

        hud.meter_bar(
            24.0,
            660.0,
            200.0,
            18.0,
            0.5,
            [0.88, 0.22, 0.22, 1.0],
            [0.08, 0.09, 0.12, 0.8],
            2.0,
        );
        assert_eq!(hud.quads().len(), 7);
        let fill = hud.quads()[6];
        assert!((fill.rect[2] - fill.rect[0] - 98.0).abs() < 1e-4);

        hud.ammo_counter(12, 48, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(hud.labels().len(), 1);
        assert_eq!(hud.labels()[0].text, "12 / 48");

        let view = CameraView3D {
            camera: Camera3D::new(60.0, 0.1, 200.0).unwrap(),
            pose: CameraPose3D::new(Vec3::new(0.0, 1.6, 5.0), Vec3::NEG_Z, Vec3::Y).unwrap(),
        };
        let vp = view.view_projection(16.0 / 9.0).unwrap();
        let front = hud
            .world_prompt(
                [0.0, 1.6, 0.0],
                [0.0, 1.6, 5.0],
                vp,
                "PRESS E",
                [1.0, 0.85, 0.2, 1.0],
                [1.0, 1.0, 1.0, 1.0],
                10.0,
            )
            .expect("target in front");
        assert!(front.on_screen);
        assert!((front.x - 640.0).abs() < 1.0);
        assert!((front.y - 360.0).abs() < 1.0);

        // Behind camera returns None.
        assert!(
            project_hud_marker([0.0, 1.6, 12.0], [0.0, 1.6, 5.0], vp, 1280, 720, 24.0).is_none()
        );
        // Beyond max distance suppressed.
        assert!(
            hud.world_prompt(
                [0.0, 1.6, -50.0],
                [0.0, 1.6, 5.0],
                vp,
                "FAR",
                [1.0; 4],
                [1.0; 4],
                10.0,
            )
            .is_none()
        );

        hud.banner(HudBannerKind::GameOver, None, Some("PRESS R TO RESTART"));
        let (quads, labels) = hud.into_parts();
        let mut scene = HudOverlay3D::initial_scene();
        scene.quads = quads;
        scene
            .validate()
            .expect("OverlayScene must pass strict validation");
        assert!(labels.iter().any(|l| l.text == "GAME OVER"));
        assert!(labels.iter().any(|l| l.text == "PRESS R TO RESTART"));
    }

    #[test]
    fn hud_overlay_handles_zero_viewport_and_non_finite_ratio() {
        let mut hud = HudOverlay3D::new(0, 0);
        hud.crosshair(4.0, 8.0, 2.0, true, [1.0; 4]);
        hud.banner(HudBannerKind::Paused, None, None);
        assert!(hud.quads().is_empty());
        assert!(hud.labels().is_empty());

        hud.clear(800, 600);
        hud.meter_bar(
            10.0,
            10.0,
            100.0,
            10.0,
            f32::NAN,
            [1.0; 4],
            [0.0, 0.0, 0.0, 1.0],
            1.0,
        );
        // Only background rect emitted when ratio is NaN (clamped to 0.0).
        assert_eq!(hud.quads().len(), 1);
    }
}

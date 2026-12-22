//! Screen-space HUD for goal count, elapsed time, pause/win/loss banners, and menu.
//! Rasterizes crisp TrueType Hack glyphs via `font_atlas` (`skrifa`).
use crate::font_atlas::{GLYPH_H, GLYPH_STEP, GLYPH_W, build_atlas_texture, glyph_uv};
use crate::menu::MenuView;
use crate::play::PlayHud;
use crate::story::StoryHudView;
use luxury_render::{OverlayQuad, OverlayScene, SpriteTexture};
use luxury_runtime::{GameHud, GameStatus};
use std::time::Duration;

const PANEL_BG: [f32; 4] = [0.06, 0.08, 0.12, 0.78];
const BANNER_PAUSED: [f32; 4] = [0.10, 0.14, 0.22, 0.86];
const BANNER_WON: [f32; 4] = [0.07, 0.24, 0.12, 0.88];
const BANNER_LOST: [f32; 4] = [0.30, 0.08, 0.08, 0.88];
const FOCUS_BG: [f32; 4] = [0.22, 0.30, 0.46, 0.94];
const FOCUS_BORDER: [f32; 4] = [0.98, 0.86, 0.34, 1.0];
const TEXT_WHITE: [f32; 4] = [0.96, 0.97, 0.99, 1.0];
const TEXT_MUTED: [f32; 4] = [0.76, 0.82, 0.90, 1.0];
const TEXT_ACCENT: [f32; 4] = [0.98, 0.86, 0.34, 1.0];

pub(crate) fn layout_scale(height: u32, text_scale: f32) -> f32 {
    let text_scale = if text_scale.is_finite() && text_scale > 0.0 {
        text_scale
    } else {
        1.0
    };
    ((height as f32 / 270.0) * text_scale)
        .clamp(1.0, 5.0)
        .round()
}

pub fn initial_scene() -> OverlayScene {
    OverlayScene {
        textures: vec![
            SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            },
            build_atlas_texture(),
        ],
        quads: Vec::new(),
    }
}

pub fn format_top_line(hud: &PlayHud) -> String {
    let tenths = (hud.elapsed.as_millis() / 100) % 10;
    let total_secs = hud.elapsed.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!(
        "GOALS {}/{}  TIME {:02}:{:02}.{}",
        hud.game.goals_collected, hud.game.goals_total, mins, secs, tenths
    )
}

pub fn banner_lines(hud: &PlayHud) -> Option<(&'static str, &'static str, [f32; 4])> {
    match hud.game.status {
        GameStatus::Won => Some(("YOU WIN", "PRESS R TO RESTART", BANNER_WON)),
        GameStatus::Lost => Some(("GAME OVER", "PRESS R TO RESTART", BANNER_LOST)),
        GameStatus::Playing if hud.paused => {
            Some(("PAUSED", "P RESUME  R RESTART  M MUTE", BANNER_PAUSED))
        }
        GameStatus::Playing => None,
    }
}

/// Adapts the 3D runtime's run snapshot to the HUD data model so the 3D
/// playable shows the same goal counter, timer and banners as the 2D game
/// (one HUD implementation, two runtimes). `elapsed` is derived from the
/// fixed step and the tick count — the runtime owns time, the HUD only
/// formats it; a `paused` 3D session freezes ticks and therefore the timer.
pub fn from_3d(hud: &luxury_runtime::GameHud3D, step: Duration, paused: bool) -> PlayHud {
    PlayHud {
        game: GameHud {
            status: hud.status,
            goals_total: hud.goals_total,
            goals_collected: hud.goals_collected,
            goals_remaining: hud.goals_total.saturating_sub(hud.goals_collected),
            tick: hud.tick,
        },
        elapsed: step.saturating_mul(u32::try_from(hud.tick).unwrap_or(u32::MAX)),
        paused,
    }
}

/// Builds the overlay for one frame. `text_scale` is the player's authored UI
/// text multiplier (`1.0` = default). It multiplies the DPI-derived pixel
/// scale. The pixel scale is rounded to whole pixels (crisp glyphs) and kept
/// in `1..=5`: the floor is the smallest readable glyph (7 px), the ceiling
/// stops a large setting on a small window from pushing text off-screen; the
/// layout still fits the panel to the content. Because the scale is integral,
/// two settings can coincide on a short frame (on a 288 px frame 0.75 and 1.0
/// are both one pixel per texel row); they separate on taller frames, which
/// the GPU scaling test pins. Non-finite or non-positive input is treated as
/// `1.0` rather than producing NaN rectangles.
pub fn build_quads(
    hud: &PlayHud,
    muted: bool,
    width: u32,
    height: u32,
    text_scale: f32,
) -> Vec<OverlayQuad> {
    build_quads_with_menu(hud, muted, None, width, height, text_scale)
}

pub fn build_quads_with_menu(
    hud: &PlayHud,
    muted: bool,
    menu: Option<&MenuView>,
    width: u32,
    height: u32,
    text_scale: f32,
) -> Vec<OverlayQuad> {
    build_quads_with_menu_and_story(hud, muted, menu, None, width, height, text_scale)
}

pub fn build_quads_with_menu_and_story(
    hud: &PlayHud,
    muted: bool,
    menu: Option<&MenuView>,
    story: Option<&StoryHudView>,
    width: u32,
    height: u32,
    text_scale: f32,
) -> Vec<OverlayQuad> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let text_scale = if text_scale.is_finite() && text_scale > 0.0 {
        text_scale
    } else {
        1.0
    };
    let mut quads = Vec::new();
    let w = width as f32;
    let h = height as f32;
    let scale = ((h / 270.0) * text_scale).clamp(1.0, 5.0).round();
    let pad = 4.0 * scale;

    let top_line = story.map_or_else(|| format_top_line(hud), |s| s.header.clone());
    let hint_line = if let Some(s) = story {
        s.objective.as_str()
    } else if muted {
        "ESC MENU  R RESTART  M MUTED"
    } else {
        "ESC MENU  R RESTART  M MUTE"
    };
    let sub_hint = if story.is_some() {
        Some(if muted {
            "WASD MOVE  MOUSE ORBIT  E ACT  R RESET  M MUTED"
        } else {
            "WASD MOVE  MOUSE ORBIT  E ACT  R RESET  M MUTE"
        })
    } else {
        None
    };
    let top_w = text_width(&top_line, scale);
    let hint_w = text_width(hint_line, scale * 0.65);
    let sub_w = sub_hint.map_or(0.0, |t| text_width(t, (scale * 0.5).max(1.0)));
    let box_w = top_w.max(hint_w).max(sub_w) + pad * 2.0;
    let extra_h = if sub_hint.is_some() {
        GLYPH_H as f32 * (scale * 0.5).max(1.0) + pad * 0.5
    } else {
        0.0
    };
    let box_h = GLYPH_H as f32 * scale + GLYPH_H as f32 * scale * 0.65 + extra_h + pad * 2.4;
    let margin = 12.0;
    quads.push(solid_rect(
        [
            margin,
            margin,
            (margin + box_w).min(w),
            (margin + box_h).min(h),
        ],
        PANEL_BG,
    ));
    push_text(
        &mut quads,
        &top_line,
        margin + pad,
        margin + pad,
        scale,
        if story.is_some() {
            TEXT_ACCENT
        } else {
            TEXT_WHITE
        },
    );
    push_text(
        &mut quads,
        hint_line,
        margin + pad,
        margin + pad + GLYPH_H as f32 * scale + pad * 0.5,
        scale * 0.65,
        if story.is_none() && muted {
            TEXT_ACCENT
        } else {
            TEXT_MUTED
        },
    );
    if let Some(sub) = sub_hint {
        push_text(
            &mut quads,
            sub,
            margin + pad,
            margin + pad + GLYPH_H as f32 * scale + GLYPH_H as f32 * scale * 0.65 + pad * 0.9,
            (scale * 0.5).max(1.0),
            TEXT_MUTED,
        );
    }

    if let Some(view) = menu {
        push_menu_panel(&mut quads, view, w, h, scale);
    } else if let Some(s) = story
        && let (Some(title), Some(sub)) = (s.won_title.as_deref(), s.won_subtitle.as_deref())
    {
        push_center_banner(&mut quads, title, sub, BANNER_WON, w, h, scale, pad);
    } else if let Some((title, sub, bg)) = banner_lines(hud) {
        push_center_banner(&mut quads, title, sub, bg, w, h, scale, pad);
    }

    if menu.is_none()
        && let Some(s) = story
    {
        push_story_overlays(&mut quads, s, w, h, scale);
    }

    quads
}

#[allow(clippy::too_many_arguments)]
fn push_center_banner(
    quads: &mut Vec<OverlayQuad>,
    title: &str,
    sub: &str,
    bg: [f32; 4],
    w: f32,
    h: f32,
    scale: f32,
    pad: f32,
) {
    let title_scale = scale * 1.45;
    let sub_scale = scale * 0.85;
    let title_w = text_width(title, title_scale);
    let sub_w = text_width(sub, sub_scale);
    let bw = (title_w.max(sub_w) + pad * 4.0).min(w);
    let bh = GLYPH_H as f32 * title_scale + GLYPH_H as f32 * sub_scale + pad * 3.5;
    let left = ((w - bw) * 0.5).max(0.0);
    let top = ((h - bh) * 0.5).max(0.0);
    quads.push(solid_rect(
        [left, top, (left + bw).min(w), (top + bh).min(h)],
        bg,
    ));
    push_text(
        quads,
        title,
        left + (bw - title_w).max(0.0) * 0.5,
        top + pad * 1.2,
        title_scale,
        TEXT_ACCENT,
    );
    push_text(
        quads,
        sub,
        left + (bw - sub_w).max(0.0) * 0.5,
        top + pad * 1.9 + GLYPH_H as f32 * title_scale,
        sub_scale,
        TEXT_WHITE,
    );
}

fn wrap_ascii_lines(text: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let next_len = if current.is_empty() {
            word.len()
        } else {
            current.len() + 1 + word.len()
        };
        if next_len > max_chars && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn push_story_overlays(
    quads: &mut Vec<OverlayQuad>,
    story: &StoryHudView,
    w: f32,
    h: f32,
    scale: f32,
) {
    let pad = 3.5 * scale;
    let mut bottom_cursor = h - 14.0;

    if let Some(dialogue) = story.dialogue.as_deref() {
        let text_scale = (scale * 0.72).max(1.0);
        let max_w = (w - 48.0).max(120.0);
        let step_px = (GLYPH_STEP as f32 * text_scale).max(1.0);
        let max_chars = ((max_w - pad * 2.0) / step_px).floor().max(18.0) as usize;
        let lines = wrap_ascii_lines(dialogue, max_chars);
        let line_h = GLYPH_H as f32 * text_scale + pad * 0.5;
        let widest = lines
            .iter()
            .map(|l| text_width(l, text_scale))
            .fold(0.0_f32, f32::max);
        let bw = (widest + pad * 3.0).min(w - 24.0);
        let bh = lines.len() as f32 * line_h + pad * 1.8;
        let left = ((w - bw) * 0.5).max(12.0);
        let top = (bottom_cursor - bh).max(12.0);
        quads.push(solid_rect([left, top, left + bw, top + bh], PANEL_BG));
        quads.push(solid_rect(
            [left, top, left + bw, (top + 2.0).min(top + bh)],
            FOCUS_BORDER,
        ));
        for (i, line) in lines.iter().enumerate() {
            let lw = text_width(line, text_scale);
            push_text(
                quads,
                line,
                left + (bw - lw).max(0.0) * 0.5,
                top + pad * 1.0 + i as f32 * line_h,
                text_scale,
                TEXT_WHITE,
            );
        }
        bottom_cursor = top - 10.0;
    }

    if let Some(prompt) = story.prompt.as_deref() {
        let p_scale = (scale * 0.82).max(1.0);
        let pw = text_width(prompt, p_scale);
        let bw = (pw + pad * 3.0).min(w - 24.0);
        let bh = GLYPH_H as f32 * p_scale + pad * 1.8;
        let left = ((w - bw) * 0.5).max(12.0);
        let top = (bottom_cursor - bh).max(12.0);
        quads.push(solid_rect([left, top, left + bw, top + bh], FOCUS_BG));
        quads.push(solid_rect(
            [left, top, left + bw, (top + 2.0).min(top + bh)],
            FOCUS_BORDER,
        ));
        push_text(
            quads,
            prompt,
            left + (bw - pw).max(0.0) * 0.5,
            top + pad * 0.9,
            p_scale,
            TEXT_ACCENT,
        );
    }
}

fn push_menu_panel(quads: &mut Vec<OverlayQuad>, view: &MenuView, w: f32, h: f32, base_scale: f32) {
    let mut item_scale = base_scale.max(1.0);
    // Shrink item scale if needed so tall settings lists fit within small viewports.
    let line_count = view.rows.len() as f32
        + 2.5
        + if view.scroll_hint.is_some() { 1.0 } else { 0.0 }
        + if view.status.is_some() { 1.0 } else { 0.0 };
    while item_scale > 1.0
        && line_count * (GLYPH_H as f32 * item_scale + 4.0 * item_scale) > h * 0.82
    {
        item_scale = (item_scale - 0.5).max(1.0);
    }
    let pad = 4.0 * item_scale;
    let title_scale = item_scale * 1.25;
    let hint_scale = (item_scale * 0.65).max(1.0);
    let row_h = GLYPH_H as f32 * item_scale + pad * 1.1;

    let mut content_w = text_width(view.title, title_scale).max(text_width(view.hint, hint_scale));
    for row in &view.rows {
        let formatted = format!("> {}", row.label);
        content_w = content_w.max(text_width(&formatted, item_scale) + pad * 2.0);
    }
    if let Some(status) = view.status {
        content_w = content_w.max(text_width(status, hint_scale));
    }
    if let Some(scroll) = view.scroll_hint {
        content_w = content_w.max(text_width(scroll, hint_scale));
    }
    let bw = (content_w + pad * 4.0).min(w);
    let mut bh = pad * 2.0
        + GLYPH_H as f32 * title_scale
        + pad
        + view.rows.len() as f32 * (row_h + pad * 0.35)
        + GLYPH_H as f32 * hint_scale
        + pad;
    if view.scroll_hint.is_some() {
        bh += GLYPH_H as f32 * hint_scale + pad * 0.5;
    }
    if view.status.is_some() {
        bh += GLYPH_H as f32 * hint_scale + pad * 0.5;
    }
    bh = bh.min(h);
    let left = ((w - bw) * 0.5).max(0.0);
    let top = ((h - bh) * 0.5).max(0.0);
    quads.push(solid_rect(
        [left, top, (left + bw).min(w), (top + bh).min(h)],
        BANNER_PAUSED,
    ));

    let mut y = top + pad * 1.2;
    let title_w = text_width(view.title, title_scale);
    push_text(
        quads,
        view.title,
        (left + (bw - title_w) * 0.5).max(left + pad),
        y,
        title_scale,
        TEXT_ACCENT,
    );
    y += GLYPH_H as f32 * title_scale + pad;

    let row_x = left + pad * 1.5;
    let row_w = (bw - pad * 3.0).max(1.0);
    let border = (item_scale * 0.5).max(1.0);
    for row in &view.rows {
        if y + row_h > top + bh - pad {
            break;
        }
        if row.focused {
            let rx0 = row_x;
            let ry0 = y;
            let rx1 = (row_x + row_w).min(left + bw);
            let ry1 = (y + row_h).min(top + bh);
            quads.push(solid_rect([rx0, ry0, rx1, ry1], FOCUS_BG));
            // Visible focus frame (top, bottom, left, right edges).
            quads.push(solid_rect(
                [rx0, ry0, rx1, (ry0 + border).min(ry1)],
                FOCUS_BORDER,
            ));
            quads.push(solid_rect(
                [rx0, (ry1 - border).max(ry0), rx1, ry1],
                FOCUS_BORDER,
            ));
            quads.push(solid_rect(
                [rx0, ry0, (rx0 + border).min(rx1), ry1],
                FOCUS_BORDER,
            ));
            quads.push(solid_rect(
                [(rx1 - border).max(rx0), ry0, rx1, ry1],
                FOCUS_BORDER,
            ));
        }
        let line = if row.focused {
            format!("> {}", row.label)
        } else {
            format!("  {}", row.label)
        };
        push_text(
            quads,
            &line,
            row_x + pad * 0.6,
            y + pad * 0.55,
            item_scale,
            if row.focused { TEXT_ACCENT } else { TEXT_WHITE },
        );
        y += row_h + pad * 0.35;
    }

    if let Some(scroll) = view.scroll_hint
        && y + GLYPH_H as f32 * hint_scale <= top + bh
    {
        push_text(quads, scroll, row_x, y, hint_scale, TEXT_MUTED);
        y += GLYPH_H as f32 * hint_scale + pad * 0.5;
    }
    if let Some(status) = view.status
        && y + GLYPH_H as f32 * hint_scale <= top + bh
    {
        push_text(quads, status, row_x, y, hint_scale, TEXT_ACCENT);
        y += GLYPH_H as f32 * hint_scale + pad * 0.5;
    }
    if y + GLYPH_H as f32 * hint_scale <= top + bh {
        push_text(quads, view.hint, row_x, y, hint_scale, TEXT_MUTED);
    }
}

pub(crate) fn solid_rect(rect: [f32; 4], tint: [f32; 4]) -> OverlayQuad {
    OverlayQuad {
        texture_index: 0,
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        tint,
    }
}

pub(crate) fn text_width(text: &str, scale: f32) -> f32 {
    let count = text.chars().count();
    if count == 0 {
        0.0
    } else {
        (count as f32 * GLYPH_STEP as f32 - 1.0) * scale
    }
}

pub(crate) fn push_text(
    quads: &mut Vec<OverlayQuad>,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    tint: [f32; 4],
) {
    let gw = GLYPH_W as f32 * scale;
    let gh = GLYPH_H as f32 * scale;
    let step = GLYPH_STEP as f32 * scale;
    for (idx, byte) in text.bytes().enumerate() {
        if byte == b' ' {
            continue;
        }
        let gx = x + idx as f32 * step;
        quads.push(OverlayQuad {
            texture_index: 1,
            rect: [gx, y, gx + gw, y + gh],
            uv: glyph_uv(byte),
            tint,
        });
    }
}

/// Draws a clean top-left telemetry panel for the interactive Character Test Gym.
pub fn push_gym_panel(
    quads: &mut Vec<OverlayQuad>,
    gym: &crate::gym::GymHudView,
    width: u32,
    height: u32,
    text_scale: f32,
) {
    if width == 0 || height == 0 {
        return;
    }
    let scale = layout_scale(height, text_scale);
    let pad = 4.0 * scale;
    let s_sub = (scale * 0.62).max(1.0);
    let s_ctrl = (scale * 0.50).max(1.0);
    let w1 = text_width(&gym.title, scale);
    let w2 = text_width(&gym.status_line, s_sub);
    let w3 = text_width(&gym.detail_line, s_sub);
    let w4 = text_width(&gym.controls_line, s_ctrl);
    let box_w = w1.max(w2).max(w3).max(w4) + pad * 2.0;
    let line_gap = pad * 0.45;
    let box_h = GLYPH_H as f32 * (scale + s_sub * 2.0 + s_ctrl) + line_gap * 3.0 + pad * 2.0;
    let x0 = 12.0;
    let y0 = 12.0;
    // Clear previous default top-left box when Gym HUD takes ownership of the HUD slot.
    quads.clear();
    quads.push(solid_rect(
        [
            x0,
            y0,
            (x0 + box_w).min(width as f32),
            (y0 + box_h).min(height as f32),
        ],
        PANEL_BG,
    ));
    let mut y = y0 + pad;
    push_text(quads, &gym.title, x0 + pad, y, scale, TEXT_ACCENT);
    y += GLYPH_H as f32 * scale + line_gap;
    push_text(quads, &gym.status_line, x0 + pad, y, s_sub, TEXT_WHITE);
    y += GLYPH_H as f32 * s_sub + line_gap;
    push_text(quads, &gym.detail_line, x0 + pad, y, s_sub, TEXT_MUTED);
    y += GLYPH_H as f32 * s_sub + line_gap;
    push_text(quads, &gym.controls_line, x0 + pad, y, s_ctrl, TEXT_MUTED);
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_runtime::GameHud;
    use std::time::Duration;

    fn sample_hud(status: GameStatus, paused: bool) -> PlayHud {
        PlayHud {
            game: GameHud {
                status,
                goals_total: 2,
                goals_collected: 1,
                goals_remaining: 1,
                tick: 125,
            },
            elapsed: Duration::from_millis(1250),
            paused,
        }
    }

    #[test]
    fn atlas_and_hud_quads_validate_and_reflect_status() {
        let mut scene = initial_scene();
        scene.validate().unwrap();
        assert_eq!(scene.textures.len(), 2);

        let playing = sample_hud(GameStatus::Playing, false);
        assert_eq!(format_top_line(&playing), "GOALS 1/2  TIME 00:01.2");
        assert!(banner_lines(&playing).is_none());

        let playing_quads = build_quads(&playing, false, 960, 540, 1.0);
        let paused_quads = build_quads(&sample_hud(GameStatus::Playing, true), true, 960, 540, 1.0);
        let won_quads = build_quads(&sample_hud(GameStatus::Won, false), false, 960, 540, 1.0);
        let lost_quads = build_quads(&sample_hud(GameStatus::Lost, false), false, 960, 540, 1.0);

        assert!(paused_quads.len() > playing_quads.len());
        assert!(won_quads.len() > playing_quads.len());
        assert!(lost_quads.len() > playing_quads.len());

        for quads in [playing_quads, paused_quads, won_quads, lost_quads] {
            scene.quads = quads;
            scene.validate().unwrap();
            for quad in &scene.quads {
                assert!(quad.rect[2] <= 960.0 && quad.rect[3] <= 540.0);
            }
        }

        assert!(build_quads(&playing, false, 0, 540, 1.0).is_empty());
        assert!(build_quads(&playing, false, 960, 0, 1.0).is_empty());
    }

    /// M5 text scale: a larger setting makes text bigger, never leaves the
    /// window, caps at the default maximum, and ignores garbage instead of
    /// producing NaN rectangles.
    #[test]
    fn text_scale_enlarges_hud_but_never_leaves_the_window() {
        let playing = sample_hud(GameStatus::Playing, false);
        let won = sample_hud(GameStatus::Won, false);
        let base = build_quads(&playing, false, 960, 540, 1.0);
        let large = build_quads(&playing, false, 960, 540, 2.0);
        // The panel background is the first quad; larger text -> wider panel.
        let base_width = base[0].rect[2] - base[0].rect[0];
        let large_width = large[0].rect[2] - large[0].rect[0];
        assert!(
            large_width > base_width,
            "text scale must enlarge the HUD: {large_width} vs {base_width}"
        );
        // Nothing may leave the window at any setting, including the banner.
        for quads in [
            build_quads(&playing, false, 960, 540, 0.75),
            build_quads(&playing, false, 960, 540, 2.0),
            build_quads(&won, false, 960, 540, 2.0),
            build_quads(&won, false, 320, 180, 2.0),
        ] {
            for quad in &quads {
                assert!(
                    quad.rect.iter().all(|value| value.is_finite()),
                    "non-finite rect: {:?}",
                    quad.rect
                );
                assert!(
                    quad.rect[0] >= 0.0 && quad.rect[1] >= 0.0,
                    "rect starts off-screen: {:?}",
                    quad.rect
                );
            }
        }
        // Garbage is treated as the default rather than NaN.
        for garbage in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert_eq!(build_quads(&playing, false, 960, 540, garbage), base);
        }
        // The cap holds: on a tall window the DPI scale alone already reaches
        // the ceiling, so text_scale cannot push it further.
        let tall_default = build_quads(&playing, false, 960, 2160, 1.0);
        let tall_large = build_quads(&playing, false, 960, 2160, 2.0);
        assert_eq!(tall_default[0].rect, tall_large[0].rect);
    }

    /// Found by the GPU scaling test (round 43): with a floor of 2 every
    /// setting on a frame shorter than 720 px collapsed to the same scale, so
    /// the accessibility setting silently did nothing on small windows. The
    /// floor is 1 and the maximum setting must visibly enlarge the HUD on a
    /// small frame too; the minimum must shrink it where the DPI term allows.
    #[test]
    fn text_scale_takes_effect_on_small_frames() {
        let playing = sample_hud(GameStatus::Playing, false);
        let panel_width = |quads: &[OverlayQuad]| quads[0].rect[2] - quads[0].rect[0];
        for (width, height) in [(512u32, 288u32), (960u32, 540u32), (1280u32, 720u32)] {
            let small = build_quads(&playing, false, width, height, 0.75);
            let default = build_quads(&playing, false, width, height, 1.0);
            let large = build_quads(&playing, false, width, height, 2.0);
            assert!(
                panel_width(&large) > panel_width(&default),
                "2.0 enlarges the HUD on {width}x{height}: {} vs {}",
                panel_width(&large),
                panel_width(&default)
            );
            assert!(
                panel_width(&small) <= panel_width(&default),
                "0.75 never enlarges the HUD on {width}x{height}"
            );
            // Integral scale means 0.75 and 1.0 coincide only on short frames.
            let coincide =
                (height as f32 / 270.0 * 0.75).round() == (height as f32 / 270.0).round();
            assert_eq!(
                panel_width(&small) == panel_width(&default),
                coincide,
                "coincidence must follow the integral scale on {width}x{height}"
            );
            for quad in large.iter().chain(&small) {
                assert!(
                    quad.rect[0] >= 0.0
                        && quad.rect[1] >= 0.0
                        && quad.rect.iter().all(|v| v.is_finite())
                );
            }
        }
    }

    /// The 3D playable shares the 2D HUD: the adapter maps every counter,
    /// derives the timer from ticks and keeps the pause banner the 3D session
    /// asks for. It is a pure data mapping — the banner/layout logic is the
    /// one the 2D tests already pin.
    #[test]
    fn three_dimensional_run_maps_onto_the_shared_hud() {
        use luxury_runtime::GameHud3D;
        let step = Duration::from_millis(10);
        let run = |status, collected, tick| GameHud3D {
            status,
            goals_total: 3,
            goals_collected: collected,
            tick,
        };
        let playing = from_3d(&run(GameStatus::Playing, 1, 250), step, false);
        assert_eq!(playing.game.goals_remaining, 2);
        assert_eq!(playing.elapsed, Duration::from_millis(2_500));
        assert!(!playing.paused);
        assert!(banner_lines(&playing).is_none());
        assert!(format_top_line(&playing).starts_with("GOALS 1/3  TIME 00:02.5"));
        let paused = from_3d(&run(GameStatus::Playing, 1, 250), step, true);
        assert_eq!(paused.elapsed, playing.elapsed, "pausing freezes the timer");
        assert_eq!(banner_lines(&paused).map(|l| l.0), Some("PAUSED"));
        let won = from_3d(&run(GameStatus::Won, 3, 480), step, false);
        assert_eq!(won.game.goals_remaining, 0);
        assert_eq!(won.elapsed, Duration::from_millis(4_800));
        assert_eq!(banner_lines(&won).map(|l| l.0), Some("YOU WIN"));
        // A corrupt snapshot cannot underflow the remaining count.
        let corrupt = from_3d(&run(GameStatus::Lost, 5, 0), step, false);
        assert_eq!(corrupt.game.goals_remaining, 0);
        assert_eq!(banner_lines(&corrupt).map(|l| l.0), Some("GAME OVER"));
    }

    #[test]
    fn menu_panel_renders_focus_highlight_and_stays_in_viewport() {
        use crate::menu::MenuState;
        use crate::settings::PlayerSettings;
        let paused = sample_hud(GameStatus::Playing, true);
        let settings = PlayerSettings::default();
        let mut menu = MenuState::new();
        menu.open_pause();
        let view = menu.view(&settings).unwrap();
        for text_scale in [0.75, 1.0, 2.0] {
            let quads = build_quads_with_menu(&paused, false, Some(&view), 960, 540, text_scale);
            assert!(
                quads.iter().any(|q| q.tint == FOCUS_BORDER),
                "visible focus border missing at scale {text_scale}"
            );
            for quad in &quads {
                assert!(quad.rect.iter().all(|v| v.is_finite()));
                assert!(quad.rect[0] >= 0.0 && quad.rect[1] >= 0.0);
            }
        }
    }
}

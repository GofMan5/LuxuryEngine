//! Crisp TrueType glyph atlas rasterized offline via `skrifa` + `Hack-Regular.ttf`
//! (`epaint_default_fonts`) with 4x4 supersampled non-zero winding coverage.
use epaint_default_fonts::HACK_REGULAR;
use luxury_render::SpriteTexture;
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};

pub const GLYPH_W: u32 = 5;
pub const GLYPH_H: u32 = 7;
pub const GLYPH_STEP: u32 = 6;

pub const CELL_W: u32 = 20;
pub const CELL_H: u32 = 28;
pub const CELL_STEP: u32 = 22;

pub const ATLAS_CHARS: &[u8] = b" 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ/:.><-%+()[]=,";
const ATLAS_COLS: u32 = ATLAS_CHARS.len() as u32;
const ATLAS_W: u32 = ATLAS_COLS * CELL_STEP;
const ATLAS_H: u32 = CELL_H;
const FONT_PX: f32 = 25.0;

#[derive(Default)]
struct FlattenPen {
    edges: Vec<(f32, f32, f32, f32)>,
    start: (f32, f32),
    cursor: (f32, f32),
}

impl OutlinePen for FlattenPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = (x, y);
        self.cursor = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if (x - self.cursor.0).abs() > 1e-4 || (y - self.cursor.1).abs() > 1e-4 {
            self.edges.push((self.cursor.0, self.cursor.1, x, y));
        }
        self.cursor = (x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (x0, y0) = self.cursor;
        const STEPS: usize = 8;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let px = u * u * x0 + 2.0 * u * t * cx0 + t * t * x;
            let py = u * u * y0 + 2.0 * u * t * cy0 + t * t * y;
            self.line_to(px, py);
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (x0, y0) = self.cursor;
        const STEPS: usize = 10;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let u2 = u * u;
            let t2 = t * t;
            let px = u2 * u * x0 + 3.0 * u2 * t * cx0 + 3.0 * u * t2 * cx1 + t2 * t * x;
            let py = u2 * u * y0 + 3.0 * u2 * t * cy0 + 3.0 * u * t2 * cy1 + t2 * t * y;
            self.line_to(px, py);
        }
    }

    fn close(&mut self) {
        let (sx, sy) = self.start;
        self.line_to(sx, sy);
    }
}

/// Texture UVs `[u0, v0, u1, v1]` for character `ch` in `build_atlas_texture()`.
pub fn glyph_uv(ch: u8) -> [f32; 4] {
    let target = ch.to_ascii_uppercase();
    let idx = ATLAS_CHARS
        .iter()
        .position(|&candidate| candidate == target)
        .unwrap_or(0) as f32;
    let x0 = idx * CELL_STEP as f32;
    [
        (x0 + 0.5) / ATLAS_W as f32,
        0.5 / ATLAS_H as f32,
        (x0 + CELL_W as f32 - 0.5) / ATLAS_W as f32,
        (CELL_H as f32 - 0.5) / ATLAS_H as f32,
    ]
}

/// Builds the RGBA8 TrueType font atlas containing antialiased monospace Hack glyphs.
pub fn build_atlas_texture() -> SpriteTexture {
    let font = FontRef::new(HACK_REGULAR).expect("bundled Hack font is valid");
    let size = Size::new(FONT_PX);
    let metrics = font.metrics(size, LocationRef::default());
    let glyph_metrics = font.glyph_metrics(size, LocationRef::default());
    let outlines = font.outline_glyphs();
    let baseline_y = metrics.ascent + 2.0;

    let mut rgba = vec![0u8; (ATLAS_W * ATLAS_H * 4) as usize];
    for (idx, &byte) in ATLAS_CHARS.iter().enumerate() {
        if byte == b' ' {
            continue;
        }
        let Some(gid) = font.charmap().map(char::from(byte)) else {
            continue;
        };
        let Some(outline) = outlines.get(gid) else {
            continue;
        };
        let mut pen = FlattenPen::default();
        if outline
            .draw(
                DrawSettings::unhinted(size, LocationRef::default()),
                &mut pen,
            )
            .is_err()
            || pen.edges.is_empty()
        {
            continue;
        }
        let advance = glyph_metrics.advance_width(gid).unwrap_or(15.0);
        let x_offset = ((CELL_W as f32 - advance) * 0.5).max(0.5);
        let base_x = idx as u32 * CELL_STEP;

        rasterize_cell(
            &pen.edges, x_offset, baseline_y, base_x, &mut rgba, ATLAS_W, CELL_W, CELL_H,
        );
    }

    SpriteTexture {
        width: ATLAS_W,
        height: ATLAS_H,
        rgba,
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_cell(
    edges: &[(f32, f32, f32, f32)],
    x_offset: f32,
    baseline_y: f32,
    atlas_base_x: u32,
    rgba: &mut [u8],
    atlas_w: u32,
    cell_w: u32,
    cell_h: u32,
) {
    const SUB: usize = 4;
    const INV_SUB: f32 = 1.0 / (SUB as f32);

    for py in 0..cell_h {
        for px in 0..cell_w {
            let mut covered = 0u32;
            for sy_i in 0..SUB {
                let fy = baseline_y - (py as f32 + (sy_i as f32 + 0.5) * INV_SUB);
                for sx_i in 0..SUB {
                    let fx = (px as f32 + (sx_i as f32 + 0.5) * INV_SUB) - x_offset;
                    if point_in_nonzero_winding(edges, fx, fy) {
                        covered += 1;
                    }
                }
            }
            if covered > 0 {
                let alpha = ((covered * 255) / (SUB * SUB) as u32) as u8;
                let off = ((py * atlas_w + atlas_base_x + px) * 4) as usize;
                rgba[off..off + 4].copy_from_slice(&[255, 255, 255, alpha]);
            }
        }
    }
}

fn point_in_nonzero_winding(edges: &[(f32, f32, f32, f32)], px: f32, py: f32) -> bool {
    let mut winding = 0i32;
    for &(x0, y0, x1, y1) in edges {
        if y0 <= py && y1 > py {
            let cross = (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0);
            if cross > 0.0 {
                winding += 1;
            }
        } else if y1 <= py && y0 > py {
            let cross = (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0);
            if cross < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skrifa_atlas_renders_crisp_glyphs_with_hollow_interiors() {
        let tex = build_atlas_texture();
        assert_eq!(tex.width, ATLAS_W);
        assert_eq!(tex.height, CELL_H);
        assert_eq!(tex.rgba.len(), (ATLAS_W * CELL_H * 4) as usize);

        let alpha_at = |ch: u8, px: u32, py: u32| -> u8 {
            let idx = ATLAS_CHARS.iter().position(|&c| c == ch).unwrap() as u32;
            let x = idx * CELL_STEP + px;
            tex.rgba[((py * tex.width + x) * 4 + 3) as usize]
        };

        let mut a_lit = 0usize;
        for py in 0..CELL_H {
            for px in 0..CELL_W {
                if alpha_at(b'A', px, py) > 128 {
                    a_lit += 1;
                }
            }
        }
        assert!(
            a_lit >= 30,
            "expected crisp filled glyph for 'A', got {a_lit}"
        );
        // Center of 'O' must remain unfilled (interior hole winding cancels to 0).
        assert_eq!(alpha_at(b'O', CELL_W / 2, CELL_H / 2), 0);
        // Space cell remains completely transparent.
        for py in 0..CELL_H {
            for px in 0..CELL_W {
                assert_eq!(alpha_at(b' ', px, py), 0);
            }
        }
    }
}

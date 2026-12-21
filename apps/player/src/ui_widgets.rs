//! Declarative screen-space UI widget toolkit (`Panel`, `Label`, `Bar`,
//! `Button`, `Crosshair`) and the `F1` Engine Developer Profiler Overlay.
use crate::hud::{layout_scale, push_text, solid_rect, text_width};
use luxury_render::OverlayQuad;

/// Declarative screen-space UI primitives compiled directly into `OverlayQuad`s.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayWidget {
    Panel {
        rect: [f32; 4],
        bg: [f32; 4],
        border: Option<([f32; 4], f32)>,
    },
    Label {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        color: [f32; 4],
    },
    Bar {
        rect: [f32; 4],
        fraction: f32,
        fill: [f32; 4],
        bg: [f32; 4],
    },
    Button {
        rect: [f32; 4],
        label: String,
        scale: f32,
        focused: bool,
    },
    Crosshair {
        cx: f32,
        cy: f32,
        arm: f32,
        thickness: f32,
        color: [f32; 4],
    },
}

/// Appends quads for a single widget, clamping coordinates cleanly within `viewport`.
pub fn push_widget(quads: &mut Vec<OverlayQuad>, widget: &OverlayWidget, viewport: (f32, f32)) {
    let (vw, vh) = viewport;
    let clamp_rect = |r: [f32; 4]| -> Option<[f32; 4]> {
        let x0 = r[0].clamp(0.0, vw);
        let y0 = r[1].clamp(0.0, vh);
        let x1 = r[2].clamp(0.0, vw);
        let y1 = r[3].clamp(0.0, vh);
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
    };
    match widget {
        OverlayWidget::Panel { rect, bg, border } => {
            if let Some(r) = clamp_rect(*rect) {
                quads.push(solid_rect(r, *bg));
                if let Some((bcol, bw)) = border {
                    let t = (*bw).max(1.0);
                    for edge in [
                        [r[0], r[1], r[2], (r[1] + t).min(r[3])],
                        [r[0], (r[3] - t).max(r[1]), r[2], r[3]],
                        [r[0], r[1], (r[0] + t).min(r[2]), r[3]],
                        [(r[2] - t).max(r[0]), r[1], r[2], r[3]],
                    ] {
                        if let Some(er) = clamp_rect(edge) {
                            quads.push(solid_rect(er, *bcol));
                        }
                    }
                }
            }
        }
        OverlayWidget::Label {
            x,
            y,
            text,
            scale,
            color,
        } => {
            if *x >= 0.0 && *y >= 0.0 && *x < vw && *y < vh {
                push_text(quads, text, *x, *y, *scale, *color);
            }
        }
        OverlayWidget::Bar {
            rect,
            fraction,
            fill,
            bg,
        } => {
            if let Some(r) = clamp_rect(*rect) {
                quads.push(solid_rect(r, *bg));
                let f = fraction.clamp(0.0, 1.0);
                let fill_w = (r[2] - r[0]) * f;
                if fill_w > 0.5 {
                    quads.push(solid_rect([r[0], r[1], r[0] + fill_w, r[3]], *fill));
                }
            }
        }
        OverlayWidget::Button {
            rect,
            label,
            scale,
            focused,
        } => {
            let (bg, border, text_col) = if *focused {
                (
                    [0.22, 0.30, 0.46, 0.94],
                    Some(([0.98, 0.86, 0.34, 1.0], 1.5)),
                    [0.98, 0.86, 0.34, 1.0],
                )
            } else {
                ([0.10, 0.14, 0.22, 0.82], None, [0.82, 0.86, 0.94, 1.0])
            };
            push_widget(
                quads,
                &OverlayWidget::Panel {
                    rect: *rect,
                    bg,
                    border,
                },
                viewport,
            );
            let tw = text_width(label, *scale);
            let tx = (rect[0] + (rect[2] - rect[0] - tw) * 0.5).max(rect[0] + 4.0);
            let ty = rect[1] + ((rect[3] - rect[1]) - 7.0 * scale) * 0.5;
            push_text(quads, label, tx, ty.max(0.0), *scale, text_col);
        }
        OverlayWidget::Crosshair {
            cx,
            cy,
            arm,
            thickness,
            color,
        } => {
            let half = thickness * 0.5;
            for r in [
                [cx - arm, cy - half, cx + arm, cy + half],
                [cx - half, cy - arm, cx + half, cy + arm],
            ] {
                if let Some(cr) = clamp_rect(r) {
                    quads.push(solid_rect(cr, *color));
                }
            }
        }
    }
}

/// Rolling frame-time tracker producing live `fps`, `avg_ms`, `max_ms`, `p1_low_ms`.
#[derive(Debug, Clone)]
pub struct FrameTracker {
    samples_ms: std::collections::VecDeque<f32>,
    last_tick: Option<std::time::Instant>,
}

impl Default for FrameTracker {
    fn default() -> Self {
        Self {
            samples_ms: std::collections::VecDeque::with_capacity(120),
            last_tick: None,
        }
    }
}

impl FrameTracker {
    pub fn tick(&mut self) -> (f32, f32, f32, f32) {
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_tick.replace(now) {
            let ms = (now.saturating_duration_since(prev).as_secs_f32() * 1000.0).clamp(0.1, 500.0);
            if self.samples_ms.len() >= 120 {
                self.samples_ms.pop_front();
            }
            self.samples_ms.push_back(ms);
        }
        if self.samples_ms.is_empty() {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let sum: f32 = self.samples_ms.iter().sum();
        let avg = sum / self.samples_ms.len() as f32;
        let max = self.samples_ms.iter().copied().fold(0.0f32, f32::max);
        let mut sorted: Vec<f32> = self.samples_ms.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let p99_idx = ((sorted.len() * 99) / 100).min(sorted.len() - 1);
        let p1_low = sorted[p99_idx];
        let fps = if avg > 0.0 { 1000.0 / avg } else { 0.0 };
        (fps, avg, max, p1_low)
    }
}

/// Live telemetry displayed by the `F1` Engine Developer Profiler Overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfilerSnapshot {
    pub fps: f32,
    pub avg_ms: f32,
    pub max_ms: f32,
    pub p1_low_ms: f32,
    pub meshes: usize,
    pub particles: usize,
    pub local_lights: usize,
    pub dropped_ms: u64,
    pub debug_bounds: bool,
}

/// Builds a compact top-right profiler overlay inside `(width, height)`.
pub fn build_profiler_overlay(
    snap: &ProfilerSnapshot,
    width: u32,
    height: u32,
    text_scale: f32,
) -> Vec<OverlayQuad> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let scale = layout_scale(height, text_scale).min(3.0);
    let line_h = 7.0 * scale + 4.0 * scale;
    let lines = [
        format!("PROFILER [F1] FPS:{:.0} AVG:{:.1}MS", snap.fps, snap.avg_ms),
        format!(
            "MAX:{:.1}MS 1%LOW:{:.1}MS DROP:{}MS",
            snap.max_ms, snap.p1_low_ms, snap.dropped_ms
        ),
        format!(
            "MESH:{} PART:{} LGT:{}",
            snap.meshes, snap.particles, snap.local_lights
        ),
        format!(
            "BOUNDS [F3]: {}",
            if snap.debug_bounds { "ON" } else { "OFF" }
        ),
    ];
    let pad = 6.0 * scale;
    let content_w = lines
        .iter()
        .map(|l| text_width(l, scale))
        .fold(0.0f32, f32::max);
    let w = width as f32;
    let h = height as f32;
    let bw = (content_w + pad * 2.0).min(w);
    let bh = (lines.len() as f32 * line_h + pad * 2.5 + 4.0 * scale).min(h);
    let left = (w - bw - pad).max(0.0);
    let top = pad.min((h - bh).max(0.0));

    let mut quads = Vec::new();
    push_widget(
        &mut quads,
        &OverlayWidget::Panel {
            rect: [left, top, (left + bw).min(w), (top + bh).min(h)],
            bg: [0.05, 0.08, 0.14, 0.84],
            border: Some(([0.28, 0.65, 0.96, 0.9], (scale * 0.5).max(1.0))),
        },
        (w, h),
    );
    let frame_budget_frac = (snap.avg_ms / 16.67).clamp(0.0, 1.0);
    let bar_col = if snap.avg_ms <= 12.0 {
        [0.24, 0.88, 0.42, 1.0]
    } else if snap.avg_ms <= 16.7 {
        [0.95, 0.78, 0.22, 1.0]
    } else {
        [0.95, 0.25, 0.25, 1.0]
    };
    push_widget(
        &mut quads,
        &OverlayWidget::Bar {
            rect: [
                left + pad,
                top + pad * 0.6,
                (left + bw - pad).min(w),
                top + pad * 0.6 + 3.0 * scale,
            ],
            fraction: frame_budget_frac,
            fill: bar_col,
            bg: [0.16, 0.20, 0.28, 0.9],
        },
        (w, h),
    );
    let mut y = top + pad * 1.2 + 3.0 * scale;
    for (idx, line) in lines.iter().enumerate() {
        let color = if idx == 0 {
            [0.98, 0.86, 0.34, 1.0]
        } else {
            [0.88, 0.92, 0.98, 1.0]
        };
        push_widget(
            &mut quads,
            &OverlayWidget::Label {
                x: left + pad,
                y,
                text: line.clone(),
                scale,
                color,
            },
            (w, h),
        );
        y += line_h;
    }
    quads
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarative_widgets_and_profiler_stay_inside_viewport() {
        let mut quads = Vec::new();
        let widgets = [
            OverlayWidget::Panel {
                rect: [10.0, 10.0, 200.0, 80.0],
                bg: [0.1, 0.1, 0.1, 0.8],
                border: Some(([1.0, 1.0, 1.0, 1.0], 1.5)),
            },
            OverlayWidget::Bar {
                rect: [20.0, 20.0, 180.0, 30.0],
                fraction: 0.5,
                fill: [0.2, 0.9, 0.3, 1.0],
                bg: [0.2, 0.2, 0.2, 0.8],
            },
            OverlayWidget::Button {
                rect: [20.0, 40.0, 140.0, 68.0],
                label: "PLAY".to_owned(),
                scale: 2.0,
                focused: true,
            },
            OverlayWidget::Crosshair {
                cx: 480.0,
                cy: 270.0,
                arm: 8.0,
                thickness: 2.0,
                color: [1.0, 1.0, 1.0, 0.9],
            },
        ];
        for w in &widgets {
            push_widget(&mut quads, w, (960.0, 540.0));
        }
        assert!(quads.len() > 10);

        let snap = ProfilerSnapshot {
            fps: 120.0,
            avg_ms: 8.3,
            max_ms: 11.4,
            p1_low_ms: 10.9,
            meshes: 48,
            particles: 64,
            local_lights: 4,
            dropped_ms: 0,
            debug_bounds: true,
        };
        let prof = build_profiler_overlay(&snap, 960, 540, 1.0);
        assert!(!prof.is_empty());
        for q in &prof {
            assert!(
                q.rect[0] >= 0.0 && q.rect[1] >= 0.0 && q.rect[2] <= 960.0 && q.rect[3] <= 540.0
            );
        }
        assert!(build_profiler_overlay(&snap, 0, 540, 1.0).is_empty());
    }
}

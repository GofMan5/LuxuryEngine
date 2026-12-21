//! Flexbox/Grid responsive layout engine, 9-Slice patch subdivision, DPI scaling,
//! and keyboard/accessibility focus traversal.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl UiRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JustifyContent {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignItems {
    #[default]
    Start,
    Center,
    Stretch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiStyle {
    pub direction: FlexDirection,
    pub justify: JustifyContent,
    pub align: AlignItems,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub flex_grow: f32,
    pub padding: f32,
    pub gap: f32,
}

impl Default for UiStyle {
    fn default() -> Self {
        Self {
            direction: FlexDirection::Row,
            justify: JustifyContent::Start,
            align: AlignItems::Start,
            width: None,
            height: None,
            flex_grow: 0.0,
            padding: 0.0,
            gap: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    pub id: u64,
    pub style: UiStyle,
    pub focusable: bool,
    pub accessible_label: String,
    pub children: Vec<UiNode>,
}

/// Computes pixel rects for every [`UiNode`] inside `viewport` honoring `dpi_scale` and Flexbox rules.
pub fn compute_flex_layout(
    root: &UiNode,
    viewport: UiRect,
    dpi_scale: f32,
) -> HashMap<u64, UiRect> {
    let mut out = HashMap::new();
    let s = dpi_scale.max(0.25);
    layout_node(root, viewport, s, &mut out);
    out
}

fn layout_node(node: &UiNode, bounds: UiRect, s: f32, out: &mut HashMap<u64, UiRect>) {
    out.insert(node.id, bounds);
    if node.children.is_empty() {
        return;
    }
    let pad = node.style.padding * s;
    let gap = node.style.gap * s;
    let inner = UiRect::new(
        bounds.x + pad,
        bounds.y + pad,
        (bounds.w - 2.0 * pad).max(0.0),
        (bounds.h - 2.0 * pad).max(0.0),
    );
    let is_row = node.style.direction == FlexDirection::Row;
    let main_avail = if is_row { inner.w } else { inner.h };
    let cross_avail = if is_row { inner.h } else { inner.w };
    let total_gap = gap * (node.children.len().saturating_sub(1) as f32);

    let mut fixed_sum = 0.0f32;
    let mut grow_sum = 0.0f32;
    for child in &node.children {
        let fixed = if is_row {
            child.style.width.map_or(0.0, |v| v * s)
        } else {
            child.style.height.map_or(0.0, |v| v * s)
        };
        fixed_sum += fixed;
        grow_sum += child.style.flex_grow.max(0.0);
    }
    let leftover = (main_avail - fixed_sum - total_gap).max(0.0);

    let mut sizes_main = Vec::with_capacity(node.children.len());
    let mut used_main = total_gap;
    for child in &node.children {
        let base = if is_row {
            child.style.width.map_or(0.0, |v| v * s)
        } else {
            child.style.height.map_or(0.0, |v| v * s)
        };
        let extra = if grow_sum > 1e-5 {
            leftover * (child.style.flex_grow.max(0.0) / grow_sum)
        } else {
            0.0
        };
        let m = base + extra;
        sizes_main.push(m);
        used_main += m;
    }

    let free_main = (main_avail - used_main).max(0.0);
    let (mut cursor_main, step_gap) = match node.style.justify {
        JustifyContent::Start => (0.0, gap),
        JustifyContent::Center => (free_main * 0.5, gap),
        JustifyContent::End => (free_main, gap),
        JustifyContent::SpaceBetween => {
            if node.children.len() > 1 {
                (0.0, gap + free_main / ((node.children.len() - 1) as f32))
            } else {
                (0.0, gap)
            }
        }
    };

    for (child, main_sz) in node.children.iter().zip(sizes_main) {
        let fixed_cross = if is_row {
            child.style.height.map_or(cross_avail, |v| v * s)
        } else {
            child.style.width.map_or(cross_avail, |v| v * s)
        };
        let cross_sz = match node.style.align {
            AlignItems::Stretch => cross_avail,
            _ => fixed_cross.min(cross_avail),
        };
        let cross_off = match node.style.align {
            AlignItems::Center => (cross_avail - cross_sz).max(0.0) * 0.5,
            _ => 0.0,
        };
        let c_rect = if is_row {
            UiRect::new(
                inner.x + cursor_main,
                inner.y + cross_off,
                main_sz,
                cross_sz,
            )
        } else {
            UiRect::new(
                inner.x + cross_off,
                inner.y + cursor_main,
                cross_sz,
                main_sz,
            )
        };
        layout_node(child, c_rect, s, out);
        cursor_main += main_sz + step_gap;
    }
}

pub fn compute_grid_layout(container: UiRect, cols: usize, rows: usize, gap: f32) -> Vec<UiRect> {
    if cols == 0 || rows == 0 {
        return Vec::new();
    }
    let cell_w = ((container.w - gap * ((cols - 1) as f32)) / (cols as f32)).max(0.0);
    let cell_h = ((container.h - gap * ((rows - 1) as f32)) / (rows as f32)).max(0.0);
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        for c in 0..cols {
            out.push(UiRect::new(
                container.x + (c as f32) * (cell_w + gap),
                container.y + (r as f32) * (cell_h + gap),
                cell_w,
                cell_h,
            ));
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NineSliceRects {
    pub patches: [UiRect; 9],
}

pub fn compute_nine_slice(dst: UiRect, border: f32) -> NineSliceRects {
    let b = border.max(0.0).min(dst.w * 0.5).min(dst.h * 0.5);
    let mid_w = (dst.w - 2.0 * b).max(0.0);
    let mid_h = (dst.h - 2.0 * b).max(0.0);
    let xs = [dst.x, dst.x + b, dst.x + b + mid_w];
    let ys = [dst.y, dst.y + b, dst.y + b + mid_h];
    let ws = [b, mid_w, b];
    let hs = [b, mid_h, b];
    let mut patches = [UiRect::new(0.0, 0.0, 0.0, 0.0); 9];
    for r in 0..3 {
        for c in 0..3 {
            patches[r * 3 + c] = UiRect::new(xs[c], ys[r], ws[c], hs[r]);
        }
    }
    NineSliceRects { patches }
}

/// Deterministic keyboard focus ring over focusable UI node IDs (M5 accessibility).
#[derive(Debug, Default)]
pub struct FocusNavigator {
    focusable_ids: Vec<u64>,
    active_index: usize,
}

impl FocusNavigator {
    pub fn rebuild(&mut self, root: &UiNode) {
        self.focusable_ids.clear();
        Self::collect(root, &mut self.focusable_ids);
        if self.active_index >= self.focusable_ids.len() {
            self.active_index = 0;
        }
    }

    fn collect(node: &UiNode, out: &mut Vec<u64>) {
        if node.focusable {
            out.push(node.id);
        }
        for c in &node.children {
            Self::collect(c, out);
        }
    }

    pub fn focused_id(&self) -> Option<u64> {
        self.focusable_ids.get(self.active_index).copied()
    }

    pub fn advance_focus(&mut self) -> Option<u64> {
        if self.focusable_ids.is_empty() {
            return None;
        }
        self.active_index = (self.active_index + 1) % self.focusable_ids.len();
        self.focused_id()
    }

    pub fn retreat_focus(&mut self) -> Option<u64> {
        if self.focusable_ids.is_empty() {
            return None;
        }
        self.active_index =
            (self.active_index + self.focusable_ids.len() - 1) % self.focusable_ids.len();
        self.focused_id()
    }
}

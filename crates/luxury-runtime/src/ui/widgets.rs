//! Game UI Widgets: Drag-and-Drop Inventory Grid, Radial Wheel, Scroll List,
//! World-to-Screen markers, Minimap projection, and Localization tables.

use super::layout::UiRect;
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InventorySlot {
    pub item_id: Option<String>,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryGrid {
    pub cols: usize,
    pub rows: usize,
    pub slots: Vec<InventorySlot>,
}

impl InventoryGrid {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            slots: vec![InventorySlot::default(); cols * rows],
        }
    }

    /// Merges identical items or swaps distinct slots cleanly.
    pub fn drag_drop(&mut self, from_idx: usize, to_idx: usize) -> bool {
        if from_idx == to_idx || from_idx >= self.slots.len() || to_idx >= self.slots.len() {
            return false;
        }
        let same_item = match (&self.slots[from_idx].item_id, &self.slots[to_idx].item_id) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if same_item {
            let add = self.slots[from_idx].count;
            self.slots[to_idx].count = self.slots[to_idx].count.saturating_add(add);
            self.slots[from_idx] = InventorySlot::default();
        } else {
            self.slots.swap(from_idx, to_idx);
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadialWheel {
    pub slices: Vec<String>,
}

impl RadialWheel {
    pub fn select_slice(&self, delta_xy: [f32; 2], deadzone: f32) -> Option<usize> {
        if self.slices.is_empty() {
            return None;
        }
        let dist = delta_xy[0].hypot(delta_xy[1]);
        if dist < deadzone {
            return None;
        }
        let angle = delta_xy[1]
            .atan2(delta_xy[0])
            .rem_euclid(std::f32::consts::TAU);
        let sector = std::f32::consts::TAU / (self.slices.len() as f32);
        let idx = ((angle / sector).floor() as usize).min(self.slices.len() - 1);
        Some(idx)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollListState {
    pub total_items: usize,
    pub item_height: f32,
    pub viewport_height: f32,
    pub scroll_offset: f32,
}

impl ScrollListState {
    pub fn visible_range(&self) -> Range<usize> {
        if self.total_items == 0 || self.item_height <= 1e-3 {
            return 0..0;
        }
        let max_scroll =
            ((self.total_items as f32) * self.item_height - self.viewport_height).max(0.0);
        let off = self.scroll_offset.clamp(0.0, max_scroll);
        let first = (off / self.item_height).floor() as usize;
        let visible_count = (self.viewport_height / self.item_height).ceil() as usize + 1;
        let last = (first + visible_count).min(self.total_items);
        first..last
    }
}

/// Projects a 3D world coordinate onto physical screen pixels `[0..w, 0..h]`; returns `None` when behind camera.
pub fn world_to_screen(
    world_pos: Vec3,
    view_proj: Mat4,
    viewport_w: f32,
    viewport_h: f32,
) -> Option<[f32; 2]> {
    let clip = view_proj * Vec4::new(world_pos.x, world_pos.y, world_pos.z, 1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some([
        (ndc.x * 0.5 + 0.5) * viewport_w,
        (0.5 - ndc.y * 0.5) * viewport_h,
    ])
}

/// Maps 3D XZ coordinates around `center_xz` onto a 2D minimap rectangle.
pub fn minimap_project(
    world_pos: Vec3,
    center_xz: [f32; 2],
    world_radius: f32,
    map_rect: UiRect,
) -> [f32; 2] {
    let r = world_radius.max(1.0);
    let nx = ((world_pos.x - center_xz[0]) / r).clamp(-1.0, 1.0);
    let nz = ((world_pos.z - center_xz[1]) / r).clamp(-1.0, 1.0);
    [
        map_rect.x + (nx * 0.5 + 0.5) * map_rect.w,
        map_rect.y + (nz * 0.5 + 0.5) * map_rect.h,
    ]
}

/// Multi-language localization lookup table with fallback locale & `{key}` substitutions.
#[derive(Debug, Default, Clone)]
pub struct LocalizationTable {
    pub default_locale: String,
    entries: HashMap<String, HashMap<String, String>>,
}

impl LocalizationTable {
    pub fn new(default_locale: impl Into<String>) -> Self {
        Self {
            default_locale: default_locale.into(),
            entries: HashMap::new(),
        }
    }

    pub fn insert(&mut self, locale: &str, key: &str, text: &str) {
        self.entries
            .entry(locale.to_owned())
            .or_default()
            .insert(key.to_owned(), text.to_owned());
    }

    pub fn format(&self, locale: &str, key: &str, args: &[(&str, &str)]) -> String {
        let template = self
            .entries
            .get(locale)
            .and_then(|m| m.get(key))
            .or_else(|| {
                self.entries
                    .get(&self.default_locale)
                    .and_then(|m| m.get(key))
            })
            .map(String::as_str)
            .unwrap_or(key);
        let mut out = template.to_owned();
        for (k, v) in args {
            out = out.replace(&format!("{{{k}}}"), v);
        }
        out
    }
}

//! Data-driven Runtime Game UI Toolkit (independent of `egui`):
//! Flexbox/Grid layout, 9-Slice panels, DPI scaling, keyboard Focus/Accessibility navigation,
//! Drag-and-Drop Inventory, Radial Wheel, Virtual Scroll Lists, World-to-Screen / Minimap, Localization.

pub mod layout;
#[cfg(test)]
mod tests;
pub mod widgets;

pub use layout::{
    AlignItems, FlexDirection, FocusNavigator, JustifyContent, NineSliceRects, UiNode, UiRect,
    UiStyle, compute_flex_layout, compute_grid_layout, compute_nine_slice,
};
pub use widgets::{
    InventoryGrid, InventorySlot, LocalizationTable, RadialWheel, ScrollListState, minimap_project,
    world_to_screen,
};

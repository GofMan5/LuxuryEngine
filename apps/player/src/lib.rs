//! Player library: the CPU tick session and the HUD presentation that the
//! windowed binary drives. Kept in a lib target so integration tests can run
//! the same session headlessly (including on the GPU without a window).
pub mod font_atlas;
pub mod gym;
pub mod hud;
pub mod menu;
pub mod movement;
pub mod play;
pub use luxury_runtime::play3d;
pub use luxury_runtime::scene3d_meshes;
pub mod settings;
pub mod story;
pub mod ui_widgets;

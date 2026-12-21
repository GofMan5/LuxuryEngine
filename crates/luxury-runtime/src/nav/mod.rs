//! 3D Chunked NavMesh (`64x64m` tiles with dynamic rebuild), A* + Funnel string-pulling,
//! ORCA/RVO crowd collision avoidance, and AI Vision/Hearing Perception + Behavior Tree.

pub mod ai;
pub mod mesh;
pub mod path;
#[cfg(test)]
mod tests;

pub use ai::{
    Blackboard, BtNode, BtStatus, PerceivedTarget, PerceptionConfig, evaluate_perception,
};
pub use mesh::{
    ChunkedNavMesh, NAV_CELL_SIZE_M, NAV_TILE_SIZE_M, NavTile, OffMeshKind, OffMeshLink,
};
pub use path::{CrowdAgent, find_path, step_crowd_orca};

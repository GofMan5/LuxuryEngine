//! Animation 2.0: State Machine (`AnimGraph`), `1D`/`2D` Blend Spaces, BoneMask layered
//! & additive blending, AnimEvents, and analytical Two-Bone / Foot / LookAt / Grip IK.

pub mod graph;
pub mod ik;
#[cfg(test)]
mod tests;

pub use graph::{
    AnimCondition, AnimEvalResult, AnimEvent, AnimGraph, AnimParam, AnimState, AnimTransition,
    BlendSpace1D, BlendSpace2D, BoneMask, FiredAnimEvent, apply_additive_pose, blend_layered_pose,
};
pub use ik::{
    FootIkResult, TwoBoneIkResult, solve_look_at_chain, solve_terrain_foot_ik, solve_two_bone_ik,
    solve_two_hand_grip_ik,
};

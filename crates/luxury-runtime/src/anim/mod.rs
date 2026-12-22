//! Animation 2.0: State Machine (`AnimGraph`), `1D`/`2D` Blend Spaces, BoneMask layered
//! & additive blending, AnimEvents, zero-alloc Locomotion/RootMotion/FootIK character stack,
//! and analytical Two-Bone / Foot / LookAt / Grip IK.

pub mod character_rig;
pub mod foot_ik;
pub mod graph;
pub mod ik;
pub mod locomotion;
pub mod root_motion;
#[cfg(test)]
mod tests;

pub use character_rig::{
    CharacterLocomotionRig, CharacterRigConfig, CharacterRigMode, CharacterRigTelemetry,
};
pub use foot_ik::{
    FootIkConfig, FootIkDebugFrame, FootIkLegConfig, FootIkLegDebug, FootIkState,
    clamped_surface_tilt,
};
pub use graph::{
    AnimCondition, AnimEvalResult, AnimEvent, AnimGraph, AnimParam, AnimState, AnimTransition,
    BlendSpace1D, BlendSpace2D, BoneMask, FiredAnimEvent, apply_additive_pose, blend_layered_pose,
};
pub use ik::{
    FootIkResult, TwoBoneIkResult, solve_look_at_chain, solve_terrain_foot_ik, solve_two_bone_ik,
    solve_two_hand_grip_ik,
};
pub use locomotion::{
    CharacterPoseBuffer, LocomotionClipSet, LocomotionEval, LocomotionRig, LocomotionState,
    safe_blend_trs, safe_slerp,
};
pub use root_motion::{RootMotionConfig, RootMotionDelta, RootMotionExtractor, RootMotionMode};

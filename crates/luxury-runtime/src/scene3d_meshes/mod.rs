//! Binds 3D bodies that carry a mesh asset to clip-space mesh draws.
//!
//! The scene says *which* imported node a body is drawn with
//! (`Body3DDocument::asset`); this module decides *how*: the node's
//! model-space geometry is scaled uniformly to fit inside the body's
//! collision box, centred on it, and moved with it (dynamic bodies take
//! their mesh along). The box stays the sole source of truth for physics;
//! the mesh is only what the player sees.
//!
//! Lighting is the lit mesh pass's Cook-Torrance (M7-31): the frames carry
//! world-space positions, normals and the material's linear factors; the
//! GPU projects them through [`mesh_lighting`] and shades them with the
//! scene's light. Light direction is a parameter so a scene can own it.
use crate::{Body3D, CameraView3D, Mat4, Quat, Vec3, World3D};
use glam::Mat3;
use luxury_core::parallel_scope_map;
use luxury_render::{
    DirectionalShadow, FrustumPlanes, IDENTITY_NORMAL_MATRIX, IDENTITY_SKIN_PALETTE, LocalLight,
    LocalLightKind, MAX_LOCAL_LIGHTS, MAX_SKIN_JOINTS, MeshDraw, MeshFrame, MeshInstance,
    MeshLighting, MeshVertex, MipLevel, PbrMaterialTextures, ShadowCascade, SkinVertex,
    SpriteTexture, generate_srgb_mipmaps,
};
use luxury_scene::{ModelAsset, Uuid};
use std::{collections::HashMap, sync::Arc};

mod builder;
mod cache;
mod lights;
mod pose;
#[cfg(test)]
mod tests;

pub(crate) use builder::build_instances_for_bodies;
pub use builder::{
    mesh_frames, mesh_frames_posed, mesh_frames_turned, mesh_instances_posed, mesh_instances_turned,
};
pub use cache::ModelRenderCache;
pub use lights::{
    MESH_AMBIENT, derive_local_lights, derive_local_lights_with_scene, effective_light,
    fit_instance_shadow, fit_instance_shadow_cascades, fit_mesh_shadow, mesh_lighting,
};
pub use pose::{FacingYaw, Locomotion, MeshBindError, MeshPose};

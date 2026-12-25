//! CPU runtime foundation: validated authoring data projected into a private ECS world.
//!
//! The runtime owns its [`hecs::World`]. Callers address entities by persistent authoring
//! UUID, never by transient ECS handles. This slice establishes stable IDs, the parent
//! hierarchy, deterministic world-transform propagation, CPU sprite-quad extraction, a
//! fixed-step velocity tick, authored AABB collision for one root controller, and goal/hazard
//! rules with win, loss and restart. It has no renderer, window, input actions, scripting,
//! audio or UI.

pub mod ai_world;
pub mod anim;
pub mod asset_stream;
pub mod audio2;
mod camera3d;
pub mod decals;
pub mod game_feel;
pub mod game_sdk;
pub mod hot_reload;
pub mod hud_overlay;
pub mod nav;
pub mod particles3d;
pub mod play3d;
pub mod rules3d;
pub mod scene3d_meshes;
pub mod streaming;
pub mod terrain;
pub mod ui;
mod world2d;
mod world3d;
pub mod world_draw;

pub use ai_world::{AiAgent3D, AiWorld3D};
pub use anim::{
    AnimCondition, AnimEvalResult, AnimEvent, AnimGraph, AnimParam, AnimState, AnimTransition,
    BlendSpace1D, BlendSpace2D, BoneMask, CharacterLocomotionRig, CharacterPoseBuffer,
    CharacterRigConfig, CharacterRigMode, CharacterRigTelemetry, FiredAnimEvent, FootIkConfig,
    FootIkDebugFrame, FootIkLegConfig, FootIkLegDebug, FootIkResult, FootIkState,
    LocomotionClipSet, LocomotionEval, LocomotionRig, LocomotionState, RootMotionConfig,
    RootMotionDelta, RootMotionExtractor, RootMotionMode, TwoBoneIkResult, apply_additive_pose,
    blend_layered_pose, clamped_surface_tilt, safe_blend_trs, safe_slerp, solve_look_at_chain,
    solve_terrain_foot_ik, solve_two_bone_ik, solve_two_hand_grip_ik,
};
pub use asset_stream::{AssetLoadState, AssetStreamQueue, StreamedModel, StreamedTexture};
pub use audio2::{
    AudioBusKind, EvaluatedVoice, ReverbPreset, ReverbZone3D, SpatialAudioEngine2,
    SpatialVoiceInput,
};
pub use decals::{Decal3D, DecalKind, DecalRing3D};
pub use game_feel::{
    AnimBridge, AnimBridgeError, MAX_SOUND_EVENTS, SoundEvent3D, SoundEventQueue3D,
};
pub use game_sdk::{
    ContactEdgeEvent, ContactEdgeKind, ContactEdgeTracker, CursorGrabRequest, FirstPersonCamera3D,
    InputActionMap, Prefab3D, TriggerEdgeEvent, TriggerEdgeKind, despawn_entity, raycast_masked,
    spawn_prefab, sphere_cast_masked,
};
pub use hot_reload::{DebouncedWatcher, HotReloadKind, HotReloadRegistry};
pub use hud_overlay::{
    HudBannerKind, HudOverlay3D, HudTextLabel, ScreenMarker3D, project_hud_marker,
};
pub use nav::{
    Blackboard, BtNode, BtStatus, ChunkedNavMesh, CrowdAgent, NAV_CELL_SIZE_M, NAV_TILE_SIZE_M,
    NavTile, OffMeshKind, OffMeshLink, PerceivedTarget, PerceptionConfig, evaluate_perception,
    find_path, step_crowd_orca,
};
pub use particles3d::{ParticleBurstConfig, ParticleSystem3D};
pub use rules3d::RulesRuntime;
pub use ui::{
    AlignItems, FlexDirection, FocusNavigator, InventoryGrid, InventorySlot, JustifyContent,
    LocalizationTable, NineSliceRects, RadialWheel, ScrollListState, UiNode, UiRect, UiStyle,
    compute_flex_layout, compute_grid_layout, compute_nine_slice, minimap_project, world_to_screen,
};

/// `project_point`, the 3D camera API and mesh binding take `glam` types;
/// they are re-exported so hosts do not need a direct `glam` dependency.
pub use glam::{Mat4, Quat, Vec3};
pub use luxury_core::StepPlan;

pub use camera3d::{
    Camera3D, Camera3DError, CameraPose3D, CameraView3D, FOLLOW_RESPONSE, FollowCamera3D,
    OrbitCamera3D, project_clip, project_point,
};
pub use luxury_scene::{ColliderShape3D, Mover3DDocument, TriggerActionDocument};
pub use play3d::GameHooks3D;
pub use world_draw::{build_foliage_draw_data, build_terrain_draw_data, build_water_draw_data};
pub use world3d::{
    AIR_DENSITY_SEA_LEVEL, Aabb3, BallisticHit, BallisticSystem, Body3D, Character3D,
    CharacterActionState, CharacterStance, CollisionFilter, CompoundChild, CompoundCollider,
    ContactEvent3D, ConvexHullCollider, DEFAULT_CHARACTER_MASS_KG, DriveType, EARTH_GRAVITY,
    FloatingOrigin, GameHud3D, HeightfieldCollider, JUMP_SPEED, Joint3D, JointId, JointKind,
    LadderVolume3D, Material3D, Move3D, ProjectileSpec, ProjectileState, RagdollBoneDef,
    RagdollInstance, RagdollLimits, RaycastHit3D, StaticTriangleMeshCollider, StructuralGraph,
    StructuralNode, Trigger3D, TriggerEvent3D, TriggerEventKind3D, TriggerKind3D, VehicleConfig,
    VehicleController3D, VehicleInput, WaterVolumeRuntime, WheelRuntime, WheelSpec, World3D,
    World3DError, eval_gerstner_wave_height,
};

pub use world2d::{
    Camera2D, CameraView2D, Collider2D, GameHud, GameStatus, MoveInput, RuntimeError,
    RuntimeRunner, RuntimeWorld, SpriteInstance, Trigger2D, TriggerKind,
};

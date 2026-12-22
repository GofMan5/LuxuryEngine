//! Interactive Character Test Gym controller (`character_gym.json` sidecar) driving
//! [`CharacterLocomotionRig`] (BlendSpace + RootMotion + 2-Bone Foot IK + Ragdoll)
//! with live toggles (`I` Foot IK, `T` Ragdoll, `G` Debug Gizmos, `R` Reset) and HUD telemetry.

use luxury_render::OrientedBox3;
use luxury_runtime::{
    CharacterLocomotionRig, CharacterRigConfig, CharacterRigMode, CharacterRigTelemetry,
    FootIkConfig, FootIkLegConfig, LocomotionClipSet, Move3D, Quat, RagdollBoneDef, RagdollLimits,
    RootMotionConfig, RootMotionMode, Vec3, World3D,
    play3d::{PlaySession3D, STEP},
};
use luxury_scene::{ModelAsset, StaticModel, Uuid};
use std::{fs, path::Path, time::Duration};

const GYM_FILE: &str = "character_gym.json";

#[derive(Debug, Clone)]
pub struct GymHudView {
    pub title: String,
    pub status_line: String,
    pub detail_line: String,
    pub controls_line: String,
}

/// Optional sidecar activating the interactive Character Test Gym in `luxury-player`.
pub struct CharacterGymRuntime {
    pub title: String,
    pub asset_id: Uuid,
    pub rig: CharacterLocomotionRig,
    pub show_gizmos: bool,
    pub last_telemetry: CharacterRigTelemetry,
    ragdoll_impulse_pending: bool,
}

fn find_node(model: &StaticModel, name: &str) -> Option<usize> {
    model
        .nodes
        .iter()
        .position(|n| n.name.as_deref() == Some(name))
}

fn find_anim(model: &StaticModel, name: &str, fallback: usize) -> usize {
    model
        .animations
        .iter()
        .position(|a| {
            a.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .unwrap_or(fallback)
}

/// Builds a standard 14-bone ragdoll definition from named nodes inside a humanoid glTF.
fn build_ragdoll_bones(model: &StaticModel) -> Vec<RagdollBoneDef> {
    let mut defs = Vec::new();
    let mut add =
        |name: &str, parent_idx: Option<usize>, half_len: f32, r: f32, mass: f32, cone: f32| {
            if let Some(j) = find_node(model, name) {
                let idx = defs.len();
                defs.push(RagdollBoneDef {
                    joint_index: j,
                    parent_bone: parent_idx,
                    half_length: half_len,
                    radius: r,
                    mass_kg: mass,
                    cone_limit_rad: cone,
                });
                Some(idx)
            } else {
                None
            }
        };
    let hips = add("Hips", None, 0.12, 0.13, 18.0, 0.6);
    let spine = add("Spine", hips, 0.11, 0.12, 10.0, 0.45);
    let chest = add("Chest", spine, 0.12, 0.14, 14.0, 0.45);
    let _head = add("Head", chest, 0.11, 0.10, 5.0, 0.55);

    let l_ua = add("L_UpperArm", chest, 0.14, 0.055, 3.0, 1.15);
    let _l_la = add("L_LowerArm", l_ua, 0.13, 0.048, 2.0, 0.9);
    let r_ua = add("R_UpperArm", chest, 0.14, 0.055, 3.0, 1.15);
    let _r_la = add("R_LowerArm", r_ua, 0.13, 0.048, 2.0, 0.9);

    let l_th = add("L_Thigh", hips, 0.21, 0.072, 7.5, 0.95);
    let l_sh = add("L_Shin", l_th, 0.20, 0.060, 4.5, 0.85);
    let _l_ft = add("L_Foot", l_sh, 0.08, 0.055, 1.8, 0.5);

    let r_th = add("R_Thigh", hips, 0.21, 0.072, 7.5, 0.95);
    let r_sh = add("R_Shin", r_th, 0.20, 0.060, 4.5, 0.85);
    let _r_ft = add("R_Foot", r_sh, 0.08, 0.055, 1.8, 0.5);
    defs
}

impl CharacterGymRuntime {
    /// Loads `<project>/character_gym.json` if present and binds the rigged humanoid character.
    pub fn load_optional(
        project_root: &Path,
        world: &World3D,
        models: &[ModelAsset],
    ) -> Result<Option<Self>, String> {
        let path = project_root.join(GYM_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let text =
            fs::read_to_string(&path).map_err(|e| format!("failed reading {GYM_FILE}: {e}"))?;
        let parsed: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("failed parsing {GYM_FILE}: {e}"))?;
        let title = parsed
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("CHARACTER TEST GYM")
            .to_ascii_uppercase();
        let char_id = world
            .character_id()
            .ok_or_else(|| "character gym requires scene3d.character".to_owned())?;
        let binding = world
            .body(char_id)
            .and_then(|b| b.asset)
            .ok_or_else(|| "character body has no glTF asset binding".to_owned())?;
        let asset = models
            .iter()
            .find(|m| m.id == binding.asset_id)
            .ok_or_else(|| "character glTF asset not found in loaded models".to_owned())?;
        let model = &asset.model;

        let root_bone = find_node(model, "Root").unwrap_or(0);
        let hips_bone = find_node(model, "Hips").unwrap_or(root_bone);
        let l_hip = find_node(model, "L_Thigh").unwrap_or(hips_bone);
        let l_knee = find_node(model, "L_Shin").unwrap_or(l_hip);
        let l_ankle = find_node(model, "L_Foot").unwrap_or(l_knee);
        let l_toe = find_node(model, "L_Toe");
        let r_hip = find_node(model, "R_Thigh").unwrap_or(hips_bone);
        let r_knee = find_node(model, "R_Shin").unwrap_or(r_hip);
        let r_ankle = find_node(model, "R_Foot").unwrap_or(r_knee);
        let r_toe = find_node(model, "R_Toe");

        let idle_idx = find_anim(model, "Idle", 0);
        let walk_idx = find_anim(model, "Walk", idle_idx);
        let run_idx = find_anim(model, "Run", walk_idx);
        let jump_idx = find_anim(model, "Jump", run_idx);

        let foot_offset = world
            .body(char_id)
            .map_or(0.90, |b| b.effective_half_extents()[1]);
        let cfg = CharacterRigConfig {
            body_id: char_id,
            clips: LocomotionClipSet {
                idle: idle_idx,
                walk: walk_idx,
                run: run_idx,
                sprint: Some(run_idx),
                jump: Some(jump_idx),
                fall: Some(jump_idx),
                land: None,
                walk_speed_mps: 2.2,
                run_speed_mps: 4.5,
                sprint_speed_mps: 6.5,
                crossfade_secs: 0.14,
                chest_bone: find_node(model, "Chest"),
                head_bone: find_node(model, "Head"),
                max_look_at_rad: 0.55,
            },
            root_motion: RootMotionConfig {
                root_bone,
                mode: RootMotionMode::LockXz,
                extract_yaw: false,
                max_step_distance_m: 0.35,
                max_step_yaw_rad: 0.55,
            },
            foot_ik: FootIkConfig::humanoid(
                hips_bone,
                FootIkLegConfig {
                    hip_bone: l_hip,
                    knee_bone: l_knee,
                    ankle_bone: l_ankle,
                    toe_bone: l_toe,
                    foot_height_offset_m: 0.09,
                    pole_local_dir: Vec3::Z,
                },
                FootIkLegConfig {
                    hip_bone: r_hip,
                    knee_bone: r_knee,
                    ankle_bone: r_ankle,
                    toe_bone: r_toe,
                    foot_height_offset_m: 0.09,
                    pole_local_dir: Vec3::Z,
                },
            ),
            ragdoll_bones: build_ragdoll_bones(model),
            ragdoll_limits: RagdollLimits::default(),
            model_scale: 1.0,
            foot_origin_offset_y: foot_offset,
        };
        let mut rig = CharacterLocomotionRig::new(cfg, model);
        rig.pose_mut().compute_world_mats(model);
        Ok(Some(Self {
            title,
            asset_id: asset.id,
            rig,
            show_gizmos: false,
            last_telemetry: CharacterRigTelemetry::default(),
            ragdoll_impulse_pending: false,
        }))
    }

    pub fn toggle_ik(&mut self) -> bool {
        let on = self.rig.toggle_ik();
        eprintln!("event=gym_toggle_ik enabled={on}");
        on
    }

    pub fn toggle_gizmos(&mut self) -> bool {
        self.show_gizmos = !self.show_gizmos;
        eprintln!("event=gym_toggle_gizmos enabled={}", self.show_gizmos);
        self.show_gizmos
    }

    pub fn toggle_ragdoll(&mut self, world: &mut World3D) -> Result<CharacterRigMode, String> {
        let next = match self.rig.mode() {
            CharacterRigMode::Kinematic => {
                let fwd = world.character_facing();
                self.ragdoll_impulse_pending = true;
                self.rig
                    .enter_ragdoll(world, [fwd.x * 2.2, 0.8, fwd.z * 2.2])
                    .map_err(|e| e.to_string())?;
                CharacterRigMode::Ragdoll
            }
            CharacterRigMode::Ragdoll => {
                self.rig
                    .exit_ragdoll(world, None)
                    .map_err(|e| e.to_string())?;
                CharacterRigMode::Kinematic
            }
        };
        eprintln!("event=gym_toggle_ragdoll mode={next:?}");
        Ok(next)
    }

    pub fn reset(
        &mut self,
        session: &mut PlaySession3D,
        models: &[ModelAsset],
    ) -> Result<(), String> {
        let model = models
            .iter()
            .find(|m| m.id == self.asset_id)
            .ok_or_else(|| "missing humanoid model".to_owned())?;
        self.rig
            .reset(session.world_mut(), &model.model)
            .map_err(|e| e.to_string())?;
        session.restart().map_err(|e| e.to_string())?;
        session.set_pose_override(
            Some(self.rig.mesh_pose_for(self.asset_id)),
            Some(self.rig.facing_yaw()),
        );
        session.set_extra_debug_boxes(Vec::new());
        self.last_telemetry = self.rig.telemetry();
        Ok(())
    }

    /// Steps the gym fixed-timestep loop (`CharacterLocomotionRig` + orbit camera + gizmos).
    pub fn advance(
        &mut self,
        session: &mut PlaySession3D,
        models: &[ModelAsset],
        elapsed: Duration,
        mut input: Move3D,
    ) -> Result<luxury_core::StepPlan, String> {
        let Some(asset) = models.iter().find(|m| m.id == self.asset_id) else {
            return Err("missing humanoid model".to_owned());
        };
        let plan = session.step_physics_only(elapsed, input);
        for _ in 0..plan.steps {
            input.jump = session.take_jump_pending();
            self.last_telemetry = self
                .rig
                .step(session.world_mut(), &asset.model, STEP, input, None)
                .map_err(|e| e.to_string())?;
            let target = self.focus_point(session.world());
            session.update_orbit_target(target, STEP);
        }
        session.set_pose_override(
            Some(self.rig.mesh_pose_for(self.asset_id)),
            Some(self.rig.facing_yaw()),
        );
        if self.show_gizmos {
            session.set_extra_debug_boxes(self.build_debug_gizmos(session.world()));
        } else {
            session.set_extra_debug_boxes(Vec::new());
        }
        Ok(plan)
    }

    fn focus_point(&self, world: &World3D) -> Vec3 {
        if let Some(rag) = self.rig.ragdoll_instance()
            && let Some(&(_, pelvis_id)) = rag.bones.first()
            && let Some(pelvis) = world.body(pelvis_id)
        {
            return Vec3::from(pelvis.position);
        }
        world
            .character_id()
            .and_then(|id| world.body(id))
            .map_or(Vec3::ZERO, |b| Vec3::from(b.aabb.center()))
    }

    /// Generates lightweight 3D box/segment gizmos for foot rays, hit points, normals,
    /// knees, pelvis offset, capsule center, and root motion direction.
    pub fn build_debug_gizmos(&self, world: &World3D) -> Vec<OrientedBox3> {
        let mut out = Vec::with_capacity(20);
        let ik = self.last_telemetry.foot_ik;
        for leg in [ik.left, ik.right] {
            let mid = (leg.ray_start + leg.ray_end) * 0.5;
            let len = (leg.ray_start - leg.ray_end).length().max(0.05);
            out.push(OrientedBox3 {
                center: mid.to_array(),
                half_extents: [0.008, len * 0.5, 0.008],
                rotation_xyzw: Quat::IDENTITY.to_array(),
                tint: if leg.hit {
                    [0.15, 0.95, 0.35, 0.9]
                } else {
                    [0.95, 0.25, 0.25, 0.9]
                },
            });
            if leg.hit {
                // Ground contact dot.
                out.push(OrientedBox3 {
                    center: leg.hit_point.to_array(),
                    half_extents: [0.065, 0.012, 0.065],
                    rotation_xyzw: Quat::IDENTITY.to_array(),
                    tint: [1.0, 0.85, 0.15, 0.95],
                });
                // Surface normal vector bar.
                let n_rot = Quat::from_rotation_arc(Vec3::Y, leg.hit_normal.normalize_or_zero());
                let n_mid = leg.hit_point + leg.hit_normal * 0.24;
                out.push(OrientedBox3 {
                    center: n_mid.to_array(),
                    half_extents: [0.012, 0.24, 0.012],
                    rotation_xyzw: n_rot.to_array(),
                    tint: [0.20, 0.82, 1.0, 0.95],
                });
            }
            if leg.knee_pos.length_squared() > 1e-4 {
                out.push(OrientedBox3 {
                    center: leg.knee_pos.to_array(),
                    half_extents: [0.045, 0.045, 0.045],
                    rotation_xyzw: Quat::IDENTITY.to_array(),
                    tint: [1.0, 0.35, 0.95, 0.9],
                });
            }
        }
        // Root motion vector indicator above hips.
        let focus = self.focus_point(world);
        let rm = self.last_telemetry.root_motion_delta_world;
        if rm.length_squared() > 1e-6 {
            let dir = rm.normalize_or_zero();
            let rot = Quat::from_rotation_arc(Vec3::Y, dir);
            out.push(OrientedBox3 {
                center: (focus + Vec3::Y * 0.95 + dir * 0.35).to_array(),
                half_extents: [0.025, 0.35, 0.025],
                rotation_xyzw: rot.to_array(),
                tint: [1.0, 0.55, 0.10, 0.95],
            });
        }
        out
    }

    pub fn hud_view(&self) -> GymHudView {
        let t = self.last_telemetry;
        let mode = match t.mode {
            CharacterRigMode::Kinematic => "KINEMATIC",
            CharacterRigMode::Ragdoll => "RAGDOLL",
        };
        let ik_lbl = if t.ik_enabled { "ON" } else { "OFF" };
        GymHudView {
            title: self.title.clone(),
            status_line: format!(
                "MODE: {mode}  STATE: {}  IK: {ik_lbl} ({:.2})",
                t.state.as_str(),
                t.ik_weight
            ),
            detail_line: format!(
                "PELVIS: {:+.2}M  SPD: {:.1}M/S  GIZMO: {}",
                t.pelvis_offset_y,
                t.speed_mps,
                if self.show_gizmos { "ON" } else { "OFF" }
            ),
            controls_line: "WASD MOVE  SHIFT RUN  SPACE JUMP  I IK  T RAGDOLL  G GIZMO  R RESET"
                .to_owned(),
        }
    }
}

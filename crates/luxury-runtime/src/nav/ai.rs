//! AI Perception (Vision cone + `World3D::raycast` LoS + Hearing radius) and Behavior Tree runtime.

use crate::world3d::World3D;
use glam::Vec3;
use luxury_scene::Uuid;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerceptionConfig {
    pub view_range_m: f32,
    pub half_fov_rad: f32,
    pub hearing_range_m: f32,
}

impl Default for PerceptionConfig {
    fn default() -> Self {
        Self {
            view_range_m: 35.0,
            half_fov_rad: 0.9,
            hearing_range_m: 20.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerceivedTarget {
    pub id: Uuid,
    pub position: Vec3,
    pub via_vision: bool,
    pub via_hearing: bool,
}

/// Evaluates vision cone (`World3D::raycast` LoS) and acoustic hearing range against candidate stimuli.
pub fn evaluate_perception(
    world: &World3D,
    observer_id: Uuid,
    observer_pos: Vec3,
    observer_fwd: Vec3,
    candidates: &[(Uuid, Vec3, f32)], // (target_id, world_pos, noise_loudness_0_1)
    cfg: &PerceptionConfig,
) -> Vec<PerceivedTarget> {
    let fwd = observer_fwd.normalize_or_zero();
    let cos_half = cfg.half_fov_rad.cos();
    let mut out = Vec::new();
    for &(tid, tpos, loudness) in candidates {
        if tid == observer_id {
            continue;
        }
        let delta = tpos - observer_pos;
        let dist = delta.length();
        let dir = if dist > 1e-4 { delta / dist } else { Vec3::Z };

        let via_vision = if dist <= cfg.view_range_m && dir.dot(fwd) >= cos_half {
            world
                .raycast(
                    observer_pos.to_array(),
                    dir.to_array(),
                    dist,
                    Some(observer_id),
                )
                .is_none_or(|hit| hit.body_id == tid || hit.distance + 0.15 >= dist)
        } else {
            false
        };
        let via_hearing = loudness > 0.01 && dist <= cfg.hearing_range_m * loudness.clamp(0.0, 2.0);
        if via_vision || via_hearing {
            out.push(PerceivedTarget {
                id: tid,
                position: tpos,
                via_vision,
                via_hearing,
            });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtStatus {
    Success,
    Failure,
    Running,
}

#[derive(Debug, Default, Clone)]
pub struct Blackboard {
    pub bools: HashMap<String, bool>,
    pub floats: HashMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BtNode {
    Selector(Vec<BtNode>),
    Sequence(Vec<BtNode>),
    CheckBool(String, bool),
    CheckFloatGt(String, f32),
    SetBool(String, bool),
    Action(String),
}

impl BtNode {
    pub fn tick(&self, bb: &mut Blackboard, emitted_actions: &mut Vec<String>) -> BtStatus {
        match self {
            Self::Selector(children) => {
                for c in children {
                    let st = c.tick(bb, emitted_actions);
                    if st != BtStatus::Failure {
                        return st;
                    }
                }
                BtStatus::Failure
            }
            Self::Sequence(children) => {
                for c in children {
                    let st = c.tick(bb, emitted_actions);
                    if st != BtStatus::Success {
                        return st;
                    }
                }
                BtStatus::Success
            }
            Self::CheckBool(k, expected) => {
                if bb.bools.get(k).copied().unwrap_or(false) == *expected {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            }
            Self::CheckFloatGt(k, thresh) => {
                if bb.floats.get(k).copied().unwrap_or(0.0) > *thresh {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            }
            Self::SetBool(k, v) => {
                bb.bools.insert(k.clone(), *v);
                BtStatus::Success
            }
            Self::Action(name) => {
                emitted_actions.push(name.clone());
                BtStatus::Success
            }
        }
    }
}

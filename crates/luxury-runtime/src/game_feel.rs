//! Game Feel runtime facades: bounded 3D one-shot SFX queue ([`SoundEventQueue3D`])
//! and safe [`AnimBridge`] parameter/trigger validation around [`AnimGraph`].

use crate::{AnimCondition, AnimEvalResult, AnimGraph};
use luxury_scene::Uuid;
use std::collections::{HashSet, VecDeque};

pub const MAX_SOUND_EVENTS: usize = 64;

/// One-shot 3D sound playback command queued by game logic and drained by the audio host.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundEvent3D {
    pub position: [f32; 3],
    pub asset_id: Uuid,
    pub gain: f32,
    pub pitch: f32,
}

/// Bounded FIFO ring buffer of 3D one-shot sound requests (zero steady-state allocations).
#[derive(Debug, Clone)]
pub struct SoundEventQueue3D {
    events: VecDeque<SoundEvent3D>,
    capacity: usize,
    dropped_count: u64,
}

impl Default for SoundEventQueue3D {
    fn default() -> Self {
        Self::with_capacity(MAX_SOUND_EVENTS)
    }
}

impl SoundEventQueue3D {
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            events: VecDeque::with_capacity(cap),
            capacity: cap,
            dropped_count: 0,
        }
    }

    /// Enqueues a spatial one-shot sound; ignores non-finite positions and clamps gain/pitch safely.
    /// Drops the oldest event when full so memory remains strictly bounded.
    pub fn play_sound_at(
        &mut self,
        position: [f32; 3],
        asset_id: Uuid,
        gain: f32,
        pitch: f32,
    ) -> bool {
        if position.iter().any(|v| !v.is_finite()) {
            return false;
        }
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 2.0)
        } else {
            return false;
        };
        let pitch = if pitch.is_finite() && pitch > 0.0 {
            pitch.clamp(0.25, 4.0)
        } else {
            1.0
        };
        if self.events.len() >= self.capacity {
            self.events.pop_front();
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.events.push_back(SoundEvent3D {
            position,
            asset_id,
            gain,
            pitch,
        });
        true
    }

    /// Drains all queued sound events into `out` without allocating when `out` has capacity.
    pub fn drain_into(&mut self, out: &mut Vec<SoundEvent3D>) {
        out.clear();
        out.extend(self.events.drain(..));
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.dropped_count = 0;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimBridgeError {
    UnknownParam(String),
    UnknownTrigger(String),
    NonFiniteValue,
}

impl std::fmt::Display for AnimBridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownParam(name) => write!(f, "ANIM_UNKNOWN_PARAM {name}"),
            Self::UnknownTrigger(name) => write!(f, "ANIM_UNKNOWN_TRIGGER {name}"),
            Self::NonFiniteValue => f.write_str("ANIM_NON_FINITE_VALUE"),
        }
    }
}

impl std::error::Error for AnimBridgeError {}

/// Safe gameplay wrapper around [`AnimGraph`] that validates parameter and trigger names
/// against those actually referenced in graph transitions (preventing silent typos).
#[derive(Debug, Clone)]
pub struct AnimBridge {
    graph: AnimGraph,
    known_bools: HashSet<String>,
    known_floats: HashSet<String>,
    known_triggers: HashSet<String>,
}

impl AnimBridge {
    pub fn new(graph: AnimGraph) -> Self {
        let mut known_bools = HashSet::new();
        let mut known_floats = HashSet::new();
        let mut known_triggers = HashSet::new();
        for state in graph.states() {
            for tr in &state.transitions {
                for cond in &tr.conditions {
                    match cond {
                        AnimCondition::BoolEq(k, _) => {
                            known_bools.insert(k.clone());
                        }
                        AnimCondition::FloatGt(k, _) | AnimCondition::FloatLt(k, _) => {
                            known_floats.insert(k.clone());
                        }
                        AnimCondition::TriggerSet(k) => {
                            known_triggers.insert(k.clone());
                        }
                        AnimCondition::IntEq(_, _) | AnimCondition::NormalizedTimeAtLeast(_) => {}
                    }
                }
            }
        }
        Self {
            graph,
            known_bools,
            known_floats,
            known_triggers,
        }
    }

    pub fn set_bool(&mut self, name: &str, value: bool) -> Result<(), AnimBridgeError> {
        if !self.known_bools.contains(name) {
            return Err(AnimBridgeError::UnknownParam(name.to_owned()));
        }
        self.graph.set_bool(name, value);
        Ok(())
    }

    pub fn set_float(&mut self, name: &str, value: f32) -> Result<(), AnimBridgeError> {
        if !value.is_finite() {
            return Err(AnimBridgeError::NonFiniteValue);
        }
        if !self.known_floats.contains(name) {
            return Err(AnimBridgeError::UnknownParam(name.to_owned()));
        }
        self.graph.set_float(name, value);
        Ok(())
    }

    pub fn fire_trigger(&mut self, name: &str) -> Result<(), AnimBridgeError> {
        if !self.known_triggers.contains(name) {
            return Err(AnimBridgeError::UnknownTrigger(name.to_owned()));
        }
        self.graph.fire_trigger(name);
        Ok(())
    }

    pub fn step(&mut self, dt_secs: f32) -> AnimEvalResult {
        self.graph.update(dt_secs)
    }

    pub fn current_state(&self) -> usize {
        self.graph.current_state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnimState, AnimTransition};

    #[test]
    fn sound_queue_bounds_capacity_sanitizes_and_drains() {
        let mut q = SoundEventQueue3D::with_capacity(4);
        let asset = Uuid::from_u128(7);
        assert!(!q.play_sound_at([f32::NAN, 0.0, 0.0], asset, 1.0, 1.0));
        assert!(q.is_empty());

        for i in 0..6 {
            assert!(q.play_sound_at([i as f32, 0.0, 0.0], asset, 5.0, -1.0));
        }
        assert_eq!(q.len(), 4);
        assert_eq!(q.dropped_count(), 2);

        let mut buf = Vec::new();
        q.drain_into(&mut buf);
        assert!(q.is_empty());
        assert_eq!(buf.len(), 4);
        assert_eq!(buf[0].position[0], 2.0);
        assert_eq!(buf[0].gain, 2.0);
        assert_eq!(buf[0].pitch, 1.0);
    }

    #[test]
    fn anim_bridge_validates_params_and_drives_state_transitions() {
        let states = vec![
            AnimState {
                name: "Idle".into(),
                clip_index: 0,
                duration_secs: 1.0,
                looping: true,
                speed: 1.0,
                events: vec![],
                transitions: vec![
                    AnimTransition {
                        to_state: 1,
                        duration_secs: 0.1,
                        has_exit_time: false,
                        exit_time: 0.0,
                        conditions: vec![AnimCondition::FloatGt("speed".into(), 0.5)],
                    },
                    AnimTransition {
                        to_state: 2,
                        duration_secs: 0.05,
                        has_exit_time: false,
                        exit_time: 0.0,
                        conditions: vec![AnimCondition::TriggerSet("shoot".into())],
                    },
                ],
            },
            AnimState {
                name: "Run".into(),
                clip_index: 1,
                duration_secs: 0.8,
                looping: true,
                speed: 1.0,
                events: vec![],
                transitions: vec![],
            },
            AnimState {
                name: "Shoot".into(),
                clip_index: 2,
                duration_secs: 0.3,
                looping: false,
                speed: 1.0,
                events: vec![],
                transitions: vec![],
            },
        ];
        let mut bridge = AnimBridge::new(AnimGraph::new(states, 0));
        assert_eq!(
            bridge.set_float("missing", 1.0),
            Err(AnimBridgeError::UnknownParam("missing".into()))
        );
        assert_eq!(
            bridge.fire_trigger("nope"),
            Err(AnimBridgeError::UnknownTrigger("nope".into()))
        );
        assert_eq!(
            bridge.set_float("speed", f32::NAN),
            Err(AnimBridgeError::NonFiniteValue)
        );

        bridge.set_float("speed", 1.5).unwrap();
        let res = bridge.step(0.016);
        assert_eq!(res.primary_state, 1);
        assert_eq!(bridge.current_state(), 1);
    }
}

//! State machine (`AnimGraph`), `1D`/`2D` Blend Spaces, `BoneMask` layering & additive clips.

use glam::Quat;
use luxury_scene::NodeTrs;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnimParam {
    Bool(bool),
    Float(f32),
    Int(i32),
    Trigger(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnimCondition {
    BoolEq(String, bool),
    FloatGt(String, f32),
    FloatLt(String, f32),
    IntEq(String, i32),
    TriggerSet(String),
    NormalizedTimeAtLeast(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimTransition {
    pub to_state: usize,
    pub duration_secs: f32,
    pub has_exit_time: bool,
    pub exit_time: f32,
    pub conditions: Vec<AnimCondition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimEvent {
    pub name: String,
    pub normalized_time: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FiredAnimEvent {
    pub state_index: usize,
    pub name: String,
    pub normalized_time: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimState {
    pub name: String,
    pub clip_index: usize,
    pub duration_secs: f32,
    pub looping: bool,
    pub speed: f32,
    pub events: Vec<AnimEvent>,
    pub transitions: Vec<AnimTransition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimEvalResult {
    pub primary_state: usize,
    pub secondary_state: Option<usize>,
    pub blend_weight: f32,
    pub primary_time_secs: f32,
    pub secondary_time_secs: f32,
    pub fired_events: Vec<FiredAnimEvent>,
}

#[derive(Debug, Clone)]
pub struct AnimGraph {
    states: Vec<AnimState>,
    params: HashMap<String, AnimParam>,
    current_state: usize,
    current_time: f32,
    prev_state: Option<usize>,
    prev_time: f32,
    blend_elapsed: f32,
    blend_duration: f32,
}

impl AnimGraph {
    pub fn new(states: Vec<AnimState>, initial_state: usize) -> Self {
        Self {
            states,
            params: HashMap::new(),
            current_state: initial_state,
            current_time: 0.0,
            prev_state: None,
            prev_time: 0.0,
            blend_elapsed: 0.0,
            blend_duration: 0.0,
        }
    }

    pub fn set_bool(&mut self, name: &str, value: bool) {
        self.params.insert(name.to_owned(), AnimParam::Bool(value));
    }

    pub fn set_float(&mut self, name: &str, value: f32) {
        self.params.insert(name.to_owned(), AnimParam::Float(value));
    }

    pub fn set_int(&mut self, name: &str, value: i32) {
        self.params.insert(name.to_owned(), AnimParam::Int(value));
    }

    pub fn fire_trigger(&mut self, name: &str) {
        self.params
            .insert(name.to_owned(), AnimParam::Trigger(true));
    }

    pub fn current_state(&self) -> usize {
        self.current_state
    }

    pub fn states(&self) -> &[AnimState] {
        &self.states
    }

    fn condition_met(&self, cond: &AnimCondition, norm_time: f32) -> bool {
        match cond {
            AnimCondition::BoolEq(k, v) => {
                matches!(self.params.get(k), Some(AnimParam::Bool(b)) if b == v)
            }
            AnimCondition::FloatGt(k, th) => {
                matches!(self.params.get(k), Some(AnimParam::Float(f)) if f > th)
            }
            AnimCondition::FloatLt(k, th) => {
                matches!(self.params.get(k), Some(AnimParam::Float(f)) if f < th)
            }
            AnimCondition::IntEq(k, v) => {
                matches!(self.params.get(k), Some(AnimParam::Int(i)) if i == v)
            }
            AnimCondition::TriggerSet(k) => {
                matches!(self.params.get(k), Some(AnimParam::Trigger(true)))
            }
            AnimCondition::NormalizedTimeAtLeast(t) => norm_time >= *t,
        }
    }

    /// Advances the state machine by `dt_secs`, evaluates transitions + crossfades, and emits crossed [`AnimEvent`]s.
    pub fn update(&mut self, dt_secs: f32) -> AnimEvalResult {
        let dt = dt_secs.max(0.0);
        let mut fired_events = Vec::new();
        if self.states.is_empty() || self.current_state >= self.states.len() {
            return AnimEvalResult {
                primary_state: 0,
                secondary_state: None,
                blend_weight: 0.0,
                primary_time_secs: 0.0,
                secondary_time_secs: 0.0,
                fired_events,
            };
        }

        let st = &self.states[self.current_state];
        let dur = st.duration_secs.max(1e-4);
        let old_time = self.current_time;
        let raw_next = old_time + dt * st.speed.max(0.0);
        let (next_time, wrapped) = if st.looping {
            (raw_next.rem_euclid(dur), raw_next >= dur)
        } else {
            (raw_next.min(dur), false)
        };
        let old_norm = (old_time / dur).clamp(0.0, 1.0);
        let new_norm = (next_time / dur).clamp(0.0, 1.0);
        for ev in &st.events {
            let crossed = if wrapped {
                ev.normalized_time > old_norm || ev.normalized_time <= new_norm
            } else {
                ev.normalized_time > old_norm && ev.normalized_time <= new_norm
            };
            if crossed {
                fired_events.push(FiredAnimEvent {
                    state_index: self.current_state,
                    name: ev.name.clone(),
                    normalized_time: ev.normalized_time,
                });
            }
        }
        self.current_time = next_time;

        if let Some(prev_idx) = self.prev_state {
            let p_st = &self.states[prev_idx];
            let p_dur = p_st.duration_secs.max(1e-4);
            let p_raw = self.prev_time + dt * p_st.speed.max(0.0);
            self.prev_time = if p_st.looping {
                p_raw.rem_euclid(p_dur)
            } else {
                p_raw.min(p_dur)
            };
            self.blend_elapsed += dt;
            if self.blend_elapsed >= self.blend_duration {
                self.prev_state = None;
            }
        }

        if let Some(tr) = st.transitions.iter().find(|tr| {
            (!tr.has_exit_time || new_norm >= tr.exit_time)
                && tr
                    .conditions
                    .iter()
                    .all(|c| self.condition_met(c, new_norm))
        }) {
            let next_state = tr.to_state.min(self.states.len() - 1);
            let consumed_triggers: Vec<String> = tr
                .conditions
                .iter()
                .filter_map(|c| match c {
                    AnimCondition::TriggerSet(k) => Some(k.clone()),
                    _ => None,
                })
                .collect();
            let blend_dur = tr.duration_secs.max(0.0);
            for k in consumed_triggers {
                self.params.insert(k, AnimParam::Trigger(false));
            }
            if blend_dur > 1e-4 {
                self.prev_state = Some(self.current_state);
                self.prev_time = self.current_time;
                self.blend_elapsed = 0.0;
                self.blend_duration = blend_dur;
            } else {
                self.prev_state = None;
            }
            self.current_state = next_state;
            self.current_time = 0.0;
        }

        let blend_weight = if let Some(_p) = self.prev_state {
            1.0 - (self.blend_elapsed / self.blend_duration.max(1e-4)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        AnimEvalResult {
            primary_state: self.current_state,
            secondary_state: self.prev_state,
            blend_weight,
            primary_time_secs: self.current_time,
            secondary_time_secs: self.prev_time,
            fired_events,
        }
    }
}

/// Linear 1D blend space over sorted `(param_value, clip_index)` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendSpace1D {
    pub samples: Vec<(f32, usize)>,
}

impl BlendSpace1D {
    pub fn evaluate(&self, value: f32) -> Vec<(usize, f32)> {
        if self.samples.is_empty() {
            return Vec::new();
        }
        let mut sorted = self.samples.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        if value <= sorted[0].0 {
            return vec![(sorted[0].1, 1.0)];
        }
        let last = sorted.len() - 1;
        if value >= sorted[last].0 {
            return vec![(sorted[last].1, 1.0)];
        }
        for w in sorted.windows(2) {
            if value >= w[0].0 && value <= w[1].0 {
                let span = (w[1].0 - w[0].0).max(1e-6);
                let t = ((value - w[0].0) / span).clamp(0.0, 1.0);
                return vec![(w[0].1, 1.0 - t), (w[1].1, t)];
            }
        }
        vec![(sorted[0].1, 1.0)]
    }
}

/// Free-form 2D blend space using inverse-distance squared k-nearest weighting.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendSpace2D {
    pub samples: Vec<([f32; 2], usize)>,
}

impl BlendSpace2D {
    pub fn evaluate(&self, point: [f32; 2]) -> Vec<(usize, f32)> {
        if self.samples.is_empty() {
            return Vec::new();
        }
        let mut dists: Vec<(f32, usize)> = self
            .samples
            .iter()
            .map(|&(p, clip)| {
                let dx = p[0] - point[0];
                let dy = p[1] - point[1];
                (dx * dx + dy * dy, clip)
            })
            .collect();
        dists.sort_by(|a, b| a.0.total_cmp(&b.0));
        if dists[0].0 < 1e-8 {
            return vec![(dists[0].1, 1.0)];
        }
        let k = dists.len().min(3);
        let mut raw_w = [0.0f32; 3];
        let mut sum = 0.0f32;
        for i in 0..k {
            let w = 1.0 / (dists[i].0 + 1e-4);
            raw_w[i] = w;
            sum += w;
        }
        (0..k).map(|i| (dists[i].1, raw_w[i] / sum)).collect()
    }
}

/// Per-bone weight mask `[0.0, 1.0]` used for upper/lower body layered animation blending.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneMask {
    pub weights: Vec<f32>,
}

impl BoneMask {
    pub fn weight(&self, bone_idx: usize) -> f32 {
        self.weights
            .get(bone_idx)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

fn lerp_trs(a: NodeTrs, b: NodeTrs, alpha: f32) -> NodeTrs {
    let t = alpha.clamp(0.0, 1.0);
    let q_b = if a.rotation.dot(b.rotation) < 0.0 {
        -b.rotation
    } else {
        b.rotation
    };
    NodeTrs {
        translation: a.translation.lerp(b.translation, t),
        rotation: a.rotation.slerp(q_b, t).normalize(),
        scale: a.scale.lerp(b.scale, t),
    }
}

/// Blends `layer` over `base` per bone using `mask.weight(bone) * layer_weight`.
pub fn blend_layered_pose(
    base: &[Option<NodeTrs>],
    layer: &[Option<NodeTrs>],
    mask: &BoneMask,
    layer_weight: f32,
) -> Vec<Option<NodeTrs>> {
    let lw = layer_weight.clamp(0.0, 1.0);
    base.iter()
        .enumerate()
        .map(|(i, b)| {
            let l = layer.get(i).and_then(|v| *v);
            let w = mask.weight(i) * lw;
            match (*b, l) {
                (Some(bv), Some(lv)) if w > 1e-4 => Some(lerp_trs(bv, lv, w)),
                (None, Some(lv)) if w > 1e-4 => Some(lv),
                (other, _) => other,
            }
        })
        .collect()
}

/// Applies additive `(additive - reference) * weight` deltas (recoil/hit-react) over `base`.
pub fn apply_additive_pose(
    base: &mut [Option<NodeTrs>],
    additive: &[Option<NodeTrs>],
    reference: &[Option<NodeTrs>],
    weight: f32,
    mask: Option<&BoneMask>,
) {
    let w_global = weight.clamp(0.0, 1.0);
    for (i, slot) in base.iter_mut().enumerate() {
        let Some(base_trs) = slot.as_mut() else {
            continue;
        };
        let Some(add_trs) = additive.get(i).and_then(|v| *v) else {
            continue;
        };
        let ref_trs = reference.get(i).and_then(|v| *v).unwrap_or_default();
        let w = w_global * mask.map_or(1.0, |m| m.weight(i));
        if w <= 1e-4 {
            continue;
        }
        base_trs.translation += (add_trs.translation - ref_trs.translation) * w;
        let delta_q = add_trs.rotation * ref_trs.rotation.inverse();
        let scaled_q = Quat::IDENTITY.slerp(delta_q.normalize(), w).normalize();
        base_trs.rotation = (scaled_q * base_trs.rotation).normalize();
    }
}

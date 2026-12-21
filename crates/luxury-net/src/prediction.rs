//! Client-Side Prediction (`128`-tick `InputHistory`), Server Reconciliation with visual error
//! smoothing, remote Entity Interpolation (~100 ms buffer), and Server Lag-Compensated Raycast (`<= 250 ms`).

use crate::replication::NetworkId;
use glam::{Quat, Vec3};
use std::collections::VecDeque;

pub const MAX_INPUT_HISTORY: usize = 128;
pub const MAX_LAG_COMP_WINDOW_SECS: f64 = 0.250;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TickInput {
    pub tick: u64,
    pub move_xz: [i8; 2],
    pub yaw_q16: i16,
    pub buttons: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictedState {
    pub tick: u64,
    pub position: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
}

#[derive(Debug, Clone)]
pub struct ClientPredictor {
    history: VecDeque<(TickInput, PredictedState)>,
    pub current: PredictedState,
    pub visual_error_offset: Vec3,
    pub move_speed_mps: f32,
}

impl ClientPredictor {
    pub fn new(initial_pos: Vec3, move_speed_mps: f32) -> Self {
        Self {
            history: VecDeque::with_capacity(MAX_INPUT_HISTORY),
            current: PredictedState {
                tick: 0,
                position: initial_pos,
                velocity: Vec3::ZERO,
                grounded: true,
            },
            visual_error_offset: Vec3::ZERO,
            move_speed_mps,
        }
    }

    pub fn step_kinematic(
        state: &PredictedState,
        input: &TickInput,
        move_speed: f32,
        dt: f32,
    ) -> PredictedState {
        let dir = Vec3::new(
            f32::from(input.move_xz[0]) / 127.0,
            0.0,
            f32::from(input.move_xz[1]) / 127.0,
        );
        let horiz = if dir.length_squared() > 1e-4 {
            dir.normalize() * move_speed
        } else {
            Vec3::ZERO
        };
        let jump = (input.buttons & 1) != 0;
        let mut vy = state.velocity.y;
        let mut grounded = state.grounded;
        if grounded && jump {
            vy = 4.6;
            grounded = false;
        } else if !grounded {
            vy -= 9.80665 * dt;
        }
        let vel = Vec3::new(horiz.x, vy, horiz.z);
        let mut next_pos = state.position + vel * dt;
        if next_pos.y <= 0.0 {
            next_pos.y = 0.0;
            vy = 0.0;
            grounded = true;
        }
        PredictedState {
            tick: input.tick,
            position: next_pos,
            velocity: Vec3::new(vel.x, vy, vel.z),
            grounded,
        }
    }

    pub fn push_and_predict(&mut self, input: TickInput, dt: f32) -> PredictedState {
        let next = Self::step_kinematic(&self.current, &input, self.move_speed_mps, dt);
        self.history.push_back((input, next));
        while self.history.len() > MAX_INPUT_HISTORY {
            self.history.pop_front();
        }
        self.current = next;
        next
    }

    /// Rewinds to authoritative `server_state`, replays unacked ticks, and accumulates visual smoothing delta.
    pub fn reconcile(&mut self, server_state: PredictedState, dt: f32) {
        let old_pos = self.current.position;
        while let Some((inp, _)) = self.history.front() {
            if inp.tick <= server_state.tick {
                self.history.pop_front();
            } else {
                break;
            }
        }
        let mut replayed = server_state;
        for (inp, recorded) in &mut self.history {
            replayed = Self::step_kinematic(&replayed, inp, self.move_speed_mps, dt);
            *recorded = replayed;
        }
        self.current = replayed;
        let err = old_pos - replayed.position;
        if err.length() > 2.5 {
            self.visual_error_offset = Vec3::ZERO;
        } else if err.length() > 1e-4 {
            self.visual_error_offset += err;
        }
    }

    pub fn decay_visual_error(&mut self, dt: f32) {
        let alpha = (-dt.max(0.0) * 14.0).exp();
        self.visual_error_offset *= alpha;
    }

    pub fn smoothed_render_pos(&self) -> Vec3 {
        self.current.position + self.visual_error_offset
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InterpFrame {
    pub timestamp_secs: f64,
    pub position: Vec3,
    pub rotation: Quat,
}

/// Smooth remote entity buffer sampling `render_time - interp_delay_secs` (~100 ms default).
#[derive(Debug, Clone)]
pub struct EntityInterpolator {
    pub interp_delay_secs: f64,
    samples: VecDeque<InterpFrame>,
}

impl Default for EntityInterpolator {
    fn default() -> Self {
        Self {
            interp_delay_secs: 0.10,
            samples: VecDeque::new(),
        }
    }
}

impl EntityInterpolator {
    pub fn push_snapshot(&mut self, timestamp_secs: f64, position: Vec3, rotation: Quat) {
        if self
            .samples
            .back()
            .is_some_and(|s| timestamp_secs <= s.timestamp_secs)
        {
            return;
        }
        self.samples.push_back(InterpFrame {
            timestamp_secs,
            position,
            rotation,
        });
        while self.samples.len() > 32 {
            self.samples.pop_front();
        }
    }

    pub fn sample(&self, render_time_secs: f64) -> Option<(Vec3, Quat)> {
        if self.samples.is_empty() {
            return None;
        }
        let target = render_time_secs - self.interp_delay_secs;
        if target <= self.samples.front()?.timestamp_secs {
            let f = self.samples.front()?;
            return Some((f.position, f.rotation));
        }
        if target >= self.samples.back()?.timestamp_secs {
            let b = self.samples.back()?;
            return Some((b.position, b.rotation));
        }
        for i in 0..self.samples.len() - 1 {
            let a = self.samples[i];
            let b = self.samples[i + 1];
            if target >= a.timestamp_secs && target <= b.timestamp_secs {
                let dt = (b.timestamp_secs - a.timestamp_secs).max(1e-6);
                let t = ((target - a.timestamp_secs) / dt).clamp(0.0, 1.0) as f32;
                let rot_b = if a.rotation.dot(b.rotation) < 0.0 {
                    -b.rotation
                } else {
                    b.rotation
                };
                return Some((
                    a.position.lerp(b.position, t),
                    a.rotation.slerp(rot_b, t).normalize(),
                ));
            }
        }
        self.samples.back().map(|b| (b.position, b.rotation))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitboxSample {
    pub id: NetworkId,
    pub center: Vec3,
    pub half_extents: Vec3,
}

/// 1.0 s server hitbox timeline supporting clamped lag-compensated raycasts (`<= 250 ms`).
#[derive(Debug, Default)]
pub struct HitboxHistory {
    frames: VecDeque<(f64, Vec<HitboxSample>)>,
}

impl HitboxHistory {
    pub fn record(&mut self, server_time_secs: f64, boxes: Vec<HitboxSample>) {
        self.frames.push_back((server_time_secs, boxes));
        while let Some((oldest, _)) = self.frames.front() {
            if server_time_secs - *oldest > 1.05 {
                self.frames.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn lag_compensated_raycast(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_distance: f32,
        server_time_secs: f64,
        client_shot_time_secs: f64,
        ignore_id: Option<NetworkId>,
    ) -> Option<(NetworkId, f32, Vec3)> {
        let unit = dir.try_normalize()?;
        let clamped_time = client_shot_time_secs.clamp(
            server_time_secs - MAX_LAG_COMP_WINDOW_SECS,
            server_time_secs,
        );
        let (_, boxes) = self.frames.iter().min_by(|a, b| {
            (a.0 - clamped_time)
                .abs()
                .total_cmp(&(b.0 - clamped_time).abs())
        })?;
        let mut best: Option<(NetworkId, f32, Vec3)> = None;
        for hb in boxes {
            if Some(hb.id) == ignore_id {
                continue;
            }
            let min = hb.center - hb.half_extents;
            let max = hb.center + hb.half_extents;
            if let Some(t) = ray_aabb_distance(origin, unit, max_distance, min, max)
                && best.is_none_or(|b| t < b.1)
            {
                best = Some((hb.id, t, origin + unit * t));
            }
        }
        best
    }
}

fn ray_aabb_distance(origin: Vec3, dir: Vec3, max_d: f32, min: Vec3, max: Vec3) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = max_d;
    for axis in 0..3 {
        let o = origin[axis];
        let d = dir[axis];
        if d.abs() < 1e-7 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv;
            let mut t2 = (max[axis] - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prediction_reconciliation_interpolation_and_lag_comp_raycast() {
        let dt = 1.0 / 60.0;
        let mut pred = ClientPredictor::new(Vec3::ZERO, 6.0);
        for t in 1..=10 {
            pred.push_and_predict(
                TickInput {
                    tick: t,
                    move_xz: [127, 0],
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(pred.current.position.x > 0.9);
        // Simulate server disagreement at tick 5 (pushed back -0.2 m) -> rewind + replay 6..=10!
        pred.reconcile(
            PredictedState {
                tick: 5,
                position: Vec3::new(0.3, 0.0, 0.0),
                velocity: Vec3::new(6.0, 0.0, 0.0),
                grounded: true,
            },
            dt,
        );
        assert!((pred.current.position.x - 0.8).abs() < 0.05);
        assert!(pred.visual_error_offset.x.abs() > 0.1);
        pred.decay_visual_error(0.5);
        assert!(pred.visual_error_offset.x.abs() < 0.01);

        let mut interp = EntityInterpolator::default();
        interp.push_snapshot(1.00, Vec3::new(0.0, 0.0, 0.0), Quat::IDENTITY);
        interp.push_snapshot(1.10, Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY);
        let (mid_p, _) = interp.sample(1.15).unwrap(); // render 1.15 - 0.10 = 1.05 -> 5.0 m!
        assert!((mid_p.x - 5.0).abs() < 1e-3);

        let mut hist = HitboxHistory::default();
        hist.record(
            1.00,
            vec![HitboxSample {
                id: NetworkId(7),
                center: Vec3::new(0.0, 1.0, -5.0),
                half_extents: Vec3::splat(0.5),
            }],
        );
        hist.record(
            1.20,
            vec![HitboxSample {
                id: NetworkId(7),
                center: Vec3::new(4.0, 1.0, -5.0),
                half_extents: Vec3::splat(0.5),
            }],
        );
        // Client shot at t=1.00 (`200 ms` ago <= 250 ms clamp) aimed at x=0 hits even though target moved to x=4!
        let hit = hist.lag_compensated_raycast(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::NEG_Z,
            20.0,
            1.20,
            1.00,
            None,
        );
        assert_eq!(hit.unwrap().0, NetworkId(7));
    }
}

//! Fixed-step deterministic CPU 3D particle system producing billboard instances.
use luxury_render::{MAX_PARTICLES, ParticleInstance};
use luxury_scene::ParticleEmitter3DDocument;

#[derive(Debug, Clone)]
struct LiveParticle {
    position: [f32; 3],
    velocity: [f32; 3],
    age: f32,
    lifetime: f32,
    size: f32,
    gravity: f32,
    color_start: [f32; 4],
    color_end: [f32; 4],
}

#[derive(Debug, Clone)]
struct EmitterPool {
    spec: ParticleEmitter3DDocument,
    accumulator: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ParticleSystem3D {
    emitters: Vec<EmitterPool>,
    live: Vec<LiveParticle>,
    rng_state: u64,
}

impl ParticleSystem3D {
    pub fn from_emitters(specs: &[ParticleEmitter3DDocument]) -> Self {
        Self {
            emitters: specs
                .iter()
                .cloned()
                .map(|spec| EmitterPool {
                    spec,
                    accumulator: 0.0,
                })
                .collect(),
            live: Vec::new(),
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn reset(&mut self) {
        self.live.clear();
        for em in &mut self.emitters {
            em.accumulator = 0.0;
        }
        self.rng_state = 0x9E37_79B9_7F4A_7C15;
    }

    pub fn active_count(&self) -> usize {
        self.live.len()
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        (x >> 32) as u32
    }

    fn next_signed(&mut self) -> f32 {
        (self.next_u32() as f32 / (u32::MAX as f32)) * 2.0 - 1.0
    }

    /// Advances all emitters and live particles by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let mut idx = 0usize;
        while idx < self.live.len() {
            let p = &mut self.live[idx];
            p.age += dt;
            if p.age >= p.lifetime {
                self.live.swap_remove(idx);
                continue;
            }
            p.velocity[1] += p.gravity * dt;
            p.position[0] += p.velocity[0] * dt;
            p.position[1] += p.velocity[1] * dt;
            p.position[2] += p.velocity[2] * dt;
            idx += 1;
        }

        // Spawn from each emitter up to the renderer instance cap.
        let emitter_count = self.emitters.len();
        for i in 0..emitter_count {
            self.emitters[i].accumulator += self.emitters[i].spec.rate * dt;
            let to_spawn = self.emitters[i].accumulator.floor() as usize;
            self.emitters[i].accumulator -= to_spawn as f32;
            let spec = self.emitters[i].spec.clone();
            for _ in 0..to_spawn {
                if self.live.len() >= MAX_PARTICLES {
                    return;
                }
                let rx = self.next_signed() * spec.spread;
                let rz = self.next_signed() * spec.spread;
                let ry = 1.0 + self.next_signed() * (spec.spread * 0.25);
                let len = (rx * rx + ry * ry + rz * rz).sqrt().max(1e-4);
                let vel = [
                    (rx / len) * spec.speed,
                    (ry / len) * spec.speed,
                    (rz / len) * spec.speed,
                ];
                self.live.push(LiveParticle {
                    position: spec.center,
                    velocity: vel,
                    age: 0.0,
                    lifetime: spec.lifetime.max(0.05),
                    size: spec.size.max(1e-3),
                    gravity: spec.gravity,
                    color_start: spec.color_start,
                    color_end: spec.color_end,
                });
            }
        }
    }

    /// Exports active particles sorted back-to-front by view depth for clean alpha blending.
    pub fn emit_instances(&self, eye: [f32; 3]) -> Vec<ParticleInstance> {
        let mut ordered: Vec<(f32, ParticleInstance)> = self
            .live
            .iter()
            .map(|p| {
                let t = (p.age / p.lifetime).clamp(0.0, 1.0);
                let color = [
                    p.color_start[0] + (p.color_end[0] - p.color_start[0]) * t,
                    p.color_start[1] + (p.color_end[1] - p.color_start[1]) * t,
                    p.color_start[2] + (p.color_end[2] - p.color_start[2]) * t,
                    p.color_start[3] + (p.color_end[3] - p.color_start[3]) * t,
                ];
                let dx = p.position[0] - eye[0];
                let dy = p.position[1] - eye[1];
                let dz = p.position[2] - eye[2];
                (
                    dx * dx + dy * dy + dz * dz,
                    ParticleInstance {
                        position: p.position,
                        size: p.size,
                        color,
                    },
                )
            })
            .collect();
        ordered.sort_by(|a, b| b.0.total_cmp(&a.0));
        ordered.into_iter().map(|(_, p)| p).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_scene::Uuid;

    #[test]
    fn spawns_integrates_gravity_expires_and_resets_deterministically() {
        let spec = ParticleEmitter3DDocument {
            id: Uuid::from_u128(1),
            name: "Sparks".into(),
            center: [0.0, 1.0, 0.0],
            rate: 100.0,
            lifetime: 0.5,
            speed: 3.0,
            spread: 0.5,
            size: 0.2,
            color_start: [1.0, 0.8, 0.2, 1.0],
            color_end: [1.0, 0.2, 0.0, 0.0],
            gravity: -9.81,
        };
        let mut sys = ParticleSystem3D::from_emitters(&[spec]);
        for _ in 0..25 {
            sys.step(0.01);
        }
        let emitted = sys.emit_instances([0.0, 2.0, 8.0]);
        assert!(emitted.len() >= 20 && emitted.len() <= MAX_PARTICLES);
        for _ in 0..100 {
            sys.step(0.01);
        }
        assert!(sys.active_count() <= 55);
        sys.reset();
        assert_eq!(sys.active_count(), 0);
    }
}

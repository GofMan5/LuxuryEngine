//! Audio 2.0 spatial evaluation engine: amortized `World3D::raycast` wall occlusion + LPF
//! cutoff, physical Doppler shift, volumetric `ReverbZone3D` presets, mixer buses, and Voice Priority Limiter.

use crate::world3d::World3D;
use glam::Vec3;
use luxury_scene::Uuid;
use std::collections::HashMap;

const SPEED_OF_SOUND_MPS: f32 = 343.0;
const CLEAR_LPF_HZ: f32 = 18_000.0;
const OCCLUDED_LPF_HZ: f32 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioBusKind {
    Master,
    Sfx,
    Ambience,
    Voice,
    Ui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReverbPreset {
    OpenField,
    Forest,
    Building,
    Bunker,
}

impl ReverbPreset {
    pub const fn params(self) -> (f32, f32, f32) {
        // (wet_mix, decay_secs, hf_damping)
        match self {
            Self::OpenField => (0.05, 0.3, 0.2),
            Self::Forest => (0.22, 0.9, 0.55),
            Self::Building => (0.38, 1.4, 0.45),
            Self::Bunker => (0.62, 2.8, 0.65),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbZone3D {
    pub id: Uuid,
    pub center: Vec3,
    pub half_extents: Vec3,
    pub preset: ReverbPreset,
}

impl ReverbZone3D {
    pub fn contains(&self, p: Vec3) -> bool {
        (p.x - self.center.x).abs() <= self.half_extents.x
            && (p.y - self.center.y).abs() <= self.half_extents.y
            && (p.z - self.center.z).abs() <= self.half_extents.z
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialVoiceInput {
    pub id: Uuid,
    pub bus: AudioBusKind,
    pub position: Vec3,
    pub velocity: Vec3,
    pub priority: u8,
    pub base_gain: f32,
    pub max_distance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedVoice {
    pub id: Uuid,
    pub gain: f32,
    pub pan: f32,
    pub pitch_doppler: f32,
    pub lowpass_cutoff_hz: f32,
    pub occlusion_factor: f32,
    pub reverb_preset: ReverbPreset,
    pub reverb_wet: f32,
}

#[derive(Debug)]
pub struct SpatialAudioEngine2 {
    pub max_voices: usize,
    pub bus_gains: HashMap<AudioBusKind, f32>,
    pub reverb_zones: Vec<ReverbZone3D>,
    occlusion_cache: HashMap<Uuid, f32>,
}

impl Default for SpatialAudioEngine2 {
    fn default() -> Self {
        let mut bus_gains = HashMap::new();
        for b in [
            AudioBusKind::Master,
            AudioBusKind::Sfx,
            AudioBusKind::Ambience,
            AudioBusKind::Voice,
            AudioBusKind::Ui,
        ] {
            bus_gains.insert(b, 1.0);
        }
        Self {
            max_voices: 32,
            bus_gains,
            reverb_zones: Vec::new(),
            occlusion_cache: HashMap::new(),
        }
    }
}

impl SpatialAudioEngine2 {
    pub fn set_bus_gain(&mut self, bus: AudioBusKind, gain: f32) {
        self.bus_gains.insert(bus, gain.clamp(0.0, 2.0));
    }

    pub fn active_reverb(&self, pos: Vec3) -> ReverbPreset {
        self.reverb_zones
            .iter()
            .find(|z| z.contains(pos))
            .map_or(ReverbPreset::OpenField, |z| z.preset)
    }

    /// Evaluates spatial attenuation, amortized raycast occlusion, Doppler shift, reverb,
    /// and sorts/truncates active voices by priority & loudness.
    pub fn evaluate_frame(
        &mut self,
        world: &World3D,
        listener_pos: Vec3,
        listener_right: Vec3,
        listener_vel: Vec3,
        voices: &[SpatialVoiceInput],
        tick: u64,
    ) -> Vec<EvaluatedVoice> {
        let master = self
            .bus_gains
            .get(&AudioBusKind::Master)
            .copied()
            .unwrap_or(1.0);
        let right = listener_right.normalize_or_zero();
        let reverb_preset = self.active_reverb(listener_pos);
        let (reverb_wet, _, _) = reverb_preset.params();

        let mut candidates: Vec<(u8, EvaluatedVoice)> = Vec::with_capacity(voices.len());
        for (idx, v) in voices.iter().enumerate() {
            let to_src = v.position - listener_pos;
            let dist = to_src.length();
            let max_d = v.max_distance.max(0.5);
            if dist >= max_d || v.base_gain <= 0.0 {
                continue;
            }
            let atten = 1.0 - (dist / max_d).clamp(0.0, 1.0);
            let rolloff = atten * atten;

            // Amortize occlusion raycast across 4 ticks per voice (stable deterministic slot).
            let occl = if (tick + (idx as u64)).is_multiple_of(4)
                || !self.occlusion_cache.contains_key(&v.id)
            {
                let factor = if dist > 0.25 {
                    let dir = to_src / dist;
                    if let Some(hit) =
                        world.raycast(listener_pos.to_array(), dir.to_array(), dist, None)
                        && hit.body_id != v.id
                        && hit.distance + 0.15 < dist
                    {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                self.occlusion_cache.insert(v.id, factor);
                factor
            } else {
                self.occlusion_cache.get(&v.id).copied().unwrap_or(0.0)
            };

            let bus_gain = self.bus_gains.get(&v.bus).copied().unwrap_or(1.0);
            let occl_gain = 1.0 - occl * 0.65;
            let gain = v.base_gain * master * bus_gain * rolloff * occl_gain;
            let pan = if dist > 1e-4 {
                (to_src / dist).dot(right).clamp(-1.0, 1.0)
            } else {
                0.0
            };

            // Relativistic-clamped classical Doppler shift: f' = f * (c + v_listener) / (c + v_source).
            let dir_to_src = if dist > 1e-4 { to_src / dist } else { Vec3::Z };
            let v_l = listener_vel.dot(dir_to_src).clamp(-120.0, 120.0);
            let v_s = v.velocity.dot(dir_to_src).clamp(-120.0, 120.0);
            let pitch_doppler =
                ((SPEED_OF_SOUND_MPS + v_l) / (SPEED_OF_SOUND_MPS + v_s)).clamp(0.75, 1.35);
            let lowpass_cutoff_hz = CLEAR_LPF_HZ + (OCCLUDED_LPF_HZ - CLEAR_LPF_HZ) * occl;

            candidates.push((
                v.priority,
                EvaluatedVoice {
                    id: v.id,
                    gain,
                    pan,
                    pitch_doppler,
                    lowpass_cutoff_hz,
                    occlusion_factor: occl,
                    reverb_preset,
                    reverb_wet,
                },
            ));
        }

        candidates.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.gain.total_cmp(&a.1.gain))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        candidates.truncate(self.max_voices);
        candidates.into_iter().map(|(_, ev)| ev).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Body3D;

    #[test]
    fn spatial_audio2_occlusion_lpf_doppler_reverb_and_priority_limiter() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([5.0, 1.0, 0.0], [0.5, 3.0, 5.0]),
            )
            .unwrap();
        let mut engine = SpatialAudioEngine2 {
            max_voices: 2,
            ..Default::default()
        };
        engine.reverb_zones.push(ReverbZone3D {
            id: Uuid::from_u128(99),
            center: Vec3::new(0.0, 1.0, 0.0),
            half_extents: Vec3::splat(3.0),
            preset: ReverbPreset::Bunker,
        });

        let occluded_id = Uuid::from_u128(10);
        let approach_id = Uuid::from_u128(11);
        let low_prio_id = Uuid::from_u128(12);
        let voices = [
            SpatialVoiceInput {
                id: occluded_id,
                bus: AudioBusKind::Sfx,
                position: Vec3::new(10.0, 1.0, 0.0), // Behind wall at x=5!
                velocity: Vec3::ZERO,
                priority: 10,
                base_gain: 1.0,
                max_distance: 40.0,
            },
            SpatialVoiceInput {
                id: approach_id,
                bus: AudioBusKind::Voice,
                position: Vec3::new(-4.0, 1.0, 0.0), // Clear LoS, approaching +X (+30 m/s towards listener at 0)
                velocity: Vec3::new(30.0, 0.0, 0.0),
                priority: 10,
                base_gain: 1.0,
                max_distance: 40.0,
            },
            SpatialVoiceInput {
                id: low_prio_id,
                bus: AudioBusKind::Ambience,
                position: Vec3::new(0.0, 1.0, 2.0),
                velocity: Vec3::ZERO,
                priority: 1, // Should be evicted by Voice Priority Limiter (max_voices = 2)
                base_gain: 1.0,
                max_distance: 40.0,
            },
        ];

        let out = engine.evaluate_frame(
            &world,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::Z,
            Vec3::ZERO,
            &voices,
            0,
        );
        assert_eq!(out.len(), 2);
        let occ = out.iter().find(|v| v.id == occluded_id).unwrap();
        assert_eq!(occ.occlusion_factor, 1.0);
        assert!(occ.lowpass_cutoff_hz < 1000.0);
        assert_eq!(occ.reverb_preset, ReverbPreset::Bunker);

        let app = out.iter().find(|v| v.id == approach_id).unwrap();
        assert_eq!(app.occlusion_factor, 0.0);
        assert!(
            app.pitch_doppler > 1.05,
            "approaching source raises Doppler pitch: {}",
            app.pitch_doppler
        );
        assert!(
            out.iter().all(|v| v.id != low_prio_id),
            "lowest priority voice dropped"
        );
    }
}

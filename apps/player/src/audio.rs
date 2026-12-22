//! Optional generated game cues. Audio device failure is non-fatal: the session keeps running
//! silently. No audio asset pipeline or music track exists yet.
use kira::{
    AudioManager, AudioManagerSettings, Decibels, Frame, Panning, Tween,
    backend::{Backend, cpal::CpalBackend},
    sound::{
        Region,
        static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings},
    },
    track::{TrackBuilder, TrackHandle},
};
use luxury_scene::{AudioAsset, AudioBus3D, AudioEmitter3DDocument, Uuid};
use std::collections::HashMap;

const SAMPLE_RATE: u32 = 48_000;
const MAX_AUDIBLE_DISTANCE: f32 = 45.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Goal,
    Won,
    Lost,
    Step,
    Jump,
    Impact,
}

fn tone(frequency: f32, milliseconds: u32) -> StaticSoundData {
    let count = (SAMPLE_RATE * milliseconds / 1_000) as usize;
    let frames = (0..count)
        .map(|index| {
            let elapsed = index as f32 / SAMPLE_RATE as f32;
            let envelope = 1.0 - index as f32 / count as f32;
            let sample = (elapsed * frequency * std::f32::consts::TAU).sin() * envelope * 0.2;
            Frame::from_mono(sample)
        })
        .collect::<Vec<_>>();
    StaticSoundData {
        sample_rate: SAMPLE_RATE,
        frames: frames.into(),
        settings: StaticSoundSettings::default(),
        slice: None,
    }
}

fn tone_sweep(freq_start: f32, freq_end: f32, milliseconds: u32, gain: f32) -> StaticSoundData {
    let count = (SAMPLE_RATE * milliseconds / 1_000).max(1) as usize;
    let mut phase = 0.0_f32;
    let frames = (0..count)
        .map(|index| {
            let t = index as f32 / count as f32;
            let freq = freq_start + (freq_end - freq_start) * t;
            phase += freq * std::f32::consts::TAU / SAMPLE_RATE as f32;
            let envelope = 1.0 - t;
            let sample = phase.sin() * envelope * gain;
            Frame::from_mono(sample)
        })
        .collect::<Vec<_>>();
    StaticSoundData {
        sample_rate: SAMPLE_RATE,
        frames: frames.into(),
        settings: StaticSoundSettings::default(),
        slice: None,
    }
}

fn sample_for(cue: Cue) -> StaticSoundData {
    match cue {
        Cue::Goal => tone(880.0, 90),
        Cue::Won => tone(660.0, 220),
        Cue::Lost => tone(220.0, 300),
        Cue::Step => tone_sweep(170.0, 95.0, 48, 0.12),
        Cue::Jump => tone_sweep(290.0, 620.0, 105, 0.15),
        Cue::Impact => tone_sweep(130.0, 48.0, 75, 0.22),
    }
}

/// Computes stereo panning (`-1.0` left .. `1.0` right) and linear distance gain
/// `(0.0..=1.0)` for an emitter relative to the 3D listener pose. Returns `None`
/// when inputs are non-finite or beyond `MAX_AUDIBLE_DISTANCE`.
pub fn spatial_mix(
    listener_eye: [f32; 3],
    listener_forward: [f32; 3],
    listener_up: [f32; 3],
    emitter_pos: [f32; 3],
) -> Option<(f32, f32)> {
    let eye = luxury_runtime::Vec3::from_array(listener_eye);
    let fwd = luxury_runtime::Vec3::from_array(listener_forward);
    let up = luxury_runtime::Vec3::from_array(listener_up);
    let emitter = luxury_runtime::Vec3::from_array(emitter_pos);
    if !eye.is_finite() || !fwd.is_finite() || !up.is_finite() || !emitter.is_finite() {
        return None;
    }
    let delta = emitter - eye;
    let dist = delta.length();
    if !dist.is_finite() || dist > MAX_AUDIBLE_DISTANCE {
        return None;
    }
    let fwd_n = fwd.try_normalize().unwrap_or(luxury_runtime::Vec3::NEG_Z);
    let right = fwd_n
        .cross(up)
        .try_normalize()
        .unwrap_or(luxury_runtime::Vec3::X);
    let pan = if dist < 1e-4 {
        0.0
    } else {
        (delta / dist).dot(right).clamp(-1.0, 1.0)
    };
    let gain = (1.0 / (1.0 + 0.08 * dist + 0.015 * dist * dist)).clamp(0.02, 1.0);
    Some((pan, gain))
}

pub fn spatial_mix_with_radius(
    listener_eye: [f32; 3],
    listener_forward: [f32; 3],
    listener_up: [f32; 3],
    emitter_pos: [f32; 3],
    radius: f32,
    volume: f32,
) -> Option<(f32, f32)> {
    let eye = luxury_runtime::Vec3::from_array(listener_eye);
    let fwd = luxury_runtime::Vec3::from_array(listener_forward);
    let up = luxury_runtime::Vec3::from_array(listener_up);
    let emitter = luxury_runtime::Vec3::from_array(emitter_pos);
    if !eye.is_finite()
        || !fwd.is_finite()
        || !up.is_finite()
        || !emitter.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
    {
        return None;
    }
    let delta = emitter - eye;
    let dist = delta.length();
    if !dist.is_finite() || dist > radius {
        return None;
    }
    let fwd_n = fwd.try_normalize().unwrap_or(luxury_runtime::Vec3::NEG_Z);
    let right = fwd_n
        .cross(up)
        .try_normalize()
        .unwrap_or(luxury_runtime::Vec3::X);
    let pan = if dist < 1e-4 {
        0.0
    } else {
        (delta / dist).dot(right).clamp(-1.0, 1.0)
    };
    let linear = (1.0 - dist / radius).clamp(0.0, 1.0);
    let gain = (linear * linear * volume.clamp(0.0, 2.0)).clamp(0.0, 2.0);
    Some((pan, gain))
}

pub struct AudioEngine<B: Backend = CpalBackend> {
    manager: AudioManager<B>,
    sfx_track: TrackHandle,
    ambient_track: TrackHandle,
    goal: StaticSoundData,
    won: StaticSoundData,
    lost: StaticSoundData,
    step: StaticSoundData,
    jump: StaticSoundData,
    impact: StaticSoundData,
    wav_clips: HashMap<Uuid, StaticSoundData>,
    active_emitters: HashMap<Uuid, StaticSoundHandle>,
    muted: bool,
}

pub type Audio = AudioEngine<CpalBackend>;

impl AudioEngine<CpalBackend> {
    /// Opens the default output device. `Err` is expected on machines without one and must not
    /// stop the game.
    pub fn new() -> Result<Self, String> {
        Self::with_settings(AudioManagerSettings::default())
    }
}

impl<B: Backend> AudioEngine<B> {
    pub fn with_settings(settings: AudioManagerSettings<B>) -> Result<Self, String>
    where
        B::Error: std::fmt::Debug,
    {
        let mut manager = AudioManager::<B>::new(settings).map_err(|error| format!("{error:?}"))?;
        let sfx_track = manager
            .add_sub_track(TrackBuilder::new())
            .map_err(|error| format!("sfx track failed: {error:?}"))?;
        let ambient_track = manager
            .add_sub_track(TrackBuilder::new())
            .map_err(|error| format!("ambient track failed: {error:?}"))?;
        Ok(Self {
            manager,
            sfx_track,
            ambient_track,
            goal: sample_for(Cue::Goal),
            won: sample_for(Cue::Won),
            lost: sample_for(Cue::Lost),
            step: sample_for(Cue::Step),
            jump: sample_for(Cue::Jump),
            impact: sample_for(Cue::Impact),
            wav_clips: HashMap::new(),
            active_emitters: HashMap::new(),
            muted: false,
        })
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn toggle_muted(&mut self) -> bool {
        self.muted = !self.muted;
        if self.muted {
            for handle in self.active_emitters.values_mut() {
                handle.set_volume(Decibels::SILENCE, Tween::default());
            }
        }
        self.muted
    }

    /// Registers imported project `.wav` assets for playback and spatial emitters.
    pub fn register_wav_assets(&mut self, assets: &[AudioAsset]) {
        self.wav_clips.clear();
        for asset in assets {
            let frames: Vec<Frame> = asset
                .wav
                .frames
                .iter()
                .map(|&[l, r]| Frame::new(l, r))
                .collect();
            let sound = StaticSoundData {
                sample_rate: asset.wav.sample_rate,
                frames: frames.into(),
                settings: StaticSoundSettings::default(),
                slice: None,
            };
            self.wav_clips.insert(asset.id, sound);
        }
    }

    /// Linear volume (`0.0..=1.0`) for either `Sfx` or `AmbientMusic` sub-bus.
    pub fn set_bus_volume(&mut self, bus: AudioBus3D, volume: f32) -> Result<(), String> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(format!("bus volume must be finite in 0..=1, got {volume}"));
        }
        let db = if volume <= 0.0 {
            Decibels::SILENCE
        } else {
            Decibels(20.0 * volume.log10())
        };
        let track = match bus {
            AudioBus3D::Sfx => &mut self.sfx_track,
            AudioBus3D::AmbientMusic => &mut self.ambient_track,
        };
        track.set_volume(db, Tween::default());
        Ok(())
    }

    /// Updates looping spatialized `.wav` emitters against the listener pose.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn sync_emitters_3d(
        &mut self,
        emitters: &[AudioEmitter3DDocument],
        listener_eye: [f32; 3],
        listener_forward: [f32; 3],
        listener_up: [f32; 3],
    ) {
        self.sync_emitters_3d_occluded(emitters, listener_eye, listener_forward, listener_up, None);
    }

    /// Updates looping spatialized `.wav` emitters with optional per-emitter occlusion/bus gain
    /// multipliers produced by `luxury_runtime::SpatialAudioEngine2`.
    pub fn sync_emitters_3d_occluded(
        &mut self,
        emitters: &[AudioEmitter3DDocument],
        listener_eye: [f32; 3],
        listener_forward: [f32; 3],
        listener_up: [f32; 3],
        occl_gains: Option<&HashMap<Uuid, f32>>,
    ) {
        for em in emitters {
            if !em.autoplay {
                continue;
            }
            let occl_mul = occl_gains
                .and_then(|m| m.get(&em.id).copied())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let mix = spatial_mix_with_radius(
                listener_eye,
                listener_forward,
                listener_up,
                em.center,
                em.radius,
                em.volume * occl_mul,
            );
            if !self.active_emitters.contains_key(&em.id) {
                let Some(clip) = self.wav_clips.get(&em.audio_asset) else {
                    continue;
                };
                let mut sound = clip.clone();
                if em.looped {
                    sound = sound.loop_region(Region::default());
                }
                if self.muted {
                    sound = sound.volume(Decibels::SILENCE);
                } else if let Some((pan, gain)) = mix {
                    let db = if gain <= 1e-4 {
                        Decibels::SILENCE
                    } else {
                        Decibels(20.0 * gain.log10())
                    };
                    sound = sound.panning(Panning(pan)).volume(db);
                } else {
                    sound = sound.volume(Decibels::SILENCE);
                }
                let result = match em.bus {
                    AudioBus3D::Sfx => self.sfx_track.play(sound),
                    AudioBus3D::AmbientMusic => self.ambient_track.play(sound),
                };
                if let Ok(handle) = result {
                    self.active_emitters.insert(em.id, handle);
                }
            } else if let Some(handle) = self.active_emitters.get_mut(&em.id) {
                if self.muted {
                    handle.set_volume(Decibels::SILENCE, Tween::default());
                } else if let Some((pan, gain)) = mix {
                    let db = if gain <= 1e-4 {
                        Decibels::SILENCE
                    } else {
                        Decibels(20.0 * gain.log10())
                    };
                    handle.set_panning(Panning(pan), Tween::default());
                    handle.set_volume(db, Tween::default());
                } else {
                    handle.set_volume(Decibels::SILENCE, Tween::default());
                }
            }
        }
    }

    /// Master volume as a linear multiplier `0.0..=1.0`, applied on the main
    /// track as decibels so the authored cue balance is preserved. `0.0` is
    /// full silence; values outside the range are refused (they are a
    /// settings bug, not a runtime condition). Mute stays a separate switch.
    pub fn set_volume(&mut self, volume: f32) -> Result<(), String>
    where
        B::Error: std::fmt::Debug,
    {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(format!("volume must be finite in 0..=1, got {volume}"));
        }
        let decibels = if volume <= 0.0 {
            Decibels::SILENCE
        } else {
            Decibels(20.0 * volume.log10())
        };
        self.manager
            .main_track()
            .set_volume(decibels, Tween::default());
        Ok(())
    }

    /// Plays one short generated tone. Muted playback succeeds without touching the device.
    /// Returns `true` when queued into the mixer, `false` when muted.
    pub fn play(&mut self, cue: Cue) -> Result<bool, String> {
        if self.muted {
            return Ok(false);
        }
        let sound = self.sound_for(cue);
        self.manager
            .play(sound)
            .map(|_| true)
            .map_err(|_| "audio playback failed".to_owned())
    }

    fn sound_for(&self, cue: Cue) -> StaticSoundData {
        match cue {
            Cue::Goal => self.goal.clone(),
            Cue::Won => self.won.clone(),
            Cue::Lost => self.lost.clone(),
            Cue::Step => self.step.clone(),
            Cue::Jump => self.jump.clone(),
            Cue::Impact => self.impact.clone(),
        }
    }

    /// Plays a 3D spatialized cue with stereo panning and distance attenuation relative to the listener pose.
    /// Returns `Ok(false)` when muted or beyond `MAX_AUDIBLE_DISTANCE`.
    pub fn play_at_3d(
        &mut self,
        cue: Cue,
        listener_eye: [f32; 3],
        listener_forward: [f32; 3],
        listener_up: [f32; 3],
        emitter_pos: [f32; 3],
    ) -> Result<bool, String> {
        self.play_at_3d_scaled(
            cue,
            listener_eye,
            listener_forward,
            listener_up,
            emitter_pos,
            1.0,
        )
    }

    /// Plays a 3D spatialized cue scaled by `gain_scale` (clamped to `0.0..=1.0`, e.g. from physical impact speed).
    pub fn play_at_3d_scaled(
        &mut self,
        cue: Cue,
        listener_eye: [f32; 3],
        listener_forward: [f32; 3],
        listener_up: [f32; 3],
        emitter_pos: [f32; 3],
        gain_scale: f32,
    ) -> Result<bool, String> {
        if self.muted {
            return Ok(false);
        }
        let scale = if gain_scale.is_finite() {
            gain_scale.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if scale <= 1e-4 {
            return Ok(false);
        }
        let Some((pan, gain)) =
            spatial_mix(listener_eye, listener_forward, listener_up, emitter_pos)
        else {
            return Ok(false);
        };
        let eff_gain = (gain * scale).max(1e-4);
        let db = Decibels(20.0 * eff_gain.log10());
        let sound = self.sound_for(cue).panning(Panning(pan)).volume(db);
        self.sfx_track
            .play(sound)
            .map(|_| true)
            .map_err(|_| "3d audio playback failed".to_owned())
    }
}

/// Drains queued runtime [`luxury_runtime::SoundEvent3D`] requests and dispatches them to `audio`
/// using a caller-owned reusable `scratch` buffer (zero steady-state allocations).
///
/// Safe no-op when `audio` is `None` (`--no-audio`) or `listener` is unavailable; logs warnings
/// for `Uuid::nil()` or playback errors without panicking or interrupting the frame.
pub fn drain_session_sound_events<B: Backend>(
    session: &mut luxury_runtime::play3d::PlaySession3D,
    audio: Option<&mut AudioEngine<B>>,
    listener: Option<([f32; 3], [f32; 3], [f32; 3])>,
    scratch: &mut Vec<luxury_runtime::SoundEvent3D>,
) -> usize {
    session.drain_sound_events(scratch);
    let (Some(audio), Some((eye, fwd, up))) = (audio, listener) else {
        return 0;
    };
    let mut played = 0usize;
    for ev in scratch.iter() {
        if ev.asset_id.is_nil() {
            eprintln!("event=audio_warn reason=empty_sound_asset_id");
            continue;
        }
        let scale = ev.gain.clamp(0.0, 1.0);
        match audio.play_at_3d_scaled(Cue::Impact, eye, fwd, up, ev.position, scale) {
            Ok(true) => played += 1,
            Ok(false) => {}
            Err(error) => eprintln!("event=audio_error asset={} error={error}", ev.asset_id),
        }
    }
    played
}

#[cfg(test)]
mod tests {
    use super::*;
    use kira::backend::mock::{MockBackend, MockBackendSettings};

    #[test]
    fn generated_cues_are_short_finite_and_non_empty() {
        for cue in [
            Cue::Goal,
            Cue::Won,
            Cue::Lost,
            Cue::Step,
            Cue::Jump,
            Cue::Impact,
        ] {
            let sound = sample_for(cue);
            assert_eq!(sound.sample_rate, SAMPLE_RATE);
            assert!(sound.num_frames() > 0);
            assert!(sound.duration().as_secs_f32() <= 0.3);
            assert!(
                sound
                    .frames
                    .iter()
                    .all(|frame| frame.left.is_finite() && frame.right.is_finite())
            );
        }
        let goal = sample_for(Cue::Goal);
        let lost = sample_for(Cue::Lost);
        assert!(goal.num_frames() < lost.num_frames());
    }

    #[test]
    fn mock_backend_plays_and_mute_skips_mixer_output() {
        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: SAMPLE_RATE,
            },
            ..Default::default()
        };
        let mut audio = AudioEngine::with_settings(settings).expect("mock audio manager");
        assert!(audio.toggle_muted());

        // Muted playback skips queuing a sound into the mixer.
        assert_eq!(audio.play(Cue::Goal), Ok(false));
        audio.manager.backend_mut().on_start_processing();
        audio.manager.backend_mut().process();

        assert!(!audio.toggle_muted());
        assert_eq!(audio.play(Cue::Won), Ok(true));
        audio.manager.backend_mut().on_start_processing();
        audio.manager.backend_mut().process();
    }

    /// Master volume: every valid linear value maps onto the main track
    /// without error (including the silent extremes), and the mixer still
    /// runs. Invalid values are refused before touching the track.
    #[test]
    fn master_volume_applies_to_the_main_track_and_refuses_invalid_values() {
        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: SAMPLE_RATE,
            },
            ..Default::default()
        };
        let mut audio = AudioEngine::with_settings(settings).expect("mock audio manager");
        for volume in [0.0, 0.001, 0.25, 0.5, 1.0] {
            assert_eq!(audio.set_volume(volume), Ok(()), "volume {volume}");
        }
        for invalid in [-0.1, 1.5, f32::NAN, f32::INFINITY] {
            assert!(audio.set_volume(invalid).is_err(), "{invalid}");
        }
        // The track is still usable after a refused value.
        assert_eq!(audio.set_volume(0.5), Ok(()));
        assert_eq!(audio.play(Cue::Goal), Ok(true));
        audio.manager.backend_mut().on_start_processing();
        audio.manager.backend_mut().process();
    }

    #[test]
    fn spatial_mix_pans_left_right_and_attenuates_over_distance() {
        let eye = [0.0, 2.0, 5.0];
        let fwd = [0.0, 0.0, -1.0];
        let up = [0.0, 1.0, 0.0];

        let (pan_left, gain_left) = spatial_mix(eye, fwd, up, [-4.0, 2.0, 5.0]).unwrap();
        let (pan_right, gain_right) = spatial_mix(eye, fwd, up, [4.0, 2.0, 5.0]).unwrap();
        let (pan_far, gain_far) = spatial_mix(eye, fwd, up, [0.0, 2.0, -25.0]).unwrap();

        assert!(pan_left < -0.9, "left emitter should pan left: {pan_left}");
        assert!(
            pan_right > 0.9,
            "right emitter should pan right: {pan_right}"
        );
        assert!(pan_far.abs() < 0.01);
        assert!((gain_left - gain_right).abs() < 1e-4);
        assert!(gain_far < gain_left);
        assert!(spatial_mix(eye, fwd, up, [0.0, 2.0, -90.0]).is_none());

        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: SAMPLE_RATE,
            },
            ..Default::default()
        };
        let mut audio = AudioEngine::with_settings(settings).expect("mock audio manager");
        assert_eq!(
            audio.play_at_3d(Cue::Step, eye, fwd, up, [-2.0, 2.0, 3.0]),
            Ok(true)
        );
        assert_eq!(
            audio.play_at_3d(Cue::Jump, eye, fwd, up, [2.0, 2.0, 3.0]),
            Ok(true)
        );
        assert_eq!(
            audio.play_at_3d(Cue::Goal, eye, fwd, up, [0.0, 0.0, 200.0]),
            Ok(false)
        );
        audio.manager.backend_mut().on_start_processing();
        audio.manager.backend_mut().process();
    }

    #[test]
    fn wav_emitters_and_bus_volumes_mix_on_mock_backend() {
        let wav_id = Uuid::from_u128(4242);
        let asset = AudioAsset {
            id: wav_id,
            path: "assets/hum.wav".into(),
            wav: luxury_scene::WavAsset {
                sample_rate: SAMPLE_RATE,
                channels: 2,
                frames: vec![[0.25, -0.25]; 256],
            },
        };
        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: SAMPLE_RATE,
            },
            ..Default::default()
        };
        let mut audio = AudioEngine::with_settings(settings).expect("mock audio manager");
        audio.register_wav_assets(&[asset]);
        assert_eq!(audio.set_bus_volume(AudioBus3D::Sfx, 0.8), Ok(()));
        assert_eq!(audio.set_bus_volume(AudioBus3D::AmbientMusic, 0.4), Ok(()));
        assert!(audio.set_bus_volume(AudioBus3D::Sfx, 2.0).is_err());

        let emitter = AudioEmitter3DDocument {
            id: Uuid::from_u128(99),
            name: "ReactorHum".into(),
            audio_asset: wav_id,
            center: [2.0, 1.0, 0.0],
            radius: 15.0,
            volume: 0.9,
            bus: AudioBus3D::AmbientMusic,
            looped: true,
            autoplay: true,
        };
        audio.sync_emitters_3d(
            std::slice::from_ref(&emitter),
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
        );
        assert_eq!(audio.active_emitters.len(), 1);
        audio.sync_emitters_3d(
            std::slice::from_ref(&emitter),
            [50.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
        );
        audio.manager.backend_mut().on_start_processing();
        audio.manager.backend_mut().process();
    }

    #[test]
    fn drain_session_sound_events_plays_and_handles_no_audio_and_nil_asset() {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/polygon3d-project");
        let loaded = luxury_scene::load_project(&project).unwrap();
        let mut session =
            luxury_runtime::play3d::PlaySession3D::new(loaded.scene.scene3d.as_ref().unwrap())
                .unwrap();
        let mut scratch = Vec::with_capacity(8);

        // --no-audio drains safely without panicking.
        session.play_sound_at([1.0, 1.0, 0.0], Uuid::from_u128(55), 0.8, 1.0);
        let played_none = drain_session_sound_events::<MockBackend>(
            &mut session,
            None,
            Some(([0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0])),
            &mut scratch,
        );
        assert_eq!(played_none, 0);
        assert_eq!(scratch.len(), 1);

        // Valid asset plays through MockBackend; Uuid::nil() is skipped safely.
        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: SAMPLE_RATE,
            },
            ..Default::default()
        };
        let mut audio = AudioEngine::with_settings(settings).unwrap();
        session.play_sound_at([0.0, 1.0, -2.0], Uuid::nil(), 0.8, 1.0);
        session.play_sound_at([2.0, 1.0, -2.0], Uuid::from_u128(77), 0.75, 1.0);
        let played = drain_session_sound_events(
            &mut session,
            Some(&mut audio),
            Some(([0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0])),
            &mut scratch,
        );
        assert_eq!(played, 1);
    }
}

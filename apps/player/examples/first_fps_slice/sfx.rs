//! Procedural mono 16-bit PCM `.wav` sound player for `first_fps_slice`.
//!
//! Loads the bundled short `.wav` effects from `examples/first_fps_slice/assets/sfx/`
//! via `luxury_scene::load_wav`, plays them spatially through `kira` (`cpal`) with
//! stereo panning and distance attenuation, and degrades cleanly to silence under
//! `--no-audio` or when no audio output device exists.

use kira::{
    AudioManager, AudioManagerSettings, Decibels, Frame, Panning, Tween,
    backend::cpal::CpalBackend,
    sound::static_sound::{StaticSoundData, StaticSoundSettings},
    track::{TrackBuilder, TrackHandle},
};
use luxury_runtime::{SoundEvent3D, Vec3};
use luxury_scene::{Uuid, load_wav};
use std::{collections::HashMap, path::Path};

pub const SFX_SHOT_ID: Uuid = Uuid::from_u128(0xF200_0001);
pub const SFX_HIT_ID: Uuid = Uuid::from_u128(0xF200_0002);
pub const SFX_HURT_ID: Uuid = Uuid::from_u128(0xF200_0003);
pub const SFX_HEAL_ID: Uuid = Uuid::from_u128(0xF200_0004);
pub const SFX_RELOAD_ID: Uuid = Uuid::from_u128(0xF200_0005);
pub const SFX_STEP_ID: Uuid = Uuid::from_u128(0xF200_0006);
pub const SFX_DEATH_ID: Uuid = Uuid::from_u128(0xF200_0007);
pub const SFX_WAVE_ID: Uuid = Uuid::from_u128(0xF200_0008);

const MAX_AUDIBLE_DISTANCE: f32 = 42.0;

pub struct FpsAudio {
    _manager: AudioManager<CpalBackend>,
    sfx_track: TrackHandle,
    clips: HashMap<Uuid, StaticSoundData>,
}

impl FpsAudio {
    /// Opens the default audio device and loads the 6 bundled procedural `.wav` clips.
    /// Returns `None` gracefully on `--no-audio` or machines without an audio device.
    pub fn try_init(disabled: bool) -> Option<Self> {
        if disabled {
            return None;
        }
        let mut manager = AudioManager::<CpalBackend>::new(AudioManagerSettings::default()).ok()?;
        let mut sfx_track = manager.add_sub_track(TrackBuilder::new()).ok()?;
        sfx_track.set_volume(Decibels(-2.0), Tween::default());

        let sfx_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("first_fps_slice")
            .join("assets")
            .join("sfx");
        let mut clips = HashMap::with_capacity(8);
        for (id, file_name) in [
            (SFX_SHOT_ID, "shot.wav"),
            (SFX_HIT_ID, "hit.wav"),
            (SFX_STEP_ID, "footstep.wav"),
            (SFX_DEATH_ID, "death.wav"),
            (SFX_HEAL_ID, "heal.wav"),
            (SFX_WAVE_ID, "wave.wav"),
        ] {
            let path = sfx_dir.join(file_name);
            if let Ok(wav) = load_wav(&path) {
                let frames: Vec<Frame> =
                    wav.frames.iter().map(|&[l, r]| Frame::new(l, r)).collect();
                let data = StaticSoundData {
                    sample_rate: wav.sample_rate,
                    frames: frames.into(),
                    settings: StaticSoundSettings::default(),
                    slice: None,
                };
                clips.insert(id, data);
            } else {
                eprintln!("event=fps_sfx_missing file={file_name}");
            }
        }
        // Reuse crisp clips for hurt and reload with shifted pitch via playback rate.
        if let Some(hit) = clips.get(&SFX_HIT_ID).cloned() {
            clips.insert(SFX_HURT_ID, hit.playback_rate(0.55));
        }
        if let Some(step) = clips.get(&SFX_STEP_ID).cloned() {
            clips.insert(SFX_RELOAD_ID, step.playback_rate(1.65));
        }

        Some(Self {
            _manager: manager,
            sfx_track,
            clips,
        })
    }

    /// Plays a batch of queued 3D sound events with stereo panning & distance falloff.
    pub fn play_events(
        &mut self,
        events: &[SoundEvent3D],
        listener_eye: Vec3,
        listener_forward: Vec3,
        listener_up: Vec3,
    ) {
        if events.is_empty() {
            return;
        }
        let fwd = listener_forward.try_normalize().unwrap_or(Vec3::NEG_Z);
        let right = fwd.cross(listener_up).try_normalize().unwrap_or(Vec3::X);
        for ev in events {
            let Some(base_clip) = self.clips.get(&ev.asset_id) else {
                continue;
            };
            let pos = Vec3::from_array(ev.position);
            if !pos.is_finite() || !listener_eye.is_finite() {
                continue;
            }
            let delta = pos - listener_eye;
            let dist = delta.length();
            if !dist.is_finite() || dist > MAX_AUDIBLE_DISTANCE {
                continue;
            }
            let pan = if dist < 1e-4 {
                0.0
            } else {
                (delta / dist).dot(right).clamp(-1.0, 1.0)
            };
            let atten = (1.0 / (1.0 + 0.07 * dist + 0.012 * dist * dist)).clamp(0.03, 1.0);
            let gain = (atten * ev.gain.clamp(0.0, 1.2)).clamp(1e-4, 1.5);
            let db = Decibels(20.0 * gain.log10());
            let rate = if ev.pitch.is_finite() {
                f64::from(ev.pitch.clamp(0.5, 2.0))
            } else {
                1.0
            };
            let sound = base_clip
                .clone()
                .playback_rate(rate)
                .panning(Panning(pan))
                .volume(db);
            let _ = self.sfx_track.play(sound);
        }
    }
}

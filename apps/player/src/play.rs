//! CPU tick session for the native player. Owns fixed-step time and maps runtime sprites to
//! renderer texture slots; GPU presentation remains the renderer's responsibility.
use luxury_render::{SpriteCamera, SpriteQuad};
use luxury_runtime::{GameHud, GameStatus, MoveInput, RuntimeError, RuntimeRunner};
use luxury_scene::{TextureCatalog, TexturePixels};
use std::{collections::BTreeMap, error::Error, time::Duration};

pub const STEP: Duration = Duration::from_millis(10);
pub const MAX_FRAME: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayHud {
    pub game: GameHud,
    /// Fixed-step run time derived from ticks; frozen while paused or terminal.
    pub elapsed: Duration,
    pub paused: bool,
}

pub struct PlaySession {
    runner: RuntimeRunner,
    texture_slots: BTreeMap<luxury_scene::Uuid, usize>,
    /// Catalog pixels in slot order so a host uploads the exact table the slot
    /// mapping refers to (the windowed binary and headless tests alike).
    textures: Vec<TexturePixels>,
    paused: bool,
}

pub struct PlayFrame {
    pub camera: SpriteCamera,
    pub quads: Vec<SpriteQuad>,
    pub steps: u32,
    pub dropped: Duration,
    pub hud: PlayHud,
}

impl PlaySession {
    pub fn new(runner: RuntimeRunner, catalog: &TextureCatalog) -> Result<Self, Box<dyn Error>> {
        let texture_slots = runner
            .world()
            .sprite_instances()?
            .into_iter()
            .map(|instance| {
                let slot = catalog
                    .index(instance.texture_id)
                    .ok_or("Runtime sprite texture is missing from the presentation catalog")?;
                Ok((instance.texture_id, slot))
            })
            .collect::<Result<_, Box<dyn Error>>>()?;
        Ok(Self {
            runner,
            texture_slots,
            textures: catalog
                .textures
                .iter()
                .map(|texture| TexturePixels {
                    width: texture.width,
                    height: texture.height,
                    rgba: texture.rgba.clone(),
                })
                .collect(),
            paused: false,
        })
    }

    /// Decoded textures in slot order: a frame quad's `texture_index` refers
    /// into this table.
    pub fn texture_table(&self) -> &[TexturePixels] {
        &self.textures
    }

    pub fn set_input(&mut self, input: MoveInput) {
        self.runner.world_mut().set_move_input(input);
    }

    /// Returns `true` when pause state changed. Pausing clears movement input immediately.
    pub fn set_paused(&mut self, paused: bool) -> bool {
        if self.paused == paused {
            return false;
        }
        self.paused = paused;
        if paused {
            self.runner.world_mut().set_move_input(MoveInput::ZERO);
        }
        self.runner.reset_clock();
        true
    }

    pub fn toggle_pause(&mut self) -> bool {
        self.set_paused(!self.paused)
    }

    /// Restarts the run, leaves pause and discards accumulated frame time.
    pub fn restart(&mut self) -> Result<PlayHud, RuntimeError> {
        self.runner.restart_game()?;
        self.paused = false;
        Ok(self.hud())
    }

    pub fn hud(&self) -> PlayHud {
        let game = self.runner.world().hud();
        let ticks = u32::try_from(game.tick).unwrap_or(u32::MAX);
        let elapsed = STEP.checked_mul(ticks).unwrap_or(Duration::MAX);
        PlayHud {
            game,
            elapsed,
            paused: self.paused,
        }
    }

    /// Advances wall time by at most the runner's configured frame cap. Paused and terminal runs
    /// consume no ticks and discard accumulated frame time so resuming cannot catch up.
    pub fn advance(&mut self, elapsed: Duration) -> Result<PlayFrame, RuntimeError> {
        if self.paused || self.runner.world().game_status() != GameStatus::Playing {
            self.runner.reset_clock();
            let mut frame = self.frame()?;
            frame.steps = 0;
            frame.dropped = Duration::ZERO;
            return Ok(frame);
        }
        let plan = self.runner.advance(elapsed)?;
        let mut frame = self.frame()?;
        frame.steps = plan.steps;
        frame.dropped = plan.dropped;
        Ok(frame)
    }

    pub fn frame(&self) -> Result<PlayFrame, RuntimeError> {
        let camera = self
            .runner
            .world()
            .camera_view()?
            .map(|view| SpriteCamera {
                center: view.center,
                vertical_span: view.vertical_span,
            })
            .unwrap_or_default();
        let quads = self
            .runner
            .world()
            .sprite_instances()?
            .into_iter()
            .map(|instance| {
                let texture_index = self
                    .texture_slots
                    .get(&instance.texture_id)
                    .copied()
                    .ok_or(RuntimeError::InternalInvariant)?;
                Ok(SpriteQuad {
                    texture_index,
                    corners: instance.corners,
                    tint: instance.tint,
                })
            })
            .collect::<Result<Vec<_>, RuntimeError>>()?;
        Ok(PlayFrame {
            camera,
            quads,
            steps: 0,
            dropped: Duration::ZERO,
            hud: self.hud(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    fn session(root: &str) -> PlaySession {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(root);
        let project = luxury_scene::load_project(&root).expect("sample project");
        let runtime = luxury_runtime::RuntimeWorld::from_project(&project).expect("runtime");
        let catalog = luxury_scene::texture_catalog(&project, &root).expect("catalog");
        let runner = RuntimeRunner::new(
            runtime,
            STEP,
            MAX_FRAME,
            NonZeroU32::new(8).expect("nonzero test steps"),
        )
        .expect("runner");
        PlaySession::new(runner, &catalog).expect("session")
    }

    #[test]
    fn session_ticks_input_moves_quads_and_authored_camera() {
        let mut session = session("../../samples/sprite-project");
        let before = session.frame().expect("initial frame");
        assert_eq!(before.quads.len(), 1);
        session.set_input(MoveInput::from_digital(false, true, false, false));
        let mut ticks = 0u32;
        for _ in 0..100 {
            let frame = session.advance(STEP).expect("tick");
            ticks += frame.steps;
            assert_eq!(frame.dropped, Duration::ZERO);
        }
        assert_eq!(ticks, 100);
        let after = session.frame().expect("final frame");
        assert_eq!(after.quads.len(), 1);
        let dx = after.quads[0].corners[0][0] - before.quads[0].corners[0][0];
        assert!((dx - 3.0).abs() < 1e-2, "unexpected sprite dx {dx}");
        assert!((after.camera.center[0] - before.camera.center[0] - 3.0).abs() < 1e-2);
        assert_eq!(after.camera.vertical_span, before.camera.vertical_span);
        assert_eq!(after.hud.game.status, GameStatus::Playing);
        assert_eq!(after.hud.elapsed, Duration::from_secs(1));
        assert!(!after.hud.paused);
    }

    #[test]
    fn pause_freezes_ticks_and_restart_restores_the_collect_run() {
        let mut session = session("../../samples/collect-project");
        let start = session.frame().expect("start frame").quads[0].corners[0][0];
        session.set_input(MoveInput::from_digital(false, true, false, false));
        let mut frame = session.advance(STEP).expect("first tick");
        for _ in 0..200 {
            if frame.hud.game.status == GameStatus::Won {
                break;
            }
            frame = session.advance(STEP).expect("tick");
        }
        assert_eq!(frame.hud.game.status, GameStatus::Won);
        assert_eq!(frame.hud.game.goals_collected, 2);
        assert_eq!(frame.hud.game.goals_remaining, 0);
        let won_tick = frame.hud.game.tick;
        assert_eq!(frame.hud.elapsed, STEP * won_tick as u32);

        let frozen = session.advance(MAX_FRAME).expect("terminal frame");
        assert_eq!(frozen.steps, 0);
        assert_eq!(frozen.hud.game.tick, won_tick);
        assert_eq!(frozen.quads[0].corners, frame.quads[0].corners);

        let restarted = session.restart().expect("restart");
        assert_eq!(restarted.game.status, GameStatus::Playing);
        assert_eq!(
            (restarted.game.goals_collected, restarted.game.tick),
            (0, 0)
        );
        assert_eq!(restarted.elapsed, Duration::ZERO);
        assert!(!restarted.paused);
        let reset_x = session.frame().expect("restart frame").quads[0].corners[0][0];
        assert!((reset_x - start).abs() < 1e-6);

        assert!(session.set_paused(true));
        assert!(!session.set_paused(true));
        session.set_input(MoveInput::from_digital(false, true, false, false));
        let paused = session.advance(MAX_FRAME).expect("paused frame");
        assert_eq!(paused.steps, 0);
        assert!(paused.hud.paused);
        assert_eq!(paused.hud.game.tick, 0);
        assert_eq!(paused.quads[0].corners[0][0], reset_x);

        assert!(session.set_paused(false));
        let resumed = session.advance(STEP).expect("resumed frame");
        assert_eq!(resumed.steps, 1);
        assert_eq!(resumed.hud.game.tick, 1);
        assert_eq!(resumed.hud.elapsed, STEP);
    }
}

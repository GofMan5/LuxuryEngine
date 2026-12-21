//! Explicit opt-in: the real 2D game, driven by the player's own `PlaySession`
//! and HUD code on the standalone sample project and rendered frame by frame
//! on the real GPU without a window. This is the M3 evidence that the
//! playable loop — move, collect, camera follow, pause, win, restart — and
//! the HUD reach pixels, not just the CPU harness.
use luxury_player::{
    hud,
    play::{MAX_FRAME, PlaySession, STEP},
};
use luxury_render::{
    Backends, FrameRequest, FrameSize, OverlayScene, SpriteScene, SpriteTexture, render_to_buffer,
};
use luxury_runtime::{GameStatus, MoveInput, RuntimeRunner};
use std::{path::Path, time::Duration};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 288;

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// Counts pixels that differ from the clear colour by more than a tolerance.
fn lit(pixels: &[u8]) -> usize {
    (0..WIDTH * HEIGHT)
        .filter(|&i| {
            let p = pixel(pixels, (i % WIDTH) as usize, (i / WIDTH) as usize);
            p[0] > 8 || p[1] > 8 || p[2] > 8
        })
        .count()
}

struct Game {
    play: PlaySession,
    size: FrameSize,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Game {
    /// The exact player session (`PlaySession::new`) on the standalone
    /// sample project, minus the window.
    fn new(root: &Path, device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let project = luxury_scene::load_project(root).unwrap();
        let runtime = luxury_runtime::RuntimeWorld::from_project(&project).unwrap();
        let catalog = luxury_scene::texture_catalog(&project, root).unwrap();
        let runner = RuntimeRunner::new(runtime, STEP, MAX_FRAME, 8.try_into().unwrap()).unwrap();
        let play = PlaySession::new(runner, &catalog).unwrap();
        Self {
            play,
            size: FrameSize::new(WIDTH, HEIGHT).unwrap(),
            device,
            queue,
        }
    }

    /// World sprites plus the HUD overlay, through the player's own frame
    /// and HUD code paths; returns the pixels and the HUD quads' count.
    fn render(&self, muted: bool) -> (Vec<u8>, usize) {
        let frame = self.play.frame().unwrap();
        let textures: Vec<SpriteTexture> = self
            .play
            .texture_table()
            .iter()
            .map(|texture| SpriteTexture {
                width: texture.width,
                height: texture.height,
                rgba: texture.rgba.clone(),
            })
            .collect();
        let scene = SpriteScene {
            textures,
            quads: frame.quads,
        };
        let overlay = OverlayScene {
            textures: hud::initial_scene().textures,
            quads: hud::build_quads(&frame.hud, muted, WIDTH, HEIGHT, 1.0),
        };
        let quads = overlay.quads.len();
        let pixels = render_to_buffer(
            &self.device,
            &self.queue,
            FrameRequest::new(&scene, frame.camera, self.size).with_overlay(&overlay),
        )
        .unwrap();
        (pixels, quads)
    }
}

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn game_and_hud_frames_render_pause_and_restart_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("game+hud GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/collect-project");
        let mut game = Game::new(&root, device, queue);

        // Playing frame: world plus the top-left HUD panel and the hint line.
        let (playing, hud_quads) = game.render(false);
        assert!(
            hud_quads >= 3,
            "panel, top line and hint are drawn: {hud_quads}"
        );
        let playing_lit = lit(&playing);
        eprintln!("playing: lit={playing_lit} hud_quads={hud_quads}");
        assert!(playing_lit > 2_000, "world and HUD are visible");

        // Pausing must not change the world pixels except the banner: the HUD
        // grows (a PAUSED banner) while the frame is otherwise frozen.
        game.play.set_paused(true);
        let (paused, paused_quads) = game.render(false);
        assert!(paused_quads > hud_quads, "pause banner adds quads");
        assert!(
            game.play.hud().paused,
            "the HUD reports the paused state that drives the banner"
        );
        assert_eq!(
            game.play.hud().game.tick,
            {
                game.play.advance(Duration::from_millis(50)).unwrap();
                game.play.hud().game.tick
            },
            "paused session consumes no ticks"
        );
        game.play.set_paused(false);

        // Move right until the game is won; the win banner covers the centre.
        game.play.set_input(MoveInput {
            axis: [1.0, 0.0],
            ..MoveInput::ZERO
        });
        let mut frames = 0u32;
        while game.play.hud().game.status == GameStatus::Playing && frames < 400 {
            game.play.advance(Duration::from_millis(16)).unwrap();
            frames += 1;
        }
        let (won, won_quads) = game.render(false);
        eprintln!(
            "won: frames={frames} lit={} hud_quads={won_quads} status={:?}",
            lit(&won),
            game.play.hud().game.status
        );
        assert_eq!(game.play.hud().game.status, GameStatus::Won);
        assert!(won_quads > hud_quads, "win banner adds quads");
        let centre = pixel(&won, WIDTH as usize / 2, HEIGHT as usize / 2);
        assert!(
            centre[0] > 60 || centre[1] > 60 || centre[2] > 60,
            "win banner covers the centre: {centre:?}"
        );
        // Muted changes only the hint line: "MUTED" is one glyph longer than
        // "MUTE", so exactly one more quad, and the frame differs there.
        let (muted_frame, muted_quads) = game.render(true);
        assert_eq!(muted_quads, won_quads + 1, "one extra glyph in the hint");
        assert_ne!(muted_frame, won, "muted hint changes pixels");

        // Restart returns to a playing HUD with no banner.
        game.play.restart().unwrap();
        let (restarted, restarted_quads) = game.render(false);
        assert_eq!(game.play.hud().game.status, GameStatus::Playing);
        assert_eq!(game.play.hud().game.goals_collected, 0);
        assert_eq!(restarted_quads, hud_quads, "no banner after restart");
        eprintln!(
            "restarted: lit={} paused_differs={}",
            lit(&restarted),
            paused != playing
        );
        assert_ne!(restarted, won, "restart changes the frame");
    });
}

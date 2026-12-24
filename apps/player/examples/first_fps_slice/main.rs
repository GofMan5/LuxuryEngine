//! Official playable 3D FPS vertical slice built on `luxury-runtime` + `luxury-render`.
//!
//! Controls:
//! - `WASD` move, `Shift` sprint, `Space` jump
//! - Mouse look (`CursorGrabRequest::Locked`), `LMB` shoot
//! - `R` reload (or restart on Victory / Game Over)
//! - `Esc` toggle pause / unlock cursor
//!
//! Optional flags:
//! - `--smoke` runs 12 rendered frames and exits 0.
//! - `--backend vulkan|dx12` selects GPU backend.
//! - `--no-audio` disables `kira` spatial `.wav` playback.

mod arena;
mod enemies;
mod props;
mod sfx;
#[cfg(test)]
mod tests;
mod waves;

use arena::{FIXED_DT, FpsSlice};
use luxury_render::{Backends, NDC_CAMERA, OverlayScene, Renderer, SurfaceFrame3D};
use luxury_runtime::{CursorGrabRequest, SoundEvent3D, Vec3};
use sfx::FpsAudio;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

const STEP: Duration = Duration::from_millis(16);

struct FpsApp {
    game: FpsSlice,
    audio: Option<FpsAudio>,
    hud_scene: OverlayScene,
    sound_buf: Vec<SoundEvent3D>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    backends: Backends,
    smoke: bool,
    smoke_frames: u32,
    last_frame: Instant,
    accum: f32,
    last_cursor_mode: CursorGrabRequest,
}

impl FpsApp {
    fn sync_cursor_mode(&mut self) {
        if self.last_cursor_mode == self.game.cursor_request {
            return;
        }
        self.last_cursor_mode = self.game.cursor_request;
        let Some(window) = self.window.as_ref() else {
            return;
        };
        match self.game.cursor_request {
            CursorGrabRequest::Free => {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
            CursorGrabRequest::Confined => {
                let _ = window.set_cursor_grab(CursorGrabMode::Confined);
                window.set_cursor_visible(false);
            }
            CursorGrabRequest::Locked => {
                if window.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                    let _ = window.set_cursor_grab(CursorGrabMode::Confined);
                }
                window.set_cursor_visible(false);
            }
        }
    }
}

impl ApplicationHandler for FpsApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(
                "LuxuryEngine | First FPS Slice (WASD + Mouse, LMB Shoot, R Reload, Esc Pause)",
            )
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let Ok(window) = event_loop.create_window(attrs).map(Arc::new) else {
            event_loop.exit();
            return;
        };
        let size = window.inner_size();
        let Ok(mut renderer) = pollster::block_on(Renderer::new(
            Arc::clone(&window),
            size.width,
            size.height,
            self.backends,
        )) else {
            event_loop.exit();
            return;
        };
        renderer.set_quality(FpsSlice::render_quality());
        if !self.smoke {
            self.last_cursor_mode = CursorGrabRequest::Free;
            self.sync_cursor_mode();
        }
        let _ = renderer.set_overlay(&self.hud_scene);
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            const SENS: f32 = 0.0024;
            self.game.look(dx as f32 * SENS, -dy as f32 * SENS);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    let _ = renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event: key_ev, .. } => {
                let pressed = key_ev.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = key_ev.physical_key {
                    match code {
                        KeyCode::KeyW | KeyCode::ArrowUp => {
                            self.game.input.set_pressed("forward", pressed)
                        }
                        KeyCode::KeyS | KeyCode::ArrowDown => {
                            self.game.input.set_pressed("back", pressed)
                        }
                        KeyCode::KeyA | KeyCode::ArrowLeft => {
                            self.game.input.set_pressed("left", pressed)
                        }
                        KeyCode::KeyD | KeyCode::ArrowRight => {
                            self.game.input.set_pressed("right", pressed)
                        }
                        KeyCode::Space => self.game.input.set_pressed("jump", pressed),
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => {
                            self.game.input.set_pressed("sprint", pressed)
                        }
                        KeyCode::KeyR if pressed && !key_ev.repeat => {
                            if self.game.status != luxury_runtime::GameStatus::Playing
                                || self.game.paused
                            {
                                let _ = self.game.restart();
                            } else {
                                self.game.trigger_reload();
                            }
                        }
                        KeyCode::Escape if pressed && !key_ev.repeat => {
                            if self.game.status == luxury_runtime::GameStatus::Playing {
                                self.game.set_paused(!self.game.paused);
                            } else {
                                event_loop.exit();
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                self.game.input.set_pressed("fire", pressed);
                if pressed
                    && !self.game.paused
                    && self.game.status == luxury_runtime::GameStatus::Playing
                {
                    let _ = self.game.fire_weapon();
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now
                    .saturating_duration_since(self.last_frame)
                    .as_secs_f32()
                    .min(0.05);
                self.last_frame = now;
                self.accum += dt;
                while self.accum >= FIXED_DT {
                    let _ = self.game.step(FIXED_DT);
                    self.accum -= FIXED_DT;
                }
                self.game.drain_sounds_into(&mut self.sound_buf);
                if let Some(audio) = self.audio.as_mut() {
                    audio.play_events(
                        &self.sound_buf,
                        self.game.camera.eye,
                        self.game.camera.forward(),
                        Vec3::Y,
                    );
                }
                if !self.smoke {
                    self.sync_cursor_mode();
                }
                let (Some(window), Some(renderer)) = (self.window.as_ref(), self.renderer.as_mut())
                else {
                    return;
                };
                let size = window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                let frame = self.game.build_render_frame(size.width, size.height);
                let hud_quads = self.game.build_hud_quads(size.width, size.height);
                renderer.set_atmosphere(frame.atmosphere);
                let _ = renderer.set_overlay_quads(&hud_quads);
                let presented = renderer
                    .render_3d(
                        [0.14, 0.19, 0.28, 1.0],
                        SurfaceFrame3D {
                            scene: &frame.scene,
                            camera: NDC_CAMERA,
                            meshes: &[],
                            mesh_instances: &frame.mesh_instances,
                            lighting: Some(frame.lighting),
                            overlay: Some(&self.hud_scene),
                            shadow: frame.shadow,
                            shadow_cascade: frame.shadow_cascade,
                            local_lights: &frame.local_lights,
                            particles: &frame.particles,
                            terrain: None,
                            foliage: None,
                            water: None,
                        },
                        || window.pre_present_notify(),
                    )
                    .unwrap_or(false);
                if self.smoke && presented {
                    self.smoke_frames += 1;
                    if self.smoke_frames == 3 {
                        let _ = self.game.fire_weapon();
                    }
                    if self.smoke_frames >= 12 {
                        println!(
                            "event=first_fps_slice_smoke_pass frames={} wave={} enemies={} shots={}",
                            self.smoke_frames,
                            self.game.waves.current_wave,
                            self.game.enemies.living_count(),
                            self.game.shots_fired
                        );
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let next = self.last_frame + STEP;
        event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        if Instant::now() >= next
            && let Some(window) = self.window.as_ref()
        {
            window.request_redraw();
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut smoke = false;
    let mut no_audio = false;
    let mut backends = Backends::VULKAN | Backends::DX12;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => smoke = true,
            "--no-audio" => no_audio = true,
            "--backend" => match args.next().as_deref() {
                Some("vulkan") => backends = Backends::VULKAN,
                Some("dx12") => backends = Backends::DX12,
                other => return Err(format!("unsupported backend: {other:?}").into()),
            },
            other => return Err(format!("unknown arg: {other}").into()),
        }
    }
    let game = FpsSlice::new()?;
    let audio = FpsAudio::try_init(no_audio);
    let hud_scene = FpsSlice::initial_hud_scene();
    let event_loop = EventLoop::new()?;
    let mut app = FpsApp {
        game,
        audio,
        hud_scene,
        sound_buf: Vec::with_capacity(16),
        window: None,
        renderer: None,
        backends,
        smoke,
        smoke_frames: 0,
        last_frame: Instant::now(),
        accum: 0.0,
        last_cursor_mode: CursorGrabRequest::Free,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

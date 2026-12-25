use crate::cli::{Options, status_label};
use crate::{AppResult, FRAME_INTERVAL, SMOKE_TIMEOUT, audio};
use luxury_player::{hud, menu, movement, play, settings, ui_widgets};
use luxury_render::{OverlayScene, Renderer, SpriteCamera, SpriteScene};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{Window, WindowId},
};

pub(crate) struct App {
    pub(crate) options: Options,
    pub(crate) color: [f64; 4],
    sprites: SpriteScene,
    camera: SpriteCamera,
    play: Option<play::PlaySession>,
    pub(crate) play3d: Option<NativePlay3D>,
    pub(crate) keys: movement::MovementKeys,
    pub(crate) menu: menu::MenuState,
    sprites_uploaded: bool,
    overlay_uploaded: bool,
    pub(crate) sim_steps: u64,
    pub(crate) dropped: Duration,
    last_update: Instant,
    pub(crate) last_game_status: Option<luxury_runtime::GameStatus>,
    pub(crate) last_goals: u32,
    pub(crate) last_step_tick: u64,
    pub(crate) audio: Option<audio::Audio>,
    // Player-owned settings outside the project; loaded once, saved on change.
    pub(crate) settings: settings::PlayerSettings,
    settings_path: Option<std::path::PathBuf>,
    // Renderer drops first; it also retains an owned window handle through Surface.
    pub(crate) renderer: Option<Renderer>,
    pub(crate) window: Option<Arc<Window>>,
    pub(crate) failure: Option<String>,
    pub(crate) presented: u32,
    resized: bool,
    zero_size_checked: bool,
    occluded: bool,
    next_frame: Instant,
    smoke_deadline: Option<Instant>,
    bench: crate::bench::BenchRecorder,
    bench_last_present: Option<Instant>,
    orbit_dragging: bool,
    last_cursor: Option<(f64, f64)>,
    pub(crate) frame_tracker: ui_widgets::FrameTracker,
    pub(crate) show_profiler: bool,
    pub(crate) show_debug_bounds: bool,
    pub(crate) profiler: luxury_core::ProfilerTimeline,
    pub(crate) audio2: luxury_runtime::SpatialAudioEngine2,
    pub(crate) net_client: Option<luxury_net::NetClient3D>,
    pub(crate) start_instant: Instant,
}

pub(crate) struct NativePlay3D {
    pub(crate) session: luxury_player::play3d::PlaySession3D,
    pub(crate) story: Option<luxury_player::story::StoryRuntime>,
    pub(crate) rules: Option<luxury_runtime::RulesRuntime>,
    pub(crate) gym: Option<luxury_player::gym::CharacterGymRuntime>,
    pub(crate) models: Arc<Vec<luxury_scene::ModelAsset>>,
    pub(crate) audio: Vec<luxury_scene::AudioAsset>,
    pub(crate) hud_scene: OverlayScene,
    pub(crate) sound_scratch: Vec<luxury_runtime::SoundEvent3D>,
    pub(crate) paused: bool,
    pub(crate) hot_reload: Option<crate::hot_reload::PlayerHotReload>,
}

impl App {
    pub(crate) fn new(
        options: Options,
        color: [f64; 4],
        sprites: SpriteScene,
        camera: SpriteCamera,
        play: Option<play::PlaySession>,
        mut play3d: Option<NativePlay3D>,
    ) -> Self {
        let now = Instant::now();
        // Settings live next to the executable's user profile, never in the
        // project directory: they are player preferences, not scene data. A
        // missing file is the first run; a corrupt file starts defaults and
        // reports the problem without deleting anything.
        let settings_path = std::env::var_os("LUXURY_PLAYER_SETTINGS")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                // Per-user, per-application location; never the project root.
                if let Some(appdata) = std::env::var_os("APPDATA") {
                    return Some(
                        std::path::PathBuf::from(appdata)
                            .join("LuxuryEngine")
                            .join("player.settings.json"),
                    );
                }
                std::env::var_os("HOME").map(|home| {
                    std::path::PathBuf::from(home)
                        .join(".config")
                        .join("luxury-player")
                        .join("settings.json")
                })
            });
        let settings = match &settings_path {
            Some(path) => match settings::PlayerSettings::load(path) {
                Ok(settings) => settings,
                Err(error) => {
                    eprintln!("event=settings_rejected error={error}");
                    settings::PlayerSettings::default()
                }
            },
            None => settings::PlayerSettings::default(),
        };
        if settings_path.is_some() {
            eprintln!(
                "event=settings_loaded muted={} volume={} text_scale={} reduced_motion={}",
                settings.muted, settings.volume, settings.text_scale, settings.reduced_motion
            );
        }
        if let Some(play3d) = play3d.as_mut() {
            play3d.session.set_reduced_motion(settings.reduced_motion);
        }
        let audio = if options.no_audio {
            eprintln!("event=audio_disabled reason=cli");
            None
        } else if play.is_some() || play3d.is_some() {
            match audio::Audio::new() {
                Ok(mut audio) => {
                    if let Some(p3d) = play3d.as_ref() {
                        audio.register_wav_assets(&p3d.audio);
                    }
                    if settings.muted {
                        audio.toggle_muted();
                    }
                    if let Err(error) = audio.set_volume(settings.volume) {
                        eprintln!("event=audio_volume_rejected error={error}");
                    }
                    eprintln!(
                        "event=audio_ready muted={} volume={}",
                        audio.is_muted(),
                        settings.volume
                    );
                    Some(audio)
                }
                Err(error) => {
                    eprintln!("event=audio_unavailable error={error}");
                    None
                }
            }
        } else {
            None
        };
        let net_client = if let Some(addr) = options.connect.as_deref() {
            match luxury_net::NetClient3D::connect(addr, luxury_net::SessionKey::default()) {
                Ok(client) => {
                    eprintln!("event=net_connect addr={addr}");
                    Some(client)
                }
                Err(err) => {
                    eprintln!("event=net_connect_failed addr={addr} error={err}");
                    None
                }
            }
        } else {
            None
        };
        let bench = crate::bench::BenchRecorder::new(options.benchmark_frames);
        let mut app = Self {
            smoke_deadline: options.smoke.then_some(now + SMOKE_TIMEOUT),
            options,
            color,
            sprites,
            camera,
            play,
            play3d,
            keys: movement::MovementKeys::default(),
            menu: menu::MenuState::new(),
            sprites_uploaded: false,
            overlay_uploaded: false,
            sim_steps: 0,
            dropped: Duration::ZERO,
            last_update: now,
            last_game_status: None,
            last_goals: 0,
            last_step_tick: 0,
            audio,
            settings,
            settings_path,
            renderer: None,
            window: None,
            failure: None,
            presented: 0,
            resized: false,
            zero_size_checked: false,
            occluded: false,
            next_frame: now,
            bench,
            bench_last_present: None,
            orbit_dragging: false,
            last_cursor: None,
            frame_tracker: ui_widgets::FrameTracker::default(),
            show_profiler: false,
            show_debug_bounds: false,
            profiler: luxury_core::ProfilerTimeline::default(),
            audio2: luxury_runtime::SpatialAudioEngine2::default(),
            net_client,
            start_instant: now,
        };
        if !app.options.smoke
            && app.options.benchmark_frames.is_none()
            && (app.play.is_some() || app.play3d.is_some())
        {
            app.menu.open_title();
            app.set_session_paused(true);
        }
        app
    }

    /// Saves the settings when a path is known; failures are reported and
    /// never abort play, because the previous file stays intact.
    fn persist_settings(&mut self) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        if let Err(error) = self.settings.save(&path) {
            eprintln!("event=settings_save_failed error={error}");
        } else {
            eprintln!(
                "event=settings_saved muted={} volume={} text_scale={} reduced_motion={}",
                self.settings.muted,
                self.settings.volume,
                self.settings.text_scale,
                self.settings.reduced_motion
            );
        }
    }

    fn sync_audio_from_settings(&mut self) {
        if let Some(audio) = self.audio.as_mut() {
            if audio.is_muted() != self.settings.muted {
                audio.toggle_muted();
            }
            if let Err(error) = audio.set_volume(self.settings.volume) {
                eprintln!("event=audio_volume_rejected error={error}");
            }
            let _ = audio.set_bus_volume(luxury_scene::AudioBus3D::Sfx, 1.0);
            let _ = audio.set_bus_volume(luxury_scene::AudioBus3D::AmbientMusic, 0.85);
        }
        if let Some(play3d) = self.play3d.as_mut() {
            play3d
                .session
                .set_reduced_motion(self.settings.reduced_motion);
        }
    }

    fn set_session_paused(&mut self, paused: bool) {
        if paused {
            self.keys.clear();
            if let Some(play) = self.play3d.as_mut() {
                play.session.reset_frame_input();
                play.paused = true;
            }
            if let Some(play) = self.play.as_mut() {
                play.set_input(movement::MovementKeys::default().input());
                if play.set_paused(true) {
                    let hud = play.hud();
                    eprintln!(
                        "event=game_pause paused=true status={} goals={}/{} tick={}",
                        status_label(hud.game.status),
                        hud.game.goals_collected,
                        hud.game.goals_total,
                        hud.game.tick
                    );
                }
            }
        } else {
            if let Some(play) = self.play3d.as_mut() {
                play.paused = false;
            }
            if let Some(play) = self.play.as_mut()
                && play.set_paused(false)
            {
                let hud = play.hud();
                eprintln!(
                    "event=game_pause paused=false status={} goals={}/{} tick={}",
                    status_label(hud.game.status),
                    hud.game.goals_collected,
                    hud.game.goals_total,
                    hud.game.tick
                );
            }
        }
    }

    fn restart_active_game(&mut self) -> Result<(), String> {
        self.keys.clear();
        if let Some(play) = self.play3d.as_mut() {
            play.session.reset_frame_input();
            if let Some(gym) = play.gym.as_mut() {
                gym.reset(&mut play.session, &play.models)?;
            } else if let Some(story) = play.story.as_mut() {
                play.session
                    .restart_with_hooks(story)
                    .map_err(|e| e.to_string())?;
            } else {
                play.session.restart().map_err(|e| e.to_string())?;
            }
            play.paused = false;
            self.last_game_status = None;
            self.last_goals = 0;
        }
        if let Some(play) = self.play.as_mut() {
            play.set_input(movement::MovementKeys::default().input());
            let hud = play.restart().map_err(|e| e.to_string())?;
            self.last_game_status = Some(hud.game.status);
            self.last_goals = hud.game.goals_collected;
            eprintln!(
                "event=game_restart status={} goals={}/{} tick={} paused={}",
                status_label(hud.game.status),
                hud.game.goals_collected,
                hud.game.goals_total,
                hud.game.tick,
                hud.paused
            );
        }
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: impl std::fmt::Display) {
        let message = error.to_string();
        eprintln!("event=player_error message={message:?}");
        self.failure = Some(message);
        event_loop.exit();
    }

    fn initialize(&mut self, event_loop: &ActiveEventLoop) -> AppResult<()> {
        if self.renderer.is_some() {
            return Ok(());
        }
        let title = if let Some(p3d) = self.play3d.as_ref() {
            if let Some(gym) = p3d.gym.as_ref() {
                format!("LuxuryEngine | {}", gym.title)
            } else if let Some(story) = p3d.story.as_ref() {
                format!("LuxuryEngine | {}", story.title())
            } else {
                "LuxuryEngine | 3D".to_owned()
            }
        } else {
            "LuxuryEngine | 2D sprite presentation".to_owned()
        };
        let window = match &self.window {
            Some(window) => Arc::clone(window),
            None => Arc::new(
                event_loop.create_window(
                    Window::default_attributes()
                        .with_title(title)
                        .with_inner_size(LogicalSize::new(1280.0, 720.0)),
                )?,
            ),
        };
        let size = window.inner_size();
        // Native-only bootstrap: initialization blocks once, not once per frame.
        let mut renderer = pollster::block_on(Renderer::new(
            Arc::clone(&window),
            size.width,
            size.height,
            self.options.backends(),
        ))?;
        renderer.set_msaa(self.options.msaa());
        renderer.set_quality(self.options.quality());
        renderer.set_texture_upload_budget(Some(16 * 1024 * 1024));
        renderer.set_metrics_enabled(self.options.benchmark_frames.is_some());
        let active_msaa = renderer.effective_msaa();
        let active_present_mode = renderer.set_present_mode(self.options.present_mode())?;
        eprintln!(
            "event=present_mode mode={active_present_mode:?} msaa={}x scale_factor={:.2}",
            active_msaa.count(),
            window.scale_factor()
        );
        if !self.sprites.quads.is_empty() {
            renderer.set_sprites(&self.sprites)?;
            self.sprites_uploaded = true;
            eprintln!(
                "event=sprites_uploaded textures={} quads={}",
                self.sprites.textures.len(),
                self.sprites.quads.len()
            );
        }
        if self.play.is_some() {
            renderer.set_overlay(&hud::initial_scene())?;
            self.overlay_uploaded = true;
        }
        renderer.set_sprite_camera(self.camera)?;
        if let Some(mut play) = self.play3d.take() {
            let res = self.warmup_3d_on_ready(&mut renderer, &mut play, size.width, size.height);
            self.play3d = Some(play);
            res?;
        }
        self.renderer = Some(renderer);
        self.window = Some(window);
        self.occluded = false;
        self.keys.clear();
        if let Some(play) = self.play.as_mut() {
            play.set_input(self.keys.input());
        }
        self.last_update = Instant::now();
        self.next_frame = Instant::now();
        eprintln!(
            "event=window_ready width={} height={}",
            size.width, size.height
        );
        Ok(())
    }

    fn draw(&mut self) -> AppResult<()> {
        if self.occluded
            || self.window.as_ref().is_none_or(|window| {
                window.inner_size().width == 0 || window.inner_size().height == 0
            })
        {
            return Ok(());
        }
        let now = Instant::now();
        let elapsed = now
            .saturating_duration_since(self.last_update)
            .min(play::MAX_FRAME);
        self.last_update = now;
        if let Some(play) = self.play.as_mut() {
            let frame = play.advance(elapsed)?;
            self.sim_steps = self.sim_steps.saturating_add(u64::from(frame.steps));
            self.dropped += frame.dropped;
            if self.last_game_status != Some(frame.hud.game.status) {
                self.last_game_status = Some(frame.hud.game.status);
                match frame.hud.game.status {
                    luxury_runtime::GameStatus::Won => {
                        if let Some(audio) = self.audio.as_mut()
                            && let Err(error) = audio.play(audio::Cue::Won)
                        {
                            eprintln!("event=audio_error error={error}");
                        }
                    }
                    luxury_runtime::GameStatus::Lost => {
                        if let Some(audio) = self.audio.as_mut()
                            && let Err(error) = audio.play(audio::Cue::Lost)
                        {
                            eprintln!("event=audio_error error={error}");
                        }
                    }
                    luxury_runtime::GameStatus::Playing => {}
                }
                eprintln!(
                    "event=game_status status={} goals={}/{} tick={} elapsed_ms={} paused={}",
                    status_label(frame.hud.game.status),
                    frame.hud.game.goals_collected,
                    frame.hud.game.goals_total,
                    frame.hud.game.tick,
                    frame.hud.elapsed.as_millis(),
                    frame.hud.paused
                );
            } else if frame.hud.game.goals_collected > self.last_goals
                && let Some(audio) = self.audio.as_mut()
                && let Err(error) = audio.play(audio::Cue::Goal)
            {
                eprintln!("event=audio_error error={error}");
            }
            self.last_goals = frame.hud.game.goals_collected;
            let muted = self.audio.as_ref().is_some_and(audio::Audio::is_muted);
            let window_size = self
                .window
                .as_ref()
                .map(|window| window.inner_size())
                .unwrap_or_default();
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.set_sprite_camera(frame.camera)?;
                if self.sprites_uploaded {
                    renderer.set_sprite_quads(&frame.quads)?;
                }
                if self.overlay_uploaded {
                    let menu_view = self.menu.view(&self.settings);
                    let overlay_quads = hud::build_quads_with_menu(
                        &frame.hud,
                        muted,
                        menu_view.as_ref(),
                        window_size.width,
                        window_size.height,
                        self.settings.text_scale,
                    );
                    renderer.set_overlay_quads(&overlay_quads)?;
                }
            }
        }
        let (presented, bench_cpu_ns, bench_render_ns) = if self.play3d.is_some() {
            self.draw_3d_frame(elapsed)?
        } else {
            let (Some(renderer), Some(window)) = (&mut self.renderer, &self.window) else {
                return Ok(());
            };
            let t_render = Instant::now();
            let ok = renderer.render(self.color, || window.pre_present_notify())?;
            let render_ns = u64::try_from(t_render.elapsed().as_nanos()).unwrap_or(u64::MAX);
            (ok, 0, render_ns)
        };
        let (Some(renderer), Some(window)) = (&mut self.renderer, &self.window) else {
            return Ok(());
        };
        if presented {
            self.presented = self.presented.saturating_add(1);
            if self.options.benchmark_frames.is_some() {
                let now_present = Instant::now();
                if let Some(prev) = self.bench_last_present {
                    let wall_ns = u64::try_from(now_present.duration_since(prev).as_nanos())
                        .unwrap_or(u64::MAX);
                    let metrics = renderer.last_frame_metrics();
                    let gpu = renderer.last_gpu_profile();
                    self.bench.record(
                        self.presented,
                        wall_ns,
                        bench_cpu_ns,
                        bench_render_ns,
                        metrics,
                        Some(gpu),
                    );
                }
                self.bench_last_present = Some(now_present);
            }
        }
        // Exercise the same zero-size guard used by minimize events, without
        // claiming this is a real OS minimize/restore test.
        if self.options.smoke && self.presented >= 2 && !self.zero_size_checked {
            renderer.resize(0, 0)?;
            if renderer.render(self.color, || window.pre_present_notify())? {
                return Err("zero-sized surface unexpectedly presented".into());
            }
            let size = window.inner_size();
            renderer.resize(size.width, size.height)?;
            self.zero_size_checked = true;
            eprintln!("event=smoke_zero_size_guard result=pass");
            if let Some(actual) = window.request_inner_size(PhysicalSize::new(800, 450)) {
                renderer.resize(actual.width, actual.height)?;
            }
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.initialize(event_loop) {
            self.fail(event_loop, error);
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.renderer = None;
        self.sprites_uploaded = false;
        self.overlay_uploaded = false;
        eprintln!("event=surface_suspended");
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.options.smoke && self.presented < 8 {
                    self.fail(event_loop, "smoke interrupted by close");
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.options.smoke
                    && event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                self.fail(event_loop, "smoke interrupted by Escape");
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let menu_event = self.menu.handle_key(
                    &mut self.settings,
                    event.physical_key,
                    &event.logical_key,
                    event.state == ElementState::Pressed,
                    event.repeat,
                    is_synthetic,
                );
                match menu_event {
                    menu::MenuEvent::Consumed => {
                        self.set_session_paused(self.menu.is_open());
                        return;
                    }
                    menu::MenuEvent::Resume => {
                        self.set_session_paused(false);
                        return;
                    }
                    menu::MenuEvent::Restart => {
                        if let Err(error) = self.restart_active_game() {
                            self.fail(event_loop, error);
                        }
                        return;
                    }
                    menu::MenuEvent::ReturnToTitle => {
                        if let Err(error) = self.restart_active_game() {
                            self.fail(event_loop, error);
                        } else {
                            self.set_session_paused(true);
                        }
                        return;
                    }
                    menu::MenuEvent::Quit => {
                        event_loop.exit();
                        return;
                    }
                    menu::MenuEvent::SettingsChanged => {
                        self.sync_audio_from_settings();
                        self.persist_settings();
                        return;
                    }
                    menu::MenuEvent::Ignored => {}
                }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && !is_synthetic
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::F1))
                {
                    self.show_profiler = !self.show_profiler;
                    return;
                }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && !is_synthetic
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::F3))
                {
                    self.show_debug_bounds = !self.show_debug_bounds;
                    return;
                }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && !is_synthetic
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::F6))
                {
                    if let Some(play) = self.play3d.as_mut() {
                        let params = play.session.advance_time_of_day(2.0);
                        eprintln!("event=day_night_step hour={:.1}", params.time_of_day_hours);
                    }
                    return;
                }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && !is_synthetic
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::F9))
                {
                    self.export_profiler_trace();
                    return;
                }
                if self.menu.is_open() {
                    return;
                }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && !is_synthetic
                    && let Some(play) = self.play3d.as_mut()
                    && let Some(gym) = play.gym.as_mut()
                {
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::KeyI) => {
                            gym.toggle_ik();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyT) => {
                            if let Err(err) = gym.toggle_ragdoll(play.session.world_mut()) {
                                eprintln!("event=gym_ragdoll_error error={err}");
                            }
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyG) => {
                            let on = gym.toggle_gizmos();
                            self.show_debug_bounds = on;
                            return;
                        }
                        _ => {}
                    }
                }
                if let Some(control) = movement::control_for_key_with(
                    &self.settings.bindings,
                    event.physical_key,
                    &event.logical_key,
                ) {
                    if event.state != ElementState::Pressed || event.repeat || is_synthetic {
                        return;
                    }
                    match control {
                        movement::ControlAction::Pause => {
                            self.menu.open_pause();
                            self.set_session_paused(true);
                        }
                        movement::ControlAction::Restart => {
                            if let Err(error) = self.restart_active_game() {
                                self.fail(event_loop, error);
                                return;
                            }
                        }
                        movement::ControlAction::Mute => {
                            self.settings.muted = !self.settings.muted;
                            self.sync_audio_from_settings();
                            self.persist_settings();
                            eprintln!("event=audio_mute muted={}", self.settings.muted);
                        }
                    }
                    return;
                }
                if self.play3d.is_some() {
                    let pressed = event.state == ElementState::Pressed;
                    self.keys.record_jump_key_with(
                        &self.settings.bindings,
                        event.physical_key,
                        &event.logical_key,
                        pressed,
                        event.repeat,
                        is_synthetic,
                    );
                    self.keys.record_interact_key(
                        event.physical_key,
                        &event.logical_key,
                        pressed,
                        event.repeat,
                        is_synthetic,
                    );
                }
                if let Some(action) = movement::action_for_key_with(
                    &self.settings.bindings,
                    event.physical_key,
                    &event.logical_key,
                ) {
                    let pressed = event.state == ElementState::Pressed;
                    if self.keys.set(action, pressed)
                        && let Some(play) = self.play.as_mut()
                    {
                        play.set_input(self.keys.input());
                    }
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left | MouseButton::Right,
                state,
                ..
            } => {
                self.orbit_dragging = state == ElementState::Pressed && !self.menu.is_open();
                if !self.orbit_dragging {
                    self.last_cursor = None;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let prev = self.last_cursor.replace((position.x, position.y));
                if self.orbit_dragging
                    && !self.menu.is_open()
                    && let (Some((px, py)), Some(play)) = (prev, self.play3d.as_mut())
                {
                    let dx = (position.x - px) as f32;
                    let dy = (position.y - py) as f32;
                    play.session.orbit_look(-dx * 0.006, -dy * 0.005);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.menu.is_open()
                    && let Some(play) = self.play3d.as_mut()
                {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / 24.0,
                    };
                    play.session.orbit_zoom(-lines * 0.8);
                }
            }
            WindowEvent::Focused(false) => {
                self.orbit_dragging = false;
                self.last_cursor = None;
                self.keys.clear();
                self.menu.clear_transient();
                if let Some(play) = self.play3d.as_mut() {
                    play.session.reset_frame_input();
                }
                if let Some(play) = self.play.as_mut() {
                    play.set_input(self.keys.input());
                }
            }
            WindowEvent::Resized(size) => {
                eprintln!("event=resize width={} height={}", size.width, size.height);
                if let Some(renderer) = &mut self.renderer
                    && let Err(error) = renderer.resize(size.width, size.height)
                {
                    self.fail(event_loop, error);
                    return;
                }
                if self.zero_size_checked && size.width == 800 && size.height == 450 {
                    self.resized = true;
                }
                self.next_frame = Instant::now();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                eprintln!("event=scale_factor value={scale_factor}");
                if let (Some(renderer), Some(window)) = (&mut self.renderer, &self.window) {
                    let size = window.inner_size();
                    if let Err(error) = renderer.resize(size.width, size.height) {
                        self.fail(event_loop, error);
                    }
                }
            }
            WindowEvent::Occluded(occluded) => self.occluded = occluded,
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw() {
                    self.fail(event_loop, error);
                    return;
                }
                self.next_frame = Instant::now() + FRAME_INTERVAL;
                if let Some(target_frames) = self.options.benchmark_frames
                    && self.presented >= target_frames
                {
                    event_loop.exit();
                    return;
                }
                if self.options.smoke
                    && self.presented >= 8
                    && self.resized
                    && self.zero_size_checked
                {
                    eprintln!(
                        "event=smoke_pass frames={} resize=800x450 zero_size_guard=true",
                        self.presented
                    );
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        let now = Instant::now();
        if self.smoke_deadline.is_some_and(|deadline| now >= deadline) {
            self.fail(
                event_loop,
                "GPU smoke deadline exceeded before all checks passed",
            );
            return;
        }
        let active = self.renderer.is_some()
            && !self.occluded
            && self
                .window
                .as_ref()
                .is_some_and(|w| w.inner_size().width > 0 && w.inner_size().height > 0);
        if active {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            if self.options.benchmark_frames.is_some()
                || self.options.present_mode.as_deref() != Some("fifo")
            {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
        }
        let wake = self.smoke_deadline;
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl App {
    pub(crate) fn finish_report(mut self) -> AppResult<()> {
        if let Some(client) = self.net_client.as_mut() {
            client.disconnect();
        }
        if self.options.project.is_some() {
            eprintln!(
                "event=playback_metrics steps={} dropped_ms={:.3}",
                self.sim_steps,
                self.dropped.as_secs_f64() * 1000.0
            );
        }
        if let Some(error) = self.failure {
            return Err(error.into());
        }
        if self.options.smoke && !(self.presented >= 8 && self.resized && self.zero_size_checked) {
            return Err("smoke ended without passing all checks".into());
        }
        if self.options.benchmark_frames.is_some() {
            self.bench.report();
        }
        eprintln!("event=player_exit frames={}", self.presented);
        Ok(())
    }
}

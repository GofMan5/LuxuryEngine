//! 3D frame preparation, audio sync, open-world terrain/water rendering, and profiler span recording.
use crate::app::{App, NativePlay3D};
use crate::cli::status_label;
use crate::{AppResult, audio};
use luxury_core::{ProfileCategory, ProfileSpan};
use luxury_player::{hud, play, ui_widgets};
use luxury_render::Renderer;
use luxury_runtime::{AudioBusKind, SpatialVoiceInput, Vec3};
use std::{collections::HashMap, sync::Arc, time::Instant};

impl App {
    pub(crate) fn warmup_3d_on_ready(
        &self,
        renderer: &mut Renderer,
        play: &mut NativePlay3D,
        width: u32,
        height: u32,
    ) -> AppResult<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let frame = play
            .session
            .frame(&play.models, width as f32 / height as f32)?;
        let snapshot = hud::from_3d(&play.session.world().hud(), play::STEP, play.paused);
        let menu_view = self.menu.view(&self.settings);
        let story_view = play.story.as_ref().map(|s| s.hud_view());
        play.hud_scene.quads = hud::build_quads_with_menu_and_story(
            &snapshot,
            self.settings.muted,
            menu_view.as_ref(),
            story_view.as_ref(),
            width,
            height,
            self.settings.text_scale,
        );
        if !self.menu.is_open()
            && let Some(gym) = play.gym.as_ref()
        {
            hud::push_gym_panel(
                &mut play.hud_scene.quads,
                &gym.hud_view(),
                width,
                height,
                self.settings.text_scale,
            );
        }
        renderer.set_atmosphere(frame.atmosphere.unwrap_or_default());
        renderer.set_sky_time(play.session.world().water_time_secs());
        renderer.warmup_3d(luxury_render::SurfaceFrame3D {
            scene: &frame.boxes,
            camera: luxury_render::NDC_CAMERA,
            meshes: &[],
            mesh_instances: &frame.meshes,
            lighting: Some(frame.lighting),
            overlay: Some(&play.hud_scene),
            shadow: frame.shadow,
            shadow_cascade: frame.shadow_cascade,
            local_lights: &frame.local_lights,
            particles: &frame.particles,
            terrain: frame.terrain.as_ref(),
            foliage: frame.foliage.as_ref(),
            water: frame.water.as_ref(),
        })?;
        Ok(())
    }

    pub(crate) fn draw_3d_frame(
        &mut self,
        elapsed: std::time::Duration,
    ) -> AppResult<(bool, u64, u64)> {
        #[derive(Default)]
        struct PlayerHooks3D {
            impacts: Vec<luxury_runtime::ContactEvent3D>,
        }
        impl luxury_runtime::GameHooks3D for PlayerHooks3D {
            fn on_impact(
                &mut self,
                _world: &mut luxury_runtime::World3D,
                event: luxury_runtime::ContactEvent3D,
            ) {
                if self.impacts.len() < 4 {
                    self.impacts.push(event);
                }
            }
        }

        let Some(play) = self.play3d.as_mut() else {
            return Ok((false, 0, 0));
        };
        let (Some(renderer), Some(window)) = (&mut self.renderer, &self.window) else {
            return Ok((false, 0, 0));
        };
        if let Some(mut hr) = play.hot_reload.take() {
            hr.poll_tick(play, renderer);
            if let Some(updated_rules) = hr.take_pending_rules() {
                let count = updated_rules.rules.len();
                if let Some(rt) = play.rules.as_mut() {
                    rt.swap_document(updated_rules);
                } else {
                    play.rules = Some(luxury_runtime::RulesRuntime::new(updated_rules));
                }
                eprintln!("event=rules_swapped count={count}");
            }
            play.hot_reload = Some(hr);
        }

        let t_cpu = Instant::now();
        let cpu_start_us =
            u64::try_from(self.start_instant.elapsed().as_micros()).unwrap_or(u64::MAX);
        let camera_forward = play
            .session
            .orbit_camera()
            .map(|c| c.view().pose.forward.to_array())
            .or_else(|| {
                play.session
                    .world()
                    .camera_view()
                    .map(|v| v.pose.forward.to_array())
            })
            .unwrap_or([0.0, 0.0, -1.0]);
        let mut hooks = PlayerHooks3D::default();
        let input = if play.paused {
            luxury_runtime::Move3D::default()
        } else if self.options.benchmark_frames.is_some() {
            let phase = self.presented % 120;
            luxury_runtime::Move3D {
                forward: phase < 30,
                right: (30..60).contains(&phase),
                back: (60..90).contains(&phase),
                left: phase >= 90,
                jump: phase == 10,
                ..luxury_runtime::Move3D::default()
            }
        } else {
            self.keys.input_3d_relative(camera_forward)
        };
        let mut story_cue = None;
        if !play.paused {
            let step_dt = if self.options.benchmark_frames.is_some() {
                play::STEP
            } else {
                elapsed
            };
            let plan = if let Some(gym) = play.gym.as_mut() {
                gym.advance(&mut play.session, &play.models, step_dt, input)?
            } else if play.story.is_some() || play.rules.is_some() {
                struct CombinedHooks<'a> {
                    impacts: &'a mut PlayerHooks3D,
                    story: Option<&'a mut luxury_player::story::StoryRuntime>,
                    rules: Option<&'a mut luxury_runtime::RulesRuntime>,
                }
                impl luxury_runtime::GameHooks3D for CombinedHooks<'_> {
                    fn on_trigger(
                        &mut self,
                        world: &mut luxury_runtime::World3D,
                        event: luxury_runtime::TriggerEvent3D,
                    ) {
                        if let Some(s) = self.story.as_deref_mut() {
                            s.on_trigger(world, event);
                        }
                        if let Some(r) = self.rules.as_deref_mut() {
                            r.on_trigger(world, event);
                        }
                    }
                    fn on_impact(
                        &mut self,
                        world: &mut luxury_runtime::World3D,
                        event: luxury_runtime::ContactEvent3D,
                    ) {
                        self.impacts.on_impact(world, event);
                    }
                    fn on_tick(
                        &mut self,
                        world: &mut luxury_runtime::World3D,
                        events: &[luxury_runtime::TriggerEvent3D],
                        dt_secs: f32,
                    ) {
                        if let Some(s) = self.story.as_deref_mut() {
                            s.on_tick(world, events, dt_secs);
                        }
                        if let Some(r) = self.rules.as_deref_mut() {
                            r.on_tick(world, events, dt_secs);
                        }
                    }
                    fn on_restart(&mut self, world: &mut luxury_runtime::World3D) {
                        if let Some(s) = self.story.as_deref_mut() {
                            s.on_restart(world);
                        }
                        if let Some(r) = self.rules.as_deref_mut() {
                            r.on_restart(world);
                        }
                    }
                }
                let mut combined = CombinedHooks {
                    impacts: &mut hooks,
                    story: play.story.as_mut(),
                    rules: play.rules.as_mut(),
                };
                let p = play
                    .session
                    .advance_with_hooks(step_dt, input, &mut combined)?;
                if let Some(s) = play.story.as_mut() {
                    story_cue = s.take_cue();
                }
                p
            } else {
                play.session
                    .advance_with_hooks(step_dt, input, &mut hooks)?
            };
            self.sim_steps = self.sim_steps.saturating_add(u64::from(plan.steps));
            self.dropped += plan.dropped;
        }
        let (fps, avg_ms, max_ms, p1_low_ms) = self.frame_tracker.tick();
        let size = window.inner_size();
        let frame_task = play.session.spawn_frame_with_debug(
            Arc::clone(&play.models),
            size.width as f32 / size.height as f32,
            self.show_debug_bounds,
        )?;
        let snapshot = hud::from_3d(&play.session.world().hud(), play::STEP, play.paused);
        let menu_view = self.menu.view(&self.settings);
        let story_view = play.story.as_ref().map(|s| s.hud_view());
        play.hud_scene.quads = hud::build_quads_with_menu_and_story(
            &snapshot,
            self.settings.muted,
            menu_view.as_ref(),
            story_view.as_ref(),
            size.width,
            size.height,
            self.settings.text_scale,
        );
        if !self.menu.is_open()
            && let Some(gym) = play.gym.as_ref()
        {
            hud::push_gym_panel(
                &mut play.hud_scene.quads,
                &gym.hud_view(),
                size.width,
                size.height,
                self.settings.text_scale,
            );
        }
        let prof_info = self
            .show_profiler
            .then_some((fps, avg_ms, max_ms, p1_low_ms));
        let listener = play.session.world().camera_view().map(|v| {
            (
                v.pose.eye.to_array(),
                v.pose.forward.to_array(),
                v.pose.up.to_array(),
            )
        });
        let emitter = play
            .session
            .world()
            .character_id()
            .and_then(|id| play.session.world().body(id))
            .map(|b| b.aabb.center())
            .unwrap_or([0.0, 0.0, 0.0]);
        let emitters_doc = play.session.world().audio_emitters();
        let audio2_gains = if let Some((eye, fwd, up)) = listener
            && !emitters_doc.is_empty()
        {
            let voices: Vec<SpatialVoiceInput> = emitters_doc
                .iter()
                .map(|em| SpatialVoiceInput {
                    id: em.id,
                    bus: match em.bus {
                        luxury_scene::AudioBus3D::Sfx => AudioBusKind::Sfx,
                        luxury_scene::AudioBus3D::AmbientMusic => AudioBusKind::Ambience,
                    },
                    position: Vec3::from_array(em.center),
                    velocity: Vec3::ZERO,
                    priority: 5,
                    base_gain: em.volume,
                    max_distance: em.radius,
                })
                .collect();
            let right = Vec3::from_array(fwd)
                .cross(Vec3::from_array(up))
                .normalize_or_zero();
            let eval = self.audio2.evaluate_frame(
                play.session.world(),
                Vec3::from_array(eye),
                right,
                Vec3::ZERO,
                &voices,
                snapshot.game.tick,
            );
            Some(
                eval.into_iter()
                    .map(|ev| (ev.id, 1.0 - ev.occlusion_factor * 0.65))
                    .collect::<HashMap<_, _>>(),
            )
        } else {
            None
        };
        if self.last_game_status != Some(snapshot.game.status) {
            self.last_game_status = Some(snapshot.game.status);
            if let (Some(audio), Some((eye, fwd, up))) = (self.audio.as_mut(), listener) {
                let cue = match snapshot.game.status {
                    luxury_runtime::GameStatus::Won => Some(audio::Cue::Won),
                    luxury_runtime::GameStatus::Lost => Some(audio::Cue::Lost),
                    luxury_runtime::GameStatus::Playing => None,
                };
                if let Some(cue) = cue
                    && let Err(error) = audio.play_at_3d(cue, eye, fwd, up, emitter)
                {
                    eprintln!("event=audio_error error={error}");
                }
            }
            eprintln!(
                "event=game3d_status status={} goals={}/{} tick={}",
                status_label(snapshot.game.status),
                snapshot.game.goals_collected,
                snapshot.game.goals_total,
                snapshot.game.tick
            );
        } else if let Some(scue) = story_cue
            && let (Some(audio), Some((eye, fwd, up))) = (self.audio.as_mut(), listener)
        {
            let cue = match scue {
                luxury_player::story::StoryCue::Progress => audio::Cue::Goal,
                luxury_player::story::StoryCue::Locked => audio::Cue::Lost,
                luxury_player::story::StoryCue::Won => audio::Cue::Won,
            };
            if let Err(error) = audio.play_at_3d(cue, eye, fwd, up, emitter) {
                eprintln!("event=audio_error error={error}");
            }
        } else if snapshot.game.goals_collected > self.last_goals
            && let (Some(audio), Some((eye, fwd, up))) = (self.audio.as_mut(), listener)
            && let Err(error) = audio.play_at_3d(audio::Cue::Goal, eye, fwd, up, emitter)
        {
            eprintln!("event=audio_error error={error}");
        }
        self.last_goals = snapshot.game.goals_collected;
        if !play.paused
            && !self.options.smoke
            && self.options.benchmark_frames.is_none()
            && let (Some(audio), Some((eye, fwd, up))) = (self.audio.as_mut(), listener)
        {
            let moving = input.left
                || input.right
                || input.forward
                || input.back
                || input.move_xz_milli != [0, 0];
            let step_cadence = if input.sprint { 15 } else { 22 };
            if input.jump
                && let Err(error) = audio.play_at_3d(audio::Cue::Jump, eye, fwd, up, emitter)
            {
                eprintln!("event=audio_error error={error}");
            } else if moving
                && snapshot.game.tick >= self.last_step_tick.saturating_add(step_cadence)
            {
                self.last_step_tick = snapshot.game.tick;
                if let Err(error) = audio.play_at_3d(audio::Cue::Step, eye, fwd, up, emitter) {
                    eprintln!("event=audio_error error={error}");
                }
            }
            for ev in hooks.impacts.iter().take(3) {
                let scale = (ev.impact_speed / 8.0).clamp(0.25, 1.0);
                if let Err(error) =
                    audio.play_at_3d_scaled(audio::Cue::Impact, eye, fwd, up, ev.point, scale)
                {
                    eprintln!("event=audio_error error={error}");
                }
            }
        }
        if let (Some(audio), Some((eye, fwd, up))) = (self.audio.as_mut(), listener) {
            audio.sync_emitters_3d_occluded(emitters_doc, eye, fwd, up, audio2_gains.as_ref());
        }
        audio::drain_session_sound_events(
            &mut play.session,
            if !self.options.smoke && self.options.benchmark_frames.is_none() {
                self.audio.as_mut()
            } else {
                None
            },
            listener,
            &mut play.sound_scratch,
        );
        let mut frame = frame_task.join()?;
        if let Some(client) = self.net_client.as_mut() {
            let move_xz = if input.move_xz_milli != [0, 0] {
                [
                    f32::from(input.move_xz_milli[0]) / 1000.0,
                    f32::from(input.move_xz_milli[1]) / 1000.0,
                ]
            } else {
                [
                    (if input.right { 1.0 } else { 0.0 }) - (if input.left { 1.0 } else { 0.0 }),
                    (if input.back { 1.0 } else { 0.0 }) - (if input.forward { 1.0 } else { 0.0 }),
                ]
            };
            let yaw_rad = camera_forward[0].atan2(-camera_forward[2]);
            let buttons = u16::from(input.jump);
            if let Err(err) = client.poll_and_send(elapsed.as_secs_f32(), move_xz, yaw_rad, buttons)
            {
                eprintln!("event=net_poll_error error={err}");
            } else {
                let peers = client.remote_peer_boxes();
                if !peers.is_empty() {
                    let vp = frame.lighting.view_projection;
                    let eye = frame.lighting.camera_position;
                    let aspect = (size.width as f32) / (size.height.max(1) as f32);
                    let peer_boxes: Vec<luxury_render::OrientedBox3> = peers
                        .into_iter()
                        .map(|(_, pos, rot)| luxury_render::OrientedBox3 {
                            center: pos,
                            half_extents: [0.35, 0.9, 0.35],
                            rotation_xyzw: rot,
                            tint: [0.18, 0.85, 0.95, 1.0],
                        })
                        .collect();
                    frame
                        .boxes
                        .quads
                        .extend(luxury_render::scene3d_oriented_quads_clipped(
                            &peer_boxes,
                            aspect,
                            |pt| {
                                [
                                    vp[0][0] * pt[0]
                                        + vp[1][0] * pt[1]
                                        + vp[2][0] * pt[2]
                                        + vp[3][0],
                                    vp[0][1] * pt[0]
                                        + vp[1][1] * pt[1]
                                        + vp[2][1] * pt[2]
                                        + vp[3][1],
                                    vp[0][2] * pt[0]
                                        + vp[1][2] * pt[1]
                                        + vp[2][2] * pt[2]
                                        + vp[3][2],
                                    vp[0][3] * pt[0]
                                        + vp[1][3] * pt[1]
                                        + vp[2][3] * pt[2]
                                        + vp[3][3],
                                ]
                            },
                            luxury_render::Backfaces::Cull { eye },
                        ));
                }
            }
        }
        if let Some((fps, avg_ms, max_ms, p1_low_ms)) = prof_info {
            play.hud_scene
                .quads
                .extend(ui_widgets::build_profiler_overlay(
                    &ui_widgets::ProfilerSnapshot {
                        fps,
                        avg_ms,
                        max_ms,
                        p1_low_ms,
                        meshes: frame.meshes.len(),
                        particles: frame.particles.len(),
                        local_lights: frame.local_lights.len(),
                        dropped_ms: u64::try_from(self.dropped.as_millis()).unwrap_or(u64::MAX),
                        debug_bounds: self.show_debug_bounds,
                    },
                    size.width,
                    size.height,
                    self.settings.text_scale,
                ));
        }
        renderer.set_atmosphere(frame.atmosphere.unwrap_or_default());
        renderer.set_sky_time(play.session.world().water_time_secs());
        let cpu_dur = t_cpu.elapsed();
        let cpu_ns = u64::try_from(cpu_dur.as_nanos()).unwrap_or(u64::MAX);
        self.profiler.record_span(ProfileSpan {
            name: "player.cpu_3d".to_owned(),
            category: ProfileCategory::CpuTask,
            thread_id: 1,
            start_us: cpu_start_us,
            duration_us: u64::try_from(cpu_dur.as_micros()).unwrap_or(u64::MAX),
        });

        let t_render = Instant::now();
        let render_start_us =
            u64::try_from(self.start_instant.elapsed().as_micros()).unwrap_or(u64::MAX);
        let ok = renderer.render_3d(
            self.color,
            luxury_render::SurfaceFrame3D {
                scene: &frame.boxes,
                camera: luxury_render::NDC_CAMERA,
                meshes: &[],
                mesh_instances: &frame.meshes,
                lighting: Some(frame.lighting),
                overlay: Some(&play.hud_scene),
                shadow: frame.shadow,
                shadow_cascade: frame.shadow_cascade,
                local_lights: &frame.local_lights,
                particles: &frame.particles,
                terrain: frame.terrain.as_ref(),
                foliage: frame.foliage.as_ref(),
                water: frame.water.as_ref(),
            },
            || window.pre_present_notify(),
        )?;
        let render_dur = t_render.elapsed();
        let render_ns = u64::try_from(render_dur.as_nanos()).unwrap_or(u64::MAX);
        self.profiler.record_span(ProfileSpan {
            name: "player.render_3d".to_owned(),
            category: ProfileCategory::GpuPass,
            thread_id: 1,
            start_us: render_start_us,
            duration_us: u64::try_from(render_dur.as_micros()).unwrap_or(u64::MAX),
        });
        Ok((ok, cpu_ns, render_ns))
    }

    pub(crate) fn export_profiler_trace(&self) {
        let json = self.profiler.export_chrome_trace_json();
        match std::fs::write("luxury_trace.json", json) {
            Ok(()) => {
                eprintln!(
                    "event=trace_exported path=luxury_trace.json spans={}",
                    self.profiler.span_count()
                );
            }
            Err(error) => {
                eprintln!("event=trace_export_error error={error}");
            }
        }
    }
}

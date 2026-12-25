//! Native windowed host for `luxury-editor`.
//!
//! Shares a single `winit` window, `CommandGateway`, and `wgpu` device/surface
//! between GUI editing, 3D raycast picking + axis gizmos, Play mode, and optional
//! `--mcp-stdio` MCP server over one owner lock.

mod frame3d;
mod sprite2d;
#[cfg(not(test))]
mod viewport;
#[cfg_attr(not(test), allow(unused_imports))]
pub use frame3d::{EditorFrame3D, EditorPlayKeys, build_3d_editor_frame};
#[cfg_attr(not(test), allow(unused_imports))]
use sprite2d::extract_2d_quads_and_camera;
#[cfg(not(test))]
use sprite2d::{build_sprite_scene, extract_2d_from_runtime};

#[cfg(not(test))]
use crate::picking3d::{GizmoDrag, GizmoMode};
#[cfg(not(test))]
use crate::project_export::{
    create_empty_3d_project, discover_sibling_player_exe, export_standalone_zip,
};
#[cfg(not(test))]
use crate::viewport_cam::EditorCamera;
use luxury_mcp::McpWriteGrants;
use luxury_render::Backends;
use luxury_runtime::play3d::PlaySession3D;
#[cfg(not(test))]
use luxury_runtime::{RuntimeWorld, World3D, scene3d_meshes};
#[cfg(not(test))]
use luxury_scene::{CommandGateway, TextureCatalog};
use luxury_scene::{LoadedProject, Uuid};
#[cfg(not(test))]
use std::error::Error;
use std::path::PathBuf;

#[cfg(not(test))]
use {
    crate::gpu::EguiOverlayRenderer,
    crate::ui::{UiAction, UiModel},
    egui::{Context, FontDefinitions, TexturesDelta, ViewportId},
    luxury_render::{NDC_CAMERA, Renderer, SpriteCamera, SpriteScene, SurfaceFrame3D},
    luxury_runtime::RuntimeRunner,
    luxury_scene::ProjectOwner,
    std::{
        num::NonZeroU32,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
    winit::{
        application::ApplicationHandler,
        dpi::{LogicalSize, PhysicalSize},
        event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
        keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
        window::{Window, WindowId},
    },
};

#[cfg(not(test))]
const CLEAR_COLOR: [f64; 4] = [0.05, 0.08, 0.14, 1.0];
#[cfg(not(test))]
const STEP: Duration = Duration::from_millis(10);
#[cfg(not(test))]
const MAX_FRAME: Duration = Duration::from_millis(100);
#[cfg(not(test))]
const SMOKE_TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(not(test))]
const SMOKE_TARGET_FRAMES: u32 = 8;

/// Options for launching the native editor window.
#[derive(Debug)]
#[cfg_attr(test, allow(dead_code))]
pub struct EditorOptions {
    pub project: PathBuf,
    pub backends: Backends,
    pub smoke: bool,
    pub mcp_stdio: bool,
    pub mcp_grants: McpWriteGrants,
}

#[cfg(not(test))]
#[derive(Debug, Clone, Copy)]
enum EditorWakeup {
    McpCommit,
    McpEof,
}

pub fn parse_backends(value: Option<&str>) -> Result<Backends, String> {
    match value {
        None | Some("auto") => Ok(Backends::VULKAN | Backends::DX12),
        Some("dx12") => Ok(Backends::DX12),
        Some("vulkan") => Ok(Backends::VULKAN),
        Some(other) => Err(format!("unsupported backend: {other}")),
    }
}

#[cfg(not(test))]
pub fn run_editor(options: EditorOptions) -> Result<(), Box<dyn Error>> {
    let session = Uuid::new_v4();
    let gw = ProjectOwner::try_acquire(&options.project)?.into_gateway(session)?;
    let (catalog, initial_2d, world_3d, project_id, scene_id) = {
        let catalog = if !gw.scene().entities.is_empty() {
            let project = LoadedProject {
                manifest: gw.manifest().clone(),
                scene: gw.scene().clone(),
                models: Vec::new(),
                audio: Vec::new(),
            };
            Some(luxury_scene::texture_catalog(&project, &options.project)?)
        } else {
            None
        };
        let initial_2d = match &catalog {
            Some(catalog) => Some(build_sprite_scene(&gw, catalog)?),
            None => None,
        };
        let world_3d = match &gw.scene().scene3d {
            Some(scene3d) => Some(World3D::from_scene(scene3d)?),
            None => None,
        };
        (
            catalog,
            initial_2d,
            world_3d,
            gw.project_id(),
            gw.scene_id(),
        )
    };
    let mut render_cache_3d = scene3d_meshes::ModelRenderCache::new();
    render_cache_3d.prewarm(gw.models());

    eprintln!(
        "event=editor_owner_ready project={} scene={} mode={} mcp_stdio={}",
        project_id,
        scene_id,
        if world_3d.is_some() { "3d" } else { "2d" },
        options.mcp_stdio
    );

    let event_loop = EventLoop::<EditorWakeup>::with_user_event().build()?;
    let proxy: EventLoopProxy<EditorWakeup> = event_loop.create_proxy();
    let gateway = Arc::new(Mutex::new(gw));

    let mcp_thread = if options.mcp_stdio {
        let gw_mcp = Arc::clone(&gateway);
        let grants = options.mcp_grants;
        let proxy_commit = proxy.clone();
        let proxy_eof = proxy;
        Some(std::thread::spawn(move || {
            let on_commit = Arc::new(move || {
                let _ = proxy_commit.send_event(EditorWakeup::McpCommit);
            });
            let res = luxury_mcp::serve_stdio_on_gateway(gw_mcp, session, grants, on_commit);
            if let Err(err) = &res {
                eprintln!("event=editor_mcp_error error={err}");
            }
            let _ = proxy_eof.send_event(EditorWakeup::McpEof);
        }))
    } else {
        None
    };

    let editor_cam = world_3d
        .as_ref()
        .and_then(|w| w.camera_view())
        .map(|v| EditorCamera::from_view(&v));
    let mut ui = UiModel::new();
    ui.load_user_layout();
    ui.telemetry.backend_label = if options.backends == Backends::DX12 {
        "DX12"
    } else if options.backends == Backends::VULKAN {
        "Vulkan"
    } else {
        "Auto"
    };
    let mut editor_cam = editor_cam;
    if let Some(cam) = editor_cam.as_mut() {
        cam.fly_speed = ui.layout.camera_speed;
    }
    let ctx = Context::default();
    ctx.set_fonts(FontDefinitions::default());
    let initial_hot_reload = {
        let gw = gateway.lock().map_err(|_| "gateway lock poisoned")?;
        crate::hot_reload::EditorHotReload::new(&options.project, &gw)
    };
    let mut app = EditorApp {
        hot_reload: initial_hot_reload,
        options,
        session,
        gateway,
        catalog,
        initial_2d,
        world_3d,
        render_cache_3d,
        editor_cam,
        play_3d: None,
        play_keys: EditorPlayKeys::default(),
        ui,
        pointer_pos: None,
        gizmo_drag: None,
        ctx,
        window: None,
        renderer: None,
        egui_state: None,
        egui_gpu: None,
        pending_textures: TexturesDelta::default(),
        play_runner: None,
        last_frame: Instant::now(),
        smoke_start: None,
        smoke_frames: 0,
        smoke_resized: false,
        smoke_zero_tested: false,
        failure: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(cam) = app.editor_cam.as_ref() {
        app.ui.layout.camera_speed = cam.fly_speed;
    }
    app.ui.save_user_layout();
    if let Some(handle) = mcp_thread {
        let _ = handle.join();
    }
    if let Some(error) = app.failure.take() {
        return Err(error.into());
    }
    Ok(())
}

#[cfg(not(test))]
struct EditorApp {
    hot_reload: crate::hot_reload::EditorHotReload,
    options: EditorOptions,
    session: Uuid,
    gateway: Arc<Mutex<CommandGateway>>,
    catalog: Option<TextureCatalog>,
    initial_2d: Option<(SpriteScene, SpriteCamera)>,
    world_3d: Option<World3D>,
    render_cache_3d: scene3d_meshes::ModelRenderCache,
    editor_cam: Option<EditorCamera>,
    play_3d: Option<PlaySession3D>,
    play_keys: EditorPlayKeys,
    ui: UiModel,
    pointer_pos: Option<(f32, f32)>,
    gizmo_drag: Option<GizmoDrag>,
    ctx: Context,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    egui_state: Option<egui_winit::State>,
    egui_gpu: Option<EguiOverlayRenderer>,
    pending_textures: TexturesDelta,
    play_runner: Option<RuntimeRunner>,
    last_frame: Instant,
    smoke_start: Option<Instant>,
    smoke_frames: u32,
    smoke_resized: bool,
    smoke_zero_tested: bool,
    failure: Option<String>,
}

#[cfg(not(test))]
impl Drop for EditorApp {
    fn drop(&mut self) {
        self.pending_textures.clear();
    }
}

#[cfg(not(test))]
impl EditorApp {
    fn fail(&mut self, event_loop: &ActiveEventLoop, message: impl Into<String>) {
        let message = message.into();
        eprintln!("event=editor_error message={message}");
        self.failure = Some(message);
        event_loop.exit();
    }

    fn sync_authoring_scene(&mut self) -> Result<(), Box<dyn Error>> {
        let gw = self.gateway.lock().map_err(|_| "gateway lock poisoned")?;
        if let Some(scene3d) = &gw.scene().scene3d {
            self.world_3d = Some(World3D::from_scene(scene3d)?);
            return Ok(());
        }
        let (Some(catalog), Some(renderer)) = (&self.catalog, &mut self.renderer) else {
            return Ok(());
        };
        let (quads, camera) = extract_2d_quads_and_camera(&gw, catalog)?;
        renderer.set_sprite_camera(camera)?;
        renderer.set_sprite_quads(&quads)?;
        Ok(())
    }

    fn handle_actions(&mut self, actions: &[(u64, UiAction)]) {
        if actions.is_empty() {
            return;
        }
        let mut gateway_actions = Vec::new();
        let (
            mut cook_req,
            mut new_proj_req,
            mut export_req,
            mut reload_req,
            mut accept_ext_req,
            mut keep_local_req,
            mut saved_req,
        ) = (false, false, false, false, false, false, false);
        for item in actions {
            match item.1 {
                UiAction::CookCache => cook_req = true,
                UiAction::NewEmpty3dProject => new_proj_req = true,
                UiAction::ExportStandaloneZip => export_req = true,
                UiAction::ReloadAssets => reload_req = true,
                UiAction::AcceptExternalScene => accept_ext_req = true,
                UiAction::KeepLocalScene => keep_local_req = true,
                UiAction::Save => {
                    saved_req = true;
                    gateway_actions.push(item.clone());
                }
                _ => gateway_actions.push(item.clone()),
            }
        }
        if reload_req {
            self.hot_reload.poll_tick(
                &self.gateway,
                &mut self.render_cache_3d,
                self.renderer.as_mut(),
                &mut self.world_3d,
                &mut self.ui,
                true,
            );
        }
        if accept_ext_req {
            self.hot_reload
                .accept_pending_scene(&self.gateway, &mut self.world_3d, &mut self.ui);
        }
        if keep_local_req {
            self.hot_reload.keep_local_scene(&mut self.ui);
        }
        if cook_req {
            self.ui.status_note = Some(
                match luxury_scene::cook_project_cache(&self.options.project) {
                    Ok(s) => format!(
                        "Cooked {}/{} glTF ({} cached)",
                        s.cooked, s.total_models, s.up_to_date
                    ),
                    Err(e) => format!("Cook error: {e}"),
                },
            );
        }
        if new_proj_req {
            let new_dir = self.options.project.join(".luxury/empty3d-sandbox");
            match create_empty_3d_project(&new_dir, "Empty3DSandbox")
                .and_then(|d| {
                    ProjectOwner::try_acquire(&d)
                        .map_err(|e| e.to_string())
                        .map(|o| (d, o))
                })
                .and_then(|(d, o)| {
                    o.into_gateway(self.session)
                        .map_err(|e| e.to_string())
                        .map(|g| (d, g))
                }) {
                Ok((new_root, new_gw)) => {
                    self.world_3d = new_gw
                        .scene()
                        .scene3d
                        .as_ref()
                        .and_then(|s| World3D::from_scene(s).ok());
                    self.render_cache_3d = scene3d_meshes::ModelRenderCache::new();
                    self.editor_cam = self
                        .world_3d
                        .as_ref()
                        .and_then(|w| w.camera_view())
                        .map(|v| EditorCamera::from_view(&v));
                    if let Ok(mut gw) = self.gateway.lock() {
                        *gw = new_gw;
                    }
                    self.options.project = new_root;
                    self.ui = UiModel::new();
                    self.ui.status_note = Some("Switched to New Empty 3D Project".to_owned());
                }
                Err(e) => self.ui.status_note = Some(format!("New 3D failed: {e}")),
            }
        }
        if export_req {
            let dest = self
                .options
                .project
                .join(".luxury/export/standalone-build.zip");
            let exe = discover_sibling_player_exe();
            self.ui.status_note = Some(
                match export_standalone_zip(&self.options.project, &dest, exe.as_deref()) {
                    Ok(s) => format!(
                        "Exported {} files ({:.1} KiB) [player: {}] -> {}",
                        s.entry_count,
                        s.archive_bytes as f32 / 1024.0,
                        if s.bundled_player { "yes" } else { "no" },
                        s.archive_path.display()
                    ),
                    Err(e) => format!("Export error: {e}"),
                },
            );
        }
        if gateway_actions.is_empty() {
            return;
        }
        let (rev_before, rev_after, play_before, play_after, play_init) = {
            let Ok(mut gw) = self.gateway.lock() else {
                eprintln!("event=editor_gateway_poisoned");
                return;
            };
            let scene_id = gw.scene_id();
            let rev_before = gw.revision();
            let play_before = gw.play_active();
            if let Err(error) = self
                .ui
                .apply(&mut gw, self.session, scene_id, &gateway_actions)
            {
                eprintln!("event=editor_command_rejected error={error:?}");
                return;
            }
            let rev_after = gw.revision();
            let play_after = gw.play_active();
            let play_init = if play_after != play_before && play_after {
                gw.scene().scene3d.as_ref().map(|scene3d| {
                    Ok(PlaySession3D::new(scene3d).inspect(|s| {
                        s.prewarm(gw.models());
                    }))
                })
            } else {
                None
            };
            (rev_before, rev_after, play_before, play_after, play_init)
        };
        if saved_req
            && let Ok(gw) = self.gateway.lock()
            && !gw.dirty()
        {
            self.hot_reload.sync_saved_baseline(&gw);
        }
        if play_after != play_before {
            self.gizmo_drag = None;
            if play_after {
                self.play_keys.clear();
                match play_init {
                    Some(Ok(Ok(session))) => {
                        self.play_3d = Some(session);
                        self.last_frame = Instant::now();
                    }
                    Some(Ok(Err(error))) => {
                        eprintln!("event=editor_play_3d_error error={error}");
                        if let Ok(mut gw) = self.gateway.lock() {
                            gw.set_play_active(false);
                        }
                    }
                    Some(Err(())) | None => {
                        if let (Some(_catalog), Ok(mut gw)) = (&self.catalog, self.gateway.lock()) {
                            match RuntimeWorld::from_documents(gw.manifest(), gw.scene()).and_then(
                                |world| {
                                    let max_steps = NonZeroU32::new(8).expect("nonzero max steps");
                                    RuntimeRunner::new(world, STEP, MAX_FRAME, max_steps)
                                },
                            ) {
                                Ok(runner) => {
                                    self.play_runner = Some(runner);
                                    self.last_frame = Instant::now();
                                }
                                Err(error) => {
                                    eprintln!("event=editor_play_error error={error}");
                                    gw.set_play_active(false);
                                }
                            }
                        }
                    }
                }
            } else {
                self.play_runner = None;
                self.play_3d = None;
                self.play_keys.clear();
                if let Err(error) = self.sync_authoring_scene() {
                    eprintln!("event=editor_sync_error error={error}");
                }
            }
        } else if rev_after != rev_before
            && !play_after
            && let Err(error) = self.sync_authoring_scene()
        {
            eprintln!("event=editor_sync_error error={error}");
        }
    }

    fn step_play_mode(&mut self) -> Result<(), Box<dyn Error>> {
        let now = Instant::now();
        let raw_dt = now.saturating_duration_since(self.last_frame);
        self.last_frame = now;
        let step_once = std::mem::take(&mut self.ui.pending_step);
        if self.ui.play_paused && !step_once {
            return Ok(());
        }
        let dt = if step_once { STEP } else { raw_dt };
        if let Some(play3d) = &mut self.play_3d {
            let input = self.play_keys.take_move3d();
            let _plan = play3d.advance(dt, input)?;
            return Ok(());
        }
        let (Some(runner), Some(catalog), Some(renderer)) =
            (&mut self.play_runner, &self.catalog, &mut self.renderer)
        else {
            return Ok(());
        };
        let _plan = runner.advance(dt)?;
        let (quads, camera) = extract_2d_from_runtime(runner.world(), catalog)?;
        renderer.set_sprite_camera(camera)?;
        renderer.set_sprite_quads(&quads)?;
        Ok(())
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.play_runner.is_some() || self.play_3d.is_some() {
            if let Err(error) = self.step_play_mode() {
                self.fail(event_loop, format!("play step failed: {error}"));
                return;
            }
        } else {
            let now = Instant::now();
            let dt = now.saturating_duration_since(self.last_frame).as_secs_f32();
            self.last_frame = now;
            if dt > 0.0 && dt.is_finite() {
                let ms = dt * 1000.0;
                self.ui.telemetry.frame_ms = if self.ui.telemetry.frame_ms > 0.0 {
                    self.ui.telemetry.frame_ms * 0.85 + ms * 0.15
                } else {
                    ms
                };
                self.ui.telemetry.fps = if self.ui.telemetry.frame_ms > 0.0 {
                    1000.0 / self.ui.telemetry.frame_ms
                } else {
                    0.0
                };
            }
            if let Some(cam) = self.editor_cam.as_mut() {
                cam.step(dt);
                self.ui.layout.camera_speed = cam.fly_speed;
            }
        }
        if std::mem::take(&mut self.ui.pending_focus)
            && let (Some(cam), Some(world), Some(sel_id)) = (
                self.editor_cam.as_mut(),
                self.world_3d.as_ref(),
                self.ui.selected_body3d,
            )
            && let Some(body) = world.body(sel_id)
        {
            cam.focus_on(body.aabb.center(), body.half_extents);
        }
        let (Some(window), Some(renderer), Some(egui_state)) = (
            self.window.as_ref(),
            self.renderer.as_mut(),
            self.egui_state.as_mut(),
        ) else {
            return;
        };
        let _hr_changed = self.hot_reload.poll_tick(
            &self.gateway,
            &mut self.render_cache_3d,
            Some(renderer),
            &mut self.world_3d,
            &mut self.ui,
            false,
        );
        let raw_input = egui_state.take_egui_input(window);
        let physical = window.inner_size();
        let cam_view = self
            .editor_cam
            .as_ref()
            .filter(|_| self.play_3d.is_none())
            .and_then(|c| c.view(physical.width.max(1) as f32 / physical.height.max(1) as f32));
        let (actions, mut full_output, frame_3d) = {
            let Ok(gw) = self.gateway.lock() else {
                self.fail(event_loop, "gateway lock poisoned");
                return;
            };
            let (actions, full_output) = self.ui.frame(&self.ctx, raw_input, &gw);
            if let Some(s3d) = gw.scene().scene3d.as_ref() {
                self.ui.telemetry.total_bodies = s3d.bodies.len();
                self.ui.telemetry.dynamic_bodies = s3d.bodies.iter().filter(|b| b.dynamic).count();
                self.ui.telemetry.local_lights = s3d.lights.len();
            }
            let frame_3d = if physical.width > 0 && physical.height > 0 {
                let aspect = physical.width as f32 / physical.height as f32;
                if let Some(play3d) = &self.play_3d {
                    play3d
                        .frame(gw.models(), aspect)
                        .ok()
                        .map(EditorFrame3D::from_play)
                } else {
                    let s3d = gw.scene().scene3d.as_ref();
                    let emitters = s3d.map(|s| s.particle_emitters.as_slice()).unwrap_or(&[]);
                    let waypoints: Vec<[f32; 3]> = s3d
                        .map(|s| {
                            s.bodies
                                .iter()
                                .filter_map(|b| b.mover.as_ref())
                                .flat_map(|m| match m {
                                    luxury_scene::Mover3DDocument::Patrol { waypoints, .. } => {
                                        waypoints.clone()
                                    }
                                    _ => Vec::new(),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let terrain_doc = s3d.and_then(|s| s.terrain.as_ref());
                    let water_doc = s3d.and_then(|s| s.waters.first());
                    self.world_3d.as_ref().and_then(|world| {
                        frame3d::build_3d_editor_frame_with_world(
                            &mut self.render_cache_3d,
                            world,
                            gw.models(),
                            aspect,
                            self.ui.selected_body3d,
                            self.ui.gizmo_mode,
                            self.gizmo_drag,
                            cam_view,
                            emitters,
                            &waypoints,
                            self.ui.show_debug_visuals,
                            terrain_doc,
                            water_doc,
                        )
                    })
                }
            } else {
                None
            };
            (actions, full_output, frame_3d)
        };
        let repaint_immediately = full_output
            .viewport_output
            .get(&ViewportId::ROOT)
            .is_some_and(|v| v.repaint_delay.is_zero());
        egui_state.handle_platform_output(window, full_output.platform_output.clone());

        if let Some(atmo) = frame_3d.as_ref().and_then(|f| f.atmosphere) {
            renderer.set_atmosphere(atmo);
        }
        let ctx = &self.ctx;
        let egui_gpu = &mut self.egui_gpu;
        let pending_textures = &mut self.pending_textures;
        let window_for_present = Arc::clone(window);
        let mut frame_textures = Some(std::mem::take(&mut full_output.textures_delta));
        let mut full_output = Some(full_output);
        let paint_overlay = |overlay: luxury_render::SurfaceOverlay<'_>| {
            let target_format = overlay.format;
            let painter = egui_gpu
                .get_or_insert_with(|| EguiOverlayRenderer::new(overlay.device, target_format));
            painter.queue_textures(std::mem::take(pending_textures));
            if let Some(delta) = frame_textures.take() {
                painter.queue_textures(delta);
            }
            if let Some(output) = full_output.take() {
                painter.paint_surface_overlay(ctx, output, overlay);
            }
            Ok(())
        };
        let render_result = if let Some(frame) = &frame_3d {
            self.ui.telemetry.mesh_instances = frame.meshes.len();
            renderer.render_3d_with_overlay(
                CLEAR_COLOR,
                SurfaceFrame3D {
                    scene: &frame.boxes,
                    camera: NDC_CAMERA,
                    meshes: &[],
                    mesh_instances: &frame.meshes,
                    lighting: frame.lighting,
                    overlay: None,
                    shadow: frame.shadow,
                    shadow_cascade: frame.shadow_cascade,
                    local_lights: &frame.local_lights,
                    particles: &frame.particles,
                    terrain: frame.terrain.as_ref(),
                    foliage: frame.foliage.as_ref(),
                    water: frame.water.as_ref(),
                },
                paint_overlay,
                || window_for_present.pre_present_notify(),
            )
        } else {
            renderer.render_with_overlay(CLEAR_COLOR, paint_overlay, || {
                window_for_present.pre_present_notify()
            })
        };
        let presented = match render_result {
            Ok(presented) => presented,
            Err(error) => {
                if let Some(delta) = frame_textures.take() {
                    self.pending_textures.append(delta);
                }
                self.fail(event_loop, format!("render failed: {error}"));
                return;
            }
        };
        if let Some(delta) = frame_textures.take() {
            self.pending_textures.append(delta);
        }

        self.handle_actions(&actions);

        if self.options.smoke {
            if let Some(start) = self.smoke_start
                && start.elapsed() > SMOKE_TIMEOUT
            {
                self.fail(event_loop, "editor smoke deadline exceeded");
                return;
            }
            if presented {
                self.smoke_frames += 1;
                if self.smoke_frames == 2
                    && !self.smoke_resized
                    && let Some(window) = self.window.as_ref()
                {
                    let _ = window.request_inner_size(PhysicalSize::new(800u32, 450u32));
                    self.smoke_resized = true;
                }
                if self.smoke_frames == 4
                    && !self.smoke_zero_tested
                    && let (Some(renderer), Some(window)) =
                        (self.renderer.as_mut(), self.window.as_ref())
                {
                    let restored = window.inner_size();
                    if let Err(error) = renderer
                        .resize(0, 0)
                        .and_then(|()| renderer.resize(restored.width, restored.height))
                    {
                        self.fail(event_loop, format!("zero-size guard failed: {error}"));
                        return;
                    }
                    self.smoke_zero_tested = true;
                }
                if self.smoke_frames >= SMOKE_TARGET_FRAMES
                    && self.smoke_resized
                    && self.smoke_zero_tested
                {
                    println!("event=editor_smoke_pass frames={}", self.smoke_frames);
                    event_loop.exit();
                    return;
                }
            }
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
        } else if (repaint_immediately || self.play_runner.is_some() || self.play_3d.is_some())
            && let Some(window) = self.window.as_ref()
        {
            window.request_redraw();
        }
    }
}

#[cfg(not(test))]
impl ApplicationHandler<EditorWakeup> for EditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let title = if self.options.mcp_stdio {
            "LuxuryEngine Editor [MCP Active]"
        } else {
            "LuxuryEngine Editor"
        };
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.fail(event_loop, format!("window creation failed: {error}"));
                return;
            }
        };
        let size = window.inner_size();
        let mut renderer = match pollster::block_on(Renderer::new(
            Arc::clone(&window),
            size.width,
            size.height,
            self.options.backends,
        )) {
            Ok(renderer) => renderer,
            Err(error) => {
                self.fail(event_loop, format!("renderer init failed: {error}"));
                return;
            }
        };
        if let Some((scene, camera)) = &self.initial_2d
            && let Err(error) = renderer
                .set_sprite_camera(*camera)
                .and_then(|()| renderer.set_sprites(scene))
        {
            self.fail(event_loop, format!("2D scene upload failed: {error}"));
            return;
        }
        let egui_state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        self.smoke_start = Some(Instant::now());
        window.request_redraw();
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.egui_state = Some(egui_state);
        eprintln!("event=editor_window_ready");
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: EditorWakeup) {
        match event {
            EditorWakeup::McpCommit => {
                if let Err(error) = self.sync_authoring_scene() {
                    eprintln!("event=editor_mcp_sync_error error={error}");
                    return;
                }
                if let Ok(gw) = self.gateway.lock() {
                    self.ui.refresh_selection(&gw);
                }
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            EditorWakeup::McpEof => {
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let mut consumed = false;
        if let (Some(window), Some(egui_state)) = (self.window.as_ref(), self.egui_state.as_mut()) {
            let response = egui_state.on_window_event(window, &event);
            consumed = response.consumed;
            if response.repaint {
                window.request_redraw();
            }
            if let WindowEvent::KeyboardInput {
                event: key_event, ..
            } = &event
                && !response.consumed
                && !self.ctx.egui_wants_keyboard_input()
            {
                if key_event.state == ElementState::Pressed
                    && !key_event.repeat
                    && matches!(key_event.logical_key, Key::Named(NamedKey::Escape))
                {
                    event_loop.exit();
                    return;
                }
                if let Some(play3d) = &mut self.play_3d {
                    if key_event.state == ElementState::Pressed
                        && !key_event.repeat
                        && matches!(key_event.physical_key, PhysicalKey::Code(KeyCode::KeyR))
                    {
                        self.play_keys.clear();
                        if let Err(error) = play3d.restart() {
                            self.fail(event_loop, format!("3D play restart failed: {error}"));
                            return;
                        }
                    } else {
                        self.play_keys.handle_key(
                            key_event.physical_key,
                            &key_event.logical_key,
                            key_event.state,
                            key_event.repeat,
                        );
                    }
                } else if matches!(key_event.physical_key, PhysicalKey::Code(KeyCode::F3))
                    && key_event.state == ElementState::Pressed
                    && !key_event.repeat
                {
                    self.ui.show_debug_visuals = !self.ui.show_debug_visuals;
                    window.request_redraw();
                } else if let Some(cam) = self.editor_cam.as_mut()
                    && cam.rmb_held
                    && matches!(
                        key_event.physical_key,
                        PhysicalKey::Code(
                            KeyCode::KeyW
                                | KeyCode::KeyA
                                | KeyCode::KeyS
                                | KeyCode::KeyD
                                | KeyCode::KeyQ
                                | KeyCode::KeyE
                        )
                    )
                {
                    if let PhysicalKey::Code(code) = key_event.physical_key {
                        cam.fly_keys
                            .set(code, key_event.state == ElementState::Pressed);
                    }
                    window.request_redraw();
                } else if key_event.state == ElementState::Pressed && !key_event.repeat {
                    match key_event.physical_key {
                        PhysicalKey::Code(KeyCode::KeyQ) => {
                            self.ui.gizmo_mode = GizmoMode::Select;
                            window.request_redraw();
                        }
                        PhysicalKey::Code(KeyCode::KeyW) => {
                            self.ui.gizmo_mode = GizmoMode::Translate;
                            window.request_redraw();
                        }
                        PhysicalKey::Code(KeyCode::KeyE) => {
                            self.ui.gizmo_mode = GizmoMode::Rotate;
                            window.request_redraw();
                        }
                        PhysicalKey::Code(KeyCode::KeyR) => {
                            self.ui.gizmo_mode = GizmoMode::Scale;
                            window.request_redraw();
                        }
                        PhysicalKey::Code(KeyCode::KeyF) => {
                            if let (Some(cam), Some(world), Some(sel_id)) = (
                                self.editor_cam.as_mut(),
                                self.world_3d.as_ref(),
                                self.ui.selected_body3d,
                            ) && let Some(body) = world.body(sel_id)
                            {
                                cam.focus_on(body.aabb.center(), body.half_extents);
                                window.request_redraw();
                            }
                        }
                        _ => {}
                    }
                }
            } else if matches!(event, WindowEvent::Focused(false)) {
                self.play_keys.clear();
                self.gizmo_drag = None;
                if let Some(cam) = self.editor_cam.as_mut() {
                    cam.clear_input();
                }
                if let Some(play3d) = &mut self.play_3d {
                    play3d.reset_frame_input();
                }
            }
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(mods) => {
                if let Some(cam) = self.editor_cam.as_mut() {
                    cam.alt_held = mods.state().alt_key();
                    cam.shift_held = mods.state().shift_key();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.handle_viewport_pointer_move(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !consumed
                    && !self.ctx.egui_wants_pointer_input()
                    && self.play_3d.is_none()
                    && let Some(cam) = self.editor_cam.as_mut()
                {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 32.0,
                    };
                    if cam.rmb_held {
                        cam.adjust_fly_speed(lines);
                        self.ui.layout.camera_speed = cam.fly_speed;
                    } else {
                        cam.zoom(lines);
                    }
                    if let Some(w) = self.window.as_ref() {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Middle,
                ..
            } => {
                if self.play_3d.is_none()
                    && let Some(cam) = self.editor_cam.as_mut()
                {
                    if state == ElementState::Pressed
                        && !consumed
                        && !self.ctx.egui_wants_pointer_input()
                    {
                        cam.mmb_held = true;
                    } else if state == ElementState::Released {
                        cam.mmb_held = false;
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                if self.play_3d.is_none()
                    && let Some(cam) = self.editor_cam.as_mut()
                {
                    if state == ElementState::Pressed
                        && !consumed
                        && !self.ctx.egui_wants_pointer_input()
                    {
                        cam.rmb_held = true;
                    } else if state == ElementState::Released {
                        cam.rmb_held = false;
                        cam.fly_keys.clear();
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if state == ElementState::Pressed
                    && !consumed
                    && !self.ctx.egui_wants_pointer_input()
                {
                    if let Some(cam) = self.editor_cam.as_mut().filter(|c| c.alt_held) {
                        cam.alt_lmb_held = true;
                    } else {
                        self.handle_viewport_mouse_press();
                    }
                } else if state == ElementState::Released {
                    if let Some(cam) = self.editor_cam.as_mut() {
                        cam.alt_lmb_held = false;
                    }
                    self.handle_viewport_mouse_release();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut()
                    && let Err(error) = renderer.resize(size.width, size.height)
                {
                    self.fail(event_loop, format!("resize failed: {error}"));
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let (Some(renderer), Some(window)) =
                    (self.renderer.as_mut(), self.window.as_ref())
                {
                    let size = window.inner_size();
                    if let Err(error) = renderer.resize(size.width, size.height) {
                        self.fail(event_loop, format!("scale factor resize failed: {error}"));
                    }
                }
            }
            WindowEvent::RedrawRequested => self.render_frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.options.smoke
            || self.play_runner.is_some()
            || self.play_3d.is_some()
            || self.editor_cam.as_ref().is_some_and(|c| c.is_moving())
        {
            let next = self.last_frame + STEP;
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
            if Instant::now() >= next
                && let Some(window) = self.window.as_ref()
            {
                window.request_redraw();
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

#[cfg(test)]
mod tests;

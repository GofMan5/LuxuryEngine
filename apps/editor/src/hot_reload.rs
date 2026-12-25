//! Host-side debounced hot-reload coordinator for `luxury-editor`.
//!
//! Keeps `apps/editor/src/window/mod.rs` compact by owning the `ProjectHotReloader`,
//! poll cadence (`250 ms`), non-destructive external scene conflict state, Console
//! logging, and GPU cache invalidation on a single owner thread.

use crate::ui::UiModel;
use luxury_render::Renderer;
use luxury_runtime::{World3D, scene3d_meshes};
use luxury_scene::{
    CommandGateway, DEFAULT_DEBOUNCE, ProjectHotReloader, SceneChangeEvent, SceneReloadAction,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

#[cfg_attr(test, allow(dead_code))]
pub struct EditorHotReload {
    reloader: Option<ProjectHotReloader>,
    start: Instant,
    last_poll: Instant,
    pub pending_scene: Option<SceneChangeEvent>,
}

#[cfg_attr(test, allow(dead_code))]
impl EditorHotReload {
    pub fn new(project_root: &Path, gateway: &CommandGateway) -> Self {
        let now = Instant::now();
        let reloader = match ProjectHotReloader::new(
            project_root,
            gateway.manifest().clone(),
            gateway.scene(),
            DEFAULT_DEBOUNCE,
        ) {
            Ok(r) => Some(r),
            Err(err) => {
                eprintln!("event=editor_hot_reload_init_failed error={err}");
                None
            }
        };
        Self {
            reloader,
            start: now,
            last_poll: now,
            pending_scene: None,
        }
    }

    /// Updates baseline digest right after an editor-initiated `Save` so our own write
    /// never triggers an external-scene-change banner.
    pub fn sync_saved_baseline(&mut self, gateway: &CommandGateway) {
        if let Some(reloader) = self.reloader.as_mut() {
            reloader.update_scene_baseline(gateway.manifest(), gateway.scene());
        }
    }

    /// Polls watched project files at most once per `DEFAULT_DEBOUNCE` (or immediately when
    /// `force == true`). Returns `true` if any visible scene/asset changed.
    #[allow(clippy::too_many_arguments)]
    pub fn poll_tick(
        &mut self,
        gateway: &Arc<Mutex<CommandGateway>>,
        render_cache: &mut scene3d_meshes::ModelRenderCache,
        renderer: Option<&mut Renderer>,
        world_3d: &mut Option<World3D>,
        ui: &mut UiModel,
        force: bool,
    ) -> bool {
        let Some(reloader) = self.reloader.as_mut() else {
            return false;
        };
        let now = Instant::now();
        if !force && now.saturating_duration_since(self.last_poll) < DEFAULT_DEBOUNCE {
            return false;
        }
        self.last_poll = now;
        let now_ms = u64::try_from(now.saturating_duration_since(self.start).as_millis())
            .unwrap_or(u64::MAX);
        if force {
            reloader.request_manual_reload(now_ms);
        }

        let outcome = reloader.poll_and_reload(now_ms);
        let mut changed = false;

        for msg in outcome.info {
            ui.console.info(msg);
        }
        for err in outcome.errors {
            let line = err.to_string();
            eprintln!("event=editor_hot_reload_error error={line}");
            ui.console.error(line);
        }

        let mut inv_geoms = Vec::new();
        let mut inv_texs = Vec::new();
        if !outcome.models_updated.is_empty()
            && let Ok(mut gw) = gateway.lock()
        {
            for model in outcome.models_updated {
                let id = model.id;
                let (g, t) = render_cache.invalidate_asset(id);
                inv_geoms.extend(g);
                inv_texs.extend(t);
                render_cache.prewarm(std::slice::from_ref(&model));
                gw.replace_model_asset(model);
                changed = true;
            }
        }
        if (!inv_geoms.is_empty() || !inv_texs.is_empty())
            && let Some(renderer) = renderer
        {
            renderer.invalidate_cached_assets(&inv_geoms, &inv_texs);
        }
        if !outcome.textures_updated.is_empty() {
            ui.console.info(format!(
                "{} texture(s) updated on disk",
                outcome.textures_updated.len()
            ));
            changed = true;
        }

        if let Some(ev) = outcome.scene_changed
            && let Ok(mut gw) = gateway.lock()
        {
            match gw.check_external_scene_conflict(&ev.proposed, &ev.manifest) {
                SceneReloadAction::NoChange => {
                    reloader.update_scene_sha(ev.sha256);
                }
                SceneReloadAction::ApplySafe => {
                    if gw.reload_scene_from_disk(ev.proposed, ev.manifest).is_ok() {
                        reloader.update_scene_sha(ev.sha256);
                        *world_3d = gw
                            .scene()
                            .scene3d
                            .as_ref()
                            .and_then(|s| World3D::from_scene(s).ok());
                        ui.refresh_selection(&gw);
                        ui.external_scene_conflict = None;
                        self.pending_scene = None;
                        ui.console.info(format!("Reloaded scene {}", ev.rel_path));
                        changed = true;
                    }
                }
                SceneReloadAction::ConflictDirty => {
                    ui.external_scene_conflict = Some(
                        "Scene changed on disk (unsaved edits kept). Reload or Keep?".to_owned(),
                    );
                    ui.console.warn(
                        "External scene change detected while dirty; waiting for Reload / Keep",
                    );
                    self.pending_scene = Some(ev);
                    changed = true;
                }
                SceneReloadAction::ConflictPlayActive => {
                    ui.external_scene_conflict = Some(
                        "Scene changed on disk during Play mode. Stop Play or Keep?".to_owned(),
                    );
                    ui.console.warn(
                        "External scene change detected during Play mode; waiting for Stop / Keep",
                    );
                    self.pending_scene = Some(ev);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn accept_pending_scene(
        &mut self,
        gateway: &Arc<Mutex<CommandGateway>>,
        world_3d: &mut Option<World3D>,
        ui: &mut UiModel,
    ) {
        let Some(ev) = self.pending_scene.clone() else {
            ui.external_scene_conflict = None;
            return;
        };
        let Ok(mut gw) = gateway.lock() else {
            return;
        };
        match gw.reload_scene_from_disk(ev.proposed, ev.manifest) {
            Ok(()) => {
                if let Some(reloader) = self.reloader.as_mut() {
                    reloader.update_scene_sha(ev.sha256);
                }
                *world_3d = gw
                    .scene()
                    .scene3d
                    .as_ref()
                    .and_then(|s| World3D::from_scene(s).ok());
                ui.refresh_selection(&gw);
                ui.external_scene_conflict = None;
                self.pending_scene = None;
                ui.console
                    .info(format!("Accepted external reload of {}", ev.rel_path));
            }
            Err(err) => {
                ui.console
                    .error(format!("Cannot reload scene right now: {err:?}"));
            }
        }
    }

    pub fn keep_local_scene(&mut self, ui: &mut UiModel) {
        if let Some(ev) = self.pending_scene.take()
            && let Some(reloader) = self.reloader.as_mut()
        {
            reloader.update_scene_sha(ev.sha256);
        }
        ui.external_scene_conflict = None;
        ui.console.info("Kept local scene edits");
    }
}

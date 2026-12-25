//! Optional debounced `--hot-reload` watcher for `luxury-player`.
//!
//! Disabled by default (zero runtime/benchmark overhead). When enabled via `--hot-reload`,
//! polls watched project `.gltf` assets and optional `rules.json` every `250 ms` on the
//! frame/tick boundary, keeping Last-Known-Good geometry and rules on any error.

use crate::app::NativePlay3D;
use luxury_render::Renderer;
use luxury_scene::{
    AssetWatchSet, DEFAULT_DEBOUNCE, ModelAsset, ProjectHotReloader, ProjectManifest,
    RULES_FILE_NAME, RuleOwnedTargets, RulesDocument, Scene, Scene3D, WatchKind,
    is_transient_io_error, parse_and_validate_rules_bytes, read_optional_rules_bytes, rules_sha256,
};
use std::{path::Path, sync::Arc, time::Instant};

pub(crate) struct PlayerHotReload {
    reloader: ProjectHotReloader,
    rules_watcher: Option<AssetWatchSet>,
    rules_scene: Option<Scene3D>,
    rules_reserved: RuleOwnedTargets,
    last_rules_sha: Option<[u8; 32]>,
    pending_rules: Option<RulesDocument>,
    start: Instant,
    last_poll: Instant,
    pending_models: Vec<ModelAsset>,
}

impl PlayerHotReload {
    pub(crate) fn try_new(
        enabled: bool,
        project_root: &Path,
        manifest: ProjectManifest,
        scene: &Scene,
        rules_reserved: RuleOwnedTargets,
        initial_rules_sha: Option<[u8; 32]>,
    ) -> Option<Self> {
        if !enabled {
            return None;
        }
        let now = Instant::now();
        let reloader =
            match ProjectHotReloader::new(project_root, manifest, scene, DEFAULT_DEBOUNCE) {
                Ok(r) => r,
                Err(err) => {
                    eprintln!("event=player_hot_reload_init_failed error={err}");
                    return None;
                }
            };
        let (rules_watcher, rules_scene, rules_reserved) = match scene.scene3d.as_ref() {
            Some(scene3d) => match AssetWatchSet::new(project_root, DEFAULT_DEBOUNCE) {
                Ok(mut w) => {
                    if let Err(err) = w.watch_rel(RULES_FILE_NAME, WatchKind::Rules) {
                        eprintln!("event=rules_watch_init_failed error={err}");
                        (None, None, RuleOwnedTargets::default())
                    } else {
                        (Some(w), Some(scene3d.clone()), rules_reserved)
                    }
                }
                Err(err) => {
                    eprintln!("event=rules_watch_init_failed error={err}");
                    (None, None, RuleOwnedTargets::default())
                }
            },
            None => (None, None, RuleOwnedTargets::default()),
        };
        eprintln!(
            "event=player_hot_reload_enabled debounce_ms={}",
            DEFAULT_DEBOUNCE.as_millis()
        );
        Some(Self {
            reloader,
            rules_watcher,
            rules_scene,
            rules_reserved,
            last_rules_sha: initial_rules_sha,
            pending_rules: None,
            start: now,
            last_poll: now,
            pending_models: Vec::new(),
        })
    }

    pub(crate) fn take_pending_rules(&mut self) -> Option<RulesDocument> {
        self.pending_rules.take()
    }

    fn poll_rules(&mut self, now_ms: u64) {
        let (Some(watcher), Some(scene3d)) =
            (self.rules_watcher.as_mut(), self.rules_scene.as_ref())
        else {
            return;
        };
        let ready = watcher.poll(now_ms);
        if !ready.iter().any(|(_, kind)| *kind == WatchKind::Rules) {
            return;
        }
        let bytes = match read_optional_rules_bytes(watcher.root_dir()) {
            Ok(Some(b)) if b.is_empty() => {
                watcher.schedule_retry(RULES_FILE_NAME, now_ms);
                return;
            }
            Ok(Some(b)) => b,
            Ok(None) => return,
            Err(err) if is_transient_io_error(&err) => {
                watcher.schedule_retry(RULES_FILE_NAME, now_ms);
                return;
            }
            Err(err) => {
                eprintln!("event=rules_hot_reload_error error=\"{err}\"");
                return;
            }
        };
        let sha = rules_sha256(&bytes);
        if self.last_rules_sha == Some(sha) {
            return;
        }
        let display_path = watcher.root_path().join(RULES_FILE_NAME);
        match parse_and_validate_rules_bytes(&bytes, &display_path, scene3d, &self.rules_reserved) {
            Ok(doc) => {
                self.last_rules_sha = Some(sha);
                eprintln!(
                    "event=rules_hot_reload_ready path=\"{}\" count={}",
                    display_path.display(),
                    doc.rules.len()
                );
                self.pending_rules = Some(doc);
            }
            Err(err) => {
                eprintln!("event=rules_hot_reload_error error=\"{err}\"");
            }
        }
    }

    pub(crate) fn poll_tick(&mut self, play: &mut NativePlay3D, renderer: &mut Renderer) {
        let now = Instant::now();
        if now.saturating_duration_since(self.last_poll) >= DEFAULT_DEBOUNCE {
            self.last_poll = now;
            let now_ms = u64::try_from(now.saturating_duration_since(self.start).as_millis())
                .unwrap_or(u64::MAX);
            let outcome = self.reloader.poll_and_reload(now_ms);
            for err in outcome.errors {
                eprintln!("event=player_hot_reload_error error={err}");
            }
            for msg in outcome.info {
                eprintln!("event=player_hot_reload_info msg=\"{msg}\"");
            }
            self.pending_models.extend(outcome.models_updated);
            self.poll_rules(now_ms);
        }
        if self.pending_models.is_empty() {
            return;
        }
        // Apply only when no in-flight frame job holds a clone of `play.models`.
        let Some(models_mut) = Arc::get_mut(&mut play.models) else {
            return;
        };
        let mut inv_geoms = Vec::new();
        let mut inv_texs = Vec::new();
        for updated in self.pending_models.drain(..) {
            let id = updated.id;
            let (g, t) = play.session.invalidate_model_asset(id);
            inv_geoms.extend(g);
            inv_texs.extend(t);
            play.session.prewarm(std::slice::from_ref(&updated));
            if let Some(slot) = models_mut.iter_mut().find(|m| m.id == id) {
                *slot = updated;
            }
        }
        renderer.invalidate_cached_assets(&inv_geoms, &inv_texs);
    }
}

//! Safe, `cap_std`-scoped debounced asset/scene watcher and Last-Known-Good reloader.
//!
//! Zero new dependencies (`std` + `cap_std` + `sha2` already in `luxury-scene`).
//! Guarantees:
//! - Only relative paths inside `project_root` (no `..`, drive letters, ADS, symlinks/reparse).
//! - Ignores `.bak`, `.tmp`, and `.luxury/` internal cache entries.
//! - Retries transient Windows sharing violations (`os error 32`/`33`) and empty partial writes.
//! - Never mutates or clears Last-Known-Good state when a reload fails validation or IO.

use crate::{
    GltfError, MANIFEST_FILE, MAX_MANIFEST_BYTES, MAX_SCENE_BYTES, MAX_SOURCE_BYTES, ModelAsset,
    ProjectManifest, Scene, Uuid,
    cook::{path_root_dir, read_regular_bounded},
    load_gltf_with, reject_links, validate_relative_path,
};
use cap_std::{fs::Dir, time::SystemTime};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatchKind {
    Manifest,
    Scene,
    ModelGltf,
    TexturePng,
    ShaderWgsl,
    Rules,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadError {
    pub rel_path: String,
    pub kind: WatchKind,
    pub message: String,
}

impl std::fmt::Display for ReloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "hot-reload failed for {}: {}",
            self.rel_path, self.message
        )
    }
}

impl std::error::Error for ReloadError {}

#[derive(Debug, Clone)]
pub struct SceneChangeEvent {
    pub rel_path: String,
    pub bytes_len: usize,
    pub sha256: [u8; 32],
    pub manifest: ProjectManifest,
    pub proposed: Scene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneReloadAction {
    NoChange,
    ApplySafe,
    ConflictDirty,
    ConflictPlayActive,
}

#[derive(Debug, Default)]
pub struct ReloadOutcome {
    pub models_updated: Vec<ModelAsset>,
    pub textures_updated: Vec<Uuid>,
    pub scene_changed: Option<SceneChangeEvent>,
    pub errors: Vec<ReloadError>,
    pub info: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    pending_since_ms: Option<u64>,
    kind: WatchKind,
    retry_on_next_poll: bool,
}

/// Returns `true` for ignored transient/internal paths (`.bak`, `.tmp`, `.luxury/`).
pub fn is_ignored_watch_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    lower.starts_with(".luxury/")
        || lower.contains("/.luxury/")
        || lower.ends_with(".bak")
        || lower.ends_with(".tmp")
}

/// Returns `true` for transient Windows file-sharing locks (`ERROR_SHARING_VIOLATION` 32,
/// `ERROR_LOCK_VIOLATION` 33) or `WouldBlock` during atomic saves.
pub fn is_transient_io_error(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32 | 33)) || err.kind() == io::ErrorKind::WouldBlock
}

/// Validates a relative path and ensures no path segment inside `root_dir` is a symlink/reparse.
fn check_safe_rel_in_dir(root_dir: &Dir, rel_path: &str) -> io::Result<()> {
    validate_relative_path(rel_path)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid path: {e}")))?;
    let mut prefix = PathBuf::new();
    for comp in Path::new(rel_path).components() {
        prefix.push(comp);
        if let Ok(meta) = root_dir.symlink_metadata(&prefix)
            && crate::cook::is_reparse_entry(&meta)
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("symlink/reparse point refused: {}", prefix.display()),
            ));
        }
    }
    Ok(())
}

/// Capability-scoped debounced file poller (`~250 ms`, zero OS watcher threads).
pub struct AssetWatchSet {
    root_dir: Dir,
    root_path: PathBuf,
    debounce_ms: u64,
    tracked: HashMap<String, FileStamp>,
}

impl AssetWatchSet {
    pub fn new(root: &Path, debounce: Duration) -> io::Result<Self> {
        reject_links(root)?;
        let root_path = root.canonicalize()?;
        let root_dir = path_root_dir(&root_path)?;
        Ok(Self {
            root_dir,
            root_path,
            debounce_ms: debounce.as_millis() as u64,
            tracked: HashMap::new(),
        })
    }

    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    pub fn root_dir(&self) -> &Dir {
        &self.root_dir
    }

    pub fn watch_rel(&mut self, rel_path: &str, kind: WatchKind) -> Result<(), ReloadError> {
        if is_ignored_watch_path(rel_path) {
            return Ok(());
        }
        let norm = rel_path.replace('\\', "/");
        check_safe_rel_in_dir(&self.root_dir, &norm).map_err(|e| ReloadError {
            rel_path: norm.clone(),
            kind,
            message: e.to_string(),
        })?;
        let meta = self.root_dir.symlink_metadata(&norm).ok();
        let (len, modified) = match meta {
            Some(m) if !crate::cook::is_reparse_entry(&m) && m.is_file() => {
                (m.len(), m.modified().ok())
            }
            _ => (0, None),
        };
        self.tracked.insert(
            norm,
            FileStamp {
                len,
                modified,
                pending_since_ms: None,
                kind,
                retry_on_next_poll: false,
            },
        );
        Ok(())
    }

    pub fn schedule_retry(&mut self, rel_path: &str, now_ms: u64) {
        let norm = rel_path.replace('\\', "/");
        if let Some(fp) = self.tracked.get_mut(&norm) {
            fp.pending_since_ms = Some(now_ms);
            fp.retry_on_next_poll = true;
        }
    }

    /// Marks every tracked file ready on the next `poll` (manual `Reload Assets` trigger).
    pub fn mark_all_dirty(&mut self, now_ms: u64) {
        let backdated = now_ms.saturating_sub(self.debounce_ms);
        for fp in self.tracked.values_mut() {
            fp.pending_since_ms = Some(backdated);
            fp.retry_on_next_poll = true;
        }
    }

    /// Checks metadata for tracked files and emits paths whose debounce window elapsed.
    pub fn poll(&mut self, now_ms: u64) -> Vec<(String, WatchKind)> {
        let mut ready = Vec::new();
        for (rel, fp) in &mut self.tracked {
            match self.root_dir.symlink_metadata(rel) {
                Ok(meta) if crate::cook::is_reparse_entry(&meta) => {
                    // Surface symlink swaps immediately so reloader rejects & logs them.
                    fp.pending_since_ms = Some(now_ms.saturating_sub(self.debounce_ms));
                }
                Ok(meta) if meta.is_file() => {
                    let len = meta.len();
                    let modified = meta.modified().ok();
                    if len != fp.len || modified != fp.modified {
                        fp.len = len;
                        fp.modified = modified;
                        fp.pending_since_ms = Some(now_ms);
                        fp.retry_on_next_poll = false;
                    }
                }
                Ok(_) => {}
                Err(err) if is_transient_io_error(&err) => {
                    fp.pending_since_ms = Some(now_ms);
                    fp.retry_on_next_poll = true;
                }
                Err(_) => {}
            }
            if let Some(t0) = fp.pending_since_ms
                && now_ms.saturating_sub(t0) >= self.debounce_ms
            {
                fp.pending_since_ms = None;
                fp.retry_on_next_poll = false;
                ready.push((rel.clone(), fp.kind));
            }
        }
        ready
    }
}

/// High-level transactional hot-reloader holding Last-Known-Good project state.
pub struct ProjectHotReloader {
    watcher: AssetWatchSet,
    last_manifest: ProjectManifest,
    last_scene_sha256: [u8; 32],
    last_asset_sha256: HashMap<String, [u8; 32]>,
    asset_ids_by_path: HashMap<String, Uuid>,
    model_paths_by_dep: HashMap<String, String>,
}

impl ProjectHotReloader {
    pub fn new(
        root: &Path,
        manifest: ProjectManifest,
        scene: &Scene,
        debounce: Duration,
    ) -> io::Result<Self> {
        let mut watcher = AssetWatchSet::new(root, debounce)?;
        let _ = watcher.watch_rel(MANIFEST_FILE, WatchKind::Manifest);
        let _ = watcher.watch_rel(&manifest.startup_scene, WatchKind::Scene);

        let scene_sha = read_regular_bounded(
            watcher.root_dir(),
            Path::new(&manifest.startup_scene),
            MAX_SCENE_BYTES as u64,
        )
        .map(|b| Sha256::digest(&b).into())
        .or_else(|_| scene.to_json(&manifest).map(|b| Sha256::digest(&b).into()))
        .unwrap_or([0u8; 32]);

        let mut asset_ids_by_path = HashMap::new();
        let mut last_asset_sha256 = HashMap::new();
        let mut model_paths_by_dep = HashMap::new();
        for asset in &manifest.assets {
            let norm = asset.path.replace('\\', "/");
            if is_ignored_watch_path(&norm) {
                continue;
            }
            let lower = norm.to_ascii_lowercase();
            let kind = if lower.ends_with(".gltf") {
                WatchKind::ModelGltf
            } else if lower.ends_with(".png") {
                WatchKind::TexturePng
            } else {
                continue;
            };
            asset_ids_by_path.insert(norm.clone(), asset.id);
            if watcher.watch_rel(&norm, kind).is_ok()
                && let Ok(bytes) =
                    read_regular_bounded(watcher.root_dir(), Path::new(&norm), MAX_SOURCE_BYTES)
            {
                last_asset_sha256.insert(norm.clone(), Sha256::digest(&bytes).into());
                if kind == WatchKind::ModelGltf {
                    register_gltf_deps(&mut watcher, &norm, &bytes, &mut model_paths_by_dep);
                }
            }
        }

        Ok(Self {
            watcher,
            last_manifest: manifest,
            last_scene_sha256: scene_sha,
            last_asset_sha256,
            asset_ids_by_path,
            model_paths_by_dep,
        })
    }

    pub fn update_scene_baseline(&mut self, manifest: &ProjectManifest, scene: &Scene) {
        if let Ok(bytes) = scene.to_json(manifest) {
            self.last_scene_sha256 = Sha256::digest(&bytes).into();
        }
        self.last_manifest = manifest.clone();
    }

    pub fn update_scene_sha(&mut self, sha256: [u8; 32]) {
        self.last_scene_sha256 = sha256;
    }

    pub fn request_manual_reload(&mut self, now_ms: u64) {
        self.watcher.mark_all_dirty(now_ms);
    }

    pub fn poll_and_reload(&mut self, now_ms: u64) -> ReloadOutcome {
        let ready = self.watcher.poll(now_ms);
        if ready.is_empty() {
            return ReloadOutcome::default();
        }
        let mut outcome = ReloadOutcome::default();
        let mut reloaded_models = std::collections::HashSet::new();

        for (rel, kind) in ready {
            if let Err(err) = check_safe_rel_in_dir(self.watcher.root_dir(), &rel) {
                outcome.errors.push(ReloadError {
                    rel_path: rel,
                    kind,
                    message: err.to_string(),
                });
                continue;
            }
            match kind {
                WatchKind::Manifest => self.reload_manifest(&rel, now_ms, &mut outcome),
                WatchKind::Scene => self.reload_scene(&rel, now_ms, &mut outcome),
                WatchKind::ModelGltf => {
                    let target_model = self
                        .model_paths_by_dep
                        .get(&rel)
                        .cloned()
                        .unwrap_or_else(|| rel.clone());
                    if reloaded_models.insert(target_model.clone()) {
                        self.reload_gltf(&target_model, now_ms, &mut outcome);
                    }
                }
                WatchKind::TexturePng => {
                    self.reload_texture(&rel, now_ms, &mut outcome);
                }
                WatchKind::ShaderWgsl => {}
                WatchKind::Rules => {}
            }
        }
        outcome
    }

    fn reload_manifest(&mut self, rel: &str, now_ms: u64, out: &mut ReloadOutcome) {
        let bytes = match read_regular_bounded(
            self.watcher.root_dir(),
            Path::new(rel),
            MAX_MANIFEST_BYTES as u64,
        ) {
            Ok(b) if b.is_empty() => {
                self.watcher.schedule_retry(rel, now_ms);
                return;
            }
            Ok(b) => b,
            Err(err) if is_transient_io_error(&err) => {
                self.watcher.schedule_retry(rel, now_ms);
                return;
            }
            Err(err) => {
                out.errors.push(ReloadError {
                    rel_path: rel.to_owned(),
                    kind: WatchKind::Manifest,
                    message: err.to_string(),
                });
                return;
            }
        };
        match ProjectManifest::parse(&bytes) {
            Ok(manifest) => {
                self.last_manifest = manifest;
                out.info.push(format!("Reloaded manifest {rel}"));
            }
            Err(err) => out.errors.push(ReloadError {
                rel_path: rel.to_owned(),
                kind: WatchKind::Manifest,
                message: err.to_string(),
            }),
        }
    }

    fn reload_scene(&mut self, rel: &str, now_ms: u64, out: &mut ReloadOutcome) {
        let bytes = match read_regular_bounded(
            self.watcher.root_dir(),
            Path::new(rel),
            MAX_SCENE_BYTES as u64,
        ) {
            Ok(b) if b.is_empty() => {
                self.watcher.schedule_retry(rel, now_ms);
                return;
            }
            Ok(b) => b,
            Err(err) if is_transient_io_error(&err) => {
                self.watcher.schedule_retry(rel, now_ms);
                return;
            }
            Err(err) => {
                out.errors.push(ReloadError {
                    rel_path: rel.to_owned(),
                    kind: WatchKind::Scene,
                    message: err.to_string(),
                });
                return;
            }
        };
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        if sha == self.last_scene_sha256 {
            return;
        }
        match Scene::parse(&bytes, &self.last_manifest) {
            Ok(proposed) => {
                out.scene_changed = Some(SceneChangeEvent {
                    rel_path: rel.to_owned(),
                    bytes_len: bytes.len(),
                    sha256: sha,
                    manifest: self.last_manifest.clone(),
                    proposed,
                });
            }
            Err(err) => out.errors.push(ReloadError {
                rel_path: rel.to_owned(),
                kind: WatchKind::Scene,
                message: format!("invalid scene (keeping Last-Known-Good): {err}"),
            }),
        }
    }

    fn reload_gltf(&mut self, rel: &str, now_ms: u64, out: &mut ReloadOutcome) {
        let Some(&asset_id) = self.asset_ids_by_path.get(rel) else {
            return;
        };
        let bytes =
            match read_regular_bounded(self.watcher.root_dir(), Path::new(rel), MAX_SOURCE_BYTES) {
                Ok(b) if b.is_empty() => {
                    self.watcher.schedule_retry(rel, now_ms);
                    return;
                }
                Ok(b) => b,
                Err(err) if is_transient_io_error(&err) => {
                    self.watcher.schedule_retry(rel, now_ms);
                    return;
                }
                Err(err) => {
                    out.errors.push(ReloadError {
                        rel_path: rel.to_owned(),
                        kind: WatchKind::ModelGltf,
                        message: format!("read failed (keeping Last-Known-Good): {err}"),
                    });
                    return;
                }
            };
        let parent_rel = Path::new(rel)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(""));
        let root_dir = self.watcher.root_dir();
        let hasher = RefCell::new(Sha256::new());
        hasher.borrow_mut().update(&bytes);
        let transient = Cell::new(false);
        let parsed = load_gltf_with(&bytes, |uri| {
            validate_relative_path(uri).map_err(|e| GltfError::Io(e.to_string()))?;
            let dep_rel = parent_rel.join(uri);
            let dep_str = dep_rel.to_string_lossy().replace('\\', "/");
            check_safe_rel_in_dir(root_dir, &dep_str).map_err(|e| GltfError::Io(e.to_string()))?;
            match read_regular_bounded(root_dir, &dep_rel, MAX_SOURCE_BYTES) {
                Ok(b) => {
                    let mut h = hasher.borrow_mut();
                    h.update(uri.as_bytes());
                    h.update(&b);
                    Ok(b)
                }
                Err(e) => {
                    if is_transient_io_error(&e) {
                        transient.set(true);
                    }
                    Err(GltfError::Io(e.to_string()))
                }
            }
        });
        if transient.get() {
            self.watcher.schedule_retry(rel, now_ms);
            return;
        }
        match parsed {
            Ok(model) => {
                let sha: [u8; 32] = hasher.into_inner().finalize().into();
                if self.last_asset_sha256.get(rel) == Some(&sha) {
                    return;
                }
                self.last_asset_sha256.insert(rel.to_owned(), sha);
                out.models_updated.push(ModelAsset {
                    id: asset_id,
                    path: rel.to_owned(),
                    model,
                });
                out.info.push(format!("Reloaded model {rel}"));
            }
            Err(err) => out.errors.push(ReloadError {
                rel_path: rel.to_owned(),
                kind: WatchKind::ModelGltf,
                message: format!("decode failed (keeping Last-Known-Good): {err}"),
            }),
        }
    }

    fn reload_texture(&mut self, rel: &str, now_ms: u64, out: &mut ReloadOutcome) {
        let Some(&asset_id) = self.asset_ids_by_path.get(rel) else {
            return;
        };
        let bytes =
            match read_regular_bounded(self.watcher.root_dir(), Path::new(rel), MAX_SOURCE_BYTES) {
                Ok(b) if b.is_empty() => {
                    self.watcher.schedule_retry(rel, now_ms);
                    return;
                }
                Ok(b) => b,
                Err(err) if is_transient_io_error(&err) => {
                    self.watcher.schedule_retry(rel, now_ms);
                    return;
                }
                Err(err) => {
                    out.errors.push(ReloadError {
                        rel_path: rel.to_owned(),
                        kind: WatchKind::TexturePng,
                        message: format!("read failed (keeping Last-Known-Good): {err}"),
                    });
                    return;
                }
            };
        // Validate PNG header/pixels cleanly before accepting.
        if let Err(err) = crate::presentation::decode_png_bounded(&bytes, rel) {
            out.errors.push(ReloadError {
                rel_path: rel.to_owned(),
                kind: WatchKind::TexturePng,
                message: format!("decode failed (keeping Last-Known-Good): {err}"),
            });
            return;
        }
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        if self.last_asset_sha256.get(rel) == Some(&sha) {
            return;
        }
        self.last_asset_sha256.insert(rel.to_owned(), sha);
        out.textures_updated.push(asset_id);
        out.info.push(format!("Reloaded texture {rel}"));
    }
}

#[derive(serde::Deserialize)]
struct GltfDepsStub {
    #[serde(default)]
    buffers: Vec<GltfUriStub>,
    #[serde(default)]
    images: Vec<GltfUriStub>,
}

#[derive(serde::Deserialize)]
struct GltfUriStub {
    uri: Option<String>,
}

fn register_gltf_deps(
    watcher: &mut AssetWatchSet,
    model_rel: &str,
    gltf_bytes: &[u8],
    dep_map: &mut HashMap<String, String>,
) {
    let Ok(parsed) = serde_json::from_slice::<GltfDepsStub>(gltf_bytes) else {
        return;
    };
    let parent = Path::new(model_rel)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(""));
    for entry in parsed.buffers.into_iter().chain(parsed.images) {
        let Some(uri) = entry.uri else { continue };
        if validate_relative_path(&uri).is_err() {
            continue;
        }
        let dep_rel = parent.join(uri).to_string_lossy().replace('\\', "/");
        if watcher.watch_rel(&dep_rel, WatchKind::ModelGltf).is_ok() {
            dep_map.insert(dep_rel, model_rel.to_owned());
        }
    }
}

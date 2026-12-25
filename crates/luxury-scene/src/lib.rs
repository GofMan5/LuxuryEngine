//! Versioned authoring documents and bounded read-only project inspection.
//! No ECS, renderer or scripts. Inspection does not write to the project.
//! Separate Windows ProjectOwner may create persistent lock metadata.
//! Presentation extraction decodes bounded PNG textures; runtime owns sprite world quads.
mod capability;
mod cook;
mod document;
mod gateway;
pub mod hot_reload;
mod migrate;
mod owner;
pub mod prefab;
mod presentation;
mod query;
pub mod rules;
pub use cook::{CookSummary, cook_project_cache};
pub use document::{
    AssetBinding, AssetDefinition, Atmosphere3DDocument, AudioBus3D, AudioEmitter3DDocument,
    Body3DDocument, Camera3DDocument, Collider, ColliderShape3D, DEFAULT_ORIGIN_SHIFT_THRESHOLD_M,
    Entity, Gameplay, GameplayCamera, LightDocument, MAX_AUDIO_EMITTERS, MAX_BODY_TAGS,
    MAX_MANIFEST_BYTES, MAX_PARTICLE_EMITTERS, MAX_PATROL_WAYPOINTS, MAX_SCENE_BYTES,
    MAX_SCENE_LIGHTS, MAX_TAG_BYTES, MAX_TERRAIN_GRID_DIM, MAX_TERRAIN_LAYERS, MAX_WATER_VOLUMES,
    Mover3DDocument, ParticleEmitter3DDocument, PhysicsMaterialPreset, ProjectManifest,
    SCENE_SCHEMA_VERSION, Scene, Scene3D, SceneLight3DDocument, SceneLightKind3D, Sprite,
    TerrainDocument, TerrainLayerMaterial, Transform, Trigger, Trigger3DDocument,
    TriggerActionDocument, TriggerKind, Uuid, WaterVolumeDocument, WorldOrigin3DDocument,
    default_identity_quat, default_true, default_unit_scale, validate_air_density,
    validate_body_physics, validate_body3d_rotation, validate_body3d_scale, validate_extents,
    validate_light, validate_mover, validate_name, validate_point, validate_relative_path,
    validate_tags,
};
pub use gateway::{
    Actor, ApplyReceipt, Body3DInput, Camera3DInput, CommandGateway, CommandScope, EntityInput,
    GatewayError, Grant, LightInput, MAX_BATCH_OPERATIONS, MAX_IDEMPOTENCY_ENTRIES, MAX_UNDO_BYTES,
    MAX_UNDO_ENTRIES, Operation, PlaySession, SaveReceipt, Trigger3DInput, UndoReceipt,
};
pub use hot_reload::{
    AssetWatchSet, DEFAULT_DEBOUNCE, ProjectHotReloader, ReloadError, ReloadOutcome,
    SceneChangeEvent, SceneReloadAction, WatchKind, is_ignored_watch_path, is_transient_io_error,
};
pub use luxury_assets::{
    Animation, Channel, ChannelValues, GltfError, Interpolation, Node, NodeTrs, Primitive, Skin,
    StaticModel, TrsPath, WavAsset, WavError, blend_poses, load_gltf, load_gltf_with, load_wav,
    load_wav_from_bytes,
};
pub use migrate::{MigrationReport, migrate_project_on_disk, migrate_scene_to};
pub use owner::{OwnerError, ProjectOwner};
pub use prefab::{
    PrefabDocument, PrefabFieldOverride, PrefabInstanceDocument, derive_instance_child_id,
    instantiate_prefab, propagate_prefab_edit,
};
pub use presentation::{TextureCatalog, TexturePixels, load_texture_catalog, texture_catalog};
pub use query::{
    Body3DView, DEFAULT_PAGE_ITEMS, EntityFilter, EntityPage, EntityView, MAX_PAGE_ITEMS,
    PageCursor, QueryError, Scene3DItems, Scene3DKind, Scene3DPage, Scene3DPageCursor,
    Scene3DPageOwned, Scene3DSummary, SceneSnapshot, Trigger3DView,
};
pub use rules::{
    MAX_ACTIONS_PER_RULE, MAX_ACTIONS_PER_TICK, MAX_RULES, MAX_RULES_BYTES, RULES_FILE_NAME,
    RULES_SCHEMA_VERSION, RuleAction, RuleDef, RuleOwnedTargets, RuleTrigger, RulesDocument,
    load_optional_rules, parse_and_validate_rules_bytes, read_optional_rules_bytes, rules_sha256,
};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(crate) const MANIFEST_FILE: &str = "luxury.project.json";
const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;

/// Validated authoring DTOs with public editable fields, not a project lock.
/// Use SceneSnapshot for privately owned, revalidated immutable query data.
#[derive(Debug)]
pub struct LoadedProject {
    pub manifest: ProjectManifest,
    pub scene: Scene,
    /// Every .gltf asset, imported and validated, in manifest order.
    pub models: Vec<ModelAsset>,
    /// Every .wav audio asset, imported and validated, in manifest order.
    pub audio: Vec<AudioAsset>,
}

/// An imported PCM WAV audio asset of the project.
#[derive(Debug, Clone)]
pub struct AudioAsset {
    pub id: Uuid,
    /// Project-relative path as declared in the manifest.
    pub path: String,
    pub wav: WavAsset,
}

/// Inspects a quiescent local project without initializing GPU or executing data.
/// Rejects observed links/reparse points and nonregular/oversized input files.
/// Path checks are not a race-free sandbox against a concurrent hostile writer;
/// MCP hosting must add verified handle-relative access and owner locking first.
pub(crate) fn with_path_context(label: &str, rel_path: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{label} '{rel_path}': {error}"))
}

pub fn load_project(root: &Path) -> io::Result<LoadedProject> {
    reject_links(root)?;
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(invalid("Project root must be a directory"));
    }
    let manifest_bytes = read_document(&root.join(MANIFEST_FILE), MAX_MANIFEST_BYTES)
        .map_err(|e| with_path_context("Manifest", MANIFEST_FILE, e))?;
    let manifest = ProjectManifest::parse(&manifest_bytes)
        .map_err(|e| with_path_context("Manifest", MANIFEST_FILE, e))?;
    let scene_path = resolve(&root, &manifest.startup_scene)
        .map_err(|e| with_path_context("Scene", &manifest.startup_scene, e))?;
    let scene_bytes = read_document(&scene_path, MAX_SCENE_BYTES)
        .map_err(|e| with_path_context("Scene", &manifest.startup_scene, e))?;
    let scene = Scene::parse(&scene_bytes, &manifest)
        .map_err(|e| with_path_context("Scene", &manifest.startup_scene, e))?;
    struct PendingGltf {
        id: Uuid,
        asset_path: String,
        bytes: Vec<u8>,
    }

    let mut pending_gltfs = Vec::new();
    let mut audio = Vec::new();
    for asset in &manifest.assets {
        let path =
            resolve(&root, &asset.path).map_err(|e| with_path_context("Asset", &asset.path, e))?;
        let metadata =
            fs::metadata(&path).map_err(|e| with_path_context("Asset", &asset.path, e))?;
        if !metadata.is_file() || metadata.len() > MAX_SOURCE_BYTES {
            return Err(invalid(format!(
                "Asset '{}': must be a regular file of at most 16 MiB",
                asset.path
            )));
        }
        // A glTF asset is imported, not just checked for existence: a file
        // outside the documented static subset fails project loading with
        // the importer's diagnosis instead of loading as an empty model.
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gltf"))
        {
            let bytes = fs::read(&path).map_err(|e| with_path_context("Asset", &asset.path, e))?;
            pending_gltfs.push(PendingGltf {
                id: asset.id,
                asset_path: asset.path.clone(),
                bytes,
            });
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        {
            let bytes = fs::read(&path).map_err(|e| with_path_context("Asset", &asset.path, e))?;
            let wav = luxury_assets::load_wav_from_bytes(&bytes)
                .map_err(|e| invalid(format!("Audio asset '{}' failed decode: {e}", asset.path)))?;
            audio.push(AudioAsset {
                id: asset.id,
                path: asset.path.clone(),
                wav,
            });
        }
    }

    let root_dir = cook::path_root_dir(&root)?;
    let decoded = luxury_core::parallel_scope_map(&pending_gltfs, 1, |_, job| {
        // Strictly capability-scoped: never fall back to raw std::fs::File::open
        // when cap_std / reparse / URI checks reject a glTF dependency.
        let model =
            cook::load_gltf_or_cached_from_dir(&root_dir, job.id, &job.asset_path, &job.bytes)?;
        Ok::<ModelAsset, io::Error>(ModelAsset {
            id: job.id,
            path: job.asset_path.clone(),
            model,
        })
    });
    let mut models = Vec::with_capacity(decoded.len());
    for entry in decoded {
        models.push(entry?);
    }
    // Every binding must name an imported node that draws something, so a
    // project that opens is a project the standalone can render: the
    // document validator checks the asset against the manifest, this
    // checks the node against the imported model.
    if let Some(scene3d) = &scene.scene3d {
        for body in &scene3d.bodies {
            let Some(binding) = &body.asset else {
                continue;
            };
            let draws = models
                .iter()
                .find(|asset| asset.id == binding.asset_id)
                .is_some_and(|asset| asset.model.node_has_geometry(binding.node));
            if !draws {
                return Err(invalid(format!(
                    "scene3d body {:?} binds node {} of asset {}, which has no geometry to draw",
                    body.name, binding.node, binding.asset_id
                )));
            }
        }
    }
    Ok(LoadedProject {
        manifest,
        scene,
        models,
        audio,
    })
}

/// A glTF asset of the project, imported by [luxury_assets::load_gltf].
#[derive(Debug)]
pub struct ModelAsset {
    pub id: Uuid,
    /// Project-relative path as declared in the manifest.
    pub path: String,
    pub model: luxury_assets::StaticModel,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn resolve(root: &Path, relative: &str) -> io::Result<PathBuf> {
    validate_relative_path(relative)?;
    let path = root.join(relative);
    reject_links(&path)?;
    let canonical = path.canonicalize()?;
    if !canonical.starts_with(root) {
        return Err(invalid("Project path escapes root"));
    }
    Ok(canonical)
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes junctions, not just symlinks.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn reject_links(path: &Path) -> io::Result<()> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        // A Windows prefix (notably \\?\C:) is not an openable root by itself.
        if matches!(component, std::path::Component::Prefix(_)) {
            continue;
        }
        if is_link(&fs::symlink_metadata(&prefix)?) {
            return Err(invalid("Project path contains a link/reparse point"));
        }
    }
    Ok(())
}

fn read_document(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    reject_links(path)?;
    // Reject observed FIFOs/devices before open, which could otherwise block.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("Document must be a regular file"));
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) || metadata.len() > limit as u64 {
        return Err(invalid(
            "Document must be a regular file within its byte limit",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Document exceeded its byte limit while reading"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "luxury-scene-tests-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        for name in [MANIFEST_FILE, "main.scene.json", "checker.png"] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../samples/sprite-project")
                    .join(name),
                dir.join(name),
            )
            .unwrap();
        }
        dir
    }

    #[test]
    fn fixture_load_roundtrip_and_file_failures() {
        let root = fixture();
        let loaded = load_project(&root).unwrap();
        assert_eq!(loaded.scene.entities.len(), 1);
        assert_eq!(loaded.manifest.assets.len(), 1);
        let roundtrip = Scene::parse(
            &loaded.scene.to_json(&loaded.manifest).unwrap(),
            &loaded.manifest,
        )
        .unwrap();
        assert_eq!(roundtrip, loaded.scene);
        fs::write(
            root.join("main.scene.json"),
            vec![b' '; MAX_SCENE_BYTES + 1],
        )
        .unwrap();
        assert!(load_project(&root).is_err());
        fs::write(
            root.join("main.scene.json"),
            loaded.scene.to_json(&loaded.manifest).unwrap(),
        )
        .unwrap();
        fs::rename(root.join("checker.png"), root.join("checker.saved")).unwrap();
        let missing_err = load_project(&root).unwrap_err();
        assert_eq!(missing_err.kind(), io::ErrorKind::NotFound);
        assert!(
            missing_err.to_string().contains("checker.png"),
            "missing asset error lost path context: {missing_err}"
        );
        fs::create_dir(root.join("checker.png")).unwrap();
        let dir_err = load_project(&root).unwrap_err();
        assert!(
            dir_err.to_string().contains("checker.png"),
            "non-file asset error lost path context: {dir_err}"
        );
        // Retain the small test directory, never delete a computed path.
    }

    #[cfg(unix)]
    #[test]
    fn rejects_observed_symlink_asset() {
        use std::os::unix::fs::symlink;
        let root = fixture();
        fs::rename(root.join("checker.png"), root.join("checker.saved")).unwrap();
        symlink(root.join("checker.saved"), root.join("checker.png")).unwrap();
        assert!(load_project(&root).is_err());
    }

    /// The shipped glTF sample loads as a project and its model is imported,
    /// not merely checked for existence.
    #[test]
    fn gltf_sample_project_imports_its_model() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let root = root.canonicalize().expect("the shipped glTF sample");
        let loaded = load_project(&root).unwrap();
        assert_eq!(loaded.models.len(), 2, "two glTF assets in the manifest");
        let model = &loaded.models[0];
        assert_eq!(model.path, "assets/triangle.gltf");
        assert_eq!(model.model.roots, vec![0]);
        let primitive = &model.model.meshes[0].primitives[0];
        assert_eq!(primitive.positions.len(), 3);
        assert_eq!(primitive.indices, vec![0, 1, 2]);
        assert_eq!(primitive.normals[0].z, 1.0);
        assert_eq!(primitive.base_color, Some(0));
        assert_eq!(model.model.images[0].width, 2);
        assert_eq!(model.model.images[0].height, 2);
        // The second asset: a mesh-less container with two mesh children,
        // sharing the first one's buffer and texture.
        let twin = &loaded.models[1];
        assert_eq!(twin.path, "assets/twin.gltf");
        assert_eq!(twin.model.nodes.len(), 3);
        assert_eq!(twin.model.nodes[0].mesh, None, "a container node");
        assert_eq!(twin.model.nodes[0].children, vec![1, 2]);
        assert_eq!(twin.model.nodes[1].mesh, Some(0));
        assert_eq!(twin.model.nodes[2].mesh, Some(0));
        assert_eq!(twin.model.meshes[0].primitives.len(), 1);
        // The 3D scene still loads alongside the asset (it has 3D bodies, not
        // 2D entities).
        assert!(loaded.scene.scene3d.is_some());
    }

    /// A glTF asset outside the supported subset (a glTF camera) fails
    /// project loading with the importer's diagnosis; it never loads as an
    /// empty model. (Skins and LINEAR clips are imported since M7-28/29;
    /// glTF cameras are not — the scene owns the camera.)
    #[test]
    fn gltf_asset_outside_the_subset_fails_project_loading() {
        let root = fixture();
        let manifest = fs::read_to_string(root.join(MANIFEST_FILE)).unwrap();
        let mut manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        manifest["assets"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e5f",
                "path": "camera.gltf"
            }));
        fs::write(
            root.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join("camera.gltf"),
            br#"{"asset":{"version":"2.0"},"cameras":[{"type":"perspective"}]}"#,
        )
        .unwrap();
        let error = load_project(&root).unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains("camera.gltf is not importable")
                && text.contains("GLTF_UNSUPPORTED cameras"),
            "{text}"
        );
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
}

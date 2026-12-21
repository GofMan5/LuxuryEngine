//! Capability-scoped project reads and single-document replacement for the owner.
//! Directory components are opened nofollow and checked for reparse attributes.
//! On Windows the capability library uses paths for some operations, including
//! rename; retained directory handles narrow races but do not make this a
//! sandbox or protect against hostile same-account writers (see SECURITY.md).
use crate::{
    AudioAsset, LoadedProject, MANIFEST_FILE, MAX_MANIFEST_BYTES, MAX_SCENE_BYTES,
    MAX_SOURCE_BYTES, ModelAsset, ProjectManifest, Scene, invalid,
};
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt as _, OpenOptionsFollowExt};
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    path::{Component, Path},
};

/// One retained project-root directory capability. Dropping it closes the root
/// handle; document reads cannot escape the directory it was opened for.
pub(crate) struct ProjectDirectory {
    dir: Dir,
}

impl ProjectDirectory {
    /// Takes ownership of a directory handle opened without `FILE_SHARE_DELETE`.
    #[cfg(any(windows, test))]
    pub(crate) fn from_directory_handle(handle: std::fs::File) -> Self {
        Self {
            dir: Dir::from_std_file(handle),
        }
    }

    /// Opens the persistent owner sentinel through the same root capability.
    /// Creates it when absent; never truncates. The handle is returned as a
    /// standard file so the caller can take the OS lock.
    #[cfg(any(windows, test))]
    pub(crate) fn open_owner_lock(&self) -> io::Result<std::fs::File> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        options.follow(FollowSymlinks::No);
        #[cfg(windows)]
        {
            use cap_std::fs::OpenOptionsExt;
            const SHARE_READ_WRITE: u32 = 0x1 | 0x2; // No FILE_SHARE_DELETE.
            options.share_mode(SHARE_READ_WRITE);
        }
        let lock = self.dir.open_with(".luxury-owner.lock", &options)?;
        let metadata = lock.metadata()?;
        if !metadata.is_file() || is_reparse(&metadata) {
            return Err(invalid(
                "Owner lock must be a nonlinked regular file in the project root",
            ));
        }
        Ok(lock.into_std())
    }

    pub(crate) fn load(&self) -> io::Result<LoadedProject> {
        self.load_with_saver().map(|(loaded, _)| loaded)
    }

    /// Parses the manifest and startup scene and verifies asset metadata. The
    /// scene baseline is taken from the same open file and bounded bytes as the
    /// parsed scene; no second lookup is allowed to bless a replacement.
    pub(crate) fn load_with_saver(&self) -> io::Result<(LoadedProject, SceneSaver)> {
        let (file, metadata) = self
            .open_regular(Path::new(MANIFEST_FILE))
            .map_err(|e| crate::with_path_context("Manifest", MANIFEST_FILE, e))?;
        let manifest_bytes = read_bounded(&file, &metadata, MAX_MANIFEST_BYTES)
            .map_err(|e| crate::with_path_context("Manifest", MANIFEST_FILE, e))?;
        let manifest = ProjectManifest::parse(&manifest_bytes)
            .map_err(|e| crate::with_path_context("Manifest", MANIFEST_FILE, e))?;
        reject_declared_backup_collision(&manifest)?;
        let (parent, name) = open_parent(&self.dir, Path::new(&manifest.startup_scene))
            .map_err(|e| crate::with_path_context("Scene", &manifest.startup_scene, e))?;
        let name = name.to_owned();
        let (file, metadata) = open_regular_at(&parent.dir, &name)
            .map_err(|e| crate::with_path_context("Scene", &manifest.startup_scene, e))?;
        let bytes = read_bounded(&file, &metadata, MAX_SCENE_BYTES)
            .map_err(|e| crate::with_path_context("Scene", &manifest.startup_scene, e))?;
        let scene = Scene::parse(&bytes, &manifest)
            .map_err(|e| crate::with_path_context("Scene", &manifest.startup_scene, e))?;
        // Assets are verified handle-relative: no path is resolved outside
        // the checked directory, so a .gltf asset's own buffers and images
        // are read through the same open_regular policy as everything else.
        let mut models = Vec::new();
        let mut audio = Vec::new();
        for asset in &manifest.assets {
            let (file, metadata) = self
                .open_regular(Path::new(&asset.path))
                .map_err(|e| crate::with_path_context("Asset", &asset.path, e))?;
            if metadata.len() > MAX_SOURCE_BYTES {
                return Err(invalid(format!(
                    "Asset '{}': must be a regular file of at most 16 MiB",
                    asset.path
                )));
            }
            if Path::new(&asset.path)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gltf"))
            {
                let json = read_bounded(&file, &metadata, MAX_SOURCE_BYTES as usize)?;
                let model = crate::cook::load_gltf_or_cached_from_dir(
                    &self.dir,
                    asset.id,
                    &asset.path,
                    &json,
                )?;
                models.push(ModelAsset {
                    id: asset.id,
                    path: asset.path.clone(),
                    model,
                });
            } else if Path::new(&asset.path)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
            {
                let wav_bytes = read_bounded(&file, &metadata, MAX_SOURCE_BYTES as usize)?;
                let wav = luxury_assets::load_wav_from_bytes(&wav_bytes).map_err(|e| {
                    invalid(format!("Audio asset {} failed decode: {e}", asset.path))
                })?;
                audio.push(AudioAsset {
                    id: asset.id,
                    path: asset.path.clone(),
                    wav,
                });
            }
        }
        let saver = SceneSaver {
            parent,
            name,
            digest: sha256(&bytes),
            identity: file_identity(&metadata),
            #[cfg(test)]
            fail_once: None,
        };
        Ok((
            LoadedProject {
                manifest,
                scene,
                models,
                audio,
            },
            saver,
        ))
    }

    fn open_regular(&self, relative: &Path) -> io::Result<(File, Metadata)> {
        let (parent, name) = open_parent(&self.dir, relative)?;
        open_regular_at(&parent.dir, name)
    }

    /// Restores the startup scene from `<name>.bak` when the live document is
    /// missing. The manifest is read first and the backup is parsed with it,
    /// so only a complete, loadable scene is ever restored.
    pub(crate) fn recover_startup_backup(&self) -> io::Result<()> {
        let (file, metadata) = self.open_regular(Path::new(MANIFEST_FILE))?;
        let manifest =
            ProjectManifest::parse(&read_bounded(&file, &metadata, MAX_MANIFEST_BYTES)?)?;
        reject_declared_backup_collision(&manifest)?;
        let (parent, name) = open_parent(&self.dir, Path::new(&manifest.startup_scene))?;
        let name = name.to_owned();
        // No live bytes to bind a digest to: a zero digest never matches a
        // real file, so the saver only trusts what recovery itself installs.
        let mut saver = SceneSaver {
            parent,
            name,
            digest: [0; 32],
            identity: (0, 0),
            #[cfg(test)]
            fail_once: None,
        };
        saver
            .recover_backup(&manifest)
            .map_err(|error| match error {
                SaveError::Io(error) => error,
                SaveError::Conflict | SaveError::UnsafeTarget => {
                    invalid("Scene backup could not be restored")
                }
            })
    }
}

/// Reserve the same-directory backup name for owner-managed persistence.
/// This is a portable lexical check for declared inputs, not a filesystem
/// alias test or an inventory of transitive import resources.
fn reject_declared_backup_collision(manifest: &ProjectManifest) -> io::Result<()> {
    let backup = format!("{}.bak", manifest.startup_scene).to_uppercase();
    if manifest
        .assets
        .iter()
        .any(|asset| asset.path.to_uppercase() == backup)
    {
        return Err(invalid(
            "Declared asset path collides with the scene backup",
        ));
    }
    Ok(())
}

/// Result of a protected single-document replace.
#[derive(Debug)]
pub(crate) enum SaveError {
    /// The file changed since the digest captured by the owner.
    Conflict,
    /// The target has multiple hard links, or an observed reparse point.
    UnsafeTarget,
    Io(io::Error),
}
impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict => f.write_str("scene file changed since the last load or save"),
            Self::UnsafeTarget => f.write_str("scene file has an unsafe link layout"),
            Self::Io(error) => write!(f, "scene save failed: {error}"),
        }
    }
}
impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}
impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Single-document saver bound to a checked directory and one file name for
/// the whole authoring lease. No caller-supplied paths or unchecked baseline.
pub(crate) struct SceneSaver {
    parent: CheckedParent,
    name: OsString,
    digest: [u8; 32],
    identity: (u64, u64),
    #[cfg(test)]
    pub(crate) fail_once: Option<SaveFault>,
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveFault {
    BeforeInstall,
    DirectoryFlush,
}

pub(crate) struct InstalledScene {
    pub(crate) digest: [u8; 32],
    pub(crate) durability_confirmed: bool,
}

impl SceneSaver {
    /// Same-directory replace after identity/link/digest checks. This is not
    /// compare-and-swap with an external writer.
    ///
    /// The previous good version is kept as `<name>.bak` by a same-directory
    /// rename before the staging file takes the name. The two renames are not
    /// one atomic step. In the normal filesystem namespace, the old live file
    /// is under `.bak` between the renames and the new file is live after both.
    /// [`Self::recover_backup`] can restore a missing live file explicitly.
    /// This ordering alone provides no guarantees about sudden power loss.
    pub(crate) fn save(&mut self, bytes: &[u8]) -> Result<InstalledScene, SaveError> {
        if bytes.len() > MAX_SCENE_BYTES {
            return Err(invalid("Serialized scene exceeded its byte limit").into());
        }
        self.check_target()?;
        #[cfg(test)]
        let fault = self.fail_once.take();
        let dir = &self.parent.dir;
        let (staging, mut file) = create_stage(dir)?;
        let backup = self.backup_name();
        let mut restore_outgoing = false;
        let result = (|| -> Result<(u64, u64), SaveError> {
            file.write_all(bytes)?;
            file.flush()?;
            file.sync_data()?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || is_reparse(&metadata) || metadata.nlink() != 1 {
                return Err(SaveError::UnsafeTarget);
            }
            let identity = file_identity(&metadata);
            // Recheck just before rename (not an atomic test-and-replace).
            self.check_target()?;
            drop(file); // Windows staging handle denies share-delete.
            // Keep the outgoing version. A stale backup from an interrupted
            // earlier save is replaced: it is no longer the newest good copy.
            match dir.symlink_metadata(&backup) {
                Ok(metadata)
                    if metadata.is_file() && !is_reparse(&metadata) && metadata.nlink() == 1 =>
                {
                    dir.remove_file(&backup)?;
                }
                Ok(_) => return Err(SaveError::UnsafeTarget),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            dir.rename(&self.name, dir, &backup)?;
            restore_outgoing = true;
            #[cfg(test)]
            if fault == Some(SaveFault::BeforeInstall) {
                return Err(
                    io::Error::other("injected failure before installing the scene").into(),
                );
            }
            dir.rename(&staging, dir, &self.name)?;
            Ok(identity)
        })();
        // The closure owns and drops the file on every exit. All post-create
        // errors use this cleanup path, including failed rechecks or rename.
        let identity = match result {
            Ok(identity) => identity,
            Err(error) => {
                let _ = dir.remove_file(&staging); // Best effort if the OS refuses cleanup.
                // Only restore a backup moved by this call, and only if the
                // live name is actually absent. An unreadable entry is not absent.
                if restore_outgoing
                    && matches!(dir.symlink_metadata(&self.name), Err(error) if error.kind() == io::ErrorKind::NotFound)
                {
                    let _ = dir.rename(&backup, dir, &self.name);
                }
                return Err(error);
            }
        };
        // The new live name is installed. Even if the directory cannot be
        // flushed, track it as the current baseline rather than claiming the
        // old file is still live or rotating the backup again on replay.
        self.identity = identity;
        self.digest = sha256(bytes);
        #[cfg(test)]
        let durability_confirmed =
            fault != Some(SaveFault::DirectoryFlush) && flush_directory(dir).is_ok();
        #[cfg(not(test))]
        let durability_confirmed = flush_directory(dir).is_ok();
        Ok(InstalledScene {
            digest: self.digest,
            durability_confirmed,
        })
    }

    fn backup_name(&self) -> OsString {
        let mut backup = self.name.clone();
        backup.push(".bak");
        backup
    }

    /// Restores the document from its backup after an interrupted save left
    /// the live name missing or unreadable. The backup must itself parse as a
    /// valid scene for this manifest, so a corrupt or foreign `.bak` is never
    /// installed over the project. On success the saver tracks the restored
    /// file; the caller must reload the scene from it.
    pub(crate) fn recover_backup(&mut self, manifest: &ProjectManifest) -> Result<(), SaveError> {
        let backup = self.backup_name();
        let dir = &self.parent.dir;
        match open_regular_at(dir, &self.name) {
            Ok(_) => {
                return Err(invalid("Scene document is present; recovery is not needed").into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let (file, metadata) = open_regular_at(dir, &backup)?;
        if metadata.nlink() != 1 {
            return Err(SaveError::UnsafeTarget);
        }
        let bytes = read_bounded(&file, &metadata, MAX_SCENE_BYTES)?;
        // Validate before touching the live name: the backup is only trusted
        // if it is a complete scene this project can load.
        Scene::parse(&bytes, manifest)?;
        drop(file);
        dir.rename(&backup, dir, &self.name)?;
        let (_, metadata) = open_regular_at(dir, &self.name)?;
        self.identity = file_identity(&metadata);
        self.digest = sha256(&bytes);
        Ok(())
    }

    fn check_target(&self) -> Result<(), SaveError> {
        let (target, metadata) = match open_regular_at(&self.parent.dir, &self.name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SaveError::Conflict);
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                return Err(SaveError::UnsafeTarget);
            }
            result => result?,
        };
        if metadata.nlink() != 1 {
            return Err(SaveError::UnsafeTarget);
        }
        if file_identity(&metadata) != self.identity
            || sha256(&read_bounded(&target, &metadata, MAX_SCENE_BYTES)?) != self.digest
        {
            return Err(SaveError::Conflict);
        }
        Ok(())
    }
}

fn create_stage(dir: &Dir) -> io::Result<(String, File)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    options.follow(FollowSymlinks::No);
    #[cfg(windows)]
    {
        use cap_std::fs::OpenOptionsExt;
        const SHARE_READ: u32 = 0x1; // Deny other write/delete opens while staging.
        options.share_mode(SHARE_READ);
    }
    for attempt in 0..16 {
        let name = format!(".luxury-stage-{attempt}");
        match dir.open_with(&name, &options) {
            Ok(file) => return Ok((name, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(invalid("Could not reserve a unique staging file name"))
}

/// Flushes a directory's metadata after renames so they survive a crash.
/// The capability directory itself is read-only; the flush needs a handle with
/// write access to the same directory, opened relative to the capability.
#[cfg(windows)]
fn flush_directory(dir: &Dir) -> io::Result<()> {
    use cap_std::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    // FILE_FLAG_BACKUP_SEMANTICS: open the directory itself, not a child.
    // Share everything: this handle only flushes, it must not block others.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    options.custom_flags(BACKUP_SEMANTICS);
    options.share_mode(0x1 | 0x2 | 0x4);
    let handle = dir.open_with(".", &options)?;
    let metadata = handle.metadata()?;
    if !metadata.is_dir() {
        return Err(invalid("Flush target is not a directory"));
    }
    handle.into_std().sync_all()
}

#[cfg(not(windows))]
fn flush_directory(dir: &Dir) -> io::Result<()> {
    // Other platforms are not a supported authoring target yet; nothing is
    // claimed about their directory durability.
    let _ = dir;
    Ok(())
}

struct CheckedParent {
    dir: Dir,
    // cap-std's Windows directory opens deny share-delete. Holding the whole
    // checked chain prevents ordinary reparenting via an intermediate folder.
    _ancestors: Vec<Dir>,
}

fn open_parent<'a>(root: &Dir, relative: &'a Path) -> io::Result<(CheckedParent, &'a OsStr)> {
    let components = validated_components(relative)?;
    let (&name, parents) = components
        .split_last()
        .ok_or_else(|| invalid("Project path is empty"))?;
    let mut dir = root.try_clone()?;
    let mut ancestors = Vec::with_capacity(parents.len());
    for &parent in parents {
        let next = dir.open_dir_nofollow(parent)?;
        reject_reparse(&next.dir_metadata()?)?;
        ancestors.push(dir);
        dir = next;
    }
    Ok((
        CheckedParent {
            dir,
            _ancestors: ancestors,
        },
        name,
    ))
}

fn open_regular_at(dir: &Dir, name: &OsStr) -> io::Result<(File, Metadata)> {
    let mut options = OpenOptions::new();
    options.read(true);
    options.follow(FollowSymlinks::No);
    let file = dir.open_with(name, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_reparse(&metadata) {
        return Err(invalid("Project document must be a nonlinked regular file"));
    }
    Ok((file, metadata))
}

fn read_bounded(file: &File, metadata: &Metadata, limit: usize) -> io::Result<Vec<u8>> {
    if metadata.len() > limit as u64 {
        return Err(invalid("Document exceeded its byte limit"));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Document exceeded its byte limit while reading"));
    }
    Ok(bytes)
}

fn file_identity(metadata: &Metadata) -> (u64, u64) {
    // Only call with metadata from an open file handle. This compares the
    // available volume serial and 64-bit file index, not filesystem trust.
    (metadata.dev(), metadata.ino())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let output = hasher.finalize();
    let mut digest = [0_u8; 32];
    digest.copy_from_slice(&output);
    digest
}

/// Rejects absolute, `.`/`..` and prefix components; only normal components are
/// accepted, so the capability walk cannot be redirected by path syntax.
fn validated_components(relative: &Path) -> io::Result<Vec<&OsStr>> {
    if relative.as_os_str().is_empty() {
        return Err(invalid("Project path is empty"));
    }
    let mut components = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name),
            _ => {
                return Err(invalid(
                    "Project path must be relative and contain only normal components",
                ));
            }
        }
    }
    Ok(components)
}

fn reject_reparse(metadata: &cap_std::fs::Metadata) -> io::Result<()> {
    if is_reparse(metadata) {
        return Err(invalid("Project path contains a link/reparse point"));
    }
    Ok(())
}

/// Windows reparse points include junctions as well as symlinks; `is_symlink`
/// alone is insufficient, so inspect the attributes reported for the open handle.
#[cfg(windows)]
fn is_reparse(metadata: &cap_std::fs::Metadata) -> bool {
    use cap_std::fs::MetadataExt as _;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(metadata: &cap_std::fs::Metadata) -> bool {
    metadata.is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::process::Command;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "luxury-capability-{}-{}-{}",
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

    fn open(root: &Path) -> ProjectDirectory {
        ProjectDirectory::from_directory_handle(
            Dir::open_ambient_dir(root, cap_std::ambient_authority())
                .unwrap()
                .into_std_file(),
        )
    }

    #[test]
    fn loads_manifest_scene_and_assets_through_one_capability() {
        let root = fixture();
        let project = open(&root);
        let loaded = project.load().unwrap();
        assert_eq!(loaded.scene.entities.len(), 1);
        assert_eq!(loaded.manifest.assets.len(), 1);
        // The lock is created through the same root capability, never widened.
        let lock = project.open_owner_lock().unwrap();
        assert!(root.join(".luxury-owner.lock").is_file());
        drop(lock);
        let lock = project.open_owner_lock().unwrap();
        assert_eq!(lock.metadata().unwrap().len(), 0);
        // Retain the small test directory, never delete a computed path.
    }

    #[test]
    fn rejects_traversal_absolute_and_missing_components() {
        let root = fixture();
        let project = open(&root);
        for path in [
            Path::new("../main.scene.json"),
            Path::new("sub/../main.scene.json"),
            Path::new("C:/Windows/win.ini"),
            Path::new(""),
        ] {
            assert!(project.open_regular(path).is_err(), "{path:?}");
        }
        fs::write(
            root.join(MANIFEST_FILE),
            br#"{"schema_version":1,"project_id":"588b7ee6-836d-4730-bf26-6d6198ced761","name":"Traversal","startup_scene":"../main.scene.json","assets":[]}"#,
        )
        .unwrap();
        assert!(project.load().is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_components_and_final_links_without_following_them() {
        let root = fixture();
        let outside = root.with_extension("outside");
        fs::create_dir(&outside).unwrap();
        fs::copy(root.join("checker.png"), outside.join("checker.png")).unwrap();
        let project = open(&root);
        assert!(project.load().is_ok());

        let alias = root.join("alias");
        let output = Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&alias)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            project
                .open_regular(Path::new("alias/checker.png"))
                .is_err()
        );

        let final_link = root.join("final-link.png");
        let output = Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&final_link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(project.open_regular(Path::new("final-link.png")).is_err());
        // Retain known TEMP paths; no deletion of links/targets.
    }
}

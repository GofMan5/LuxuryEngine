//! Project scaffolding (`New Empty 3D Project`) and standalone `.zip` export
//! (`luxury.project.json`, `scene.json`, declared assets, optional `luxury-player.exe`).
use luxury_scene::{
    Atmosphere3DDocument, Body3DDocument, Camera3DDocument, ColliderShape3D, LightDocument,
    ProjectManifest, SCENE_SCHEMA_VERSION, Scene, Scene3D, Uuid, load_project,
};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Summary returned after writing a standalone build archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub archive_path: PathBuf,
    pub entry_count: usize,
    pub archive_bytes: u64,
    pub bundled_player: bool,
}

/// Scaffolds a clean Schema 11 empty 3D project (`Floor`, active capsule
/// `Player`, authored camera, directional light, and atmosphere) inside `dir`.
pub fn create_empty_3d_project(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.trim().is_empty() {
        return Err("project name must not be empty".to_owned());
    }
    fs::create_dir_all(dir.join("assets"))
        .map_err(|e| format!("failed to create project assets directory: {e}"))?;

    let project_id = Uuid::new_v4();
    let scene_id = Uuid::new_v4();
    let player_id = Uuid::new_v4();
    let floor_id = Uuid::new_v4();

    let manifest = ProjectManifest {
        schema_version: 1,
        project_id,
        name: name.trim().to_owned(),
        startup_scene: "scene.json".to_owned(),
        assets: Vec::new(),
    };
    let manifest_json = manifest
        .to_json()
        .map_err(|e| format!("failed to serialize luxury.project.json: {e}"))?;

    let scene = Scene {
        schema_version: SCENE_SCHEMA_VERSION,
        id: scene_id,
        name: "Main3D".to_owned(),
        entities: Vec::new(),
        gameplay: None,
        scene3d: Some(Scene3D {
            character: player_id,
            speed: 5.0,
            gravity: 9.80665,
            bodies: vec![
                Body3DDocument {
                    id: floor_id,
                    name: "Floor".to_owned(),
                    half_extents: [12.0, 0.5, 12.0],
                    center: [0.0, -0.5, 0.0],
                    dynamic: false,
                    asset: None,
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    scale: [1.0, 1.0, 1.0],
                    shape: ColliderShape3D::Box,
                    active: true,
                    tags: vec!["floor".to_owned()],
                    mover: None,
                    material: Some(luxury_scene::PhysicsMaterialPreset::Concrete),
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
                Body3DDocument {
                    id: player_id,
                    name: "Player".to_owned(),
                    half_extents: [0.4, 0.9, 0.4],
                    center: [0.0, 0.95, 0.0],
                    dynamic: true,
                    asset: None,
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    scale: [1.0, 1.0, 1.0],
                    shape: ColliderShape3D::Capsule,
                    active: true,
                    tags: vec!["player".to_owned()],
                    mover: None,
                    material: Some(luxury_scene::PhysicsMaterialPreset::Character),
                    mass_kg: Some(75.0),
                    restitution: None,
                    friction: None,
                },
            ],
            triggers: Vec::new(),
            camera: Some(Camera3DDocument {
                fov_y: std::f32::consts::FRAC_PI_3,
                near: 0.1,
                far: 200.0,
                eye: [0.0, 3.6, 8.5],
                forward: [0.0, -0.25, -0.968],
                up: [0.0, 1.0, 0.0],
            }),
            light: Some(LightDocument {
                direction: [0.3, -1.0, -0.4],
            }),
            lights: Vec::new(),
            atmosphere: Some(Atmosphere3DDocument::default()),
            audio_emitters: Vec::new(),
            particle_emitters: Vec::new(),
            air_density: None,
            world_origin: None,
            terrain: None,
            waters: Vec::new(),
        }),
    };
    let scene_json = scene
        .to_json(&manifest)
        .map_err(|e| format!("failed to serialize scene.json: {e}"))?;

    fs::write(dir.join("luxury.project.json"), manifest_json)
        .map_err(|e| format!("failed to write luxury.project.json: {e}"))?;
    fs::write(dir.join("scene.json"), scene_json)
        .map_err(|e| format!("failed to write scene.json: {e}"))?;

    load_project(dir).map_err(|e| format!("scaffolded project failed validation: {e}"))?;
    Ok(dir.to_path_buf())
}

/// Locates `luxury-player.exe` next to the running executable if present.
#[cfg_attr(test, allow(dead_code))]
pub fn discover_sibling_player_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join("luxury-player.exe");
    candidate.is_file().then_some(candidate)
}

/// Exports a validated project and optional player runtime binary into a
/// portable uncompressed `.zip` archive using standard PKZIP structures.
pub fn export_standalone_zip(
    project_root: &Path,
    dest_zip: &Path,
    player_exe: Option<&Path>,
) -> Result<ExportSummary, String> {
    let loaded =
        load_project(project_root).map_err(|e| format!("project validation failed: {e}"))?;

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen_rel = BTreeSet::new();

    let push_disk_file = |rel: &str,
                          disk_path: &Path,
                          seen: &mut BTreeSet<String>,
                          out: &mut Vec<(String, Vec<u8>)>|
     -> Result<(), String> {
        let normalized = rel.replace('\\', "/");
        if !seen.insert(normalized.clone()) {
            return Ok(());
        }
        let bytes = fs::read(disk_path)
            .map_err(|e| format!("failed to read '{}' for export: {e}", disk_path.display()))?;
        out.push((normalized, bytes));
        Ok(())
    };

    push_disk_file(
        "luxury.project.json",
        &project_root.join("luxury.project.json"),
        &mut seen_rel,
        &mut files,
    )?;
    push_disk_file(
        &loaded.manifest.startup_scene,
        &project_root.join(&loaded.manifest.startup_scene),
        &mut seen_rel,
        &mut files,
    )?;
    for asset in &loaded.manifest.assets {
        push_disk_file(
            &asset.path,
            &project_root.join(&asset.path),
            &mut seen_rel,
            &mut files,
        )?;
    }

    let mut bundled_player = false;
    if let Some(exe_path) = player_exe
        && exe_path.is_file()
    {
        push_disk_file("luxury-player.exe", exe_path, &mut seen_rel, &mut files)?;
        bundled_player = true;
    }

    let launch_note = format!(
        "LuxuryEngine Standalone Build ({name})\r\nRun:\r\n  luxury-player.exe --project .\r\n",
        name = loaded.manifest.name
    );
    files.push(("LAUNCH.txt".to_owned(), launch_note.into_bytes()));

    if let Some(parent) = dest_zip.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create export directory: {e}"))?;
    }
    let archive_bytes = write_stored_zip(dest_zip, &files)?;

    Ok(ExportSummary {
        archive_path: dest_zip.to_path_buf(),
        entry_count: files.len(),
        archive_bytes,
        bundled_player,
    })
}

fn write_stored_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> Result<u64, String> {
    struct CdRecord {
        name: Vec<u8>,
        crc: u32,
        size: u32,
        offset: u32,
    }

    let mut out = File::create(dest).map_err(|e| format!("failed to create zip file: {e}"))?;
    let mut offset: u64 = 0;
    let mut records = Vec::with_capacity(entries.len());

    for (rel, data) in entries {
        let name = rel.as_bytes().to_vec();
        let size = u32::try_from(data.len()).map_err(|_| "zip entry exceeds 4 GiB".to_owned())?;
        let name_len =
            u16::try_from(name.len()).map_err(|_| "zip path exceeds 64 KiB".to_owned())?;
        let offset32 = u32::try_from(offset).map_err(|_| "zip archive exceeds 4 GiB".to_owned())?;
        let crc = crc32_ieee(data);

        let mut lfh = Vec::with_capacity(30 + name.len());
        lfh.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        lfh.extend_from_slice(&20u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0x5421u16.to_le_bytes());
        lfh.extend_from_slice(&crc.to_le_bytes());
        lfh.extend_from_slice(&size.to_le_bytes());
        lfh.extend_from_slice(&size.to_le_bytes());
        lfh.extend_from_slice(&name_len.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&name);

        out.write_all(&lfh)
            .and_then(|()| out.write_all(data))
            .map_err(|e| format!("failed writing zip entry '{rel}': {e}"))?;

        offset += lfh.len() as u64 + data.len() as u64;
        records.push(CdRecord {
            name,
            crc,
            size,
            offset: offset32,
        });
    }

    let cd_offset = u32::try_from(offset).map_err(|_| "zip archive exceeds 4 GiB".to_owned())?;
    let mut cd_size: u32 = 0;
    for rec in &records {
        let name_len = rec.name.len() as u16;
        let mut cdfh = Vec::with_capacity(46 + rec.name.len());
        cdfh.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        cdfh.extend_from_slice(&20u16.to_le_bytes());
        cdfh.extend_from_slice(&20u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0x5421u16.to_le_bytes());
        cdfh.extend_from_slice(&rec.crc.to_le_bytes());
        cdfh.extend_from_slice(&rec.size.to_le_bytes());
        cdfh.extend_from_slice(&rec.size.to_le_bytes());
        cdfh.extend_from_slice(&name_len.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u16.to_le_bytes());
        cdfh.extend_from_slice(&0u32.to_le_bytes());
        cdfh.extend_from_slice(&rec.offset.to_le_bytes());
        cdfh.extend_from_slice(&rec.name);

        out.write_all(&cdfh)
            .map_err(|e| format!("failed writing zip central directory: {e}"))?;
        cd_size = cd_size
            .checked_add(cdfh.len() as u32)
            .ok_or_else(|| "zip central directory overflow".to_owned())?;
    }

    let count =
        u16::try_from(records.len()).map_err(|_| "zip entry count exceeds 65535".to_owned())?;
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&cd_offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());

    out.write_all(&eocd)
        .and_then(|()| out.flush())
        .map_err(|e| format!("failed writing zip EOCD: {e}"))?;

    Ok(offset + u64::from(cd_size) + eocd.len() as u64)
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_3d_project_scaffolds_and_exports_valid_zip() {
        let dir = std::env::temp_dir().join(format!("luxury_empty3d_{}", Uuid::new_v4()));
        create_empty_3d_project(&dir, "EmptySandbox").expect("scaffold empty 3d project");

        let loaded = load_project(&dir).expect("scaffolded project must validate");
        assert_eq!(loaded.scene.schema_version, SCENE_SCHEMA_VERSION);
        assert_eq!(loaded.scene.scene3d.as_ref().unwrap().bodies.len(), 2);

        let zip_path = dir.join("dist/EmptySandbox.zip");
        let summary = export_standalone_zip(&dir, &zip_path, None).expect("export zip");
        assert_eq!(summary.entry_count, 3);
        assert!(!summary.bundled_player);

        let raw = fs::read(&zip_path).expect("read exported zip");
        assert_eq!(&raw[0..4], b"PK\x03\x04");
        assert_eq!(&raw[raw.len() - 22..raw.len() - 18], b"PK\x05\x06");
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("luxury.project.json"));
        assert!(text.contains("scene.json"));
        assert!(text.contains("LAUNCH.txt"));

        let _ = fs::remove_dir_all(&dir);
    }
}

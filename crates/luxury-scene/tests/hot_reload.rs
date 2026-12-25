//! Headless Last-Known-Good hot-reload tests for `luxury-scene`.

use luxury_scene::{
    Actor, CommandGateway, DEFAULT_DEBOUNCE, Operation, ProjectHotReloader, SceneReloadAction,
    Uuid, WatchKind, is_ignored_watch_path, is_transient_io_error, load_project,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_sample(sample: &str) -> TempDirGuard {
    let dst = std::env::temp_dir().join(format!(
        "luxury-hot-reload-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(sample);
    copy_dir_recursive(&src, &dst);
    TempDirGuard(dst)
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).unwrap();
        }
    }
}

#[test]
fn hot_reload_ignores_temp_files_and_classifies_windows_sharing_violations() {
    assert!(is_ignored_watch_path("main.scene.json.bak"));
    assert!(is_ignored_watch_path("assets/hero.gltf.tmp"));
    assert!(is_ignored_watch_path(".luxury/cache/123.bin"));
    assert!(is_ignored_watch_path("sub/.luxury/cooked.bin"));
    assert!(!is_ignored_watch_path("assets/hero.gltf"));
    assert!(!is_ignored_watch_path("main.scene.json"));

    let share = io::Error::from_raw_os_error(32);
    let lock = io::Error::from_raw_os_error(33);
    let would_block = io::Error::from(io::ErrorKind::WouldBlock);
    let not_found = io::Error::from(io::ErrorKind::NotFound);
    assert!(is_transient_io_error(&share));
    assert!(is_transient_io_error(&lock));
    assert!(is_transient_io_error(&would_block));
    assert!(!is_transient_io_error(&not_found));
}

#[test]
fn hot_reload_valid_gltf_corrupt_rollback_partial_write_and_conflict_guards() {
    let tmp = copy_sample("gltf-triangle-project");
    let root = &tmp.0;
    let loaded = load_project(root).expect("load sample");
    let manifest = loaded.manifest.clone();
    let scene = loaded.scene.clone();
    let baseline_pos = loaded.models[0].model.meshes[0].primitives[0]
        .positions
        .clone();
    let mut gw = CommandGateway::in_memory(loaded, Uuid::from_u128(0xAAAA_0001));
    let mut reloader =
        ProjectHotReloader::new(root, manifest.clone(), &scene, Duration::from_millis(200))
            .expect("init reloader");

    let gltf_rel = "assets/triangle.gltf";
    let gltf_path = root.join(gltf_rel);
    let orig_gltf = fs::read_to_string(&gltf_path).unwrap();

    // 1. Empty/partial write during atomic save must retry silently without dropping Last-Known-Good.
    fs::write(&gltf_path, b"").unwrap();
    assert!(reloader.poll_and_reload(100).errors.is_empty());
    let empty_outcome = reloader.poll_and_reload(350);
    assert!(empty_outcome.errors.is_empty());
    assert!(empty_outcome.models_updated.is_empty());

    // 2. Corrupt glTF must return Err and preserve existing model in CommandGateway.
    fs::write(&gltf_path, b"{ broken gltf json").unwrap();
    let _ = reloader.poll_and_reload(400);
    let corrupt_outcome = reloader.poll_and_reload(650);
    assert!(
        corrupt_outcome
            .errors
            .iter()
            .any(|e| e.kind == WatchKind::ModelGltf && e.rel_path == gltf_rel),
        "expected glTF reload error, got {:?}",
        corrupt_outcome.errors
    );
    assert!(corrupt_outcome.models_updated.is_empty());
    assert_eq!(
        gw.models()[0].model.meshes[0].primitives[0].positions,
        baseline_pos
    );

    // 3. Valid glTF modification (add harmless asset extras comment/name) reloads cleanly.
    let updated_gltf = orig_gltf.replace("\"Triangle\"", "\"TriangleReloaded\"");
    assert_ne!(updated_gltf, orig_gltf);
    fs::write(&gltf_path, updated_gltf.as_bytes()).unwrap();
    let _ = reloader.poll_and_reload(700);
    let valid_outcome = reloader.poll_and_reload(950);
    assert!(
        valid_outcome.errors.is_empty(),
        "{:?}",
        valid_outcome.errors
    );
    assert_eq!(valid_outcome.models_updated.len(), 1);
    let new_model = valid_outcome.models_updated.into_iter().next().unwrap();
    assert!(gw.replace_model_asset(new_model));

    // 4. Corrupt scene JSON & NaN transform must return Err without mutating scene.
    let scene_path = root.join("main.scene.json");
    let orig_scene = fs::read_to_string(&scene_path).unwrap();
    fs::write(&scene_path, b"{ not json").unwrap();
    let _ = reloader.poll_and_reload(1000);
    let bad_scene = reloader.poll_and_reload(1300);
    assert!(bad_scene.scene_changed.is_none());
    assert!(bad_scene.errors.iter().any(|e| e.kind == WatchKind::Scene));

    let nan_scene = orig_scene.replace("0.0", "NaN");
    fs::write(&scene_path, nan_scene.as_bytes()).unwrap();
    let _ = reloader.poll_and_reload(1350);
    let nan_outcome = reloader.poll_and_reload(1650);
    assert!(nan_outcome.scene_changed.is_none());
    assert!(
        nan_outcome
            .errors
            .iter()
            .any(|e| e.kind == WatchKind::Scene)
    );

    // 5. Valid external scene change triggers ApplySafe when clean, ConflictDirty when dirty,
    //    and ConflictPlayActive when play_active = true!
    let mut mod_scene = scene.clone();
    mod_scene.scene3d.as_mut().unwrap().bodies[0].name = "ExternallyRenamed".to_owned();
    let mod_bytes = mod_scene.to_json(&manifest).unwrap();
    fs::write(&scene_path, &mod_bytes).unwrap();
    let _ = reloader.poll_and_reload(1700);
    let ev = reloader
        .poll_and_reload(2000)
        .scene_changed
        .expect("expected valid external scene change");
    assert_eq!(
        gw.check_external_scene_conflict(&ev.proposed, &ev.manifest),
        SceneReloadAction::ApplySafe
    );

    // Make gateway dirty via an ordinary command.
    let sess = gw.session_id();
    let sid = gw.scene_id();
    let bid = gw.scene().scene3d.as_ref().unwrap().bodies[0].id;
    gw.apply(
        Actor::Gui,
        sess,
        sid,
        gw.revision(),
        Uuid::from_u128(0xBBBB_0001),
        &[Operation::SetBody3D {
            body_id: bid,
            name: Some("LocalDirtyEdit".to_owned()),
            half_extents: None,
            center: None,
            dynamic: None,
            asset: None,
            rotation_xyzw: None,
            scale: None,
            shape: None,
            active: None,
            tags: None,
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }],
    )
    .expect("local rename");
    assert!(gw.dirty());
    assert_eq!(
        gw.check_external_scene_conflict(&ev.proposed, &ev.manifest),
        SceneReloadAction::ConflictDirty
    );
    assert_eq!(
        gw.scene().scene3d.as_ref().unwrap().bodies[0].name,
        "LocalDirtyEdit"
    );

    // Start play mode -> ConflictPlayActive & reload_scene_from_disk refuses!
    let session = gw.begin_play();
    assert_eq!(
        gw.check_external_scene_conflict(&ev.proposed, &ev.manifest),
        SceneReloadAction::ConflictPlayActive
    );
    assert!(
        gw.reload_scene_from_disk(ev.proposed.clone(), ev.manifest.clone())
            .is_err()
    );
    gw.end_play(session);

    // After stopping play, explicit accept reloads cleanly and clears dirty.
    gw.reload_scene_from_disk(ev.proposed, ev.manifest)
        .expect("explicit reload after stop");
    assert!(!gw.dirty());
    assert_eq!(
        gw.scene().scene3d.as_ref().unwrap().bodies[0].name,
        "ExternallyRenamed"
    );

    // Sanity check default debounce constant.
    assert!(DEFAULT_DEBOUNCE >= Duration::from_millis(200));
}

#[test]
fn hot_reload_rejects_corrupt_png_and_symlink_escape() {
    let tmp = copy_sample("sprite-project");
    let root = &tmp.0;
    let loaded = load_project(root).expect("load sprite sample");
    let mut reloader = ProjectHotReloader::new(
        root,
        loaded.manifest.clone(),
        &loaded.scene,
        Duration::from_millis(100),
    )
    .expect("init sprite reloader");

    let png_path = root.join("checker.png");
    let orig_png = fs::read(&png_path).unwrap();
    fs::write(&png_path, b"not a valid png header").unwrap();
    let _ = reloader.poll_and_reload(10);
    let err_out = reloader.poll_and_reload(150);
    assert!(err_out.textures_updated.is_empty());
    assert!(
        err_out
            .errors
            .iter()
            .any(|e| e.kind == WatchKind::TexturePng)
    );

    // Reject path traversal / symlink attempts via AssetWatchSet directly.
    let mut watcher =
        luxury_scene::AssetWatchSet::new(root, Duration::from_millis(100)).expect("watcher");
    assert!(
        watcher
            .watch_rel("../outside.png", WatchKind::TexturePng)
            .is_err()
    );

    #[cfg(windows)]
    {
        let outside = std::env::temp_dir().join(format!(
            "luxury-outside-{}.png",
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&outside, &orig_png).unwrap();
        let _ = fs::remove_file(&png_path);
        // Only assert symlink rejection when the current user has symlink privilege (non-admin CI may skip).
        if std::os::windows::fs::symlink_file(&outside, &png_path).is_ok() {
            let _ = reloader.poll_and_reload(200);
            let sym_out = reloader.poll_and_reload(350);
            assert!(sym_out.textures_updated.is_empty());
            assert!(
                !sym_out.errors.is_empty(),
                "symlink escape must be rejected"
            );
        }
        let _ = fs::remove_file(&outside);
    }
    #[cfg(unix)]
    {
        let _ = fs::remove_file(&png_path);
        std::os::unix::fs::symlink("/etc/hosts", &png_path).unwrap();
        let _ = reloader.poll_and_reload(200);
        let sym_out = reloader.poll_and_reload(350);
        assert!(sym_out.textures_updated.is_empty());
        assert!(!sym_out.errors.is_empty());
    }
    let _ = orig_png;
}

use luxury_player::{
    play3d::PlaySession3D,
    story::{StoryDocument, StoryRuntime},
};
use luxury_runtime::{GameHooks3D, RulesRuntime, TriggerEvent3D, TriggerEventKind3D, World3D};
use luxury_scene::{
    AssetWatchSet, DEFAULT_DEBOUNCE, RULES_FILE_NAME, WatchKind, load_optional_rules, load_project,
    parse_and_validate_rules_bytes, read_optional_rules_bytes, rules_sha256,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn temp_copy_quiet_bay() -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dst = std::env::temp_dir().join(format!("luxury_rules_e2e_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dst);
    fs::create_dir_all(&dst).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/quiet-bay-beacon");
    for f in [
        "luxury.project.json",
        "main.scene.json",
        "story.json",
        "rules.json",
    ] {
        fs::copy(src.join(f), dst.join(f)).unwrap();
    }
    copy_dir_recursive(&src.join("assets"), &dst.join("assets"));
    dst
}

#[test]
fn quiet_bay_rules_e2e_trigger_action_hot_reload_and_lkg() {
    let dir = temp_copy_quiet_bay();
    let project = load_project(&dir).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let mut session = PlaySession3D::new(scene).unwrap();
    let story_doc = StoryDocument::load_optional(&dir).unwrap().unwrap();
    let reserved = story_doc.owned_targets();
    let mut story = StoryRuntime::new(story_doc);
    let rules_doc = load_optional_rules(&dir, scene, &reserved)
        .unwrap()
        .unwrap();
    let mut rules = RulesRuntime::new(rules_doc);

    let cabin_light =
        luxury_scene::Uuid::parse_str("4ad6a7a2-2394-5370-8677-696a6af98bf0").unwrap();
    let radio_trig = luxury_scene::Uuid::parse_str("d1936152-3821-5c6e-8cac-44aa4ca054f6").unwrap();
    let trig_kind = session.world().trigger(radio_trig).unwrap().kind;
    let interact = TriggerEvent3D {
        trigger_id: radio_trig,
        kind: trig_kind,
        event: TriggerEventKind3D::OnInteract,
    };

    let before_int = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == cabin_light)
        .unwrap()
        .intensity;
    assert!((before_int - 14.0).abs() < 1e-4);

    let fire = |w: &mut World3D, s: &mut StoryRuntime, r: &mut RulesRuntime| {
        s.on_trigger(w, interact);
        r.on_trigger(w, interact);
        s.on_tick(w, &[interact], 0.01);
        r.on_tick(w, &[interact], 0.01);
    };
    fire(session.world_mut(), &mut story, &mut rules);
    let after_v1 = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == cabin_light)
        .unwrap()
        .intensity;
    assert!(
        (after_v1 - 32.0).abs() < 1e-4,
        "expected 32.0, got {after_v1}"
    );

    let mut watcher = AssetWatchSet::new(&dir, DEFAULT_DEBOUNCE).unwrap();
    watcher
        .watch_rel(RULES_FILE_NAME, WatchKind::Rules)
        .unwrap();
    let last_sha = rules_sha256(
        &read_optional_rules_bytes(watcher.root_dir())
            .unwrap()
            .unwrap(),
    );

    let rules_path = dir.join(RULES_FILE_NAME);
    let edited = fs::read_to_string(&rules_path)
        .unwrap()
        .replace("\"intensity\": 32.0", "\"intensity\": 77.0");
    fs::write(&rules_path, &edited).unwrap();
    let _ = watcher.poll(100);
    let ready = watcher.poll(100 + DEFAULT_DEBOUNCE.as_millis() as u64 + 10);
    assert!(ready.iter().any(|(_, k)| *k == WatchKind::Rules));

    let new_bytes = read_optional_rules_bytes(watcher.root_dir())
        .unwrap()
        .unwrap();
    let new_sha = rules_sha256(&new_bytes);
    assert_ne!(new_sha, last_sha);
    let new_doc =
        parse_and_validate_rules_bytes(&new_bytes, &rules_path, scene, &reserved).unwrap();
    rules.swap_document(new_doc);

    fire(session.world_mut(), &mut story, &mut rules);
    let after_v2 = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == cabin_light)
        .unwrap()
        .intensity;
    assert!(
        (after_v2 - 77.0).abs() < 1e-4,
        "expected 77.0, got {after_v2}"
    );

    for bad in ["{broken json", r#"{"schema_version":2,"rules":[]}"#] {
        fs::write(&rules_path, bad).unwrap();
        let bad_bytes = read_optional_rules_bytes(watcher.root_dir())
            .unwrap()
            .unwrap();
        assert!(parse_and_validate_rules_bytes(&bad_bytes, &rules_path, scene, &reserved).is_err());
    }
    assert_eq!(rules.rule_count(), 2);

    session.restart_with_hooks(&mut story).unwrap();
    rules.on_restart(session.world_mut());
    let reset_int = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == cabin_light)
        .unwrap()
        .intensity;
    assert!((reset_int - 14.0).abs() < 1e-4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_rules_on_startup_returns_nonzero_with_path_and_reason() {
    let dir = temp_copy_quiet_bay();
    let rules_path = dir.join(RULES_FILE_NAME);
    fs::write(&rules_path, r#"{"schema_version": 2, "rules": []}"#).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_luxury-player"))
        .args(["--project", dir.to_str().unwrap(), "--smoke", "--no-audio"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stdout}{stderr}");
    assert!(
        !output.status.success(),
        "expected non-zero exit for schema_version=2, got stdout={stdout} stderr={stderr}"
    );
    assert!(combined.contains("rules.json"), "missing path: {combined}");
    assert!(
        combined.contains("unsupported schema_version 2"),
        "missing reason: {combined}"
    );
    assert!(
        !combined.contains("panicked"),
        "panic in startup error: {combined}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn every_quiet_bay_rule_fires_and_updates_its_target() {
    let dir = temp_copy_quiet_bay();
    let project = load_project(&dir).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let mut session = PlaySession3D::new(scene).unwrap();
    let story_doc = StoryDocument::load_optional(&dir).unwrap().unwrap();
    let reserved = story_doc.owned_targets();
    let rules_doc = load_optional_rules(&dir, scene, &reserved)
        .unwrap()
        .unwrap();
    assert_eq!(rules_doc.rules.len(), 2);
    let mut rules = RulesRuntime::new(rules_doc);

    let cabin_light =
        luxury_scene::Uuid::parse_str("4ad6a7a2-2394-5370-8677-696a6af98bf0").unwrap();
    let pier_light = luxury_scene::Uuid::parse_str("23649501-669e-55f2-a77d-3d69b687aa34").unwrap();
    let radio_trig = luxury_scene::Uuid::parse_str("d1936152-3821-5c6e-8cac-44aa4ca054f6").unwrap();
    let trig_kind = session.world().trigger(radio_trig).unwrap().kind;

    let enter_ev = TriggerEvent3D {
        trigger_id: radio_trig,
        kind: trig_kind,
        event: TriggerEventKind3D::OnEnter,
    };
    let interact_ev = TriggerEvent3D {
        trigger_id: radio_trig,
        kind: trig_kind,
        event: TriggerEventKind3D::OnInteract,
    };

    rules.on_trigger(session.world_mut(), enter_ev);
    rules.on_trigger(session.world_mut(), interact_ev);
    rules.on_tick(session.world_mut(), &[enter_ev, interact_ev], 0.01);

    let cabin_int = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == cabin_light)
        .unwrap()
        .intensity;
    let pier_int = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| l.id == pier_light)
        .unwrap()
        .intensity;
    assert!((cabin_int - 32.0).abs() < 1e-4, "cabin={cabin_int}");
    assert!((pier_int - 20.0).abs() < 1e-4, "pier={pier_int}");
    assert_eq!(rules.total_rules_fired, 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validate_project_rejects_invalid_rules_with_path_and_reason() {
    let dir = temp_copy_quiet_bay();
    let rules_path = dir.join(RULES_FILE_NAME);
    fs::write(&rules_path, r#"{"schema_version": 2, "rules": []}"#).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_luxury-player"))
        .args(["--validate-project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "--validate-project accepted invalid rules.json: {combined}"
    );
    assert!(combined.contains("rules.json"), "missing path: {combined}");
    assert!(
        combined.contains("unsupported schema_version 2"),
        "missing reason: {combined}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn story_conflict_rejects_every_story_ownership_category() {
    let dir = temp_copy_quiet_bay();
    let project = load_project(&dir).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let story = StoryDocument::load_optional(&dir).unwrap().unwrap();
    let radio_trig = "d1936152-3821-5c6e-8cac-44aa4ca054f6";
    let activate_body = "2209d0a2-5547-5af9-b337-e0dad0bb4d09";
    let deactivate_body = "ef7bc15b-b77b-531e-a051-cac22bfab4b8";
    let cell_light = "1054352e-80b9-5249-854d-f220d2f0d272";
    let finale_spot = "3378da78-072d-552d-82ac-7685d014294d";
    assert_eq!(
        story.finale_spot_light_id.map(|u| u.to_string()).as_deref(),
        Some(finale_spot)
    );

    let rules_path = dir.join(RULES_FILE_NAME);
    let cases = [
        (
            "activate_body",
            format!(
                r#"{{"schema_version":1,"rules":[{{"id":"c1","trigger":{{"kind":"on_interact","trigger_id":"{radio_trig}"}},"actions":[{{"kind":"set_body_active","body_id":"{activate_body}","active":false}}]}}]}}"#
            ),
        ),
        (
            "deactivate_body",
            format!(
                r#"{{"schema_version":1,"rules":[{{"id":"c2","trigger":{{"kind":"on_interact","trigger_id":"{radio_trig}"}},"actions":[{{"kind":"set_body_active","body_id":"{deactivate_body}","active":true}}]}}]}}"#
            ),
        ),
        (
            "light_update",
            format!(
                r#"{{"schema_version":1,"rules":[{{"id":"c3","trigger":{{"kind":"on_interact","trigger_id":"{radio_trig}"}},"actions":[{{"kind":"set_light","light_id":"{cell_light}","color":[1,1,1],"intensity":5,"radius":5}}]}}]}}"#
            ),
        ),
        (
            "finale_spot",
            format!(
                r#"{{"schema_version":1,"rules":[{{"id":"c4","trigger":{{"kind":"on_interact","trigger_id":"{radio_trig}"}},"actions":[{{"kind":"set_light","light_id":"{finale_spot}","color":[1,1,1],"intensity":5,"radius":5}}]}}]}}"#
            ),
        ),
    ];

    let reserved = story.owned_targets();
    for (label, payload) in cases {
        fs::write(&rules_path, &payload).unwrap();
        let err = load_optional_rules(&dir, scene, &reserved)
            .expect_err(&format!("expected conflict for {label}"));
        assert!(err.contains("reserved"), "{label}: unexpected err: {err}");
    }

    let _ = fs::remove_dir_all(&dir);
}

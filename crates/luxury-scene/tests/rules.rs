use luxury_scene::{
    MAX_ACTIONS_PER_RULE, MAX_RULES, RULES_FILE_NAME, RULES_SCHEMA_VERSION, RuleAction, RuleDef,
    RuleOwnedTargets, RuleTrigger, RulesDocument, Uuid, load_optional_rules, load_project,
    parse_and_validate_rules_bytes,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "luxury_rules_scene_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn quiet_bay_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/quiet-bay-beacon")
}

fn copy_quiet_bay_minimal(dst: &Path) {
    let src = quiet_bay_root();
    fs::copy(
        src.join("luxury.project.json"),
        dst.join("luxury.project.json"),
    )
    .unwrap();
    fs::copy(src.join("main.scene.json"), dst.join("main.scene.json")).unwrap();
    fs::copy(src.join("story.json"), dst.join("story.json")).unwrap();
}

#[test]
fn validates_schema_versions_bounds_duplicates_nan_and_story_conflicts() {
    let project = load_project(&quiet_bay_root()).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let free_light = Uuid::parse_str("4ad6a7a2-2394-5370-8677-696a6af98bf0").unwrap();
    let story_light = Uuid::parse_str("1054352e-80b9-5249-854d-f220d2f0d272").unwrap();
    let free_body = Uuid::parse_str("78171f8c-2fdc-5947-9e59-904d7bfed9bd").unwrap();
    let story_body = Uuid::parse_str("ef7bc15b-b77b-531e-a051-cac22bfab4b8").unwrap();
    let trigger_id = Uuid::parse_str("d1936152-3821-5c6e-8cac-44aa4ca054f6").unwrap();

    let mut reserved = RuleOwnedTargets::default();
    reserved.lights.insert(story_light);
    reserved.bodies.insert(story_body);

    let ok_doc = RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: vec![RuleDef {
            id: "cabin_lamp".to_owned(),
            enabled: true,
            once: false,
            cooldown_secs: 0.5,
            trigger: RuleTrigger::OnInteract { trigger_id },
            actions: vec![
                RuleAction::SetLight {
                    light_id: free_light,
                    color: [1.0, 0.8, 0.3],
                    intensity: 40.0,
                    radius: 20.0,
                },
                RuleAction::SetBodyActive {
                    body_id: free_body,
                    active: true,
                },
            ],
        }],
    };
    ok_doc.validate(scene, &reserved).unwrap();

    // Schema versions 0 and 2 must be rejected.
    for bad_ver in [0u32, 2u32, 99u32] {
        let mut d = ok_doc.clone();
        d.schema_version = bad_ver;
        let err = d.validate(scene, &reserved).unwrap_err();
        assert!(err.contains("schema_version"), "got: {err}");
    }

    // Duplicate rule id must be rejected.
    let mut dup = ok_doc.clone();
    dup.rules.push(dup.rules[0].clone());
    assert!(
        dup.validate(scene, &reserved)
            .unwrap_err()
            .contains("duplicate")
    );

    // Unknown IDs must be rejected.
    let unknown = Uuid::from_u128(0xdead_beef_cafe_babe_0000_0000_0000_0001);
    let mut bad_trig = ok_doc.clone();
    bad_trig.rules[0].trigger = RuleTrigger::OnEnter {
        trigger_id: unknown,
    };
    assert!(
        bad_trig
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("unknown trigger_id")
    );

    let mut bad_light = ok_doc.clone();
    bad_light.rules[0].actions[0] = RuleAction::SetLight {
        light_id: unknown,
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        radius: 5.0,
    };
    assert!(
        bad_light
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("unknown light_id")
    );

    let mut bad_body = ok_doc.clone();
    bad_body.rules[0].actions[1] = RuleAction::SetBodyActive {
        body_id: unknown,
        active: false,
    };
    assert!(
        bad_body
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("unknown body_id")
    );

    // Reserved target conflicts must be rejected.
    let mut conflict_light = ok_doc.clone();
    conflict_light.rules[0].actions[0] = RuleAction::SetLight {
        light_id: story_light,
        color: [1.0, 1.0, 1.0],
        intensity: 10.0,
        radius: 10.0,
    };
    assert!(
        conflict_light
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("reserved")
    );

    let mut conflict_body = ok_doc.clone();
    conflict_body.rules[0].actions[1] = RuleAction::SetBodyActive {
        body_id: story_body,
        active: false,
    };
    assert!(
        conflict_body
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("reserved")
    );

    // NaN / negative cooldown / negative intensity / zero radius must be rejected.
    let mut bad_cd = ok_doc.clone();
    bad_cd.rules[0].cooldown_secs = f32::NAN;
    assert!(bad_cd.validate(scene, &reserved).is_err());

    let mut bad_int = ok_doc.clone();
    bad_int.rules[0].actions[0] = RuleAction::SetLight {
        light_id: free_light,
        color: [f32::NAN, 0.5, 0.5],
        intensity: 10.0,
        radius: 10.0,
    };
    assert!(bad_int.validate(scene, &reserved).is_err());

    // Limits: MAX_RULES and MAX_ACTIONS_PER_RULE.
    let too_many_rules = RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: (0..=MAX_RULES)
            .map(|i| RuleDef {
                id: format!("r{i}"),
                ..ok_doc.rules[0].clone()
            })
            .collect(),
    };
    assert!(
        too_many_rules
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("rule count")
    );

    let mut too_many_actions = ok_doc.clone();
    too_many_actions.rules[0].actions = vec![
        RuleAction::SetBodyActive {
            body_id: free_body,
            active: true,
        };
        MAX_ACTIONS_PER_RULE + 1
    ];
    assert!(
        too_many_actions
            .validate(scene, &reserved)
            .unwrap_err()
            .contains("action count")
    );

    // Unknown JSON field rejected by deny_unknown_fields.
    let bad_json = br#"{"schema_version":1,"rules":[],"extra":true}"#;
    let err = parse_and_validate_rules_bytes(bad_json, Path::new("rules.json"), scene, &reserved)
        .unwrap_err();
    assert!(err.contains("rules.json"));
}

#[test]
fn load_optional_rules_rejects_future_version_without_modifying_file_and_checks_reserved() {
    let project = load_project(&quiet_bay_root()).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let dir = temp_dir("future");
    copy_quiet_bay_minimal(&dir);

    let future_payload = r#"{"schema_version": 2, "rules": []}"#;
    let rules_path = dir.join(RULES_FILE_NAME);
    fs::write(&rules_path, future_payload).unwrap();

    let empty = RuleOwnedTargets::default();
    let err = load_optional_rules(&dir, scene, &empty).unwrap_err();
    assert!(err.contains("rules.json"), "error must include path: {err}");
    assert!(err.contains("unsupported schema_version 2"), "got: {err}");
    assert_eq!(fs::read_to_string(&rules_path).unwrap(), future_payload);

    let mut reserved = RuleOwnedTargets::default();
    reserved
        .lights
        .insert(Uuid::parse_str("1054352e-80b9-5249-854d-f220d2f0d272").unwrap());
    let conflict_payload = r#"{
      "schema_version": 1,
      "rules": [{
        "id": "bad_reserved_override",
        "trigger": { "kind": "on_interact", "trigger_id": "d1936152-3821-5c6e-8cac-44aa4ca054f6" },
        "actions": [{ "kind": "set_light", "light_id": "1054352e-80b9-5249-854d-f220d2f0d272", "color": [1.0, 1.0, 1.0], "intensity": 10.0, "radius": 10.0 }]
      }]
    }"#;
    fs::write(&rules_path, conflict_payload).unwrap();
    let err2 = load_optional_rules(&dir, scene, &reserved).unwrap_err();
    assert!(err2.contains("reserved"), "got: {err2}");

    let _ = fs::remove_dir_all(&dir);
}

use super::*;
use luxury_scene::{ProjectManifest, Scene};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const MANIFEST: &[u8] = include_bytes!("../../../../samples/sprite-project/luxury.project.json");
const SCENE: &[u8] = include_bytes!("../../../../samples/sprite-project/main.scene.json");
const CHECKER: &[u8] = include_bytes!("../../../../samples/sprite-project/checker.png");

fn temp_project(entities: usize) -> PathBuf {
    let root = std::env::temp_dir().join(format!("luxury-mcp-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let manifest = ProjectManifest::parse(MANIFEST).unwrap();
    fs::write(
        root.join("luxury.project.json"),
        manifest.to_json().unwrap(),
    )
    .unwrap();
    fs::write(root.join("checker.png"), CHECKER).unwrap();
    let mut scene = Scene::parse(SCENE, &manifest).unwrap();
    if entities > 0 {
        let base = scene.entities[0].clone();
        scene.entities = (1..=entities)
            .map(|index| {
                let mut entity = base.clone();
                entity.id = Uuid::from_u128(index as u128);
                entity.parent = None;
                entity.name = format!("Entity {index}");
                entity
            })
            .collect();
    }
    scene.gameplay = None;
    fs::write(
        root.join("main.scene.json"),
        scene.to_json(&manifest).unwrap(),
    )
    .unwrap();
    root
}

fn all_grants() -> HostPolicy {
    HostPolicy::with_grants([Grant::SceneWrite, Grant::SceneDelete, Grant::ProjectSave])
}

/// Project with `n` bare entities (no sprite/collider), for tests that need
/// a scene whose validation cost is the entity count and nothing else.
fn bare_project(n: usize) -> PathBuf {
    let root = temp_project(0);
    let manifest = ProjectManifest::parse(MANIFEST).unwrap();
    let mut scene = Scene::parse(SCENE, &manifest).unwrap();
    let base = scene.entities[0].clone();
    scene.entities = (1..=n)
        .map(|index| Entity {
            id: Uuid::from_u128(index as u128),
            parent: None,
            name: format!("Entity {index}"),
            transform: base.transform.clone(),
            sprite: None,
            collider: None,
            trigger: None,
        })
        .collect();
    scene.gameplay = None;
    let bytes = scene.to_json(&manifest).unwrap_or_else(|error| {
        panic!("bare_project({n}) does not fit the scene file limit: {error}")
    });
    fs::write(root.join("main.scene.json"), bytes).unwrap();
    root
}

fn structured(result: &CallToolResult) -> Value {
    result
        .structured_content
        .clone()
        .expect("structuredContent")
}

fn args(value: Value) -> Option<JsonObject> {
    Some(value.as_object().cloned().expect("object"))
}

fn scope(host: &McpHost) -> Value {
    json!({
        "session_id": host.session_id(),
        "scene_id": host.scene_id,
    })
}

fn mutation(host: &McpHost, revision: u64, key: Uuid) -> Value {
    let mut value = scope(host);
    value["expected_revision"] = json!(revision.to_string());
    value["request_key"] = json!(key.to_string());
    value
}

fn create(id: Uuid, name: &str) -> Value {
    json!({
        "op": "create",
        "entity": {
            "entity_id": id.to_string(),
            "parent_id": null,
            "name": name,
            "local_transform": {
                "translation": [1.0, 0.0, 0.0],
                "rotation_xyzw": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
            }
        }
    })
}

#[test]
fn host_reports_scope_and_reads_entities() {
    let root = temp_project(0);
    let host = McpHost::new(&root, HostPolicy::read_only()).unwrap();
    assert_eq!(host.revision(), 0);

    let info = structured(&host.host_info(None));
    assert_eq!(info["ok"], true);
    let data = &info["data"];
    assert_eq!(data["session_id"], host.session_id().to_string());
    assert_eq!(data["project_id"], "588b7ee6-836d-4730-bf26-6d6198ced761");
    assert_eq!(data["scene_id"], "21f8b376-5494-4b7d-8721-03d193b4d59a");
    assert_eq!(data["owner_mode"], "headless");
    assert_eq!(data["world"], "authoring");
    assert_eq!(data["revision"], "0");
    assert_eq!(data["persisted_revision"], "0");
    assert_eq!(data["dirty"], false);
    assert_eq!(data["grants"], json!(["project.read"]));
    assert_eq!(data["limits"]["page_items"], 200);
    assert_eq!(data["limits"]["batch_operations"], 0);
    assert_eq!(data["limits"]["undo_entries"], 0);
    assert_eq!(data["limits"]["active_jobs"], jobs::MAX_ACTIVE_JOBS);
    assert_eq!(data["limits"]["queued_jobs"], jobs::MAX_QUEUED_JOBS);

    let mut list_args = scope(&host);
    list_args["limit"] = json!(50);
    let list = structured(&host.scene_list(args(list_args)));
    assert_eq!(list["data"]["revision"], "0");
    assert_eq!(list["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        list["data"]["items"][0]["entity_id"],
        "c72ed443-2b46-44ed-aab3-855b1a8f6b5c"
    );
    assert_eq!(list["data"]["items"][0]["parent_id"], Value::Null);
    assert_eq!(
        list["data"]["items"][0]["local_transform"]["rotation_xyzw"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(list["data"]["next_cursor"], Value::Null);

    let mut entity_args = scope(&host);
    entity_args["entity_id"] = json!("c72ed443-2b46-44ed-aab3-855b1a8f6b5c");
    let entity = structured(&host.entity_get(args(entity_args)));
    assert_eq!(entity["data"]["entity"]["name"], "Checker sprite");
}

#[test]
fn host_rejects_foreign_scope_unknown_entity_and_forged_fields() {
    let root = temp_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let other = Uuid::new_v4();

    let mut list_args = scope(&host);
    list_args["session_id"] = json!(other.to_string());
    let wrong = structured(&host.scene_list(args(list_args)));
    assert_eq!(wrong["error"]["code"], "WRONG_SESSION");
    assert!(wrong["data"].is_null());

    let mut list_args = scope(&host);
    list_args["scene_id"] = json!(other.to_string());
    let wrong = structured(&host.scene_list(args(list_args)));
    assert_eq!(wrong["error"]["code"], "NOT_FOUND");

    let mut entity_args = scope(&host);
    entity_args["entity_id"] = json!(other.to_string());
    let missing = structured(&host.entity_get(args(entity_args)));
    assert_eq!(missing["error"]["code"], "NOT_FOUND");

    let mut bad = scope(&host);
    bad["unknown"] = json!(true);
    let invalid = structured(&host.scene_list(args(bad)));
    assert_eq!(invalid["error"]["code"], "VALIDATION_ERROR");

    let mut forged = mutation(&host, 0, Uuid::from_u128(1));
    forged["operations"] = json!([create(Uuid::from_u128(2), "Ok")]);
    forged["grant"] = json!("project.save");
    let rejected = structured(&host.scene_apply(args(forged), &|| false));
    assert_eq!(rejected["error"]["code"], "VALIDATION_ERROR");
    assert_eq!(host.revision(), 0);

    let unknown = host.dispatch("shell.exec", None, &|| false).unwrap_err();
    assert_eq!(unknown.code, rmcp::model::ErrorCode::INVALID_PARAMS);
}

#[test]
fn read_only_host_cannot_call_hidden_write_tools() {
    let root = temp_project(0);
    let host = McpHost::new(&root, HostPolicy::read_only()).unwrap();
    for name in [tools::SCENE_APPLY, tools::SCENE_UNDO, tools::SCENE_SAVE] {
        assert!(host.dispatch(name, None, &|| false).is_err(), "{name}");
    }
    assert_eq!(
        tools::catalog_with(host.policy.grants()).len(),
        tools::TOOL_NAMES.len()
    );
    assert_eq!(
        tools::catalog_with(all_grants().grants()).len(),
        tools::ALL_TOOL_NAMES.len()
    );
}

#[test]
fn write_tools_apply_undo_save_and_replay_receipts() {
    let root = temp_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let id = Uuid::from_u128(4242);
    let key = Uuid::from_u128(500);
    let mut request = mutation(&host, 0, key);
    request["operations"] = json!([create(id, "Added")]);
    // These decoded f64 values can round into an allowed f32 range or to
    // zero. The contract requires rejecting them, not silently rounding.
    for (field, value) in [
        ("translation", 1_000_000.01),
        ("scale", 10_000.000_1),
        ("scale", 1e-100),
    ] {
        let mut invalid = request.clone();
        invalid["operations"][0]["entity"]["local_transform"][field][0] = json!(value);
        let error = structured(&host.scene_apply(args(invalid), &|| false));
        assert_eq!(error["error"]["code"], "VALIDATION_ERROR");
        assert_eq!(host.revision(), 0);
    }
    let applied = structured(&host.scene_apply(args(request.clone()), &|| false));
    assert_eq!(applied["ok"], true);
    assert_eq!(applied["data"]["revision_before"], "0");
    assert_eq!(applied["data"]["revision_after"], "1");
    assert_eq!(host.revision(), 1);

    // Same key and payload replay without a second commit.
    let replay = structured(&host.scene_apply(args(request.clone()), &|| false));
    assert_eq!(replay["data"], applied["data"]);
    assert_eq!(host.revision(), 1);

    let mut changed = request;
    changed["operations"] = json!([create(Uuid::from_u128(4243), "Other")]);
    let conflict = structured(&host.scene_apply(args(changed), &|| false));
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");
    assert_eq!(host.revision(), 1);

    let mut stale = mutation(&host, 0, Uuid::from_u128(501));
    stale["undo_id"] = applied["data"]["undo_id"].clone();
    let stale_result = structured(&host.scene_undo(args(stale), &|| false));
    assert_eq!(stale_result["error"]["code"], "REVISION_CONFLICT");
    assert_eq!(stale_result["error"]["current_revision"], "1");

    let mut undo_request = mutation(&host, 1, Uuid::from_u128(502));
    undo_request["undo_id"] = json!(applied["data"]["undo_id"]);
    let undone = structured(&host.scene_undo(args(undo_request), &|| false));
    assert_eq!(undone["ok"], true);
    assert_eq!(undone["data"]["revision_after"], "2");
    assert_eq!(host.revision(), 2);

    let stale_save =
        structured(&host.scene_save(args(mutation(&host, 1, Uuid::from_u128(503))), &|| false));
    assert_eq!(stale_save["error"]["code"], "REVISION_CONFLICT");
    assert_eq!(stale_save["error"]["current_revision"], "2");
    let saved =
        structured(&host.scene_save(args(mutation(&host, 2, Uuid::from_u128(503))), &|| false));
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["data"]["revision"], "2");
    assert_eq!(saved["data"]["persisted_revision"], "2");
    assert_eq!(saved["data"]["content_sha256"].as_str().unwrap().len(), 64);
    let info = structured(&host.host_info(None));
    assert_eq!(info["data"]["revision"], "2");
    assert_eq!(info["data"]["dirty"], false);
}

#[test]
fn missing_grant_is_denied_before_commit() {
    let root = temp_project(0);
    let host = McpHost::new(&root, HostPolicy::with_grants([Grant::SceneWrite])).unwrap();
    let mut request = mutation(&host, 0, Uuid::from_u128(600));
    request["operations"] = json!([{
        "op": "delete",
        "entity_id": "c72ed443-2b46-44ed-aab3-855b1a8f6b5c"
    }]);
    assert_eq!(
        structured(&host.scene_apply(args(request), &|| false))["error"]["code"],
        "PERMISSION_DENIED"
    );
    // project.save was never granted: even a direct call is refused.
    assert!(
        host.dispatch(
            tools::SCENE_SAVE,
            args(mutation(&host, 0, Uuid::from_u128(601))),
            &|| false,
        )
        .is_err()
    );
    assert_eq!(host.revision(), 0);
}

#[test]
fn cancelled_mutation_has_no_effect_and_keeps_its_request_key() {
    let root = temp_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let key = Uuid::from_u128(700);
    let mut request = mutation(&host, 0, key);
    request["operations"] = json!([create(Uuid::from_u128(77), "Cancelled")]);

    // Observed before the commit: nothing changes and the key is not spent.
    let refused = structured(&host.scene_apply(args(request.clone()), &|| true));
    assert_eq!(refused["error"]["code"], "CANCELLED");
    assert_eq!(refused["error"]["current_revision"], "0");
    assert_eq!(refused["error"]["retryable"], false);
    assert_eq!(host.revision(), 0);
    assert_eq!(host.gateway().unwrap().undo_depth(), 0);
    assert!(find_entity(&host, Uuid::from_u128(77)).is_none());

    // The same key is still usable once the caller is no longer cancelled.
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true);
    assert_eq!(host.revision(), 1);

    // A committed receipt is reported, never CANCELLED, on a cancelled replay.
    let mut replay = mutation(&host, 0, key);
    replay["operations"] = json!([create(Uuid::from_u128(77), "Cancelled")]);
    let replayed = structured(&host.scene_apply(args(replay), &|| true));
    assert_eq!(replayed["data"], applied["data"]);
    assert_eq!(host.revision(), 1);
}

fn find_entity(host: &McpHost, id: Uuid) -> Option<Entity> {
    host.gateway()
        .unwrap()
        .scene()
        .entities
        .iter()
        .find(|entity| entity.id == id)
        .cloned()
}

/// The 3D authoring path end to end through the in-process adapter:
/// `scene.apply` opens the 3D block and authors a level in one atomic
/// batch, `scene3d.list` reads it back, a bad batch leaves nothing,
/// `scene.save` persists it, and `scene.undo` returns the document to 2D.
#[test]
fn scene3d_is_authored_read_back_saved_and_undone_through_mcp() {
    // No 2D entities: the format forbids mixing, so 3D authoring starts
    // from an empty document (sprite-project itself is schema 3 with one
    // entity, which the mixing rule rejects).
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player = Uuid::from_u128(0x7a8c9d0e_1f2a_4b73_c4d5_e6f7a8b90932);
    let floor = Uuid::from_u128(0x8b9d0e1f_2a3b_4c84_d5e6_f7a8b9c0a436);
    let goal = Uuid::from_u128(0x0d1f2a3b_4c5d_4ea6_f7a8_b9c0d1e2fa65);
    let level = json!([
        {"op": "set_scene3d", "character": player.to_string(), "speed": 4.0, "gravity": 9.81,
         "camera": {"fov_y": 60.0, "near": 0.1, "far": 100.0, "eye": [0.0, 3.0, 8.0],
                    "forward": [0.0, -0.2, -1.0], "up": [0.0, 1.0, 0.0]}},
        {"op": "create_body3d", "body": {"body_id": player.to_string(), "name": "Player",
         "half_extents": [0.5, 1.0, 0.5], "center": [0.0, 1.0, 0.0], "dynamic": true}},
        {"op": "create_body3d", "body": {"body_id": floor.to_string(), "name": "Floor",
         "half_extents": [50.0, 0.5, 50.0], "center": [0.0, -0.5, 0.0], "dynamic": false}},
        {"op": "create_trigger3d", "trigger": {"trigger_id": goal.to_string(), "name": "Goal",
         "kind": "goal", "half_extents": [0.5, 1.0, 0.5], "center": [4.0, 1.0, 0.0]}}
    ]);
    let mut request = mutation(&host, 0, Uuid::from_u128(800));
    request["operations"] = level.clone();
    let applied = structured(&host.scene_apply(args(request), &|| false));

    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(applied["data"]["revision_after"], "1");

    assert_eq!(
        applied["data"]["affected_ids"],
        json!([player.to_string(), floor.to_string(), goal.to_string()])
    );
    let undo_id = applied["data"]["undo_id"].as_str().unwrap().to_owned();

    // Read back through the read-only tool on the same gateway.
    let mut list = scope(&host);
    list["kind"] = json!("bodies");
    let bodies = structured(&host.scene3d_list(args(list.clone())));
    assert_eq!(bodies["data"]["revision"], "1");
    assert_eq!(bodies["data"]["items"].as_array().unwrap().len(), 2);
    list["kind"] = json!("summary");
    let summary = structured(&host.scene3d_list(args(list)));
    assert_eq!(summary["data"]["summary"]["character"], player.to_string());
    assert_eq!(summary["data"]["summary"]["trigger_count"], 1);

    // Atomicity: a batch that would make the character static is refused
    // whole, including its otherwise-valid first operation.
    let wall = Uuid::from_u128(0x9c0e1f2a_3b4c_4d95_e6f7_a8b9c0d1b546);
    let mut bad = mutation(&host, 1, Uuid::from_u128(801));
    bad["operations"] = json!([
        {"op": "create_body3d", "body": {"body_id": wall.to_string(), "name": "Wall",
         "half_extents": [0.5, 2.0, 10.0], "center": [8.0, 2.0, 0.0], "dynamic": false}},
        {"op": "set_body3d", "body_id": player.to_string(), "dynamic": false}
    ]);
    let refused = structured(&host.scene_apply(args(bad), &|| false));
    assert_eq!(refused["error"]["code"], "VALIDATION_ERROR");
    assert_eq!(host.revision(), 1);
    assert!(
        host.gateway()
            .unwrap()
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .bodies
            .len()
            == 2
    );

    // Persist: the saved file is a valid schema-5 document carrying the
    // authored block verbatim.
    let saved = structured(
        &host
            .dispatch(
                tools::SCENE_SAVE,
                args(mutation(&host, 1, Uuid::from_u128(802))),
                &|| false,
            )
            .unwrap(),
    );
    assert_eq!(saved["ok"], true, "{saved}");
    let on_disk = fs::read(root.join("main.scene.json")).unwrap();
    let manifest = ProjectManifest::parse(MANIFEST).unwrap();
    let scene = Scene::parse(&on_disk, &manifest).unwrap();
    assert_eq!(scene.schema_version, luxury_scene::SCENE_SCHEMA_VERSION);
    let scene3d = scene.scene3d.expect("persisted scene3d");
    assert_eq!(scene3d.bodies.len(), 2);
    assert_eq!(scene3d.character, player);
    assert!((scene3d.speed - 4.0).abs() < 1e-6);
    assert!(scene3d.camera.is_some());
    assert_eq!(host.gateway().unwrap().scene().scene3d, Some(scene3d));

    // Undo the authoring batch: the document is 2D again, body and
    // trigger ids are released, and the 3D read reports NOT_FOUND.
    let undone = structured(
        &host
            .dispatch(
                tools::SCENE_UNDO,
                {
                    let mut value = mutation(&host, 1, Uuid::from_u128(803));
                    value["undo_id"] = json!(undo_id);
                    args(value)
                },
                &|| false,
            )
            .unwrap(),
    );
    assert_eq!(
        undone["ok"],
        true,
        "{undone} rev={} undo_id={undo_id}",
        host.revision()
    );
    assert_eq!(host.gateway().unwrap().scene().scene3d, None);
    let mut list = scope(&host);
    list["kind"] = json!("summary");
    assert_eq!(
        structured(&host.scene3d_list(args(list)))["error"]["code"],
        "NOT_FOUND"
    );
}

/// 3D operations are validated before the gateway sees them: closed
/// wire shapes, unknown op names, bad enum values, malformed vectors.
#[test]
fn scene3d_wire_shapes_are_closed_and_validated() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player = Uuid::from_u128(1);
    let open = json!([
        {"op": "set_scene3d", "character": player.to_string(), "speed": 4.0, "gravity": 9.81}
    ]);
    for (operations, code) in [
        // A body needs every field; no implicit defaults.
        (
            json!([{"op": "create_body3d", "body": {"body_id": player.to_string(), "name": "P"}}]),
            "VALIDATION_ERROR",
        ),
        // Trigger kind is a closed enum.
        (
            json!([{"op": "create_trigger3d", "trigger": {"trigger_id": player.to_string(), "name": "T",
                    "kind": "teleport", "half_extents": [1.0, 1.0, 1.0], "center": [0.0, 0.0, 0.0]}}]),
            "VALIDATION_ERROR",
        ),
        // Vectors are exactly three numbers.
        (
            json!([{"op": "create_body3d", "body": {"body_id": player.to_string(), "name": "P",
                    "half_extents": [1.0, 1.0], "center": [0.0, 0.0, 0.0], "dynamic": true}}]),
            "VALIDATION_ERROR",
        ),
        // Unknown extra fields on a wire shape are refused.
        (
            json!([{"op": "set_scene3d", "speed": 4.0, "gravity": 9.81, "cheat": true}]),
            "VALIDATION_ERROR",
        ),
        // Opening needs explicit speed and gravity.
        (
            json!([{"op": "set_scene3d", "character": player.to_string()}]),
            "VALIDATION_ERROR",
        ),
    ] {
        let mut request = mutation(&host, 0, Uuid::from_u128(810));
        request["operations"] = operations.clone();
        let refused = structured(&host.scene_apply(args(request), &|| false));
        assert_eq!(refused["error"]["code"], code, "{operations}");
    }
    // A well-formed opening with a body commits.
    let mut request = mutation(&host, 0, Uuid::from_u128(811));
    request["operations"] = json!([
        open[0].clone(),
        {"op": "create_body3d", "body": {"body_id": player.to_string(), "name": "Player",
         "half_extents": [0.5, 1.0, 0.5], "center": [0.0, 1.0, 0.0], "dynamic": true}}
    ]);
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(host.revision(), 1);
}

/// `set_scene3d.light` over the wire: an object sets it (read back with
/// the scene), JSON null clears it, a zero vector or an extra field on
/// the light shape is a `VALIDATION_ERROR`, and an absent field leaves
/// the light alone.
#[test]
fn scene3d_light_is_set_cleared_and_validated_over_the_wire() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player = Uuid::from_u128(1);
    let open = json!([
        {"op": "set_scene3d", "character": player.to_string(), "speed": 4.0, "gravity": 9.81},
        {"op": "create_body3d", "body": {"body_id": player.to_string(), "name": "Player",
         "half_extents": [0.5, 1.0, 0.5], "center": [0.0, 1.0, 0.0], "dynamic": true}}
    ]);
    let mut request = mutation(&host, 0, Uuid::from_u128(820));
    request["operations"] = open;
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");

    let summary = |host: &McpHost| {
        let mut list = scope(host);
        list["kind"] = json!("summary");
        structured(&host.scene3d_list(args(list)))["data"]["summary"]["light"].clone()
    };
    // f32 round-trips through JSON as the nearest f64 (0.3 → 0.30000001…).
    let is_light = |value: &Value, expected: [f32; 3]| {
        value["direction"].as_array().is_some_and(|direction| {
            direction.len() == 3
                && direction.iter().enumerate().all(|(i, v)| {
                    v.as_f64()
                        .is_some_and(|v| (v - f64::from(expected[i])).abs() < 1e-6)
                })
        })
    };
    let light = [0.3, -0.8, -0.5];
    assert_eq!(summary(&host), Value::Null, "no light on opening");

    // Set: the document keeps the authored direction verbatim.
    let mut request = mutation(&host, 1, Uuid::from_u128(821));
    request["operations"] =
        json!([{"op": "set_scene3d", "light": {"direction": [0.3, -0.8, -0.5]}}]);
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");
    assert!(is_light(&summary(&host), light), "{:?}", summary(&host));
    assert_eq!(
        host.gateway()
            .unwrap()
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .light
            .as_ref()
            .unwrap()
            .direction,
        [0.3, -0.8, -0.5]
    );
    assert_eq!(
        host.gateway().unwrap().scene().schema_version,
        luxury_scene::SCENE_SCHEMA_VERSION
    );

    // An absent field leaves the light alone.
    let mut request = mutation(&host, 2, Uuid::from_u128(822));
    request["operations"] = json!([{"op": "set_scene3d", "speed": 5.0}]);
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");
    assert!(is_light(&summary(&host), light), "{:?}", summary(&host));

    // Refusals, each atomic: zero vector, extra field, bare array.
    for (operations, revision) in [
        (
            json!([{"op": "set_scene3d", "light": {"direction": [0.0, 0.0, 0.0]}}]),
            3u64,
        ),
        (
            json!([{"op": "set_scene3d", "light": {"direction": [1.0, 0.0], "colour": "warm"}}]),
            3u64,
        ),
        (
            json!([{"op": "set_scene3d", "light": [0.0, -1.0, 0.0]}]),
            3u64,
        ),
    ] {
        let mut request = mutation(&host, revision, Uuid::from_u128(823));
        request["operations"] = operations.clone();
        let refused = structured(&host.scene_apply(args(request), &|| false));
        assert_eq!(refused["error"]["code"], "VALIDATION_ERROR", "{operations}");
        assert_eq!(host.revision(), revision, "refused whole: {operations}");
    }
    assert!(is_light(&summary(&host), light), "{:?}", summary(&host));

    // Null clears it.
    let mut request = mutation(&host, 3, Uuid::from_u128(824));
    request["operations"] = json!([{"op": "set_scene3d", "light": null}]);
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(summary(&host), Value::Null);
    assert!(
        host.gateway()
            .unwrap()
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .light
            .is_none()
    );

    // The same contract for the camera — a regression: JSON null used to
    // deserialize as "absent" and the camera was never cleared.
    let camera = json!({"fov_y": 60.0, "near": 0.1, "far": 100.0, "eye": [0.0, 3.0, 8.0],
            "forward": [0.0, -0.2, -1.0], "up": [0.0, 1.0, 0.0]});
    let mut request = mutation(&host, 4, Uuid::from_u128(825));
    request["operations"] = json!([{"op": "set_scene3d", "camera": camera}]);
    assert_eq!(
        structured(&host.scene_apply(args(request), &|| false))["ok"],
        true
    );
    let mut list = scope(&host);
    list["kind"] = json!("summary");
    let with_camera = structured(&host.scene3d_list(args(list)));
    let near = with_camera["data"]["summary"]["camera"]["near"]
        .as_f64()
        .expect("the camera is read back");
    assert!((near - 0.1).abs() < 1e-6, "near={near}");
    let mut request = mutation(&host, 5, Uuid::from_u128(826));
    request["operations"] = json!([{"op": "set_scene3d", "camera": null}]);
    let applied = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(applied["ok"], true, "{applied}");
    assert!(
        host.gateway()
            .unwrap()
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .camera
            .is_none(),
        "JSON null clears the camera"
    );
}

/// `set_body3d.asset` over the wire on the real glTF sample: JSON null
/// unbinds, an object rebinds (read back through `scene3d.list`), an
/// absent field keeps the binding, and a nil id or an extra field on
/// the binding shape is a `VALIDATION_ERROR` that changes nothing.
#[test]
fn set_body3d_rebinds_the_mesh_over_the_wire() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let root = std::env::temp_dir().join(format!("luxury-mcp-rebind-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join("assets")).unwrap();
    for name in [
        "luxury.project.json",
        "main.scene.json",
        "assets/triangle.gltf",
        "assets/twin.gltf",
        "assets/triangle.bin",
        "assets/color.png",
    ] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let host = McpHost::new(&root, all_grants()).unwrap();
    let twin = "7c4a2e10-9b51-4f6a-8e2d-3d5b7a9c1e02";
    let sign_id = {
        let mut list = scope(&host);
        list["kind"] = json!("bodies");
        let bodies = structured(&host.scene3d_list(args(list)));
        let sign = bodies["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|body| body["name"] == "Sign")
            .expect("the Sign body")
            .clone();
        assert_eq!(
            sign["asset"]["node"], 0,
            "bound to the triangle by the document"
        );
        sign["body_id"].as_str().unwrap().to_owned()
    };
    let sign_binding = |host: &McpHost| {
        let mut list = scope(host);
        list["kind"] = json!("bodies");
        let bodies = structured(&host.scene3d_list(args(list)));
        bodies["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|body| body["body_id"] == sign_id)
            .expect("the body is still listed")["asset"]
            .clone()
    };
    let apply = |host: &McpHost, revision: u64, key: u128, operations: Value| {
        let mut request = mutation(host, revision, Uuid::from_u128(key));
        request["operations"] = operations;
        structured(&host.scene_apply(args(request), &|| false))
    };

    // Unbind.
    let applied = apply(
        &host,
        0,
        831,
        json!([{"op": "set_body3d", "body_id": sign_id, "asset": null}]),
    );
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(sign_binding(&host), Value::Null);
    assert_eq!(host.revision(), 1);

    // Rebind to the twin container; a name-only edit keeps it.
    let applied = apply(
        &host,
        1,
        832,
        json!([
            {"op": "set_body3d", "body_id": sign_id, "asset": {"asset_id": twin, "node": 0}},
            {"op": "set_body3d", "body_id": sign_id, "name": "Signpost"}
        ]),
    );
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(sign_binding(&host), json!({"asset_id": twin, "node": 0}));
    assert_eq!(host.revision(), 2);

    // Refusals: nothing changes.
    for (key, operations) in [
        (
            833u128,
            json!([{"op": "set_body3d", "body_id": sign_id,
                    "asset": {"asset_id": "00000000-0000-0000-0000-000000000000", "node": 0}}]),
        ),
        (
            834u128,
            json!([{"op": "set_body3d", "body_id": sign_id,
                    "asset": {"asset_id": twin, "node": 0, "scale": 2.0}}]),
        ),
        (
            835u128,
            json!([{"op": "set_body3d", "body_id": sign_id, "asset": [twin, 0]}]),
        ),
        // Not a glTF asset: the manifest declares none here, so any
        // other id is simply undeclared.
        (
            836u128,
            json!([{"op": "set_body3d", "body_id": sign_id,
                    "asset": {"asset_id": "2f3f1346-2577-43b4-99cf-5e00da8171ad", "node": 7}}]),
        ),
    ] {
        let refused = apply(&host, 2, key, operations.clone());
        assert_eq!(refused["error"]["code"], "VALIDATION_ERROR", "{operations}");
        assert_eq!(host.revision(), 2, "{operations}");
        assert_eq!(
            sign_binding(&host),
            json!({"asset_id": twin, "node": 0}),
            "{operations}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

/// One exchange step: frames to write, then the response id to wait for.
struct Step {
    frames: Vec<Value>,
    then_wait_for: u64,
}

/// Drives the real SDK service loop over an in-memory byte stream with
/// only the host's own cancellation wiring in between. Frames are written
/// raw so the test does not depend on rmcp's client feature. Each step is
/// written and then awaited, so a later step really is "after the response".
/// The service is stopped explicitly instead of waiting for the SDK's
/// multi-second post-EOF drain.
async fn serve_steps(host: McpHost, steps: Vec<Step>) -> Vec<Value> {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncWriteExt, BufReader};
    let stop = std::sync::Arc::new(tokio::sync::Mutex::new(None));
    let stop_in = stop.clone();
    let (client, server) = tokio::io::duplex(1 << 20);
    let service = tokio::spawn(async move {
        let (server_read, server_write) = tokio::io::split(server);
        let running = host
            .serve((server_read, server_write))
            .await
            .unwrap_or_else(|error| panic!("initialize over duplex failed: {error:?}"));
        *stop_in.lock().await = Some(running.cancellation_token());
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), running.waiting()).await;
    });
    let (reader, mut writer) = tokio::io::split(client);
    // One duplex buffer serves both directions, so the server's responses
    // are always drained on a worker while this task writes.
    let (responses_tx, mut responses_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(value) = serde_json::from_str(&line) else {
                continue;
            };
            if responses_tx.send(value).is_err() {
                break;
            }
        }
    });
    let mut seen = Vec::new();
    for step in steps {
        for frame in &step.frames {
            writer
                .write_all(frame.to_string().as_bytes())
                .await
                .expect("write frame");
            writer.write_all(b"\n").await.expect("write newline");
        }
        let deadline = tokio::time::sleep(std::time::Duration::from_secs(10));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                value = responses_rx.recv() => {
                    let value = value.expect("response stream open");
                    let done = value["id"].as_u64() == Some(step.then_wait_for);
                    seen.push(value);
                    if done { break; }
                }
                _ = &mut deadline => panic!("no response for id {}", step.then_wait_for),
            }
        }
    }
    drop(writer); // EOF lets the SDK service loop finish.
    if let Some(token) = stop.lock().await.take() {
        token.cancel();
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), service).await;
    seen
}

fn initialize_frame() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }
    })
}
/// A real `notifications/cancelled` reaches the SDK, which links the token
/// to the request id and drops the response of the request it cancelled.
/// Observable contract: no answer for id 7, and a later `scene.list`
/// proves nothing committed. Repeated, because the handler runs on a
/// worker while the service loop keeps reading: the outcome must not
/// depend on scheduling.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sdk_cancellation_notification_prevents_the_commit() {
    for run in 0..8u32 {
        let root = temp_project(0);
        let host = McpHost::new(&root, all_grants()).unwrap();
        let mut request = mutation(&host, 0, Uuid::from_u128(800 + u128::from(run)));
        request["operations"] = json!([create(Uuid::from_u128(88), "Cancelled")]);
        let mut list_args = scope(&host);
        list_args["limit"] = json!(50);
        let frames = serve_steps(
            host,
            vec![
                Step {
                    frames: vec![initialize_frame()],
                    then_wait_for: 1,
                },
                Step {
                    frames: vec![
                        json!({
                            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                            "params": {"name": tools::SCENE_APPLY, "arguments": request}
                        }),
                        // Same write as the request: the SDK links the token
                        // to id 7 and cancels it before the handler commits.
                        json!({
                            "jsonrpc": "2.0", "method": "notifications/cancelled",
                            "params": {"requestId": 7, "reason": "user cancelled"}
                        }),
                        // Read after the cancellation in the same stream.
                        json!({
                            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                            "params": {"name": tools::SCENE_LIST, "arguments": list_args}
                        }),
                    ],
                    // id 7 is never answered; scene.list is the probe.
                    then_wait_for: 9,
                },
            ],
        )
        .await;
        assert!(
            !frames.iter().any(|frame| frame["id"] == 7),
            "run {run}: the SDK drops the response of a cancelled request: {frames:?}"
        );
        let page = &frames
            .iter()
            .find(|frame| frame["id"] == 9)
            .expect("scene.list answered")["result"]["structuredContent"]["data"];
        assert_eq!(
            page["revision"], "0",
            "run {run}: a cancelled request must not commit: {page}"
        );
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["entity_id"] != Uuid::from_u128(88).to_string()),
            "run {run}: the cancelled entity must not exist: {page}"
        );
    }
}

/// The project lease outlives both the handler and the client connection:
/// it is held while the service is alive and released only when shutdown
/// completes. SPEC §6: shutdown waits for the worker before releasing the
/// project lock, so a second owner never races a live gateway.
///
/// This is a sequence test, not a timing test. The apply is *answered*
/// before the disconnect, so the handler is known to have finished while
/// the lease is asserted busy; nothing depends on how long the commit took.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_lease_is_released_only_after_the_service_shuts_down() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let root = bare_project(2000);
    let host = McpHost::new(&root, all_grants()).unwrap();
    // Fixture ids are 1..=2000, so 5000 is free and the create is valid.
    let mut request = mutation(&host, 0, Uuid::from_u128(900));
    request["operations"] = json!([create(Uuid::from_u128(5000), "Committed before disconnect")]);
    let (client, server) = tokio::io::duplex(1 << 20);
    let served = tokio::spawn(async move {
        let (server_read, server_write) = tokio::io::split(server);
        let running = host
            .serve((server_read, server_write))
            .await
            .expect("initialize over duplex");
        running.waiting().await.expect("service loop")
    });
    let (reader, mut writer) = tokio::io::split(client);
    let mut lines = BufReader::new(reader).lines();
    for frame in [
        initialize_frame(),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": tools::SCENE_APPLY, "arguments": request}
        }),
    ] {
        writer
            .write_all(frame.to_string().as_bytes())
            .await
            .expect("write frame");
        writer.write_all(b"\n").await.expect("write newline");
    }
    // Wait for the handler's own answer, so it has finished its commit.
    let mut answered = None;
    for _ in 0..4 {
        let line = tokio::time::timeout(std::time::Duration::from_secs(10), lines.next_line())
            .await
            .expect("answer before deadline")
            .expect("read line")
            .expect("utf8 line");
        let value: Value = serde_json::from_str(&line).expect("response is JSON");
        if value["id"] == 7 {
            answered = Some(value);
            break;
        }
    }
    let answered = answered.expect("apply answered");
    assert_eq!(
        answered["result"]["structuredContent"]["ok"], true,
        "{answered}"
    );

    // The handler is done, yet the lease is still held: the service, and
    // with it the gateway, is alive until shutdown completes.
    assert!(
        matches!(ProjectOwner::try_acquire(&root), Err(OwnerError::Busy)),
        "the lease stays held while the MCP service is alive"
    );

    // Disconnect: EOF makes the SDK service loop exit and drop the host.
    drop(writer);
    drop(lines);
    tokio::time::timeout(std::time::Duration::from_secs(30), served)
        .await
        .expect("service shuts down after disconnect")
        .expect("service task");
    let owner =
        ProjectOwner::try_acquire(&root).expect("the lease is released once shutdown completed");
    drop(owner);
}
/// Two identical mutating requests in the same flight must not commit
/// twice. The host serialises commands on one gateway lock with no await
/// between `begin` and `finish`, so the second request blocks, then finds
/// a finished receipt and replays it. Observable contract: every answer
/// carries the same receipt, and the revision rose exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn identical_requests_in_one_flight_commit_once_and_share_the_receipt() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let root = temp_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let key = Uuid::from_u128(910);
    let mut request = mutation(&host, 0, key);
    request["operations"] = json!([create(Uuid::from_u128(91), "Once")]);
    let mut list_args = scope(&host);
    list_args["limit"] = json!(50);
    let (client, server) = tokio::io::duplex(1 << 20);
    let served = tokio::spawn(async move {
        let (server_read, server_write) = tokio::io::split(server);
        let running = host
            .serve((server_read, server_write))
            .await
            .expect("initialize over duplex");
        running.waiting().await.expect("service loop")
    });
    let (reader, writer) = tokio::io::split(client);
    let mut writer = Some(writer);
    let mut lines = BufReader::new(reader).lines();
    let mut frames = vec![initialize_frame()];
    // Same arguments, same request key, different JSON-RPC ids, one write.
    for id in 2..=5u64 {
        frames.push(json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tools::SCENE_APPLY, "arguments": request.clone()}
        }));
    }
    // The list is sent only after every apply has answered, so it must
    // observe the committed state: a list raced against the applies
    // could legitimately run before the single commit.
    let list_frame = json!({
        "jsonrpc": "2.0", "id": 9, "method": "tools/call",
        "params": {"name": tools::SCENE_LIST, "arguments": list_args}
    });
    let mut wire = String::new();
    for frame in &frames {
        wire.push_str(&frame.to_string());
        wire.push('\n');
    }
    writer
        .as_mut()
        .expect("writer open")
        .write_all(wire.as_bytes())
        .await
        .expect("write frames");

    // The SDK answers concurrent requests in any order, so collect until
    // every apply has answered; then ask for the page, close our half
    // and drain whatever is still in flight until EOF.
    let mut answers = Vec::new();
    let mut page = None;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut closed = false;
    let mut listed = false;
    while !closed || answers.len() < 4 || page.is_none() {
        let line = tokio::time::timeout_at(deadline, lines.next_line())
            .await
            .expect("answers before deadline")
            .expect("read line")
            .expect("utf8 line");
        let value: Value = serde_json::from_str(&line).expect("response is JSON");
        if value["id"].as_u64().is_some_and(|id| (2..=5).contains(&id)) {
            answers.push(value);
        } else if value["id"].as_u64() == Some(9) {
            page = Some(value);
        }
        if !listed && answers.len() == 4 {
            let mut frame = list_frame.to_string();
            frame.push('\n');
            writer
                .as_mut()
                .expect("writer open")
                .write_all(frame.as_bytes())
                .await
                .expect("write list");
            listed = true;
        }
        if !closed && listed && page.is_some() {
            drop(writer.take());
            closed = true;
        }
    }
    drop(lines);
    tokio::time::timeout(std::time::Duration::from_secs(30), served)
        .await
        .expect("service shuts down")
        .expect("service task");

    assert_eq!(answers.len(), 4, "every duplicate is answered: {answers:?}");
    let bodies: Vec<&Value> = answers
        .iter()
        .map(|a| &a["result"]["structuredContent"])
        .collect();
    for body in &bodies {
        assert_eq!(body["ok"], true, "{body}");
    }
    let first = &bodies[0]["data"];
    for body in &bodies[1..] {
        assert_eq!(
            body["data"], *first,
            "a replay must return the original receipt, not a second commit"
        );
    }
    assert_eq!(
        first["revision_after"], "1",
        "committed exactly once: {first}"
    );
    let page = page.expect("scene.list answered");
    let items = page["result"]["structuredContent"]["data"]["items"]
        .as_array()
        .expect("items");
    assert_eq!(
        items.len(),
        2,
        "the fixture entity plus one create: {items:?}"
    );
    assert!(
        items
            .iter()
            .filter(|e| e["entity_id"] == Uuid::from_u128(91).to_string())
            .count()
            == 1,
        "the created entity exists exactly once: {items:?}"
    );
}

/// Cancellation is not rollback: a notification that arrives after the
/// command committed leaves the receipt and the scene untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_after_the_commit_does_not_roll_back() {
    let root = temp_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let mut request = mutation(&host, 0, Uuid::from_u128(801));
    request["operations"] = json!([create(Uuid::from_u128(89), "Committed")]);
    let mut list_args = scope(&host);
    list_args["limit"] = json!(50);
    let frames = serve_steps(
        host,
        vec![
            Step {
                frames: vec![initialize_frame()],
                then_wait_for: 1,
            },
            // The apply is answered first, so the handler has committed.
            Step {
                frames: vec![json!({
                    "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                    "params": {"name": tools::SCENE_APPLY, "arguments": request}
                })],
                then_wait_for: 7,
            },
            Step {
                frames: vec![
                    json!({
                        "jsonrpc": "2.0", "method": "notifications/cancelled",
                        "params": {"requestId": 7, "reason": "too late"}
                    }),
                    json!({
                        "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                        "params": {"name": tools::SCENE_LIST, "arguments": list_args}
                    }),
                ],
                then_wait_for: 9,
            },
        ],
    )
    .await;
    let applied = &frames
        .iter()
        .find(|frame| frame["id"] == 7)
        .expect("a committed command is answered, not cancelled")["result"]["structuredContent"];
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(applied["data"]["revision_after"], "1", "{applied}");
    let page = &frames
        .iter()
        .find(|frame| frame["id"] == 9)
        .expect("scene.list answered")["result"]["structuredContent"]["data"];
    assert_eq!(
        page["revision"], "1",
        "cancellation is not a rollback: {page}"
    );
}

fn dispatch_json(host: &McpHost, name: &str, value: Value) -> Value {
    structured(&host.dispatch(name, args(value), &|| false).unwrap())
}

fn wait_for_job(host: &McpHost, job_id: &str) -> Value {
    for _ in 0..200 {
        let mut body = dispatch_json(
            host,
            tools::JOBS_GET,
            json!({
                "session_id": host.session_id(),
                "job_id": job_id,
                "limit": 50
            }),
        );
        let data = body["data"].take();
        if matches!(
            data["state"].as_str(),
            Some("succeeded" | "failed" | "cancelled")
        ) {
            return data;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("diagnostic job {job_id} did not finish in time");
}

#[test]
fn diagnostics_start_pages_idempotency_and_cancel() {
    let root = temp_project(1);
    let host = McpHost::new(&root, HostPolicy::read_only()).unwrap();
    let req_key = Uuid::from_u128(9001);
    let start = dispatch_json(
        &host,
        tools::DIAGNOSTICS_START,
        json!({
            "session_id": host.session_id(),
            "scene_id": host.scene_id,
            "expected_revision": "0",
            "request_key": req_key,
            "checks": ["scene_integrity"]
        }),
    );
    assert_eq!(start["ok"], true, "{start}");
    let job_id = start["data"]["job_id"].as_str().unwrap().to_owned();
    assert_eq!(start["data"]["source_revision"], "0");

    // Idempotent replay returns the same job_id.
    let replay = dispatch_json(
        &host,
        tools::DIAGNOSTICS_START,
        json!({
            "session_id": host.session_id(),
            "scene_id": host.scene_id,
            "expected_revision": "0",
            "request_key": req_key,
            "checks": ["scene_integrity"]
        }),
    );
    assert_eq!(replay["ok"], true, "{replay}");
    assert_eq!(replay["data"]["job_id"], job_id);

    // Same request_key with different arguments is IDEMPOTENCY_CONFLICT.
    let conflict = dispatch_json(
        &host,
        tools::DIAGNOSTICS_START,
        json!({
            "session_id": host.session_id(),
            "scene_id": host.scene_id,
            "expected_revision": "1",
            "request_key": req_key,
            "checks": ["scene_integrity"]
        }),
    );
    assert_eq!(conflict["ok"], false, "{conflict}");
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");

    // Wait for completion and verify findings.
    let finished = wait_for_job(&host, &job_id);
    assert_eq!(finished["state"], "succeeded");
    assert_eq!(finished["progress"], 100);
    let items = finished["items"].as_array().unwrap();
    assert!(
        items.iter().any(|d| d["code"] == "SCENE_INTEGRITY_OK"),
        "{finished}"
    );

    // Cancel on a finished job is safe and creates no side effects.
    let cancel_done = dispatch_json(
        &host,
        tools::JOBS_CANCEL,
        json!({"session_id": host.session_id(), "job_id": job_id}),
    );
    assert_eq!(cancel_done["ok"], true);
    assert_eq!(cancel_done["data"]["state"], "succeeded");
    assert_eq!(cancel_done["data"]["cancel_requested"], false);

    // Now pause workers to test cooperative cancel & QUEUE_FULL.
    host.jobs.set_hold_workers(true);
    let held = dispatch_json(
        &host,
        tools::DIAGNOSTICS_START,
        json!({
            "session_id": host.session_id(),
            "scene_id": host.scene_id,
            "expected_revision": "0",
            "request_key": Uuid::from_u128(9002),
            "checks": ["scene_integrity"]
        }),
    );
    assert_eq!(held["ok"], true, "{held}");
    let held_id = held["data"]["job_id"].as_str().unwrap().to_owned();
    // Wait briefly until worker picks it up (or keep queued/running), then fill queue.
    for _ in 0..50 {
        if host.jobs.active_and_queued().0 >= 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut queued_ids = Vec::new();
    for idx in 0..jobs::MAX_QUEUED_JOBS + 1 {
        let resp = dispatch_json(
            &host,
            tools::DIAGNOSTICS_START,
            json!({
                "session_id": host.session_id(),
                "scene_id": host.scene_id,
                "expected_revision": "0",
                "request_key": Uuid::from_u128(9100 + idx as u128),
                "checks": ["scene_integrity"]
            }),
        );
        if resp["ok"] == true {
            queued_ids.push(resp["data"]["job_id"].as_str().unwrap().to_owned());
        } else {
            assert_eq!(resp["error"]["code"], "QUEUE_FULL", "{resp}");
            break;
        }
    }
    assert!(queued_ids.len() >= jobs::MAX_QUEUED_JOBS);
    // Cancel the held job and one queued job.
    let cancel_held = dispatch_json(
        &host,
        tools::JOBS_CANCEL,
        json!({"session_id": host.session_id(), "job_id": held_id}),
    );
    assert_eq!(cancel_held["ok"], true);
    assert_eq!(cancel_held["data"]["cancel_requested"], true);
    host.jobs.set_hold_workers(false);
    let cancelled = wait_for_job(&host, &held_id);
    assert_eq!(cancelled["state"], "cancelled");
    assert_eq!(cancelled["items"], json!([]));
    for qid in &queued_ids {
        let _ = wait_for_job(&host, qid);
    }
}

#[test]
fn scene3d_writes_rotation_scale_and_shape_over_the_wire() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player_id = Uuid::from_u128(1).to_string();
    let prop_id = Uuid::from_u128(2).to_string();
    let half_angle = 20.0_f32.to_radians() * 0.5;
    let rot = [half_angle.sin(), 0.0, 0.0, half_angle.cos()];

    let mut request = mutation(&host, 0, Uuid::from_u128(9501));
    request["operations"] = json!([
        {
            "op": "set_scene3d",
            "character": player_id,
            "speed": 5.0,
            "gravity": 9.81
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": player_id,
                "name": "Player",
                "half_extents": [0.5, 1.0, 0.5],
                "center": [0.0, 1.0, 0.0],
                "dynamic": true,
                "shape": "capsule"
            }
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": prop_id,
                "name": "Ramp",
                "half_extents": [2.0, 0.2, 4.0],
                "center": [0.0, 0.5, 5.0],
                "dynamic": false,
                "rotation_xyzw": rot,
                "scale": [1.0, 1.0, 1.5],
                "shape": "box"
            }
        }
    ]);
    let created = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(created["ok"], true, "{created}");

    let mut list_args = scope(&host);
    list_args["kind"] = json!("bodies");
    list_args["limit"] = json!(10);
    let list = structured(&host.scene3d_list(args(list_args)));
    assert_eq!(list["ok"], true, "{list}");
    let bodies = list["data"]["items"].as_array().unwrap();
    let player = bodies.iter().find(|b| b["name"] == "Player").unwrap();
    assert_eq!(player["shape"], "capsule");
    let ramp = bodies.iter().find(|b| b["name"] == "Ramp").unwrap();
    assert_eq!(ramp["scale"], json!([1.0, 1.0, 1.5]));
    assert_eq!(ramp["active"], true);
}

#[test]
fn scene3d_writes_schema8_movers_tags_and_interactive_triggers_over_the_wire() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player_id = Uuid::from_u128(1).to_string();
    let gate_id = Uuid::from_u128(2).to_string();
    let switch_id = Uuid::from_u128(3).to_string();

    let mut request = mutation(&host, 0, Uuid::from_u128(9601));
    request["operations"] = json!([
        {
            "op": "set_scene3d",
            "character": player_id,
            "speed": 5.0,
            "gravity": 9.81
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": player_id,
                "name": "Player",
                "half_extents": [0.5, 1.0, 0.5],
                "center": [0.0, 1.0, 0.0],
                "dynamic": true,
                "shape": "capsule"
            }
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": gate_id,
                "name": "LiftGate",
                "half_extents": [1.5, 1.5, 0.25],
                "center": [0.0, 1.5, 5.0],
                "dynamic": false,
                "active": true,
                "tags": ["gate"],
                "mover": {"kind": "linear", "delta": [0.0, 3.0, 0.0], "speed": 1.2, "ping_pong": true}
            }
        },
        {
            "op": "create_trigger3d",
            "trigger": {
                "trigger_id": switch_id,
                "name": "GateSwitch",
                "kind": "interactive",
                "half_extents": [1.0, 1.0, 1.0],
                "center": [0.0, 1.0, 3.0],
                "tags": ["switch"],
                "action": {"op": "toggle_body_active", "target_body": gate_id}
            }
        }
    ]);
    let created = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(created["ok"], true, "{created}");
}

#[test]
fn schema10_si_physics_roundtrip_and_null_reset_over_wire() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player_id = Uuid::from_u128(1).to_string();
    let crate_id = Uuid::from_u128(2).to_string();

    let mut request = mutation(&host, 0, Uuid::from_u128(9701));
    request["operations"] = json!([
        {
            "op": "set_scene3d",
            "character": player_id,
            "speed": 5.0,
            "gravity": 9.80665,
            "air_density": 0.0
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": player_id,
                "name": "Player",
                "half_extents": [0.5, 1.0, 0.5],
                "center": [0.0, 1.0, 0.0],
                "dynamic": true,
                "material": "character"
            }
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": crate_id,
                "name": "SteelCrate",
                "half_extents": [0.5, 0.5, 0.5],
                "center": [2.0, 0.5, 0.0],
                "dynamic": true,
                "material": "steel",
                "mass_kg": 45.0,
                "restitution": 0.45,
                "friction": [0.5, 0.35]
            }
        }
    ]);
    let created = structured(&host.scene_apply(args(request), &|| false));
    assert_eq!(created["ok"], true, "{created}");

    let mut list_args = scope(&host);
    list_args["kind"] = json!("bodies");
    list_args["limit"] = json!(10);
    let list = structured(&host.scene3d_list(args(list_args)));
    assert_eq!(list["ok"], true, "{list}");
    let crate_entry = list["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["body_id"] == crate_id)
        .unwrap();
    assert_eq!(crate_entry["material"], "steel");
    assert_eq!(crate_entry["mass_kg"], 45.0);

    // Null clears optional SI overrides cleanly.
    let mut clear_req = mutation(&host, 1, Uuid::from_u128(9702));
    clear_req["operations"] = json!([
        {
            "op": "set_body3d",
            "body_id": crate_id,
            "mass_kg": null,
            "restitution": null,
            "friction": null
        },
        {
            "op": "set_scene3d",
            "air_density": null
        }
    ]);
    let cleared = structured(&host.scene_apply(args(clear_req), &|| false));
    assert_eq!(cleared["ok"], true, "{cleared}");
}

#[test]
fn mcp_audit_tools_inspect_scene3d_terrain_and_playtest_over_wire() {
    let root = bare_project(0);
    let host = McpHost::new(&root, all_grants()).unwrap();
    let player_id = Uuid::from_u128(1).to_string();
    let wall_id = Uuid::from_u128(2).to_string();

    let mut req = mutation(&host, 0, Uuid::from_u128(9801));
    req["operations"] = json!([
        {
            "op": "set_scene3d",
            "character": player_id,
            "speed": 5.0,
            "gravity": 9.80665
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": player_id,
                "name": "Player",
                "half_extents": [0.4, 0.9, 0.4],
                "center": [0.0, 1.0, 0.0],
                "dynamic": true,
                "shape": "capsule"
            }
        },
        {
            "op": "create_body3d",
            "body": {
                "body_id": wall_id,
                "name": "BlockingWall",
                "half_extents": [2.0, 2.0, 2.0],
                "center": [10.0, 1.0, 0.0],
                "dynamic": false
            }
        }
    ]);
    let created = structured(&host.scene_apply(args(req), &|| false));
    assert_eq!(created["ok"], true, "{created}");

    let audit_res = structured(
        &host
            .dispatch(tools::SCENE_AUDIT, args(scope(&host)), &|| false)
            .unwrap(),
    );
    assert_eq!(audit_res["ok"], true, "{audit_res}");
    assert_eq!(audit_res["data"]["body_count"], 2);
    assert_eq!(audit_res["data"]["dynamic_count"], 1);
    assert_eq!(audit_res["data"]["has_terrain"], false);

    let mut height_args = scope(&host);
    height_args["x"] = json!(5.0);
    height_args["z"] = json!(-3.0);
    let height_res = structured(
        &host
            .dispatch(tools::TERRAIN_SAMPLE_HEIGHT, args(height_args), &|| false)
            .unwrap(),
    );
    assert_eq!(height_res["ok"], true, "{height_res}");
    assert_eq!(height_res["data"]["has_terrain"], false);
    assert_eq!(height_res["data"]["height_m"], Value::Null);

    let mut playtest_args = scope(&host);
    playtest_args["waypoints"] = json!([[0.0, 0.0, 0.0], [10.0, 0.5, 0.0]]);
    let playtest_res = structured(
        &host
            .dispatch(tools::PLAYTEST_AUDIT, args(playtest_args), &|| false)
            .unwrap(),
    );
    assert_eq!(playtest_res["ok"], true, "{playtest_res}");
    assert_eq!(playtest_res["data"]["waypoints_tested"], 2);
    assert_eq!(playtest_res["data"]["reachable_count"], 1);
    assert_eq!(
        playtest_res["data"]["stuck_locations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

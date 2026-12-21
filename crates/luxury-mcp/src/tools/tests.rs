use super::*;
use crate::wire::decode;

fn object(value: &Value) -> JsonObject {
    value.as_object().cloned().expect("object")
}

#[test]
fn catalog_is_three_read_only_tools() {
    let tools = catalog();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, TOOL_NAMES);
    for tool in tools {
        assert!(tool.output_schema.is_some());
        let annotations = tool.annotations.as_ref().expect("annotations");
        assert_eq!(annotations.read_only_hint, Some(true));
        assert_eq!(annotations.destructive_hint, Some(false));
        assert_eq!(annotations.idempotent_hint, Some(true));
        let input = Value::Object((*tool.input_schema).clone());
        assert_eq!(input["additionalProperties"], false);
        let output = Value::Object(tool.output_schema.as_ref().unwrap().as_ref().clone());
        assert_eq!(output["$schema"], JSON_SCHEMA);
        assert_eq!(output["additionalProperties"], false);
    }
}

#[test]
fn mutation_arguments_are_closed_and_typed() {
    let base = json!({
        "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
        "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
        "expected_revision": "0",
        "request_key": "52624274-b0bd-4b37-afb7-859a3b64001a",
        "operations": [{
            "op": "create",
            "entity": {
                "entity_id": "dc23333b-133c-41c3-a358-858884d09351",
                "parent_id": null,
                "name": "Cube",
                "local_transform": {
                    "translation": [0, 0, 0],
                    "rotation_xyzw": [0, 0, 0, 1],
                    "scale": [1, 1, 1]
                }
            }
        }]
    });
    assert!(decode::<ApplyArgs>(Some(object(&base))).is_ok());
    let mut missing_parent = base.clone();
    missing_parent["operations"][0]["entity"]
        .as_object_mut()
        .unwrap()
        .remove("parent_id");
    assert!(decode::<ApplyArgs>(Some(object(&missing_parent))).is_err());
    let mut forged = base.clone();
    forged["grant"] = json!("scene.write");
    assert!(decode::<ApplyArgs>(Some(object(&forged))).is_err());
    let mut unknown_op = base.clone();
    unknown_op["operations"][0]["op"] = json!("reparent");
    assert!(decode::<ApplyArgs>(Some(object(&unknown_op))).is_err());
    let mut bad_rev = base.clone();
    bad_rev["expected_revision"] = json!("01");
    assert!(decode::<ApplyArgs>(Some(object(&bad_rev))).is_ok()); // lexical check is host-side
    let mut extra_transform = base.clone();
    extra_transform["operations"][0]["entity"]["local_transform"]["sprite"] = json!("x.png");
    assert!(decode::<ApplyArgs>(Some(object(&extra_transform))).is_err());
    assert!(
        decode::<UndoArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "expected_revision": "1",
            "request_key": "52624274-b0bd-4b37-afb7-859a3b64001a",
            "undo_id": "dc23333b-133c-41c3-a358-858884d09351"
        }))))
        .is_ok()
    );
}

#[test]
fn arguments_are_closed_and_typed() {
    assert!(
        decode::<SceneListArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "unknown": 1
        }))))
        .is_err()
    );

    let args: SceneListArgs = decode(Some(object(&json!({
        "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
        "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
        "parent_id": null,
        "limit": 50
    }))))
    .unwrap();
    assert_eq!(args.parent_id, Some(None));
    assert_eq!(args.limit, Some(50));

    let args: SceneListArgs = decode(Some(object(&json!({
        "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
        "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a"
    }))))
    .unwrap();
    assert_eq!(args.parent_id, None);
    assert_eq!(args.cursor, None);

    for bad_limit in [json!(-1), json!(1.5), json!("50")] {
        let result = decode::<SceneListArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "limit": bad_limit
        }))));
        assert!(result.is_err(), "{bad_limit}");
    }
    assert!(
        decode::<DiagnosticsStartArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "expected_revision": "0",
            "request_key": "52624274-b0bd-4b37-afb7-859a3b64001a",
            "checks": ["scene_integrity"]
        }))))
        .is_ok()
    );
    assert!(
        decode::<DiagnosticsStartArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "expected_revision": "0",
            "request_key": "52624274-b0bd-4b37-afb7-859a3b64001a",
            "checks": ["unknown_check"]
        }))))
        .is_err()
    );
    assert!(
        decode::<JobsGetArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "job_id": "52624274-b0bd-4b37-afb7-859a3b64001a"
        }))))
        .is_ok()
    );
    assert!(
        decode::<JobsCancelArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "job_id": "52624274-b0bd-4b37-afb7-859a3b64001a",
            "extra": 1
        }))))
        .is_err()
    );
    // Range is enforced by the host after decoding, so 0 and 201 decode
    // successfully and are rejected with VALIDATION_ERROR at execution.
    assert!(
        decode::<SceneListArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "limit": 0
        }))))
        .is_ok()
    );
    assert!(
        decode::<SceneAuditArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a"
        }))))
        .is_ok()
    );
    assert!(
        decode::<TerrainSampleHeightArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "x": 12.5,
            "z": -4.0,
            "extra": true
        }))))
        .is_err()
    );
    assert!(
        decode::<PlaytestAuditArgs>(Some(object(&json!({
            "session_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "scene_id": "21f8b376-5494-4b7d-8721-03d193b4d59a",
            "waypoints": [[0.0, 0.0, 0.0], [10.0, 1.0, -5.0]]
        }))))
        .is_ok()
    );
}

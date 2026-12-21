use super::schemas::{envelope_output_schema, rev_schema, schema, scope_properties};
use super::*;

pub(super) fn scene_audit_input_schema() -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id"],
        "properties": scope_properties(),
    }))
}

pub(super) fn scene_audit_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "revision", "body_count", "dynamic_count", "light_count",
            "has_terrain", "water_count", "passed", "warnings"
        ],
        "properties": {
            "revision": rev_schema(),
            "body_count": {"type": "integer", "minimum": 0},
            "dynamic_count": {"type": "integer", "minimum": 0},
            "light_count": {"type": "integer", "minimum": 0},
            "has_terrain": {"type": "boolean"},
            "water_count": {"type": "integer", "minimum": 0},
            "passed": {"type": "boolean"},
            "warnings": {"type": "array", "items": {"type": "string", "maxLength": 512}}
        }
    }))
}

pub(super) fn terrain_sample_height_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert(
        "x".to_owned(),
        json!({"type": "number", "minimum": -1_000_000.0, "maximum": 1_000_000.0}),
    );
    map.insert(
        "z".to_owned(),
        json!({"type": "number", "minimum": -1_000_000.0, "maximum": 1_000_000.0}),
    );
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id", "x", "z"],
        "properties": properties,
    }))
}

pub(super) fn terrain_sample_height_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "has_terrain", "height_m"],
        "properties": {
            "revision": rev_schema(),
            "has_terrain": {"type": "boolean"},
            "height_m": {"oneOf": [{"type": "number"}, {"type": "null"}]}
        }
    }))
}

pub(super) fn playtest_audit_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert(
        "waypoints".to_owned(),
        json!({
            "type": "array",
            "minItems": 1,
            "maxItems": 64,
            "items": {
                "type": "array",
                "minItems": 3,
                "maxItems": 3,
                "items": {"type": "number", "minimum": -1_000_000.0, "maximum": 1_000_000.0}
            }
        }),
    );
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id", "waypoints"],
        "properties": properties,
    }))
}

pub(super) fn playtest_audit_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "waypoints_tested", "reachable_count", "stuck_locations"],
        "properties": {
            "revision": rev_schema(),
            "waypoints_tested": {"type": "integer", "minimum": 0},
            "reachable_count": {"type": "integer", "minimum": 0},
            "stuck_locations": {
                "type": "array",
                "items": {
                    "type": "array",
                    "minItems": 3,
                    "maxItems": 3,
                    "items": {"type": "number"}
                }
            }
        }
    }))
}

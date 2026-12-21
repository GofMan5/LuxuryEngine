use super::schemas::{
    envelope_output_schema, error_schema, rev_schema, schema, scope_properties, uuid_schema,
};
use super::*;

pub(super) fn diagnostics_start_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert("expected_revision".to_owned(), rev_schema());
    map.insert("request_key".to_owned(), uuid_schema());
    map.insert(
        "checks".to_owned(),
        json!({
            "type": "array",
            "minItems": 1,
            "maxItems": 1,
            "uniqueItems": true,
            "items": {"type": "string", "enum": ["scene_integrity"]}
        }),
    );
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id", "expected_revision", "request_key", "checks"],
        "properties": properties,
    }))
}

pub(super) fn diagnostics_start_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["job_id", "source_revision", "state"],
        "properties": {
            "job_id": uuid_schema(),
            "source_revision": rev_schema(),
            "state": {"type": "string", "enum": ["queued", "running", "succeeded"]}
        }
    }))
}

pub(super) fn jobs_get_input_schema() -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "job_id"],
        "properties": {
            "session_id": uuid_schema(),
            "job_id": uuid_schema(),
            "cursor": {"type": "string", "minLength": 1, "maxLength": 512},
            "limit": {"type": "integer", "minimum": 1, "maximum": luxury_scene::MAX_PAGE_ITEMS, "default": luxury_scene::DEFAULT_PAGE_ITEMS},
        }
    }))
}

fn diagnostic_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["code", "severity", "entity_id", "message"],
        "properties": {
            "code": {"type": "string", "minLength": 1, "maxLength": 64},
            "severity": {"type": "string", "enum": ["info", "warning", "error"]},
            "entity_id": {"oneOf": [uuid_schema(), {"type": "null"}]},
            "message": {"type": "string", "minLength": 1, "maxLength": 512}
        }
    })
}

pub(super) fn jobs_get_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["job_id", "source_revision", "state", "progress", "items", "next_cursor", "error"],
        "properties": {
            "job_id": uuid_schema(),
            "source_revision": rev_schema(),
            "state": {"type": "string", "enum": ["queued", "running", "cancelling", "succeeded", "failed", "cancelled"]},
            "progress": {"oneOf": [{"type": "integer", "minimum": 0, "maximum": 100}, {"type": "null"}]},
            "items": {"type": "array", "maxItems": luxury_scene::MAX_PAGE_ITEMS, "items": diagnostic_schema()},
            "next_cursor": {"oneOf": [{"type": "string", "minLength": 1, "maxLength": 512}, {"type": "null"}]},
            "error": {"oneOf": [error_schema(), {"type": "null"}]}
        }
    }))
}

pub(super) fn jobs_cancel_input_schema() -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "job_id"],
        "properties": {
            "session_id": uuid_schema(),
            "job_id": uuid_schema(),
        }
    }))
}

pub(super) fn jobs_cancel_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["job_id", "state", "cancel_requested"],
        "properties": {
            "job_id": uuid_schema(),
            "state": {"type": "string", "enum": ["queued", "running", "cancelling", "succeeded", "failed", "cancelled"]},
            "cancel_requested": {"type": "boolean"}
        }
    }))
}

pub(super) fn assets_list_input_schema() -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id"],
        "properties": {
            "session_id": uuid_schema(),
            "kind": {"type": "string", "enum": ["texture", "mesh"]},
            "cursor": {"type": "string", "minLength": 1, "maxLength": 512},
            "limit": {"type": "integer", "minimum": 1, "maximum": luxury_scene::MAX_PAGE_ITEMS, "default": luxury_scene::DEFAULT_PAGE_ITEMS},
        }
    }))
}

pub(super) fn assets_list_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["catalog_revision", "items", "next_cursor"],
        "properties": {
            "catalog_revision": rev_schema(),
            "items": {
                "type": "array",
                "maxItems": luxury_scene::MAX_PAGE_ITEMS,
                "items": {
                    "oneOf": [
                        {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["asset_id", "kind", "name", "status"],
                            "properties": {
                                "asset_id": uuid_schema(),
                                "kind": {"type": "string", "enum": ["texture"]},
                                "name": {"type": "string", "minLength": 1, "maxLength": 128},
                                "status": {"type": "string", "enum": ["ready", "missing", "error"]}
                            }
                        },
                        {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["asset_id", "kind", "name", "status", "mesh"],
                            "properties": {
                                "asset_id": uuid_schema(),
                                "kind": {"type": "string", "enum": ["mesh"]},
                                "name": {"type": "string", "minLength": 1, "maxLength": 128},
                                "status": {"type": "string", "enum": ["ready", "missing", "error"]},
                                "mesh": {
                                    "type": "object",
                                    "additionalProperties": false,
                                    "required": ["format", "root_count", "node_count", "mesh_count", "vertex_count", "triangle_count", "image_count"],
                                    "properties": {
                                        "format": {"type": "string", "enum": ["gltf-2.0-static"]},
                                        "root_count": {"type": "integer", "minimum": 0, "maximum": 4096},
                                        "node_count": {"type": "integer", "minimum": 0, "maximum": 65536},
                                        "mesh_count": {"type": "integer", "minimum": 0, "maximum": 4096},
                                        "vertex_count": {"type": "integer", "minimum": 0, "maximum": 1000000},
                                        "triangle_count": {"type": "integer", "minimum": 0, "maximum": 1000000},
                                        "image_count": {"type": "integer", "minimum": 0, "maximum": 4096}
                                    }
                                }
                            }
                        }
                    ]
                }
            },
            "next_cursor": {"oneOf": [{"type": "string", "minLength": 1, "maxLength": 512}, {"type": "null"}]}
        }
    }))
}

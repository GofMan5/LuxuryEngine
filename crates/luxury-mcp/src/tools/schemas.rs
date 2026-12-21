use super::*;

pub(super) fn schema(object: Value) -> Arc<JsonObject> {
    match object {
        Value::Object(map) => Arc::new(map),
        // Local invariant: every call site passes a JSON object literal.
        _ => unreachable!("tool schemas are JSON objects"),
    }
}

pub(super) fn uuid_schema() -> Value {
    json!({
        "type": "string",
        "description": "Canonical lowercase UUID; nil is rejected.",
        "pattern": "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
    })
}

pub(super) fn rev_schema() -> Value {
    json!({
        "type": "string",
        "pattern": "^(0|[1-9][0-9]*)$",
        "description": "Unsigned 64-bit revision in canonical decimal form.",
    })
}

fn transform_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["translation", "rotation_xyzw", "scale"],
        "properties": {
            "translation": {
                "type": "array", "minItems": 3, "maxItems": 3,
                "items": {"type": "number", "minimum": -1_000_000.0, "maximum": 1_000_000.0}
            },
            "rotation_xyzw": {
                "type": "array", "minItems": 4, "maxItems": 4,
                "items": {"type": "number"}
            },
            "scale": {
                "type": "array", "minItems": 3, "maxItems": 3,
                "items": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 10_000.0}
            }
        }
    })
}

fn entity_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["entity_id", "parent_id", "name", "local_transform"],
        "properties": {
            "entity_id": uuid_schema(),
            "parent_id": {"oneOf": [uuid_schema(), {"type": "null"}]},
            "name": {
                "type": "string", "minLength": 1, "maxLength": 128,
                "description": "1..128 UTF-8 bytes; not whitespace-only; no control characters."
            },
            "local_transform": transform_schema()
        }
    })
}

pub(super) fn error_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["code", "message", "current_revision", "retryable"],
        "properties": {
            "code": {
                "type": "string",
                "enum": [
                    "VALIDATION_ERROR", "NOT_FOUND", "WRONG_SESSION", "CURSOR_EXPIRED",
                    "PERMISSION_DENIED", "UNSUPPORTED", "RESOURCE_LIMIT", "QUEUE_FULL",
                    "TIMEOUT", "CANCELLED", "INTERNAL_ERROR", "NO_CHANGE",
                    "REVISION_CONFLICT", "REVISION_EXHAUSTED", "UNDO_NOT_ALLOWED",
                    "UNDO_EXPIRED", "IDEMPOTENCY_CONFLICT", "IDEMPOTENCY_CAPACITY",
                    "REQUEST_IN_PROGRESS", "FILE_CONFLICT", "PLAY_ACTIVE",
                    "SAVE_DURABILITY_UNCONFIRMED"
                ]
            },
            "message": {"type": "string", "minLength": 1, "maxLength": 512},
            "current_revision": {"oneOf": [rev_schema(), {"type": "null"}]},
            "retryable": {"type": "boolean"}
        }
    })
}

pub(super) fn envelope_output_schema(data: Value) -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "$defs": {"data": data, "error": error_schema()},
        "type": "object",
        "additionalProperties": false,
        "required": ["contract_version", "session_id", "ok", "data", "error"],
        "properties": {
            "contract_version": {"const": "0"},
            "session_id": uuid_schema(),
            "ok": {"type": "boolean"},
            "data": {},
            "error": {}
        },
        "oneOf": [
            {
                "properties": {
                    "ok": {"const": true},
                    "data": {"$ref": "#/$defs/data"},
                    "error": {"type": "null"}
                }
            },
            {
                "properties": {
                    "ok": {"const": false},
                    "data": {"type": "null"},
                    "error": {"$ref": "#/$defs/error"}
                }
            }
        ]
    }))
}

pub(super) fn empty_input_schema() -> Arc<JsonObject> {
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "properties": {},
        "required": []
    }))
}

pub(super) fn scope_properties() -> Value {
    json!({
        "session_id": uuid_schema(),
        "scene_id": uuid_schema(),
    })
}

pub(super) fn scene_list_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert(
        "parent_id".to_owned(),
        json!({
            "oneOf": [uuid_schema(), {"type": "null"}],
            "description": "Absent selects all entities; null selects roots; an Id selects direct children."
        }),
    );
    map.insert(
        "cursor".to_owned(),
        json!({"type": "string", "minLength": 1, "maxLength": 512}),
    );
    map.insert(
        "limit".to_owned(),
        json!({"type": "integer", "minimum": 1, "maximum": luxury_scene::MAX_PAGE_ITEMS, "default": luxury_scene::DEFAULT_PAGE_ITEMS}),
    );
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id"],
        "properties": properties,
    }))
}

pub(super) fn entity_get_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    properties
        .as_object_mut()
        .expect("object literal")
        .insert("entity_id".to_owned(), uuid_schema());
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id", "entity_id"],
        "properties": properties,
    }))
}

fn vec3_schema() -> Value {
    json!({
        "type": "array", "minItems": 3, "maxItems": 3,
        "items": {"type": "number", "minimum": -1_000_000_000.0, "maximum": 1_000_000_000.0}
    })
}

/// Read-back binding shape: `{asset_id, node}` or null.
fn asset_binding_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["asset_id", "node"],
        "properties": {
            "asset_id": uuid_schema(),
            "node": {"type": "integer", "minimum": 0, "maximum": 65_535}
        }
    })
}

fn quat_schema() -> Value {
    json!({
        "type": "array", "minItems": 4, "maxItems": 4,
        "items": {"type": "number", "minimum": -2.0, "maximum": 2.0}
    })
}

fn scale3_schema() -> Value {
    json!({
        "type": "array", "minItems": 3, "maxItems": 3,
        "items": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 10_000.0}
    })
}

fn collider_shape_schema() -> Value {
    json!({"type": "string", "enum": ["box", "capsule", "sphere"]})
}

fn tags_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": luxury_scene::MAX_BODY_TAGS,
        "items": {"type": "string", "minLength": 1, "maxLength": luxury_scene::MAX_TAG_BYTES}
    })
}

fn mover3d_schema() -> Value {
    json!({
        "oneOf": [
            {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "delta", "speed"],
                "properties": {
                    "kind": {"const": "linear"},
                    "delta": vec3_schema(),
                    "speed": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
                    "ping_pong": {"type": "boolean"}
                }
            },
            {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "waypoints", "speed"],
                "properties": {
                    "kind": {"const": "patrol"},
                    "waypoints": {"type": "array", "minItems": 2, "maxItems": luxury_scene::MAX_PATROL_WAYPOINTS, "items": vec3_schema()},
                    "speed": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
                    "ping_pong": {"type": "boolean"}
                }
            },
            {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "axis", "angular_speed_deg"],
                "properties": {
                    "kind": {"const": "rotate"},
                    "axis": vec3_schema(),
                    "angular_speed_deg": {"type": "number", "minimum": -100_000.0, "maximum": 100_000.0}
                }
            }
        ]
    })
}

fn trigger_action_schema() -> Value {
    json!({
        "oneOf": [
            {
                "type": "object", "additionalProperties": false,
                "required": ["op", "target_body"],
                "properties": {
                    "op": {"const": "toggle_body_active"},
                    "target_body": uuid_schema()
                }
            },
            {
                "type": "object", "additionalProperties": false,
                "required": ["op", "target_body"],
                "properties": {
                    "op": {"const": "trigger_mover"},
                    "target_body": uuid_schema()
                }
            },
            {
                "type": "object", "additionalProperties": false,
                "required": ["op", "template_body", "offset"],
                "properties": {
                    "op": {"const": "spawn_body"},
                    "template_body": uuid_schema(),
                    "offset": vec3_schema()
                }
            }
        ]
    })
}

fn physics_material_schema() -> Value {
    json!({
        "type": "string",
        "enum": ["concrete", "wood", "steel", "rubber", "ice", "soil", "character"]
    })
}

fn friction_pair_schema() -> Value {
    json!({
        "type": "array", "minItems": 2, "maxItems": 2,
        "items": {"type": "number", "minimum": 0.0, "maximum": 10.0}
    })
}

fn body3d_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["body_id", "name", "half_extents", "center", "dynamic", "asset"],
        "properties": {
            "body_id": uuid_schema(),
            "name": {"type": "string"},
            "half_extents": vec3_schema(),
            "center": vec3_schema(),
            "dynamic": {"type": "boolean"},
            "asset": {"oneOf": [asset_binding_schema(), {"type": "null"}]},
            "rotation_xyzw": quat_schema(),
            "scale": scale3_schema(),
            "shape": collider_shape_schema(),
            "active": {"type": "boolean"},
            "tags": tags_schema(),
            "material": {"oneOf": [physics_material_schema(), {"type": "null"}]},
            "mass_kg": {"oneOf": [{"type": "number", "minimum": 1e-3, "maximum": 1e9}, {"type": "null"}]},
            "restitution": {"oneOf": [{"type": "number", "minimum": 0.0, "maximum": 1.0}, {"type": "null"}]},
            "friction": {"oneOf": [friction_pair_schema(), {"type": "null"}]}
        }
    })
}

fn trigger3d_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["trigger_id", "name", "kind", "half_extents", "center"],
        "properties": {
            "trigger_id": uuid_schema(),
            "name": {"type": "string"},
            "kind": {"type": "string", "enum": ["goal", "hazard", "interactive", "zone"]},
            "half_extents": vec3_schema(),
            "center": vec3_schema(),
            "tags": tags_schema()
        }
    })
}

pub(super) fn scene3d_list_input_schema() -> Arc<JsonObject> {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert(
        "kind".to_owned(),
        json!({"type": "string", "enum": ["bodies", "triggers", "summary"]}),
    );
    map.insert(
        "cursor".to_owned(),
        json!({"type": "string", "minLength": 1, "maxLength": 512}),
    );
    map.insert(
        "limit".to_owned(),
        json!({"type": "integer", "minimum": 1, "maximum": luxury_scene::MAX_PAGE_ITEMS, "default": luxury_scene::DEFAULT_PAGE_ITEMS}),
    );
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": ["session_id", "scene_id", "kind"],
        "properties": properties,
    }))
}

pub(super) fn scene3d_list_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "kind", "next_cursor"],
        "properties": {
            "revision": rev_schema(),
            "kind": {"type": "string", "enum": ["bodies", "triggers", "summary"]},
            "summary": {
                "type": "object",
                "additionalProperties": false,
                "required": ["character", "speed", "gravity", "body_count", "trigger_count", "camera", "light"],
                "properties": {
                    "character": uuid_schema(),
                    "speed": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
                    "gravity": {"type": "number", "minimum": 0.0, "maximum": 1_000_000.0},
                    "body_count": {"type": "integer", "minimum": 0, "maximum": 4096},
                    "trigger_count": {"type": "integer", "minimum": 0, "maximum": 4096},
                    "camera": {
                        "oneOf": [
                            {
                                "type": "object",
                                "additionalProperties": false,
                                "required": ["fov_y", "near", "far", "eye", "forward", "up"],
                                "properties": {
                                    "fov_y": {"type": "number", "exclusiveMinimum": 0.0, "exclusiveMaximum": 179.0},
                                    "near": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
                                    "far": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000_000.0},
                                    "eye": vec3_schema(),
                                    "forward": vec3_schema(),
                                    "up": vec3_schema()
                                }
                            },
                            {"type": "null"}
                        ]
                    },
                    "light": {"oneOf": [light_input_schema(), {"type": "null"}]}
                }
            },
            "items": {
                "type": "array",
                "items": {"oneOf": [body3d_schema(), trigger3d_schema()]}
            },
            "next_cursor": {"oneOf": [{"type": "string", "minLength": 1, "maxLength": 512}, {"type": "null"}]}
        }
    }))
}

fn mutation_properties() -> Value {
    let mut properties = scope_properties();
    let map = properties.as_object_mut().expect("object literal");
    map.insert("expected_revision".to_owned(), rev_schema());
    map.insert("request_key".to_owned(), uuid_schema());
    properties
}

fn closed_mutation_input(properties: Value, extra_required: &[&str]) -> Arc<JsonObject> {
    let mut required = vec!["session_id", "scene_id", "expected_revision", "request_key"];
    required.extend_from_slice(extra_required);
    schema(json!({
        "$schema": JSON_SCHEMA,
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": properties,
    }))
}

pub(super) fn scene_apply_input_schema() -> Arc<JsonObject> {
    let mut properties = mutation_properties();
    properties.as_object_mut().expect("object literal").insert(
        "operations".to_owned(),
        json!({
            "type": "array",
            "minItems": 1,
            "maxItems": luxury_scene::MAX_BATCH_OPERATIONS,
            "items": {"oneOf": [
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "entity"],
                    "properties": {
                        "op": {"const": "create"},
                        "entity": entity_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "entity_id", "name"],
                    "properties": {
                        "op": {"const": "rename"},
                        "entity_id": uuid_schema(),
                        "name": {"type": "string", "minLength": 1, "maxLength": 128}
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "entity_id", "local_transform"],
                    "properties": {
                        "op": {"const": "set_transform"},
                        "entity_id": uuid_schema(),
                        "local_transform": transform_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "entity_id"],
                    "properties": {
                        "op": {"const": "delete"},
                        "entity_id": uuid_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "body"],
                    "properties": {
                        "op": {"const": "create_body3d"},
                        "body": body3d_input_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "body_id"],
                    "properties": {
                        "op": {"const": "set_body3d"},
                        "body_id": uuid_schema(),
                        "name": {"type": "string", "minLength": 1, "maxLength": 128},
                        "half_extents": extents_schema(),
                        "center": vec3_schema(),
                        "dynamic": {"type": "boolean"},
                        // Absent keeps, null unbinds, an object binds (schema 6).
                        "asset": {"oneOf": [asset_binding_schema(), {"type": "null"}]},
                        "rotation_xyzw": quat_schema(),
                        "scale": scale3_schema(),
                        "shape": collider_shape_schema(),
                        "active": {"type": "boolean"},
                        "tags": tags_schema(),
                        "mover": {"oneOf": [mover3d_schema(), {"type": "null"}]},
                        "material": {"oneOf": [physics_material_schema(), {"type": "null"}]},
                        "mass_kg": {"oneOf": [{"type": "number", "minimum": 1e-3, "maximum": 1e9}, {"type": "null"}]},
                        "restitution": {"oneOf": [{"type": "number", "minimum": 0.0, "maximum": 1.0}, {"type": "null"}]},
                        "friction": {"oneOf": [friction_pair_schema(), {"type": "null"}]}
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "body_id"],
                    "properties": {
                        "op": {"const": "delete_body3d"},
                        "body_id": uuid_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "trigger"],
                    "properties": {
                        "op": {"const": "create_trigger3d"},
                        "trigger": trigger3d_input_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "trigger_id"],
                    "properties": {
                        "op": {"const": "set_trigger3d"},
                        "trigger_id": uuid_schema(),
                        "name": {"type": "string", "minLength": 1, "maxLength": 128},
                        "kind": {"type": "string", "enum": ["goal", "hazard", "interactive", "zone"]},
                        "half_extents": extents_schema(),
                        "center": vec3_schema(),
                        "tags": tags_schema(),
                        "action": {"oneOf": [trigger_action_schema(), {"type": "null"}]}
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op", "trigger_id"],
                    "properties": {
                        "op": {"const": "delete_trigger3d"},
                        "trigger_id": uuid_schema()
                    }
                },
                {
                    "type": "object", "additionalProperties": false,
                    "required": ["op"],
                    "properties": {
                        "op": {"const": "set_scene3d"},
                        "character": uuid_schema(),
                        "speed": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
                        "gravity": {"type": "number", "minimum": 0.0, "maximum": 1_000_000.0},
                        "camera": {"oneOf": [camera3d_input_schema(), {"type": "null"}]},
                        "light": {"oneOf": [light_input_schema(), {"type": "null"}]},
                        "air_density": {"oneOf": [{"type": "number", "minimum": 0.0, "maximum": 10000.0}, {"type": "null"}]}
                    }
                }
            ]}
        }),
    );
    closed_mutation_input(properties, &["operations"])
}

/// Positive finite half extents; the same bound the document validator uses.
fn extents_schema() -> Value {
    json!({
        "type": "array", "minItems": 3, "maxItems": 3,
        "items": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000_000.0}
    })
}

fn body3d_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["body_id", "name", "half_extents", "center", "dynamic"],
        "properties": {
            "body_id": uuid_schema(),
            "name": {"type": "string", "minLength": 1, "maxLength": 128},
            "half_extents": extents_schema(),
            "center": vec3_schema(),
            "dynamic": {"type": "boolean"},
            // Visual mesh binding (scene schema 6); collision stays the box.
            "asset": {
                "type": "object",
                "additionalProperties": false,
                "required": ["asset_id", "node"],
                "properties": {
                    "asset_id": uuid_schema(),
                    "node": {"type": "integer", "minimum": 0, "maximum": 65535}
                }
            },
            "rotation_xyzw": quat_schema(),
            "scale": scale3_schema(),
            "shape": collider_shape_schema(),
            "active": {"type": "boolean"},
            "tags": tags_schema(),
            "mover": mover3d_schema(),
            "material": physics_material_schema(),
            "mass_kg": {"type": "number", "minimum": 1e-3, "maximum": 1e9},
            "restitution": {"type": "number", "minimum": 0.0, "maximum": 1.0},
            "friction": friction_pair_schema()
        }
    })
}

fn trigger3d_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["trigger_id", "name", "kind", "half_extents", "center"],
        "properties": {
            "trigger_id": uuid_schema(),
            "name": {"type": "string", "minLength": 1, "maxLength": 128},
            "kind": {"type": "string", "enum": ["goal", "hazard", "interactive", "zone"]},
            "half_extents": extents_schema(),
            "center": vec3_schema(),
            "tags": tags_schema(),
            "action": trigger_action_schema()
        }
    })
}

fn light_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["direction"],
        "properties": {
            "direction": vec3_schema()
        }
    })
}

fn camera3d_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["fov_y", "near", "far", "eye", "forward", "up"],
        "properties": {
            "fov_y": {"type": "number", "exclusiveMinimum": 0.0, "exclusiveMaximum": 179.0},
            "near": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000.0},
            "far": {"type": "number", "exclusiveMinimum": 0.0, "maximum": 1_000_000_000.0},
            "eye": vec3_schema(),
            "forward": vec3_schema(),
            "up": vec3_schema()
        }
    })
}

pub(super) fn scene_undo_input_schema() -> Arc<JsonObject> {
    let mut properties = mutation_properties();
    properties
        .as_object_mut()
        .expect("object literal")
        .insert("undo_id".to_owned(), uuid_schema());
    closed_mutation_input(properties, &["undo_id"])
}

pub(super) fn scene_save_input_schema() -> Arc<JsonObject> {
    closed_mutation_input(mutation_properties(), &[])
}

pub(super) fn apply_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision_before", "revision_after", "undo_id", "affected_ids"],
        "properties": {
            "revision_before": rev_schema(),
            "revision_after": rev_schema(),
            "undo_id": uuid_schema(),
            "affected_ids": {"type": "array", "items": uuid_schema()}
        }
    }))
}

pub(super) fn undo_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision_before", "revision_after", "reverted_undo_id"],
        "properties": {
            "revision_before": rev_schema(),
            "revision_after": rev_schema(),
            "reverted_undo_id": uuid_schema()
        }
    }))
}

pub(super) fn save_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "persisted_revision", "content_sha256"],
        "properties": {
            "revision": rev_schema(),
            "persisted_revision": rev_schema(),
            "content_sha256": {"type": "string", "pattern": "^[0-9a-f]{64}$"}
        }
    }))
}

pub(super) fn host_info_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "contract_version", "session_id", "project_id", "scene_id", "owner_mode",
            "world", "revision", "persisted_revision", "dirty", "grants", "features", "limits"
        ],
        "properties": {
            "contract_version": {"const": "0"},
            "session_id": uuid_schema(),
            "project_id": uuid_schema(),
            "scene_id": uuid_schema(),
            "owner_mode": {"enum": ["editor", "headless"]},
            "world": {"const": "authoring"},
            "revision": rev_schema(),
            "persisted_revision": {"oneOf": [rev_schema(), {"type": "null"}]},
            "dirty": {"type": "boolean"},
            "grants": {"type": "array", "items": {"type": "string"}},
            "features": {"type": "array", "items": {"type": "string"}},
            "limits": {
                "type": "object",
                "additionalProperties": false,
                "required": ["page_items"],
                "properties": {
                    "page_items": {"type": "integer", "minimum": 1, "maximum": luxury_scene::MAX_PAGE_ITEMS},
                    "response_bytes": {"type": "integer", "minimum": 1},
                    "request_bytes": {"type": "integer", "minimum": 1},
                    "json_depth": {"type": "integer", "minimum": 1},
                    "artifact_bytes": {"const": 0},
                    "batch_operations": {"enum": [0, luxury_scene::MAX_BATCH_OPERATIONS]},
                    "queued_commands": {"const": 0},
                    "active_jobs": {"const": crate::jobs::MAX_ACTIVE_JOBS},
                    "queued_jobs": {"const": crate::jobs::MAX_QUEUED_JOBS},
                    "undo_entries": {"enum": [0, luxury_scene::MAX_UNDO_ENTRIES]},
                    "undo_bytes": {"enum": [0, luxury_scene::MAX_UNDO_BYTES]},
                    "idempotency_entries": {"enum": [0, luxury_scene::MAX_IDEMPOTENCY_ENTRIES]}
                }
            }
        }
    }))
}

pub(super) fn scene_list_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "items", "next_cursor"],
        "properties": {
            "revision": rev_schema(),
            "items": {"type": "array", "items": entity_schema()},
            "next_cursor": {"oneOf": [{"type": "string", "minLength": 1, "maxLength": 512}, {"type": "null"}]}
        }
    }))
}

pub(super) fn entity_get_output_schema() -> Arc<JsonObject> {
    envelope_output_schema(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["revision", "entity"],
        "properties": {
            "revision": rev_schema(),
            "entity": entity_schema()
        }
    }))
}

fn read_only_annotations() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

pub(super) fn write_annotations(destructive: bool, idempotent: bool) -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(destructive)
        .idempotent(idempotent)
        .open_world(false)
}

pub(super) fn read_tools() -> Vec<Tool> {
    vec![
        Tool::new(
            HOST_INFO,
            "Report this host, active scene, revision, grants and effective limits.",
            empty_input_schema(),
        )
        .with_raw_output_schema(host_info_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            SCENE_LIST,
            "List allowlisted authoring entities in stable UUID order. Cursors expire on revision change or eviction.",
            scene_list_input_schema(),
        )
        .with_raw_output_schema(scene_list_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            SCENE3D_LIST,
            "List allowlisted authoring 3D bodies or triggers in stable UUID order, or the scalar scene3d summary. Cursors expire on revision change or eviction.",
            scene3d_list_input_schema(),
        )
        .with_raw_output_schema(scene3d_list_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            ENTITY_GET,
            "Read one allowlisted authoring entity by persistent UUID. Never returns sprite/asset paths.",
            entity_get_input_schema(),
        )
        .with_raw_output_schema(entity_get_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            ASSETS_LIST,
            "List project assets by kind (texture, mesh) in manifest order with import status; a mesh item carries its imported glTF summary. Never returns paths. Cursors expire on revision change or eviction.",
            assets_list_input_schema(),
        )
        .with_raw_output_schema(assets_list_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            DIAGNOSTICS_START,
            "Start a bounded read-only scene_integrity check over the current authoring snapshot. Idempotent by request_key.",
            diagnostics_start_input_schema(),
        )
        .with_raw_output_schema(diagnostics_start_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            JOBS_GET,
            "Poll a diagnostic job owned by this session and page findings after completion.",
            jobs_get_input_schema(),
        )
        .with_raw_output_schema(jobs_get_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            JOBS_CANCEL,
            "Cooperatively cancel a queued or running diagnostic job in this session.",
            jobs_cancel_input_schema(),
        )
        .with_raw_output_schema(jobs_cancel_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            SCENE_AUDIT,
            "Audit active scene3d runtime budgets (bodies, dynamic count, lights, terrain/water presence).",
            scene_audit_input_schema(),
        )
        .with_raw_output_schema(scene_audit_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            TERRAIN_SAMPLE_HEIGHT,
            "Sample bilinear world-space terrain height in meters at (x, z) if scene3d has terrain.",
            terrain_sample_height_input_schema(),
        )
        .with_raw_output_schema(terrain_sample_height_output_schema())
        .with_annotations(read_only_annotations()),
        Tool::new(
            PLAYTEST_AUDIT,
            "Validate 1..=64 AI playtest waypoints against static scene3d colliders and report stuck locations.",
            playtest_audit_input_schema(),
        )
        .with_raw_output_schema(playtest_audit_output_schema())
        .with_annotations(read_only_annotations()),
    ]
}

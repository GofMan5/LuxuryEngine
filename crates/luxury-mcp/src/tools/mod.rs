//! Closed tool catalog and strict argument DTOs for the read-only MCP host.
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

const JSON_SCHEMA: &str = "https://json-schema.org/draft/2020-12/schema";
pub(crate) const HOST_INFO: &str = "host.info";
pub(crate) const SCENE_LIST: &str = "scene.list";
pub(crate) const SCENE3D_LIST: &str = "scene3d.list";
pub(crate) const ENTITY_GET: &str = "entity.get";
/// Read-only asset catalog page (contract ssets.list): project assets by
/// kind with import status. Project-scoped: no scene_id.
pub(crate) const ASSETS_LIST: &str = "assets.list";
pub(crate) const DIAGNOSTICS_START: &str = "diagnostics.start";
pub(crate) const JOBS_GET: &str = "jobs.get";
pub(crate) const JOBS_CANCEL: &str = "jobs.cancel";
pub(crate) const SCENE_AUDIT: &str = "scene.audit";
pub(crate) const TERRAIN_SAMPLE_HEIGHT: &str = "terrain.sample_height";
pub(crate) const PLAYTEST_AUDIT: &str = "playtest.audit";
pub(crate) const SCENE_APPLY: &str = "scene.apply";
pub(crate) const SCENE_UNDO: &str = "scene.undo";
pub(crate) const SCENE_SAVE: &str = "scene.save";
#[cfg(test)]
pub(crate) const TOOL_NAMES: [&str; 11] = [
    HOST_INFO,
    SCENE_LIST,
    SCENE3D_LIST,
    ENTITY_GET,
    ASSETS_LIST,
    DIAGNOSTICS_START,
    JOBS_GET,
    JOBS_CANCEL,
    SCENE_AUDIT,
    TERRAIN_SAMPLE_HEIGHT,
    PLAYTEST_AUDIT,
];
#[cfg(all(test, windows))]
pub(crate) const ALL_TOOL_NAMES: [&str; 14] = [
    HOST_INFO,
    SCENE_LIST,
    SCENE3D_LIST,
    ENTITY_GET,
    ASSETS_LIST,
    DIAGNOSTICS_START,
    JOBS_GET,
    JOBS_CANCEL,
    SCENE_AUDIT,
    TERRAIN_SAMPLE_HEIGHT,
    PLAYTEST_AUDIT,
    SCENE_APPLY,
    SCENE_UNDO,
    SCENE_SAVE,
];

mod audit_schemas;
mod jobs_schemas;
mod schemas;
#[cfg(test)]
mod tests;
mod wire;

use audit_schemas::*;
use jobs_schemas::*;
use schemas::*;
pub(crate) use wire::*;

/// Read-only baseline catalog. Used by the closed-schema unit tests.
#[cfg(test)]
pub(crate) fn catalog() -> Vec<Tool> {
    read_tools()
}

/// Grant-filtered catalog. Hiding a tool is only a convenience: `dispatch`
/// re-authorizes every call, so guessing a hidden name cannot mutate state.
pub(crate) fn catalog_with(grants: &BTreeSet<luxury_scene::Grant>) -> Vec<Tool> {
    use luxury_scene::Grant;
    let mut tools = read_tools();
    if grants.contains(&Grant::SceneWrite) {
        tools.push(
            Tool::new(
                SCENE_APPLY,
                "Atomically apply 1..128 validated authoring operations with optimistic revision and one undo entry.",
                scene_apply_input_schema(),
            )
            .with_raw_output_schema(apply_output_schema())
            .with_annotations(write_annotations(true, false)),
        );
        tools.push(
            Tool::new(
                SCENE_UNDO,
                "Revert this session's own top undo entry by id and current revision.",
                scene_undo_input_schema(),
            )
            .with_raw_output_schema(undo_output_schema())
            .with_annotations(write_annotations(true, false)),
        );
    }
    if grants.contains(&Grant::ProjectSave) {
        tools.push(
            Tool::new(
                SCENE_SAVE,
                "Save the active authoring scene to its host-owned document; no path argument.",
                scene_save_input_schema(),
            )
            .with_raw_output_schema(save_output_schema())
            .with_annotations(write_annotations(false, true)),
        );
    }
    tools
}

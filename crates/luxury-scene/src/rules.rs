//! Declarative, versioned, hot-reloadable gameplay rules (`rules.json`).
//!
//! Narrow v1 data-only ruleset (no expressions, loops, user functions, FS, net, or shell).
//! Supports `on_enter`/`on_interact` triggers and `set_light`/`set_body_active` actions.
//! Future schema versions (`> RULES_SCHEMA_VERSION`) are rejected without modifying disk.
//!
//! Removal semantics: deleting a rule from `rules.json` stops future firing,
//! and does **not** roll back world changes already applied by that rule.
//!
//! This module is game-agnostic: callers supply any reserved body/light UUIDs via
//! [`RuleOwnedTargets`] (e.g. from `StoryDocument::owned_targets()`).

use crate::{
    Scene3D, Uuid,
    cook::{is_reparse_entry, path_root_dir, read_regular_bounded},
    default_true, reject_links,
};
use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io, path::Path};

pub const RULES_FILE_NAME: &str = "rules.json";
pub const RULES_SCHEMA_VERSION: u32 = 1;
pub const MAX_RULES_BYTES: u64 = 128 * 1024;
pub const MAX_RULES: usize = 64;
pub const MAX_ACTIONS_PER_RULE: usize = 8;
pub const MAX_ACTIONS_PER_TICK: usize = 32;

/// Body and light UUIDs reserved by another gameplay system (passed by the host).
/// Rules are rejected during validation if they target any reserved ID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleOwnedTargets {
    pub bodies: BTreeSet<Uuid>,
    pub lights: BTreeSet<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesDocument {
    pub schema_version: u32,
    #[serde(default)]
    pub rules: Vec<RuleDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDef {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub once: bool,
    #[serde(default)]
    pub cooldown_secs: f32,
    pub trigger: RuleTrigger,
    pub actions: Vec<RuleAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleTrigger {
    OnEnter { trigger_id: Uuid },
    OnInteract { trigger_id: Uuid },
}

impl RuleTrigger {
    pub fn trigger_id(self) -> Uuid {
        match self {
            Self::OnEnter { trigger_id } | Self::OnInteract { trigger_id } => trigger_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleAction {
    SetLight {
        light_id: Uuid,
        color: [f32; 3],
        intensity: f32,
        radius: f32,
    },
    SetBodyActive {
        body_id: Uuid,
        active: bool,
    },
}

/// Reads bounded raw bytes of optional `rules.json` via `cap_std`, refusing symlinks/reparse.
/// Returns `Ok(None)` when `rules.json` does not exist.
pub fn read_optional_rules_bytes(root_dir: &Dir) -> io::Result<Option<Vec<u8>>> {
    match root_dir.symlink_metadata(RULES_FILE_NAME) {
        Ok(meta) if is_reparse_entry(&meta) => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{RULES_FILE_NAME}: symlink/reparse point refused"),
            ));
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    }
    match read_regular_bounded(root_dir, Path::new(RULES_FILE_NAME), MAX_RULES_BYTES) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Computes the SHA-256 digest of raw `rules.json` bytes for hot-reload deduplication.
pub fn rules_sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Parses and validates raw `rules.json` bytes against `scene` and `reserved` targets.
/// Errors always include `display_path` and a clear reason.
pub fn parse_and_validate_rules_bytes(
    bytes: &[u8],
    display_path: &Path,
    scene: &Scene3D,
    reserved: &RuleOwnedTargets,
) -> Result<RulesDocument, String> {
    let path_str = display_path.display();
    if bytes.len() as u64 > MAX_RULES_BYTES {
        return Err(format!(
            "{path_str}: exceeds {MAX_RULES_BYTES} byte limit ({} bytes)",
            bytes.len()
        ));
    }
    let doc: RulesDocument =
        serde_json::from_slice(bytes).map_err(|err| format!("{path_str}: parse failed: {err}"))?;
    doc.validate(scene, reserved)
        .map_err(|reason| format!("{path_str}: {reason}"))?;
    Ok(doc)
}

/// Loads and validates optional `<project_root>/rules.json` via `cap_std`.
/// Returns `Ok(None)` when absent; returns contextual error with path on invalid file.
pub fn load_optional_rules(
    project_root: &Path,
    scene: &Scene3D,
    reserved: &RuleOwnedTargets,
) -> Result<Option<RulesDocument>, String> {
    let display_path = project_root.join(RULES_FILE_NAME);
    reject_links(project_root)
        .map_err(|err| format!("{}: project root rejected: {err}", display_path.display()))?;
    let root_canon = project_root
        .canonicalize()
        .map_err(|err| format!("{}: canonicalize failed: {err}", display_path.display()))?;
    let root_dir = path_root_dir(&root_canon)
        .map_err(|err| format!("{}: open root dir failed: {err}", display_path.display()))?;
    let Some(bytes) = read_optional_rules_bytes(&root_dir)
        .map_err(|err| format!("{}: read failed: {err}", display_path.display()))?
    else {
        return Ok(None);
    };
    let doc = parse_and_validate_rules_bytes(&bytes, &display_path, scene, reserved)?;
    Ok(Some(doc))
}

impl RulesDocument {
    /// Validates schema version, bounds, ID uniqueness, finiteness, scene references,
    /// and non-overlap with `reserved` targets.
    pub fn validate(&self, scene: &Scene3D, reserved: &RuleOwnedTargets) -> Result<(), String> {
        if self.schema_version != RULES_SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema_version {} (expected {RULES_SCHEMA_VERSION}); file not modified",
                self.schema_version
            ));
        }
        if self.rules.len() > MAX_RULES {
            return Err(format!(
                "rule count {} exceeds max {MAX_RULES}",
                self.rules.len()
            ));
        }

        let trigger_ids: BTreeSet<Uuid> = scene.triggers.iter().map(|t| t.id).collect();
        let body_ids: BTreeSet<Uuid> = scene.bodies.iter().map(|b| b.id).collect();
        let light_ids: BTreeSet<Uuid> = scene.lights.iter().map(|l| l.id).collect();
        let mut seen_rule_ids = BTreeSet::new();

        for rule in &self.rules {
            let id = rule.id.trim();
            if id.is_empty() {
                return Err("rule id cannot be empty".to_owned());
            }
            if !seen_rule_ids.insert(id) {
                return Err(format!("duplicate rule id '{id}'"));
            }
            if !rule.cooldown_secs.is_finite() || rule.cooldown_secs < 0.0 {
                return Err(format!(
                    "rule '{id}': cooldown_secs must be finite and >= 0.0"
                ));
            }
            let tid = rule.trigger.trigger_id();
            if !trigger_ids.contains(&tid) {
                return Err(format!("rule '{id}': unknown trigger_id {tid}"));
            }
            if rule.actions.is_empty() {
                return Err(format!("rule '{id}': actions cannot be empty"));
            }
            if rule.actions.len() > MAX_ACTIONS_PER_RULE {
                return Err(format!(
                    "rule '{id}': action count {} exceeds max {MAX_ACTIONS_PER_RULE}",
                    rule.actions.len()
                ));
            }
            for action in &rule.actions {
                validate_action(id, action, scene.character, &body_ids, &light_ids, reserved)?;
            }
        }
        Ok(())
    }
}

fn validate_action(
    rule_id: &str,
    action: &RuleAction,
    character_id: Uuid,
    body_ids: &BTreeSet<Uuid>,
    light_ids: &BTreeSet<Uuid>,
    reserved: &RuleOwnedTargets,
) -> Result<(), String> {
    match *action {
        RuleAction::SetLight {
            light_id,
            color,
            intensity,
            radius,
        } => {
            if !light_ids.contains(&light_id) {
                return Err(format!("rule '{rule_id}': unknown light_id {light_id}"));
            }
            if reserved.lights.contains(&light_id) {
                return Err(format!(
                    "rule '{rule_id}': light_id {light_id} is reserved by another gameplay system"
                ));
            }
            if color.iter().any(|c| !c.is_finite() || *c < 0.0) {
                return Err(format!(
                    "rule '{rule_id}': set_light color must be finite and >= 0.0"
                ));
            }
            if !intensity.is_finite() || intensity < 0.0 {
                return Err(format!(
                    "rule '{rule_id}': set_light intensity must be finite and >= 0.0"
                ));
            }
            if !radius.is_finite() || radius <= 0.0 {
                return Err(format!(
                    "rule '{rule_id}': set_light radius must be finite and > 0.0"
                ));
            }
            Ok(())
        }
        RuleAction::SetBodyActive { body_id, .. } => {
            if !body_ids.contains(&body_id) {
                return Err(format!("rule '{rule_id}': unknown body_id {body_id}"));
            }
            if body_id == character_id {
                return Err(format!(
                    "rule '{rule_id}': cannot target player character body {body_id}"
                ));
            }
            if reserved.bodies.contains(&body_id) {
                return Err(format!(
                    "rule '{rule_id}': body_id {body_id} is reserved by another gameplay system"
                ));
            }
            Ok(())
        }
    }
}

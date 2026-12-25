//! Schema, loading, and validation for optional `<project_root>/story.json` sidecars.

use luxury_scene::{Atmosphere3DDocument, Uuid};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, io::Read, path::Path};

pub const STORY_FILE_NAME: &str = "story.json";
const MAX_STORY_BYTES: u64 = 256 * 1024;
const MAX_INTERACTIONS: usize = 64;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryDocument {
    pub title: String,
    pub opening_line: String,
    #[serde(default = "default_opening_duration")]
    pub opening_duration_secs: f32,
    #[serde(default)]
    pub quests: Vec<QuestDef>,
    #[serde(default)]
    pub interactions: Vec<InteractionDef>,
    #[serde(default)]
    pub finale_spot_light_id: Option<Uuid>,
    #[serde(default = "default_spot_speed")]
    pub finale_spot_speed_deg: f32,
}

fn default_opening_duration() -> f32 {
    9.0
}

fn default_spot_speed() -> f32 {
    38.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestDef {
    pub id: String,
    pub header: String,
    pub objective: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionRole {
    Log,
    Cell,
    Finale,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightUpdateDef {
    pub light_id: Uuid,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionDef {
    pub id: String,
    pub trigger_id: Uuid,
    pub role: InteractionRole,
    pub prompt: String,
    #[serde(default)]
    pub locked_prompt: Option<String>,
    #[serde(default)]
    pub locked_line: Option<String>,
    pub line: String,
    #[serde(default = "default_line_duration")]
    pub line_duration_secs: f32,
    #[serde(default)]
    pub activate_bodies: Vec<Uuid>,
    #[serde(default)]
    pub deactivate_bodies: Vec<Uuid>,
    #[serde(default)]
    pub light_updates: Vec<LightUpdateDef>,
    #[serde(default)]
    pub set_atmosphere: Option<Atmosphere3DDocument>,
    #[serde(default)]
    pub set_light_direction: Option<[f32; 3]>,
}

fn default_line_duration() -> f32 {
    7.5
}

impl StoryDocument {
    /// Reads and validates `<project_root>/story.json` if present. Returns `Ok(None)`
    /// when the file does not exist.
    pub fn load_optional(project_root: &Path) -> Result<Option<Self>, String> {
        let path = project_root.join(STORY_FILE_NAME);
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("story.json open failed: {e}")),
        };
        let mut raw = String::new();
        file.take(MAX_STORY_BYTES + 1)
            .read_to_string(&mut raw)
            .map_err(|e| format!("story.json read failed: {e}"))?;
        if raw.len() as u64 > MAX_STORY_BYTES {
            return Err("story.json exceeds 256 KiB limit".to_owned());
        }
        let doc: Self =
            serde_json::from_str(&raw).map_err(|e| format!("story.json parse failed: {e}"))?;
        doc.validate()?;
        Ok(Some(doc))
    }

    /// Returns all body and light UUIDs written by `StoryRuntime` so external
    /// declarative rules cannot target the same entities.
    pub fn owned_targets(&self) -> luxury_scene::RuleOwnedTargets {
        let mut owned = luxury_scene::RuleOwnedTargets::default();
        if let Some(id) = self.finale_spot_light_id {
            owned.lights.insert(id);
        }
        for inter in &self.interactions {
            for &id in inter.activate_bodies.iter().chain(&inter.deactivate_bodies) {
                owned.bodies.insert(id);
            }
            for lu in &inter.light_updates {
                owned.lights.insert(lu.light_id);
            }
        }
        owned
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("story.json title cannot be empty".to_owned());
        }
        if self.quests.len() != 3 {
            return Err("story.json requires exactly 3 quest entries".to_owned());
        }
        if self.interactions.is_empty() || self.interactions.len() > MAX_INTERACTIONS {
            return Err("story.json interactions count out of bounds".to_owned());
        }
        let mut seen_ids = BTreeSet::new();
        let mut seen_triggers = BTreeSet::new();
        let mut has_log = false;
        let mut cells = 0u32;
        let mut has_finale = false;
        for inter in &self.interactions {
            if inter.id.trim().is_empty() || !seen_ids.insert(inter.id.as_str()) {
                return Err(format!("duplicate or empty interaction id: {}", inter.id));
            }
            if !seen_triggers.insert(inter.trigger_id) {
                return Err(format!(
                    "duplicate trigger_id in story.json: {}",
                    inter.trigger_id
                ));
            }
            if !inter.line_duration_secs.is_finite() || inter.line_duration_secs <= 0.0 {
                return Err(format!("invalid line_duration_secs on {}", inter.id));
            }
            for lu in &inter.light_updates {
                if !lu.intensity.is_finite()
                    || lu.intensity < 0.0
                    || !lu.radius.is_finite()
                    || lu.radius <= 0.0
                    || lu.color.iter().any(|c| !c.is_finite() || *c < 0.0)
                {
                    return Err(format!("invalid light_update on {}", inter.id));
                }
            }
            match inter.role {
                InteractionRole::Log => has_log = true,
                InteractionRole::Cell => cells += 1,
                InteractionRole::Finale => has_finale = true,
            }
        }
        if !has_log || cells == 0 || !has_finale {
            return Err(
                "story.json must define at least one log, one cell, and one finale".to_owned(),
            );
        }
        Ok(())
    }
}

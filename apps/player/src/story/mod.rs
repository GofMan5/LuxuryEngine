//! Optional data-driven story/quest sidecar (`story.json`) for 3D projects.
//!
//! When a project directory contains `story.json`, `luxury-player` drives quests,
//! `[E]` interaction prompts, short dialogue lines, light/atmosphere transitions,
//! gated finale victory, and clean restart via `GameHooks3D`. Projects without
//! `story.json` keep their existing behavior unchanged.

mod hud;
mod runtime;
mod schema;
#[cfg(test)]
mod tests;

pub use hud::{StoryCue, StoryHudView};
pub use runtime::{StoryRuntime, simulate_story_project};
pub use schema::{
    InteractionDef, InteractionRole, LightUpdateDef, QuestDef, STORY_FILE_NAME, StoryDocument,
};

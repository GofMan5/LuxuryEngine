//! HUD view snapshot and audio cues emitted by [`super::StoryRuntime`].

use super::{
    runtime::StoryRuntime,
    schema::{InteractionDef, InteractionRole},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryHudView {
    pub header: String,
    pub objective: String,
    pub prompt: Option<String>,
    pub dialogue: Option<String>,
    pub won_title: Option<String>,
    pub won_subtitle: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryCue {
    Progress,
    Locked,
    Won,
}

impl StoryRuntime {
    pub fn hud_view(&self) -> StoryHudView {
        let stage = self.stage();
        let (header, objective) = if self.won {
            let q = &self.doc.quests[2];
            (
                q.header.clone(),
                format!(
                    "SIGNAL ONLINE  CELLS {}/{}",
                    self.cells_total, self.cells_total
                ),
            )
        } else if stage == 0 {
            let q = &self.doc.quests[0];
            (q.header.clone(), q.objective.clone())
        } else if stage == 1 {
            let q = &self.doc.quests[1];
            (
                format!(
                    "{} [{}/{}]",
                    q.header,
                    self.cells_done.len(),
                    self.cells_total
                ),
                q.objective.clone(),
            )
        } else {
            let q = &self.doc.quests[2];
            (
                format!(
                    "{} [{}/{}]",
                    q.header,
                    self.cells_done.len(),
                    self.cells_total
                ),
                q.objective.clone(),
            )
        };

        let prompt = if self.won {
            None
        } else {
            self.active_trigger
                .and_then(|tid| self.by_trigger.get(&tid).copied())
                .and_then(|idx| self.prompt_for(&self.doc.interactions[idx]))
        };

        let dialogue = if self.dialogue_timer > 0.0 || self.won {
            self.dialogue_text.clone()
        } else {
            None
        };

        let (won_title, won_subtitle) = if self.won {
            (
                Some("BEACON LIT - HARBOR SAFE".to_owned()),
                Some("PRESS R TO PLAY AGAIN".to_owned()),
            )
        } else {
            (None, None)
        };

        StoryHudView {
            header,
            objective,
            prompt,
            dialogue,
            won_title,
            won_subtitle,
        }
    }

    fn prompt_for(&self, inter: &InteractionDef) -> Option<String> {
        match inter.role {
            InteractionRole::Log => (!self.log_read).then(|| inter.prompt.clone()),
            InteractionRole::Cell => {
                if self.cells_done.contains(&inter.id) {
                    Some("CELL ALREADY ACTIVE".to_owned())
                } else {
                    Some(inter.prompt.clone())
                }
            }
            InteractionRole::Finale => {
                if self.cells_done.len() as u32 >= self.cells_total {
                    Some(inter.prompt.clone())
                } else {
                    let base = inter
                        .locked_prompt
                        .as_deref()
                        .unwrap_or("NEED ALL CELLS FIRST");
                    Some(format!(
                        "{} ({}/{})",
                        base,
                        self.cells_done.len(),
                        self.cells_total
                    ))
                }
            }
        }
    }
}

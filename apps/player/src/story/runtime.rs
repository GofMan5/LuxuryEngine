//! Story state machine (`GameHooks3D`) and deterministic headless playthrough simulator.

use super::{
    hud::StoryCue,
    schema::{InteractionDef, InteractionRole, StoryDocument},
};
use luxury_runtime::{
    GameStatus, TriggerEvent3D, TriggerEventKind3D, Vec3, World3D, play3d::GameHooks3D,
};
use luxury_scene::Uuid;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, Clone)]
pub struct StoryRuntime {
    pub(super) doc: StoryDocument,
    pub(super) log_read: bool,
    pub(super) cells_done: BTreeSet<String>,
    pub(super) cells_total: u32,
    pub(super) won: bool,
    pub(super) active_trigger: Option<Uuid>,
    pub(super) dialogue_text: Option<String>,
    pub(super) dialogue_timer: f32,
    pending_status_cue: Option<StoryCue>,
    finale_angle_rad: f32,
    // Maps trigger UUID -> index into doc.interactions.
    pub(super) by_trigger: BTreeMap<Uuid, usize>,
    // Track overlapping triggers cleanly even if player moves across two.
    overlapping: BTreeSet<Uuid>,
    // Interaction count metrics for diagnostics and tests.
    pub interaction_count: u32,
    pub locked_attempts: u32,
    pub duplicate_attempts: u32,
}

impl StoryRuntime {
    pub fn new(doc: StoryDocument) -> Self {
        let mut by_trigger = BTreeMap::new();
        let mut cells_total = 0u32;
        for (idx, inter) in doc.interactions.iter().enumerate() {
            by_trigger.insert(inter.trigger_id, idx);
            if inter.role == InteractionRole::Cell {
                cells_total += 1;
            }
        }
        let opening = doc.opening_line.clone();
        let opening_dur = doc.opening_duration_secs;
        Self {
            doc,
            log_read: false,
            cells_done: BTreeSet::new(),
            cells_total,
            won: false,
            active_trigger: None,
            dialogue_text: Some(opening),
            dialogue_timer: opening_dur,
            pending_status_cue: None,
            finale_angle_rad: 0.0,
            by_trigger,
            overlapping: BTreeSet::new(),
            interaction_count: 0,
            locked_attempts: 0,
            duplicate_attempts: 0,
        }
    }

    pub fn title(&self) -> &str {
        &self.doc.title
    }

    pub fn stage(&self) -> u8 {
        if self.won {
            3
        } else if self.cells_done.len() as u32 >= self.cells_total {
            2
        } else if self.log_read || !self.cells_done.is_empty() {
            1
        } else {
            0
        }
    }

    pub fn cells_collected(&self) -> u32 {
        self.cells_done.len() as u32
    }

    pub fn cells_total(&self) -> u32 {
        self.cells_total
    }

    pub fn is_won(&self) -> bool {
        self.won
    }

    pub fn is_log_read(&self) -> bool {
        self.log_read
    }

    pub fn take_cue(&mut self) -> Option<StoryCue> {
        self.pending_status_cue.take()
    }

    pub fn interactions(&self) -> &[InteractionDef] {
        &self.doc.interactions
    }

    fn apply_world_effects(world: &mut World3D, inter: &InteractionDef) {
        for &body_id in &inter.deactivate_bodies {
            let _ = world.set_body_active(body_id, false);
        }
        for &body_id in &inter.activate_bodies {
            let _ = world.set_body_active(body_id, true);
        }
        if !inter.light_updates.is_empty() {
            let lights = world.scene_lights_mut();
            for upd in &inter.light_updates {
                if let Some(lt) = lights.iter_mut().find(|l| l.id == upd.light_id) {
                    lt.color = upd.color;
                    lt.intensity = upd.intensity;
                    lt.radius = upd.radius;
                }
            }
        }
        if let Some(atmo) = inter.set_atmosphere {
            world.set_atmosphere(Some(atmo));
        }
        if let Some(dir) = inter.set_light_direction {
            world.set_light(Some(Vec3::from_array(dir)));
        }
    }

    fn show_line(&mut self, text: String, duration: f32) {
        self.dialogue_text = Some(text);
        self.dialogue_timer = duration;
    }

    fn handle_interact(&mut self, world: &mut World3D, idx: usize) {
        let inter = self.doc.interactions[idx].clone();
        match inter.role {
            InteractionRole::Log => {
                if self.log_read {
                    self.duplicate_attempts += 1;
                    self.show_line(inter.line, inter.line_duration_secs);
                    return;
                }
                self.log_read = true;
                self.interaction_count += 1;
                Self::apply_world_effects(world, &inter);
                self.show_line(inter.line, inter.line_duration_secs);
                self.pending_status_cue = Some(StoryCue::Progress);
            }
            InteractionRole::Cell => {
                if self.cells_done.contains(&inter.id) {
                    self.duplicate_attempts += 1;
                    self.show_line(
                        format!(
                            "POWER CELL ALREADY ONLINE ({}/{}).",
                            self.cells_done.len(),
                            self.cells_total
                        ),
                        4.0,
                    );
                    return;
                }
                self.cells_done.insert(inter.id.clone());
                self.interaction_count += 1;
                world.set_goals_collected(self.cells_done.len() as u32);
                Self::apply_world_effects(world, &inter);
                let line = if self.cells_done.len() as u32 >= self.cells_total {
                    format!(
                        "{} ALL {}/{} CELLS ONLINE. CLIMB TO THE BEACON.",
                        inter.line,
                        self.cells_done.len(),
                        self.cells_total
                    )
                } else {
                    format!(
                        "{} ({}/{} CELLS ONLINE)",
                        inter.line,
                        self.cells_done.len(),
                        self.cells_total
                    )
                };
                self.show_line(line, inter.line_duration_secs);
                self.pending_status_cue = Some(StoryCue::Progress);
            }
            InteractionRole::Finale => {
                if (self.cells_done.len() as u32) < self.cells_total {
                    self.locked_attempts += 1;
                    let locked = inter.locked_line.unwrap_or_else(|| {
                        format!(
                            "CONSOLE DARK. POWER {}/{} CELLS FIRST.",
                            self.cells_done.len(),
                            self.cells_total
                        )
                    });
                    self.show_line(locked, 5.0);
                    self.pending_status_cue = Some(StoryCue::Locked);
                    return;
                }
                if self.won {
                    return;
                }
                self.won = true;
                self.interaction_count += 1;
                Self::apply_world_effects(world, &inter);
                self.show_line(inter.line, inter.line_duration_secs.max(60.0));
                world.set_status(GameStatus::Won);
                self.pending_status_cue = Some(StoryCue::Won);
            }
        }
    }

    pub fn advance_beacon_light(&mut self, world: &mut World3D, dt_secs: f32) {
        if !self.won {
            return;
        }
        let Some(spot_id) = self.doc.finale_spot_light_id else {
            return;
        };
        self.finale_angle_rad = (self.finale_angle_rad
            + self.doc.finale_spot_speed_deg.to_radians() * dt_secs)
            .rem_euclid(std::f32::consts::TAU);
        let dir = [
            self.finale_angle_rad.sin() * 0.96,
            -0.28,
            self.finale_angle_rad.cos() * 0.96,
        ];
        if let Some(lt) = world
            .scene_lights_mut()
            .iter_mut()
            .find(|l| l.id == spot_id)
        {
            lt.direction = dir;
        }
    }
}

impl GameHooks3D for StoryRuntime {
    fn on_trigger(&mut self, world: &mut World3D, event: TriggerEvent3D) {
        if !self.by_trigger.contains_key(&event.trigger_id) {
            return;
        }
        match event.event {
            TriggerEventKind3D::OnEnter | TriggerEventKind3D::OnStay => {
                self.overlapping.insert(event.trigger_id);
                self.active_trigger = Some(event.trigger_id);
            }
            TriggerEventKind3D::OnExit => {
                self.overlapping.remove(&event.trigger_id);
                self.active_trigger = self.overlapping.iter().next().copied();
            }
            TriggerEventKind3D::OnInteract => {
                if let Some(&idx) = self.by_trigger.get(&event.trigger_id) {
                    self.handle_interact(world, idx);
                }
            }
        }
    }

    fn on_tick(&mut self, world: &mut World3D, _events: &[TriggerEvent3D], dt_secs: f32) {
        if self.dialogue_timer > 0.0 {
            self.dialogue_timer = (self.dialogue_timer - dt_secs).max(0.0);
        }
        if self.won {
            self.advance_beacon_light(world, dt_secs);
        }
    }

    fn on_restart(&mut self, _world: &mut World3D) {
        self.log_read = false;
        self.cells_done.clear();
        self.won = false;
        self.active_trigger = None;
        self.overlapping.clear();
        self.dialogue_text = Some(self.doc.opening_line.clone());
        self.dialogue_timer = self.doc.opening_duration_secs;
        self.pending_status_cue = None;
        self.finale_angle_rad = 0.0;
        self.interaction_count = 0;
        self.locked_attempts = 0;
        self.duplicate_attempts = 0;
    }
}

/// Runs a deterministic headless end-to-end story playthrough against a real
/// `luxury.project.json` + `main.scene.json` + `story.json`: verifies trigger
/// bindings, locked finale refusal, out-of-order cell activation, duplicate
/// interaction safety, finale victory + world state change, frame assembly,
/// and clean restart.
pub fn simulate_story_project(root: &Path) -> Result<String, String> {
    let project = luxury_scene::load_project(root).map_err(|e| e.to_string())?;
    let scene3d = project
        .scene
        .scene3d
        .as_ref()
        .ok_or_else(|| "project has no scene3d".to_owned())?;
    let doc = StoryDocument::load_optional(root)?
        .ok_or_else(|| "project has no story.json".to_owned())?;
    let mut story = StoryRuntime::new(doc);
    let mut session = crate::play3d::PlaySession3D::new(scene3d).map_err(|e| e.to_string())?;

    let initial_lights = session.world().scene_lights().to_vec();
    let initial_atmo = session.world().atmosphere();
    let char_id = scene3d.character;
    let start_pos = session
        .world()
        .body(char_id)
        .ok_or_else(|| "missing character body".to_owned())?
        .aabb
        .center();

    let interactions = story.interactions().to_vec();
    let trigger_of = |role: InteractionRole| -> Vec<InteractionDef> {
        interactions
            .iter()
            .filter(|i| i.role == role)
            .cloned()
            .collect()
    };
    let logs = trigger_of(InteractionRole::Log);
    let mut cells = trigger_of(InteractionRole::Cell);
    let finales = trigger_of(InteractionRole::Finale);
    let log = logs.first().ok_or("missing log interaction")?;
    let finale = finales.first().ok_or("missing finale interaction")?;

    // Helper: verify trigger exists in scene3d, place character inside it, and fire Enter + Interact.
    let visit = |session: &mut crate::play3d::PlaySession3D,
                 story: &mut StoryRuntime,
                 trigger_id: Uuid|
     -> Result<(), String> {
        let trig = session
            .world()
            .trigger(trigger_id)
            .ok_or_else(|| format!("story trigger {trigger_id} missing from scene3d"))?;
        let center = trig.aabb.center();
        let enter_ev = TriggerEvent3D {
            trigger_id,
            kind: trig.kind,
            event: TriggerEventKind3D::OnEnter,
        };
        let act_ev = TriggerEvent3D {
            trigger_id,
            kind: trig.kind,
            event: TriggerEventKind3D::OnInteract,
        };
        // Also sanity-check trigger coordinates are finite and above deep abyss.
        if !center.iter().all(|v| v.is_finite()) || center[1] < -20.0 {
            return Err(format!("invalid trigger center {center:?}"));
        }
        story.on_trigger(session.world_mut(), enter_ev);
        story.on_trigger(session.world_mut(), act_ev);
        session
            .advance_with_hooks(
                crate::play3d::STEP,
                luxury_runtime::Move3D::default(),
                story,
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    };

    // 1. Validate all referenced body/light IDs exist in the authored scene.
    for inter in &interactions {
        if session.world().trigger(inter.trigger_id).is_none() {
            return Err(format!(
                "unknown trigger_id {} on {}",
                inter.trigger_id, inter.id
            ));
        }
        for &bid in inter.activate_bodies.iter().chain(&inter.deactivate_bodies) {
            if session.world().body(bid).is_none() {
                return Err(format!("unknown body_id {bid} on {}", inter.id));
            }
        }
        for lu in &inter.light_updates {
            if !session
                .world()
                .scene_lights()
                .iter()
                .any(|l| l.id == lu.light_id)
            {
                return Err(format!("unknown light_id {} on {}", lu.light_id, inter.id));
            }
        }
    }

    // 2. Finale MUST refuse before cells are activated.
    visit(&mut session, &mut story, finale.trigger_id)?;
    if story.is_won() || session.world().game_status() != GameStatus::Playing {
        return Err("finale unlocked prematurely before all cells".to_owned());
    }

    // 3. Read keeper's log -> quest stage 1.
    visit(&mut session, &mut story, log.trigger_id)?;
    if story.stage() != 1 {
        return Err(format!("expected stage 1 after log, got {}", story.stage()));
    }

    // 4. Reverse order cells + duplicate interact safety check.
    cells.reverse();
    let total = cells.len() as u32;
    for (idx, cell) in cells.iter().enumerate() {
        visit(&mut session, &mut story, cell.trigger_id)?;
        if idx == 0 {
            visit(&mut session, &mut story, cell.trigger_id)?;
            if story.cells_collected() != 1 || story.duplicate_attempts == 0 {
                return Err("duplicate cell interaction corrupted counter".to_owned());
            }
        }
        if story.cells_collected() != (idx + 1) as u32 {
            return Err("cell counter mismatch".to_owned());
        }
    }
    if story.stage() != 2 {
        return Err(format!(
            "expected stage 2 with {total} cells, got {}",
            story.stage()
        ));
    }

    // 5. Activate finale -> won + build a real frame (meshes, terrain, water, lights).
    visit(&mut session, &mut story, finale.trigger_id)?;
    if !story.is_won() || session.world().game_status() != GameStatus::Won {
        return Err("finale did not transition world to Won".to_owned());
    }
    let won_frame = session
        .frame(&project.models, 16.0 / 9.0)
        .map_err(|e| e.to_string())?;
    if won_frame.meshes.is_empty() {
        return Err("won frame has zero meshes".to_owned());
    }

    // 6. Advance beacon beam spotlight angle while Won.
    let dir_before = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| Some(l.id) == story.doc.finale_spot_light_id)
        .map(|l| l.direction);
    story.advance_beacon_light(session.world_mut(), 1.0);
    let dir_after = session
        .world()
        .scene_lights()
        .iter()
        .find(|l| Some(l.id) == story.doc.finale_spot_light_id)
        .map(|l| l.direction);
    if story.doc.finale_spot_light_id.is_some() && dir_before == dir_after {
        return Err("finale spotlight did not rotate".to_owned());
    }

    let won_locked = story.locked_attempts;
    let won_dups = story.duplicate_attempts;
    let won_meshes = won_frame.meshes.len();
    let won_has_terrain = won_frame.terrain.is_some();
    let won_has_water = won_frame.water.is_some();

    // 7. Full clean restart.
    session
        .restart_with_hooks(&mut story)
        .map_err(|e| e.to_string())?;
    let reset_pos = session
        .world()
        .body(char_id)
        .ok_or_else(|| "missing character after restart".to_owned())?
        .aabb
        .center();
    if story.is_won()
        || story.stage() != 0
        || story.cells_collected() != 0
        || session.world().game_status() != GameStatus::Playing
        || session.world().scene_lights() != initial_lights.as_slice()
        || session.world().atmosphere() != initial_atmo
        || reset_pos != start_pos
    {
        return Err(
            "restart did not fully reset story, world, lights, atmosphere, or player".to_owned(),
        );
    }

    Ok(format!(
        "event=story_simulation_complete schema={} title={:?} cells={total}/{total} locked_refused={won_locked} dup_guarded={won_dups} won_meshes={won_meshes} terrain={won_has_terrain} water={won_has_water} restart_clean=true",
        project.scene.schema_version,
        story.title()
    ))
}

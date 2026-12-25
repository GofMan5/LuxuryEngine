//! Deterministic, zero-allocation steady-state runtime for declarative `rules.json`.
//!
//! Runs via [`GameHooks3D`] without modifying `play3d.rs`.
//! Guarantees:
//! - Deterministic execution in `rules[0..N]` order.
//! - All-or-nothing per-rule atomicity against `MAX_ACTIONS_PER_TICK`: if a rule does not
//!   fit in the remaining tick budget, none of its actions execute and `once`/`cooldown`
//!   are **not** consumed.
//! - On hot-reload (`swap_document`), unchanged rules (same `id` and equal definition)
//!   preserve their runtime `once`/`cooldown` state; changed or newly added rules reset.
//!   Removing a rule stops future firing and does **not** roll back already-applied world edits.
//! - On `on_restart`, all runtime state and counters are reset.
//! - No heap allocations or locks in steady-state `on_trigger` / `on_tick`.

use crate::{GameHooks3D, TriggerEvent3D, TriggerEventKind3D, World3D};
use luxury_scene::{MAX_ACTIONS_PER_TICK, RuleAction, RuleDef, RuleTrigger, RulesDocument};

#[derive(Debug, Clone)]
struct RuleEntry {
    def: RuleDef,
    fired_once: bool,
    cooldown_remaining: f32,
    fired_this_tick: bool,
}

/// Evaluates validated [`RulesDocument`] rules as [`GameHooks3D`].
#[derive(Debug, Clone)]
pub struct RulesRuntime {
    entries: Vec<RuleEntry>,
    actions_this_tick: usize,
    deferred_this_tick: usize,
    pub last_tick_actions: usize,
    pub last_tick_deferred: usize,
    pub total_rules_fired: u64,
}

impl RulesRuntime {
    pub fn new(doc: RulesDocument) -> Self {
        let entries = doc
            .rules
            .into_iter()
            .map(|def| RuleEntry {
                def,
                fired_once: false,
                cooldown_remaining: 0.0,
                fired_this_tick: false,
            })
            .collect();
        Self {
            entries,
            actions_this_tick: 0,
            deferred_this_tick: 0,
            last_tick_actions: 0,
            last_tick_deferred: 0,
            total_rules_fired: 0,
        }
    }

    pub fn rule_count(&self) -> usize {
        self.entries.len()
    }

    /// Replaces the active ruleset atomically at a tick boundary.
    ///
    /// Rules whose `id` and definition are unchanged keep their `once`/`cooldown` state.
    /// Changed or new rules start fresh. Removed rules are dropped without rolling back
    /// world mutations already performed.
    pub fn swap_document(&mut self, new_doc: RulesDocument) {
        let mut next = Vec::with_capacity(new_doc.rules.len());
        for def in new_doc.rules {
            let preserved = self
                .entries
                .iter()
                .find(|prev| prev.def.id == def.id && prev.def == def)
                .map(|prev| (prev.fired_once, prev.cooldown_remaining));
            let (fired_once, cooldown_remaining) = preserved.unwrap_or((false, 0.0));
            next.push(RuleEntry {
                def,
                fired_once,
                cooldown_remaining,
                fired_this_tick: false,
            });
        }
        self.entries = next;
        self.actions_this_tick = 0;
        self.deferred_this_tick = 0;
    }

    pub fn rule_state(&self, id: &str) -> Option<(bool, f32)> {
        self.entries
            .iter()
            .find(|e| e.def.id == id)
            .map(|e| (e.fired_once, e.cooldown_remaining))
    }

    fn apply_action(world: &mut World3D, action: RuleAction) {
        match action {
            RuleAction::SetLight {
                light_id,
                color,
                intensity,
                radius,
            } => {
                if let Some(lt) = world
                    .scene_lights_mut()
                    .iter_mut()
                    .find(|l| l.id == light_id)
                {
                    lt.color = color;
                    lt.intensity = intensity;
                    lt.radius = radius;
                }
            }
            RuleAction::SetBodyActive { body_id, active } => {
                let _ = world.set_body_active(body_id, active);
            }
        }
    }
}

impl GameHooks3D for RulesRuntime {
    fn on_trigger(&mut self, world: &mut World3D, event: TriggerEvent3D) {
        for entry in &mut self.entries {
            if !entry.def.enabled || entry.fired_this_tick {
                continue;
            }
            let matched = match (entry.def.trigger, event.event) {
                (RuleTrigger::OnEnter { trigger_id }, TriggerEventKind3D::OnEnter)
                | (RuleTrigger::OnInteract { trigger_id }, TriggerEventKind3D::OnInteract) => {
                    trigger_id == event.trigger_id
                }
                _ => false,
            };
            if !matched {
                continue;
            }
            if entry.def.once && entry.fired_once {
                continue;
            }
            if entry.cooldown_remaining > 0.0 {
                continue;
            }
            let cost = entry.def.actions.len();
            if self.actions_this_tick.saturating_add(cost) > MAX_ACTIONS_PER_TICK {
                // All-or-nothing: do not execute partial actions and do not consume once/cooldown.
                self.deferred_this_tick = self.deferred_this_tick.saturating_add(1);
                continue;
            }
            for &action in &entry.def.actions {
                Self::apply_action(world, action);
            }
            self.actions_this_tick = self.actions_this_tick.saturating_add(cost);
            self.total_rules_fired = self.total_rules_fired.saturating_add(1);
            entry.fired_this_tick = true;
            if entry.def.once {
                entry.fired_once = true;
            }
            if entry.def.cooldown_secs > 0.0 {
                entry.cooldown_remaining = entry.def.cooldown_secs;
            }
        }
    }

    fn on_tick(&mut self, _world: &mut World3D, _events: &[TriggerEvent3D], dt_secs: f32) {
        self.last_tick_actions = self.actions_this_tick;
        self.last_tick_deferred = self.deferred_this_tick;
        self.actions_this_tick = 0;
        self.deferred_this_tick = 0;
        let dt = dt_secs.max(0.0);
        for entry in &mut self.entries {
            if !entry.fired_this_tick && entry.cooldown_remaining > 0.0 {
                entry.cooldown_remaining = (entry.cooldown_remaining - dt).max(0.0);
            }
            entry.fired_this_tick = false;
        }
    }

    fn on_restart(&mut self, _world: &mut World3D) {
        for entry in &mut self.entries {
            entry.fired_once = false;
            entry.cooldown_remaining = 0.0;
            entry.fired_this_tick = false;
        }
        self.actions_this_tick = 0;
        self.deferred_this_tick = 0;
        self.last_tick_actions = 0;
        self.last_tick_deferred = 0;
        self.total_rules_fired = 0;
    }
}

//! Schema 8 gameplay runtime: kinematic movers, platform riding, enter/stay/exit/interact
//! trigger events, body/trigger tag queries, runtime spawn/despawn, and Sensor3D LoS.
use super::*;
use luxury_scene::{Mover3DDocument, TriggerActionDocument};
use std::collections::BTreeSet;

/// Lifecycle event fired when the character enters, stays inside, exits, or presses
/// interact (`[E]`) inside a [`Trigger3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEventKind3D {
    OnEnter,
    OnStay,
    OnExit,
    OnInteract,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerEvent3D {
    pub trigger_id: Uuid,
    pub kind: TriggerKind3D,
    pub event: TriggerEventKind3D,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct MoverState3D {
    pub spec: Mover3DDocument,
    pub enabled: bool,
    pub forward: bool,
    pub distance: f32,
    pub segment: usize,
    pub origin_center: [f32; 3],
    pub origin_rotation: Quat,
    pub finished: bool,
}

impl MoverState3D {
    pub(super) fn from_doc(
        spec: Mover3DDocument,
        origin_center: [f32; 3],
        origin_rotation: Quat,
    ) -> Self {
        Self {
            spec,
            enabled: true,
            forward: true,
            distance: 0.0,
            segment: 0,
            origin_center,
            origin_rotation,
            finished: false,
        }
    }

    pub(super) fn reset(&mut self) {
        self.enabled = true;
        self.forward = true;
        self.distance = 0.0;
        self.segment = 0;
        self.finished = false;
    }

    pub(super) fn toggle_or_trigger(&mut self) {
        if self.finished {
            self.forward = !self.forward;
            self.finished = false;
            self.enabled = true;
        } else {
            self.enabled = !self.enabled;
        }
    }

    fn step_body(&mut self, body: &mut Body3D, seconds: f32) -> (Aabb3, Vec3) {
        let prev_aabb = body.aabb;
        let prev_center = Vec3::from(body.position);
        if !body.active || !self.enabled || seconds <= 0.0 {
            body.velocity = [0.0; 3];
            body.angular_velocity = [0.0; 3];
            return (prev_aabb, Vec3::ZERO);
        }
        match &self.spec {
            Mover3DDocument::Linear {
                delta,
                speed,
                ping_pong,
            } => {
                let dvec = Vec3::from(*delta);
                let total_len = dvec.length();
                if total_len <= 1e-6 || *speed <= 0.0 {
                    body.velocity = [0.0; 3];
                    return (prev_aabb, Vec3::ZERO);
                }
                let sign = if self.forward { 1.0 } else { -1.0 };
                let mut next = self.distance + sign * (*speed) * seconds;
                if *ping_pong {
                    if next >= total_len {
                        next = total_len - (next - total_len).min(total_len);
                        self.forward = false;
                    } else if next <= 0.0 {
                        next = (-next).min(total_len);
                        self.forward = true;
                    }
                } else if next >= total_len {
                    next = total_len;
                    self.finished = true;
                    self.enabled = false;
                } else if next <= 0.0 {
                    next = 0.0;
                    self.finished = true;
                    self.enabled = false;
                }
                self.distance = next;
                let t = (self.distance / total_len).clamp(0.0, 1.0);
                let target_center = Vec3::from(self.origin_center) + dvec * t;
                let disp = target_center - prev_center;
                body.set_position_vec(target_center);
                body.velocity = (disp / seconds).to_array();
                body.angular_velocity = [0.0; 3];
                (prev_aabb, disp)
            }
            Mover3DDocument::Patrol {
                waypoints,
                speed,
                ping_pong,
            } => {
                if waypoints.len() < 2 || *speed <= 0.0 {
                    body.velocity = [0.0; 3];
                    return (prev_aabb, Vec3::ZERO);
                }
                let mut budget = *speed * seconds;
                while budget > 1e-6 {
                    let count = waypoints.len();
                    let next_idx = if self.forward {
                        if self.segment + 1 < count {
                            self.segment + 1
                        } else if *ping_pong {
                            self.forward = false;
                            count - 2
                        } else {
                            0
                        }
                    } else if self.segment > 0 {
                        self.segment - 1
                    } else if *ping_pong {
                        self.forward = true;
                        1
                    } else {
                        count - 1
                    };
                    let a = Vec3::from(waypoints[self.segment]);
                    let b = Vec3::from(waypoints[next_idx]);
                    let seg = b - a;
                    let seg_len = seg.length();
                    if seg_len <= 1e-6 {
                        self.segment = next_idx;
                        self.distance = 0.0;
                        break;
                    }
                    let remain = (seg_len - self.distance).max(0.0);
                    if budget < remain {
                        self.distance += budget;
                        budget = 0.0;
                    } else {
                        budget -= remain;
                        self.segment = next_idx;
                        self.distance = 0.0;
                    }
                }
                let count = waypoints.len();
                let next_idx = if self.forward {
                    if self.segment + 1 < count {
                        self.segment + 1
                    } else {
                        0
                    }
                } else if self.segment > 0 {
                    self.segment - 1
                } else {
                    count - 1
                };
                let a = Vec3::from(waypoints[self.segment]);
                let b = Vec3::from(waypoints[next_idx]);
                let seg = b - a;
                let seg_len = seg.length();
                let t = if seg_len > 1e-6 {
                    (self.distance / seg_len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let target_center = a + seg * t;
                let disp = target_center - prev_center;
                body.set_position_vec(target_center);
                body.velocity = (disp / seconds).to_array();
                body.angular_velocity = [0.0; 3];
                (prev_aabb, disp)
            }
            Mover3DDocument::Rotate {
                axis,
                angular_speed_deg,
            } => {
                let axis_unit = Vec3::from(*axis).normalize_or_zero();
                if axis_unit.length_squared() <= 1e-8 || angular_speed_deg.abs() <= 1e-6 {
                    body.angular_velocity = [0.0; 3];
                    return (prev_aabb, Vec3::ZERO);
                }
                let angular_speed_rad = angular_speed_deg.to_radians();
                let angle_rad = angular_speed_rad * seconds;
                let delta_q = Quat::from_axis_angle(axis_unit, angle_rad);
                body.set_pose(prev_center, (delta_q * body.rotation).normalize());
                body.velocity = [0.0; 3];
                body.angular_velocity = (axis_unit * angular_speed_rad).to_array();
                (prev_aabb, Vec3::ZERO)
            }
        }
    }
}

fn sweep_axis_local(aabb: Aabb3, axis: usize, delta: f32, obstacles: &[Aabb3]) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    let perpendicular: [usize; 2] = match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let mut allowed = delta;
    for obstacle in obstacles {
        if perpendicular
            .iter()
            .any(|&p| obstacle.min[p] >= aabb.max[p] || obstacle.max[p] <= aabb.min[p])
        {
            continue;
        }
        if delta > 0.0 {
            if obstacle.max[axis] <= aabb.min[axis] {
                continue;
            }
            allowed = allowed.min(obstacle.min[axis] - aabb.max[axis]);
        } else {
            if obstacle.min[axis] >= aabb.max[axis] {
                continue;
            }
            allowed = allowed.max(obstacle.max[axis] - aabb.min[axis]);
        }
    }
    if delta > 0.0 {
        allowed.max(0.0)
    } else {
        allowed.min(0.0)
    }
}

impl World3D {
    /// Advances all kinematic movers and carries standing dynamic bodies + character
    /// while preserving inertial platform velocity.
    pub(super) fn advance_movers_and_carry(&mut self, seconds: f32) -> Result<(), World3DError> {
        if self.movers.is_empty() || seconds <= 0.0 {
            return Ok(());
        }
        let mover_ids: Vec<Uuid> = self.movers.keys().copied().collect();
        let mut carried_platforms: Vec<(Uuid, Aabb3, Aabb3, Vec3, Vec3)> = Vec::new();
        for id in mover_ids {
            let Some(mut body) = self.bodies.get(&id).copied() else {
                continue;
            };
            let Some(mover) = self.movers.get_mut(&id) else {
                continue;
            };
            let (prev_aabb, disp) = mover.step_body(&mut body, seconds);
            if !bounded(body.position) {
                return Err(World3DError::WorldOutOfBounds);
            }
            let new_aabb = body.aabb;
            let plat_vel = Vec3::from(body.velocity);
            self.bodies.insert(id, body);
            if body.active && disp.length_squared() > 1e-12 {
                carried_platforms.push((id, prev_aabb, new_aabb, disp, plat_vel));
            }
        }
        if carried_platforms.is_empty() {
            return Ok(());
        }

        let char_id = self.character.map(|c| c.id);
        let dynamic_ids: Vec<Uuid> = self
            .bodies
            .iter()
            .filter_map(|(id, b)| {
                (b.active && b.dynamic && !self.movers.contains_key(id)).then_some(*id)
            })
            .collect();

        for rider_id in dynamic_ids {
            let Some(mut rider) = self.bodies.get(&rider_id).copied() else {
                continue;
            };
            let is_char = Some(rider_id) == char_id;
            let Some((_, _prev_plat, new_plat, disp, plat_vel)) =
                carried_platforms
                    .iter()
                    .find(|&&(_, prev_plat, _, disp, plat_vel)| {
                        let rider_vy = if is_char {
                            self.vertical_velocity
                        } else {
                            rider.velocity[1]
                        };
                        if rider_vy > plat_vel.y + 0.25 {
                            return false;
                        }
                        let riding_y =
                            (rider.aabb.min[1] - prev_plat.max[1]).abs() <= 0.12 + disp.y.abs();
                        let xz = rider.aabb.min[0] < prev_plat.max[0]
                            && rider.aabb.max[0] > prev_plat.min[0]
                            && rider.aabb.min[2] < prev_plat.max[2]
                            && rider.aabb.max[2] > prev_plat.min[2];
                        riding_y && xz
                    })
            else {
                continue;
            };
            let other_obstacles: Vec<Aabb3> = self
                .bodies
                .iter()
                .filter(|(id, b)| b.active && **id != rider_id)
                .map(|(_, b)| b.aabb)
                .collect();
            let dx = sweep_axis_local(rider.aabb, 0, disp.x, &other_obstacles);
            let dz = sweep_axis_local(rider.aabb, 2, disp.z, &other_obstacles);
            let target_min_y = new_plat.max[1];
            let want_dy = target_min_y - rider.aabb.min[1];
            let dy = if want_dy > 0.0 {
                want_dy.min(disp.y.max(0.0) + 0.12)
            } else {
                want_dy
            };
            rider.set_position_vec(Vec3::from(rider.position) + Vec3::new(dx, dy, dz));
            rider.grounded = true;
            rider.wake();
            if is_char {
                self.grounded = true;
                self.vertical_velocity = plat_vel.y;
                // Maintain platform inertial horizontal velocity when standing without counter-input.
                if rider.velocity[0].abs() < 1e-4 && plat_vel.x.abs() > 1e-4 {
                    rider.velocity[0] = plat_vel.x;
                }
                if rider.velocity[2].abs() < 1e-4 && plat_vel.z.abs() > 1e-4 {
                    rider.velocity[2] = plat_vel.z;
                }
            } else {
                rider.velocity[0] = plat_vel.x;
                rider.velocity[1] = plat_vel.y;
                rider.velocity[2] = plat_vel.z;
            }
            if !bounded(rider.position) {
                return Err(World3DError::WorldOutOfBounds);
            }
            self.bodies.insert(rider_id, rider);
        }
        Ok(())
    }

    /// Evaluates trigger Enter/Stay/Exit/Interact lifecycle, built-in actions, and Goal/Hazard state.
    pub(super) fn evaluate_gameplay_triggers(&mut self, interact_pressed: bool) {
        self.events.clear();
        let Some(character) = self.character else {
            return;
        };
        let Some(player_body) = self.bodies.get(&character.id) else {
            return;
        };
        if !player_body.active {
            return;
        }
        let player_aabb = player_body.aabb;

        let mut curr_overlaps = BTreeSet::new();
        let mut goal_collect = Vec::new();
        let mut trigger_actions_to_run = Vec::new();
        let mut lost = false;

        for (&id, trigger) in &self.triggers {
            if !trigger.active || !player_aabb.overlaps(&trigger.aabb) {
                continue;
            }
            curr_overlaps.insert(id);
            let is_enter = !self.previous_overlaps.contains(&id);
            self.events.push(TriggerEvent3D {
                trigger_id: id,
                kind: trigger.kind,
                event: if is_enter {
                    TriggerEventKind3D::OnEnter
                } else {
                    TriggerEventKind3D::OnStay
                },
            });
            if trigger.kind == TriggerKind3D::Interactive && interact_pressed {
                self.events.push(TriggerEvent3D {
                    trigger_id: id,
                    kind: trigger.kind,
                    event: TriggerEventKind3D::OnInteract,
                });
                trigger_actions_to_run.push(id);
            } else if matches!(trigger.kind, TriggerKind3D::Zone | TriggerKind3D::Goal) && is_enter
            {
                trigger_actions_to_run.push(id);
            }
            match trigger.kind {
                TriggerKind3D::Hazard => {
                    lost = true;
                }
                TriggerKind3D::Goal => goal_collect.push(id),
                TriggerKind3D::Interactive | TriggerKind3D::Zone => {}
            }
        }

        for prev_id in self.previous_overlaps.difference(&curr_overlaps) {
            if let Some(trigger) = self.triggers.get(prev_id) {
                self.events.push(TriggerEvent3D {
                    trigger_id: *prev_id,
                    kind: trigger.kind,
                    event: TriggerEventKind3D::OnExit,
                });
            }
        }
        self.previous_overlaps = curr_overlaps;

        if lost {
            self.status = GameStatus::Lost;
            return;
        }

        for trig_id in trigger_actions_to_run {
            if let Some(action) = self.trigger_actions.get(&trig_id).cloned() {
                self.execute_trigger_action(&action);
            }
        }

        for id in goal_collect {
            if let Some(trigger) = self.triggers.get_mut(&id) {
                trigger.active = false;
            }
            self.goals_collected += 1;
        }
        let total = self
            .triggers
            .values()
            .filter(|trigger| trigger.kind == TriggerKind3D::Goal)
            .count();
        if total > 0 && self.goals_collected as usize == total {
            self.status = GameStatus::Won;
        }
    }

    fn execute_trigger_action(&mut self, action: &TriggerActionDocument) {
        match action {
            TriggerActionDocument::ToggleBodyActive { target_body } => {
                if let Some(current) = self.bodies.get(target_body).map(|b| b.active) {
                    let _ = self.set_body_active(*target_body, !current);
                }
            }
            TriggerActionDocument::TriggerMover { target_body } => {
                if let Some(mover) = self.movers.get_mut(target_body) {
                    mover.toggle_or_trigger();
                }
            }
            TriggerActionDocument::SpawnBody {
                template_body,
                offset,
            } => {
                if let Some(mut body) = self.bodies.get(template_body).copied() {
                    let delta = Vec3::from(*offset);
                    body.set_position_vec(Vec3::from(body.position) + delta);
                    body.authored_position = body.position;
                    body.authored = body.aabb;
                    body.active = true;
                    body.authored_active = true;
                    body.velocity = [0.0; 3];
                    body.angular_velocity = [0.0; 3];
                    body.wake();
                    if bounded(body.position) {
                        let _ = self.spawn_body(body);
                    }
                }
            }
        }
    }

    /// Returns all events fired during the most recent tick.
    pub fn events(&self) -> &[TriggerEvent3D] {
        &self.events
    }

    /// Returns body UUIDs carrying `tag` in sorted UUID order.
    pub fn bodies_with_tag(&self, tag: &str) -> Vec<Uuid> {
        self.body_tags
            .iter()
            .filter(|(id, tags)| self.bodies.contains_key(id) && tags.iter().any(|t| t == tag))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Returns trigger UUIDs carrying `tag` in sorted UUID order.
    pub fn triggers_with_tag(&self, tag: &str) -> Vec<Uuid> {
        self.trigger_tags
            .iter()
            .filter(|(id, tags)| self.triggers.contains_key(id) && tags.iter().any(|t| t == tag))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Tags assigned to `id`, or empty slice when absent.
    pub fn body_tags(&self, id: Uuid) -> &[String] {
        self.body_tags.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Enables or disables a body in physics, raycasts, and frame presentation.
    pub fn set_body_active(&mut self, id: Uuid, active: bool) -> Result<(), World3DError> {
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        body.active = active;
        if !active {
            body.velocity = [0.0; 3];
            body.grounded = false;
        }
        self.spatial.invalidate();
        Ok(())
    }

    /// Spawns a runtime body at a deterministic generated UUID. `restart_game` despawns it.
    pub fn spawn_body(&mut self, mut body: Body3D) -> Result<Uuid, World3DError> {
        self.spawn_counter += 1;
        // High-bit tag keeps generated IDs disjoint from small deterministic authoring UUIDs.
        let raw = (0x8000_0000_0000_0000_u128 << 64) | u128::from(self.spawn_counter);
        let id = Uuid::from_u128(raw);
        body.authored_position = body.position;
        body.authored = body.aabb;
        body.authored_active = body.active;
        body.wake();
        self.bodies.insert(id, body);
        self.spawned_ids.push(id);
        self.spatial.invalidate();
        Ok(id)
    }

    /// Despawns a body by UUID (refusing to remove the active character).
    pub fn despawn_body(&mut self, id: Uuid) -> Result<(), World3DError> {
        if self.character.is_some_and(|c| c.id == id) || !self.bodies.contains_key(&id) {
            return Err(World3DError::UnknownBody(id));
        }
        self.bodies.remove(&id);
        self.movers.remove(&id);
        self.body_tags.remove(&id);
        self.spawned_ids.retain(|s| *s != id);
        self.spatial.invalidate();
        Ok(())
    }

    /// Sensor3D line-of-sight query between `from` and `to`, ignoring inactive bodies
    /// as well as optional `ignore_a` / `ignore_b` (e.g. observer and target).
    pub fn has_line_of_sight(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        ignore_a: Option<Uuid>,
        ignore_b: Option<Uuid>,
    ) -> bool {
        let delta = Vec3::from(to) - Vec3::from(from);
        let dist = delta.length();
        if !dist.is_finite() || dist <= 1e-6 {
            return true;
        }
        let unit = (delta / dist).to_array();
        let best = self.raycast_filtered(from, unit, dist - 1e-3, |id, body| {
            body.active && Some(id) != ignore_a && Some(id) != ignore_b
        });
        best.is_none()
    }
}

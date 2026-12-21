//! Character Controller 2.0: Dynamic `Stand`/`Crouch`/`Prone` stances with overhead
//! capsule-cast checks, `Vault`/`Mantle` ledge traversal, water `Swimming`, and `Ladder` climbing.

use super::{Body3D, Move3D, World3D, World3DError, collision};
use crate::Vec3;
use luxury_scene::Uuid;

/// Vertical stance modes for humanoid character controllers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CharacterStance {
    #[default]
    Stand,
    Crouch,
    Prone,
}

impl CharacterStance {
    #[inline]
    pub const fn half_height_m(self) -> f32 {
        match self {
            Self::Stand => 0.90,
            Self::Crouch => 0.52,
            Self::Prone => 0.28,
        }
    }

    #[inline]
    pub const fn speed_multiplier(self) -> f32 {
        match self {
            Self::Stand => 1.0,
            Self::Crouch => 0.55,
            Self::Prone => 0.28,
        }
    }
}

/// Climbable ladder volume in world-local space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LadderVolume3D {
    pub id: Uuid,
    pub bottom: [f32; 3],
    pub top: [f32; 3],
    pub facing_normal: [f32; 3],
    pub width: f32,
}

impl LadderVolume3D {
    pub fn recenter(&mut self, shift: [f32; 3]) {
        for (b, s) in self.bottom.iter_mut().zip(shift) {
            *b -= s;
        }
        for (t, s) in self.top.iter_mut().zip(shift) {
            *t -= s;
        }
    }

    pub fn contains_point(&self, p: Vec3) -> bool {
        let min_y = self.bottom[1].min(self.top[1]) - 0.5;
        let max_y = self.bottom[1].max(self.top[1]) + 0.3;
        if p.y < min_y || p.y > max_y {
            return false;
        }
        let cx = (self.bottom[0] + self.top[0]) * 0.5;
        let cz = (self.bottom[2] + self.top[2]) * 0.5;
        let dx = p.x - cx;
        let dz = p.z - cz;
        let r = self.width.max(0.6) + 0.45;
        dx * dx + dz * dz <= r * r
    }
}

/// Extended action inputs for Character Controller 2.0 without breaking [`Move3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CharacterActionState {
    pub requested_stance: CharacterStance,
    pub vault: bool,
    pub swim_up: bool,
    pub swim_down: bool,
}

impl World3D {
    pub fn add_ladder(&mut self, ladder: LadderVolume3D) {
        self.ladders.push(ladder);
    }

    pub fn ladders(&self) -> &[LadderVolume3D] {
        &self.ladders
    }

    pub fn character_stance(&self) -> CharacterStance {
        self.char_stance
    }

    pub fn is_swimming(&self) -> bool {
        self.char_swimming
    }

    pub fn active_ladder(&self) -> Option<Uuid> {
        self.char_ladder
    }

    /// Advances world physics and Character Controller 2.0 (stance, vault, swim, ladders).
    pub fn step_with_actions(
        &mut self,
        delta: std::time::Duration,
        input: Move3D,
        actions: CharacterActionState,
    ) -> Result<(), World3DError> {
        if self.status != super::GameStatus::Playing {
            return Ok(());
        }
        let seconds = delta.as_secs_f32();
        if !seconds.is_finite() || seconds < 0.0 || seconds > 1.0 {
            return Err(World3DError::InvalidDelta);
        }
        self.contact_events.clear();
        self.apply_stance_transition(actions.requested_stance);
        let handled_special = self.try_character_special_modes(seconds, input, actions)?;
        if handled_special {
            return self.step_world_post_character(seconds, input);
        }
        self.step(delta, input)
    }

    fn apply_stance_transition(&mut self, target: CharacterStance) {
        if target == self.char_stance {
            return;
        }
        let Some(ch) = self.character else {
            return;
        };
        let Some(mut body) = self.bodies.get(&ch.id).copied() else {
            return;
        };
        let cur_h = body.half_extents[1];
        let tgt_h = target.half_height_m();
        if tgt_h > cur_h && !self.can_expand_capsule_height(ch.id, &body, tgt_h) {
            return;
        }
        let foot_y = body.position[1] - cur_h;
        body.half_extents[1] = tgt_h;
        body.set_position_vec(Vec3::new(
            body.position[0],
            foot_y + tgt_h,
            body.position[2],
        ));
        body.recompute_mass_properties();
        self.bodies.insert(ch.id, body);
        self.char_stance = target;
    }

    fn can_expand_capsule_height(&self, char_id: Uuid, body: &Body3D, tgt_h: f32) -> bool {
        let mut probe = *body;
        let cur_h = body.half_extents[1];
        let foot_y = body.position[1] - cur_h;
        probe.half_extents[1] = tgt_h;
        probe.set_position_vec(Vec3::new(
            body.position[0],
            foot_y + tgt_h,
            body.position[2],
        ));
        for (&id, other) in &self.bodies {
            if id == char_id || !other.active || !probe.aabb.overlaps(&other.aabb) {
                continue;
            }
            if collision::build_pair_manifold(0, &probe, 1, other, 1e-3).is_some() {
                return false;
            }
        }
        true
    }

    fn try_character_special_modes(
        &mut self,
        seconds: f32,
        input: Move3D,
        actions: CharacterActionState,
    ) -> Result<bool, World3DError> {
        let Some(ch) = self.character else {
            return Ok(false);
        };
        let Some(mut body) = self.bodies.get(&ch.id).copied() else {
            return Ok(false);
        };
        let pos = Vec3::from(body.position);

        // 1. Vault / Mantle check across ledges 0.5..=1.4 m high.
        if actions.vault && self.try_vault_ledge(ch.id, &mut body) {
            self.vertical_velocity = 0.0;
            self.grounded = true;
            body.velocity = [0.0; 3];
            body.grounded = true;
            self.bodies.insert(ch.id, body);
            return Ok(true);
        }

        // 2. Ladder engagement & vertical traversal.
        if let Some(ladder) = self.ladders.iter().find(|l| l.contains_point(pos)).copied() {
            let climb = f32::from(input.forward) - f32::from(input.back);
            if self.char_ladder.is_some() || climb.abs() > 0.1 {
                self.char_ladder = Some(ladder.id);
                self.char_swimming = false;
                let next_y = pos.y + climb * 3.5 * seconds;
                let max_top = ladder.top[1] + body.half_extents[1] + 0.05;
                let min_bot = ladder.bottom[1] + body.half_extents[1];
                let clamped_y = next_y.clamp(min_bot, max_top);
                let forward_exit = if next_y >= max_top {
                    Vec3::from(ladder.facing_normal).normalize_or_zero() * -0.45
                } else {
                    Vec3::ZERO
                };
                body.set_position_vec(Vec3::new(pos.x, clamped_y, pos.z) + forward_exit);
                body.velocity = [0.0, climb * 3.5, 0.0];
                self.vertical_velocity = 0.0;
                self.grounded = next_y >= max_top;
                if next_y >= max_top || climb < -0.5 && clamped_y <= min_bot + 0.05 {
                    self.char_ladder = None;
                }
                self.bodies.insert(ch.id, body);
                return Ok(true);
            }
        } else {
            self.char_ladder = None;
        }

        // 3. Swimming mode when torso center dips below wave height in active water volume.
        if let Some(water) = self.waters.iter().find(|w| w.contains_xz(pos.x, pos.z)) {
            let wave_y = water.surface_height(pos.x, pos.z, self.water_time_secs);
            if pos.y + 0.15 < wave_y {
                self.char_swimming = true;
                let (x, z) = (
                    f32::from(input.right) - f32::from(input.left),
                    f32::from(input.forward) - f32::from(input.back),
                );
                let horiz = Vec3::new(x, 0.0, z).normalize_or_zero() * (ch.speed * 0.65);
                let vy_in = if actions.swim_up {
                    3.2
                } else if actions.swim_down {
                    -3.2
                } else {
                    ((wave_y - 0.35 - pos.y) * 4.5).clamp(-2.0, 2.5)
                };
                let next_p = pos + Vec3::new(horiz.x, vy_in, horiz.z) * seconds;
                body.set_position_vec(next_p);
                body.velocity = [horiz.x, vy_in, horiz.z];
                body.grounded = false;
                self.grounded = false;
                self.vertical_velocity = vy_in;
                self.bodies.insert(ch.id, body);
                return Ok(true);
            }
        }
        self.char_swimming = false;
        Ok(false)
    }

    fn try_vault_ledge(&self, char_id: Uuid, body: &mut Body3D) -> bool {
        let pos = Vec3::from(body.position);
        let dir = Vec3::new(self.facing.x, 0.0, self.facing.z).normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return false;
        }
        let foot_y = pos.y - body.effective_half_extents()[1];
        let fwd_xy = pos + dir * 0.85;
        let probe_origin = Vec3::new(fwd_xy.x, foot_y + 1.55, fwd_xy.z);
        let Some(hit) = self.raycast(
            probe_origin.to_array(),
            [0.0, -1.0, 0.0],
            1.35,
            Some(char_id),
        ) else {
            return false;
        };
        let ledge_h = hit.point[1] - foot_y;
        if !(0.45..=1.45).contains(&ledge_h) || hit.normal[1] < 0.75 {
            return false;
        }
        let target_pos = Vec3::new(
            fwd_xy.x,
            hit.point[1] + body.effective_half_extents()[1] + 0.02,
            fwd_xy.z,
        );
        body.set_position_vec(target_pos);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::WaterVolumeRuntime;
    use super::*;
    use luxury_scene::ColliderShape3D;
    use std::time::Duration;

    #[test]
    fn character2_crouch_ceiling_block_vault_swim_and_ladder_climb() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([0.0, -0.5, 0.0], [30.0, 0.5, 30.0]),
            )
            .unwrap();
        // Low tunnel ceiling at y = 1.4m bottom spanning x = [-2, 2]:
        // standing (1.8m) blocked underneath, crouch (1.04m) passes!
        world
            .insert(
                Uuid::from_u128(2),
                Body3D::static_box([0.0, 2.0, 0.0], [2.0, 0.6, 2.0]),
            )
            .unwrap();
        // Ledge 1.0m high for Vault test at x = 4.5..7.5.
        world
            .insert(
                Uuid::from_u128(3),
                Body3D::static_box([6.0, 0.5, 0.0], [1.5, 0.5, 1.5]),
            )
            .unwrap();

        let char_id = Uuid::from_u128(10);
        let mut ch = Body3D::dynamic_box([-3.0, 0.9, 0.0], [0.35, 0.9, 0.35]);
        ch.shape = ColliderShape3D::Capsule;
        ch.sync_aabb();
        world.insert(char_id, ch).unwrap();
        world.set_character(char_id, 5.0).unwrap();

        let dt = Duration::from_secs_f32(1.0 / 60.0);
        // 1. Crouch outside, move inside low tunnel, then attempt to Stand -> blocked!
        world
            .step_with_actions(
                dt,
                Move3D::default(),
                CharacterActionState {
                    requested_stance: CharacterStance::Crouch,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(world.character_stance(), CharacterStance::Crouch);
        let mut under_tunnel = world.body(char_id).unwrap();
        under_tunnel.set_position_vec(Vec3::new(0.0, 0.52, 0.0));
        world.bodies.insert(char_id, under_tunnel);
        world
            .step_with_actions(
                dt,
                Move3D::default(),
                CharacterActionState {
                    requested_stance: CharacterStance::Stand,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            world.character_stance(),
            CharacterStance::Crouch,
            "cannot stand inside 1.4m tunnel"
        );

        // 2. Move outside tunnel, Stand up cleanly, face +X ledge at x=4.5..7.5, and Vault!
        let mut c_body = world.body(char_id).unwrap();
        c_body.set_position_vec(Vec3::new(3.8, 0.52, 0.0));
        world.bodies.insert(char_id, c_body);
        world.facing = Vec3::X;
        world
            .step_with_actions(
                dt,
                Move3D::default(),
                CharacterActionState {
                    requested_stance: CharacterStance::Stand,
                    vault: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(world.character_stance(), CharacterStance::Stand);
        let vaulted = world.body(char_id).unwrap();
        assert!(
            vaulted.position[1] > 1.5,
            "vaulted onto 1.0m ledge y={}",
            vaulted.position[1]
        );

        // 3. Climb Ladder up to y = 5.0m!
        world.add_ladder(LadderVolume3D {
            id: Uuid::from_u128(40),
            bottom: [12.0, 0.0, 0.0],
            top: [12.0, 6.0, 0.0],
            facing_normal: [0.0, 0.0, 1.0],
            width: 1.0,
        });
        let mut cb = world.body(char_id).unwrap();
        cb.set_position_vec(Vec3::new(12.0, 1.0, 0.0));
        world.bodies.insert(char_id, cb);
        for _ in 0..70 {
            world
                .step_with_actions(
                    dt,
                    Move3D {
                        forward: true,
                        ..Default::default()
                    },
                    CharacterActionState::default(),
                )
                .unwrap();
        }
        assert!(
            world.body(char_id).unwrap().position[1] > 4.0,
            "climbed ladder cleanly"
        );

        // 4. Swim inside water volume!
        world.set_waters(vec![WaterVolumeRuntime {
            id: Uuid::from_u128(50),
            is_ocean: false,
            level_y: 2.0,
            center_xz: [-15.0, 0.0],
            half_extents_xz: [5.0, 5.0],
            wave_amplitude: 0.0,
            wave_wavelength: 10.0,
            wave_speed: 1.0,
            water_density_kg_m3: 1025.0,
            linear_drag: 2.0,
            angular_drag: 2.0,
        }]);
        let mut sb = world.body(char_id).unwrap();
        sb.set_position_vec(Vec3::new(-15.0, 0.9, 0.0));
        world.bodies.insert(char_id, sb);
        world
            .step_with_actions(
                dt,
                Move3D::default(),
                CharacterActionState {
                    swim_up: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(world.is_swimming());
    }
}

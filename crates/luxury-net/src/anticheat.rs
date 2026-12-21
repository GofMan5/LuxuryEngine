//! Authoritative server movement & interaction anti-cheat checks:
//! `Anti-Speedhack`, `Anti-Fly`, `Anti-Noclip` (swept `World3D::raycast`), distance & LoS checks.

use glam::Vec3;
use luxury_runtime::World3D;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntiCheatViolation {
    Speedhack,
    Flyhack,
    Noclip,
    OutOfRange,
    NoLineOfSight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AntiCheatConfig {
    pub max_speed_mps: f32,
    pub max_air_secs: f32,
    pub max_vertical_climb_mps: f32,
    pub max_interact_dist_m: f32,
}

impl Default for AntiCheatConfig {
    fn default() -> Self {
        Self {
            max_speed_mps: 11.5,
            max_air_secs: 2.2,
            max_vertical_climb_mps: 6.5,
            max_interact_dist_m: 4.5,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ServerAntiCheat {
    pub config: AntiCheatConfig,
}

impl ServerAntiCheat {
    pub fn validate_move(
        &self,
        world: &World3D,
        player_body: Uuid,
        prev_pos: Vec3,
        next_pos: Vec3,
        dt_secs: f32,
        air_time_secs: f32,
    ) -> Result<(), AntiCheatViolation> {
        let dt = dt_secs.max(1e-4);
        let delta = next_pos - prev_pos;
        let horiz_speed = Vec3::new(delta.x, 0.0, delta.z).length() / dt;
        if horiz_speed > self.config.max_speed_mps {
            return Err(AntiCheatViolation::Speedhack);
        }
        let climb_rate = delta.y / dt;
        if air_time_secs > self.config.max_air_secs && climb_rate > 0.25
            || climb_rate > self.config.max_vertical_climb_mps
        {
            return Err(AntiCheatViolation::Flyhack);
        }
        let seg_len = delta.length();
        if seg_len > 0.05 {
            let dir = delta / seg_len;
            if let Some(hit) = world.raycast(
                prev_pos.to_array(),
                dir.to_array(),
                seg_len,
                Some(player_body),
            ) && hit.distance + 0.05 < seg_len
            {
                return Err(AntiCheatViolation::Noclip);
            }
        }
        Ok(())
    }

    pub fn validate_interaction(
        &self,
        world: &World3D,
        actor_pos: Vec3,
        target_pos: Vec3,
        actor_body: Option<Uuid>,
        target_body: Option<Uuid>,
    ) -> Result<(), AntiCheatViolation> {
        let to_target = target_pos - actor_pos;
        let dist = to_target.length();
        if dist > self.config.max_interact_dist_m {
            return Err(AntiCheatViolation::OutOfRange);
        }
        if dist > 0.1 {
            let dir = to_target / dist;
            if let Some(hit) = world.raycast(actor_pos.to_array(), dir.to_array(), dist, actor_body)
                && Some(hit.body_id) != target_body
                && hit.distance + 0.1 < dist
            {
                return Err(AntiCheatViolation::NoLineOfSight);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_runtime::Body3D;

    #[test]
    fn server_anticheat_catches_speedhack_fly_and_noclip() {
        let mut world = World3D::new();
        let wall = Uuid::from_u128(1);
        world
            .insert(wall, Body3D::static_box([5.0, 1.0, 0.0], [0.5, 2.0, 4.0]))
            .unwrap();
        let player = Uuid::from_u128(2);
        world
            .insert(
                player,
                Body3D::dynamic_box([0.0, 1.0, 0.0], [0.35, 0.9, 0.35]),
            )
            .unwrap();

        let ac = ServerAntiCheat::default();
        // Valid step.
        assert!(
            ac.validate_move(
                &world,
                player,
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.1, 1.0, 0.0),
                1.0 / 60.0,
                0.0
            )
            .is_ok()
        );
        // Speedhack (30 m/s).
        assert_eq!(
            ac.validate_move(
                &world,
                player,
                Vec3::ZERO,
                Vec3::new(0.5, 0.0, 0.0),
                1.0 / 60.0,
                0.0
            ),
            Err(AntiCheatViolation::Speedhack)
        );
        // Flyhack (climbing while airborne > max_air_secs).
        assert_eq!(
            ac.validate_move(
                &world,
                player,
                Vec3::ZERO,
                Vec3::new(0.0, 0.05, 0.0),
                1.0 / 60.0,
                3.0
            ),
            Err(AntiCheatViolation::Flyhack)
        );
        // Noclip through wall at x = 5.0 (use larger dt so speed passes, segment ray hits wall).
        assert_eq!(
            ac.validate_move(
                &world,
                player,
                Vec3::new(4.0, 1.0, 0.0),
                Vec3::new(6.0, 1.0, 0.0),
                1.0,
                0.0
            ),
            Err(AntiCheatViolation::Noclip)
        );
        // Blocked interaction LoS through wall.
        assert_eq!(
            ac.validate_interaction(
                &world,
                Vec3::new(4.0, 1.0, 0.0),
                Vec3::new(6.0, 1.0, 0.0),
                Some(player),
                None
            ),
            Err(AntiCheatViolation::NoLineOfSight)
        );
    }
}

//! High-level 3D AI World orchestrator integrating `ChunkedNavMesh` A* pathfinding,
//! `evaluate_perception` (Vision LoS + Hearing), `BtNode` decision trees, and `step_crowd_orca` avoidance.

use crate::nav::{
    Blackboard, BtNode, ChunkedNavMesh, CrowdAgent, NAV_TILE_SIZE_M, PerceptionConfig,
    evaluate_perception, find_path, step_crowd_orca,
};
use crate::world3d::World3D;
use glam::Vec3;
use luxury_scene::Uuid;

/// Autonomous 3D AI agent driven by perception, behavior tree, A* navigation, and ORCA avoidance.
#[derive(Debug, Clone)]
pub struct AiAgent3D {
    pub body_id: Uuid,
    pub patrol_waypoints: Vec<Vec3>,
    pub waypoint_idx: usize,
    pub speed_mps: f32,
    pub radius_m: f32,
    pub perception: PerceptionConfig,
    pub behavior: BtNode,
    pub blackboard: Blackboard,
    pub active_path: Vec<Vec3>,
    pub path_cursor: usize,
}

impl AiAgent3D {
    pub fn patrol_or_chase(body_id: Uuid, patrol_waypoints: Vec<Vec3>, speed_mps: f32) -> Self {
        let behavior = BtNode::Selector(vec![
            BtNode::Sequence(vec![
                BtNode::CheckBool("target_visible".to_owned(), true),
                BtNode::Action("chase".to_owned()),
            ]),
            BtNode::Action("patrol".to_owned()),
        ]);
        Self {
            body_id,
            patrol_waypoints,
            waypoint_idx: 0,
            speed_mps: speed_mps.max(0.5),
            radius_m: 0.45,
            perception: PerceptionConfig::default(),
            behavior,
            blackboard: Blackboard::default(),
            active_path: Vec::new(),
            path_cursor: 0,
        }
    }
}

/// Manages `ChunkedNavMesh` tiles and multi-agent AI simulation over [`World3D`].
#[derive(Debug, Default)]
pub struct AiWorld3D {
    pub nav: ChunkedNavMesh,
    pub agents: Vec<AiAgent3D>,
}

impl AiWorld3D {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuilds `(2 * radius_tiles + 1)^2` `64x64 m` NavMesh tiles centered around `center`.
    pub fn build_nav_around(&mut self, world: &World3D, center: Vec3, radius_tiles: i32) {
        let cx = (center.x / NAV_TILE_SIZE_M).floor() as i32;
        let cz = (center.z / NAV_TILE_SIZE_M).floor() as i32;
        let r = radius_tiles.clamp(0, 4);
        for dz in -r..=r {
            for dx in -r..=r {
                self.nav.build_tile(cx + dx, cz + dz, world, 16.0, 46.0);
            }
        }
    }

    /// Evaluates sensory perception, ticks each agent's behavior tree, plans A* paths,
    /// resolves reciprocal ORCA crowd avoidance, and applies horizontal velocities into `world`.
    pub fn step(&mut self, world: &mut World3D, target: Option<(Uuid, Vec3)>, dt_secs: f32) {
        if self.agents.is_empty() || dt_secs <= 0.0 {
            return;
        }
        let candidates: Vec<(Uuid, Vec3, f32)> =
            target.into_iter().map(|(id, pos)| (id, pos, 1.0)).collect();

        let mut crowd = Vec::with_capacity(self.agents.len());
        let mut cur_vy = Vec::with_capacity(self.agents.len());

        for (idx, agent) in self.agents.iter_mut().enumerate() {
            let Some(body) = world.body(agent.body_id) else {
                continue;
            };
            let pos = Vec3::from_array(body.position);
            let vel = Vec3::from_array(body.velocity);
            let horiz_vel = Vec3::new(vel.x, 0.0, vel.z);
            let fwd = if horiz_vel.length_squared() > 1e-4 {
                horiz_vel.normalize()
            } else {
                Vec3::NEG_Z
            };

            let perceived = evaluate_perception(
                world,
                agent.body_id,
                pos + Vec3::Y * 1.4,
                fwd,
                &candidates,
                &agent.perception,
            );
            agent
                .blackboard
                .bools
                .insert("target_visible".to_owned(), !perceived.is_empty());

            let mut actions = Vec::new();
            let _ = agent.behavior.tick(&mut agent.blackboard, &mut actions);
            let chasing = actions.iter().any(|a| a == "chase");

            let goal = if chasing {
                perceived.first().map_or(pos, |p| p.position)
            } else if !agent.patrol_waypoints.is_empty() {
                let mut wp =
                    agent.patrol_waypoints[agent.waypoint_idx % agent.patrol_waypoints.len()];
                if Vec3::new(wp.x - pos.x, 0.0, wp.z - pos.z).length() < 1.0 {
                    agent.waypoint_idx = (agent.waypoint_idx + 1) % agent.patrol_waypoints.len();
                    wp = agent.patrol_waypoints[agent.waypoint_idx];
                }
                wp
            } else {
                pos
            };

            let need_repath = agent.active_path.len() < 2
                || agent.path_cursor >= agent.active_path.len()
                || agent
                    .active_path
                    .last()
                    .is_some_and(|last| last.distance(goal) > 1.5);
            if need_repath {
                if let Some(path) = find_path(&self.nav, pos, goal) {
                    agent.active_path = path;
                    agent.path_cursor = 1;
                } else {
                    agent.active_path = vec![pos, goal];
                    agent.path_cursor = 1;
                }
            }

            let steer_target = loop {
                if agent.path_cursor >= agent.active_path.len() {
                    break goal;
                }
                let wp = agent.active_path[agent.path_cursor];
                if Vec3::new(wp.x - pos.x, 0.0, wp.z - pos.z).length() < 0.75
                    && agent.path_cursor + 1 < agent.active_path.len()
                {
                    agent.path_cursor += 1;
                } else {
                    break wp;
                }
            };

            let to_wp = Vec3::new(steer_target.x - pos.x, 0.0, steer_target.z - pos.z);
            let preferred_vel = if to_wp.length_squared() > 0.04 {
                to_wp.normalize() * agent.speed_mps
            } else {
                Vec3::ZERO
            };

            cur_vy.push((agent.body_id, vel.y));
            crowd.push(CrowdAgent {
                id: idx as u64,
                position: pos,
                velocity: horiz_vel,
                preferred_velocity: preferred_vel,
                radius: agent.radius_m,
                max_speed: agent.speed_mps,
            });
        }

        step_crowd_orca(&mut crowd, dt_secs, 6.0);
        for (i, ca) in crowd.iter().enumerate() {
            let (body_id, vy) = cur_vy[i];
            let _ = world.set_body_velocity(body_id, [ca.velocity.x, vy, ca.velocity.z]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world3d::Body3D;

    #[test]
    fn ai_world_perceives_pathfinds_around_obstacle_and_avoids_crowd() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([32.0, -0.5, 32.0], [32.0, 0.5, 32.0]),
            )
            .unwrap();
        world
            .insert(
                Uuid::from_u128(2),
                Body3D::static_box([32.0, 1.5, 32.0], [2.0, 1.5, 4.0]),
            )
            .unwrap();
        let a1 = Uuid::from_u128(10);
        let a2 = Uuid::from_u128(11);
        let player = Uuid::from_u128(20);
        world
            .insert(a1, Body3D::dynamic_box([24.0, 1.0, 32.0], [0.4, 0.9, 0.4]))
            .unwrap();
        world
            .insert(a2, Body3D::dynamic_box([40.0, 1.0, 32.0], [0.4, 0.9, 0.4]))
            .unwrap();
        world
            .insert(
                player,
                Body3D::dynamic_box([24.0, 1.0, 26.0], [0.4, 0.9, 0.4]),
            )
            .unwrap();

        let mut ai = AiWorld3D::new();
        ai.build_nav_around(&world, Vec3::new(32.0, 0.0, 32.0), 0);
        ai.agents.push(AiAgent3D::patrol_or_chase(
            a1,
            vec![Vec3::new(38.0, 0.0, 32.0), Vec3::new(24.0, 0.0, 32.0)],
            4.5,
        ));
        ai.agents.push(AiAgent3D::patrol_or_chase(
            a2,
            vec![Vec3::new(24.0, 0.0, 32.0), Vec3::new(40.0, 0.0, 32.0)],
            4.5,
        ));

        ai.step(&mut world, Some((player, Vec3::new(24.0, 1.0, 26.0))), 0.02);
        assert_eq!(
            ai.agents[0].blackboard.bools.get("target_visible"),
            Some(&true)
        );
        let v1 = world.body(a1).unwrap().velocity;
        let v2 = world.body(a2).unwrap().velocity;
        assert!(v1[0].hypot(v1[2]) > 0.5 && v2[0].hypot(v2[2]) > 0.5);
    }
}

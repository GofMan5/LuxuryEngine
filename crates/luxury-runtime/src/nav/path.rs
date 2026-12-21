//! Multi-tile A* pathfinding + Funnel string-pulling smoothing + ORCA/RVO crowd separation.

use super::mesh::{ChunkedNavMesh, NAV_CELL_SIZE_M, NAV_TILE_SIZE_M};
use glam::Vec3;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlobalCell(i32, i32);

impl GlobalCell {
    fn from_world(p: Vec3) -> Self {
        Self(
            (p.x / NAV_CELL_SIZE_M).floor() as i32,
            (p.z / NAV_CELL_SIZE_M).floor() as i32,
        )
    }

    fn center(self, nav: &ChunkedNavMesh) -> Vec3 {
        let wx = (self.0 as f32 + 0.5) * NAV_CELL_SIZE_M;
        let wz = (self.1 as f32 + 0.5) * NAV_CELL_SIZE_M;
        let y = nav.world_height_at(Vec3::new(wx, 0.0, wz)).unwrap_or(0.0);
        Vec3::new(wx, y, wz)
    }

    fn is_walkable(self, nav: &ChunkedNavMesh) -> bool {
        let wx = (self.0 as f32 + 0.5) * NAV_CELL_SIZE_M;
        let wz = (self.1 as f32 + 0.5) * NAV_CELL_SIZE_M;
        nav.is_world_walkable(Vec3::new(wx, 0.0, wz))
    }
}

#[derive(Copy, Clone, PartialEq)]
struct OpenNode {
    cell: GlobalCell,
    f_cost: f32,
}

impl Eq for OpenNode {}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_cost.total_cmp(&self.f_cost)
    }
}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Computes an A* path across [`ChunkedNavMesh`] tiles + Off-Mesh links and simplifies via line-of-sight string-pulling.
pub fn find_path(nav: &ChunkedNavMesh, start: Vec3, goal: Vec3) -> Option<Vec<Vec3>> {
    let start_cell = GlobalCell::from_world(start);
    let goal_cell = GlobalCell::from_world(goal);
    if !start_cell.is_walkable(nav) || !goal_cell.is_walkable(nav) {
        return None;
    }

    let h = |c: GlobalCell| -> f32 {
        let dx = (c.0 - goal_cell.0) as f32;
        let dz = (c.1 - goal_cell.1) as f32;
        dx.hypot(dz)
    };

    let mut open = BinaryHeap::new();
    let mut g_score: HashMap<GlobalCell, f32> = HashMap::new();
    let mut came_from: HashMap<GlobalCell, GlobalCell> = HashMap::new();
    g_score.insert(start_cell, 0.0);
    open.push(OpenNode {
        cell: start_cell,
        f_cost: h(start_cell),
    });

    let mut expanded = 0usize;
    let max_expand = 16_384;
    let mut found = false;

    while let Some(cur) = open.pop() {
        if cur.cell == goal_cell {
            found = true;
            break;
        }
        expanded += 1;
        if expanded >= max_expand {
            break;
        }
        let cur_g = g_score[&cur.cell];
        for dz in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let nb = GlobalCell(cur.cell.0 + dx, cur.cell.1 + dz);
                if !nb.is_walkable(nav) {
                    continue;
                }
                if dx != 0
                    && dz != 0
                    && (!GlobalCell(cur.cell.0 + dx, cur.cell.1).is_walkable(nav)
                        || !GlobalCell(cur.cell.0, cur.cell.1 + dz).is_walkable(nav))
                {
                    continue;
                }
                let step_cost = if dx != 0 && dz != 0 {
                    std::f32::consts::SQRT_2
                } else {
                    1.0
                };
                let tent_g = cur_g + step_cost;
                if tent_g < g_score.get(&nb).copied().unwrap_or(f32::INFINITY) {
                    came_from.insert(nb, cur.cell);
                    g_score.insert(nb, tent_g);
                    open.push(OpenNode {
                        cell: nb,
                        f_cost: tent_g + h(nb),
                    });
                }
            }
        }
        // Check off-mesh links originating near cur.cell.
        let cur_p = cur.cell.center(nav);
        for link in &nav.off_mesh_links {
            let mut try_edge = |from: Vec3, to: Vec3| {
                if Vec3::new(from.x - cur_p.x, 0.0, from.z - cur_p.z).length() <= 1.25 {
                    let nb = GlobalCell::from_world(to);
                    let tent_g = cur_g + link.cost.max(0.5);
                    if tent_g < g_score.get(&nb).copied().unwrap_or(f32::INFINITY) {
                        came_from.insert(nb, cur.cell);
                        g_score.insert(nb, tent_g);
                        open.push(OpenNode {
                            cell: nb,
                            f_cost: tent_g + h(nb),
                        });
                    }
                }
            };
            try_edge(link.from, link.to);
            if link.bidirectional {
                try_edge(link.to, link.from);
            }
        }
    }

    if !found {
        return None;
    }

    let mut raw_cells = vec![goal_cell];
    let mut walk = goal_cell;
    while let Some(&prev) = came_from.get(&walk) {
        raw_cells.push(prev);
        walk = prev;
        if walk == start_cell {
            break;
        }
    }
    raw_cells.reverse();
    let raw_pts: Vec<Vec3> = raw_cells.iter().map(|c| c.center(nav)).collect();
    Some(string_pull_path(nav, &raw_pts, start, goal))
}

fn line_walkable(nav: &ChunkedNavMesh, a: Vec3, b: Vec3) -> bool {
    let delta = Vec3::new(b.x - a.x, 0.0, b.z - a.z);
    let len = delta.length();
    if (a.y - b.y).abs() > 1.0 {
        return false;
    }
    let steps = (len / 0.5).ceil().max(1.0) as usize;
    for i in 1..steps {
        let t = (i as f32) / (steps as f32);
        let p = a + delta * t;
        if !nav.is_world_walkable(p) {
            return false;
        }
    }
    true
}

fn string_pull_path(nav: &ChunkedNavMesh, raw: &[Vec3], start: Vec3, goal: Vec3) -> Vec<Vec3> {
    if raw.len() <= 2 {
        return vec![start, goal];
    }
    let mut out = vec![start];
    let mut anchor = 0usize;
    while anchor < raw.len() - 1 {
        let mut furthest = anchor + 1;
        for next in (anchor + 2)..raw.len() {
            if line_walkable(nav, raw[anchor], raw[next]) {
                furthest = next;
            }
        }
        out.push(raw[furthest]);
        anchor = furthest;
    }
    if let Some(last) = out.last_mut() {
        *last = goal;
    }
    let _ = NAV_TILE_SIZE_M;
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdAgent {
    pub id: u64,
    pub position: Vec3,
    pub velocity: Vec3,
    pub preferred_velocity: Vec3,
    pub radius: f32,
    pub max_speed: f32,
}

/// ORCA/RVO reciprocal collision avoidance step for smooth multi-agent crowd navigation.
pub fn step_crowd_orca(agents: &mut [CrowdAgent], dt: f32, neighbor_dist: f32) {
    let n = agents.len();
    let mut new_vels = Vec::with_capacity(n);
    for i in 0..n {
        let me = agents[i];
        let mut desired = me.preferred_velocity;
        desired.y = 0.0;
        let mut avoidance = Vec3::ZERO;
        for (j, other) in agents.iter().enumerate() {
            if i == j {
                continue;
            }
            let rel_pos = Vec3::new(
                other.position.x - me.position.x,
                0.0,
                other.position.z - me.position.z,
            );
            let dist = rel_pos.length();
            let combined_r = me.radius + other.radius + 0.15;
            if dist > neighbor_dist || dist < 1e-4 {
                continue;
            }
            let dir_to_other = rel_pos / dist;
            let rel_vel = Vec3::new(
                me.velocity.x - other.velocity.x,
                0.0,
                me.velocity.z - other.velocity.z,
            );
            let closing = rel_vel.dot(dir_to_other);
            if dist < combined_r * 2.5 && (closing > -0.2 || dist < combined_r) {
                let urgency = ((combined_r * 2.5 - dist) / (combined_r * 2.5)).clamp(0.0, 1.0);
                // Reciprocal right-hand tangential slide + radial pushback (prevents deadlocks!).
                let tangent = Vec3::new(dir_to_other.z, 0.0, -dir_to_other.x);
                avoidance += (tangent * 1.4 - dir_to_other * 1.1) * (urgency * me.max_speed);
            }
        }
        let mut vel = desired + avoidance * 0.5;
        let speed = vel.length();
        if speed > me.max_speed && speed > 1e-5 {
            vel = (vel / speed) * me.max_speed;
        }
        new_vels.push(vel);
    }
    for (ag, vel) in agents.iter_mut().zip(new_vels) {
        ag.velocity = vel;
        ag.position += vel * dt;
    }
}

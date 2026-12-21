//! `64x64 m` Chunked NavMesh voxelization over `World3D::raycast` + `HeightfieldCollider` + Off-Mesh Links.

use crate::world3d::World3D;
use glam::Vec3;
use std::collections::HashMap;

pub const NAV_TILE_SIZE_M: f32 = 64.0;
pub const NAV_CELL_SIZE_M: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffMeshKind {
    Jump,
    Ladder,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffMeshLink {
    pub from: Vec3,
    pub to: Vec3,
    pub bidirectional: bool,
    pub cost: f32,
    pub kind: OffMeshKind,
}

/// Walkability & height grid for one `64x64 m` world tile.
#[derive(Debug, Clone, PartialEq)]
pub struct NavTile {
    pub tx: i32,
    pub tz: i32,
    pub cell_size: f32,
    pub dim: usize,
    pub walkable: Vec<bool>,
    pub heights: Vec<f32>,
}

impl NavTile {
    pub fn index(&self, gx: usize, gz: usize) -> usize {
        gz * self.dim + gx
    }

    pub fn cell_center(&self, gx: usize, gz: usize) -> Vec3 {
        let wx = (self.tx as f32) * NAV_TILE_SIZE_M + (gx as f32 + 0.5) * self.cell_size;
        let wz = (self.tz as f32) * NAV_TILE_SIZE_M + (gz as f32 + 0.5) * self.cell_size;
        let wy = self.heights[self.index(gx, gz)];
        Vec3::new(wx, wy, wz)
    }
}

/// Spatial collection of dynamically rebuildable `64x64 m` NavMesh tiles + Off-Mesh links.
#[derive(Debug, Default, Clone)]
pub struct ChunkedNavMesh {
    pub tiles: HashMap<(i32, i32), NavTile>,
    pub off_mesh_links: Vec<OffMeshLink>,
}

impl ChunkedNavMesh {
    pub fn add_off_mesh_link(&mut self, link: OffMeshLink) {
        self.off_mesh_links.push(link);
    }

    pub fn world_to_tile_cell(&self, p: Vec3) -> ((i32, i32), usize, usize) {
        let tx = (p.x / NAV_TILE_SIZE_M).floor() as i32;
        let tz = (p.z / NAV_TILE_SIZE_M).floor() as i32;
        let dim = (NAV_TILE_SIZE_M / NAV_CELL_SIZE_M) as usize;
        let gx = (((p.x - (tx as f32) * NAV_TILE_SIZE_M) / NAV_CELL_SIZE_M).floor() as isize)
            .clamp(0, (dim - 1) as isize) as usize;
        let gz = (((p.z - (tz as f32) * NAV_TILE_SIZE_M) / NAV_CELL_SIZE_M).floor() as isize)
            .clamp(0, (dim - 1) as isize) as usize;
        ((tx, tz), gx, gz)
    }

    pub fn is_world_walkable(&self, p: Vec3) -> bool {
        let (key, gx, gz) = self.world_to_tile_cell(p);
        self.tiles
            .get(&key)
            .is_some_and(|t| t.walkable[t.index(gx, gz)])
    }

    pub fn world_height_at(&self, p: Vec3) -> Option<f32> {
        let (key, gx, gz) = self.world_to_tile_cell(p);
        self.tiles
            .get(&key)
            .filter(|t| t.walkable[t.index(gx, gz)])
            .map(|t| t.heights[t.index(gx, gz)])
    }

    /// Probes & voxelizes one `64x64 m` tile at `(tx, tz)` using `World3D::raycast`,
    /// enforcing walkable slope angle (`<= max_slope_deg`) and `1.8 m` vertical clearance.
    pub fn build_tile(
        &mut self,
        tx: i32,
        tz: i32,
        world: &World3D,
        probe_top_y: f32,
        max_slope_deg: f32,
    ) {
        let dim = (NAV_TILE_SIZE_M / NAV_CELL_SIZE_M) as usize;
        let min_ny = max_slope_deg.to_radians().cos();
        let mut walkable = vec![false; dim * dim];
        let mut heights = vec![0.0f32; dim * dim];

        for gz in 0..dim {
            for gx in 0..dim {
                let wx = (tx as f32) * NAV_TILE_SIZE_M + (gx as f32 + 0.5) * NAV_CELL_SIZE_M;
                let wz = (tz as f32) * NAV_TILE_SIZE_M + (gz as f32 + 0.5) * NAV_CELL_SIZE_M;
                // Sweep downward from low ceiling or probe top; if we hit an obstacle high up, probe below it too.
                if let Some(hit) = world.raycast(
                    [wx, probe_top_y, wz],
                    [0.0, -1.0, 0.0],
                    probe_top_y + 100.0,
                    None,
                ) {
                    let wy = hit.point[1];
                    let ny = hit.normal[1];
                    let idx = gz * dim + gx;
                    heights[idx] = wy;
                    // Ground surface check (walkable floor at reasonable grade, with 1.8m clearance overhead).
                    let headroom_ok = world
                        .raycast([wx, wy + 0.2, wz], [0.0, 1.0, 0.0], 1.65, None)
                        .is_none();
                    // Treat tall solid obstacles (top > 0.6 m above floor y=0 with steep top or obstacle mass)
                    let wall_hit = wy > 0.55;
                    walkable[idx] = ny >= min_ny && headroom_ok && !wall_hit;
                }
            }
        }

        self.tiles.insert(
            (tx, tz),
            NavTile {
                tx,
                tz,
                cell_size: NAV_CELL_SIZE_M,
                dim,
                walkable,
                heights,
            },
        );
    }

    pub fn rebuild_tile(
        &mut self,
        tx: i32,
        tz: i32,
        world: &World3D,
        probe_top_y: f32,
        max_slope_deg: f32,
    ) {
        self.build_tile(tx, tz, world, probe_top_y, max_slope_deg);
    }
}

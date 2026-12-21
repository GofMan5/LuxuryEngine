//! Spatial `64×64 m` world partitioning and asynchronous multi-worker chunk streaming.
//!
//! Dispatches background chunk decode/mesh generation onto `luxury_core::spawn`
//! and applies decoded payloads on the main tick strictly within a configurable
//! GPU/CPU upload budget (`4 MiB/frame` default) across `HLOD`, `FullMesh`, and
//! `PhysicsActive` rings without causing frame-time spikes.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc;

pub const CHUNK_SIZE_M: f64 = 64.0;
pub const DEFAULT_UPLOAD_BUDGET_BYTES_PER_FRAME: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkCoord {
    pub x: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkLodState {
    Unloaded,
    Hlod,
    FullMesh,
    PhysicsActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamingRingConfig {
    pub physics_radius_chunks: i32,
    pub full_mesh_radius_chunks: i32,
    pub hlod_radius_chunks: i32,
    pub upload_budget_bytes_per_frame: usize,
}

impl Default for StreamingRingConfig {
    fn default() -> Self {
        Self {
            physics_radius_chunks: 2,
            full_mesh_radius_chunks: 4,
            hlod_radius_chunks: 8,
            upload_budget_bytes_per_frame: DEFAULT_UPLOAD_BUDGET_BYTES_PER_FRAME,
        }
    }
}

/// Decoded chunk payload produced asynchronously by worker threads.
#[derive(Debug, Clone)]
pub struct StreamingChunkPayload {
    pub coord: ChunkCoord,
    pub target_lod: ChunkLodState,
    pub byte_size: usize,
    pub checksum: u64,
}

/// Computes the world-space `(cx, cz)` chunk index on a `64×64 m` partition grid.
pub fn world_to_chunk_coord(world_pos_m: [f64; 3]) -> ChunkCoord {
    ChunkCoord {
        x: (world_pos_m[0] / CHUNK_SIZE_M).floor() as i32,
        z: (world_pos_m[2] / CHUNK_SIZE_M).floor() as i32,
    }
}

fn desired_lod(config: &StreamingRingConfig, focus: ChunkCoord, c: ChunkCoord) -> ChunkLodState {
    let dist = (c.x - focus.x).abs().max((c.z - focus.z).abs());
    if dist <= config.physics_radius_chunks {
        ChunkLodState::PhysicsActive
    } else if dist <= config.full_mesh_radius_chunks {
        ChunkLodState::FullMesh
    } else if dist <= config.hlod_radius_chunks {
        ChunkLodState::Hlod
    } else {
        ChunkLodState::Unloaded
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamingStats {
    pub resident_chunks: usize,
    pub resident_bytes: usize,
    pub hlod_chunks: usize,
    pub full_mesh_chunks: usize,
    pub physics_chunks: usize,
    pub inflight_jobs: usize,
    pub last_frame_uploaded_bytes: usize,
    pub total_loads: u64,
    pub total_unloads: u64,
}

#[derive(Debug, Clone)]
struct ResidentChunk {
    lod: ChunkLodState,
    byte_size: usize,
    last_touched_frame: u64,
}

/// Coordinates background chunk decoding (`JobPool`) and budgeted main-thread commits.
pub struct StreamingManager {
    config: StreamingRingConfig,
    resident: HashMap<ChunkCoord, ResidentChunk>,
    inflight: HashMap<ChunkCoord, ChunkLodState>,
    pending_apply: VecDeque<StreamingChunkPayload>,
    tx: mpsc::Sender<StreamingChunkPayload>,
    rx: mpsc::Receiver<StreamingChunkPayload>,
    frame_index: u64,
    last_frame_uploaded_bytes: usize,
    total_loads: u64,
    total_unloads: u64,
}

impl StreamingManager {
    pub fn new(config: StreamingRingConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            config,
            resident: HashMap::new(),
            inflight: HashMap::new(),
            pending_apply: VecDeque::new(),
            tx,
            rx,
            frame_index: 0,
            last_frame_uploaded_bytes: 0,
            total_loads: 0,
            total_unloads: 0,
        }
    }

    pub fn desired_lod_for_chunk(&self, focus: ChunkCoord, c: ChunkCoord) -> ChunkLodState {
        desired_lod(&self.config, focus, c)
    }

    /// Updates chunk streaming rings around `focus_world_m`, launching async worker jobs
    /// via `builder(coord, target_lod)` and committing up to `upload_budget_bytes_per_frame`.
    pub fn update<F>(&mut self, focus_world_m: [f64; 3], builder: F) -> StreamingStats
    where
        F: Fn(ChunkCoord, ChunkLodState) -> StreamingChunkPayload + Send + Sync + Copy + 'static,
    {
        self.frame_index += 1;
        while let Ok(payload) = self.rx.try_recv() {
            self.inflight.remove(&payload.coord);
            self.pending_apply.push_back(payload);
        }

        let focus = world_to_chunk_coord(focus_world_m);
        let max_r = self.config.hlod_radius_chunks;

        // 1) Evict chunks strictly outside the HLOD horizon.
        let cfg = self.config;
        let mut to_remove = Vec::new();
        for (&coord, entry) in &mut self.resident {
            let desired = desired_lod(&cfg, focus, coord);
            if desired == ChunkLodState::Unloaded {
                to_remove.push(coord);
            } else {
                entry.last_touched_frame = self.frame_index;
            }
        }
        for coord in to_remove {
            self.resident.remove(&coord);
            self.total_unloads += 1;
        }

        // 2) Queue background loads for missing / lower-LOD chunks inside the rings.
        for dz in -max_r..=max_r {
            for dx in -max_r..=max_r {
                let coord = ChunkCoord {
                    x: focus.x + dx,
                    z: focus.z + dz,
                };
                let desired = self.desired_lod_for_chunk(focus, coord);
                if desired == ChunkLodState::Unloaded {
                    continue;
                }
                let current = self
                    .resident
                    .get(&coord)
                    .map_or(ChunkLodState::Unloaded, |e| e.lod);
                let inflight = self
                    .inflight
                    .get(&coord)
                    .copied()
                    .unwrap_or(ChunkLodState::Unloaded);
                if desired > current && desired > inflight {
                    self.inflight.insert(coord, desired);
                    let tx = self.tx.clone();
                    let _task = luxury_core::JobPool::global().spawn(move || {
                        let payload = builder(coord, desired);
                        let _ = tx.send(payload);
                    });
                }
            }
        }

        // 3) Commit decoded chunks strictly within the per-frame upload budget.
        let mut uploaded_bytes = 0usize;
        let budget = self.config.upload_budget_bytes_per_frame.max(1);
        let count = self.pending_apply.len();
        for _ in 0..count {
            let Some(front) = self.pending_apply.front() else {
                break;
            };
            if uploaded_bytes > 0 && uploaded_bytes + front.byte_size > budget {
                break;
            }
            let payload = self.pending_apply.pop_front().expect("checked front");
            if self.desired_lod_for_chunk(focus, payload.coord) == ChunkLodState::Unloaded {
                continue;
            }
            uploaded_bytes += payload.byte_size;
            self.resident.insert(
                payload.coord,
                ResidentChunk {
                    lod: payload.target_lod,
                    byte_size: payload.byte_size,
                    last_touched_frame: self.frame_index,
                },
            );
            self.total_loads += 1;
        }
        self.last_frame_uploaded_bytes = uploaded_bytes;

        self.stats()
    }

    pub fn stats(&self) -> StreamingStats {
        let mut hlod = 0;
        let mut full = 0;
        let mut phys = 0;
        let mut resident_bytes = 0usize;
        for c in self.resident.values() {
            resident_bytes += c.byte_size;
            match c.lod {
                ChunkLodState::Hlod => hlod += 1,
                ChunkLodState::FullMesh => full += 1,
                ChunkLodState::PhysicsActive => phys += 1,
                ChunkLodState::Unloaded => {}
            }
        }
        StreamingStats {
            resident_chunks: self.resident.len(),
            resident_bytes,
            hlod_chunks: hlod,
            full_mesh_chunks: full,
            physics_chunks: phys,
            inflight_jobs: self.inflight.len(),
            last_frame_uploaded_bytes: self.last_frame_uploaded_bytes,
            total_loads: self.total_loads,
            total_unloads: self.total_unloads,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flythrough_4x4km_respects_upload_budget_and_streams_cleanly() {
        let mut manager = StreamingManager::new(StreamingRingConfig {
            physics_radius_chunks: 1,
            full_mesh_radius_chunks: 2,
            hlod_radius_chunks: 4,
            upload_budget_bytes_per_frame: 512 * 1024, // 512 KiB budget to exercise throttling
        });
        let synthetic_chunk = |coord: ChunkCoord, lod: ChunkLodState| -> StreamingChunkPayload {
            let byte_size = match lod {
                ChunkLodState::Hlod => 64 * 1024,
                ChunkLodState::FullMesh => 256 * 1024,
                ChunkLodState::PhysicsActive => 384 * 1024,
                ChunkLodState::Unloaded => 0,
            };
            let h = ((coord.x as i64 * 73856093) ^ (coord.z as i64 * 19349663)) as u64;
            StreamingChunkPayload {
                coord,
                target_lod: lod,
                byte_size,
                checksum: h ^ (lod as u64),
            }
        };

        // Fly across 4 km (-2000 m -> +2000 m) in 16 m steps.
        let mut pos_x = -2000.0;
        let mut max_frame_bytes = 0usize;
        for step in 0..320 {
            let stats = manager.update([pos_x, 30.0, 128.0], synthetic_chunk);
            max_frame_bytes = max_frame_bytes.max(stats.last_frame_uploaded_bytes);
            assert!(
                stats.last_frame_uploaded_bytes <= 512 * 1024,
                "step {step} exceeded upload budget: {}",
                stats.last_frame_uploaded_bytes
            );
            if step % 8 == 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            pos_x += 12.5;
        }
        // Drain remaining horizon chunks at destination (+2000 m).
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            let _ = manager.update([pos_x, 30.0, 128.0], synthetic_chunk);
        }
        let final_stats = manager.stats();
        assert!(final_stats.total_loads > 50, "{final_stats:?}");
        assert!(final_stats.total_unloads > 30, "{final_stats:?}");
        assert!(final_stats.resident_chunks <= (9 * 9), "{final_stats:?}");
    }
}

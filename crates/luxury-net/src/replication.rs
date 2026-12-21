//! Spatial Interest Management (`SpatialAoiGrid` 64m cells + tier throttling)
//! and delta-compressed bit-packed entity snapshots relative to client `ack_tick`.

use crate::bitstream::{BitError, BitReader, BitWriter};
use glam::Quat;
use std::collections::HashMap;

pub const AOI_CELL_SIZE_M: f32 = 64.0;
const DIRTY_POS: u8 = 1 << 0;
const DIRTY_ROT: u8 = 1 << 1;
const DIRTY_VEL: u8 = 1 << 2;
const DIRTY_FLAGS: u8 = 1 << 3;
const DIRTY_HEALTH: u8 = 1 << 4;
const DIRTY_ANIM: u8 = 1 << 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetworkId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicationTier {
    Near,
    Mid,
    Far,
}

impl ReplicationTier {
    #[inline]
    pub const fn tick_interval(self) -> u64 {
        match self {
            Self::Near => 1,
            Self::Mid => 2,
            Self::Far => 5,
        }
    }
}

/// Canonical replicated entity snapshot state stored inside quantized 64 m spatial cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityNetState {
    pub id: NetworkId,
    pub cell: [i32; 3],
    pub local_pos: [f32; 3],
    pub rotation: Quat,
    pub velocity: [f32; 3],
    pub flags: u16,
    pub health_q8: u8,
    pub anim_state: u8,
}

impl EntityNetState {
    pub fn from_world_pos(
        id: NetworkId,
        world_pos: [f32; 3],
        rotation: Quat,
        velocity: [f32; 3],
        flags: u16,
        health_q8: u8,
        anim_state: u8,
    ) -> Self {
        let cx = (world_pos[0] / AOI_CELL_SIZE_M).floor() as i32;
        let cy = (world_pos[1] / AOI_CELL_SIZE_M).floor() as i32;
        let cz = (world_pos[2] / AOI_CELL_SIZE_M).floor() as i32;
        Self {
            id,
            cell: [cx, cy, cz],
            local_pos: [
                world_pos[0] - (cx as f32) * AOI_CELL_SIZE_M,
                world_pos[1] - (cy as f32) * AOI_CELL_SIZE_M,
                world_pos[2] - (cz as f32) * AOI_CELL_SIZE_M,
            ],
            rotation: if rotation.length_squared() > 1e-12 {
                rotation.normalize()
            } else {
                Quat::IDENTITY
            },
            velocity,
            flags,
            health_q8,
            anim_state,
        }
    }

    pub fn world_pos(&self) -> [f32; 3] {
        [
            (self.cell[0] as f32) * AOI_CELL_SIZE_M + self.local_pos[0],
            (self.cell[1] as f32) * AOI_CELL_SIZE_M + self.local_pos[1],
            (self.cell[2] as f32) * AOI_CELL_SIZE_M + self.local_pos[2],
        ]
    }
}

#[derive(Debug, Clone, Copy)]
struct AoiEntry {
    id: NetworkId,
    world_pos: [f32; 3],
}

/// Cell-based spatial hash partitioning for 100+ clients across 5000+ replicated entities.
#[derive(Debug, Default)]
pub struct SpatialAoiGrid {
    cells: HashMap<(i32, i32), Vec<AoiEntry>>,
}

impl SpatialAoiGrid {
    pub fn rebuild(&mut self, entities: &[EntityNetState]) {
        self.cells.clear();
        for e in entities {
            let world_pos = e.world_pos();
            self.cells
                .entry((e.cell[0], e.cell[2]))
                .or_default()
                .push(AoiEntry {
                    id: e.id,
                    world_pos,
                });
        }
    }

    /// Queries nearby relevant entities respecting distance tiers (`Near < 64m`, `Mid < 200m`, `Far <= max_radius`).
    pub fn query_client_aoi(
        &self,
        observer_pos: [f32; 3],
        max_radius_m: f32,
        tick: u64,
    ) -> Vec<(NetworkId, ReplicationTier)> {
        let cell_radius = (max_radius_m.max(AOI_CELL_SIZE_M) / AOI_CELL_SIZE_M).ceil() as i32;
        let ox = (observer_pos[0] / AOI_CELL_SIZE_M).floor() as i32;
        let oz = (observer_pos[2] / AOI_CELL_SIZE_M).floor() as i32;
        let max_sq = max_radius_m * max_radius_m;
        let mut out = Vec::new();
        for dz in -cell_radius..=cell_radius {
            for dx in -cell_radius..=cell_radius {
                let Some(bucket) = self.cells.get(&(ox + dx, oz + dz)) else {
                    continue;
                };
                for &AoiEntry { id, world_pos: wp } in bucket {
                    let rx = wp[0] - observer_pos[0];
                    let ry = wp[1] - observer_pos[1];
                    let rz = wp[2] - observer_pos[2];
                    let d2 = rx * rx + ry * ry + rz * rz;
                    if d2 > max_sq {
                        continue;
                    }
                    let tier = if d2 <= 64.0 * 64.0 {
                        ReplicationTier::Near
                    } else if d2 <= 200.0 * 200.0 {
                        ReplicationTier::Mid
                    } else {
                        ReplicationTier::Far
                    };
                    if tick.is_multiple_of(tier.tick_interval()) {
                        out.push((id, tier));
                    }
                }
            }
        }
        out.sort_unstable_by_key(|(id, _)| id.0);
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedDeltaEntry {
    pub id: NetworkId,
    pub mask: u8,
    pub cell: Option<[i32; 3]>,
    pub local_pos: Option<[f32; 3]>,
    pub rotation: Option<Quat>,
    pub velocity: Option<[f32; 3]>,
    pub flags: Option<u16>,
    pub health_q8: Option<u8>,
    pub anim_state: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSnapshot {
    pub tick: u64,
    pub updates: Vec<DecodedDeltaEntry>,
    pub despawns: Vec<NetworkId>,
}

/// Per-client delta snapshot compressor tracking acknowledged tick baselines.
#[derive(Debug, Default)]
pub struct ClientDeltaBaseline {
    history: HashMap<u64, HashMap<NetworkId, EntityNetState>>,
    latest_acked_tick: Option<u64>,
    sent_ids: Vec<NetworkId>,
}

impl ClientDeltaBaseline {
    pub fn record_sent(&mut self, tick: u64, states: &[EntityNetState]) {
        let map: HashMap<NetworkId, EntityNetState> = states.iter().map(|s| (s.id, *s)).collect();
        self.sent_ids = states.iter().map(|s| s.id).collect();
        self.history.insert(tick, map);
        while self.history.len() > 64 {
            if let Some(&oldest) = self.history.keys().min() {
                self.history.remove(&oldest);
            } else {
                break;
            }
        }
    }

    pub fn acknowledge_tick(&mut self, ack_tick: u64) {
        if self.history.contains_key(&ack_tick) {
            self.latest_acked_tick = Some(ack_tick);
        }
    }

    /// Encodes only entities/fields changed since `latest_acked_tick` + AOI despawns.
    pub fn encode_delta(&self, tick: u64, current: &[EntityNetState]) -> Vec<u8> {
        let base = self.latest_acked_tick.and_then(|t| self.history.get(&t));
        let mut updates = Vec::new();
        for &cur in current {
            let prev = base.and_then(|m| m.get(&cur.id));
            let mask = compute_dirty_mask(prev, &cur);
            if mask != 0 {
                updates.push((cur, mask));
            }
        }
        let mut despawns = Vec::new();
        if let Some(base_map) = base {
            for &old_id in base_map.keys() {
                if !current.iter().any(|c| c.id == old_id) {
                    despawns.push(old_id);
                }
            }
        }

        let mut w = BitWriter::with_capacity_bytes(32 + updates.len() * 18);
        w.write_var_u64(tick);
        w.write_var_u64(updates.len() as u64);
        w.write_var_u64(despawns.len() as u64);
        for (s, mask) in updates {
            w.write_var_u64(s.id.0);
            let _ = w.write_bits(u64::from(mask), 6);
            if (mask & DIRTY_POS) != 0 {
                w.write_i32(s.cell[0]);
                w.write_i32(s.cell[1]);
                w.write_i32(s.cell[2]);
                w.write_cell_pos_i24(s.local_pos, AOI_CELL_SIZE_M);
            }
            if (mask & DIRTY_ROT) != 0 {
                w.write_quat_smallest3(s.rotation);
            }
            if (mask & DIRTY_VEL) != 0 {
                for v in s.velocity {
                    let _ = w.write_f32_quantized(v, -128.0, 128.0, 14);
                }
            }
            if (mask & DIRTY_FLAGS) != 0 {
                w.write_u16(s.flags);
            }
            if (mask & DIRTY_HEALTH) != 0 {
                w.write_u8(s.health_q8);
            }
            if (mask & DIRTY_ANIM) != 0 {
                w.write_u8(s.anim_state);
            }
        }
        for id in despawns {
            w.write_var_u64(id.0);
        }
        w.into_bytes()
    }
}

pub fn decode_delta_snapshot(bytes: &[u8]) -> Result<DecodedSnapshot, BitError> {
    let mut r = BitReader::new(bytes);
    let tick = r.read_var_u64()?;
    let update_count = usize::try_from(r.read_var_u64()?).map_err(|_| BitError::BudgetExceeded)?;
    let despawn_count = usize::try_from(r.read_var_u64()?).map_err(|_| BitError::BudgetExceeded)?;
    if update_count > 16_384 || despawn_count > 16_384 {
        return Err(BitError::BudgetExceeded);
    }
    let mut updates = Vec::with_capacity(update_count);
    for _ in 0..update_count {
        let id = NetworkId(r.read_var_u64()?);
        let mask = r.read_bits(6)? as u8;
        let (cell, local_pos) = if (mask & DIRTY_POS) != 0 {
            let c = [r.read_i32()?, r.read_i32()?, r.read_i32()?];
            let p = r.read_cell_pos_i24(AOI_CELL_SIZE_M)?;
            (Some(c), Some(p))
        } else {
            (None, None)
        };
        let rotation = if (mask & DIRTY_ROT) != 0 {
            Some(r.read_quat_smallest3()?)
        } else {
            None
        };
        let velocity = if (mask & DIRTY_VEL) != 0 {
            Some([
                r.read_f32_quantized(-128.0, 128.0, 14)?,
                r.read_f32_quantized(-128.0, 128.0, 14)?,
                r.read_f32_quantized(-128.0, 128.0, 14)?,
            ])
        } else {
            None
        };
        let flags = if (mask & DIRTY_FLAGS) != 0 {
            Some(r.read_u16()?)
        } else {
            None
        };
        let health_q8 = if (mask & DIRTY_HEALTH) != 0 {
            Some(r.read_u8()?)
        } else {
            None
        };
        let anim_state = if (mask & DIRTY_ANIM) != 0 {
            Some(r.read_u8()?)
        } else {
            None
        };
        updates.push(DecodedDeltaEntry {
            id,
            mask,
            cell,
            local_pos,
            rotation,
            velocity,
            flags,
            health_q8,
            anim_state,
        });
    }
    let mut despawns = Vec::with_capacity(despawn_count);
    for _ in 0..despawn_count {
        despawns.push(NetworkId(r.read_var_u64()?));
    }
    Ok(DecodedSnapshot {
        tick,
        updates,
        despawns,
    })
}

fn compute_dirty_mask(prev: Option<&EntityNetState>, cur: &EntityNetState) -> u8 {
    let Some(p) = prev else {
        return DIRTY_POS | DIRTY_ROT | DIRTY_VEL | DIRTY_FLAGS | DIRTY_HEALTH | DIRTY_ANIM;
    };
    let mut mask = 0u8;
    if p.cell != cur.cell || (0..3).any(|i| (p.local_pos[i] - cur.local_pos[i]).abs() > 2e-3) {
        mask |= DIRTY_POS;
    }
    if p.rotation.angle_between(cur.rotation) > 2e-3 {
        mask |= DIRTY_ROT;
    }
    if (0..3).any(|i| (p.velocity[i] - cur.velocity[i]).abs() > 2e-2) {
        mask |= DIRTY_VEL;
    }
    if p.flags != cur.flags {
        mask |= DIRTY_FLAGS;
    }
    if p.health_q8 != cur.health_q8 {
        mask |= DIRTY_HEALTH;
    }
    if p.anim_state != cur.anim_state {
        mask |= DIRTY_ANIM;
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn replication_100_players_5000_entities_budget_and_delta_aoi() {
        let mut world_entities = Vec::with_capacity(5000);
        for i in 0..5000u64 {
            // Distributed evenly over a 2 km x 2 km grid (every ~28 m).
            let gx = ((i % 70) as f32) * 28.0 - 1000.0;
            let gz = ((i / 70) as f32) * 28.0 - 1000.0;
            world_entities.push(EntityNetState::from_world_pos(
                NetworkId(i + 1),
                [gx, 0.0, gz],
                Quat::IDENTITY,
                [0.0; 3],
                0,
                255,
                0,
            ));
        }
        let mut grid = SpatialAoiGrid::default();
        grid.rebuild(&world_entities);

        let mut baselines: Vec<ClientDeltaBaseline> =
            (0..100).map(|_| ClientDeltaBaseline::default()).collect();
        let state_by_id: HashMap<NetworkId, EntityNetState> =
            world_entities.iter().map(|s| (s.id, *s)).collect();

        // Prime initial snapshot & ack for 100 spread-out clients.
        for (c_idx, baseline) in baselines.iter_mut().enumerate() {
            let cx = ((c_idx % 10) as f32 - 5.0) * 180.0;
            let cz = ((c_idx / 10) as f32 - 5.0) * 180.0;
            let aoi = grid.query_client_aoi([cx, 0.0, cz], 220.0, 0);
            let subset: Vec<EntityNetState> = aoi.iter().map(|(id, _)| state_by_id[id]).collect();
            let _full = baseline.encode_delta(0, &subset);
            baseline.record_sent(0, &subset);
            baseline.acknowledge_tick(0);
        }

        // Move only ~2% of entities (e.g., 100 active nearby actors) on tick 1.
        for e in world_entities.iter_mut().take(100) {
            let mut wp = e.world_pos();
            wp[0] += 0.25;
            *e = EntityNetState::from_world_pos(e.id, wp, e.rotation, [1.5, 0.0, 0.0], 0, 255, 1);
        }
        grid.rebuild(&world_entities);
        let updated_map: HashMap<NetworkId, EntityNetState> =
            world_entities.iter().map(|s| (s.id, *s)).collect();

        let t0 = Instant::now();
        let mut total_delta_bytes = 0usize;
        for (c_idx, baseline) in baselines.iter_mut().enumerate() {
            let cx = ((c_idx % 10) as f32 - 5.0) * 180.0;
            let cz = ((c_idx / 10) as f32 - 5.0) * 180.0;
            let aoi = grid.query_client_aoi([cx, 0.0, cz], 220.0, 1);
            let subset: Vec<EntityNetState> = aoi.iter().map(|(id, _)| updated_map[id]).collect();
            let delta = baseline.encode_delta(1, &subset);
            total_delta_bytes += delta.len();
            let decoded = decode_delta_snapshot(&delta).unwrap();
            assert_eq!(decoded.tick, 1);
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let avg_bytes_per_client_tick = (total_delta_bytes as f64) / 100.0;
        let bytes_per_sec_30hz = avg_bytes_per_client_tick * 30.0;
        assert!(
            bytes_per_sec_30hz < 30_000.0,
            "avg bandwidth {bytes_per_sec_30hz} B/s exceeded 30 KB/s target"
        );
        assert!(
            elapsed_ms < 50.0,
            "100-client delta serialize took {elapsed_ms:.2} ms"
        );
    }
}

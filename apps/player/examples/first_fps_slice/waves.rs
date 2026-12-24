//! Wave spawner state machine (`Wave 1 -> Wave 2 -> Wave 3 -> Victory`).
//!
//! Selects spawn points away from the player's immediate sightline/position,
//! inserts a short breather between waves, and triggers inter-wave medkit respawns.

use luxury_runtime::Vec3;

pub const TOTAL_WAVES: u32 = 3;
pub const INTER_WAVE_BREATHER_SECS: f32 = 2.0;

/// Four flank/corner spawn points tucked behind perimeter cover pillars.
pub const ENEMY_SPAWN_POINTS: [[f32; 3]; 4] = [
    [-8.5, 0.92, -8.5],
    [8.5, 0.92, -8.5],
    [-8.5, 0.92, -1.5],
    [8.5, 0.92, -1.5],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveAction {
    None,
    SpawnWave { wave: u32, count: usize },
    Victory,
}

#[derive(Debug, Clone)]
pub struct WaveSpawner {
    pub current_wave: u32,
    pub between_timer: f32,
    pub enemies_killed_total: u32,
    pub pending_medkit: bool,
    spawn_cursor: usize,
}

impl Default for WaveSpawner {
    fn default() -> Self {
        Self::new()
    }
}

impl WaveSpawner {
    pub fn new() -> Self {
        Self {
            current_wave: 1,
            between_timer: 0.0,
            enemies_killed_total: 0,
            pending_medkit: false,
            spawn_cursor: 0,
        }
    }

    pub fn reset(&mut self) {
        self.current_wave = 1;
        self.between_timer = 0.0;
        self.enemies_killed_total = 0;
        self.pending_medkit = false;
        self.spawn_cursor = 0;
    }

    pub fn enemy_count_for_wave(wave: u32) -> usize {
        match wave {
            1 => 3,
            2 => 4,
            _ => 5,
        }
    }

    pub fn record_kill(&mut self) {
        self.enemies_killed_total = self.enemies_killed_total.saturating_add(1);
    }

    /// Advances wave progression when all living enemies in the current wave are dead.
    pub fn tick(&mut self, dt: f32, living_enemies: usize) -> WaveAction {
        if living_enemies > 0 {
            self.between_timer = 0.0;
            return WaveAction::None;
        }
        if self.current_wave >= TOTAL_WAVES {
            return WaveAction::Victory;
        }
        if self.between_timer <= 0.0 {
            self.between_timer = INTER_WAVE_BREATHER_SECS;
            self.pending_medkit = true;
            return WaveAction::None;
        }
        self.between_timer = (self.between_timer - dt).max(0.0);
        if self.between_timer <= 0.0 {
            self.current_wave = self.current_wave.saturating_add(1);
            return WaveAction::SpawnWave {
                wave: self.current_wave,
                count: Self::enemy_count_for_wave(self.current_wave),
            };
        }
        WaveAction::None
    }

    /// Picks a spawn point that stays away from the player (minimum 7 m preference).
    pub fn next_spawn_pos(&mut self, player_pos: Vec3, slot_offset: usize) -> [f32; 3] {
        let base_idx = self.spawn_cursor.wrapping_add(slot_offset);
        self.spawn_cursor = self.spawn_cursor.wrapping_add(1);
        let mut best_pos = ENEMY_SPAWN_POINTS[base_idx % ENEMY_SPAWN_POINTS.len()];
        let mut best_dist = -1.0_f32;
        for step in 0..ENEMY_SPAWN_POINTS.len() {
            let candidate = ENEMY_SPAWN_POINTS[(base_idx + step) % ENEMY_SPAWN_POINTS.len()];
            let dx = candidate[0] - player_pos.x;
            let dz = candidate[2] - player_pos.z;
            let d = (dx * dx + dz * dz).sqrt();
            if d >= 7.0 {
                // Slight spread so multiple enemies in the same wave never overlap at spawn.
                let angle = slot_offset as f32 * 1.4;
                return [
                    (candidate[0] + angle.cos() * 0.65).clamp(-10.0, 10.0),
                    candidate[1],
                    (candidate[2] + angle.sin() * 0.65).clamp(-10.0, 10.0),
                ];
            }
            if d > best_dist {
                best_dist = d;
                best_pos = candidate;
            }
        }
        best_pos
    }
}

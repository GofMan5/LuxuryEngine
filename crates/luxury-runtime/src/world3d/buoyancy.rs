//! Synchronized Gerstner wave heightfield evaluation and 6-DOF Archimedes buoyancy +
//! hydrodynamic linear/angular damping for rigid bodies and boats.

use super::body::Body3D;
use crate::Vec3;
use glam::Mat3;
use luxury_scene::{ColliderShape3D, Uuid, WaterVolumeDocument};

pub const WATER_DENSITY_KG_M3: f32 = 1025.0;

/// 4-octave wave directions shared identically between CPU `buoyancy.rs` and GPU `water.wgsl`.
pub const GERSTNER_OCTAVES: [([f32; 2], f32, f32); 4] = [
    ([0.85, 0.52], 0.50, 1.00),
    ([-0.62, 0.78], 0.25, 0.55),
    ([0.35, -0.93], 0.15, 0.31),
    ([-0.91, -0.41], 0.10, 0.18),
];

/// Runtime buoyant water volume built from [`WaterVolumeDocument`].
#[derive(Debug, Clone, PartialEq)]
pub struct WaterVolumeRuntime {
    pub id: Uuid,
    pub is_ocean: bool,
    pub level_y: f32,
    pub center_xz: [f32; 2],
    pub half_extents_xz: [f32; 2],
    pub wave_amplitude: f32,
    pub wave_wavelength: f32,
    pub wave_speed: f32,
    pub water_density_kg_m3: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
}

impl WaterVolumeRuntime {
    pub fn from_document(doc: &WaterVolumeDocument, world_offset_m: [f64; 3]) -> Self {
        Self {
            id: doc.id,
            is_ocean: doc.is_ocean,
            level_y: (f64::from(doc.level_y) - world_offset_m[1]) as f32,
            center_xz: [
                (f64::from(doc.center_xz[0]) - world_offset_m[0]) as f32,
                (f64::from(doc.center_xz[1]) - world_offset_m[2]) as f32,
            ],
            half_extents_xz: doc.half_extents_xz,
            wave_amplitude: doc.wave_amplitude,
            wave_wavelength: doc.wave_wavelength.max(0.5),
            wave_speed: doc.wave_speed,
            water_density_kg_m3: WATER_DENSITY_KG_M3,
            linear_drag: 2.2,
            angular_drag: 2.6,
        }
    }

    pub fn recenter(&mut self, shift: [f32; 3]) {
        self.center_xz[0] -= shift[0];
        self.center_xz[1] -= shift[2];
        self.level_y -= shift[1];
    }

    #[inline]
    pub fn contains_xz(&self, x: f32, z: f32) -> bool {
        if self.is_ocean {
            return true;
        }
        (x - self.center_xz[0]).abs() <= self.half_extents_xz[0]
            && (z - self.center_xz[1]).abs() <= self.half_extents_xz[1]
    }

    /// Evaluates the exact synchronized 4-octave Gerstner surface elevation at `(x, z, time_secs)`.
    pub fn surface_height(&self, x: f32, z: f32, time_secs: f32) -> f32 {
        eval_gerstner_wave_height(
            x,
            z,
            time_secs,
            self.level_y,
            self.wave_amplitude,
            self.wave_wavelength,
            self.wave_speed,
        )
    }
}

/// Evaluates the exact 4-octave Gerstner vertical displacement around `base_y`.
pub fn eval_gerstner_wave_height(
    x: f32,
    z: f32,
    time_secs: f32,
    base_y: f32,
    amplitude: f32,
    wavelength: f32,
    speed: f32,
) -> f32 {
    if amplitude <= 0.0 || wavelength <= 1e-4 {
        return base_y;
    }
    let tau = std::f32::consts::TAU;
    let mut y = base_y;
    for (dir, amp_ratio, len_ratio) in GERSTNER_OCTAVES {
        let wl = (wavelength * len_ratio).max(0.25);
        let k = tau / wl;
        let phase = k * (dir[0] * x + dir[1] * z) + time_secs * speed * k.sqrt();
        y += amplitude * amp_ratio * phase.sin();
    }
    y
}

/// Applies multi-point Archimedes upward buoyancy + restoring torque and hydrodynamic
/// drag to every active dynamic body overlapping `waters`.
pub fn apply_buoyancy_forces(
    entries: &mut [(Uuid, Body3D)],
    char_id: Option<Uuid>,
    waters: &[WaterVolumeRuntime],
    water_time_secs: f32,
    gravity: f32,
    dt: f32,
) {
    if waters.is_empty() || dt <= 0.0 {
        return;
    }
    for (id, body) in entries.iter_mut() {
        if !body.active || !body.dynamic || Some(*id) == char_id || body.inv_mass <= 0.0 {
            continue;
        }
        let pos = Vec3::from(body.position);
        let Some(water) = waters.iter().find(|w| w.contains_xz(pos.x, pos.z)) else {
            continue;
        };

        let eff = body.effective_half_extents();
        let body_height = (eff[1] * 2.0).max(0.05);
        let vol_m3 = match body.shape {
            ColliderShape3D::Sphere => {
                let r = eff[0].max(eff[1]).max(eff[2]);
                (4.0 / 3.0) * std::f32::consts::PI * r * r * r
            }
            ColliderShape3D::Capsule => {
                let r = eff[0].max(eff[2]);
                let cyl = (eff[1] - r).max(0.0) * 2.0;
                std::f32::consts::PI * r * r * cyl + (4.0 / 3.0) * std::f32::consts::PI * r * r * r
            }
            ColliderShape3D::Box => 8.0 * eff[0] * eff[1] * eff[2],
        };
        let total_buoy_force_y = water.water_density_kg_m3 * gravity * vol_m3;

        // Sample 4 lower/mid buoyancy hull points for realistic wave pitch/roll torque.
        let axes = Mat3::from_quat(body.rotation);
        let offsets = [
            axes.x_axis * (-eff[0] * 0.65) + axes.z_axis * (-eff[2] * 0.65),
            axes.x_axis * (eff[0] * 0.65) + axes.z_axis * (-eff[2] * 0.65),
            axes.x_axis * (-eff[0] * 0.65) + axes.z_axis * (eff[2] * 0.65),
            axes.x_axis * (eff[0] * 0.65) + axes.z_axis * (eff[2] * 0.65),
        ];

        let mut total_submerged = 0.0_f32;
        let mut net_dv = Vec3::ZERO;
        let mut net_dw = Vec3::ZERO;
        let inv_i = body.inv_inertia_world();
        let sample_force = total_buoy_force_y * 0.25;

        for offset in offsets {
            let sp = pos + offset;
            let wave_y = water.surface_height(sp.x, sp.z, water_time_secs);
            let bottom_y = sp.y - eff[1];
            let sub_depth = (wave_y - bottom_y).clamp(0.0, body_height);
            let frac = sub_depth / body_height;
            if frac <= 0.0 {
                continue;
            }
            total_submerged += frac * 0.25;
            let impulse = Vec3::Y * (sample_force * frac * dt);
            net_dv += impulse * body.inv_mass;
            if !body.angular_locked {
                net_dw += inv_i * offset.cross(impulse);
            }
        }

        if total_submerged > 0.0 {
            body.wake();
            let lin_damp = (1.0 - water.linear_drag * total_submerged * dt).clamp(0.25, 1.0);
            let ang_damp = (1.0 - water.angular_drag * total_submerged * dt).clamp(0.25, 1.0);
            let v = (Vec3::from(body.velocity) + net_dv) * lin_damp;
            body.velocity = v.to_array();
            if !body.angular_locked {
                let w = (Vec3::from(body.angular_velocity) + net_dw) * ang_damp;
                body.angular_velocity = w.to_array();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Material3D, Move3D, World3D};
    use super::*;
    use std::time::Duration;

    #[test]
    fn buoyant_wood_crate_floats_and_steel_cube_sinks_in_gerstner_water() {
        let mut world = World3D::new();
        let wood_id = Uuid::from_u128(1);
        let steel_id = Uuid::from_u128(2);

        let wood =
            Body3D::dynamic_box([-3.0, -0.3, 0.0], [0.5, 0.5, 0.5]).with_material(Material3D::WOOD); // ~650 kg/m^3 < 1025 kg/m^3 -> floats!
        let steel =
            Body3D::dynamic_box([3.0, -0.3, 0.0], [0.5, 0.5, 0.5]).with_material(Material3D::STEEL); // ~7850 kg/m^3 > 1025 kg/m^3 -> sinks!
        world.insert(wood_id, wood).unwrap();
        world.insert(steel_id, steel).unwrap();

        world.set_waters(vec![WaterVolumeRuntime {
            id: Uuid::from_u128(99),
            is_ocean: true,
            level_y: 0.0,
            center_xz: [0.0, 0.0],
            half_extents_xz: [100.0, 100.0],
            wave_amplitude: 0.35,
            wave_wavelength: 12.0,
            wave_speed: 2.0,
            water_density_kg_m3: WATER_DENSITY_KG_M3,
            linear_drag: 2.2,
            angular_drag: 2.6,
        }]);

        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..180 {
            world.step(dt, Move3D::default()).unwrap();
        }
        let wood_after = world.body(wood_id).unwrap();
        let steel_after = world.body(steel_id).unwrap();
        assert!(
            wood_after.position[1] > -0.4 && wood_after.position[1] < 0.8,
            "wood crate should float near surface y={}",
            wood_after.position[1]
        );
        assert!(
            steel_after.position[1] < -5.0,
            "steel cube should sink under gravity y={}",
            steel_after.position[1]
        );
    }
}

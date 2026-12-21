//! SI exterior & terminal ballistics: gravity drop, quadratic aerodynamic drag, wind drift,
//! swept segment raycasting, grazing ricochet, and reverse-ray material penetration thickness.

use super::{World3D, materials::Material3D};
use crate::Vec3;
use luxury_scene::Uuid;

/// Physical projectile characteristics in SI units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileSpec {
    pub mass_kg: f32,
    pub caliber_m: f32,
    pub drag_coeff: f32,
    pub penetration_power: f32,
    pub ricochet_max_deg: f32,
}

impl ProjectileSpec {
    /// High-velocity intermediate rifle round (`5.56x45mm`, 4 g).
    pub const RIFLE_556: Self = Self {
        mass_kg: 0.004,
        caliber_m: 0.00556,
        drag_coeff: 0.295,
        penetration_power: 1.65,
        ricochet_max_deg: 20.0,
    };

    /// Heavy rifle round (`7.62x39mm`, 8 g).
    pub const RIFLE_762: Self = Self {
        mass_kg: 0.008,
        caliber_m: 0.00762,
        drag_coeff: 0.34,
        penetration_power: 2.35,
        ricochet_max_deg: 18.0,
    };

    /// Subsonic pistol round (`9x19mm`, 8 g).
    pub const PISTOL_9MM: Self = Self {
        mass_kg: 0.008,
        caliber_m: 0.009,
        drag_coeff: 0.42,
        penetration_power: 0.55,
        ricochet_max_deg: 25.0,
    };
}

/// Active projectile tracked across sub-stepped ballistic simulation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileState {
    pub id: u64,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub spec: ProjectileSpec,
    pub age_secs: f32,
    pub max_lifetime_secs: f32,
    pub ignore_body: Option<Uuid>,
}

/// Recorded terminal ballistic event (stop, penetration exit, or ricochet).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallisticHit {
    pub projectile_id: u64,
    pub body_id: Uuid,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub impact_speed_mps: f32,
    pub impact_energy_j: f32,
    pub penetrated: bool,
    pub ricocheted: bool,
    pub thickness_m: f32,
}

/// Multi-projectile SI ballistics integrator with swept penetration and impulse transfer.
#[derive(Debug, Clone, Default)]
pub struct BallisticSystem {
    pub projectiles: Vec<ProjectileState>,
    next_id: u64,
}

impl BallisticSystem {
    pub fn spawn(
        &mut self,
        origin: [f32; 3],
        velocity: [f32; 3],
        spec: ProjectileSpec,
        ignore_body: Option<Uuid>,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.projectiles.push(ProjectileState {
            id,
            position: origin,
            velocity,
            spec,
            age_secs: 0.0,
            max_lifetime_secs: 8.0,
            ignore_body,
        });
        id
    }

    pub fn recenter(&mut self, shift: [f32; 3]) {
        for p in &mut self.projectiles {
            p.position[0] -= shift[0];
            p.position[1] -= shift[1];
            p.position[2] -= shift[2];
        }
    }

    /// Advances all live projectiles by `dt` seconds with quadratic drag, wind drift,
    /// gravity drop, swept raycast hit resolution, ricochet, penetration, and physical impulse.
    pub fn step(&mut self, world: &mut World3D, wind_mps: [f32; 3], dt: f32) -> Vec<BallisticHit> {
        let mut hits = Vec::new();
        if dt <= 0.0 || self.projectiles.is_empty() {
            return hits;
        }
        let g = world.gravity;
        let rho = world.air_density;
        let wind = Vec3::from(wind_mps);

        let mut kept = Vec::with_capacity(self.projectiles.len());
        let batch = std::mem::take(&mut self.projectiles);
        for mut proj in batch {
            proj.age_secs += dt;
            if proj.age_secs > proj.max_lifetime_secs {
                continue;
            }
            let substeps = 2;
            let sub_dt = dt / (substeps as f32);
            let mut alive = true;
            let area = std::f32::consts::FRAC_PI_4 * proj.spec.caliber_m * proj.spec.caliber_m;
            let drag_factor =
                (0.5 * rho * proj.spec.drag_coeff * area) / proj.spec.mass_kg.max(1e-5);

            for _ in 0..substeps {
                let mut pos = Vec3::from(proj.position);
                let mut vel = Vec3::from(proj.velocity);
                let rel_v = vel - wind;
                let rel_speed = rel_v.length();
                let accel = Vec3::new(0.0, -g, 0.0) - rel_v * (drag_factor * rel_speed);
                vel += accel * sub_dt;
                let next_pos = pos + vel * sub_dt;
                let seg = next_pos - pos;
                let seg_len = seg.length();
                if seg_len <= 1e-6 {
                    pos = next_pos;
                    proj.position = pos.to_array();
                    proj.velocity = vel.to_array();
                    continue;
                }
                let unit_dir = seg / seg_len;
                let Some(hit) = world.raycast(
                    pos.to_array(),
                    unit_dir.to_array(),
                    seg_len,
                    proj.ignore_body,
                ) else {
                    proj.position = next_pos.to_array();
                    proj.velocity = vel.to_array();
                    continue;
                };

                let impact_speed = vel.length();
                let impact_energy = 0.5 * proj.spec.mass_kg * impact_speed * impact_speed;
                let normal = Vec3::from(hit.normal).normalize_or_zero();
                let hit_pt = Vec3::from(hit.point);
                let mat = world
                    .body(hit.body_id)
                    .map_or(Material3D::CONCRETE, |b| b.material);

                // Transfer linear/angular impulse at exact surface impact point.
                let _ = world.apply_impulse_at_point_ns(
                    hit.body_id,
                    (vel * (proj.spec.mass_kg * 0.85)).to_array(),
                    hit.point,
                );

                // Angle from surface plane (0 deg = parallel grazing, 90 deg = perpendicular hit).
                let cos_inc = unit_dir.dot(-normal).abs().clamp(0.0, 1.0);
                let angle_deg = (1.0 - cos_inc * cos_inc).sqrt().atan2(cos_inc);
                let grazing_deg = 90.0 - angle_deg.to_degrees();
                if mat.density_kg_m3 >= 2000.0 && grazing_deg <= proj.spec.ricochet_max_deg {
                    let reflected = vel - normal * (2.0 * vel.dot(normal));
                    let new_vel = reflected * 0.72;
                    proj.velocity = new_vel.to_array();
                    proj.position = (hit_pt + normal * 0.02).to_array();
                    hits.push(BallisticHit {
                        projectile_id: proj.id,
                        body_id: hit.body_id,
                        point: hit.point,
                        normal: hit.normal,
                        impact_speed_mps: impact_speed,
                        impact_energy_j: impact_energy,
                        penetrated: false,
                        ricocheted: true,
                        thickness_m: 0.0,
                    });
                    continue;
                }

                // Reverse-ray thickness probe across the struck body for material penetration.
                let max_probe = 3.0_f32;
                let rev_origin = hit_pt + unit_dir * max_probe;
                let thickness_m = world
                    .raycast_single_body(
                        hit.body_id,
                        rev_origin.to_array(),
                        (-unit_dir).to_array(),
                        max_probe,
                    )
                    .map_or(0.25, |exit_hit| (max_probe - exit_hit.distance).max(0.02));
                let material_resistance = (mat.density_kg_m3 / 650.0).max(0.4);
                let pen_cost = thickness_m * material_resistance;

                if impact_speed > 80.0 && proj.spec.penetration_power > pen_cost {
                    let retain = ((proj.spec.penetration_power - pen_cost)
                        / proj.spec.penetration_power)
                        .clamp(0.15, 0.92);
                    proj.spec.penetration_power -= pen_cost;
                    let exit_vel = unit_dir * (impact_speed * retain.sqrt());
                    proj.velocity = exit_vel.to_array();
                    proj.position = (hit_pt + unit_dir * (thickness_m + 0.02)).to_array();
                    proj.ignore_body = Some(hit.body_id);
                    hits.push(BallisticHit {
                        projectile_id: proj.id,
                        body_id: hit.body_id,
                        point: hit.point,
                        normal: hit.normal,
                        impact_speed_mps: impact_speed,
                        impact_energy_j: impact_energy,
                        penetrated: true,
                        ricocheted: false,
                        thickness_m,
                    });
                } else {
                    hits.push(BallisticHit {
                        projectile_id: proj.id,
                        body_id: hit.body_id,
                        point: hit.point,
                        normal: hit.normal,
                        impact_speed_mps: impact_speed,
                        impact_energy_j: impact_energy,
                        penetrated: false,
                        ricocheted: false,
                        thickness_m,
                    });
                    alive = false;
                    break;
                }
            }
            if alive && proj.velocity.iter().map(|v| v * v).sum::<f32>() > 25.0 {
                kept.push(proj);
            }
        }
        self.projectiles = kept;
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Body3D, Material3D, Move3D};
    use super::*;
    use std::time::Duration;

    #[test]
    fn ballistics_drop_wind_wood_penetration_and_steel_ricochet() {
        let mut world = World3D::new();
        let wood_plank = Uuid::from_u128(1);
        let target_crate = Uuid::from_u128(2);
        let steel_plate = Uuid::from_u128(3);

        world
            .insert(
                wood_plank,
                Body3D::static_box([0.0, 2.0, -10.0], [3.0, 2.0, 0.15])
                    .with_material(Material3D::WOOD),
            )
            .unwrap();
        world
            .insert(
                target_crate,
                Body3D::dynamic_box([0.0, 2.0, -14.0], [1.5, 1.5, 0.5])
                    .with_material(Material3D::CONCRETE),
            )
            .unwrap();
        world
            .insert(
                steel_plate,
                Body3D::static_box([20.0, 0.0, 0.0], [5.0, 0.1, 5.0])
                    .with_material(Material3D::STEEL),
            )
            .unwrap();

        let mut ballistics = BallisticSystem::default();
        // Shot 1: 7.62 through 0.30m wood plank -> penetrates & hits dynamic target crate behind!
        let _s1 = ballistics.spawn(
            [0.0, 2.0, 0.0],
            [0.0, 0.0, -720.0],
            ProjectileSpec::RIFLE_762,
            None,
        );
        // Shot 2: Shallow 10 deg grazing angle onto steel plate -> ricochets upward!
        let s2 = ballistics.spawn(
            [17.0, 0.5, 0.0],
            [200.0, -35.0, 0.0],
            ProjectileSpec::PISTOL_9MM,
            None,
        );

        let mut all_hits = Vec::new();
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..8 {
            all_hits.extend(ballistics.step(&mut world, [6.0, 0.0, 0.0], dt.as_secs_f32()));
            world.step(dt, Move3D::default()).unwrap();
        }

        assert!(
            all_hits
                .iter()
                .any(|h| h.body_id == wood_plank && h.penetrated),
            "7.62 should penetrate 0.30m wood plank: {all_hits:?}"
        );
        assert!(
            all_hits.iter().any(|h| h.body_id == target_crate),
            "penetrating bullet should strike target crate behind plank: {all_hits:?}"
        );
        assert!(
            all_hits
                .iter()
                .any(|h| h.projectile_id == s2 && h.ricocheted),
            "shallow shot on steel should ricochet: {all_hits:?}"
        );
    }
}

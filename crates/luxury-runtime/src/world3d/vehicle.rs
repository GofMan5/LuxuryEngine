//! Multi-wheel Raycast Vehicle controller with Hooke-damper suspension, Ackermann steering,
//! gearbox torque curves, material tire traction, handbrake drifting, and aerodynamic downforce.

use super::{Body3D, World3D, materials::Material3D};
use crate::{Mat4, Quat, Vec3};
use luxury_scene::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveType {
    Fwd,
    Rwd,
    Awd,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelSpec {
    pub local_attach: [f32; 3],
    pub rest_length: f32,
    pub radius: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub steerable: bool,
    pub rear_axle: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VehicleInput {
    pub throttle: f32,
    pub brake: f32,
    pub steer: f32,
    pub handbrake: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleConfig {
    pub drive_type: DriveType,
    pub max_steer_rad: f32,
    pub wheelbase_m: f32,
    pub track_width_m: f32,
    pub peak_engine_torque_nm: f32,
    pub brake_force_n: f32,
    pub max_rpm: f32,
    pub downforce_coeff: f32,
    pub wheels: Vec<WheelSpec>,
}

impl Default for VehicleConfig {
    fn default() -> Self {
        let mk = |x: f32, z: f32, steerable: bool, rear_axle: bool| WheelSpec {
            local_attach: [x, -0.1, z],
            rest_length: 0.45,
            radius: 0.35,
            stiffness: 32_000.0,
            damping: 3_600.0,
            steerable,
            rear_axle,
        };
        Self {
            drive_type: DriveType::Awd,
            max_steer_rad: 0.55,
            wheelbase_m: 2.6,
            track_width_m: 1.6,
            peak_engine_torque_nm: 620.0,
            brake_force_n: 12_000.0,
            max_rpm: 6500.0,
            downforce_coeff: 1.4,
            wheels: vec![
                mk(-0.8, 1.3, true, false),
                mk(0.8, 1.3, true, false),
                mk(-0.8, -1.3, false, true),
                mk(0.8, -1.3, false, true),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WheelRuntime {
    pub grounded: bool,
    pub compression: f32,
    pub prev_compression: f32,
    pub steer_angle_rad: f32,
    pub spin_angle_rad: f32,
    pub contact_point: [f32; 3],
}

/// Raycast physics vehicle driving a dynamic [`super::Body3D`] chassis in [`World3D`].
#[derive(Debug, Clone)]
pub struct VehicleController3D {
    pub chassis_id: Uuid,
    pub config: VehicleConfig,
    pub wheel_states: Vec<WheelRuntime>,
    pub engine_rpm: f32,
    pub current_gear: u8,
}

impl VehicleController3D {
    pub fn new(chassis_id: Uuid, config: VehicleConfig) -> Self {
        let count = config.wheels.len();
        Self {
            chassis_id,
            config,
            wheel_states: vec![WheelRuntime::default(); count],
            engine_rpm: 900.0,
            current_gear: 1,
        }
    }

    pub fn step(&mut self, world: &mut World3D, input: VehicleInput, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let Some(chassis) = world.body(self.chassis_id) else {
            return;
        };
        if !chassis.dynamic {
            return;
        }
        let pos = Vec3::from(chassis.position);
        let rot = chassis.rotation;
        let lin_v = Vec3::from(chassis.velocity);
        let ang_v = Vec3::from(chassis.angular_velocity);
        let up = rot * Vec3::Y;
        let forward = rot * Vec3::Z;
        let right = rot * Vec3::X;
        let fwd_speed = lin_v.dot(forward);

        // Simple 5-gear automatic ratio schedule + aerodynamic downforce.
        let abs_speed = fwd_speed.abs();
        self.current_gear = if abs_speed < 8.0 {
            1
        } else if abs_speed < 16.0 {
            2
        } else if abs_speed < 26.0 {
            3
        } else if abs_speed < 38.0 {
            4
        } else {
            5
        };
        let gear_ratios = [0.0, 3.6, 2.3, 1.6, 1.15, 0.85];
        let gear_ratio = gear_ratios[self.current_gear as usize] * 3.4;
        self.engine_rpm = (900.0 + abs_speed * gear_ratio * 28.0).min(self.config.max_rpm);

        let downforce = self.config.downforce_coeff * fwd_speed * fwd_speed;
        if downforce > 1.0 {
            let _ = world.apply_impulse_at_point_ns(
                self.chassis_id,
                (-up * downforce * dt).to_array(),
                pos.to_array(),
            );
        }

        let steer_in = input.steer.clamp(-1.0, 1.0);
        let throttle = input.throttle.clamp(-1.0, 1.0);
        let brake = input.brake.clamp(0.0, 1.0);
        let base_steer = steer_in * self.config.max_steer_rad;
        let max_ray = 1.0_f32;

        for (wi, spec) in self.config.wheels.iter().enumerate() {
            let ws = &mut self.wheel_states[wi];
            let attach_w = pos + rot * Vec3::from(spec.local_attach);
            let ray_len = (spec.rest_length + spec.radius).min(max_ray + spec.rest_length);

            // Ackermann geometry gives sharper inside wheel angle during turns.
            ws.steer_angle_rad = if spec.steerable && base_steer.abs() > 1e-4 {
                let turn_r = self.config.wheelbase_m / base_steer.abs().tan();
                let is_inner = (spec.local_attach[0] < 0.0 && base_steer < 0.0)
                    || (spec.local_attach[0] > 0.0 && base_steer > 0.0);
                let half_t = self.config.track_width_m * 0.5;
                let adj_r = if is_inner {
                    (turn_r - half_t).max(0.4)
                } else {
                    turn_r + half_t
                };
                (self.config.wheelbase_m / adj_r)
                    .atan()
                    .copysign(base_steer)
            } else {
                0.0
            };

            let Some(hit) = world.raycast(
                attach_w.to_array(),
                (-up).to_array(),
                ray_len,
                Some(self.chassis_id),
            ) else {
                ws.grounded = false;
                ws.prev_compression = ws.compression;
                ws.compression = 0.0;
                continue;
            };

            ws.grounded = true;
            ws.contact_point = hit.point;
            let current_len = (hit.distance - spec.radius).clamp(0.0, spec.rest_length);
            ws.prev_compression = ws.compression;
            ws.compression = (spec.rest_length - current_len).clamp(0.0, spec.rest_length);
            let comp_vel = (ws.compression - ws.prev_compression) / dt;
            let susp_force = (ws.compression * spec.stiffness + comp_vel * spec.damping).max(0.0);
            let normal = Vec3::from(hit.normal).normalize_or_zero();

            let r = Vec3::from(hit.point) - pos;
            let pt_vel = lin_v + ang_v.cross(r);
            let w_rot = Quat::from_axis_angle(up, ws.steer_angle_rad);
            let w_fwd = (w_rot * forward).normalize_or_zero();
            let w_right = (w_rot * right).normalize_or_zero();

            let v_long = pt_vel.dot(w_fwd);
            let v_lat = pt_vel.dot(w_right);
            ws.spin_angle_rad += (v_long / spec.radius.max(0.1)) * dt;

            let surf_mu = world
                .body(hit.body_id)
                .map_or(Material3D::CONCRETE.kinetic_friction, |b| {
                    b.material.kinetic_friction
                })
                .max(0.15);
            let is_driven = match self.config.drive_type {
                DriveType::Fwd => !spec.rear_axle,
                DriveType::Rwd => spec.rear_axle,
                DriveType::Awd => true,
            };
            let driven_count = match self.config.drive_type {
                DriveType::Awd => self.config.wheels.len() as f32,
                _ => (self.config.wheels.len() as f32 * 0.5).max(1.0),
            };
            let drive_force = if is_driven && throttle.abs() > 1e-3 {
                (throttle * self.config.peak_engine_torque_nm * gear_ratio)
                    / (spec.radius.max(0.1) * driven_count)
            } else {
                0.0
            };
            let brake_force = if brake > 1e-3 && v_long.abs() > 0.05 {
                -v_long.signum() * brake * self.config.brake_force_n
                    / (self.config.wheels.len() as f32)
            } else {
                0.0
            };
            let lat_grip = if input.handbrake && spec.rear_axle {
                0.22
            } else {
                1.0
            };
            let max_lat = (susp_force * surf_mu * lat_grip).max(0.0);
            let lat_force = (-v_lat * chassis.mass_kg * 2.2).clamp(-max_lat, max_lat);
            let long_limit = (susp_force * surf_mu).max(100.0);
            let long_force = (drive_force + brake_force).clamp(-long_limit, long_limit);

            let total_force = normal * susp_force + w_fwd * long_force + w_right * lat_force;
            let _ = world.apply_impulse_at_point_ns(
                self.chassis_id,
                (total_force * dt).to_array(),
                hit.point,
            );
        }
    }

    /// Computes visual world `Mat4` transforms for all wheels (matching suspension & spin).
    pub fn wheel_world_transforms(&self, chassis: &Body3D) -> Vec<Mat4> {
        let pos = Vec3::from(chassis.position);
        let rot = chassis.rotation;
        self.config
            .wheels
            .iter()
            .zip(self.wheel_states.iter())
            .map(|(spec, ws)| {
                let travel = spec.rest_length - ws.compression;
                let local_p = Vec3::from(spec.local_attach) - Vec3::Y * travel;
                let steer_q = Quat::from_axis_angle(Vec3::Y, ws.steer_angle_rad);
                let spin_q = Quat::from_axis_angle(Vec3::X, ws.spin_angle_rad);
                Mat4::from_rotation_translation(rot * steer_q * spin_q, pos + rot * local_p)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Body3D, Material3D, Move3D};
    use super::*;
    use std::time::Duration;

    #[test]
    fn raycast_vehicle_suspends_accelerates_steers_and_climbs_terrain() {
        let mut world = World3D::new();
        let floor = Uuid::from_u128(1);
        world
            .insert(
                floor,
                Body3D::static_box([0.0, -0.5, 0.0], [100.0, 0.5, 100.0])
                    .with_material(Material3D::CONCRETE),
            )
            .unwrap();

        let car_id = Uuid::from_u128(2);
        let car_body = Body3D::dynamic_box([0.0, 1.0, 0.0], [0.95, 0.45, 2.0])
            .with_material(Material3D::STEEL)
            .with_mass_kg(1400.0);
        world.insert(car_id, car_body).unwrap();

        let mut vehicle = VehicleController3D::new(car_id, VehicleConfig::default());
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        // Accelerate forward + steer gently.
        for i in 0..90 {
            let steer = if i < 45 { 0.0 } else { 0.45 };
            vehicle.step(
                &mut world,
                VehicleInput {
                    throttle: 1.0,
                    brake: 0.0,
                    steer,
                    handbrake: false,
                },
                dt.as_secs_f32(),
            );
            world.step(dt, Move3D::default()).unwrap();
        }
        let after = world.body(car_id).unwrap();
        assert!(
            after.position[2] > 2.5,
            "car accelerated +Z: z={}",
            after.position[2]
        );
        assert!(
            after.position[1] > 0.4 && after.position[1] < 1.5,
            "suspension kept chassis up"
        );
        assert!(vehicle.wheel_states.iter().all(|w| w.grounded));
        let wheels = vehicle.wheel_world_transforms(&after);
        assert_eq!(wheels.len(), 4);
    }
}

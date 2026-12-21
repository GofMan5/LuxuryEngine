//! Mass- and friction-driven 3D SI character controller (`~75 kg` default),
//! ground/slope detection, Galilean moving-platform inertia, physical pushing
//! of dynamic bodies, and staircase step-up.

use super::{
    Body3D, ContactEvent3D, Move3D, World3D, World3DError, collision,
    earth::{IMPACT_EVENT_THRESHOLD_MPS, apply_linear_air_drag},
    heightfield::{HeightfieldCollider, collide_body_with_heightfield},
    materials::{Material3D, PairMaterial},
    obb,
    solver::MAX_FALL_SPEED,
    trimesh::collide_body_with_trimesh,
};
use crate::Vec3;
use luxury_scene::Uuid;

/// Vertical jump launch speed in m/s (~1.08 m apex height under standard Earth gravity 9.80665 m/s²).
pub const JUMP_SPEED: f32 = 4.60;

/// Sprint multiplier applied to horizontal target speed when `Move3D::sprint` is held.
pub const SPRINT_SPEED_MULTIPLIER: f32 = 1.45;

/// Lateral air-control acceleration fraction of standard gravity.
const AIR_CONTROL_ACCEL_G_FRACTION: f32 = 0.58;

/// Active foot-drive multiplier over surface friction during grounded acceleration & braking.
/// Keeps `ICE` genuinely slippery while eliminating sluggish starts/stops on `CONCRETE`.
const GROUND_ACCEL_GAIN: f32 = 3.8;
const GROUND_BRAKE_GAIN: f32 = 4.8;

struct GroundSample {
    grounded: bool,
    material: Material3D,
    platform_vel: Vec3,
}

struct DisplacementOutcome {
    body: Body3D,
    hit_ground: bool,
    hit_ceiling: bool,
    hit_dynamic: bool,
    ground_id: Option<Uuid>,
    ground_mat: Material3D,
    plat_vel: Vec3,
    ground_point: [f32; 3],
    ground_normal: [f32; 3],
}

impl World3D {
    pub(super) fn step_character(
        &mut self,
        seconds: f32,
        input: Move3D,
    ) -> Result<(), World3DError> {
        let Some(character) = self.character else {
            return Ok(());
        };
        let char_id = character.id;
        let body = *self
            .bodies
            .get(&char_id)
            .ok_or(World3DError::UnknownBody(char_id))?;
        if !body.active {
            return Ok(());
        }

        self.last_landing_impact_speed = 0.0;

        // Input direction in horizontal XZ plane (analog/camera-relative overrides world-axis flags).
        let (x, z) = if input.move_xz_milli != [0, 0] {
            (
                f32::from(input.move_xz_milli[0]) * 0.001,
                f32::from(input.move_xz_milli[1]) * 0.001,
            )
        } else {
            (
                f32::from(input.right) - f32::from(input.left),
                f32::from(input.forward) - f32::from(input.back),
            )
        };
        let input_len = (x * x + z * z).sqrt();
        let dir_xz = if input_len > 1e-5 {
            let norm = input_len.max(1.0);
            let d = Vec3::new(x / norm, 0.0, z / norm);
            self.facing = d;
            d
        } else {
            Vec3::ZERO
        };
        let base_speed = if input.sprint {
            character.speed * SPRINT_SPEED_MULTIPLIER
        } else {
            character.speed
        };
        let target_speed = base_speed * self.char_stance.speed_multiplier();

        let ground = self.probe_character_ground(char_id, &body);
        let prev_grounded = self.grounded;
        let pre_land_vy = self.vertical_velocity;
        let was_grounded = prev_grounded || (ground.grounded && pre_land_vy >= -0.8);

        // Horizontal locomotion: Coulomb traction when grounded, limited inertial steering in air.
        let mut vel = Vec3::new(body.velocity[0], self.vertical_velocity, body.velocity[2]);
        let g_eff = self.gravity.max(0.0);

        if was_grounded {
            let pair_mat = PairMaterial::combine(body.material, ground.material);
            let target_xz = Vec3::new(
                ground.platform_vel.x + dir_xz.x * target_speed,
                0.0,
                ground.platform_vel.z + dir_xz.z * target_speed,
            );
            let cur_xz = Vec3::new(vel.x, 0.0, vel.z);
            let diff_xz = target_xz - cur_xz;
            let diff_len = diff_xz.length();
            if diff_len > 1e-6 {
                let is_accelerating =
                    input_len > 1e-5 && (cur_xz.x * dir_xz.x + cur_xz.z * dir_xz.z) >= -0.05;
                let (mu, gain) = if is_accelerating {
                    (pair_mat.static_friction, GROUND_ACCEL_GAIN)
                } else {
                    (pair_mat.kinetic_friction, GROUND_BRAKE_GAIN)
                };
                let traction_g = if g_eff > 1e-4 { g_eff } else { 9.80665 };
                let max_dv = (mu * traction_g * gain * seconds).max(0.0);
                let applied = if diff_len <= max_dv {
                    diff_xz
                } else {
                    (diff_xz / diff_len) * max_dv
                };
                vel.x += applied.x;
                vel.z += applied.z;
            }
        } else if dir_xz.length_squared() > 1e-6 {
            let accel_air = AIR_CONTROL_ACCEL_G_FRACTION * g_eff.max(1.0);
            let desired_dir_speed = target_speed;
            let current_along = vel.x * dir_xz.x + vel.z * dir_xz.z;
            if current_along < desired_dir_speed {
                let dv = (accel_air * seconds).min(desired_dir_speed - current_along);
                vel.x += dir_xz.x * dv;
                vel.z += dir_xz.z * dv;
            }
            // Allow responsive perpendicular course correction in air.
            let perp = Vec3::new(vel.x, 0.0, vel.z) - dir_xz * current_along;
            let perp_len = perp.length();
            if perp_len > 1e-5 {
                let damp = (accel_air * 0.85 * seconds).min(perp_len);
                let fix = -(perp / perp_len) * damp;
                vel.x += fix.x;
                vel.z += fix.z;
            }
        }

        // Coyote & jump buffer timers.
        if was_grounded {
            self.coyote_timer = obb::COYOTE_TIME_SECS;
        } else {
            self.coyote_timer = (self.coyote_timer - seconds).max(0.0);
        }
        if input.jump {
            self.jump_buffer_timer = obb::JUMP_BUFFER_SECS;
        } else {
            self.jump_buffer_timer = (self.jump_buffer_timer - seconds).max(0.0);
        }

        let mut jumped = false;
        if self.jump_buffer_timer > 0.0 && (was_grounded || self.coyote_timer > 0.0) {
            vel.y = ground.platform_vel.y.max(0.0) + JUMP_SPEED;
            self.grounded = false;
            self.coyote_timer = 0.0;
            self.jump_buffer_timer = 0.0;
            jumped = true;
        }

        // Earth gravity + aerodynamic drag over tick.
        vel.y -= 0.5 * self.gravity * seconds;
        vel = apply_linear_air_drag(&body, vel, self.air_density, seconds);
        vel.y = (vel.y - 0.5 * self.gravity * seconds).max(-MAX_FALL_SPEED);

        // Stick-down probe keeps character smoothly grounded while walking down slopes.
        let probe_down = if was_grounded && !jumped && vel.y <= 0.0 {
            (-0.08_f32).min(vel.y)
        } else {
            vel.y
        };
        let move_vel = Vec3::new(vel.x, probe_down, vel.z);
        let disp = move_vel * seconds;

        let start_pos = Vec3::from(body.position);
        let pre_horiz_disp = Vec3::new(vel.x * seconds, 0.0, vel.z * seconds);
        let outcome = self.resolve_character_displacement(
            char_id,
            body,
            disp,
            &mut vel,
            dir_xz,
            ground.material,
            was_grounded && !jumped,
            seconds,
        )?;
        let mut final_body = outcome.body;
        let mut hit_ground = outcome.hit_ground;
        let hit_ceiling = outcome.hit_ceiling;
        let hit_dynamic = outcome.hit_dynamic;
        let mut _ground_mat = outcome.ground_mat;
        let mut plat_vel = outcome.plat_vel;

        // Staircase step-up against genuine static low risers when grounded and impeded.
        let actual_horiz = Vec3::new(
            final_body.position[0] - start_pos.x,
            0.0,
            final_body.position[2] - start_pos.z,
        )
        .length();
        let desired_horiz = pre_horiz_disp.length();
        let blocked_dir = if desired_horiz > 1e-5 {
            pre_horiz_disp / desired_horiz
        } else {
            dir_xz
        };
        if was_grounded
            && !jumped
            && !hit_dynamic
            && dir_xz.length_squared() > 1e-5
            && actual_horiz < desired_horiz * 0.95
            && let Some((stepped, step_mat, step_pvel)) =
                self.try_character_step_up(char_id, body, blocked_dir * desired_horiz.max(0.03))
        {
            final_body = stepped;
            hit_ground = true;
            _ground_mat = step_mat;
            plat_vel = step_pvel;
            if seconds > 0.0 {
                let keep_speed = desired_horiz / seconds;
                vel.x = blocked_dir.x * keep_speed.min(target_speed);
                vel.z = blocked_dir.z * keep_speed.min(target_speed);
                vel.y = step_pvel.y;
            }
        }

        if !super::bounded(final_body.position) {
            return Err(World3DError::WorldOutOfBounds);
        }

        if hit_ground && !jumped && vel.y <= plat_vel.y {
            if !prev_grounded && pre_land_vy < plat_vel.y {
                let impact_speed = (plat_vel.y - pre_land_vy).max(0.0);
                self.last_landing_impact_speed = impact_speed;
                if impact_speed >= IMPACT_EVENT_THRESHOLD_MPS
                    && let Some(ground_id) = outcome.ground_id
                {
                    self.contact_events.push(ContactEvent3D {
                        body_a: char_id,
                        body_b: ground_id,
                        impact_speed,
                        point: outcome.ground_point,
                        normal: outcome.ground_normal,
                    });
                }
            }
            vel.y = plat_vel.y;
            self.grounded = true;
        } else {
            if hit_ceiling && vel.y > 0.0 {
                vel.y = 0.0;
            }
            self.grounded = false;
        }

        self.vertical_velocity = vel.y;
        final_body.grounded = self.grounded;
        final_body.velocity = vel.to_array();
        self.bodies.insert(char_id, final_body);
        Ok(())
    }

    fn probe_character_ground(&self, char_id: Uuid, body: &Body3D) -> GroundSample {
        let mut probe = *body;
        probe.set_position_vec(Vec3::from(body.position) - Vec3::Y * 0.025);
        let mut best_ny = obb::MAX_WALKABLE_SLOPE_COS;
        let mut sample = GroundSample {
            grounded: false,
            material: Material3D::CONCRETE,
            platform_vel: Vec3::ZERO,
        };
        for (&other_id, other) in &self.bodies {
            if other_id == char_id || !other.active || !probe.aabb.overlaps(&other.aabb) {
                continue;
            }
            if let Some(m) = collision::build_pair_manifold(0, &probe, 1, other, 1e-5)
                && m.point_count > 0
                && m.normal.y >= best_ny
            {
                best_ny = m.normal.y;
                sample.grounded = true;
                sample.material = other.material;
                let contact_r = m.points[0].world_point_b - Vec3::from(other.position);
                sample.platform_vel = Vec3::from(other.velocity)
                    + Vec3::from(other.angular_velocity).cross(contact_r);
            }
        }
        if let Some(hf) = self.terrain.as_ref()
            && let Some(m) = collide_body_with_heightfield(0, &probe, 1, hf, 1e-5)
            && m.point_count > 0
            && m.normal.y >= best_ny
        {
            sample.grounded = true;
            sample.material = hf.material;
            sample.platform_vel = Vec3::ZERO;
        }
        for (_, mesh) in &self.static_meshes {
            if let Some(m) = collide_body_with_trimesh(0, &probe, None, 1, mesh, 1e-5)
                && m.point_count > 0
                && m.normal.y >= best_ny
            {
                best_ny = m.normal.y;
                sample.grounded = true;
                sample.material = mesh.material;
                sample.platform_vel = Vec3::ZERO;
            }
        }
        sample
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_character_displacement(
        &mut self,
        char_id: Uuid,
        mut candidate: Body3D,
        disp: Vec3,
        vel: &mut Vec3,
        dir_xz: Vec3,
        initial_ground_mat: Material3D,
        allow_slope_snap: bool,
        seconds: f32,
    ) -> Result<DisplacementOutcome, World3DError> {
        let substeps = ((disp.length() / 0.08).ceil() as usize).clamp(1, 16);
        let sub_disp = disp / (substeps as f32);
        let sub_dt = seconds / (substeps as f32);
        let g_eff = self.gravity.max(0.0);

        let mut hit_ground = false;
        let mut hit_ceiling = false;
        let mut hit_dynamic = false;
        let mut ground_id = None;
        let mut best_ground_mat = initial_ground_mat;
        let mut best_plat_vel = Vec3::ZERO;
        let mut ground_point = candidate.position;
        let mut ground_normal = [0.0, 1.0, 0.0];

        let ids: Vec<Uuid> = self
            .bodies
            .iter()
            .filter_map(|(&id, b)| (id != char_id && b.active).then_some(id))
            .collect();

        for _ in 0..substeps {
            let next_pos = Vec3::from(candidate.position) + sub_disp;
            candidate.set_position_vec(next_pos);

            for _ in 0..4 {
                let mut moved_any = false;
                for &other_id in &ids {
                    let Some(mut other) = self.bodies.get(&other_id).copied() else {
                        continue;
                    };
                    if !candidate.aabb.overlaps(&other.aabb) {
                        continue;
                    }
                    let Some(m) = collision::build_pair_manifold(0, &candidate, 1, &other, 1e-6)
                    else {
                        continue;
                    };
                    let pen = m.max_penetration();
                    if pen <= 1e-6 {
                        continue;
                    }
                    let n = m.normal;
                    let count = m.point_count.max(1);
                    let contact_world_b = m.points[..count]
                        .iter()
                        .fold(Vec3::ZERO, |acc, pt| acc + pt.world_point_b)
                        / (count as f32);
                    let contact_r_other = contact_world_b - Vec3::from(other.position);
                    let other_surf_vel = Vec3::from(other.velocity)
                        + Vec3::from(other.angular_velocity).cross(contact_r_other);

                    if other.dynamic {
                        hit_dynamic = true;
                        let push_dir = -n;
                        if n.y >= obb::MAX_WALKABLE_SLOPE_COS && vel.y <= other_surf_vel.y {
                            hit_ground = true;
                            ground_id = Some(other_id);
                            best_ground_mat = other.material;
                            best_plat_vel = other_surf_vel;
                            ground_point = m.points[0].world_point_b.to_array();
                            ground_normal = n.to_array();
                        }
                        // Exchange physical momentum impulse along collision normal + foot traction drive.
                        let v_close = (*vel - other_surf_vel).dot(push_dir);
                        let inv_mc = candidate.inv_mass;
                        let inv_mo = other.inv_mass;
                        let eff_inv_m = inv_mc + inv_mo;
                        if eff_inv_m > 0.0 {
                            let j_col = if v_close > 0.0 {
                                v_close / eff_inv_m
                            } else {
                                0.0
                            };
                            let horiz_push = Vec3::new(push_dir.x, 0.0, push_dir.z);
                            let align = horiz_push.dot(dir_xz).max(0.0);
                            let ground_mu =
                                PairMaterial::combine(candidate.material, best_ground_mat)
                                    .static_friction;
                            let leg_force = ground_mu * candidate.mass_kg * g_eff * align;
                            let j_total = j_col + leg_force * sub_dt;
                            if j_total > 0.0 {
                                let impulse = push_dir * j_total;
                                let next_ov = Vec3::from(other.velocity) + impulse * inv_mo;
                                other.velocity = next_ov.to_array();
                                let inv_io = other.inv_inertia_world();
                                let d_ang = inv_io * contact_r_other.cross(impulse);
                                other.angular_velocity =
                                    (Vec3::from(other.angular_velocity) + d_ang).to_array();
                                other.wake();
                                self.bodies.insert(other_id, other);

                                let v_char_after = *vel - push_dir * (j_col * inv_mc);
                                vel.x = v_char_after.x;
                                vel.z = v_char_after.z;
                                if n.y < 0.5 && v_char_after.y < vel.y {
                                    vel.y = v_char_after.y;
                                }
                            }
                        }
                    }

                    // Separate character cleanly out of obstacle without penetrating it.
                    if allow_slope_snap && n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                        let lift = (pen / n.y).min(pen * 1.6) + 1e-6;
                        candidate.set_position_vec(Vec3::from(candidate.position) + Vec3::Y * lift);
                        hit_ground = true;
                        ground_id = Some(other_id);
                        best_ground_mat = other.material;
                        best_plat_vel = other_surf_vel;
                        ground_point = m.points[0].world_point_b.to_array();
                        ground_normal = n.to_array();
                    } else {
                        candidate
                            .set_position_vec(Vec3::from(candidate.position) + n * (pen + 1e-6));
                        if n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                            hit_ground = true;
                            ground_id = Some(other_id);
                            best_ground_mat = other.material;
                            best_plat_vel = other_surf_vel;
                            ground_point = m.points[0].world_point_b.to_array();
                            ground_normal = n.to_array();
                        } else if n.y < -0.5 {
                            hit_ceiling = true;
                        }
                        if allow_slope_snap && n.y >= 0.0 && n.y < obb::MAX_WALKABLE_SLOPE_COS {
                            // Project grounded impacts against a vertical wall plane so low curbs
                            // do not bounce a capsule upward into spurious free-fall before step-up.
                            let wall_n = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
                            if wall_n.length_squared() > 0.5 {
                                let v_into = (*vel - other_surf_vel).dot(wall_n);
                                if v_into < 0.0 {
                                    *vel -= wall_n * v_into;
                                }
                            }
                        } else {
                            let v_into = (*vel - other_surf_vel).dot(n);
                            if v_into < 0.0 {
                                *vel -= n * v_into;
                            }
                        }
                    }
                    moved_any = true;
                }
                if let Some(hf) = self.terrain.as_ref()
                    && let Some(m) = collide_body_with_heightfield(0, &candidate, 1, hf, 1e-6)
                    && m.point_count > 0
                {
                    let pen = m.max_penetration();
                    let n = m.normal;
                    if allow_slope_snap && n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                        let lift = (pen / n.y).min(pen * 1.6) + 1e-6;
                        candidate.set_position_vec(Vec3::from(candidate.position) + Vec3::Y * lift);
                        hit_ground = true;
                        ground_id = Some(Uuid::nil());
                        best_ground_mat = hf.material;
                        best_plat_vel = Vec3::ZERO;
                        ground_point = m.points[0].world_point_b.to_array();
                        ground_normal = n.to_array();
                    } else {
                        candidate
                            .set_position_vec(Vec3::from(candidate.position) + n * (pen + 1e-6));
                        if n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                            hit_ground = true;
                            ground_id = Some(Uuid::nil());
                            best_ground_mat = hf.material;
                            best_plat_vel = Vec3::ZERO;
                            ground_point = m.points[0].world_point_b.to_array();
                            ground_normal = n.to_array();
                        }
                        let v_into = vel.dot(n);
                        if v_into < 0.0 {
                            *vel -= n * v_into;
                        }
                    }
                    moved_any = true;
                }
                for (mesh_id, mesh) in &self.static_meshes {
                    if let Some(m) = collide_body_with_trimesh(0, &candidate, None, 1, mesh, 1e-6)
                        && m.point_count > 0
                    {
                        let pen = m.max_penetration();
                        let n = m.normal;
                        if allow_slope_snap && n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                            let lift = (pen / n.y).min(pen * 1.6) + 1e-6;
                            candidate
                                .set_position_vec(Vec3::from(candidate.position) + Vec3::Y * lift);
                            hit_ground = true;
                            ground_id = Some(*mesh_id);
                            best_ground_mat = mesh.material;
                            best_plat_vel = Vec3::ZERO;
                            ground_point = m.points[0].world_point_b.to_array();
                            ground_normal = n.to_array();
                        } else {
                            candidate.set_position_vec(
                                Vec3::from(candidate.position) + n * (pen + 1e-6),
                            );
                            if n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                                hit_ground = true;
                                ground_id = Some(*mesh_id);
                                best_ground_mat = mesh.material;
                                best_plat_vel = Vec3::ZERO;
                                ground_point = m.points[0].world_point_b.to_array();
                                ground_normal = n.to_array();
                            }
                            let v_into = vel.dot(n);
                            if v_into < 0.0 {
                                *vel -= n * v_into;
                            }
                        }
                        moved_any = true;
                    }
                }
                if !moved_any {
                    break;
                }
            }
        }

        Ok(DisplacementOutcome {
            body: candidate,
            hit_ground,
            hit_ceiling,
            hit_dynamic,
            ground_id,
            ground_mat: best_ground_mat,
            plat_vel: best_plat_vel,
            ground_point,
            ground_normal,
        })
    }

    fn try_character_step_up(
        &self,
        char_id: Uuid,
        start: Body3D,
        desired_horiz: Vec3,
    ) -> Option<(Body3D, Material3D, Vec3)> {
        let obstacles: Vec<Body3D> = self
            .bodies
            .iter()
            .filter(|(id, b)| **id != char_id && b.active)
            .map(|(_, b)| *b)
            .collect();

        let start_foot_y = start.position[1] - start.effective_half_extents()[1];
        let lift_res = step_probe_static(
            start,
            Vec3::Y * obb::STEP_HEIGHT,
            &obstacles,
            self.terrain.as_ref(),
            None,
        );
        if lift_res.hit_ceiling || lift_res.body.position[1] - start.position[1] <= 0.02 {
            return None;
        }
        let across = step_probe_static(
            lift_res.body,
            desired_horiz,
            &obstacles,
            self.terrain.as_ref(),
            None,
        );
        let up_gained = lift_res.body.position[1] - start.position[1];
        let dropped = step_probe_static(
            across.body,
            -Vec3::Y * (up_gained + 0.03),
            &obstacles,
            self.terrain.as_ref(),
            Some(start_foot_y + obb::STEP_HEIGHT + 0.02),
        );

        if !dropped.hit_ground || dropped.hit_dynamic_ground {
            return None;
        }
        let climbed = dropped.body.position[1] - start.position[1];
        if climbed <= 0.002 || climbed > obb::STEP_HEIGHT + 0.02 {
            return None;
        }
        let step_horiz = Vec3::new(
            dropped.body.position[0] - start.position[0],
            0.0,
            dropped.body.position[2] - start.position[2],
        )
        .length();
        if step_horiz <= 1e-3 {
            return None;
        }
        Some((dropped.body, dropped.ground_material, dropped.ground_vel))
    }
}

struct ProbeOutcome {
    body: Body3D,
    hit_ground: bool,
    hit_ceiling: bool,
    hit_dynamic_ground: bool,
    ground_material: Material3D,
    ground_vel: Vec3,
}

fn step_probe_static(
    start: Body3D,
    delta: Vec3,
    obstacles: &[Body3D],
    terrain: Option<&HeightfieldCollider>,
    max_step_contact_y: Option<f32>,
) -> ProbeOutcome {
    let is_vertical_drop =
        max_step_contact_y.is_some() && delta.y < -1e-4 && delta.x.abs() + delta.z.abs() < 1e-4;
    let step_grain = if is_vertical_drop { 0.01 } else { 0.04 };
    let substeps = ((delta.length() / step_grain).ceil() as usize).clamp(1, 48);
    let sub = delta / (substeps as f32);
    let mut candidate = start;
    let mut hit_ground = false;
    let mut hit_ceiling = false;
    let mut hit_dynamic_ground = false;
    let mut ground_material = Material3D::CONCRETE;
    let mut ground_vel = Vec3::ZERO;

    for _ in 0..substeps {
        candidate.set_position_vec(Vec3::from(candidate.position) + sub);
        for _ in 0..4 {
            let mut moved = false;
            for ob in obstacles {
                if !candidate.aabb.overlaps(&ob.aabb) {
                    continue;
                }
                let Some(m) = collision::build_pair_manifold(0, &candidate, 1, ob, 1e-6) else {
                    continue;
                };
                let pen = m.max_penetration();
                if pen <= 1e-6 {
                    continue;
                }
                let n = m.normal;
                let allow_bevel_step = max_step_contact_y.is_some_and(|max_y| {
                    is_vertical_drop && n.y >= 0.25 && m.points[0].world_point_b.y <= max_y
                });
                if n.y >= obb::MAX_WALKABLE_SLOPE_COS || allow_bevel_step {
                    let lift = (pen / n.y).min(pen * 3.0) + 1e-6;
                    candidate.set_position_vec(Vec3::from(candidate.position) + Vec3::Y * lift);
                    hit_ground = true;
                    hit_dynamic_ground |= ob.dynamic;
                    ground_material = ob.material;
                    ground_vel = Vec3::from(ob.velocity);
                } else {
                    candidate.set_position_vec(Vec3::from(candidate.position) + n * (pen + 1e-6));
                    if n.y < -0.5 {
                        hit_ceiling = true;
                    }
                }
                moved = true;
            }
            if let Some(hf) = terrain
                && let Some(m) = collide_body_with_heightfield(0, &candidate, 1, hf, 1e-6)
                && m.point_count > 0
            {
                let pen = m.max_penetration();
                let n = m.normal;
                if n.y >= obb::MAX_WALKABLE_SLOPE_COS {
                    let lift = (pen / n.y).min(pen * 3.0) + 1e-6;
                    candidate.set_position_vec(Vec3::from(candidate.position) + Vec3::Y * lift);
                    hit_ground = true;
                    ground_material = hf.material;
                    ground_vel = Vec3::ZERO;
                } else {
                    candidate.set_position_vec(Vec3::from(candidate.position) + n * (pen + 1e-6));
                }
                moved = true;
            }
            if !moved {
                break;
            }
        }
    }
    ProbeOutcome {
        body: candidate,
        hit_ground,
        hit_ceiling,
        hit_dynamic_ground,
        ground_material,
        ground_vel,
    }
}

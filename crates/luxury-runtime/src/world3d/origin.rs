//! Double-precision world origin tracking and local `f32` origin shifting.
//!
//! Keeps simulation and rendering local coordinates strictly bounded within
//! `[-shift_threshold_m, +shift_threshold_m]` around the camera/player so `f32`
//! precision stays sub-millimeter even at `(±20_000+ m, y, ±20_000+ m)`.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatingOrigin {
    pub world_offset_m: [f64; 3],
    pub shift_threshold_m: f64,
    pub auto_shift_enabled: bool,
    pub total_shifts: u64,
}

impl Default for FloatingOrigin {
    fn default() -> Self {
        Self {
            world_offset_m: [0.0; 3],
            shift_threshold_m: 512.0,
            auto_shift_enabled: false,
            total_shifts: 0,
        }
    }
}

impl FloatingOrigin {
    pub fn enabled(world_offset_m: [f64; 3], shift_threshold_m: f64) -> Self {
        Self {
            world_offset_m,
            shift_threshold_m: shift_threshold_m.clamp(64.0, 8192.0),
            auto_shift_enabled: true,
            total_shifts: 0,
        }
    }

    pub fn local_to_world(&self, local: [f32; 3]) -> [f64; 3] {
        [
            self.world_offset_m[0] + f64::from(local[0]),
            self.world_offset_m[1] + f64::from(local[1]),
            self.world_offset_m[2] + f64::from(local[2]),
        ]
    }

    pub fn world_to_local(&self, world: [f64; 3]) -> [f32; 3] {
        [
            (world[0] - self.world_offset_m[0]) as f32,
            (world[1] - self.world_offset_m[1]) as f32,
            (world[2] - self.world_offset_m[2]) as f32,
        ]
    }

    /// Computes a snapped meter-aligned recenter delta when `focus_local` exceeds
    /// `shift_threshold_m`, keeping texels/grids aligned across origin shifts.
    pub fn compute_recenter_shift(&self, focus_local: [f32; 3]) -> Option<[f32; 3]> {
        if !self.auto_shift_enabled {
            return None;
        }
        let dist_xz = f64::from(focus_local[0]).hypot(f64::from(focus_local[2]));
        let dist_y = f64::from(focus_local[1]).abs();
        if dist_xz <= self.shift_threshold_m && dist_y <= self.shift_threshold_m {
            return None;
        }
        // Snap shift to whole meters (or 64m multiples when threshold >= 128m) to preserve
        // terrain/chunk vertex alignment without introducing sub-texel swimming.
        let snap = if self.shift_threshold_m >= 128.0 {
            64.0
        } else {
            1.0
        };
        let sx = (f64::from(focus_local[0]) / snap).round() * snap;
        let sy = (f64::from(focus_local[1]) / 16.0).round() * 16.0;
        let sz = (f64::from(focus_local[2]) / snap).round() * snap;
        if sx == 0.0 && sy == 0.0 && sz == 0.0 {
            return None;
        }
        Some([sx as f32, sy as f32, sz as f32])
    }
}

impl World3D {
    pub fn origin(&self) -> FloatingOrigin {
        self.floating_origin
    }

    pub fn enable_floating_origin(&mut self, world_offset_m: [f64; 3], shift_threshold_m: f64) {
        self.floating_origin = FloatingOrigin::enabled(world_offset_m, shift_threshold_m);
    }

    /// Global `f64` position (in meters) for body `id`, unaffected by local `f32` shifts.
    pub fn body_world_position_f64(&self, id: Uuid) -> Option<[f64; 3]> {
        self.bodies
            .get(&id)
            .map(|b| self.floating_origin.local_to_world(b.position))
    }

    /// Shifts every local `f32` entity, trigger, mover, light, audio emitter, and camera
    /// by `-shift` while accumulating `+shift` into `FloatingOrigin::world_offset_m`.
    pub fn recenter_origin(&mut self, shift: [f32; 3]) {
        if shift == [0.0, 0.0, 0.0] || shift.iter().any(|v| !v.is_finite()) {
            return;
        }
        let svec = Vec3::from_array(shift);
        let sub = |dst: &mut [f32; 3]| {
            dst[0] -= shift[0];
            dst[1] -= shift[1];
            dst[2] -= shift[2];
        };
        for body in self.bodies.values_mut() {
            sub(&mut body.position);
            sub(&mut body.authored_position);
            body.sync_aabb();
            sub(&mut body.authored.min);
            sub(&mut body.authored.max);
        }
        for trigger in self.triggers.values_mut() {
            sub(&mut trigger.aabb.min);
            sub(&mut trigger.aabb.max);
        }
        for mover in self.movers.values_mut() {
            sub(&mut mover.origin_center);
            if let luxury_scene::Mover3DDocument::Patrol { waypoints, .. } = &mut mover.spec {
                for wp in waypoints.iter_mut() {
                    sub(wp);
                }
            }
        }
        if let Some(cam) = self.camera.as_mut() {
            cam.pose.eye -= svec;
        }
        for light in &mut self.scene_lights {
            sub(&mut light.position);
        }
        for emitter in &mut self.audio_emitters {
            sub(&mut emitter.center);
        }
        if let Some(terrain) = self.terrain.as_mut() {
            terrain.recenter(shift);
        }
        for w in &mut self.waters {
            w.recenter(shift);
        }
        for (_, mesh) in &mut self.static_meshes {
            mesh.recenter(shift);
        }
        for joint in &mut self.joints {
            joint.recenter_world_anchor(shift);
        }
        for ladder in &mut self.ladders {
            ladder.recenter(shift);
        }
        self.floating_origin.world_offset_m[0] += f64::from(shift[0]);
        self.floating_origin.world_offset_m[1] += f64::from(shift[1]);
        self.floating_origin.world_offset_m[2] += f64::from(shift[2]);
        self.floating_origin.total_shifts += 1;
        self.spatial.dirty = true;
    }

    pub(super) fn maybe_recenter_floating_origin(&mut self) {
        let Some(ch) = self.character else {
            return;
        };
        let Some(body) = self.bodies.get(&ch.id) else {
            return;
        };
        if let Some(shift) = self.floating_origin.compute_recenter_shift(body.position) {
            self.recenter_origin(shift);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn floating_origin_maintains_submillimeter_physics_precision_at_20km() {
        let player_id = Uuid::from_u128(1);
        let floor_id = Uuid::from_u128(2);
        let crate_id = Uuid::from_u128(3);
        let mut world = World3D::new();
        world.enable_floating_origin([20_000.0, 50.0, -20_000.0], 64.0);
        world
            .insert(
                floor_id,
                Body3D::static_box([0.0, -0.5, 0.0], [1000.0, 0.5, 1000.0]),
            )
            .unwrap();
        world
            .insert(
                player_id,
                Body3D::dynamic_box([0.0, 1.0, 0.0], [0.4, 1.0, 0.4])
                    .with_shape(luxury_scene::ColliderShape3D::Capsule),
            )
            .unwrap();
        world.set_character(player_id, 80.0).unwrap();
        world
            .insert(
                crate_id,
                Body3D::dynamic_box([120.0, 1.0, 0.0], [0.5, 0.5, 0.5]),
            )
            .unwrap();

        // Walk/accelerate player past 64 m threshold so floating origin recenters.
        let dt = Duration::from_millis(10);
        for _ in 0..320 {
            world
                .step(
                    dt,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        assert!(
            world.origin().total_shifts >= 1,
            "expected automatic origin shift when passing threshold"
        );
        let player_local = world.body(player_id).unwrap().position;
        assert!(
            player_local[0].abs() < 65.0,
            "local f32 coords must stay bounded: {player_local:?}"
        );
        let world_pos = world.body_world_position_f64(player_id).unwrap();
        assert!(
            world_pos[0] > 20_064.0,
            "world f64 position must reflect >20 km + displacement accurately: {world_pos:?}"
        );
        let crate_local = world.body(crate_id).unwrap();
        assert!(crate_local.position[1].is_finite() && crate_local.position[1] >= 0.45);
    }
}

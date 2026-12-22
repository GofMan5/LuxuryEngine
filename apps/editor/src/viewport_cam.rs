//! Editor 3D viewport camera (`RMB + WASD/QE` free-fly, `Alt + LMB` orbit,
//! `MouseWheel` zoom, `F` focus) and transform grid/angle snapping.
use luxury_runtime::{Camera3D, CameraPose3D, CameraView3D, Vec3};
use winit::keyboard::KeyCode;

/// Held fly-camera movement keys (`W/A/S/D` + `Q/E`).
#[derive(Debug, Clone, Copy, Default)]
pub struct FlyKeys {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
}

impl FlyKeys {
    pub fn set(&mut self, code: KeyCode, pressed: bool) -> bool {
        let slot = match code {
            KeyCode::KeyW => &mut self.forward,
            KeyCode::KeyS => &mut self.backward,
            KeyCode::KeyA => &mut self.left,
            KeyCode::KeyD => &mut self.right,
            KeyCode::KeyE => &mut self.up,
            KeyCode::KeyQ => &mut self.down,
            _ => return false,
        };
        *slot = pressed;
        true
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn any(&self) -> bool {
        self.forward || self.backward || self.left || self.right || self.up || self.down
    }
}

/// Interactive editor camera independent from the authored `Scene3D` camera so
/// level authors can fly around the viewport without mutating scene undo history.
#[derive(Debug, Clone)]
pub struct EditorCamera {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    pub orbit_target: Vec3,
    pub fly_speed: f32,
    pub rmb_held: bool,
    pub mmb_held: bool,
    pub shift_held: bool,
    pub alt_held: bool,
    pub alt_lmb_held: bool,
    pub fly_keys: FlyKeys,
}

impl EditorCamera {
    /// Initializes an editor camera matching an authored `CameraView3D`.
    pub fn from_view(view: &CameraView3D) -> Self {
        let forward = view.pose.forward.normalize_or_zero();
        let pitch = forward.y.clamp(-0.99, 0.99).asin();
        let yaw = forward.x.atan2(forward.z);
        let eye = view.pose.eye;
        Self {
            eye,
            yaw,
            pitch,
            fov_y: view.camera.fov_y,
            near: view.camera.near,
            far: view.camera.far,
            orbit_target: eye + forward * 8.0,
            fly_speed: 10.0,
            rmb_held: false,
            mmb_held: false,
            shift_held: false,
            alt_held: false,
            alt_lmb_held: false,
            fly_keys: FlyKeys::default(),
        }
    }

    /// Computes unit forward, right, and up camera basis vectors.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let cp = self.pitch.cos();
        let forward = Vec3::new(self.yaw.sin() * cp, self.pitch.sin(), self.yaw.cos() * cp)
            .normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        (forward, right, up)
    }

    /// Produces a `CameraView3D` compatible with `luxury-runtime` and `luxury-render`.
    pub fn view(&self, aspect: f32) -> Option<CameraView3D> {
        let (forward, _, _) = self.basis();
        let camera = Camera3D::new(self.fov_y, self.near, self.far).ok()?;
        let mut world_up = Vec3::Y;
        if forward.dot(world_up).abs() > 0.98 {
            world_up = Vec3::Z;
        }
        let pose = CameraPose3D::new(self.eye, forward, world_up).ok()?;
        let _ = aspect;
        Some(CameraView3D { camera, pose })
    }

    /// Rotates camera look direction (first-person fly look when RMB is held).
    pub fn look(&mut self, dx: f32, dy: f32) {
        const SENSITIVITY: f32 = 0.0045;
        let dist = (self.orbit_target - self.eye).length().max(2.0);
        self.yaw += dx * SENSITIVITY;
        self.pitch = (self.pitch - dy * SENSITIVITY).clamp(-1.45, 1.45);
        let (forward, _, _) = self.basis();
        self.orbit_target = self.eye + forward * dist;
    }

    /// Orbits around `orbit_target` (`Alt + LMB` drag).
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        const SENSITIVITY: f32 = 0.0055;
        let dist = (self.eye - self.orbit_target).length().max(1.0);
        self.yaw += dx * SENSITIVITY;
        self.pitch = (self.pitch + dy * SENSITIVITY).clamp(-1.45, 1.45);
        let (forward, _, _) = self.basis();
        self.eye = self.orbit_target - forward * dist;
    }

    /// Pans both `eye` and `orbit_target` parallel to the screen plane (`Shift + MMB`).
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let dist = (self.eye - self.orbit_target).length().max(1.0);
        let scale = (dist * 0.0018).clamp(0.002, 0.5);
        let (_, right, up) = self.basis();
        let delta = (-right * dx + up * dy) * scale;
        self.eye += delta;
        self.orbit_target += delta;
    }

    /// Adjusts free-fly camera speed while `RMB` is held (`MouseWheel`).
    pub fn adjust_fly_speed(&mut self, scroll_lines: f32) {
        if !scroll_lines.is_finite() || scroll_lines == 0.0 {
            return;
        }
        let factor = if scroll_lines > 0.0 { 1.15 } else { 1.0 / 1.15 };
        self.fly_speed = (self.fly_speed * factor).clamp(1.0, 80.0);
    }

    /// Moves camera along its forward direction (`MouseWheel`).
    pub fn zoom(&mut self, scroll_lines: f32) {
        if !scroll_lines.is_finite() || scroll_lines == 0.0 {
            return;
        }
        let dist = (self.eye - self.orbit_target).length().max(0.5);
        let step = scroll_lines * (dist * 0.14).clamp(0.4, 4.0);
        let (forward, _, _) = self.basis();
        self.eye += forward * step;
    }

    /// Moves and frames the selected bounding box in the center of view (`F`).
    pub fn focus_on(&mut self, center: [f32; 3], half_extents: [f32; 3]) {
        let target = Vec3::from(center);
        let radius = Vec3::from(half_extents).length().max(0.75);
        let dist = (radius * 3.2).clamp(3.0, 28.0);
        let (forward, _, _) = self.basis();
        let dir = if forward.length_squared() > 0.01 {
            forward
        } else {
            Vec3::new(0.0, -0.35, -1.0).normalize()
        };
        self.orbit_target = target;
        self.eye = target - dir * dist;
    }

    pub fn clear_input(&mut self) {
        self.rmb_held = false;
        self.mmb_held = false;
        self.shift_held = false;
        self.alt_held = false;
        self.alt_lmb_held = false;
        self.fly_keys.clear();
    }

    pub fn is_moving(&self) -> bool {
        self.rmb_held && self.fly_keys.any()
    }

    /// Advances free-fly camera translation over `dt` seconds.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_moving() || dt <= 0.0 {
            return false;
        }
        let (forward, right, _) = self.basis();
        let mut wish = Vec3::ZERO;
        if self.fly_keys.forward {
            wish += forward;
        }
        if self.fly_keys.backward {
            wish -= forward;
        }
        if self.fly_keys.right {
            wish += right;
        }
        if self.fly_keys.left {
            wish -= right;
        }
        if self.fly_keys.up {
            wish += Vec3::Y;
        }
        if self.fly_keys.down {
            wish -= Vec3::Y;
        }
        if wish.length_squared() <= 1e-6 {
            return false;
        }
        let delta = wish.normalize() * (self.fly_speed * dt.clamp(0.0, 0.1));
        self.eye += delta;
        self.orbit_target += delta;
        true
    }
}

/// Optional quantization for interactive 3D gizmos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSnap {
    pub enabled: bool,
    pub move_step: f32,
    pub angle_step_deg: f32,
    pub scale_step: f32,
}

impl Default for GridSnap {
    fn default() -> Self {
        Self {
            enabled: false,
            move_step: 0.5,
            angle_step_deg: 15.0,
            scale_step: 0.25,
        }
    }
}

impl GridSnap {
    pub fn snap_scalar(val: f32, step: f32) -> f32 {
        if step > 0.0 && val.is_finite() {
            (val / step).round() * step
        } else {
            val
        }
    }

    pub fn snap_translation(self, value: [f32; 3]) -> [f32; 3] {
        if !self.enabled {
            return value;
        }
        [
            Self::snap_scalar(value[0], self.move_step),
            Self::snap_scalar(value[1], self.move_step),
            Self::snap_scalar(value[2], self.move_step),
        ]
    }

    pub fn snap_angle_rad(self, angle_rad: f32) -> f32 {
        if !self.enabled {
            return angle_rad;
        }
        let step_rad = self.angle_step_deg.to_radians();
        Self::snap_scalar(angle_rad, step_rad)
    }

    pub fn snap_scale(self, scale: [f32; 3]) -> [f32; 3] {
        if !self.enabled {
            return scale;
        }
        [
            Self::snap_scalar(scale[0], self.scale_step).max(0.05),
            Self::snap_scalar(scale[1], self.scale_step).max(0.05),
            Self::snap_scalar(scale[2], self.scale_step).max(0.05),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fly_orbit_focus_and_snap_behave_deterministically() {
        let base_view = CameraView3D {
            camera: Camera3D::new(1.0, 0.1, 200.0).unwrap(),
            pose: CameraPose3D::new(Vec3::new(0.0, 2.0, 10.0), Vec3::NEG_Z, Vec3::Y).unwrap(),
        };
        let mut cam = EditorCamera::from_view(&base_view);
        cam.rmb_held = true;
        assert!(cam.fly_keys.set(KeyCode::KeyW, true));
        assert!(cam.step(0.1));
        assert!(cam.eye.z < 10.0);

        cam.focus_on([4.0, 1.0, -6.0], [1.0, 1.0, 1.0]);
        assert!((cam.orbit_target - Vec3::new(4.0, 1.0, -6.0)).length() < 1e-4);
        assert!(cam.view(16.0 / 9.0).is_some());

        let before_orbit = cam.eye;
        cam.alt_held = true;
        cam.alt_lmb_held = true;
        assert!(cam.alt_held && cam.alt_lmb_held);
        cam.orbit(120.0, -40.0);
        assert!((cam.eye - before_orbit).length() > 0.2);

        let before_look = cam.basis().0;
        cam.look(40.0, -25.0);
        assert!((cam.basis().0 - before_look).length() > 0.01);

        let before_zoom = cam.eye;
        cam.zoom(2.0);
        assert!((cam.eye - before_zoom).length() > 0.1);

        let before_pan = cam.eye;
        cam.pan(80.0, -40.0);
        assert!((cam.eye - before_pan).length() > 0.05);

        let before_speed = cam.fly_speed;
        cam.adjust_fly_speed(2.0);
        assert!(cam.fly_speed > before_speed);

        cam.clear_input();
        assert!(
            !cam.rmb_held
                && !cam.mmb_held
                && !cam.shift_held
                && !cam.alt_held
                && !cam.alt_lmb_held
                && !cam.fly_keys.any()
        );

        let snap = GridSnap {
            enabled: true,
            ..GridSnap::default()
        };
        assert_eq!(snap.snap_translation([1.3, -0.7, 2.2]), [1.5, -0.5, 2.0]);
        assert!((snap.snap_angle_rad(0.24) - 15.0_f32.to_radians()).abs() < 1e-4);
        assert_eq!(snap.snap_scale([0.0, 1.12, 1.4]), [0.05, 1.0, 1.5]);
    }
}

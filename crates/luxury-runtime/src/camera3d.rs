//! 3D perspective camera as pure CPU math (M7-01). No GPU, window or scene
//! format here: the authoring 3D camera arrives in a later slice. This module
//! owns the projection and its checks so a renderer only uploads a matrix.
//!
//! Conventions match the 2D runtime: right-handed, +Y up, +Z toward the viewer,
//! so the camera looks down **-Z** in its own space (glam's `Mat4::perspective_rh`
//! and `look_to_rh` agree). Units are meters and degrees at the API edge.
use glam::{Mat4, Vec3, Vec4};

/// Vertical field of view in degrees, accepted in `(0, 179)`.
pub const FOV_Y_RANGE: (f32, f32) = (0.0, 179.0);
/// Near and far planes in meters; near must be positive, far larger than near.
pub const NEAR_RANGE: (f32, f32) = (0.001, 1e6);
pub const FAR_RANGE: (f32, f32) = (0.01, 1e9);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3D {
    /// Vertical field of view in degrees.
    pub fov_y: f32,
    /// Near plane distance in meters.
    pub near: f32,
    /// Far plane distance in meters.
    pub far: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera3DError {
    InvalidFov,
    InvalidNear,
    InvalidFar,
    /// `far <= near`: an empty frustum is never a valid camera.
    FarNotBeyondNear,
    /// Non-finite eye/forward/up, a zero forward or up, or forward parallel to up.
    InvalidPose,
    /// Aspect must be finite and positive.
    InvalidAspect,
}

impl std::fmt::Display for Camera3DError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::InvalidFov => "CAMERA3D_INVALID_FOV",
            Self::InvalidNear => "CAMERA3D_INVALID_NEAR",
            Self::InvalidFar => "CAMERA3D_INVALID_FAR",
            Self::FarNotBeyondNear => "CAMERA3D_FAR_NOT_BEYOND_NEAR",
            Self::InvalidPose => "CAMERA3D_INVALID_POSE",
            Self::InvalidAspect => "CAMERA3D_INVALID_ASPECT",
        };
        f.write_str(name)
    }
}

impl std::error::Error for Camera3DError {}

impl Camera3D {
    pub const DEFAULT: Self = Self {
        fov_y: 60.0,
        near: 0.1,
        far: 1000.0,
    };

    pub fn new(fov_y: f32, near: f32, far: f32) -> Result<Self, Camera3DError> {
        let camera = Self { fov_y, near, far };
        camera.validate()?;
        Ok(camera)
    }

    pub fn validate(&self) -> Result<(), Camera3DError> {
        // Vertical fov is an open range: 0° is an empty frustum, 180°+ flips it.
        if !self.fov_y.is_finite() || self.fov_y <= FOV_Y_RANGE.0 || self.fov_y >= FOV_Y_RANGE.1 {
            return Err(Camera3DError::InvalidFov);
        }
        if !self.near.is_finite() || !(NEAR_RANGE.0..=NEAR_RANGE.1).contains(&self.near) {
            return Err(Camera3DError::InvalidNear);
        }
        if !self.far.is_finite() || !(FAR_RANGE.0..=FAR_RANGE.1).contains(&self.far) {
            return Err(Camera3DError::InvalidFar);
        }
        if self.far <= self.near {
            return Err(Camera3DError::FarNotBeyondNear);
        }
        Ok(())
    }

    /// Perspective projection for a right-handed camera looking down -Z,
    /// depth range `[0, 1]` as wgpu expects. Aspect is `width / height`.
    pub fn projection(&self, aspect: f32) -> Result<Mat4, Camera3DError> {
        self.validate()?;
        if !aspect.is_finite() || aspect <= 0.0 {
            return Err(Camera3DError::InvalidAspect);
        }
        Ok(Mat4::perspective_rh(
            self.fov_y.to_radians(),
            aspect,
            self.near,
            self.far,
        ))
    }
}

/// Where the camera is and how it is oriented: position, a unit forward
/// direction and an up hint. Roll is implied by `up`; there is no quaternion
/// input yet because the authoring 3D transform lands in a later slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose3D {
    pub eye: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

impl CameraPose3D {
    /// Normalizes forward and up, orthogonalizing up against forward. Rejects
    /// non-finite input, a zero-length forward or up, and forward parallel to
    /// up (no unique roll).
    pub fn new(eye: Vec3, forward: Vec3, up: Vec3) -> Result<Self, Camera3DError> {
        let pose = Self { eye, forward, up };
        pose.orthonormalized()?;
        Ok(pose)
    }

    pub fn orthonormalized(&self) -> Result<(Vec3, Vec3, Vec3), Camera3DError> {
        if [self.eye, self.forward, self.up]
            .iter()
            .any(|vector| !vector.is_finite())
        {
            return Err(Camera3DError::InvalidPose);
        }
        let forward = self.forward.normalize_or_zero();
        if forward.length_squared() == 0.0 {
            return Err(Camera3DError::InvalidPose);
        }
        // Remove any forward component from up so roll is well defined.
        let up = (self.up - forward * self.up.dot(forward)).normalize_or_zero();
        if up.length_squared() == 0.0 {
            return Err(Camera3DError::InvalidPose);
        }
        let right = forward.cross(up).normalize_or_zero();
        if right.length_squared() == 0.0 {
            return Err(Camera3DError::InvalidPose);
        }
        Ok((right, up, forward))
    }

    /// View matrix mapping world space to the camera's right-handed space
    /// (looking down -Z).
    pub fn view(&self) -> Result<Mat4, Camera3DError> {
        self.orthonormalized()?;
        Ok(Mat4::look_to_rh(self.eye, self.forward, self.up))
    }
}

/// A 3D camera placed in the world: projection parameters plus a pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraView3D {
    pub camera: Camera3D,
    pub pose: CameraPose3D,
}

impl CameraView3D {
    /// View-projection matrix in row-major `[[f32; 4]; 4]` form, matching the
    /// 2D runtime's matrix export. Every element is finite or this is an error.
    pub fn view_projection(&self, aspect: f32) -> Result<[[f32; 4]; 4], Camera3DError> {
        let view = self.pose.view()?;
        let projection = self.camera.projection(aspect)?;
        let columns = (projection * view).to_cols_array_2d();
        if columns.iter().flatten().any(|value| !value.is_finite()) {
            return Err(Camera3DError::InvalidPose);
        }
        Ok(columns)
    }
}

/// How quickly the follow camera closes a fraction of the distance to its
/// target, per second. The response is exponential, so the same elapsed
/// time gives the same result however it is split into ticks.
pub const FOLLOW_RESPONSE: f32 = 12.0;

/// A third-person camera that keeps the authored offset from a moving
/// target (the character) and eases towards it, frame-rate independently:
/// after `dt` seconds the remaining distance is `exp(-FOLLOW_RESPONSE * dt)`
/// of what it was. With `reduced_motion` the camera snaps to the target on
/// every update instead — no easing, so nothing drifts on screen that the
/// player did not cause directly.
///
/// Presentation only: the simulation never reads this camera, and the
/// authored camera document is not modified.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowCamera3D {
    camera: Camera3D,
    /// Eye minus target, fixed at construction from the authored camera.
    offset: Vec3,
    eye: Vec3,
    forward: Vec3,
    up: Vec3,
    reduced_motion: bool,
}

impl FollowCamera3D {
    /// Starts on the authored camera exactly: the first frame is the frame
    /// the authored camera would have drawn, so enabling the follow camera
    /// never jumps the view.
    pub fn new(authored: &CameraView3D, target: Vec3, reduced_motion: bool) -> Self {
        Self {
            camera: authored.camera,
            offset: authored.pose.eye - target,
            eye: authored.pose.eye,
            forward: authored.pose.forward,
            up: authored.pose.up,
            reduced_motion,
        }
    }

    /// Moves the camera towards keeping `offset` from `target`. A non-finite
    /// or negative `dt` is ignored (the camera stays put) rather than
    /// producing a NaN pose; a zero `dt` closes no distance.
    pub fn update(&mut self, target: Vec3, dt: std::time::Duration) {
        if !target.is_finite() {
            return;
        }
        let seconds = dt.as_secs_f32();
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let goal = target + self.offset;
        let remaining = if self.reduced_motion {
            0.0
        } else {
            (-FOLLOW_RESPONSE * seconds).exp()
        };
        self.eye += (goal - self.eye) * (1.0 - remaining);
    }

    pub fn view(&self) -> CameraView3D {
        CameraView3D {
            camera: self.camera,
            pose: CameraPose3D {
                eye: self.eye,
                forward: self.forward,
                up: self.up,
            },
        }
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
    }

    pub fn is_reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Distance from the eye to the point it is easing towards.
    pub fn lag(&self, target: Vec3) -> f32 {
        (target + self.offset - self.eye).length()
    }
}

/// Interactive third-person spherical orbit camera with collision pull-in.
/// Starts identically to [`FollowCamera3D`] so unorbited runs match authored framing
/// pixel-for-pixel, then smoothly orbits (`yaw`/`pitch`), zooms (`distance`), and
/// pulls in along world raycasts whenever mouse look or zoom is active.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera3D {
    camera: Camera3D,
    authored_offset: Vec3,
    authored_forward: Vec3,
    authored_up: Vec3,
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    effective_distance: f32,
    eye: Vec3,
    forward: Vec3,
    user_orbited: bool,
    reduced_motion: bool,
}

impl OrbitCamera3D {
    pub const MIN_DISTANCE: f32 = 1.5;
    pub const MAX_DISTANCE: f32 = 24.0;
    pub const MIN_PITCH: f32 = -1.25;
    pub const MAX_PITCH: f32 = 0.70;
    pub const COLLISION_MARGIN: f32 = 0.25;
    pub const MIN_OCCLUDED_DISTANCE: f32 = 0.55;

    pub fn from_authored(authored: &CameraView3D, target: Vec3, reduced_motion: bool) -> Self {
        let authored_offset = authored.pose.eye - target;
        let focus = target + Vec3::Y * 0.4;
        let focus_offset = authored.pose.eye - focus;
        let to_focus = (-focus_offset).normalize_or(Vec3::NEG_Z);
        let pitch = to_focus
            .y
            .clamp(-0.99, 0.99)
            .asin()
            .clamp(Self::MIN_PITCH, Self::MAX_PITCH);
        let yaw = to_focus.x.atan2(to_focus.z);
        let distance = focus_offset
            .length()
            .clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
        Self {
            camera: authored.camera,
            authored_offset,
            authored_forward: authored.pose.forward,
            authored_up: authored.pose.up,
            target,
            yaw,
            pitch,
            distance,
            effective_distance: distance.max(Self::MIN_OCCLUDED_DISTANCE),
            eye: authored.pose.eye,
            forward: authored.pose.forward,
            user_orbited: false,
            reduced_motion,
        }
    }

    pub fn look(&mut self, delta_yaw_rad: f32, delta_pitch_rad: f32) {
        if !delta_yaw_rad.is_finite() || !delta_pitch_rad.is_finite() {
            return;
        }
        if delta_yaw_rad.abs() <= 1e-6 && delta_pitch_rad.abs() <= 1e-6 {
            return;
        }
        self.user_orbited = true;
        self.yaw = (self.yaw + delta_yaw_rad).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + delta_pitch_rad).clamp(Self::MIN_PITCH, Self::MAX_PITCH);
        self.recompute_orbit_pose();
    }

    pub fn zoom(&mut self, delta_distance: f32) {
        if !delta_distance.is_finite() || delta_distance.abs() <= 1e-6 {
            return;
        }
        self.user_orbited = true;
        self.distance =
            (self.distance + delta_distance).clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
        self.effective_distance = self.distance;
        self.recompute_orbit_pose();
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
    }

    pub fn is_user_orbited(&self) -> bool {
        self.user_orbited
    }

    pub fn distance(&self) -> f32 {
        self.distance
    }

    pub fn effective_distance(&self) -> f32 {
        self.effective_distance
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// Horizontal `(forward_xz, right_xz)` basis matching the camera's current facing.
    pub fn horizontal_basis(&self) -> (Vec3, Vec3) {
        let fwd = Vec3::new(self.forward.x, 0.0, self.forward.z).normalize_or(Vec3::NEG_Z);
        let right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
        (fwd, right)
    }

    /// Moves target smoothly toward `target` and runs optional occlusion pull-in
    /// when in orbit mode.
    pub fn update_with_occlusion(
        &mut self,
        target: Vec3,
        dt: std::time::Duration,
        mut raycast_distance: impl FnMut(Vec3, Vec3, f32) -> Option<f32>,
    ) {
        if !target.is_finite() {
            return;
        }
        let seconds = dt.as_secs_f32();
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        let remaining = if self.reduced_motion || seconds == 0.0 {
            if self.reduced_motion { 0.0 } else { 1.0 }
        } else {
            (-FOLLOW_RESPONSE * seconds).exp()
        };
        self.target += (target - self.target) * (1.0 - remaining);

        if !self.user_orbited {
            let goal = target + self.authored_offset;
            if seconds > 0.0 {
                self.eye += (goal - self.eye) * (1.0 - remaining);
            }
            self.forward = self.authored_forward;
            self.effective_distance = (self.eye - target).length();
            return;
        }

        let focus = self.target + Vec3::Y * 0.4;
        let view_dir = self.orbit_forward();
        let pull_dir = -view_dir;
        let hit_dist = raycast_distance(focus, pull_dir, self.distance);
        self.effective_distance = match hit_dist {
            Some(d) if d.is_finite() && d > 0.0 => {
                (d - Self::COLLISION_MARGIN).clamp(Self::MIN_OCCLUDED_DISTANCE, self.distance)
            }
            _ => self.distance,
        };
        self.forward = view_dir;
        self.eye = focus + pull_dir * self.effective_distance;
    }

    fn orbit_forward(&self) -> Vec3 {
        let cp = self.pitch.cos();
        Vec3::new(self.yaw.sin() * cp, self.pitch.sin(), self.yaw.cos() * cp).normalize()
    }

    fn recompute_orbit_pose(&mut self) {
        let focus = self.target + Vec3::Y * 0.4;
        let dir = self.orbit_forward();
        self.forward = dir;
        self.eye = focus - dir * self.effective_distance;
    }

    pub fn view(&self) -> CameraView3D {
        CameraView3D {
            camera: self.camera,
            pose: CameraPose3D {
                eye: self.eye,
                forward: self.forward,
                up: self.authored_up,
            },
        }
    }

    pub fn lag(&self, target: Vec3) -> f32 {
        (target + self.authored_offset - self.eye).length()
    }
}

/// Projects a world point to clip space (`x, y, z, w`, homogeneous) without
/// the perspective divide, for callers that clip against the frustum
/// themselves (the render crate's near-plane clipping). Always finite for a
/// finite `view_projection`; `w <= 0` means the point is on or behind the
/// camera plane.
pub fn project_clip(view_projection: [[f32; 4]; 4], point: Vec3) -> [f32; 4] {
    let matrix = Mat4::from_cols_array_2d(&view_projection);
    let clip = matrix.mul_vec4(Vec4::new(point.x, point.y, point.z, 1.0));
    [clip.x, clip.y, clip.z, clip.w]
}

/// Projects a world point to normalized device coordinates in `[-1, 1]^2`
/// with depth in `[0, 1]`. `None` when the point is behind the near plane or
/// outside the frustum; `Some` keeps values exactly on the planes.
pub fn project_point(view_projection: [[f32; 4]; 4], point: Vec3) -> Option<[f32; 3]> {
    let matrix = Mat4::from_cols_array_2d(&view_projection);
    let clip = matrix.mul_vec4(Vec4::new(point.x, point.y, point.z, 1.0));
    if !(clip.w.is_finite() && clip.w > 0.0) {
        return None;
    }
    let ndc = [clip.x / clip.w, clip.y / clip.w, clip.z / clip.w];
    if ndc.iter().any(|value| !value.is_finite()) {
        return None;
    }
    if ndc[0] < -1.0
        || ndc[0] > 1.0
        || ndc[1] < -1.0
        || ndc[1] > 1.0
        || ndc[2] < 0.0
        || ndc[2] > 1.0
    {
        return None;
    }
    Some(ndc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose() -> CameraPose3D {
        CameraPose3D::new(Vec3::new(0.0, 0.0, 5.0), Vec3::NEG_Z, Vec3::Y).unwrap()
    }

    #[test]
    fn projection_is_finite_and_matches_hand_computed_fov() {
        let camera = Camera3D::new(90.0, 0.5, 100.0).unwrap();
        let projection = camera.projection(2.0).unwrap();
        assert!(
            projection
                .to_cols_array()
                .iter()
                .all(|value| value.is_finite())
        );
        // A 90° vertical fov gives focal length 1: tan(45°) = 1.
        assert!((projection.col(1)[1] - 1.0).abs() < 1e-6);
        // glam: `w = h / aspect`, so aspect 2 halves the horizontal term to 0.5.
        assert!((projection.col(0)[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn validation_rejects_empty_frustum_and_garbage() {
        assert_eq!(
            Camera3D::new(0.0, 0.1, 10.0).unwrap_err(),
            Camera3DError::InvalidFov
        );
        assert_eq!(
            Camera3D::new(180.0, 0.1, 10.0).unwrap_err(),
            Camera3DError::InvalidFov
        );
        assert_eq!(
            Camera3D::new(f32::NAN, 0.1, 10.0).unwrap_err(),
            Camera3DError::InvalidFov
        );
        assert_eq!(
            Camera3D::new(60.0, 0.0, 10.0).unwrap_err(),
            Camera3DError::InvalidNear
        );
        assert_eq!(
            Camera3D::new(60.0, 0.1, 0.1).unwrap_err(),
            Camera3DError::FarNotBeyondNear
        );
        assert_eq!(
            Camera3D::new(60.0, 5.0, 1.0).unwrap_err(),
            Camera3DError::FarNotBeyondNear
        );
        assert_eq!(
            Camera3D::new(60.0, 0.1, f32::INFINITY).unwrap_err(),
            Camera3DError::InvalidFar
        );
        let camera = Camera3D::DEFAULT;
        assert_eq!(
            camera.projection(0.0).unwrap_err(),
            Camera3DError::InvalidAspect
        );
        assert_eq!(
            camera.projection(-1.0).unwrap_err(),
            Camera3DError::InvalidAspect
        );
        assert_eq!(
            camera.projection(f32::NAN).unwrap_err(),
            Camera3DError::InvalidAspect
        );
    }

    #[test]
    fn pose_orthonormalizes_and_refuses_degenerate_up() {
        // Up not perpendicular to forward is corrected, not rejected.
        let skewed = CameraPose3D::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::new(0.0, 1.0, 0.5)).unwrap();
        let (right, up, forward) = skewed.orthonormalized().unwrap();
        assert!((up.dot(forward)).abs() < 1e-6);
        assert!((right.length() - 1.0).abs() < 1e-6);
        // Up parallel to forward has no roll: rejected.
        assert_eq!(
            CameraPose3D::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::NEG_Z).unwrap_err(),
            Camera3DError::InvalidPose
        );
        assert_eq!(
            CameraPose3D::new(Vec3::ZERO, Vec3::ZERO, Vec3::Y).unwrap_err(),
            Camera3DError::InvalidPose
        );
        assert_eq!(
            CameraPose3D::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::ZERO).unwrap_err(),
            Camera3DError::InvalidPose
        );
        assert_eq!(
            CameraPose3D::new(Vec3::NAN, Vec3::NEG_Z, Vec3::Y).unwrap_err(),
            Camera3DError::InvalidPose
        );
    }

    /// The end-to-end check a 3D renderer relies on: the view-projection puts
    /// a point straight ahead at the NDC origin, a point to the right at
    /// positive x, a point behind the camera is culled, and depth grows with
    /// distance. The exported layout is row-major like the 2D path.
    #[test]
    fn view_projection_places_points_in_ndc_and_culls_behind() {
        let view = CameraView3D {
            camera: Camera3D::new(90.0, 0.5, 100.0).unwrap(),
            pose: pose(),
        };
        let vp = view.view_projection(1.0).unwrap();
        let ahead = project_point(vp, Vec3::new(0.0, 0.0, 0.0)).unwrap();
        assert!(ahead[0].abs() < 1e-5 && ahead[1].abs() < 1e-5, "{ahead:?}");
        let near_pt = project_point(vp, Vec3::new(0.0, 0.0, 4.0)).unwrap();
        let far_pt = project_point(vp, Vec3::new(0.0, 0.0, -50.0)).unwrap();
        assert!(far_pt[2] > near_pt[2], "depth must grow with distance");
        let right = project_point(vp, Vec3::new(2.0, 0.0, 0.0)).unwrap();
        assert!(
            right[0] > 0.1,
            "a point to +x must land at positive NDC x: {right:?}"
        );
        let up = project_point(vp, Vec3::new(0.0, 2.0, 0.0)).unwrap();
        assert!(up[1] > 0.1, "+y is up: {up:?}");
        // Behind the camera (eye at z=5 looking -Z; z=6 is behind).
        assert!(project_point(vp, Vec3::new(0.0, 0.0, 6.0)).is_none());
        // Beyond the far plane is culled by depth.
        assert!(project_point(vp, Vec3::new(0.0, 0.0, -200.0)).is_none());
        // Far outside the frustum laterally is culled.
        assert!(project_point(vp, Vec3::new(1000.0, 0.0, 0.0)).is_none());
    }

    fn authored() -> CameraView3D {
        let pose = CameraPose3D::new(
            Vec3::new(0.0, 3.0, 8.0),
            Vec3::new(0.0, -0.2, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        CameraView3D {
            camera: Camera3D::new(60.0, 0.1, 100.0).unwrap(),
            pose,
        }
    }

    /// Enabling the follow camera never jumps: the first frame is the
    /// authored frame, and the authored offset is kept exactly.
    #[test]
    fn follow_camera_starts_on_the_authored_frame_and_keeps_its_offset() {
        let view = authored();
        let target = Vec3::new(0.0, 1.0, 0.0);
        let mut follow = FollowCamera3D::new(&view, target, false);
        assert_eq!(follow.view(), view, "no jump on the first frame");
        assert_eq!(follow.lag(target), 0.0);
        // Move the target: the camera eases towards the same offset.
        let moved = target + Vec3::new(4.0, 0.0, 0.0);
        follow.update(moved, std::time::Duration::from_secs(10));
        assert!(follow.lag(moved) < 1e-4, "converged: {}", follow.lag(moved));
        let settled = follow.view().pose.eye - moved;
        assert!((settled - (view.pose.eye - target)).length() < 1e-3);
    }

    /// Exponential easing is frame-rate independent: ten short ticks and one
    /// long tick of the same total time put the camera in the same place.
    #[test]
    fn follow_camera_easing_does_not_depend_on_how_time_is_split() {
        let view = authored();
        let target = Vec3::new(0.0, 1.0, 0.0);
        let moved = target + Vec3::new(6.0, 0.0, 0.0);
        let mut fine = FollowCamera3D::new(&view, target, false);
        for _ in 0..10 {
            fine.update(moved, std::time::Duration::from_millis(16));
        }
        let mut coarse = FollowCamera3D::new(&view, target, false);
        coarse.update(moved, std::time::Duration::from_millis(160));
        assert!(
            (fine.view().pose.eye - coarse.view().pose.eye).length() < 1e-4,
            "fine {:?} vs coarse {:?}",
            fine.view().pose.eye,
            coarse.view().pose.eye
        );
        // Still in flight after 160 ms: the lag is exactly exp(-8 * 0.16) of 6 m.
        let expected = 6.0 * (-FOLLOW_RESPONSE * 0.16).exp();
        assert!((coarse.lag(moved) - expected).abs() < 1e-3);
    }

    /// Reduced motion snaps: the camera is at its goal after every update,
    /// whatever the tick length, so nothing drifts on screen.
    #[test]
    fn follow_camera_with_reduced_motion_snaps_to_the_target() {
        let view = authored();
        let target = Vec3::new(0.0, 1.0, 0.0);
        let mut follow = FollowCamera3D::new(&view, target, true);
        let moved = target + Vec3::new(6.0, 1.25, 0.0);
        follow.update(moved, std::time::Duration::from_millis(1));
        assert_eq!(follow.lag(moved), 0.0, "snapped on a 1 ms tick");
        let eye = follow.view().pose.eye - moved;
        assert!((eye - (view.pose.eye - target)).length() < 1e-5);
    }

    /// Garbage time or target leaves the camera where it was; a zero tick
    /// closes no distance.
    #[test]
    fn follow_camera_ignores_invalid_input() {
        let view = authored();
        let target = Vec3::new(0.0, 1.0, 0.0);
        let mut follow = FollowCamera3D::new(&view, target, false);
        let moved = target + Vec3::new(6.0, 0.0, 0.0);
        follow.update(moved, std::time::Duration::ZERO);
        assert_eq!(follow.lag(moved), 6.0, "a zero tick closes nothing");
        follow.update(Vec3::NAN, std::time::Duration::from_millis(16));
        follow.update(moved, std::time::Duration::from_secs(1));
        assert!(follow.view().pose.eye.is_finite(), "no NaN leaked in");
        // 6 m * exp(-8 * 1 s) = 2.0 mm left after one second of easing.
        let expected = 6.0 * (-FOLLOW_RESPONSE * 1.0f32).exp();
        assert!((follow.lag(moved) - expected).abs() < 1e-4);
    }

    #[test]
    fn orbit_camera_starts_unorbited_orbits_zooms_and_pulls_in_for_occlusion() {
        let view = authored();
        let target = Vec3::new(0.0, 1.0, 0.0);
        let mut orbit = OrbitCamera3D::from_authored(&view, target, true);
        assert_eq!(orbit.view(), view);
        assert!(!orbit.is_user_orbited());

        orbit.look(0.5, -0.2);
        assert!(orbit.is_user_orbited());
        let after_look = orbit.view();
        assert_ne!(after_look.pose.forward, view.pose.forward);

        let before_dist = orbit.distance();
        orbit.zoom(-2.0);
        assert!(orbit.distance() < before_dist);
        orbit.zoom(100.0);
        assert_eq!(orbit.distance(), OrbitCamera3D::MAX_DISTANCE);

        orbit.update_with_occlusion(target, std::time::Duration::from_millis(16), |_, _, _| {
            Some(3.0)
        });
        assert!(
            (orbit.effective_distance() - (3.0 - OrbitCamera3D::COLLISION_MARGIN)).abs() < 1e-4
        );

        orbit.update_with_occlusion(target, std::time::Duration::from_millis(16), |_, _, _| None);
        assert!((orbit.effective_distance() - orbit.distance()).abs() < 1e-4);
    }
}

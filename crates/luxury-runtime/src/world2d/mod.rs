use crate::{Mat4, Quat, StepPlan, Vec3};
use hecs::World;
use luxury_core::FixedClock;
use luxury_scene::{
    LoadedProject, ProjectManifest, Scene, Sprite, Transform, TriggerKind as AuthoredTriggerKind,
    Uuid,
};
use std::{collections::BTreeMap, fmt, num::NonZeroU32, time::Duration};

#[cfg(test)]
mod tests;
mod world;

/// Recoverable runtime construction, simulation or mutation error.
#[derive(Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// Authoring documents failed revalidation; the string is a validation message, not IO.
    InvalidProject(String),
    /// A transform violates the shared authoring numeric rules.
    InvalidTransform,
    /// A velocity is non-finite or larger than the supported +/-1e6 m/s range.
    InvalidVelocity,
    /// A movement axis is non-finite or longer than one.
    InvalidInput,
    /// A controller speed is non-finite or outside the supported (0,1e6] m/s range.
    InvalidController,
    /// A 2D camera definition is invalid or the selected active camera is missing.
    InvalidCamera,
    /// The requested persistent UUID is not part of this runtime world.
    UnknownEntity(Uuid),
    /// A world matrix or extracted sprite corner leaves the renderable finite range.
    WorldOutOfBounds,
    /// Fixed-timestep configuration was rejected by `luxury-core`.
    InvalidClock,
    /// The private ECS state contradicts the validated authoring graph.
    InternalInvariant,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProject(message) => write!(f, "invalid runtime project: {message}"),
            Self::InvalidTransform => f.write_str("invalid runtime transform"),
            Self::InvalidVelocity => f.write_str("invalid runtime velocity"),
            Self::InvalidInput => f.write_str("invalid runtime move input"),
            Self::InvalidController => f.write_str("invalid runtime controller"),
            Self::InvalidCamera => f.write_str("invalid runtime 2D camera"),
            Self::UnknownEntity(id) => write!(f, "unknown runtime entity: {id}"),
            Self::WorldOutOfBounds => f.write_str("runtime world transform out of bounds"),
            Self::InvalidClock => f.write_str("invalid runtime fixed clock configuration"),
            Self::InternalInvariant => f.write_str("runtime internal invariant violated"),
        }
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Clone)]
pub(super) struct Local(pub(super) Transform);

/// Local-space translation velocity in meters per simulated second.
#[derive(Clone, Copy)]
pub(super) struct Velocity(pub(super) [f32; 3]);

/// Digital/analog movement intent in local XY, with length at most one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MoveInput {
    /// `x` is right, `y` is up.
    pub axis: [f32; 2],
    /// Whether the sprint modifier is held; scales the controller speed.
    pub sprint: bool,
}

impl MoveInput {
    pub const ZERO: Self = Self {
        axis: [0.0, 0.0],
        sprint: false,
    };

    /// Accepts a finite axis whose length is at most one (small epsilon for rounding).
    /// Diagonals should be normalized by the caller; use [`MoveInput::from_digital`].
    pub fn new(axis: [f32; 2]) -> Result<Self, RuntimeError> {
        let length_squared = f64::from(axis[0]).powi(2) + f64::from(axis[1]).powi(2);
        if axis.iter().any(|value| !value.is_finite()) || length_squared > 1.0 + 1e-6 {
            return Err(RuntimeError::InvalidInput);
        }
        Ok(Self {
            axis,
            sprint: false,
        })
    }

    /// Digital directions (+x right, +y up) normalized so diagonal speed is uniform.
    pub fn from_digital(left: bool, right: bool, up: bool, down: bool) -> Self {
        Self::from_digital_sprint(left, right, up, down, false)
    }

    /// [`Self::from_digital`] with the sprint modifier held. Sprint scales the
    /// controller speed by the authored `sprint_multiplier`; it never changes
    /// the axis, so direction and collision behaviour stay the same.
    pub fn from_digital_sprint(
        left: bool,
        right: bool,
        up: bool,
        down: bool,
        sprint: bool,
    ) -> Self {
        let x = f32::from(right) - f32::from(left);
        let y = f32::from(up) - f32::from(down);
        let length = (x * x + y * y).sqrt();
        let axis = if length > 1.0 {
            [x / length, y / length]
        } else {
            [x, y]
        };
        Self { axis, sprint }
    }
}

/// Local-space controller speed in meters per second.
#[derive(Clone, Copy)]
pub(super) struct Controller {
    pub(super) speed: f32,
    /// Applied to `speed` while the sprint input is held; `1.0` means no sprint.
    pub(super) sprint_multiplier: f32,
}

/// 2D orthographic camera attached to one entity; the vertical span is in meters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera2D {
    pub vertical_span: f32,
}

#[derive(Clone, Copy)]
pub(super) struct CameraComponent(pub(super) Camera2D);

/// Authored 2D collision half-extents in local meters. World bounds are a conservative AABB of
/// the transformed local box; rotation and scale can enlarge it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collider2D {
    pub half_extents: [f32; 2],
}

#[derive(Clone, Copy)]
pub(super) struct ColliderComponent(pub(super) Collider2D);

/// Role of an authored non-blocking gameplay trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    /// Collected when the player overlaps it; collecting every goal wins.
    Goal,
    /// Ends the run with [`GameStatus::Lost`] when the player overlaps it.
    Hazard,
}

/// Authored trigger volume in local meters. World overlap uses a conservative transformed AABB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trigger2D {
    pub kind: TriggerKind,
    pub half_extents: [f32; 2],
}

#[derive(Clone, Copy)]
pub(super) struct TriggerComponent {
    pub(super) trigger: Trigger2D,
    pub(super) active: bool,
}

/// Outcome of the current run. Once a run is won or lost, simulation steps are frozen until
/// [`RuntimeWorld::restart_game`] or [`RuntimeRunner::restart_game`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameStatus {
    Playing,
    Won,
    Lost,
}

/// Read-only HUD-facing snapshot of the current run. It is a data model, not rendered UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameHud {
    pub status: GameStatus,
    pub goals_total: u32,
    pub goals_collected: u32,
    pub goals_remaining: u32,
    pub tick: u64,
}

pub(super) struct GameUpdate {
    pub(super) status: GameStatus,
    pub(super) collected: Vec<Uuid>,
}

/// Internal world-space axis-aligned bounds. Touching edges are not an overlap.
#[derive(Debug, Clone, Copy)]
pub(super) struct Aabb2 {
    pub(super) min: [f32; 2],
    pub(super) max: [f32; 2],
}

impl Aabb2 {
    fn overlaps(self, other: Self) -> bool {
        self.min[0] < other.max[0]
            && other.min[0] < self.max[0]
            && self.min[1] < other.max[1]
            && other.min[1] < self.max[1]
    }
}

/// Renderer-facing snapshot of the active 2D camera. Aspect and projection are renderer state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraView2D {
    pub entity_id: Uuid,
    pub center: [f32; 2],
    pub vertical_span: f32,
}

#[derive(Clone, Copy)]
pub(super) struct WorldMatrix(pub(super) Mat4);

#[derive(Clone, Copy)]
pub(super) struct Parent(pub(super) Option<Uuid>);

pub(super) struct EntityMeta {
    pub(super) name: String,
    pub(super) sprite: Option<Sprite>,
}

/// Borrowed read view of one runtime entity. Transform values are copied scalars so the
/// ECS borrow guard does not escape; name and sprite borrow immutable runtime metadata.
#[derive(Debug, Clone)]
pub struct EntityView<'a> {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: &'a str,
    pub local_transform: Transform,
    /// Column-major 4x4 matrix in meters, matching [`Transform`] units.
    pub world_matrix: [[f32; 4]; 4],
    pub sprite: Option<&'a Sprite>,
}

/// Renderer-facing sprite quad in authoring document paint order. Texture identity stays a
/// persistent asset UUID; the caller resolves it to its own texture table.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteInstance {
    pub entity_id: Uuid,
    pub texture_id: Uuid,
    /// World-space bottom-left, bottom-right, top-right, top-left corners.
    pub corners: [[f32; 3]; 4],
    pub tint: [f32; 4],
}

pub use world::RuntimeWorld;

/// Clamps one axis of a world-space translation against static AABBs. `axis` is 0 for X and 1
/// for Y; the perpendicular interval is constant during the sweep. Touching edges do not
/// collide, and an already-overlapping start stops rather than pushing out.
pub(super) fn sweep_axis(aabb: Aabb2, axis: usize, delta: f32, obstacles: &[Aabb2]) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    let perpendicular = 1 - axis;
    let mut allowed = delta;
    for obstacle in obstacles {
        if obstacle.min[perpendicular] >= aabb.max[perpendicular]
            || obstacle.max[perpendicular] <= aabb.min[perpendicular]
        {
            continue;
        }
        if delta > 0.0 {
            if obstacle.max[axis] <= aabb.min[axis] {
                continue;
            }
            allowed = allowed.min(obstacle.min[axis] - aabb.max[axis]);
        } else {
            if obstacle.min[axis] >= aabb.max[axis] {
                continue;
            }
            allowed = allowed.max(obstacle.max[axis] - aabb.min[axis]);
        }
    }
    if delta > 0.0 {
        allowed.max(0.0)
    } else {
        allowed.min(0.0)
    }
}

pub(super) fn aabb_from_matrix(
    matrix: Mat4,
    half_extents: [f32; 2],
) -> Result<Aabb2, RuntimeError> {
    let [half_x, half_y] = half_extents;
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for sign_x in [-1.0, 1.0] {
        for sign_y in [-1.0, 1.0] {
            let corner = matrix.transform_point3(Vec3::new(sign_x * half_x, sign_y * half_y, 0.0));
            if !world_value(corner.x) || !world_value(corner.y) {
                return Err(RuntimeError::WorldOutOfBounds);
            }
            min[0] = min[0].min(corner.x);
            min[1] = min[1].min(corner.y);
            max[0] = max[0].max(corner.x);
            max[1] = max[1].max(corner.y);
        }
    }
    Ok(Aabb2 { min, max })
}

pub(super) fn world_value(value: f32) -> bool {
    value.is_finite() && value.abs() <= 1e9
}

/// Fixed-step driver around one [`RuntimeWorld`]. Wall-clock frame time is accepted in
/// bounded chunks, converted to whole ticks by `luxury_core::FixedClock`, and the remainder is
/// exposed as interpolation alpha. This is not a deterministic cross-platform physics clock.
#[derive(Debug)]
pub struct RuntimeRunner {
    world: RuntimeWorld,
    clock: FixedClock,
}

impl RuntimeRunner {
    /// `step` is the fixed simulation step, `max_frame` caps one frame's accepted wall time,
    /// and `max_steps` caps catch-up. Invalid configuration yields [`RuntimeError::InvalidClock`].
    pub fn new(
        world: RuntimeWorld,
        step: Duration,
        max_frame: Duration,
        max_steps: NonZeroU32,
    ) -> Result<Self, RuntimeError> {
        let clock =
            FixedClock::new(step, max_frame, max_steps).map_err(|_| RuntimeError::InvalidClock)?;
        Ok(Self { world, clock })
    }

    /// Advances wall time and runs every whole fixed step in order. A rejected tick leaves its
    /// own world state unchanged; earlier ticks already run in this call remain committed and
    /// the rest of the frame is skipped, so callers should stop on error.
    pub fn advance(&mut self, elapsed: Duration) -> Result<StepPlan, RuntimeError> {
        let step = self.clock.step();
        let plan = self.clock.advance(elapsed);
        for _ in 0..plan.steps {
            self.world.step(step)?;
        }
        Ok(plan)
    }

    /// Discards accumulated wall-clock remainder, for pause/resume.
    pub fn reset_clock(&mut self) {
        self.clock.reset();
    }

    /// Restarts the run and discards accumulated wall-clock remainder so the first frame after
    /// restart cannot catch up pre-restart time.
    pub fn restart_game(&mut self) -> Result<(), RuntimeError> {
        self.world.restart_game()?;
        self.clock.reset();
        Ok(())
    }

    pub fn world(&self) -> &RuntimeWorld {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut RuntimeWorld {
        &mut self.world
    }

    pub fn tick(&self) -> u64 {
        self.world.tick()
    }
}

pub(super) fn local_matrix(transform: &Transform) -> Mat4 {
    let rotation = Quat::from_array(transform.rotation).normalize();
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(transform.scale),
        rotation,
        Vec3::from_array(transform.translation),
    )
}

//! Ergonomic `GameHooks3D` facade for building 3D games directly on `luxury-runtime`.
//!
//! Pure CPU / zero `winit`, zero `egui`, zero GPU dependencies:
//! - [`Prefab3D`] + [`spawn_prefab`] / [`despawn_entity`] (1-call validated spawn/despawn)
//! - [`raycast_masked`] / [`sphere_cast_masked`] (layer-filtered, zero self-hit)
//! - [`ContactEdgeTracker`] (preallocated double-buffered Enter / Stay / Exit diffs)
//! - [`InputActionMap`] (action names → held / edge / axis states)
//! - [`FirstPersonCamera3D`] (`±89°` pitch clamp + smooth eye offset)
//! - [`CursorGrabRequest`] (pure-data host contract)

use crate::{
    Body3D, Camera3D, CameraPose3D, CameraView3D, CollisionFilter, ContactEvent3D, Material3D,
    Quat, RaycastHit3D, TriggerEvent3D, Vec3, World3D, World3DError,
};
use luxury_scene::{AssetBinding, ColliderShape3D, Uuid};
use std::collections::HashMap;

/// Pure-data request asking a windowing host (`winit`, etc.) to update cursor confinement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorGrabRequest {
    #[default]
    Free,
    Confined,
    Locked,
}

/// Reusable template describing a 3D gameplay entity/prop spawned with one call.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefab3D {
    pub half_extents: [f32; 3],
    pub scale: [f32; 3],
    pub shape: ColliderShape3D,
    pub dynamic: bool,
    pub material: Material3D,
    pub mass_kg: Option<f32>,
    pub collision_filter: CollisionFilter,
    pub asset: Option<AssetBinding>,
    pub active: bool,
}

impl Default for Prefab3D {
    fn default() -> Self {
        Self {
            half_extents: [0.5, 0.5, 0.5],
            scale: [1.0, 1.0, 1.0],
            shape: ColliderShape3D::Box,
            dynamic: true,
            material: Material3D::WOOD,
            mass_kg: None,
            collision_filter: CollisionFilter::ALL,
            asset: None,
            active: true,
        }
    }
}

impl Prefab3D {
    /// Validates geometry, mass, and scale bounds before constructing a runtime [`Body3D`].
    pub fn validate(&self) -> Result<(), World3DError> {
        if self
            .half_extents
            .iter()
            .chain(self.scale.iter())
            .any(|v| !v.is_finite() || *v <= 0.0 || *v > 1e5)
        {
            return Err(World3DError::InvalidExtents);
        }
        if let Some(m) = self.mass_kg
            && (!m.is_finite() || m <= 0.0 || m > 1e9)
        {
            return Err(World3DError::InvalidExtents);
        }
        Ok(())
    }
}

/// Spawns a validated [`Prefab3D`] at `(position, rotation)`.
///
/// When `explicit_id` is `Some(id)`, inserts at that persistent ID via [`World3D::insert`]
/// (rejecting duplicates). When `None`, allocates a deterministic runtime ID via [`World3D::spawn_body`].
pub fn spawn_prefab(
    world: &mut World3D,
    prefab: &Prefab3D,
    position: [f32; 3],
    rotation: Quat,
    explicit_id: Option<Uuid>,
) -> Result<Uuid, World3DError> {
    prefab.validate()?;
    if position.iter().any(|v| !v.is_finite() || v.abs() > 1e8) {
        return Err(World3DError::WorldOutOfBounds);
    }
    if !rotation.is_finite() || rotation.length_squared() <= 1e-8 {
        return Err(World3DError::InvalidExtents);
    }
    let mut body = if prefab.dynamic {
        Body3D::dynamic_box(position, prefab.half_extents)
    } else {
        Body3D::static_box(position, prefab.half_extents)
    };
    body = body
        .with_rotation(rotation.normalize())
        .with_scale(prefab.scale)
        .with_shape(prefab.shape)
        .with_material(prefab.material)
        .with_collision_filter(prefab.collision_filter)
        .with_asset(prefab.asset)
        .with_active(prefab.active);
    if let Some(mass) = prefab.mass_kg {
        body = body.with_mass_kg(mass);
    }
    if let Some(id) = explicit_id {
        world.insert(id, body)?;
        Ok(id)
    } else {
        world.spawn_body(body)
    }
}

/// Removes a spawned runtime entity/body safely by UUID.
pub fn despawn_entity(world: &mut World3D, id: Uuid) -> Result<(), World3DError> {
    world.despawn_body(id)
}

/// Layer-filtered raycast reusing caller-owned `scratch` (zero steady-state allocations, zero self-hit).
pub fn raycast_masked(
    world: &World3D,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
    layer_mask: u32,
    ignore_body: Option<Uuid>,
    scratch: &mut Vec<u32>,
) -> Option<RaycastHit3D> {
    world.raycast_with_filter(
        origin,
        direction,
        max_distance,
        layer_mask,
        ignore_body,
        scratch,
    )
}

/// Layer-filtered sphere cast excluding `ignore_body` (zero self-hit).
pub fn sphere_cast_masked(
    world: &World3D,
    origin: [f32; 3],
    direction: [f32; 3],
    radius: f32,
    max_distance: f32,
    layer_mask: u32,
    ignore_body: Option<Uuid>,
) -> Option<RaycastHit3D> {
    world.sphere_cast(
        origin,
        direction,
        radius,
        max_distance,
        layer_mask,
        ignore_body,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactEdgeKind {
    Enter,
    Stay,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactEdgeEvent {
    pub body_a: Uuid,
    pub body_b: Uuid,
    pub kind: ContactEdgeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEdgeKind {
    Enter,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerEdgeEvent {
    pub trigger_id: Uuid,
    pub kind: TriggerEdgeKind,
}

/// Double-buffered sorted-pair tracker producing deduplicated `Enter` / `Stay` / `Exit`
/// physics and trigger edge events with zero heap allocations after warmup.
#[derive(Debug, Clone, Default)]
pub struct ContactEdgeTracker {
    prev_pairs: Vec<(Uuid, Uuid)>,
    curr_pairs: Vec<(Uuid, Uuid)>,
    contact_out: Vec<ContactEdgeEvent>,
    prev_triggers: Vec<Uuid>,
    curr_triggers: Vec<Uuid>,
    trigger_out: Vec<TriggerEdgeEvent>,
}

impl ContactEdgeTracker {
    pub fn with_capacity(contacts: usize, triggers: usize) -> Self {
        Self {
            prev_pairs: Vec::with_capacity(contacts),
            curr_pairs: Vec::with_capacity(contacts),
            contact_out: Vec::with_capacity(contacts * 2),
            prev_triggers: Vec::with_capacity(triggers),
            curr_triggers: Vec::with_capacity(triggers),
            trigger_out: Vec::with_capacity(triggers * 2),
        }
    }

    pub fn reset(&mut self) {
        self.prev_pairs.clear();
        self.curr_pairs.clear();
        self.contact_out.clear();
        self.prev_triggers.clear();
        self.curr_triggers.clear();
        self.trigger_out.clear();
    }

    /// Computes canonical deduplicated `Enter`/`Stay`/`Exit` edges from the current tick's impacts.
    pub fn update_contacts(&mut self, events: &[ContactEvent3D]) -> &[ContactEdgeEvent] {
        self.curr_pairs.clear();
        for ev in events {
            let pair = if ev.body_a <= ev.body_b {
                (ev.body_a, ev.body_b)
            } else {
                (ev.body_b, ev.body_a)
            };
            self.curr_pairs.push(pair);
        }
        self.curr_pairs.sort_unstable();
        self.curr_pairs.dedup();

        self.contact_out.clear();
        let (mut i, mut j) = (0usize, 0usize);
        while i < self.prev_pairs.len() && j < self.curr_pairs.len() {
            match self.prev_pairs[i].cmp(&self.curr_pairs[j]) {
                std::cmp::Ordering::Less => {
                    let (body_a, body_b) = self.prev_pairs[i];
                    self.contact_out.push(ContactEdgeEvent {
                        body_a,
                        body_b,
                        kind: ContactEdgeKind::Exit,
                    });
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    let (body_a, body_b) = self.curr_pairs[j];
                    self.contact_out.push(ContactEdgeEvent {
                        body_a,
                        body_b,
                        kind: ContactEdgeKind::Enter,
                    });
                    j += 1;
                }
                std::cmp::Ordering::Equal => {
                    let (body_a, body_b) = self.curr_pairs[j];
                    self.contact_out.push(ContactEdgeEvent {
                        body_a,
                        body_b,
                        kind: ContactEdgeKind::Stay,
                    });
                    i += 1;
                    j += 1;
                }
            }
        }
        for &(body_a, body_b) in &self.prev_pairs[i..] {
            self.contact_out.push(ContactEdgeEvent {
                body_a,
                body_b,
                kind: ContactEdgeKind::Exit,
            });
        }
        for &(body_a, body_b) in &self.curr_pairs[j..] {
            self.contact_out.push(ContactEdgeEvent {
                body_a,
                body_b,
                kind: ContactEdgeKind::Enter,
            });
        }
        std::mem::swap(&mut self.prev_pairs, &mut self.curr_pairs);
        &self.contact_out
    }

    /// Computes deduplicated `Enter`/`Exit` edges from the current tick's active trigger events.
    pub fn update_triggers(&mut self, events: &[TriggerEvent3D]) -> &[TriggerEdgeEvent] {
        self.curr_triggers.clear();
        for ev in events {
            match ev.event {
                crate::TriggerEventKind3D::OnEnter | crate::TriggerEventKind3D::OnStay => {
                    self.curr_triggers.push(ev.trigger_id);
                }
                crate::TriggerEventKind3D::OnExit | crate::TriggerEventKind3D::OnInteract => {}
            }
        }
        self.curr_triggers.sort_unstable();
        self.curr_triggers.dedup();

        self.trigger_out.clear();
        let (mut i, mut j) = (0usize, 0usize);
        while i < self.prev_triggers.len() && j < self.curr_triggers.len() {
            match self.prev_triggers[i].cmp(&self.curr_triggers[j]) {
                std::cmp::Ordering::Less => {
                    self.trigger_out.push(TriggerEdgeEvent {
                        trigger_id: self.prev_triggers[i],
                        kind: TriggerEdgeKind::Exit,
                    });
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    self.trigger_out.push(TriggerEdgeEvent {
                        trigger_id: self.curr_triggers[j],
                        kind: TriggerEdgeKind::Enter,
                    });
                    j += 1;
                }
                std::cmp::Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
            }
        }
        for &trigger_id in &self.prev_triggers[i..] {
            self.trigger_out.push(TriggerEdgeEvent {
                trigger_id,
                kind: TriggerEdgeKind::Exit,
            });
        }
        for &trigger_id in &self.curr_triggers[j..] {
            self.trigger_out.push(TriggerEdgeEvent {
                trigger_id,
                kind: TriggerEdgeKind::Enter,
            });
        }
        std::mem::swap(&mut self.prev_triggers, &mut self.curr_triggers);
        &self.trigger_out
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ActionState {
    pressed: bool,
    just_pressed: bool,
    just_released: bool,
}

/// Host-agnostic named action and analog axis map (`winit`-free).
#[derive(Debug, Clone, Default)]
pub struct InputActionMap {
    actions: HashMap<String, ActionState>,
    axes: HashMap<String, f32>,
}

impl InputActionMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an action name (idempotent).
    pub fn register_action(&mut self, name: &str) {
        self.actions.entry(name.to_owned()).or_default();
    }

    /// Clears per-tick edge flags (`just_pressed` / `just_released`) at the start of each tick.
    pub fn begin_tick(&mut self) {
        for state in self.actions.values_mut() {
            state.just_pressed = false;
            state.just_released = false;
        }
    }

    /// Updates pressed state of an action, automatically deriving rising/falling edge flags.
    pub fn set_pressed(&mut self, name: &str, pressed: bool) {
        if let Some(state) = self.actions.get_mut(name) {
            if pressed && !state.pressed {
                state.just_pressed = true;
            } else if !pressed && state.pressed {
                state.just_released = true;
            }
            state.pressed = pressed;
            return;
        }
        self.actions.insert(
            name.to_owned(),
            ActionState {
                pressed,
                just_pressed: pressed,
                just_released: false,
            },
        );
    }

    pub fn is_pressed(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|s| s.pressed)
    }

    pub fn just_pressed(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|s| s.just_pressed)
    }

    pub fn just_released(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|s| s.just_released)
    }

    pub fn set_axis(&mut self, name: &str, value: f32) {
        let clamped = if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        if let Some(slot) = self.axes.get_mut(name) {
            *slot = clamped;
        } else {
            self.axes.insert(name.to_owned(), clamped);
        }
    }

    pub fn axis(&self, name: &str) -> f32 {
        self.axes.get(name).copied().unwrap_or(0.0)
    }
}

const MAX_FPS_PITCH_RAD: f32 = 89.0 * (std::f32::consts::PI / 180.0);

/// Pure-math first-person camera rig with `±89°` pitch clamping and optional eye smoothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstPersonCamera3D {
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub eye_offset: Vec3,
    pub eye: Vec3,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// Exponential eye smoothing rate (1/s); `0.0` snaps instantaneously.
    pub follow_smoothing: f32,
}

impl Default for FirstPersonCamera3D {
    fn default() -> Self {
        Self {
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            eye_offset: Vec3::new(0.0, 1.65, 0.0),
            eye: Vec3::new(0.0, 1.65, 0.0),
            fov_y: 70.0,
            near: 0.08,
            far: 500.0,
            follow_smoothing: 0.0,
        }
    }
}

impl FirstPersonCamera3D {
    pub fn new(anchor: Vec3, eye_offset: Vec3, fov_y: f32) -> Self {
        Self {
            eye_offset,
            eye: anchor + eye_offset,
            fov_y: if fov_y.is_finite() {
                fov_y.clamp(20.0, 130.0)
            } else {
                70.0
            },
            ..Self::default()
        }
    }

    /// Applies mouse/stick yaw & pitch deltas (radians) with strict `±89°` pitch clamp.
    pub fn look(&mut self, delta_yaw_rad: f32, delta_pitch_rad: f32) {
        if delta_yaw_rad.is_finite() {
            self.yaw_rad = (self.yaw_rad + delta_yaw_rad).rem_euclid(std::f32::consts::TAU);
        }
        if delta_pitch_rad.is_finite() {
            self.pitch_rad =
                (self.pitch_rad + delta_pitch_rad).clamp(-MAX_FPS_PITCH_RAD, MAX_FPS_PITCH_RAD);
        }
    }

    /// Advances the eye position toward `anchor + eye_offset`.
    pub fn update(&mut self, anchor: Vec3, dt_secs: f32) {
        let target = anchor + self.eye_offset;
        if self.follow_smoothing <= 0.0 || dt_secs <= 0.0 || !dt_secs.is_finite() {
            self.eye = target;
            return;
        }
        let alpha = (1.0 - (-self.follow_smoothing * dt_secs).exp()).clamp(0.0, 1.0);
        self.eye = self.eye.lerp(target, alpha);
    }

    /// Unit forward look direction derived from `yaw_rad` and clamped `pitch_rad`.
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw_rad.sin_cos();
        let (sp, cp) = self.pitch_rad.sin_cos();
        Vec3::new(sy * cp, sp, -cy * cp).normalize_or(Vec3::NEG_Z)
    }

    /// Builds a validated [`CameraView3D`] suitable for rendering and raycast aiming.
    pub fn view(&self) -> Result<CameraView3D, crate::Camera3DError> {
        let camera = Camera3D::new(self.fov_y, self.near, self.far)?;
        let pose = CameraPose3D::new(self.eye, self.forward(), Vec3::Y)?;
        Ok(CameraView3D { camera, pose })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TriggerKind3D, World3D};

    #[test]
    fn prefab_spawn_despawn_and_validation() {
        let mut world = World3D::with_gravity(9.81).unwrap();
        let prefab = Prefab3D {
            half_extents: [0.4, 0.4, 0.4],
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_DYNAMIC,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        let id = spawn_prefab(&mut world, &prefab, [0.0, 2.0, 0.0], Quat::IDENTITY, None).unwrap();
        assert!(world.body(id).is_some());
        despawn_entity(&mut world, id).unwrap();
        assert!(world.body(id).is_none());

        // Duplicate explicit ID rejected.
        let fixed = Uuid::from_u128(42);
        spawn_prefab(
            &mut world,
            &prefab,
            [2.0, 2.0, 0.0],
            Quat::IDENTITY,
            Some(fixed),
        )
        .unwrap();
        assert_eq!(
            spawn_prefab(
                &mut world,
                &prefab,
                [4.0, 2.0, 0.0],
                Quat::IDENTITY,
                Some(fixed)
            ),
            Err(World3DError::DuplicateBody(fixed))
        );

        // NaN position and bad half_extents rejected.
        assert!(
            spawn_prefab(
                &mut world,
                &prefab,
                [f32::NAN, 0.0, 0.0],
                Quat::IDENTITY,
                None
            )
            .is_err()
        );
        let bad = Prefab3D {
            half_extents: [-1.0, 0.5, 0.5],
            ..prefab
        };
        assert!(spawn_prefab(&mut world, &bad, [0.0, 5.0, 0.0], Quat::IDENTITY, None).is_err());
    }

    #[test]
    fn masked_raycast_and_sphere_cast_filter_layers_and_skip_self() {
        let mut world = World3D::with_gravity(9.81).unwrap();
        let player_id = Uuid::from_u128(101);
        let enemy_id = Uuid::from_u128(102);

        let player_prefab = Prefab3D {
            half_extents: [0.5, 1.0, 0.5],
            dynamic: false,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_PLAYER,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        let enemy_prefab = Prefab3D {
            half_extents: [0.5, 1.0, 0.5],
            dynamic: false,
            collision_filter: CollisionFilter {
                layer: CollisionFilter::LAYER_DYNAMIC,
                mask: u32::MAX,
            },
            ..Prefab3D::default()
        };
        spawn_prefab(
            &mut world,
            &player_prefab,
            [0.0, 1.0, 0.0],
            Quat::IDENTITY,
            Some(player_id),
        )
        .unwrap();
        spawn_prefab(
            &mut world,
            &enemy_prefab,
            [0.0, 1.0, -5.0],
            Quat::IDENTITY,
            Some(enemy_id),
        )
        .unwrap();

        let mut scratch = Vec::new();
        // Ignoring self hits enemy on LAYER_DYNAMIC.
        let hit = raycast_masked(
            &world,
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            20.0,
            CollisionFilter::LAYER_DYNAMIC,
            Some(player_id),
            &mut scratch,
        )
        .expect("raycast hits enemy");
        assert_eq!(hit.body_id, enemy_id);

        // Mask excluding LAYER_DYNAMIC misses enemy cleanly.
        assert!(
            raycast_masked(
                &world,
                [0.0, 1.0, 0.0],
                [0.0, 0.0, -1.0],
                20.0,
                CollisionFilter::LAYER_WORLD,
                Some(player_id),
                &mut scratch,
            )
            .is_none()
        );

        let sweep = sphere_cast_masked(
            &world,
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            0.25,
            20.0,
            CollisionFilter::LAYER_DYNAMIC,
            Some(player_id),
        )
        .expect("sphere cast hits enemy");
        assert_eq!(sweep.body_id, enemy_id);
    }

    #[test]
    fn contact_edge_tracker_emits_enter_stay_exit_and_resets() {
        let mut tracker = ContactEdgeTracker::with_capacity(8, 4);
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        let ev = ContactEvent3D {
            body_a: b,
            body_b: a,
            impact_speed: 3.0,
            point: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
        };
        // Duplicate reversed contact collapses to 1 Enter event.
        let e1 = tracker.update_contacts(&[
            ev,
            ContactEvent3D {
                body_a: a,
                body_b: b,
                ..ev
            },
        ]);
        assert_eq!(e1.len(), 1);
        assert_eq!(e1[0].kind, ContactEdgeKind::Enter);
        assert_eq!((e1[0].body_a, e1[0].body_b), (a, b));

        let e2 = tracker.update_contacts(&[ev]);
        assert_eq!(e2.len(), 1);
        assert_eq!(e2[0].kind, ContactEdgeKind::Stay);

        let e3 = tracker.update_contacts(&[]);
        assert_eq!(e3.len(), 1);
        assert_eq!(e3[0].kind, ContactEdgeKind::Exit);

        let t_id = Uuid::from_u128(99);
        let tev = TriggerEvent3D {
            trigger_id: t_id,
            kind: TriggerKind3D::Zone,
            event: crate::TriggerEventKind3D::OnEnter,
        };
        assert_eq!(
            tracker.update_triggers(&[tev])[0].kind,
            TriggerEdgeKind::Enter
        );
        assert!(tracker.update_triggers(&[tev]).is_empty());
        assert_eq!(tracker.update_triggers(&[])[0].kind, TriggerEdgeKind::Exit);

        tracker.reset();
        assert_eq!(
            tracker.update_contacts(&[ev])[0].kind,
            ContactEdgeKind::Enter
        );
    }

    #[test]
    fn input_action_map_and_fps_camera_behave_deterministically() {
        let mut input = InputActionMap::new();
        input.register_action("fire");
        input.set_pressed("fire", true);
        assert!(input.is_pressed("fire") && input.just_pressed("fire"));
        input.begin_tick();
        assert!(input.is_pressed("fire") && !input.just_pressed("fire"));
        input.set_pressed("fire", false);
        assert!(!input.is_pressed("fire") && input.just_released("fire"));
        input.begin_tick();
        assert!(!input.just_released("fire"));
        input.set_axis("move_x", 2.5);
        assert_eq!(input.axis("move_x"), 1.0);
        input.set_axis("move_x", f32::NAN);
        assert_eq!(input.axis("move_x"), 0.0);

        let mut cam = FirstPersonCamera3D::new(Vec3::ZERO, Vec3::new(0.0, 1.7, 0.0), 75.0);
        cam.look(0.0, 10.0);
        assert!((cam.pitch_rad - MAX_FPS_PITCH_RAD).abs() < 1e-5);
        cam.look(0.0, -20.0);
        assert!((cam.pitch_rad + MAX_FPS_PITCH_RAD).abs() < 1e-5);
        assert!(cam.view().is_ok());
        assert_eq!(CursorGrabRequest::default(), CursorGrabRequest::Free);
    }
}

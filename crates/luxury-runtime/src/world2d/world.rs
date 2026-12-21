use super::*;

/// Validated CPU world with persistent UUID addressing and explicit hierarchy.
pub struct RuntimeWorld {
    project_id: Uuid,
    scene_id: Uuid,
    world: World,
    index: BTreeMap<Uuid, hecs::Entity>,
    metadata: BTreeMap<Uuid, EntityMeta>,
    roots: Vec<Uuid>,
    paint_order: Vec<Uuid>,
    input: MoveInput,
    active_camera: Option<Uuid>,
    player: Option<Uuid>,
    initial_transforms: BTreeMap<Uuid, Transform>,
    game_status: GameStatus,
    goals_total: u32,
    goals_collected: u32,
    tick: u64,
}

impl fmt::Debug for RuntimeWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeWorld")
            .field("project_id", &self.project_id)
            .field("scene_id", &self.scene_id)
            .field("entities", &self.index.len())
            .field("roots", &self.roots)
            .finish()
    }
}

impl RuntimeWorld {
    /// Builds a runtime world from a loaded project, revalidating its scene first.
    pub fn from_project(project: &LoadedProject) -> Result<Self, RuntimeError> {
        Self::from_documents(&project.manifest, &project.scene)
    }

    /// Builds a runtime world from documents that may still have public fields edited.
    /// The scene is revalidated against the manifest; no filesystem or GPU work occurs.
    pub fn from_documents(manifest: &ProjectManifest, scene: &Scene) -> Result<Self, RuntimeError> {
        scene
            .validate(manifest)
            .map_err(|error| RuntimeError::InvalidProject(error.to_string()))?;
        if let Some(gameplay) = &scene.gameplay
            && let Some(player) = scene
                .entities
                .iter()
                .find(|entity| entity.id == gameplay.player)
            && player.collider.is_some()
            && player.parent.is_some()
        {
            return Err(RuntimeError::InvalidProject(
                "player collider requires a root entity".into(),
            ));
        }
        let mut world = World::new();
        let mut index = BTreeMap::new();
        let mut metadata = BTreeMap::new();
        let mut roots = Vec::new();
        let mut initial_transforms = BTreeMap::new();
        let mut goals_total = 0_u32;
        for entity in &scene.entities {
            let handle = world.spawn((
                Local(entity.transform.clone()),
                WorldMatrix(Mat4::IDENTITY),
                Parent(entity.parent),
            ));
            if let Some(collider) = &entity.collider {
                world
                    .insert_one(
                        handle,
                        ColliderComponent(Collider2D {
                            half_extents: collider.half_extents,
                        }),
                    )
                    .map_err(|_| RuntimeError::InternalInvariant)?;
            }
            if let Some(trigger) = &entity.trigger {
                let kind = match trigger.kind {
                    AuthoredTriggerKind::Goal => TriggerKind::Goal,
                    AuthoredTriggerKind::Hazard => TriggerKind::Hazard,
                    AuthoredTriggerKind::Interactive | AuthoredTriggerKind::Zone => {
                        return Err(RuntimeError::InternalInvariant);
                    }
                };
                if kind == TriggerKind::Goal {
                    goals_total = goals_total
                        .checked_add(1)
                        .ok_or(RuntimeError::InternalInvariant)?;
                }
                world
                    .insert_one(
                        handle,
                        TriggerComponent {
                            trigger: Trigger2D {
                                kind,
                                half_extents: trigger.half_extents,
                            },
                            active: true,
                        },
                    )
                    .map_err(|_| RuntimeError::InternalInvariant)?;
            }
            initial_transforms.insert(entity.id, entity.transform.clone());
            index.insert(entity.id, handle);
            metadata.insert(
                entity.id,
                EntityMeta {
                    name: entity.name.clone(),
                    sprite: entity.sprite.clone(),
                },
            );
            if entity.parent.is_none() {
                roots.push(entity.id);
            }
        }
        roots.sort_unstable();
        let mut runtime = Self {
            project_id: manifest.project_id,
            scene_id: scene.id,
            world,
            index,
            metadata,
            roots,
            paint_order: scene.entities.iter().map(|entity| entity.id).collect(),
            input: MoveInput::ZERO,
            active_camera: None,
            player: None,
            initial_transforms,
            game_status: GameStatus::Playing,
            goals_total,
            goals_collected: 0,
            tick: 0,
        };
        let matrices = runtime.compute_world_transforms(&BTreeMap::new())?;
        runtime.apply_world_transforms(&matrices)?;
        if let Some(gameplay) = &scene.gameplay {
            runtime.player = Some(gameplay.player);
            runtime.set_controller(gameplay.player, gameplay.move_speed)?;
            runtime.set_sprint_multiplier(gameplay.player, gameplay.sprint_multiplier)?;
            runtime.set_camera(
                gameplay.camera.entity,
                Camera2D {
                    vertical_span: gameplay.camera.vertical_span,
                },
            )?;
            runtime.set_active_camera(Some(gameplay.camera.entity))?;
        }
        Ok(runtime)
    }

    pub fn project_id(&self) -> Uuid {
        self.project_id
    }

    pub fn scene_id(&self) -> Uuid {
        self.scene_id
    }

    pub fn entity_count(&self) -> usize {
        self.index.len()
    }

    /// Number of committed simulation ticks. Construction and direct authoring mutations do
    /// not increment it; only [`RuntimeWorld::step`] does.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Persistent IDs in deterministic UUID order, independent of ECS archetype order.
    pub fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.index.keys().copied()
    }

    /// Root persistent IDs in deterministic UUID order.
    pub fn root_ids(&self) -> &[Uuid] {
        &self.roots
    }

    /// Returns `None` for an unknown UUID.
    pub fn entity(&self, id: Uuid) -> Option<EntityView<'_>> {
        let handle = *self.index.get(&id)?;
        let meta = self.metadata.get(&id)?;
        Some(EntityView {
            id,
            parent_id: self.parent_of(handle)?,
            name: &meta.name,
            local_transform: self.local_of(handle)?,
            world_matrix: self.world_matrix_of(handle)?.0.to_cols_array_2d(),
            sprite: meta.sprite.as_ref(),
        })
    }

    /// Local transform copy; `None` for an unknown UUID.
    pub fn local_transform(&self, id: Uuid) -> Option<Transform> {
        self.local_of(*self.index.get(&id)?)
    }

    /// World matrix copy; `None` for an unknown UUID.
    pub fn world_matrix(&self, id: Uuid) -> Option<[[f32; 4]; 4]> {
        self.world_matrix_of(*self.index.get(&id)?)
            .map(|matrix| matrix.0.to_cols_array_2d())
    }

    /// Extracts sprite quads in authoring document paint order. Texture identity is the
    /// persistent asset UUID; no PNG decoding or GPU work occurs. Returns
    /// [`RuntimeError::WorldOutOfBounds`] if a corner leaves the finite +/-1e9 range.
    pub fn sprite_instances(&self) -> Result<Vec<SpriteInstance>, RuntimeError> {
        let mut instances = Vec::new();
        for id in &self.paint_order {
            let Some(meta) = self.metadata.get(id) else {
                return Err(RuntimeError::InternalInvariant);
            };
            let Some(sprite) = &meta.sprite else {
                continue;
            };
            let handle = *self.index.get(id).ok_or(RuntimeError::InternalInvariant)?;
            let world = self
                .world_matrix_of(handle)
                .ok_or(RuntimeError::InternalInvariant)?
                .0;
            let [width, height] = sprite.size;
            let corners = [
                [-width * 0.5, -height * 0.5, 0.0],
                [width * 0.5, -height * 0.5, 0.0],
                [width * 0.5, height * 0.5, 0.0],
                [-width * 0.5, height * 0.5, 0.0],
            ]
            .map(|corner| world.transform_point3(Vec3::from_array(corner)).to_array());
            if corners.iter().flatten().any(|value| !world_value(*value)) {
                return Err(RuntimeError::WorldOutOfBounds);
            }
            instances.push(SpriteInstance {
                entity_id: *id,
                texture_id: sprite.texture,
                corners,
                tint: sprite.tint,
            });
        }
        Ok(instances)
    }

    /// Validates and replaces one local transform, then propagates world transforms.
    /// The mutation is transactional: a rejected or overflowing transform leaves the world
    /// unchanged, including every derived matrix.
    pub fn set_local_transform(
        &mut self,
        id: Uuid,
        transform: Transform,
    ) -> Result<(), RuntimeError> {
        if transform.validate().is_err() {
            return Err(RuntimeError::InvalidTransform);
        }
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        let mut overrides = BTreeMap::new();
        overrides.insert(id, transform.clone());
        let matrices = self.compute_world_transforms(&overrides)?;
        let mut local = self
            .world
            .get::<&mut Local>(handle)
            .map_err(|_| RuntimeError::InternalInvariant)?;
        local.0 = transform;
        drop(local);
        self.apply_world_transforms(&matrices)
    }

    /// Sets local-space velocity in meters per simulated second. A zero vector removes the
    /// component. Velocity is applied only by [`RuntimeWorld::step`], to the local translation
    /// before parent transforms; it is not serialized in authoring documents yet.
    pub fn set_velocity(&mut self, id: Uuid, velocity: [f32; 3]) -> Result<(), RuntimeError> {
        if velocity
            .iter()
            .any(|value| !value.is_finite() || value.abs() > 1e6)
        {
            return Err(RuntimeError::InvalidVelocity);
        }
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        if velocity == [0.0; 3] {
            let _ = self.world.remove_one::<Velocity>(handle);
            return Ok(());
        }
        if let Ok(mut current) = self.world.get::<&mut Velocity>(handle) {
            current.0 = velocity;
        } else {
            self.world
                .insert_one(handle, Velocity(velocity))
                .map_err(|_| RuntimeError::InternalInvariant)?;
        }
        Ok(())
    }

    /// Current local velocity; `None` means no velocity component is attached.
    pub fn velocity(&self, id: Uuid) -> Option<[f32; 3]> {
        self.velocity_of(*self.index.get(&id)?)
    }

    /// Replaces the movement intent sampled by the host for the next ticks. This is an input
    /// snapshot, not live device state; callers should sample once per frame and let fixed
    /// ticks consume the same value.
    pub fn set_move_input(&mut self, input: MoveInput) {
        self.input = input;
    }

    pub fn move_input(&self) -> MoveInput {
        self.input
    }

    /// Attaches a local-space controller to one entity. While attached, the controller derives
    /// XY velocity from [`MoveInput`] each tick; a manually attached `Velocity` is ignored for
    /// that entity until the controller is removed. Speed is in meters per second.
    pub fn set_controller(&mut self, id: Uuid, speed: f32) -> Result<(), RuntimeError> {
        if !speed.is_finite() || speed <= 0.0 || speed > 1e6 {
            return Err(RuntimeError::InvalidController);
        }
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        if let Ok(mut current) = self.world.get::<&mut Controller>(handle) {
            current.speed = speed;
        } else {
            self.world
                .insert_one(
                    handle,
                    Controller {
                        speed,
                        sprint_multiplier: 1.0,
                    },
                )
                .map_err(|_| RuntimeError::InternalInvariant)?;
        }
        Ok(())
    }

    /// Sets the controller's sprint multiplier; it only applies while the
    /// sprint input is held. Must be finite in `1.0..=10.0`.
    pub fn set_sprint_multiplier(&mut self, id: Uuid, multiplier: f32) -> Result<(), RuntimeError> {
        if !multiplier.is_finite() || !(1.0..=10.0).contains(&multiplier) {
            return Err(RuntimeError::InvalidController);
        }
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        let mut controller = self
            .world
            .get::<&mut Controller>(handle)
            .map_err(|_| RuntimeError::InvalidController)?;
        controller.sprint_multiplier = multiplier;
        Ok(())
    }

    /// Controller speed in m/s; `None` means no controller component is attached.
    pub fn controller(&self, id: Uuid) -> Option<f32> {
        self.controller_of(*self.index.get(&id)?)
    }

    /// Attaches or replaces a 2D orthographic camera definition on one entity.
    /// Vertical span must be finite in `0.1..=1000` meters.
    pub fn set_camera(&mut self, id: Uuid, camera: Camera2D) -> Result<(), RuntimeError> {
        if !camera.vertical_span.is_finite() || !(0.1..=1000.0).contains(&camera.vertical_span) {
            return Err(RuntimeError::InvalidCamera);
        }
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        if let Ok(mut current) = self.world.get::<&mut CameraComponent>(handle) {
            current.0 = camera;
        } else {
            self.world
                .insert_one(handle, CameraComponent(camera))
                .map_err(|_| RuntimeError::InternalInvariant)?;
        }
        Ok(())
    }

    pub fn camera(&self, id: Uuid) -> Option<Camera2D> {
        self.camera_of(*self.index.get(&id)?).map(|camera| camera.0)
    }

    /// Selects which camera entity presentation should use. `None` disables the runtime view.
    /// Selecting an entity without a camera component is rejected.
    pub fn set_active_camera(&mut self, id: Option<Uuid>) -> Result<(), RuntimeError> {
        let Some(id) = id else {
            self.active_camera = None;
            return Ok(());
        };
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        if self.camera_of(handle).is_none() {
            return Err(RuntimeError::InvalidCamera);
        }
        self.active_camera = Some(id);
        Ok(())
    }

    pub fn active_camera(&self) -> Option<Uuid> {
        self.active_camera
    }

    /// Current active camera in world space. Aspect ratio and projection stay renderer state.
    pub fn camera_view(&self) -> Result<Option<CameraView2D>, RuntimeError> {
        let Some(id) = self.active_camera else {
            return Ok(None);
        };
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        let camera = self.camera_of(handle).ok_or(RuntimeError::InvalidCamera)?.0;
        let world = self
            .world_matrix_of(handle)
            .ok_or(RuntimeError::InternalInvariant)?
            .0;
        let center = [world.w_axis.x, world.w_axis.y];
        if center.iter().any(|value| !world_value(*value)) {
            return Err(RuntimeError::WorldOutOfBounds);
        }
        Ok(Some(CameraView2D {
            entity_id: id,
            center,
            vertical_span: camera.vertical_span,
        }))
    }

    /// Returns the authored collider for a known entity, or `None` when the entity has no collider
    /// or the UUID is unknown.
    pub fn collider(&self, id: Uuid) -> Option<Collider2D> {
        self.collider_of(*self.index.get(&id)?)
            .map(|collider| collider.0)
    }

    /// Conservative world-space AABB as `[min_xy, max_xy]`; `None` when the entity exists without
    /// a collider. Unknown UUIDs are rejected. World bounds must stay finite within +/-1e9 m.
    pub fn collider_bounds(&self, id: Uuid) -> Result<Option<[[f32; 2]; 2]>, RuntimeError> {
        let handle = *self.index.get(&id).ok_or(RuntimeError::UnknownEntity(id))?;
        Ok(self.world_aabb_of(handle)?.map(|aabb| [aabb.min, aabb.max]))
    }

    /// All currently overlapping collider pairs as sorted persistent-ID tuples. Touching edges
    /// are not an overlap. This is a static query; it does not mutate or advance the world.
    pub fn colliding_pairs(&self) -> Result<Vec<(Uuid, Uuid)>, RuntimeError> {
        let mut entries = Vec::new();
        for (id, handle) in &self.index {
            if let Some(aabb) = self.world_aabb_of(*handle)? {
                entries.push((*id, aabb));
            }
        }
        entries.sort_unstable_by(|left, right| {
            left.1.min[0]
                .total_cmp(&right.1.min[0])
                .then(left.0.cmp(&right.0))
        });
        let mut pairs = Vec::new();
        for (index, (left_id, left)) in entries.iter().enumerate() {
            for (right_id, right) in &entries[index + 1..] {
                if right.min[0] >= left.max[0] {
                    break;
                }
                if left.overlaps(*right) {
                    let pair = if left_id < right_id {
                        (*left_id, *right_id)
                    } else {
                        (*right_id, *left_id)
                    };
                    pairs.push(pair);
                }
            }
        }
        pairs.sort_unstable();
        Ok(pairs)
    }

    /// Returns the authored trigger for a known entity, or `None` when it has no trigger or the
    /// UUID is unknown. `active` is queried separately with [`Self::trigger_active`].
    pub fn trigger(&self, id: Uuid) -> Option<Trigger2D> {
        self.trigger_of(*self.index.get(&id)?)
            .map(|trigger| trigger.trigger)
    }

    /// Whether an existing trigger can still fire. `None` when the entity or trigger is unknown.
    /// Collected goals become inactive; hazards remain active until restart.
    pub fn trigger_active(&self, id: Uuid) -> Option<bool> {
        self.trigger_of(*self.index.get(&id)?)
            .map(|trigger| trigger.active)
    }

    /// Current run outcome. Steps are frozen after a win or loss.
    pub fn game_status(&self) -> GameStatus {
        self.game_status
    }

    /// Number of authored goal triggers, fixed for the lifetime of this world.
    pub fn goals_total(&self) -> u32 {
        self.goals_total
    }

    /// Goals collected in the current run.
    pub fn goals_collected(&self) -> u32 {
        self.goals_collected
    }

    /// Goals not yet collected in the current run.
    pub fn goals_remaining(&self) -> u32 {
        self.goals_total.saturating_sub(self.goals_collected)
    }

    /// Snapshot for an in-game HUD or diagnostics. No text rendering or layout is implied.
    pub fn hud(&self) -> GameHud {
        GameHud {
            status: self.game_status,
            goals_total: self.goals_total,
            goals_collected: self.goals_collected,
            goals_remaining: self.goals_remaining(),
            tick: self.tick,
        }
    }

    /// Restores every authored local transform and trigger, clears runtime velocities and input,
    /// resets the run counters and tick to zero, and returns to [`GameStatus::Playing`].
    /// Controllers and the active camera stay installed. This is a terminal-run restart, not a
    /// document reload.
    pub fn restart_game(&mut self) -> Result<(), RuntimeError> {
        let overrides = self.initial_transforms.clone();
        let matrices = self.compute_world_transforms(&overrides)?;
        for (id, transform) in &overrides {
            let handle = *self.index.get(id).ok_or(RuntimeError::InternalInvariant)?;
            let mut local = self
                .world
                .get::<&mut Local>(handle)
                .map_err(|_| RuntimeError::InternalInvariant)?;
            local.0 = transform.clone();
        }
        self.apply_world_transforms(&matrices)?;
        let handles: Vec<_> = self.index.values().copied().collect();
        for handle in handles {
            let _ = self.world.remove_one::<Velocity>(handle);
            if let Ok(mut trigger) = self.world.get::<&mut TriggerComponent>(handle) {
                trigger.active = true;
            }
        }
        self.input = MoveInput::ZERO;
        self.game_status = GameStatus::Playing;
        self.goals_collected = 0;
        self.tick = 0;
        Ok(())
    }

    /// Advances simulation by exactly `delta` in one explicit tick:
    /// 1. sample controllers from the movement input and derive target local velocity,
    /// 2. integrate that velocity (or an attached manual `Velocity`) into a prospective
    ///    local translation,
    /// 3. resolve the authored controller against static colliders,
    /// 4. validate the prospective transforms and compute all derived world matrices,
    /// 5. evaluate goal/hazard overlaps from those prospective matrices,
    /// 6. commit local transforms, world matrices and game-rule effects together,
    /// 7. increment the tick counter.
    ///
    /// Integration is transactional across the whole world: an invalid transform or
    /// out-of-bounds matrix leaves both local transforms and the tick counter unchanged.
    /// Once the run is won or lost, steps are frozen until [`Self::restart_game`].
    /// `delta` is caller-supplied fixed-step duration; this method does not read wall time.
    pub fn step(&mut self, delta: Duration) -> Result<(), RuntimeError> {
        if self.game_status != GameStatus::Playing {
            return Ok(());
        }
        let seconds = delta.as_secs_f64();
        let mut controlled = BTreeMap::new();
        for (id, handle) in &self.index {
            if let Some(speed) = self.controller_of(*handle) {
                let sprint = if self.input.sprint {
                    self.controller_sprint_of(*handle)
                } else {
                    1.0
                };
                controlled.insert(
                    *id,
                    [
                        self.input.axis[0] * speed * sprint,
                        self.input.axis[1] * speed * sprint,
                        0.0,
                    ],
                );
            }
        }
        let mut overrides = BTreeMap::new();
        for (id, handle) in &self.index {
            let velocity = controlled
                .get(id)
                .copied()
                .or_else(|| self.velocity_of(*handle));
            let Some(velocity) = velocity else {
                continue;
            };
            let local = self
                .local_of(*handle)
                .ok_or(RuntimeError::InternalInvariant)?;
            let mut next = local;
            for (axis, velocity) in velocity.into_iter().enumerate() {
                let integrated = f64::from(next.translation[axis]) + f64::from(velocity) * seconds;
                // Keep the f64 result finite; `Transform::validate` below enforces the
                // authoring translation range after narrowing.
                if !integrated.is_finite() {
                    return Err(RuntimeError::InvalidTransform);
                }
                next.translation[axis] = integrated as f32;
            }
            if next.validate().is_err() {
                return Err(RuntimeError::InvalidTransform);
            }
            overrides.insert(*id, next);
        }
        self.resolve_controller_collisions(&controlled, &mut overrides)?;
        let matrices = self.compute_world_transforms(&overrides)?;
        let update = self.evaluate_game_rules(&matrices)?;
        for (id, transform) in overrides {
            let handle = *self.index.get(&id).ok_or(RuntimeError::InternalInvariant)?;
            let mut local = self
                .world
                .get::<&mut Local>(handle)
                .map_err(|_| RuntimeError::InternalInvariant)?;
            local.0 = transform;
        }
        self.apply_world_transforms(&matrices)?;
        for id in &update.collected {
            let handle = *self.index.get(id).ok_or(RuntimeError::InternalInvariant)?;
            let mut trigger = self
                .world
                .get::<&mut TriggerComponent>(handle)
                .map_err(|_| RuntimeError::InternalInvariant)?;
            trigger.active = false;
        }
        let collected =
            u32::try_from(update.collected.len()).map_err(|_| RuntimeError::InternalInvariant)?;
        self.goals_collected = self
            .goals_collected
            .checked_add(collected)
            .ok_or(RuntimeError::InternalInvariant)?;
        self.game_status = update.status;
        self.tick = self
            .tick
            .checked_add(1)
            .ok_or(RuntimeError::InternalInvariant)?;
        Ok(())
    }

    /// Resolves the authored controller against static colliders after integration. Only the
    /// controlled entity moves here; every other collider contributes its committed AABB.
    /// Axis-separated world-space sweeps allow sliding along walls and prevent tunnelling.
    fn resolve_controller_collisions(
        &self,
        controlled: &BTreeMap<Uuid, [f32; 3]>,
        overrides: &mut BTreeMap<Uuid, Transform>,
    ) -> Result<(), RuntimeError> {
        for id in controlled.keys() {
            let handle = *self.index.get(id).ok_or(RuntimeError::InternalInvariant)?;
            if self.collider_of(handle).is_none() {
                continue;
            }
            if self.parent_of(handle).flatten().is_some() {
                return Err(RuntimeError::InvalidProject(
                    "player collider requires a root entity".into(),
                ));
            }
            let start = self
                .local_of(handle)
                .ok_or(RuntimeError::InternalInvariant)?;
            let desired = overrides
                .get(id)
                .ok_or(RuntimeError::InternalInvariant)?
                .clone();
            let start_aabb = self
                .world_aabb_of(handle)?
                .ok_or(RuntimeError::InternalInvariant)?;
            let mut obstacles = Vec::new();
            for (other_id, other_handle) in &self.index {
                if other_id == id || controlled.contains_key(other_id) {
                    continue;
                }
                if let Some(aabb) = self.world_aabb_of(*other_handle)? {
                    obstacles.push(aabb);
                }
            }
            let delta_x = desired.translation[0] - start.translation[0];
            let delta_y = desired.translation[1] - start.translation[1];
            let allowed_x = sweep_axis(start_aabb, 0, delta_x, &obstacles);
            let mut shifted = start_aabb;
            shifted.min[0] += allowed_x;
            shifted.max[0] += allowed_x;
            let allowed_y = sweep_axis(shifted, 1, delta_y, &obstacles);
            let mut resolved = desired;
            for (axis, allowed) in [allowed_x, allowed_y].into_iter().enumerate() {
                let integrated = f64::from(start.translation[axis]) + f64::from(allowed);
                if !integrated.is_finite() {
                    return Err(RuntimeError::InvalidTransform);
                }
                resolved.translation[axis] = integrated as f32;
            }
            if resolved.validate().is_err() {
                return Err(RuntimeError::InvalidTransform);
            }
            overrides.insert(*id, resolved);
        }
        Ok(())
    }

    /// Evaluates goal/hazard overlap against prospective world matrices before anything is
    /// committed. Hazards take precedence over simultaneous goal overlap. The player's AABB is
    /// its authored collider; validation requires one whenever triggers exist.
    fn evaluate_game_rules(
        &self,
        matrices: &BTreeMap<Uuid, Mat4>,
    ) -> Result<GameUpdate, RuntimeError> {
        let Some(player_id) = self.player else {
            return Ok(GameUpdate {
                status: GameStatus::Playing,
                collected: Vec::new(),
            });
        };
        if self
            .trigger_of(
                *self
                    .index
                    .get(&player_id)
                    .ok_or(RuntimeError::InternalInvariant)?,
            )
            .is_some()
        {
            return Err(RuntimeError::InternalInvariant);
        }
        let triggers: Vec<(Uuid, TriggerComponent)> = self
            .index
            .iter()
            .filter_map(|(id, handle)| {
                self.trigger_of(*handle)
                    .filter(|trigger| trigger.active)
                    .map(|trigger| (*id, trigger))
            })
            .collect();
        if triggers.is_empty() {
            return Ok(GameUpdate {
                status: GameStatus::Playing,
                collected: Vec::new(),
            });
        }
        let player_handle = *self
            .index
            .get(&player_id)
            .ok_or(RuntimeError::InternalInvariant)?;
        let player_collider = self
            .collider_of(player_handle)
            .ok_or(RuntimeError::InternalInvariant)?;
        let player_aabb = aabb_from_matrix(
            *matrices
                .get(&player_id)
                .ok_or(RuntimeError::InternalInvariant)?,
            player_collider.0.half_extents,
        )?;
        let mut collected = Vec::new();
        for (id, trigger) in triggers {
            let aabb = aabb_from_matrix(
                *matrices.get(&id).ok_or(RuntimeError::InternalInvariant)?,
                trigger.trigger.half_extents,
            )?;
            if !player_aabb.overlaps(aabb) {
                continue;
            }
            match trigger.trigger.kind {
                TriggerKind::Hazard => {
                    return Ok(GameUpdate {
                        status: GameStatus::Lost,
                        collected: Vec::new(),
                    });
                }
                TriggerKind::Goal => collected.push(id),
            }
        }
        let total_collected = self.goals_collected as usize + collected.len();
        let status = if self.goals_total > 0 && total_collected == self.goals_total as usize {
            GameStatus::Won
        } else {
            GameStatus::Playing
        };
        Ok(GameUpdate { status, collected })
    }

    fn parent_of(&self, handle: hecs::Entity) -> Option<Option<Uuid>> {
        self.world
            .get::<&Parent>(handle)
            .ok()
            .map(|parent| parent.0)
    }

    fn local_of(&self, handle: hecs::Entity) -> Option<Transform> {
        self.world
            .get::<&Local>(handle)
            .ok()
            .map(|local| local.0.clone())
    }

    fn velocity_of(&self, handle: hecs::Entity) -> Option<[f32; 3]> {
        self.world
            .get::<&Velocity>(handle)
            .ok()
            .map(|velocity| velocity.0)
    }

    fn controller_of(&self, handle: hecs::Entity) -> Option<f32> {
        self.world
            .get::<&Controller>(handle)
            .ok()
            .map(|controller| controller.speed)
    }

    fn controller_sprint_of(&self, handle: hecs::Entity) -> f32 {
        self.world
            .get::<&Controller>(handle)
            .ok()
            .map(|controller| controller.sprint_multiplier)
            .unwrap_or(1.0)
    }

    fn collider_of(&self, handle: hecs::Entity) -> Option<ColliderComponent> {
        self.world
            .get::<&ColliderComponent>(handle)
            .ok()
            .map(|collider| *collider)
    }

    fn trigger_of(&self, handle: hecs::Entity) -> Option<TriggerComponent> {
        self.world
            .get::<&TriggerComponent>(handle)
            .ok()
            .map(|trigger| *trigger)
    }

    /// Conservative AABB of a local box transformed by its committed world matrix.
    fn world_aabb_of(&self, handle: hecs::Entity) -> Result<Option<Aabb2>, RuntimeError> {
        let Some(collider) = self.collider_of(handle) else {
            return Ok(None);
        };
        let matrix = self
            .world_matrix_of(handle)
            .ok_or(RuntimeError::InternalInvariant)?
            .0;
        aabb_from_matrix(matrix, collider.0.half_extents).map(Some)
    }

    fn camera_of(&self, handle: hecs::Entity) -> Option<CameraComponent> {
        self.world
            .get::<&CameraComponent>(handle)
            .ok()
            .map(|camera| *camera)
    }

    fn world_matrix_of(&self, handle: hecs::Entity) -> Option<WorldMatrix> {
        self.world
            .get::<&WorldMatrix>(handle)
            .ok()
            .map(|matrix| *matrix)
    }

    /// Propagates matrices from roots to leaves in parent-before-child order without writing to
    /// the ECS. Iterative, so a maximum-depth authoring chain (4096 entities) cannot overflow
    /// the process stack. `overrides` supplies prospective local transforms (a direct edit or
    /// one simulated tick) so the caller can validate everything before committing anything.
    fn compute_world_transforms(
        &self,
        overrides: &BTreeMap<Uuid, Transform>,
    ) -> Result<BTreeMap<Uuid, Mat4>, RuntimeError> {
        let ids: Vec<Uuid> = self.index.keys().copied().collect();
        let mut computed: BTreeMap<Uuid, Mat4> = BTreeMap::new();
        for id in ids {
            if computed.contains_key(&id) {
                continue;
            }
            let mut chain = Vec::new();
            let mut cursor = Some(id);
            while let Some(current) = cursor {
                if computed.contains_key(&current) {
                    break;
                }
                let handle = *self
                    .index
                    .get(&current)
                    .ok_or(RuntimeError::InternalInvariant)?;
                chain.push((current, handle));
                cursor = self
                    .parent_of(handle)
                    .ok_or(RuntimeError::InternalInvariant)?;
                if chain.len() > self.index.len() {
                    return Err(RuntimeError::InternalInvariant);
                }
            }
            let mut parent_matrix = cursor
                .and_then(|current| computed.get(&current).copied())
                .unwrap_or(Mat4::IDENTITY);
            for (current, handle) in chain.into_iter().rev() {
                let local = match overrides.get(&current) {
                    Some(transform) => transform.clone(),
                    None => self
                        .local_of(handle)
                        .ok_or(RuntimeError::InternalInvariant)?,
                };
                parent_matrix *= local_matrix(&local);
                if parent_matrix
                    .to_cols_array()
                    .into_iter()
                    .any(|value| !world_value(value))
                {
                    return Err(RuntimeError::WorldOutOfBounds);
                }
                computed.insert(current, parent_matrix);
            }
        }
        Ok(computed)
    }

    fn apply_world_transforms(
        &mut self,
        matrices: &BTreeMap<Uuid, Mat4>,
    ) -> Result<(), RuntimeError> {
        for (id, matrix) in matrices {
            let handle = *self.index.get(id).ok_or(RuntimeError::InternalInvariant)?;
            let mut world = self
                .world
                .get::<&mut WorldMatrix>(handle)
                .map_err(|_| RuntimeError::InternalInvariant)?;
            world.0 = *matrix;
        }
        Ok(())
    }
}

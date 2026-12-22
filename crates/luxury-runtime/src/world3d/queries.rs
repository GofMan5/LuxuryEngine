use super::*;
use luxury_core::parallel_scope_map;

impl World3D {
    /// Sets the linear velocity `[vx, vy, vz]` in m/s on a dynamic body.
    pub fn set_body_velocity(&mut self, id: Uuid, velocity: [f32; 3]) -> Result<(), World3DError> {
        if velocity
            .iter()
            .any(|v| !v.is_finite() || v.abs() > MAX_SPEED)
        {
            return Err(World3DError::InvalidSpeed);
        }
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        if body.dynamic {
            body.velocity = velocity;
            body.wake();
            if velocity[1] > 0.0 {
                body.grounded = false;
            }
            if self.character.is_some_and(|c| c.id == id) {
                self.vertical_velocity = velocity[1];
                if velocity[1] > 0.0 {
                    self.grounded = false;
                }
            }
        }
        Ok(())
    }

    /// Sets angular velocity `[wx, wy, wz]` in rad/s on a dynamic body.
    pub fn set_body_angular_velocity(
        &mut self,
        id: Uuid,
        angular_velocity: [f32; 3],
    ) -> Result<(), World3DError> {
        if angular_velocity
            .iter()
            .any(|v| !v.is_finite() || v.abs() > MAX_SPEED)
        {
            return Err(World3DError::InvalidSpeed);
        }
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        if body.dynamic && !body.angular_locked {
            body.angular_velocity = angular_velocity;
            body.wake();
        }
        Ok(())
    }

    /// Adds an instantaneous velocity impulse `[dvx, dvy, dvz]` (m/s) to a dynamic body.
    pub fn apply_impulse(&mut self, id: Uuid, impulse: [f32; 3]) -> Result<(), World3DError> {
        let current = self
            .bodies
            .get(&id)
            .ok_or(World3DError::UnknownBody(id))?
            .velocity;
        let next = [
            current[0] + impulse[0],
            (current[1] + impulse[1]).max(-MAX_FALL_SPEED),
            current[2] + impulse[2],
        ];
        self.set_body_velocity(id, next)
    }

    /// Applies an impulse in SI N·s at world point `world_point`, generating both
    /// linear velocity change ($\Delta v = J / m$) and angular torque ($\Delta\omega = I^{-1}(r \times J)$).
    pub fn apply_impulse_at_point_ns(
        &mut self,
        id: Uuid,
        impulse_ns: [f32; 3],
        world_point: [f32; 3],
    ) -> Result<(), World3DError> {
        if impulse_ns
            .iter()
            .chain(world_point.iter())
            .any(|v| !v.is_finite())
        {
            return Err(World3DError::InvalidSpeed);
        }
        let body = self
            .bodies
            .get_mut(&id)
            .ok_or(World3DError::UnknownBody(id))?;
        if !body.dynamic || body.inv_mass <= 0.0 {
            return Ok(());
        }
        let j = Vec3::from(impulse_ns);
        let r = Vec3::from(world_point) - Vec3::from(body.position);
        let next_v = Vec3::from(body.velocity) + j * body.inv_mass;
        let next_w = Vec3::from(body.angular_velocity) + body.inv_inertia_world() * r.cross(j);
        if next_v.to_array().iter().any(|v| v.abs() > MAX_SPEED)
            || next_w.to_array().iter().any(|v| v.abs() > MAX_SPEED)
        {
            return Err(World3DError::InvalidSpeed);
        }
        body.velocity = next_v.to_array();
        body.angular_velocity = next_w.to_array();
        body.wake();
        if self.character.is_some_and(|c| c.id == id) {
            self.vertical_velocity = body.velocity[1];
            if body.velocity[1] > 0.0 {
                self.grounded = false;
            }
        }
        Ok(())
    }

    /// Current velocity vector `[vx, vy, vz]` in m/s for `id`.
    pub fn body_velocity(&self, id: Uuid) -> Option<[f32; 3]> {
        self.bodies.get(&id).map(|b| b.velocity)
    }

    /// Casts a 3D ray against all active bodies (static and dynamic) and returns the
    /// closest hit within `max_distance` meters. Uses multi-core worker lanes
    /// automatically when querying dense scenes (`bodies >= 64`).
    pub fn raycast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        ignore: Option<Uuid>,
    ) -> Option<RaycastHit3D> {
        self.raycast_filtered(origin, direction, max_distance, |id, body| {
            body.active && Some(id) != ignore
        })
    }

    /// Casts a ray filtered by collision `layer_mask` and optional ignored body (e.g. self capsule),
    /// reusing `scratch` to avoid per-ray heap allocations in steady-state BVH queries.
    pub fn raycast_with_filter(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        layer_mask: u32,
        ignore: Option<Uuid>,
        scratch: &mut Vec<u32>,
    ) -> Option<RaycastHit3D> {
        self.raycast_filtered_with_scratch(origin, direction, max_distance, scratch, |id, body| {
            body.active && Some(id) != ignore && (body.collision_filter.layer & layer_mask) != 0
        })
    }

    pub(super) fn raycast_filtered(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        filter: impl FnMut(Uuid, &Body3D) -> bool,
    ) -> Option<RaycastHit3D> {
        let mut scratch = Vec::new();
        self.raycast_filtered_with_scratch(origin, direction, max_distance, &mut scratch, filter)
    }

    pub(super) fn raycast_filtered_with_scratch(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        candidate_indices: &mut Vec<u32>,
        mut filter: impl FnMut(Uuid, &Body3D) -> bool,
    ) -> Option<RaycastHit3D> {
        if origin.iter().any(|v| !v.is_finite())
            || direction.iter().any(|v| !v.is_finite())
            || !max_distance.is_finite()
            || max_distance <= 0.0
        {
            return None;
        }
        let dir = Vec3::from(direction);
        let len_sq = dir.length_squared();
        if len_sq <= 1e-12 {
            return None;
        }
        let unit = (dir / len_sq.sqrt()).to_array();
        if let Some(bvh) = self.spatial.query_bvh(self.bodies.len()) {
            candidate_indices.clear();
            bvh.query_ray(origin, unit, max_distance, candidate_indices);
            let mut best: Option<RaycastHit3D> = None;
            for &idx in candidate_indices.iter() {
                let Some((body_id, body)) = self.bodies.get_by_index(idx as usize) else {
                    continue;
                };
                if !filter(body_id, body) {
                    continue;
                }
                if ray_aabb_hit(origin, unit, max_distance, &body.aabb).is_none() {
                    continue;
                }
                if let Some((distance, normal)) = if let Some(comp) = self.compounds.get(&body_id) {
                    super::compound::raycast_compound(origin, unit, max_distance, body, comp)
                } else if let Some(hull) = self.convex_hulls.get(&body_id) {
                    super::gjk::raycast_convex_hull(
                        Vec3::from(origin),
                        Vec3::from(unit),
                        max_distance,
                        hull,
                        Vec3::from(body.position),
                        body.rotation,
                        Vec3::from(body.scale),
                    )
                    .map(|(t, n)| (t, n.to_array()))
                } else {
                    obb::intersect_ray_body(origin, unit, max_distance, body)
                } {
                    let hit = RaycastHit3D {
                        body_id,
                        distance,
                        point: [
                            origin[0] + unit[0] * distance,
                            origin[1] + unit[1] * distance,
                            origin[2] + unit[2] * distance,
                        ],
                        normal,
                    };
                    if best.is_none_or(|prev| {
                        hit.distance < prev.distance
                            || (hit.distance == prev.distance && hit.body_id < prev.body_id)
                    }) {
                        best = Some(hit);
                    }
                }
            }
            if let Some(hf) = self.terrain.as_ref()
                && let Some((distance, normal)) =
                    super::heightfield::raycast_heightfield(origin, unit, max_distance, hf)
                && best.is_none_or(|prev| distance < prev.distance)
            {
                best = Some(RaycastHit3D {
                    body_id: Uuid::nil(),
                    distance,
                    point: [
                        origin[0] + unit[0] * distance,
                        origin[1] + unit[1] * distance,
                        origin[2] + unit[2] * distance,
                    ],
                    normal,
                });
            }
            for (mesh_id, mesh) in &self.static_meshes {
                if let Some((distance, normal)) =
                    super::trimesh::raycast_trimesh(origin, unit, max_distance, mesh)
                    && best.is_none_or(|prev| distance < prev.distance)
                {
                    best = Some(RaycastHit3D {
                        body_id: *mesh_id,
                        distance,
                        point: [
                            origin[0] + unit[0] * distance,
                            origin[1] + unit[1] * distance,
                            origin[2] + unit[2] * distance,
                        ],
                        normal,
                    });
                }
            }
            return best;
        }
        let entries: Vec<(Uuid, Body3D)> = self
            .bodies
            .iter()
            .filter(|(id, body)| filter(**id, body))
            .map(|(id, body)| (*id, *body))
            .collect();
        let hits = parallel_scope_map(&entries, 63, |_, &(body_id, body)| {
            ray_aabb_hit(origin, unit, max_distance, &body.aabb)?;
            let res = if let Some(comp) = self.compounds.get(&body_id) {
                super::compound::raycast_compound(origin, unit, max_distance, &body, comp)
            } else if let Some(hull) = self.convex_hulls.get(&body_id) {
                super::gjk::raycast_convex_hull(
                    Vec3::from(origin),
                    Vec3::from(unit),
                    max_distance,
                    hull,
                    Vec3::from(body.position),
                    body.rotation,
                    Vec3::from(body.scale),
                )
                .map(|(t, n)| (t, n.to_array()))
            } else {
                obb::intersect_ray_body(origin, unit, max_distance, &body)
            };
            res.map(|(distance, normal)| RaycastHit3D {
                body_id,
                distance,
                point: [
                    origin[0] + unit[0] * distance,
                    origin[1] + unit[1] * distance,
                    origin[2] + unit[2] * distance,
                ],
                normal,
            })
        });
        let mut best: Option<RaycastHit3D> = None;
        for hit in hits.into_iter().flatten() {
            let is_better = match best {
                None => true,
                Some(prev) => {
                    hit.distance < prev.distance
                        || (hit.distance == prev.distance && hit.body_id < prev.body_id)
                }
            };
            if is_better {
                best = Some(hit);
            }
        }
        if let Some(hf) = self.terrain.as_ref()
            && let Some((distance, normal)) =
                super::heightfield::raycast_heightfield(origin, unit, max_distance, hf)
            && best.is_none_or(|prev| distance < prev.distance)
        {
            best = Some(RaycastHit3D {
                body_id: Uuid::nil(),
                distance,
                point: [
                    origin[0] + unit[0] * distance,
                    origin[1] + unit[1] * distance,
                    origin[2] + unit[2] * distance,
                ],
                normal,
            });
        }
        for (mesh_id, mesh) in &self.static_meshes {
            if let Some((distance, normal)) =
                super::trimesh::raycast_trimesh(origin, unit, max_distance, mesh)
                && best.is_none_or(|prev| distance < prev.distance)
            {
                best = Some(RaycastHit3D {
                    body_id: *mesh_id,
                    distance,
                    point: [
                        origin[0] + unit[0] * distance,
                        origin[1] + unit[1] * distance,
                        origin[2] + unit[2] * distance,
                    ],
                    normal,
                });
            }
        }
        best
    }

    /// Tests a single active body (compound, convex hull, or OBB) against a ray.
    pub fn raycast_single_body(
        &self,
        target_id: Uuid,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<RaycastHit3D> {
        if max_distance <= 0.0 || !max_distance.is_finite() {
            return None;
        }
        let unit = Vec3::from(direction).try_normalize()?.to_array();
        let body = self.bodies.get(&target_id).filter(|b| b.active)?;
        let res = if let Some(comp) = self.compounds.get(&target_id) {
            super::compound::raycast_compound(origin, unit, max_distance, body, comp)
        } else if let Some(hull) = self.convex_hulls.get(&target_id) {
            super::gjk::raycast_convex_hull(
                Vec3::from(origin),
                Vec3::from(unit),
                max_distance,
                hull,
                Vec3::from(body.position),
                body.rotation,
                Vec3::from(body.scale),
            )
            .map(|(t, n)| (t, n.to_array()))
        } else {
            obb::intersect_ray_body(origin, unit, max_distance, body)
        };
        res.map(|(distance, normal)| RaycastHit3D {
            body_id: target_id,
            distance,
            point: [
                origin[0] + unit[0] * distance,
                origin[1] + unit[1] * distance,
                origin[2] + unit[2] * distance,
            ],
            normal,
        })
    }

    /// Returns all active body UUIDs (in ascending UUID order) whose AABBs overlap `region`.
    pub fn query_aabb(&self, region: Aabb3, ignore: Option<Uuid>) -> Vec<Uuid> {
        if let Some(bvh) = self.spatial.query_bvh(self.bodies.len()) {
            let mut candidates = Vec::with_capacity(32);
            bvh.query_aabb(&region, &mut candidates);
            let mut out = Vec::with_capacity(candidates.len());
            for idx in candidates {
                let Some((body_id, body)) = self.bodies.get_by_index(idx as usize) else {
                    continue;
                };
                if Some(body_id) == ignore {
                    continue;
                }
                if body.active && body.aabb.overlaps(&region) {
                    out.push(body_id);
                }
            }
            out.sort_unstable();
            return out;
        }
        let entries: Vec<(Uuid, Aabb3)> = self
            .bodies
            .iter()
            .filter(|(id, body)| body.active && Some(**id) != ignore)
            .map(|(id, body)| (*id, body.aabb))
            .collect();
        let matched = parallel_scope_map(&entries, 127, |_, &(body_id, aabb)| {
            aabb.overlaps(&region).then_some(body_id)
        });
        matched.into_iter().flatten().collect()
    }

    /// Sweeps a sphere of radius `radius` from `origin` along `direction` up to `max_distance`
    /// meters, returning the closest hit matching `layer_mask`.
    pub fn sphere_cast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        radius: f32,
        max_distance: f32,
        layer_mask: u32,
        ignore: Option<Uuid>,
    ) -> Option<RaycastHit3D> {
        if !radius.is_finite()
            || radius <= 0.0
            || !max_distance.is_finite()
            || max_distance <= 0.0
            || origin.iter().any(|v| !v.is_finite())
            || direction.iter().any(|v| !v.is_finite())
        {
            return None;
        }
        let dir = Vec3::from(direction);
        let len_sq = dir.length_squared();
        if len_sq <= 1e-12 {
            return None;
        }
        let unit = (dir / len_sq.sqrt()).to_array();
        let mut best: Option<RaycastHit3D> = None;
        for (&body_id, body) in &self.bodies {
            if !body.active
                || Some(body_id) == ignore
                || (body.collision_filter.layer & layer_mask) == 0
            {
                continue;
            }
            // Minkowski-inflated AABB quick reject + exact inflated collider ray intersection.
            let expanded_aabb = body.aabb.inflated(radius);
            if ray_aabb_hit(origin, unit, max_distance, &expanded_aabb).is_none() {
                continue;
            }
            let mut expanded_body = *body;
            expanded_body.scale = [1.0, 1.0, 1.0];
            expanded_body.half_extents = [
                body.effective_half_extents()[0] + radius,
                body.effective_half_extents()[1] + radius,
                body.effective_half_extents()[2] + radius,
            ];
            expanded_body.sync_aabb();
            if let Some((distance, normal)) =
                obb::intersect_ray_body(origin, unit, max_distance, &expanded_body)
            {
                let hit = RaycastHit3D {
                    body_id,
                    distance,
                    point: [
                        origin[0] + unit[0] * distance,
                        origin[1] + unit[1] * distance,
                        origin[2] + unit[2] * distance,
                    ],
                    normal,
                };
                if best.is_none_or(|prev| {
                    hit.distance < prev.distance
                        || (hit.distance == prev.distance && hit.body_id < prev.body_id)
                }) {
                    best = Some(hit);
                }
            }
        }
        best
    }
}

pub(super) fn ray_aabb_hit(
    origin: [f32; 3],
    unit_dir: [f32; 3],
    max_distance: f32,
    aabb: &Aabb3,
) -> Option<(f32, [f32; 3])> {
    let mut t_min = 0.0_f32;
    let mut t_max = max_distance;
    let mut hit_normal = [0.0_f32; 3];

    for axis in 0..3 {
        let d = unit_dir[axis];
        if d.abs() < 1e-8 {
            if origin[axis] < aabb.min[axis] || origin[axis] > aabb.max[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (aabb.min[axis] - origin[axis]) * inv;
        let mut t2 = (aabb.max[axis] - origin[axis]) * inv;
        let mut n = [0.0_f32; 3];
        n[axis] = if d > 0.0 { -1.0 } else { 1.0 };
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        if t1 > t_min {
            t_min = t1;
            hit_normal = n;
        }
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }

    if t_min == 0.0 && hit_normal == [0.0, 0.0, 0.0] {
        hit_normal = [-unit_dir[0], -unit_dir[1], -unit_dir[2]];
    }
    Some((t_min, hit_normal))
}

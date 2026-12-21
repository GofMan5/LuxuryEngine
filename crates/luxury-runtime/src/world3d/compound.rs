//! Multi-shape [`CompoundCollider`] allowing complex rigid assemblies (`Box`/`Sphere`/`Capsule`)
//! attached to a single 6-DOF dynamic or static [`Body3D`] with exact narrowphase and raycast.

use super::{
    body::{Aabb3, Body3D},
    collision::{self, ContactManifold, ContactPoint},
    obb,
};
use crate::{Quat, Vec3};
use luxury_scene::ColliderShape3D;

/// One local-space primitive shape attached to a parent [`Body3D`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompoundChild {
    pub local_offset: [f32; 3],
    pub local_rotation: Quat,
    pub shape: ColliderShape3D,
    pub half_extents: [f32; 3],
}

/// Composite rigid collider assembled from multiple primitives in parent local space.
#[derive(Debug, Clone, PartialEq)]
pub struct CompoundCollider {
    pub children: Vec<CompoundChild>,
    pub local_aabb: Aabb3,
}

impl CompoundCollider {
    /// Builds a validated [`CompoundCollider`] enclosing all child primitives.
    pub fn new(children: Vec<CompoundChild>) -> Option<Self> {
        if children.is_empty() {
            return None;
        }
        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);
        for c in &children {
            if c.local_offset.iter().any(|v| !v.is_finite())
                || c.half_extents.iter().any(|h| !h.is_finite() || *h <= 0.0)
            {
                return None;
            }
            let aabb = obb::rotated_aabb(c.local_offset, c.half_extents, c.local_rotation, c.shape);
            min_p = min_p.min(Vec3::from(aabb.min));
            max_p = max_p.max(Vec3::from(aabb.max));
        }
        Some(Self {
            children,
            local_aabb: Aabb3 {
                min: min_p.to_array(),
                max: max_p.to_array(),
            },
        })
    }

    /// Materializes world-space proxy [`Body3D`] for child primitive `c` under `parent`.
    #[inline]
    pub fn child_world_body(parent: &Body3D, child: &CompoundChild) -> Body3D {
        let scale = Vec3::from(parent.scale);
        let local_off = Vec3::from(child.local_offset) * scale;
        let world_pos = Vec3::from(parent.position) + parent.rotation * local_off;
        let world_rot = (parent.rotation * child.local_rotation).normalize();
        let mut proxy = *parent;
        proxy.shape = child.shape;
        proxy.half_extents = child.half_extents;
        proxy.set_pose(world_pos, world_rot);
        proxy
    }
}

/// Narrowphase contact manifold builder supporting [`CompoundCollider`] on either or both bodies.
pub fn collide_compound_pair(
    idx_a: usize,
    body_a: &Body3D,
    comp_a: Option<&CompoundCollider>,
    idx_b: usize,
    body_b: &Body3D,
    comp_b: Option<&CompoundCollider>,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let single_a;
    let children_a: &[CompoundChild] = if let Some(ca) = comp_a {
        &ca.children
    } else {
        single_a = [CompoundChild {
            local_offset: [0.0; 3],
            local_rotation: Quat::IDENTITY,
            shape: body_a.shape,
            half_extents: body_a.half_extents,
        }];
        &single_a
    };
    let single_b;
    let children_b: &[CompoundChild] = if let Some(cb) = comp_b {
        &cb.children
    } else {
        single_b = [CompoundChild {
            local_offset: [0.0; 3],
            local_rotation: Quat::IDENTITY,
            shape: body_b.shape,
            half_extents: body_b.half_extents,
        }];
        &single_b
    };

    let mut best_normal = Vec3::Y;
    let mut best_pen = overlap_eps;
    let mut collected: Vec<ContactPoint> = Vec::with_capacity(8);

    for ca in children_a {
        let pa = if comp_a.is_some() {
            CompoundCollider::child_world_body(body_a, ca)
        } else {
            *body_a
        };
        for cb in children_b {
            let pb = if comp_b.is_some() {
                CompoundCollider::child_world_body(body_b, cb)
            } else {
                *body_b
            };
            if !pa.aabb.overlaps(&pb.aabb) {
                continue;
            }
            if let Some(m) = collision::build_pair_manifold(idx_a, &pa, idx_b, &pb, overlap_eps)
                && m.point_count > 0
            {
                let max_p = m.max_penetration();
                if max_p > best_pen {
                    best_pen = max_p;
                    best_normal = m.normal;
                }
                collected.extend_from_slice(&m.points[..m.point_count]);
            }
        }
    }
    if collected.is_empty() {
        return None;
    }
    collected.sort_by(|a, b| b.penetration.total_cmp(&a.penetration));
    let mat = super::materials::PairMaterial::combine(body_a.material, body_b.material);
    let mut out = ContactManifold::empty(idx_a, idx_b, best_normal, mat);
    for pt in collected.into_iter().take(4) {
        out.push_point(pt);
    }
    Some(out)
}

/// Raycasts against every child primitive in a [`CompoundCollider`] attached to `parent`.
pub fn raycast_compound(
    origin: [f32; 3],
    unit_dir: [f32; 3],
    max_distance: f32,
    parent: &Body3D,
    compound: &CompoundCollider,
) -> Option<(f32, [f32; 3])> {
    let mut best: Option<(f32, [f32; 3])> = None;
    for child in &compound.children {
        let proxy = CompoundCollider::child_world_body(parent, child);
        if let Some((t, n)) = obb::intersect_ray_body(origin, unit_dir, max_distance, &proxy)
            && best.is_none_or(|(prev_t, _)| t < prev_t)
        {
            best = Some((t, n));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::super::{Move3D, World3D};
    use super::*;
    use luxury_scene::Uuid;
    use std::time::Duration;

    #[test]
    fn compound_l_shape_collides_and_raycasts_accurately() {
        let mut world = World3D::new();
        let floor_id = Uuid::from_u128(1);
        world
            .insert(
                floor_id,
                Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
            )
            .unwrap();

        let l_id = Uuid::from_u128(2);
        let compound = CompoundCollider::new(vec![
            CompoundChild {
                local_offset: [-0.75, 0.0, 0.0],
                local_rotation: Quat::IDENTITY,
                shape: ColliderShape3D::Box,
                half_extents: [0.75, 0.25, 0.5],
            },
            CompoundChild {
                local_offset: [0.5, 0.75, 0.0],
                local_rotation: Quat::IDENTITY,
                shape: ColliderShape3D::Box,
                half_extents: [0.25, 0.75, 0.5],
            },
        ])
        .unwrap();

        let l_body = Body3D::dynamic_box([0.0, 2.0, 0.0], [1.0, 1.0, 0.5]);
        world.insert(l_id, l_body).unwrap();
        world.attach_compound(l_id, compound).unwrap();

        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..120 {
            world.step(dt, Move3D::default()).unwrap();
        }
        let settled = world.body(l_id).unwrap();
        assert!(settled.position[1] > -0.1 && settled.position[1] < 1.5);

        // Ray through the empty top-left notch misses the L-shape compound!
        let miss = world.raycast(
            [settled.position[0] - 0.8, settled.position[1] + 1.0, 5.0],
            [0.0, 0.0, -1.0],
            10.0,
            Some(floor_id),
        );
        assert!(miss.is_none(), "notch between L arms should miss: {miss:?}");

        // Ray through the solid vertical arm hits cleanly.
        let hit = world.raycast(
            [settled.position[0] + 0.5, settled.position[1] + 0.8, 5.0],
            [0.0, 0.0, -1.0],
            10.0,
            Some(floor_id),
        );
        assert_eq!(hit.map(|h| h.body_id), Some(l_id));
    }
}

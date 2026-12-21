//! Static arbitrary triangle-mesh collider backed by an internal SAH [`DynamicBvh`],
//! welded edge-normal smoothing (preventing character/box snagging on floor seams),
//! and BVH-accelerated Moller-Trumbore raycasting.

use super::{
    body::{Aabb3, Body3D},
    bvh::DynamicBvh,
    collision::{self, ContactManifold, ContactPoint},
    compound::{CompoundCollider, collide_compound_pair},
    gjk::{
        BodySupport, ConvexHullCollider, ConvexHullWorld, TriangleSupport, build_convex_manifold,
        gjk_epa,
    },
    heightfield::{
        HeightfieldCollider, closest_point_on_triangle, collide_body_with_heightfield,
        intersect_ray_triangle,
    },
    materials::{Material3D, PairMaterial},
    obb,
};
use crate::Vec3;
use luxury_scene::{ColliderShape3D, Uuid};
use std::collections::HashMap;

/// Borrowed open-world and Physics 2.0 extra colliders passed into rigid-body solving.
#[derive(Clone, Copy)]
pub struct SolverExtras<'a> {
    pub terrain: Option<&'a HeightfieldCollider>,
    pub convex_hulls: &'a HashMap<Uuid, ConvexHullCollider>,
    pub compounds: &'a HashMap<Uuid, CompoundCollider>,
    pub static_meshes: &'a [(Uuid, StaticTriangleMeshCollider)],
}

/// Dispatches pair narrowphase accounting for attached [`CompoundCollider`] and [`ConvexHullCollider`] shapes.
pub fn build_body_pair_manifold(
    ia: usize,
    entries: &[(Uuid, Body3D)],
    bodies_snapshot: &[Body3D],
    ib: usize,
    extras: SolverExtras<'_>,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let ca = extras.compounds.get(&entries[ia].0);
    let cb = extras.compounds.get(&entries[ib].0);
    if ca.is_some() || cb.is_some() {
        return collide_compound_pair(
            ia,
            &bodies_snapshot[ia],
            ca,
            ib,
            &bodies_snapshot[ib],
            cb,
            overlap_eps,
        );
    }
    let ha = extras.convex_hulls.get(&entries[ia].0);
    let hb = extras.convex_hulls.get(&entries[ib].0);
    if ha.is_some() || hb.is_some() {
        build_convex_manifold(
            ia,
            &bodies_snapshot[ia],
            ha,
            ib,
            &bodies_snapshot[ib],
            hb,
            overlap_eps,
        )
    } else {
        collision::build_pair_manifold(
            ia,
            &bodies_snapshot[ia],
            ib,
            &bodies_snapshot[ib],
            overlap_eps,
        )
    }
}

/// Emits contacts against heightfield terrain and all static triangle-mesh colliders.
#[allow(clippy::too_many_arguments)]
pub fn append_world_collider_manifolds(
    bodies_snapshot: &[Body3D],
    entries: &[(Uuid, Body3D)],
    char_id: Option<Uuid>,
    extras: SolverExtras<'_>,
    terrain_idx: Option<usize>,
    mesh_start_idx: usize,
    overlap_eps: f32,
    manifolds: &mut Vec<ContactManifold>,
) {
    for (ia, ba) in bodies_snapshot.iter().enumerate() {
        if !ba.active || !ba.dynamic || ba.sleeping || Some(entries[ia].0) == char_id {
            continue;
        }
        let ha = extras.convex_hulls.get(&entries[ia].0);
        if let (Some(hf), Some(t_idx)) = (extras.terrain, terrain_idx)
            && let Some(m) = collide_body_with_heightfield(ia, ba, t_idx, hf, overlap_eps)
            && m.point_count > 0
        {
            manifolds.push(m);
        }
        for (mi, (_, mesh)) in extras.static_meshes.iter().enumerate() {
            let m_idx = mesh_start_idx + mi;
            if let Some(m) = collide_body_with_trimesh(ia, ba, ha, m_idx, mesh, overlap_eps)
                && m.point_count > 0
            {
                manifolds.push(m);
            }
        }
    }
}

/// Re-evaluates a manifold post-integration for split-impulse position stabilization.
pub fn rebuild_post_manifold(
    m: &ContactManifold,
    entries: &[(Uuid, Body3D)],
    post_snapshot: &[Body3D],
    extras: SolverExtras<'_>,
    terrain_idx: Option<usize>,
    mesh_start_idx: usize,
) -> Option<ContactManifold> {
    if Some(m.idx_b) == terrain_idx
        && let Some(hf) = extras.terrain
    {
        return collide_body_with_heightfield(m.idx_a, &post_snapshot[m.idx_a], m.idx_b, hf, 0.0);
    }
    if m.idx_b >= mesh_start_idx {
        let mi = m.idx_b - mesh_start_idx;
        if let Some((_, mesh)) = extras.static_meshes.get(mi) {
            let ha = extras.convex_hulls.get(&entries[m.idx_a].0);
            return collide_body_with_trimesh(
                m.idx_a,
                &post_snapshot[m.idx_a],
                ha,
                m.idx_b,
                mesh,
                0.0,
            );
        }
    }
    build_body_pair_manifold(m.idx_a, entries, post_snapshot, m.idx_b, extras, 0.0)
}

/// Static arbitrary triangle mesh collider (architectural ramps, bridges, cave walls).
#[derive(Debug, Clone, PartialEq)]
pub struct StaticTriangleMeshCollider {
    pub offset: [f32; 3],
    pub vertices: Vec<Vec3>,
    pub indices: Vec<[u32; 3]>,
    pub tri_normals: Vec<Vec3>,
    /// Per-triangle bitmask (`bits 0..2`): edge `e` is smooth/coplanar with its neighbor.
    pub smooth_edges: Vec<u8>,
    pub material: Material3D,
    pub bvh: DynamicBvh,
    pub local_aabb: Aabb3,
}

impl StaticTriangleMeshCollider {
    /// Builds a compacted static triangle mesh collider with SAH BVH and welded edge flags.
    pub fn new(
        vertices: Vec<[f32; 3]>,
        indices: Vec<[u32; 3]>,
        material: Material3D,
    ) -> Option<Self> {
        if vertices.is_empty() || indices.is_empty() {
            return None;
        }
        let verts: Vec<Vec3> = vertices.into_iter().map(Vec3::from).collect();
        let mut valid_tris = Vec::with_capacity(indices.len());
        let mut tri_normals = Vec::with_capacity(indices.len());
        let mut leaves = Vec::with_capacity(indices.len());
        let mut min_all = Vec3::splat(f32::INFINITY);
        let mut max_all = Vec3::splat(f32::NEG_INFINITY);

        for tri in indices {
            if tri.iter().any(|&i| (i as usize) >= verts.len()) {
                continue;
            }
            let a = verts[tri[0] as usize];
            let b = verts[tri[1] as usize];
            let c = verts[tri[2] as usize];
            let n = (b - a).cross(c - a).normalize_or_zero();
            if n.length_squared() < 1e-6 {
                continue;
            }
            let min_t = a.min(b).min(c);
            let max_t = a.max(b).max(c);
            min_all = min_all.min(min_t);
            max_all = max_all.max(max_t);
            let aabb = Aabb3 {
                min: (min_t - Vec3::splat(0.01)).to_array(),
                max: (max_t + Vec3::splat(0.01)).to_array(),
            };
            leaves.push((valid_tris.len() as u32, aabb));
            valid_tris.push(tri);
            tri_normals.push(n);
        }
        if valid_tris.is_empty() {
            return None;
        }

        // Compute smooth interior-edge flags so dynamic bodies never catch on coplanar seams.
        let mut smooth_edges = vec![0_u8; valid_tris.len()];
        let mut edge_map: HashMap<(u32, u32), (usize, usize)> =
            HashMap::with_capacity(valid_tris.len() * 3);
        for (ti, &tri) in valid_tris.iter().enumerate() {
            for e in 0..3 {
                let u = tri[e];
                let v = tri[(e + 1) % 3];
                let key = if u < v { (u, v) } else { (v, u) };
                if let Some((other_t, other_e)) = edge_map.insert(key, (ti, e))
                    && tri_normals[ti].dot(tri_normals[other_t]) > 0.96
                {
                    smooth_edges[ti] |= 1 << e;
                    smooth_edges[other_t] |= 1 << other_e;
                }
            }
        }

        let mut bvh = DynamicBvh::new();
        bvh.rebuild_from_slices(&leaves);

        Some(Self {
            offset: [0.0; 3],
            vertices: verts,
            indices: valid_tris,
            tri_normals,
            smooth_edges,
            material,
            bvh,
            local_aabb: Aabb3 {
                min: min_all.to_array(),
                max: max_all.to_array(),
            },
        })
    }

    pub fn recenter(&mut self, shift: [f32; 3]) {
        self.offset[0] -= shift[0];
        self.offset[1] -= shift[1];
        self.offset[2] -= shift[2];
    }

    pub fn world_aabb(&self) -> Aabb3 {
        let o = self.offset;
        Aabb3 {
            min: [
                self.local_aabb.min[0] + o[0],
                self.local_aabb.min[1] + o[1],
                self.local_aabb.min[2] + o[2],
            ],
            max: [
                self.local_aabb.max[0] + o[0],
                self.local_aabb.max[1] + o[1],
                self.local_aabb.max[2] + o[2],
            ],
        }
    }
}

/// Builds a [`ContactManifold`] between `body` (optionally backed by `hull`) and `mesh`.
pub fn collide_body_with_trimesh(
    idx_a: usize,
    body: &Body3D,
    hull: Option<&ConvexHullCollider>,
    idx_b: usize,
    mesh: &StaticTriangleMeshCollider,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    if !body.active || !body.aabb.overlaps(&mesh.world_aabb().inflated(0.1)) {
        return None;
    }
    let off = Vec3::from(mesh.offset);
    let local_query = Aabb3 {
        min: [
            body.aabb.min[0] - off.x - 0.05,
            body.aabb.min[1] - off.y - 0.05,
            body.aabb.min[2] - off.z - 0.05,
        ],
        max: [
            body.aabb.max[0] - off.x + 0.05,
            body.aabb.max[1] - off.y + 0.05,
            body.aabb.max[2] - off.z + 0.05,
        ],
    };
    let mut hits = Vec::with_capacity(24);
    mesh.bvh.query_aabb(&local_query, &mut hits);
    if hits.is_empty() {
        return None;
    }
    let mat = PairMaterial::combine(body.material, mesh.material);

    if hull.is_none()
        && matches!(
            body.shape,
            ColliderShape3D::Sphere | ColliderShape3D::Capsule
        )
    {
        return collide_capsule_sphere_trimesh(
            idx_a,
            body,
            idx_b,
            mesh,
            off,
            &hits,
            mat,
            overlap_eps,
        );
    }

    let mut best_pen = overlap_eps;
    let mut best_normal = Vec3::Y;
    let mut points = Vec::with_capacity(hits.len());

    for &ti in &hits {
        let tri = mesh.indices[ti as usize];
        let tri_w = [
            mesh.vertices[tri[0] as usize] + off,
            mesh.vertices[tri[1] as usize] + off,
            mesh.vertices[tri[2] as usize] + off,
        ];
        let tri_n = mesh.tri_normals[ti as usize];
        let epa = if let Some(h) = hull {
            gjk_epa(
                &ConvexHullWorld {
                    hull: h,
                    position: Vec3::from(body.position),
                    rotation: body.rotation,
                    scale: Vec3::from(body.scale),
                },
                &TriangleSupport(tri_w),
                tri_n,
            )
        } else {
            gjk_epa(&BodySupport { body }, &TriangleSupport(tri_w), tri_n)
        };
        if let Some(hit) = epa
            && hit.penetration > overlap_eps
        {
            let mut n = hit.normal;
            // Smooth coplanar seams onto the triangle's outward face normal.
            if n.dot(tri_n) > 0.72 && (mesh.smooth_edges[ti as usize] != 0 || tri_n.y > 0.75) {
                n = tri_n;
            }
            if hit.penetration > best_pen {
                best_pen = hit.penetration;
                best_normal = n;
            }
            points.push(ContactPoint {
                world_point_a: hit.point_a,
                world_point_b: hit.point_b,
                penetration: hit.penetration,
            });
            // Emit supporting face vertices of a convex hull that penetrate this triangle
            // cleanly inside its bounds for rock-solid multi-point resting support.
            if let Some(h) = hull {
                let pos_a = Vec3::from(body.position);
                let scale_a = Vec3::from(body.scale);
                let plane_n = if tri_n.dot(n) >= 0.0 { tri_n } else { -tri_n };
                if plane_n.dot(n) > 0.85 {
                    for &v in &h.vertices {
                        let wv = pos_a + body.rotation * (v * scale_a);
                        let pen = (tri_w[0] - wv).dot(plane_n);
                        if pen > -0.003
                            && point_in_triangle_margin(
                                wv, tri_w[0], tri_w[1], tri_w[2], plane_n, 0.02,
                            )
                        {
                            points.push(ContactPoint {
                                world_point_a: wv,
                                world_point_b: wv + plane_n * pen.max(0.0),
                                penetration: pen.max(0.0),
                            });
                        }
                    }
                }
            }
        }
    }
    if points.is_empty() {
        return None;
    }
    points.sort_by(|a, b| b.penetration.total_cmp(&a.penetration));
    let mut manifold = ContactManifold::empty(idx_a, idx_b, best_normal, mat);
    for pt in points.into_iter().take(4) {
        manifold.push_point(pt);
    }
    Some(manifold)
}

#[allow(clippy::too_many_arguments)]
fn collide_capsule_sphere_trimesh(
    idx_a: usize,
    body: &Body3D,
    idx_b: usize,
    mesh: &StaticTriangleMeshCollider,
    off: Vec3,
    hits: &[u32],
    mat: PairMaterial,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let (seg0, seg1, radius) = obb::capsule_segment_and_radius(body);
    let mut best_pen = overlap_eps;
    let mut best_n = Vec3::Y;
    let mut best_a = Vec3::ZERO;
    let mut best_b = Vec3::ZERO;

    for &ti in hits {
        let tri = mesh.indices[ti as usize];
        let a = mesh.vertices[tri[0] as usize] + off;
        let b = mesh.vertices[tri[1] as usize] + off;
        let c = mesh.vertices[tri[2] as usize] + off;
        let tri_n = mesh.tri_normals[ti as usize];
        let seg_mid = if (seg1 - seg0).length_squared() > 1e-8 {
            let (qa, _) = closest_point_on_triangle(seg0, a, b, c);
            let (qb, _) = closest_point_on_triangle(seg1, a, b, c);
            if (seg0 - qa).length_squared() <= (seg1 - qb).length_squared() {
                seg0
            } else {
                seg1
            }
        } else {
            seg0
        };
        let (closest, interior) = closest_point_on_triangle(seg_mid, a, b, c);
        let delta = seg_mid - closest;
        let dist = delta.length();
        let pen = radius - dist;
        if pen <= best_pen {
            continue;
        }
        let mut n = if dist > 1e-6 { delta / dist } else { tri_n };
        if (interior || mesh.smooth_edges[ti as usize] != 0) && tri_n.dot(n) > 0.35 {
            n = tri_n;
        }
        best_pen = pen;
        best_n = n;
        best_b = closest;
        best_a = seg_mid - n * radius;
    }
    if best_pen <= overlap_eps {
        return None;
    }
    let mut manifold = ContactManifold::empty(idx_a, idx_b, best_n, mat);
    manifold.push_point(ContactPoint {
        world_point_a: best_a,
        world_point_b: best_b,
        penetration: best_pen,
    });
    Some(manifold)
}

#[inline]
fn point_in_triangle_margin(p: Vec3, a: Vec3, b: Vec3, c: Vec3, n: Vec3, margin: f32) -> bool {
    let e0 = (b - a).cross(p - a).dot(n);
    let e1 = (c - b).cross(p - b).dot(n);
    let e2 = (a - c).cross(p - c).dot(n);
    let min_area = -margin * ((b - a).length().max((c - b).length()).max((a - c).length()));
    e0 >= min_area && e1 >= min_area && e2 >= min_area
}

/// BVH-accelerated Moller-Trumbore raycast against [`StaticTriangleMeshCollider`].
pub fn raycast_trimesh(
    origin: [f32; 3],
    unit_dir: [f32; 3],
    max_distance: f32,
    mesh: &StaticTriangleMeshCollider,
) -> Option<(f32, [f32; 3])> {
    let off = Vec3::from(mesh.offset);
    let local_o = [origin[0] - off.x, origin[1] - off.y, origin[2] - off.z];
    let mut cand = Vec::with_capacity(24);
    mesh.bvh
        .query_ray(local_o, unit_dir, max_distance, &mut cand);
    let ro = Vec3::from(local_o);
    let rd = Vec3::from(unit_dir);
    let mut best_t = max_distance + 1.0;
    let mut best_n = [0.0_f32, 1.0, 0.0];
    for ti in cand {
        let tri = mesh.indices[ti as usize];
        let a = mesh.vertices[tri[0] as usize];
        let b = mesh.vertices[tri[1] as usize];
        let c = mesh.vertices[tri[2] as usize];
        if let Some((t, n)) = intersect_ray_triangle(ro, rd, a, b, c)
            && t >= 0.0
            && t < best_t
            && t <= max_distance
        {
            best_t = t;
            best_n = if n.dot(rd) <= 0.0 {
                n.to_array()
            } else {
                (-n).to_array()
            };
        }
    }
    (best_t <= max_distance).then_some((best_t, best_n))
}

#[cfg(test)]
mod tests {
    use super::super::{Move3D, World3D};
    use super::*;
    use std::time::Duration;

    fn make_frustum_hull() -> ConvexHullCollider {
        let pts = vec![
            Vec3::new(-0.8, -0.5, -0.6),
            Vec3::new(0.8, -0.5, -0.6),
            Vec3::new(0.8, -0.5, 0.6),
            Vec3::new(-0.8, -0.5, 0.6),
            Vec3::new(-0.55, 0.5, -0.45),
            Vec3::new(0.55, 0.5, -0.45),
            Vec3::new(0.55, 0.5, 0.45),
            Vec3::new(-0.55, 0.5, 0.45),
        ];
        ConvexHullCollider::from_points(&pts).expect("valid frustum convex hull")
    }

    #[test]
    fn convex_hull_gjk_epa_stacking_and_trimesh_walk_and_raycast() {
        let mut world = World3D::new();
        let mesh_id = Uuid::from_u128(500);
        // Flat + sloped two-triangle bridge ramp built as StaticTriangleMeshCollider.
        let bridge = StaticTriangleMeshCollider::new(
            vec![
                [-12.0, 0.0, -4.0],
                [4.0, 0.0, -4.0],
                [4.0, 0.0, 4.0],
                [-12.0, 0.0, 4.0],
                [12.0, 2.0, -4.0],
                [12.0, 2.0, 4.0],
            ],
            vec![[0, 3, 1], [1, 3, 2], [1, 2, 4], [4, 2, 5]],
            Material3D::CONCRETE,
        )
        .expect("bridge mesh");
        world.add_static_mesh(mesh_id, bridge);

        // Attach a ConvexHullCollider frustum dropped onto the flat trimesh bridge + second hull stacked above.
        let hull_a_id = Uuid::from_u128(10);
        let hull_b_id = Uuid::from_u128(11);
        let frustum = make_frustum_hull();
        assert_eq!(frustum.faces.len(), 6);

        let a =
            Body3D::dynamic_box([-4.0, 1.0, 0.0], [0.8, 0.5, 0.6]).with_material(Material3D::WOOD);
        world.insert(hull_a_id, a).unwrap();
        world
            .attach_convex_hull(hull_a_id, frustum.clone())
            .unwrap();

        let b =
            Body3D::dynamic_box([-4.0, 2.5, 0.0], [0.8, 0.5, 0.6]).with_material(Material3D::WOOD);
        world.insert(hull_b_id, b).unwrap();
        world.attach_convex_hull(hull_b_id, frustum).unwrap();

        // Spawn character on the trimesh bridge and walk cleanly onto the sloped triangle ramp!
        let char_id = Uuid::from_u128(1);
        let mut ch = Body3D::dynamic_box([0.0, 1.05, 0.0], [0.35, 0.9, 0.35]);
        ch.shape = ColliderShape3D::Capsule;
        ch.sync_aabb();
        world.insert(char_id, ch).unwrap();
        world.set_character(char_id, 4.0).unwrap();

        let dt = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..120 {
            world
                .step(
                    dt,
                    Move3D {
                        right: true,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let ha = world.body(hull_a_id).unwrap();
        let hb = world.body(hull_b_id).unwrap();
        assert!(
            ha.position[1] > 0.25 && ha.position[1] < 0.85,
            "hull_a settled on trimesh y={}",
            ha.position[1]
        );
        assert!(
            hb.position[1] > ha.position[1] + 0.3,
            "hull_b stayed supported above hull_a (ha={:?}, hb={:?})",
            ha.position,
            hb.position
        );

        let ch_after = world.body(char_id).unwrap();
        assert!(
            ch_after.position[0] > 4.5,
            "character walked across seam onto ramp x={}",
            ch_after.position[0]
        );
        assert!(
            ch_after.position[1] > 1.0,
            "character climbed trimesh ramp y={}",
            ch_after.position[1]
        );

        let ray_bridge = world
            .raycast([8.0, 10.0, 0.0], [0.0, -1.0, 0.0], 20.0, None)
            .expect("ray hits trimesh bridge");
        assert_eq!(ray_bridge.body_id, mesh_id);
        let ray_hull = world
            .raycast(
                [ha.position[0], 10.0, ha.position[2]],
                [0.0, -1.0, 0.0],
                20.0,
                None,
            )
            .expect("ray hits convex hull");
        assert!(ray_hull.body_id == hull_a_id || ray_hull.body_id == hull_b_id);
    }
}

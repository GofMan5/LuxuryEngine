//! Physics 2.0 GJK + EPA narrowphase, Sutherland-Hodgman face clipping `ContactManifold`
//! builder, and [`ConvexHullCollider`] for arbitrary dynamic convex shapes.

use super::{
    body::{Aabb3, Body3D},
    collision::{ContactManifold, ContactPoint},
    materials::PairMaterial,
    obb,
};
use crate::{Quat, Vec3};
use glam::Mat3;
use luxury_scene::ColliderShape3D;

const GJK_MAX_ITERS: usize = 32;
const EPA_MAX_ITERS: usize = 36;
const EPA_MAX_FACES: usize = 96;
const EPA_EPS: f32 = 1e-4;

/// Support mapping in world space for GJK / EPA queries.
pub trait ConvexSupport {
    fn support_world(&self, dir: Vec3) -> Vec3;
}

/// Arbitrary local-space convex hull with precomputed outward support planes/faces.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvexHullCollider {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<HullFace>,
    pub local_aabb: Aabb3,
    pub bounding_radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HullFace {
    pub normal: Vec3,
    pub plane_d: f32,
    pub indices: Vec<u16>,
}

impl ConvexHullCollider {
    /// Builds a validated [`ConvexHullCollider`] from an arbitrary point cloud,
    /// snapping face planes from distinct triangle normals for stable face-clipping manifolds.
    pub fn from_points(points: &[Vec3]) -> Option<Self> {
        if points.len() < 4 || points.iter().any(|p| !p.is_finite()) {
            return None;
        }
        // Deduplicate vertices within 1mm.
        let mut verts: Vec<Vec3> = Vec::with_capacity(points.len());
        for &p in points {
            if !verts.iter().any(|q| q.distance_squared(p) < 1e-6) {
                verts.push(p);
            }
        }
        if verts.len() < 4 {
            return None;
        }

        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);
        let mut center = Vec3::ZERO;
        for &v in &verts {
            min_p = min_p.min(v);
            max_p = max_p.max(v);
            center += v;
        }
        center /= verts.len() as f32;
        let bounding_radius = verts
            .iter()
            .map(|&v| (v - center).length())
            .fold(0.0_f32, f32::max);
        if bounding_radius <= 1e-4 {
            return None;
        }

        // Extract unique convex faces by probing extreme planes along sampled directions + pairs.
        let mut faces: Vec<HullFace> = Vec::new();
        let n_v = verts.len();
        'tri_outer: for i in 0..n_v {
            for j in (i + 1)..n_v {
                for k in (j + 1)..n_v {
                    let ab = verts[j] - verts[i];
                    let ac = verts[k] - verts[i];
                    let raw_n = ab.cross(ac);
                    if raw_n.length_squared() <= 1e-10 {
                        continue;
                    }
                    let mut n = raw_n.normalize();
                    if n.dot(verts[i] - center) < 0.0 {
                        n = -n;
                    }
                    let d = n.dot(verts[i]);
                    // All points must lie on or behind plane `dot(n, v) <= d + eps`.
                    if verts.iter().any(|&v| n.dot(v) > d + 1e-4) {
                        continue;
                    }
                    if faces.iter().any(|f| f.normal.dot(n) > 0.999) {
                        continue;
                    }
                    let coplanar: Vec<u16> = verts
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| (n.dot(**v) - d).abs() <= 1e-3)
                        .map(|(idx, _)| idx as u16)
                        .collect();
                    if coplanar.len() >= 3 {
                        let sorted = order_coplanar_ccw(&verts, &coplanar, n);
                        faces.push(HullFace {
                            normal: n,
                            plane_d: d,
                            indices: sorted,
                        });
                        if faces.len() >= 64 {
                            break 'tri_outer;
                        }
                    }
                }
            }
        }
        if faces.len() < 4 {
            return None;
        }
        // Keep only hull vertices referenced by at least one exterior face.
        let mut used = vec![false; verts.len()];
        for f in &faces {
            for &idx in &f.indices {
                used[idx as usize] = true;
            }
        }
        let mut remap = vec![u16::MAX; verts.len()];
        let mut hull_verts = Vec::new();
        for (old, &is_used) in used.iter().enumerate() {
            if is_used {
                remap[old] = hull_verts.len() as u16;
                hull_verts.push(verts[old]);
            }
        }
        for f in &mut faces {
            for idx in &mut f.indices {
                *idx = remap[*idx as usize];
            }
        }

        Some(Self {
            vertices: hull_verts,
            faces,
            local_aabb: Aabb3 {
                min: min_p.to_array(),
                max: max_p.to_array(),
            },
            bounding_radius,
        })
    }

    pub fn world_aabb(&self, position: Vec3, rotation: Quat, scale: Vec3) -> Aabb3 {
        let mut min_w = Vec3::splat(f32::INFINITY);
        let mut max_w = Vec3::splat(f32::NEG_INFINITY);
        for &v in &self.vertices {
            let p = position + rotation * (v * scale);
            min_w = min_w.min(p);
            max_w = max_w.max(p);
        }
        Aabb3 {
            min: min_w.to_array(),
            max: max_w.to_array(),
        }
    }
}

/// World-space support wrapper for a [`ConvexHullCollider`].
pub struct ConvexHullWorld<'a> {
    pub hull: &'a ConvexHullCollider,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl ConvexSupport for ConvexHullWorld<'_> {
    fn support_world(&self, dir: Vec3) -> Vec3 {
        let inv_rot = self.rotation.conjugate();
        let local_dir = (inv_rot * dir) * self.scale;
        let mut best_v = self.hull.vertices[0];
        let mut best_d = f32::NEG_INFINITY;
        for &v in &self.hull.vertices {
            let d = v.dot(local_dir);
            if d > best_d {
                best_d = d;
                best_v = v;
            }
        }
        self.position + self.rotation * (best_v * self.scale)
    }
}

/// World-space support wrapper for any built-in [`Body3D`] shape (`Box`, `Sphere`, `Capsule`).
pub struct BodySupport<'a> {
    pub body: &'a Body3D,
}

impl ConvexSupport for BodySupport<'_> {
    fn support_world(&self, dir: Vec3) -> Vec3 {
        let pos = Vec3::from(self.body.position);
        let eff = Vec3::from(self.body.effective_half_extents());
        let unit = dir.normalize_or_zero();
        match self.body.shape {
            ColliderShape3D::Sphere => {
                let r = eff.x.max(eff.y).max(eff.z);
                pos + unit * r
            }
            ColliderShape3D::Capsule => {
                let (a, b, r) = obb::capsule_segment_and_radius(self.body);
                let end = if a.dot(unit) >= b.dot(unit) { a } else { b };
                end + unit * r
            }
            ColliderShape3D::Box => {
                let local_dir = self.body.rotation.conjugate() * unit;
                let local_pt = Vec3::new(
                    if local_dir.x >= 0.0 { eff.x } else { -eff.x },
                    if local_dir.y >= 0.0 { eff.y } else { -eff.y },
                    if local_dir.z >= 0.0 { eff.z } else { -eff.z },
                );
                pos + self.body.rotation * local_pt
            }
        }
    }
}

/// Support wrapper for a single triangle `[a, b, c]`.
pub struct TriangleSupport(pub [Vec3; 3]);

impl ConvexSupport for TriangleSupport {
    fn support_world(&self, dir: Vec3) -> Vec3 {
        let mut best = self.0[0];
        let mut best_d = best.dot(dir);
        for &p in &self.0[1..] {
            let d = p.dot(dir);
            if d > best_d {
                best_d = d;
                best = p;
            }
        }
        best
    }
}

#[derive(Clone, Copy)]
struct SupportPair {
    diff: Vec3,
    pt_a: Vec3,
    pt_b: Vec3,
}

#[derive(Clone, Copy)]
struct GjkSimplex {
    pts: [SupportPair; 4],
    len: usize,
}

impl GjkSimplex {
    fn push_front(&mut self, p: SupportPair) {
        let next_len = (self.len + 1).min(4);
        for i in (1..next_len).rev() {
            self.pts[i] = self.pts[i - 1];
        }
        self.pts[0] = p;
        self.len = next_len;
    }
}

#[inline]
fn minkowski_support(a: &dyn ConvexSupport, b: &dyn ConvexSupport, dir: Vec3) -> SupportPair {
    let d = if dir.length_squared() > 1e-12 {
        dir
    } else {
        Vec3::Y
    };
    let pt_a = a.support_world(d);
    let pt_b = b.support_world(-d);
    SupportPair {
        diff: pt_a - pt_b,
        pt_a,
        pt_b,
    }
}

/// Result of GJK + EPA penetration query (`normal` points from B toward A).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EpaHit {
    pub normal: Vec3,
    pub penetration: f32,
    pub point_a: Vec3,
    pub point_b: Vec3,
}

/// Runs GJK + EPA between convex shapes `a` and `b`.
pub fn gjk_epa(a: &dyn ConvexSupport, b: &dyn ConvexSupport, initial_dir: Vec3) -> Option<EpaHit> {
    let mut dir = if initial_dir.length_squared() > 1e-8 {
        initial_dir.normalize()
    } else {
        Vec3::X
    };
    let first = minkowski_support(a, b, dir);
    if first.diff.dot(dir) < -1e-6 {
        return None;
    }
    let mut simplex = GjkSimplex {
        pts: [first; 4],
        len: 1,
    };
    dir = -first.diff;
    if dir.length_squared() <= 1e-12 {
        // Initial witness already sits on origin -> jitter probe axis.
        dir = Vec3::Y;
    }

    for _ in 0..GJK_MAX_ITERS {
        let p = minkowski_support(a, b, dir);
        if p.diff.dot(dir) < 0.0 {
            return None;
        }
        simplex.push_front(p);
        if update_simplex_towards_origin(&mut simplex, &mut dir) {
            return solve_epa(&simplex, a, b);
        }
        if dir.length_squared() <= 1e-12 {
            return solve_epa(&simplex, a, b);
        }
    }
    None
}

/// Builds a full [`ContactManifold`] between two convex bodies (supporting multi-point
/// face clipping when `hull_a` / `hull_b` are convex hulls!).
pub fn build_convex_manifold(
    idx_a: usize,
    body_a: &Body3D,
    hull_a: Option<&ConvexHullCollider>,
    idx_b: usize,
    body_b: &Body3D,
    hull_b: Option<&ConvexHullCollider>,
    overlap_eps: f32,
) -> Option<ContactManifold> {
    let mut init_dir = Vec3::from(body_a.position) - Vec3::from(body_b.position);
    if init_dir.length_squared() < 1e-8 {
        init_dir = Vec3::Y;
    }
    let hit = match (hull_a, hull_b) {
        (Some(ha), Some(hb)) => gjk_epa(
            &ConvexHullWorld {
                hull: ha,
                position: Vec3::from(body_a.position),
                rotation: body_a.rotation,
                scale: Vec3::from(body_a.scale),
            },
            &ConvexHullWorld {
                hull: hb,
                position: Vec3::from(body_b.position),
                rotation: body_b.rotation,
                scale: Vec3::from(body_b.scale),
            },
            init_dir,
        )?,
        (Some(ha), None) => gjk_epa(
            &ConvexHullWorld {
                hull: ha,
                position: Vec3::from(body_a.position),
                rotation: body_a.rotation,
                scale: Vec3::from(body_a.scale),
            },
            &BodySupport { body: body_b },
            init_dir,
        )?,
        (None, Some(hb)) => gjk_epa(
            &BodySupport { body: body_a },
            &ConvexHullWorld {
                hull: hb,
                position: Vec3::from(body_b.position),
                rotation: body_b.rotation,
                scale: Vec3::from(body_b.scale),
            },
            init_dir,
        )?,
        (None, None) => gjk_epa(
            &BodySupport { body: body_a },
            &BodySupport { body: body_b },
            init_dir,
        )?,
    };

    if hit.penetration <= overlap_eps {
        return None;
    }
    let mat = PairMaterial::combine(body_a.material, body_b.material);
    let mut manifold = ContactManifold::empty(idx_a, idx_b, hit.normal, mat);

    // Clip touching polygon faces when hull_a is stacked against hull_b or a static Box floor!
    if let Some(ha) = hull_a
        && matches!(body_b.shape, ColliderShape3D::Box)
    {
        clip_hull_against_support(ha, body_a, hull_b, body_b, hit, &mut manifold);
    }
    if manifold.point_count == 0 {
        manifold.push_point(ContactPoint {
            world_point_a: hit.point_a,
            world_point_b: hit.point_b,
            penetration: hit.penetration,
        });
    }
    Some(manifold)
}

fn clip_hull_against_support(
    ha: &ConvexHullCollider,
    ba: &Body3D,
    hb: Option<&ConvexHullCollider>,
    bb: &Body3D,
    hit: EpaHit,
    manifold: &mut ContactManifold,
) {
    let pos_a = Vec3::from(ba.position);
    let rot_a = ba.rotation;
    let scale_a = Vec3::from(ba.scale);
    let pos_b = Vec3::from(bb.position);
    let rot_b = bb.rotation;
    let inv_rot_b = rot_b.conjugate();
    let scale_b = Vec3::from(bb.scale);
    let ref_plane_pt = hit.point_b;
    let n = hit.normal; // points B -> A

    // Pick face on hull A most opposite `hit.normal` (i.e. facing B).
    let inv_n = rot_a.conjugate() * (-n);
    let Some(best_face) = ha
        .faces
        .iter()
        .max_by(|f1, f2| f1.normal.dot(inv_n).total_cmp(&f2.normal.dot(inv_n)))
    else {
        return;
    };
    if best_face.normal.dot(inv_n) < 0.7 {
        return;
    }

    let mut pts: Vec<ContactPoint> = Vec::with_capacity(best_face.indices.len() + 4);
    for &vi in &best_face.indices {
        let wa = pos_a + rot_a * (ha.vertices[vi as usize] * scale_a);
        let pen = (ref_plane_pt - wa).dot(n);
        if pen <= -0.004 {
            continue;
        }
        // Clip against hull B's side half-spaces when both are convex hulls.
        if let Some(hull_b) = hb {
            let local_b = (inv_rot_b * (wa - pos_b)) / scale_b;
            let inv_nb = inv_rot_b * n;
            let inside = hull_b
                .faces
                .iter()
                .filter(|f| f.normal.dot(inv_nb) < 0.85)
                .all(|f| f.normal.dot(local_b) <= f.plane_d + 0.02);
            if !inside {
                continue;
            }
        }
        pts.push(ContactPoint {
            world_point_a: wa,
            world_point_b: wa + n * pen.max(0.0),
            penetration: pen.max(0.0),
        });
    }
    // Also collect hull B's supporting face corners that project inside hull A!
    if let Some(hull_b) = hb {
        let inv_nb = inv_rot_b * n;
        if let Some(face_b) = hull_b
            .faces
            .iter()
            .max_by(|f1, f2| f1.normal.dot(inv_nb).total_cmp(&f2.normal.dot(inv_nb)))
            && face_b.normal.dot(inv_nb) >= 0.7
        {
            let inv_rot_a = rot_a.conjugate();
            for &vi in &face_b.indices {
                let wb = pos_b + rot_b * (hull_b.vertices[vi as usize] * scale_b);
                let pen = (wb - hit.point_a).dot(n);
                if pen <= -0.004 {
                    continue;
                }
                let local_a = (inv_rot_a * (wb - pos_a)) / scale_a;
                let inside_a = ha
                    .faces
                    .iter()
                    .filter(|f| f.normal.dot(inv_n) < 0.85)
                    .all(|f| f.normal.dot(local_a) <= f.plane_d + 0.02);
                if inside_a {
                    pts.push(ContactPoint {
                        world_point_a: wb - n * pen.max(0.0),
                        world_point_b: wb,
                        penetration: pen.max(0.0),
                    });
                }
            }
        }
    }
    pts.sort_by(|a, b| b.penetration.total_cmp(&a.penetration));
    for pt in pts.into_iter().take(4) {
        manifold.push_point(pt);
    }
}

/// Raycast against a transformed [`ConvexHullCollider`] via exact face plane clipping (Kay-Kajiya).
pub fn raycast_convex_hull(
    origin: Vec3,
    unit_dir: Vec3,
    max_distance: f32,
    hull: &ConvexHullCollider,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
) -> Option<(f32, Vec3)> {
    let inv_rot = rotation.conjugate();
    let local_o = (inv_rot * (origin - position)) / scale;
    let local_d = (inv_rot * unit_dir) / scale;

    let mut t_enter = 0.0_f32;
    let mut t_exit = max_distance;
    let mut hit_local_n = Vec3::Y;

    for f in &hull.faces {
        let denom = f.normal.dot(local_d);
        let dist = f.normal.dot(local_o) - f.plane_d;
        if denom.abs() < 1e-8 {
            if dist > 0.0 {
                return None;
            }
            continue;
        }
        let t = -dist / denom;
        if denom < 0.0 {
            if t > t_enter {
                t_enter = t;
                hit_local_n = f.normal;
            }
        } else {
            t_exit = t_exit.min(t);
        }
        if t_enter > t_exit {
            return None;
        }
    }
    (t_enter >= 0.0 && t_enter <= max_distance).then(|| {
        let world_n = (rotation * (hit_local_n / scale)).normalize_or_zero();
        (t_enter, world_n)
    })
}

fn update_simplex_towards_origin(s: &mut GjkSimplex, dir: &mut Vec3) -> bool {
    match s.len {
        2 => {
            let a = s.pts[0].diff;
            let b = s.pts[1].diff;
            let ab = b - a;
            let ao = -a;
            if ab.dot(ao) > 0.0 {
                let perp = ab.cross(ao).cross(ab);
                *dir = if perp.length_squared() > 1e-12 {
                    perp
                } else {
                    any_perp(ab)
                };
            } else {
                s.len = 1;
                *dir = ao;
            }
            false
        }
        3 => {
            let a = s.pts[0].diff;
            let b = s.pts[1].diff;
            let c = s.pts[2].diff;
            let ab = b - a;
            let ac = c - a;
            let ao = -a;
            let abc = ab.cross(ac);
            if abc.cross(ac).dot(ao) > 0.0 {
                if ac.dot(ao) > 0.0 {
                    s.pts[1] = s.pts[2];
                    s.len = 2;
                    *dir = ac.cross(ao).cross(ac);
                } else {
                    return check_ab_edge(s, a, ab, ao, dir);
                }
            } else if ab.cross(abc).dot(ao) > 0.0 {
                return check_ab_edge(s, a, ab, ao, dir);
            } else if abc.dot(ao) > 0.0 {
                *dir = abc;
            } else {
                s.pts.swap(1, 2);
                *dir = -abc;
            }
            false
        }
        4 => {
            let a = s.pts[0].diff;
            let b = s.pts[1].diff;
            let c = s.pts[2].diff;
            let d = s.pts[3].diff;
            let ab = b - a;
            let ac = c - a;
            let ad = d - a;
            let ao = -a;
            let abc = ab.cross(ac);
            let acd = ac.cross(ad);
            let adb = ad.cross(ab);
            if abc.dot(ao) > 0.0 {
                s.len = 3;
                return update_simplex_towards_origin(s, dir);
            }
            if acd.dot(ao) > 0.0 {
                s.pts[1] = s.pts[2];
                s.pts[2] = s.pts[3];
                s.len = 3;
                return update_simplex_towards_origin(s, dir);
            }
            if adb.dot(ao) > 0.0 {
                s.pts[2] = s.pts[1];
                s.pts[1] = s.pts[3];
                s.len = 3;
                return update_simplex_towards_origin(s, dir);
            }
            true
        }
        _ => false,
    }
}

fn check_ab_edge(s: &mut GjkSimplex, _a: Vec3, ab: Vec3, ao: Vec3, dir: &mut Vec3) -> bool {
    if ab.dot(ao) > 0.0 {
        s.len = 2;
        *dir = ab.cross(ao).cross(ab);
    } else {
        s.len = 1;
        *dir = ao;
    }
    false
}

#[derive(Clone, Copy)]
struct EpaFace {
    idx: [usize; 3],
    normal: Vec3,
    dist: f32,
}

fn solve_epa(simplex: &GjkSimplex, a: &dyn ConvexSupport, b: &dyn ConvexSupport) -> Option<EpaHit> {
    // Ensure we always start EPA with a valid 4-vertex tetrahedron enclosing origin.
    let mut verts = Vec::with_capacity(64);
    for i in 0..simplex.len {
        verts.push(simplex.pts[i]);
    }
    let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
    let mut ax_i = 0;
    while verts.len() < 4 && ax_i < axes.len() {
        let p = minkowski_support(a, b, axes[ax_i]);
        ax_i += 1;
        if !verts.iter().any(|v| v.diff.distance_squared(p.diff) < 1e-6) {
            verts.push(p);
        }
    }
    if verts.len() < 4 {
        return None;
    }

    let mut faces = Vec::with_capacity(EPA_MAX_FACES);
    let tetra_faces = [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];
    let tet_center = (verts[0].diff + verts[1].diff + verts[2].diff + verts[3].diff) * 0.25;
    for mut tri in tetra_faces {
        if let Some(mut f) = build_epa_face(&verts, tri) {
            if f.normal.dot(verts[tri[0]].diff - tet_center) < 0.0 {
                tri.swap(1, 2);
                f = build_epa_face(&verts, tri)?;
            }
            faces.push(f);
        }
    }
    if faces.is_empty() {
        return None;
    }

    let mut best_face = faces[0];
    for _ in 0..EPA_MAX_ITERS {
        let (min_idx, closest) = faces
            .iter()
            .enumerate()
            .min_by(|(_, x), (_, y)| x.dist.total_cmp(&y.dist))?;
        best_face = *closest;
        let sup = minkowski_support(a, b, closest.normal);
        let sup_dist = closest.normal.dot(sup.diff);
        if sup_dist - closest.dist < EPA_EPS || faces.len() >= EPA_MAX_FACES - 8 {
            break;
        }
        let _ = min_idx;
        let new_v_idx = verts.len();
        verts.push(sup);

        let mut loose_edges: Vec<(usize, usize)> = Vec::new();
        let mut kept_faces = Vec::with_capacity(faces.len());
        for f in faces {
            if f.normal.dot(sup.diff - verts[f.idx[0]].diff) > 0.0 {
                for e in 0..3 {
                    let u = f.idx[e];
                    let v = f.idx[(e + 1) % 3];
                    if let Some(pos) = loose_edges.iter().position(|&(x, y)| x == v && y == u) {
                        loose_edges.swap_remove(pos);
                    } else {
                        loose_edges.push((u, v));
                    }
                }
            } else {
                kept_faces.push(f);
            }
        }
        faces = kept_faces;
        for (u, v) in loose_edges {
            if let Some(nf) = build_epa_face(&verts, [u, v, new_v_idx]) {
                faces.push(nf);
            }
        }
        if faces.is_empty() {
            break;
        }
    }

    let va = verts[best_face.idx[0]];
    let vb = verts[best_face.idx[1]];
    let vc = verts[best_face.idx[2]];
    let bary = barycentric_origin_on_tri(va.diff, vb.diff, vc.diff, best_face.normal);
    let point_a = va.pt_a * bary[0] + vb.pt_a * bary[1] + vc.pt_a * bary[2];
    let point_b = va.pt_b * bary[0] + vb.pt_b * bary[1] + vc.pt_b * bary[2];
    Some(EpaHit {
        normal: -best_face.normal,
        penetration: best_face.dist.max(0.0),
        point_a,
        point_b,
    })
}

fn build_epa_face(verts: &[SupportPair], mut idx: [usize; 3]) -> Option<EpaFace> {
    let a = verts[idx[0]].diff;
    let b = verts[idx[1]].diff;
    let c = verts[idx[2]].diff;
    let mut n = (b - a).cross(c - a);
    let len_sq = n.length_squared();
    if len_sq <= 1e-12 {
        return None;
    }
    n /= len_sq.sqrt();
    let mut dist = n.dot(a);
    if dist < 0.0 {
        n = -n;
        dist = -dist;
        idx.swap(1, 2);
    }
    Some(EpaFace {
        idx,
        normal: n,
        dist,
    })
}

fn barycentric_origin_on_tri(a: Vec3, b: Vec3, c: Vec3, n: Vec3) -> [f32; 3] {
    let p = n * n.dot(a);
    let v0 = b - a;
    let v1 = c - a;
    let v2 = p - a;
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() <= 1e-10 {
        return [1.0 / 3.0; 3];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    let u = 1.0 - v - w;
    [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0), w.clamp(0.0, 1.0)]
}

fn order_coplanar_ccw(verts: &[Vec3], indices: &[u16], n: Vec3) -> Vec<u16> {
    let mut c = Vec3::ZERO;
    for &i in indices {
        c += verts[i as usize];
    }
    c /= indices.len() as f32;
    let t1 = any_perp(n);
    let t2 = n.cross(t1).normalize_or_zero();
    let mut out = indices.to_vec();
    out.sort_by(|&ia, &ib| {
        let da = verts[ia as usize] - c;
        let db = verts[ib as usize] - c;
        let aa = da.dot(t2).atan2(da.dot(t1));
        let ab = db.dot(t2).atan2(db.dot(t1));
        aa.total_cmp(&ab)
    });
    out
}

#[inline]
fn any_perp(n: Vec3) -> Vec3 {
    let hint = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    hint.cross(n).normalize_or_zero()
}

/// Computes local inertia inverse for a hull approximated cleanly via its bounding OBB + scale.
pub fn _hull_box_extents(hull: &ConvexHullCollider) -> [f32; 3] {
    [
        ((hull.local_aabb.max[0] - hull.local_aabb.min[0]) * 0.5).max(0.05),
        ((hull.local_aabb.max[1] - hull.local_aabb.min[1]) * 0.5).max(0.05),
        ((hull.local_aabb.max[2] - hull.local_aabb.min[2]) * 0.5).max(0.05),
    ]
}

#[allow(dead_code)]
fn _mat3_unused(_: Mat3) {}

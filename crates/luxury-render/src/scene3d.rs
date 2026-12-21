//! CPU projection of 3D axis-aligned boxes into sprite quads for the existing
//! GPU pass. This is a flat-shaded debug/presentation view: no depth buffer,
//! no PBR, no shadows, no glTF — painter order by face depth and a per-face
//! shade stand in for lighting. Faces with any corner outside the frustum are
//! skipped (no clipping); that keeps the function exact and testable, and the
//! limitation is deliberate for this slice.

use crate::{SpriteCamera, SpriteQuad};

/// Camera that makes world XY equal NDC XY at aspect 1: `vertical_span = 2`
/// gives `y_scale = 1`, and callers pass the same `aspect` they projected
/// with so `x_scale` cancels the projection's aspect.
pub const NDC_CAMERA: SpriteCamera = SpriteCamera {
    center: [0.0, 0.0],
    vertical_span: 2.0,
};

/// An axis-aligned box in world meters plus its base straight-alpha tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub tint: [f32; 4],
}

/// An oriented box in world meters defined by center, half-extents, and unit quaternion `[x, y, z, w]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientedBox3 {
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
    pub rotation_xyzw: [f32; 4],
    pub tint: [f32; 4],
}

impl From<Box3> for OrientedBox3 {
    fn from(b: Box3) -> Self {
        Self {
            center: [
                0.5 * (b.min[0] + b.max[0]),
                0.5 * (b.min[1] + b.max[1]),
                0.5 * (b.min[2] + b.max[2]),
            ],
            half_extents: [
                0.5 * (b.max[0] - b.min[0]),
                0.5 * (b.max[1] - b.min[1]),
                0.5 * (b.max[2] - b.min[2]),
            ],
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            tint: b.tint,
        }
    }
}

/// Projects `boxes` through `project` (world → NDC `x,y` in `[-1,1]` and depth
/// in `[0,1]`, `None` when outside the frustum) into quads for [`NDC_CAMERA`]
/// at `aspect`. Quads are ordered back-to-front so the painter's-algorithm
/// sprite pass draws nearer faces over farther ones. Quads whose face has any
/// unprojectable corner are omitted.
pub fn scene3d_quads<F>(boxes: &[Box3], aspect: f32, project: F) -> Vec<SpriteQuad>
where
    F: Fn([f32; 3]) -> Option<[f32; 3]>,
{
    let x_scale = 2.0 / (NDC_CAMERA.vertical_span * aspect.max(f32::MIN_POSITIVE));
    let y_scale = 2.0 / NDC_CAMERA.vertical_span;
    let mut faces: Vec<(f32, SpriteQuad)> = Vec::new();
    for box_ in boxes {
        // One flat-shaded pass, one white 1x1 texture: every face samples
        // texture 0 and carries its colour entirely in `tint`.
        let [x0, y0, z0] = box_.min;
        let [x1, y1, z1] = box_.max;
        // Six faces as corner loops, each with an outward normal for shading.
        let faces_of_box: [([[f32; 3]; 4], [f32; 3]); 6] = [
            // -Z (towards a camera looking down +Z) and +Z
            (
                [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                [0.0, 0.0, -1.0],
            ),
            (
                [[x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]],
                [0.0, 0.0, 1.0],
            ),
            // -X and +X
            (
                [[x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]],
                [-1.0, 0.0, 0.0],
            ),
            (
                [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                [1.0, 0.0, 0.0],
            ),
            // -Y and +Y
            (
                [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]],
                [0.0, -1.0, 0.0],
            ),
            (
                [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [0.0, 1.0, 0.0],
            ),
        ];
        for (corners, normal) in faces_of_box {
            let mut ndc: [[f32; 3]; 4] = [[0.0; 3]; 4];
            let mut depth_sum = 0.0;
            let mut ok = true;
            for (slot, corner) in ndc.iter_mut().zip(corners) {
                match project(corner) {
                    Some(value) => {
                        *slot = value;
                        depth_sum += value[2];
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            // Headlamp shading: faces towards the viewer (-Z in a camera
            // looking down +Z) are brightest; this is a flat shade, not light.
            let shade = 0.55 + 0.45 * (-normal[2]).clamp(0.0, 1.0) + 0.15 * normal[1].abs();
            let tint = [
                box_.tint[0] * shade,
                box_.tint[1] * shade,
                box_.tint[2] * shade,
                box_.tint[3],
            ];
            // Each corner keeps its own projected depth: with the depth-tested
            // pipeline (`SpriteBatch::new_depth`) this resolves intersecting
            // and sloped faces per pixel; the back-to-front order below still
            // serves depth-less callers.
            let world = ndc.map(|[x, y, depth]| [x / x_scale, y / y_scale, depth]);
            faces.push((
                depth_sum / 4.0,
                SpriteQuad {
                    texture_index: 0,
                    corners: world,
                    tint,
                },
            ));
        }
    }
    // Back to front: larger depth (farther) first.
    faces.sort_by(|a, b| b.0.total_cmp(&a.0));
    faces.into_iter().map(|(_, quad)| quad).collect()
}

/// Rounding slack for the frustum plane tests in [`clip_to_frustum`], in the
/// plane's own (clip-space) units.
const CLIP_EPSILON: f32 = 1e-5;

/// Clips `polygon` (clip-space, homogeneous) against the frustum planes of a
/// 0..1-depth right-handed projection (`|x| <= w`, `|y| <= w`, `0 <= z <= w`),
/// Sutherland–Hodgman style. Points behind the near plane (`w <= 0`) are
/// never produced: the `z >= 0` plane is tested as `z >= 0` with the
/// interpolation guarded by `w > 0` on the kept side. Returns the clipped
/// polygon, possibly with more vertices than the input; empty when the face is
/// entirely outside.
pub fn clip_to_frustum(polygon: &[[f32; 4]]) -> Vec<[f32; 4]> {
    // Plane test: inside when f(point) >= 0. The near plane comes first:
    // after it every surviving vertex has w >= near > 0, so the side planes
    // never interpolate across w = 0 (where clip coordinates blow up and a
    // naive order silently empties a near-straddling face).
    let planes: [fn([f32; 4]) -> f32; 6] = [
        |p| p[2],        // z >=  0 (near)
        |p| p[3] - p[2], // z <=  w (far)
        |p| p[3] + p[0], // x >= -w
        |p| p[3] - p[0], // x <=  w
        |p| p[3] + p[1], // y >= -w
        |p| p[3] - p[1], // y <=  w
    ];
    let mut output = polygon.to_vec();
    for distance in planes {
        let input = std::mem::take(&mut output);
        // A vertex counts as inside from `-CLIP_EPSILON`: a point that sits
        // exactly on a plane (the near plane at z = 0 in particular) arrives
        // with a few ulp of rounding noise and must not be classified as
        // outside, or a face resting on the plane is emptied entirely.
        let inside = |p: [f32; 4]| distance(p) + CLIP_EPSILON >= 0.0;
        for (index, current) in input.iter().enumerate() {
            let previous = &input[(index + input.len() - 1) % input.len()];
            let d_current = distance(*current);
            let d_previous = distance(*previous);
            if inside(*current) != inside(*previous) {
                // Crossing: interpolate in clip space (linear in the plane
                // test, so the intersection is exact for planar faces).
                let t = d_previous / (d_previous - d_current);
                let lerp = |a: f32, b: f32| a + (b - a) * t;
                output.push([
                    lerp(previous[0], current[0]),
                    lerp(previous[1], current[1]),
                    lerp(previous[2], current[2]),
                    lerp(previous[3], current[3]),
                ]);
            }
            if inside(*current) {
                output.push(*current);
            }
        }
        if output.is_empty() {
            return output;
        }
    }
    output
}

/// Triangulates a convex polygon as a fan and emits one sprite quad per
/// triangle (the fourth corner repeats the third, so the pass's second
/// triangle is degenerate and only one is rasterised). Per-vertex `x, y` are
/// divided by `w` into NDC and mapped into the camera space of
/// [`NDC_CAMERA`] at `aspect`; `z/w` is the 0..1 depth kept per corner.
pub fn polygon_quads(polygon: &[[f32; 4]], aspect: f32, tint: [f32; 4]) -> Vec<SpriteQuad> {
    let x_scale = 2.0 / (NDC_CAMERA.vertical_span * aspect.max(f32::MIN_POSITIVE));
    let y_scale = 2.0 / NDC_CAMERA.vertical_span;
    let to_corner = |p: [f32; 4]| -> [f32; 3] {
        let w = p[3].max(f32::MIN_POSITIVE);
        [
            p[0] / w / x_scale,
            p[1] / w / y_scale,
            (p[2] / w).clamp(0.0, 1.0),
        ]
    };
    let mut quads = Vec::new();
    for index in 1..polygon.len().saturating_sub(1) {
        quads.push(SpriteQuad {
            texture_index: 0,
            corners: [
                to_corner(polygon[0]),
                to_corner(polygon[index]),
                to_corner(polygon[index + 1]),
                to_corner(polygon[index + 1]),
            ],
            tint,
        });
    }
    quads
}

/// Whether [`scene3d_quads_clipped`] drops faces that point away from the
/// camera before clipping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Backfaces {
    /// Keep every face; hidden ones are resolved by the depth test (the
    /// behaviour before backface culling existed).
    Draw,
    /// Drop faces whose outward normal points away from `eye` (world space):
    /// `dot(normal, eye - corner) <= 0`. Halves the quads for a closed box.
    /// Decided from world geometry, not from the projected winding: the NDC
    /// signed area of a side face passing close to the eye has the wrong sign
    /// (found in round 45 — every side face read as front-facing).
    Cull { eye: [f32; 3] },
}

/// Projects `boxes` through `project` (world → clip-space `x, y, z, w` as
/// produced by a right-handed 0..1-depth view-projection) into quads for
/// [`NDC_CAMERA`] at `aspect`. Unlike [`scene3d_quads`], faces are clipped to
/// the frustum in clip space before the perspective divide, so a box that
/// straddles the near plane or the side planes is cut at the plane instead of
/// disappearing. Faces entirely outside yield no quads. Ordering and shading
/// follow [`scene3d_quads`]; with the depth-tested pipeline the order is only
/// a fallback. `backfaces` selects whether away-facing faces are dropped.
pub fn scene3d_quads_clipped<F>(
    boxes: &[Box3],
    aspect: f32,
    project: F,
    backfaces: Backfaces,
) -> Vec<SpriteQuad>
where
    F: Fn([f32; 3]) -> [f32; 4],
{
    let mut faces: Vec<(f32, SpriteQuad)> = Vec::new();
    for box_ in boxes {
        let [x0, y0, z0] = box_.min;
        let [x1, y1, z1] = box_.max;
        let faces_of_box: [([[f32; 3]; 4], [f32; 3]); 6] = [
            (
                [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                [0.0, 0.0, -1.0],
            ),
            (
                [[x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]],
                [0.0, 0.0, 1.0],
            ),
            (
                [[x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]],
                [-1.0, 0.0, 0.0],
            ),
            (
                [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                [1.0, 0.0, 0.0],
            ),
            (
                [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]],
                [0.0, -1.0, 0.0],
            ),
            (
                [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [0.0, 1.0, 0.0],
            ),
        ];
        append_clipped_box_faces(
            &faces_of_box,
            box_.tint,
            aspect,
            &project,
            backfaces,
            &mut faces,
        );
    }
    faces.sort_by(|a, b| b.0.total_cmp(&a.0));
    faces.into_iter().map(|(_, quad)| quad).collect()
}

/// Projects oriented 3D boxes (center, half-extents, unit quaternion `xyzw`) with
/// frustum clipping and back-face culling into [`SpriteQuad`]s.
pub fn scene3d_oriented_quads_clipped<F>(
    boxes: &[OrientedBox3],
    aspect: f32,
    project: F,
    backfaces: Backfaces,
) -> Vec<SpriteQuad>
where
    F: Fn([f32; 3]) -> [f32; 4],
{
    let mut faces: Vec<(f32, SpriteQuad)> = Vec::new();
    for box_ in boxes {
        let [hx, hy, hz] = box_.half_extents;
        let [cx, cy, cz] = box_.center;
        let q = normalize_quat_xyzw(box_.rotation_xyzw);
        let xform = |p: [f32; 3]| -> [f32; 3] {
            let r = rotate_vec3_by_quat(q, p);
            [cx + r[0], cy + r[1], cz + r[2]]
        };
        let local_faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
            (
                [
                    [-hx, -hy, -hz],
                    [hx, -hy, -hz],
                    [hx, hy, -hz],
                    [-hx, hy, -hz],
                ],
                [0.0, 0.0, -1.0],
            ),
            (
                [[hx, -hy, hz], [-hx, -hy, hz], [-hx, hy, hz], [hx, hy, hz]],
                [0.0, 0.0, 1.0],
            ),
            (
                [
                    [-hx, -hy, hz],
                    [-hx, -hy, -hz],
                    [-hx, hy, -hz],
                    [-hx, hy, hz],
                ],
                [-1.0, 0.0, 0.0],
            ),
            (
                [[hx, -hy, -hz], [hx, -hy, hz], [hx, hy, hz], [hx, hy, -hz]],
                [1.0, 0.0, 0.0],
            ),
            (
                [
                    [-hx, -hy, hz],
                    [hx, -hy, hz],
                    [hx, -hy, -hz],
                    [-hx, -hy, -hz],
                ],
                [0.0, -1.0, 0.0],
            ),
            (
                [[-hx, hy, -hz], [hx, hy, -hz], [hx, hy, hz], [-hx, hy, hz]],
                [0.0, 1.0, 0.0],
            ),
        ];
        let world_faces =
            local_faces.map(|(corners, n)| (corners.map(xform), rotate_vec3_by_quat(q, n)));
        append_clipped_box_faces(
            &world_faces,
            box_.tint,
            aspect,
            &project,
            backfaces,
            &mut faces,
        );
    }
    faces.sort_by(|a, b| b.0.total_cmp(&a.0));
    faces.into_iter().map(|(_, quad)| quad).collect()
}

fn append_clipped_box_faces<F>(
    faces_of_box: &[([[f32; 3]; 4], [f32; 3]); 6],
    base_tint: [f32; 4],
    aspect: f32,
    project: &F,
    backfaces: Backfaces,
    out: &mut Vec<(f32, SpriteQuad)>,
) where
    F: Fn([f32; 3]) -> [f32; 4],
{
    for (corners, normal) in faces_of_box {
        if let Backfaces::Cull { eye } = backfaces {
            let to_eye = [
                eye[0] - corners[0][0],
                eye[1] - corners[0][1],
                eye[2] - corners[0][2],
            ];
            let facing = normal[0] * to_eye[0] + normal[1] * to_eye[1] + normal[2] * to_eye[2];
            if facing <= 0.0 {
                continue;
            }
        }
        let clip: Vec<[f32; 4]> = corners.iter().map(|corner| project(*corner)).collect();
        let clipped = clip_to_frustum(&clip);
        if clipped.len() < 3 {
            continue;
        }
        let shade = 0.55 + 0.45 * (-normal[2]).clamp(0.0, 1.0) + 0.15 * normal[1].abs();
        let tint = [
            base_tint[0] * shade,
            base_tint[1] * shade,
            base_tint[2] * shade,
            base_tint[3],
        ];
        let depth_sum: f32 = clipped
            .iter()
            .map(|p| p[2] / p[3].max(f32::MIN_POSITIVE))
            .sum();
        for quad in polygon_quads(&clipped, aspect, tint) {
            out.push((depth_sum / clipped.len() as f32, quad));
        }
    }
}

#[inline]
fn normalize_quat_xyzw(q: [f32; 4]) -> [f32; 4] {
    let len_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = len_sq.sqrt().recip();
    [q[0] * inv, q[1] * inv, q[2] * inv, q[3] * inv]
}

#[inline]
fn rotate_vec3_by_quat(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [qx, qy, qz, qw] = q;
    let tx = 2.0 * (qy * v[2] - qz * v[1]);
    let ty = 2.0 * (qz * v[0] - qx * v[2]);
    let tz = 2.0 * (qx * v[1] - qy * v[0]);
    [
        v[0] + qw * tx + (qy * tz - qz * ty),
        v[1] + qw * ty + (qz * tx - qx * tz),
        v[2] + qw * tz + (qx * ty - qy * tx),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ortho(point: [f32; 3]) -> Option<[f32; 3]> {
        let [x, y, z] = point;
        if !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y) {
            return None;
        }
        Some([x, y, ((z + 10.0) / 20.0).clamp(0.0, 1.0)])
    }

    pub(super) fn box_(min: [f32; 3], max: [f32; 3], tint: [f32; 4]) -> Box3 {
        Box3 { min, max, tint }
    }

    #[test]
    fn faces_are_projected_shaded_and_ordered_back_to_front() {
        let near = box_([-0.2, -0.2, -1.0], [0.2, 0.2, -0.5], [1.0, 0.0, 0.0, 1.0]);
        let far = box_([-0.6, -0.6, 1.0], [0.6, 0.6, 2.0], [0.0, 0.0, 1.0, 1.0]);
        let quads = scene3d_quads(&[near, far], 1.0, ortho);
        assert_eq!(quads.len(), 12, "both boxes fully inside: six faces each");
        // Every face of the far box precedes every face of the near box.
        let is_blue = |q: &SpriteQuad| q.tint[2] > 0.5 && q.tint[0] < 0.1;
        let is_red = |q: &SpriteQuad| q.tint[0] > 0.5 && q.tint[2] < 0.1;
        let last_blue = quads.iter().rposition(is_blue).unwrap();
        let first_red = quads.iter().position(is_red).unwrap();
        assert!(last_blue < first_red, "far box painted first");
        assert_eq!(quads.iter().filter(|q| is_blue(q)).count(), 6);
        assert_eq!(quads.iter().filter(|q| is_red(q)).count(), 6);
        let reds = || quads.iter().filter(|q| is_red(q));
        // The -Z face (towards the viewer) is the brightest face of a box.
        let brightest_red = reds()
            .max_by(|a, b| a.tint[0].total_cmp(&b.tint[0]))
            .unwrap();
        assert!(
            brightest_red.tint[0] > 0.99,
            "headlamp face keeps full tint"
        );
        // +Z face (back) is the dimmest: shade 0.55 (plus no Y term).
        let dimmest_red = reds()
            .min_by(|a, b| a.tint[0].total_cmp(&b.tint[0]))
            .unwrap();
        assert!((dimmest_red.tint[0] - 0.55).abs() < 1e-6);
        // Alpha is never touched by shading.
        assert!(quads.iter().all(|q| q.tint[3] == 1.0));
    }

    /// Simple right-handed perspective with 0..1 depth (glam `perspective_rh`
    /// convention): eye at +Z looking down -Z, used as a clip-space projector.
    pub(super) fn perspective_clip(
        eye_z: f32,
        fov_y_deg: f32,
        aspect: f32,
    ) -> impl Fn([f32; 3]) -> [f32; 4] + Copy {
        move |[x, y, z]| {
            let f = 1.0 / (fov_y_deg.to_radians() * 0.5).tan();
            let near = 0.1f32;
            let far = 100.0f32;
            // Camera looks down -Z from eye_z; depth range 0..1 (Vulkan-style).
            let z_cam = eye_z - z;
            let x_clip = f / aspect * x;
            let y_clip = f * y;
            let z_clip = far / (far - near) * z_cam - far * near / (far - near);
            [x_clip, y_clip, z_clip, z_cam]
        }
    }

    #[test]
    fn clip_keeps_inside_cuts_crossing_and_drops_outside_polygons() {
        let project = perspective_clip(5.0, 60.0, 1.0);
        // Fully inside: unchanged vertex count and order.
        let inside: Vec<[f32; 4]> = [
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ]
        .iter()
        .map(|p| project(*p))
        .collect();
        assert_eq!(clip_to_frustum(&inside).len(), 4);
        // Fully behind the near plane (w <= 0): nothing survives.
        let behind: Vec<[f32; 4]> = [
            [-0.5, -0.5, 6.0],
            [0.5, -0.5, 6.0],
            [0.5, 0.5, 6.0],
            [-0.5, 0.5, 6.0],
        ]
        .iter()
        .map(|p| project(*p))
        .collect();
        assert!(clip_to_frustum(&behind).is_empty());
        // Straddling the near plane: a planar floor at y = -0.5 running from
        // z = 4 (in front of the camera at z = 5) to z = 6 (behind it). The
        // front part is kept, the back part is cut at the near plane, and every
        // result vertex has w > 0 and z >= 0. (The first draft used a non-
        // planar quad; the clipper is exact for planar faces, as box faces are.)
        let straddle: Vec<[f32; 4]> = [
            [-2.0, -0.5, 4.0],
            [2.0, -0.5, 4.0],
            [2.0, -0.5, 6.0],
            [-2.0, -0.5, 6.0],
        ]
        .iter()
        .map(|p| project(*p))
        .collect();
        let clipped = clip_to_frustum(&straddle);
        assert!(clipped.len() >= 3, "straddling face is cut, not dropped");
        for p in &clipped {
            assert!(p[3] > 0.0, "w stays positive: {p:?}");
            assert!(p[2] >= -1e-6, "depth stays at or in front of near: {p:?}");
            assert!(
                p[0] <= p[3] + 1e-5 && p[0] >= -p[3] - 1e-5,
                "x inside: {p:?}"
            );
        }
        // Side clip: a wide quad crossing x = +-w gets more vertices and all
        // of them satisfy |x| <= w.
        let wide: Vec<[f32; 4]> = [
            [-20.0, -0.5, 0.0],
            [20.0, -0.5, 0.0],
            [20.0, 0.5, 0.0],
            [-20.0, 0.5, 0.0],
        ]
        .iter()
        .map(|p| project(*p))
        .collect();
        let side = clip_to_frustum(&wide);
        assert_eq!(side.len(), 4, "two side crossings keep four vertices");
        for p in &side {
            assert!(p[3] - p[0] >= -1e-5 && p[3] + p[0] >= -1e-5);
        }
    }

    #[test]
    fn clipped_boxes_render_a_near_straddling_box_instead_of_dropping_it() {
        let aspect = 1.0;
        // Camera at z = 5 looking down -Z; a box from z = 4 (in front of the
        // camera) through z = 6 (behind it), so every side face straddles the
        // near plane and only the front face is wholly visible.
        let project = perspective_clip(5.0, 60.0, aspect);
        // A tall box straddling the camera plane: its floor and ceiling cut at
        // the near plane instead of vanishing.
        let straddling = box_([-0.5, -0.5, 4.0], [0.5, 0.5, 6.0], [1.0, 0.0, 0.0, 1.0]);
        let old = scene3d_quads(&[straddling], aspect, |p| {
            let clip = project(p);
            if clip[3] <= 0.0 {
                return None;
            }
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
            (ndc[2] >= 0.0 && ndc[2] <= 1.0 && ndc[0].abs() <= 1.0 && ndc[1].abs() <= 1.0)
                .then_some(ndc)
        });
        assert!(
            old.len() <= 1,
            "the NDC path keeps at most the wholly-visible front face: {}",
            old.len()
        );
        let clipped = scene3d_quads_clipped(&[straddling], aspect, project, Backfaces::Draw);
        assert!(
            !clipped.is_empty(),
            "the clipped path keeps the visible part"
        );
        assert!(
            clipped.len() > old.len(),
            "clipping retains the cut side faces: {} vs {}",
            clipped.len(),
            old.len()
        );
        for quad in &clipped {
            assert!(
                quad.corners
                    .iter()
                    .all(|c| c[2] >= -1e-6 && c[2] <= 1.0 + 1e-6),
                "depth in 0..1: {:?}",
                quad.corners
            );
            // Fan triangles: fourth corner repeats the third.
            assert_eq!(quad.corners[2], quad.corners[3]);
        }
        // A box fully inside projects to the same quads on both paths.
        let inside = box_([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0], [0.0, 0.0, 1.0, 1.0]);
        let a = scene3d_quads_clipped(&[inside], aspect, project, Backfaces::Draw);
        let b = scene3d_quads(&[inside], aspect, |p| {
            let clip = project(p);
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
            Some(ndc)
        });
        // Each quad becomes two fan triangles; compare the union of corners
        // per face by flattening the unique corners.
        let flat = |quads: &[SpriteQuad]| -> Vec<[f32; 3]> {
            let mut v: Vec<[f32; 3]> = quads
                .iter()
                .flat_map(|q| q.corners.iter().copied())
                .collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
            v
        };
        assert_eq!(flat(&a).len(), flat(&b).len(), "same unique corners inside");
        assert_eq!(a.len(), 2 * b.len(), "each quad is a two-triangle fan");
    }

    #[test]
    fn corners_keep_projected_depth_for_the_depth_tested_pass() {
        let near = box_([-0.2, -0.2, -1.0], [0.2, 0.2, -0.5], [1.0; 4]);
        let far = box_([-0.6, -0.6, 1.0], [0.6, 0.6, 2.0], [1.0; 4]);
        let quads = scene3d_quads(&[near, far], 1.0, ortho);
        // ortho: depth = (z + 10) / 20, so near z = -1 -> 0.45, far z = 2 -> 0.6.
        let depth_of = |q: &SpriteQuad| q.corners[0][2];
        let min_depth = quads
            .iter()
            .map(depth_of)
            .fold(f32::MAX, |acc, d| acc.min(d));
        let max_depth = quads
            .iter()
            .map(depth_of)
            .fold(f32::MIN, |acc, d| acc.max(d));
        assert!(
            (min_depth - (-1.0 + 10.0) / 20.0).abs() < 1e-6,
            "{min_depth}"
        );
        assert!(
            (max_depth - (2.0 + 10.0) / 20.0).abs() < 1e-6,
            "{max_depth}"
        );
        // -Z/+Z faces are depth-constant; X/Y-facing faces span the box's z
        // range, and per-pixel interpolation resolves them — which is what
        // the depth-tested pipeline is for. Every corner stays in range.
        for q in &quads {
            for c in &q.corners {
                assert!(
                    c[2] >= min_depth - 1e-6 && c[2] <= max_depth + 1e-6,
                    "corner depth {} outside [{min_depth}, {max_depth}]",
                    c[2]
                );
            }
        }
    }

    #[test]
    fn faces_with_a_corner_outside_the_frustum_are_skipped_not_clipped() {
        // A box straddling the right frustum plane: its faces touching x=1.5
        // are dropped whole; the left face (x=-0.5) survives.
        let straddling = box_([-0.5, -0.5, -1.0], [1.5, 0.5, 0.0], [1.0; 4]);
        let quads = scene3d_quads(&[straddling], 1.0, ortho);
        assert_eq!(quads.len(), 1, "only the -X face is fully inside");
        assert!(quads[0].corners.iter().all(|c| c[0] <= -0.5 + 1e-6));
    }

    #[test]
    fn aspect_rescales_x_into_ndc_camera_space() {
        let wide = box_([-0.5, -0.5, -1.0], [0.5, 0.5, 0.0], [1.0; 4]);
        let quads = scene3d_quads(&[wide], 2.0, ortho);
        // x_scale = 2/(2*2) = 0.5, so world x = ndc/0.5 = 2*ndc.
        for quad in &quads {
            for corner in quad.corners {
                assert!((corner[0]).abs() <= 1.0 + 1e-6);
                assert!((corner[1]).abs() <= 0.5 + 1e-6);
            }
        }
    }

    #[test]
    fn empty_input_and_unprojectable_boxes_give_no_quads() {
        assert!(scene3d_quads(&[], 1.0, ortho).is_empty());
        let behind = box_([-0.5, -0.5, -30.0], [0.5, 0.5, -20.0], [1.0; 4]);
        // ortho maps z=-25 to depth -0.25 → clamped to 0 by the helper, so
        // use a projector that rejects anything with negative depth.
        let strict = |p: [f32; 3]| -> Option<[f32; 3]> {
            let d = (p[2] + 10.0) / 20.0;
            (d >= 0.0).then_some([p[0], p[1], d])
        };
        assert!(scene3d_quads(&[behind], 1.0, strict).is_empty());
    }

    #[test]
    fn oriented_boxes_project_rotated_corners() {
        let half_angle = std::f32::consts::FRAC_PI_8;
        let obb = OrientedBox3 {
            center: [0.0, 0.0, 0.0],
            half_extents: [1.0, 0.5, 0.25],
            rotation_xyzw: [0.0, half_angle.sin(), 0.0, half_angle.cos()],
            tint: [1.0, 1.0, 1.0, 1.0],
        };
        let quads = scene3d_oriented_quads_clipped(
            &[obb],
            1.0,
            |[x, y, z]| [x * 0.2, y * 0.2, (z + 5.0) * 0.05, 1.0],
            Backfaces::Draw,
        );
        assert_eq!(quads.len(), 12, "all 6 OBB faces triangulate into 12 quads");
        let max_x = quads
            .iter()
            .flat_map(|q| q.corners.iter())
            .map(|c| c[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let expected_half_x = (1.0 + 0.25) * std::f32::consts::FRAC_1_SQRT_2 * 0.2;
        assert!(
            (max_x - expected_half_x).abs() < 1e-4,
            "45-degree yaw expands X extent to {expected_half_x}, got {max_x}"
        );
    }
}

/// Explicit opt-in: a real perspective-projected 3D frame rendered on the
/// actual GPU without a window, read back and checked pixel by pixel. The
/// projection here is the same math `luxury_runtime::CameraView3D` performs
/// (the render crate must not depend on the runtime crate); the player is
/// what binds the two.
#[cfg(test)]
mod gpu_test {
    use super::tests::{box_, perspective_clip};
    use super::*;
    use crate::{Backends, SpriteScene, SpriteTexture};

    /// Backface culling must not change what the player sees: the same scene
    /// drawn with every face and with away-facing faces dropped renders to the
    /// same pixels (hidden faces were only ever covered by the depth test),
    /// with far fewer quads.
    #[test]
    #[ignore = "requires a real GPU; run explicitly on each available backend"]
    fn backface_culling_keeps_the_frame_and_halves_the_quads_on_gpu() {
        pollster::block_on(async {
            let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
                Ok("dx12") => Backends::DX12,
                Ok("vulkan") => Backends::VULKAN,
                _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
            };
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backend;
            let instance = wgpu::Instance::new(desc);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();

            let (w, h) = (64u32, 64u32);
            let aspect = w as f32 / h as f32;
            // Eye off the boxes' axis so several side faces face it.
            let eye = [1.5, 1.0, 5.0];
            let project = clip_projector(eye, 60.0, aspect);
            let boxes = [
                box_([-1.5, -1.5, -1.0], [1.5, 1.5, 1.0], [0.0, 0.0, 1.0, 1.0]),
                box_([-0.5, -0.5, 2.0], [0.5, 0.5, 3.0], [1.0, 0.0, 0.0, 1.0]),
            ];
            let size = crate::FrameSize::new(w, h).unwrap();
            let render = |quads: &[SpriteQuad]| -> Vec<u8> {
                let scene = SpriteScene {
                    textures: vec![SpriteTexture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    }],
                    quads: quads.to_vec(),
                };
                crate::render_to_buffer(
                    &device,
                    &queue,
                    crate::FrameRequest::new(&scene, NDC_CAMERA, size)
                        .with_depth(crate::Depth::Test),
                )
                .unwrap()
            };
            let drawn = scene3d_quads_clipped(&boxes, aspect, project, Backfaces::Draw);
            let culled = scene3d_quads_clipped(&boxes, aspect, project, Backfaces::Cull { eye });
            let drawn_frame = render(&drawn);
            let culled_frame = render(&culled);
            let differing = (0..w * h)
                .filter(|&i| {
                    drawn_frame[i as usize * 4..i as usize * 4 + 4]
                        != culled_frame[i as usize * 4..i as usize * 4 + 4]
                })
                .count();
            let lit = |pixels: &[u8]| {
                (0..w * h)
                    .filter(|&i| pixels[i as usize * 4..i as usize * 4 + 3] != [0, 0, 0])
                    .count()
            };
            eprintln!(
                "culling: quads drawn={} culled={} differing_px={} lit={}",
                drawn.len(),
                culled.len(),
                differing,
                lit(&drawn_frame)
            );
            assert!(
                culled.len() * 2 <= drawn.len(),
                "culling at least halves the quads"
            );
            assert!(
                lit(&drawn_frame) > 50,
                "the scene is on screen: {}",
                lit(&drawn_frame)
            );
            assert_eq!(
                lit(&culled_frame),
                lit(&drawn_frame),
                "same visible coverage"
            );
            assert_eq!(differing, 0, "culling changes no pixel");
        });
    }

    /// Right-handed perspective from `eye` towards the origin as a clip-space
    /// projector (matches the runtime's `view_projection` convention: depth
    /// 0..1, `w` = view-space distance along the forward axis).
    fn clip_projector(
        eye: [f32; 3],
        fov_y: f32,
        aspect: f32,
    ) -> impl Fn([f32; 3]) -> [f32; 4] + Copy {
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let norm = |mut v: [f32; 3]| {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            for value in &mut v {
                *value /= len;
            }
            v
        };
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let forward = norm(sub([0.0; 3], eye));
        let right = norm(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        let (near, far) = (0.1f32, 100.0f32);
        let f = 1.0 / (fov_y.to_radians() / 2.0).tan();
        move |point| {
            let d = sub(point, eye);
            let x = dot(d, right);
            let y = dot(d, up);
            let z = dot(d, forward);
            [
                f * x / (aspect * z),
                f * y / z,
                far / (far - near) * z - far * near / (far - near),
                z,
            ]
        }
    }

    /// Right-handed perspective camera at `eye` looking at the origin with
    /// `+Y` up; returns NDC x/y in `[-1,1]` and depth in `[0,1]`.
    fn perspective(
        eye: [f32; 3],
        fov_y: f32,
        aspect: f32,
    ) -> impl Fn([f32; 3]) -> Option<[f32; 3]> {
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let norm = |mut v: [f32; 3]| {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            for value in &mut v {
                *value /= len;
            }
            v
        };
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let forward = norm(sub([0.0; 3], eye));
        let right = norm(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        let (near, far) = (0.1, 100.0);
        let f = 1.0 / (fov_y.to_radians() / 2.0).tan();
        move |point| {
            let d = sub(point, eye);
            let x = dot(d, right);
            let y = dot(d, up);
            // `forward` already points from the eye towards the target, so the
            // view-space depth is the positive distance along it.
            let z = dot(d, forward);
            if z < near || z > far {
                return None;
            }
            let ndc = [
                f * x / (aspect * z),
                f * y / z,
                (far * (z - near)) / (z * (far - near)),
            ];
            (ndc[0] >= -1.0 && ndc[0] <= 1.0 && ndc[1] >= -1.0 && ndc[1] <= 1.0).then_some(ndc)
        }
    }

    #[test]
    #[ignore = "requires a real GPU; run explicitly on each available backend"]
    fn scene3d_frame_persists_perspective_depth_and_paint_order_on_gpu() {
        pollster::block_on(async {
            let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
                Ok("dx12") => wgpu::Backends::DX12,
                Ok("vulkan") => wgpu::Backends::VULKAN,
                _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
            };
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backend;
            let instance = wgpu::Instance::new(desc);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            eprintln!("scene3d-test GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();

            let (w, h) = (64u32, 64u32);
            let aspect = w as f32 / h as f32;
            // Camera in front of the origin looking at it; a big blue box at
            // the origin and a small red box between camera and blue box.
            let project = perspective([0.0, 0.0, 5.0], 60.0, aspect);
            let boxes = [
                Box3 {
                    // Half-extent 1.5 at depth 4..6 spans NDC +-0.65, so the
                    // box shows around the red one (NDC +-0.43).
                    min: [-1.5, -1.5, -1.0],
                    max: [1.5, 1.5, 1.0],
                    tint: [0.0, 0.0, 1.0, 1.0],
                },
                Box3 {
                    min: [-0.5, -0.5, 2.0],
                    max: [0.5, 0.5, 3.0],
                    tint: [1.0, 0.0, 0.0, 1.0],
                },
            ];
            let quads = scene3d_quads(&boxes, aspect, project);
            assert_eq!(quads.len(), 12, "both boxes fully inside the frustum");
            let size = crate::FrameSize::new(w, h).unwrap();
            let render = |quads: &[SpriteQuad], depth: crate::Depth| -> Vec<u8> {
                let scene = SpriteScene {
                    textures: vec![SpriteTexture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    }],
                    quads: quads.to_vec(),
                };
                crate::render_to_buffer(
                    &device,
                    &queue,
                    crate::FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(depth),
                )
                .unwrap()
            };
            let painted = render(&quads, crate::Depth::None);
            let depth_tested = render(&quads, crate::Depth::Test);
            // Feed the faces in the worst possible order: near box last-to-
            // first after the far box, i.e. the painter would put the far box
            // on top. Only the depth buffer can still produce the right frame.
            let mut reversed = quads.clone();
            reversed.reverse();
            let reversed_depth_tested = render(&reversed, crate::Depth::Test);
            let reversed_painted = render(&reversed, crate::Depth::None);
            assert_eq!(
                depth_tested, painted,
                "depth-tested frame matches painter order for this scene"
            );
            assert_eq!(
                reversed_depth_tested, depth_tested,
                "depth buffer makes the frame independent of input order"
            );
            assert_ne!(
                reversed_painted, painted,
                "control: without depth, reversed input changes the frame"
            );
            let pixels = depth_tested;
            let sample = |x: usize, y: usize| -> [u8; 4] {
                let i = y * 256 + x * 4;
                [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
            };
            let is = |actual: [u8; 4], expected: [u8; 4], tolerance: u8| {
                actual
                    .iter()
                    .zip(expected)
                    .all(|(&a, b)| a.abs_diff(b) <= tolerance)
            };
            // Texture rows are top-down: screen row 0 is NDC y = +1. The
            // sprite pass is linear-light with an sRGB target, and a unit
            // tint over a white texel reads back as 196 (the same response the
            // sprite pixel test observes); the expected values below are that
            // pipeline fact, not a textbook sRGB of 255.
            let full = 196u8;
            let center = sample(32, 32);
            let top_left = sample(2, 2);
            let bottom_right = sample(61, 61);
            // Red box silhouette: |ndc x| <= f*0.5/2 = 0.433 -> pixel 46.
            // Blue box (half-extent 1.5, depth 4..6): |ndc x| <= f*1.5/4 =
            // 0.65 -> pixel 53. Pixel 50 = NDC 0.56 lies between the two.
            let blue_beside = sample(50, 32);
            eprintln!(
                "center={center:?} top_left={top_left:?} bottom_right={bottom_right:?} blue_beside={blue_beside:?}"
            );
            // The near red box's front face (-Z, headlamp shade 1.0) covers the
            // exact centre and hides the blue box behind it.
            assert!(
                is(center, [full, 0, 0, 255], 2),
                "near red box covers the centre: {center:?}"
            );
            // Just outside the red silhouette the blue box is visible: red is
            // absent and blue is clearly present (side faces are shaded down,
            // so only the channel ratio is asserted).
            assert!(
                blue_beside[0] < 20 && blue_beside[2] > 60,
                "far blue box visible beside the red one: {blue_beside:?}"
            );
            // Corners are clear background.
            assert!(
                is(top_left, [0, 0, 0, 255], 0) && is(bottom_right, [0, 0, 0, 255], 0),
                "corners stay background"
            );
        });
    }

    /// A box that straddles the camera plane must be cut at the near plane
    /// and keep filling the view with its cut side faces; the NDC path (which
    /// drops any face with a corner behind the camera) leaves only the narrow
    /// front face. Both frames are depth-tested; only the projection differs.
    #[test]
    #[ignore = "requires a real GPU; run explicitly on each available backend"]
    fn near_straddling_box_is_cut_not_dropped_on_gpu() {
        pollster::block_on(async {
            let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
                Ok("dx12") => Backends::DX12,
                Ok("vulkan") => Backends::VULKAN,
                _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
            };
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backend;
            let instance = wgpu::Instance::new(desc);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();

            let (w, h) = (64u32, 64u32);
            let aspect = w as f32 / h as f32;
            let eye_z = 5.0f32;
            let clip_project = perspective_clip(eye_z, 60.0, aspect);
            let ndc_project = |point: [f32; 3]| -> Option<[f32; 3]> {
                let clip = clip_project(point);
                if clip[3] <= 0.0 {
                    return None;
                }
                let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
                (ndc[0].abs() <= 1.0 && ndc[1].abs() <= 1.0 && (0.0..=1.0).contains(&ndc[2]))
                    .then_some(ndc)
            };
            // Half of this box is behind the camera plane z = 5, and it sits to
            // the right of the view axis so the clipped side faces cover only
            // the right half of the frame.
            let straddling = box_([0.2, -0.6, 4.6], [1.4, 0.6, 5.6], [1.0, 0.0, 0.0, 1.0]);
            let size = crate::FrameSize::new(w, h).unwrap();
            let render = |quads: &[SpriteQuad]| -> Vec<u8> {
                let scene = SpriteScene {
                    textures: vec![SpriteTexture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    }],
                    quads: quads.to_vec(),
                };
                crate::render_to_buffer(
                    &device,
                    &queue,
                    crate::FrameRequest::new(&scene, NDC_CAMERA, size)
                        .with_depth(crate::Depth::Test),
                )
                .unwrap()
            };
            let red_pixels = |pixels: &[u8]| {
                (0..w * h)
                    .filter(|&i| {
                        let p = &pixels[i as usize * 4..i as usize * 4 + 3];
                        p[0] > 120 && p[1] < 40
                    })
                    .count()
            };

            let clipped_quads =
                scene3d_quads_clipped(&[straddling], aspect, clip_project, Backfaces::Draw);
            let ndc_quads = scene3d_quads(&[straddling], aspect, ndc_project);
            let clipped_frame = render(&clipped_quads);
            let ndc_frame = render(&ndc_quads);
            let red_bbox = |pixels: &[u8]| -> Option<(usize, usize, usize, usize)> {
                let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
                let mut any = false;
                for y in 0..h as usize {
                    for x in 0..w as usize {
                        let i = (y * w as usize + x) * 4;
                        if pixels[i] > 120 && pixels[i + 1] < 40 {
                            any = true;
                            x0 = x0.min(x);
                            y0 = y0.min(y);
                            x1 = x1.max(x);
                            y1 = y1.max(y);
                        }
                    }
                }
                any.then_some((x0, y0, x1, y1))
            };
            let clipped_red = red_pixels(&clipped_frame);
            let ndc_red = red_pixels(&ndc_frame);
            eprintln!(
                "near clip: clipped quads={} red={} bbox={:?} | ndc quads={} red={}",
                clipped_quads.len(),
                clipped_red,
                red_bbox(&clipped_frame),
                ndc_quads.len(),
                ndc_red
            );
            // The NDC path drops every face that has a corner behind the
            // camera or outside the side planes: the whole box vanishes while
            // it is in plain sight of the camera.
            assert_eq!(ndc_red, 0, "NDC path loses the straddling box entirely");
            assert_eq!(ndc_quads.len(), 0);
            // The clipped path keeps the cut faces on the right of the view.
            let bbox = red_bbox(&clipped_frame).expect("clipped frame shows the box");
            let (x0, y0, x1, y1) = bbox;
            eprintln!("clipped bbox: x {x0}..{x1}, y {y0}..{y1}");
            assert!(
                x0 > w as usize / 2,
                "box sits right of the view axis: {bbox:?}"
            );
            assert!(
                clipped_red > 100,
                "clipping keeps a visible cut of the box: {clipped_red}"
            );
            // The left half of the frame is untouched background.
            let left = {
                let i = (32 * w as usize + 8) * 4;
                [
                    clipped_frame[i],
                    clipped_frame[i + 1],
                    clipped_frame[i + 2],
                    clipped_frame[i + 3],
                ]
            };
            assert!(
                left[0] < 20 && left[1] < 20 && left[2] < 20,
                "left of the box stays background: {left:?}"
            );
            // A pixel inside the clipped box is red.
            let inside = {
                let x = (x0 + x1) / 2;
                let y = (y0 + y1) / 2;
                let i = (y * w as usize + x) * 4;
                [
                    clipped_frame[i],
                    clipped_frame[i + 1],
                    clipped_frame[i + 2],
                    clipped_frame[i + 3],
                ]
            };
            assert!(
                inside[0] > 120 && inside[1] < 40,
                "inside the box: {inside:?}"
            );
        });
    }
}

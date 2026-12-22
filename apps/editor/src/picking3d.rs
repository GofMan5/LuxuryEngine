//! Pure 3D viewport raycasting, body selection, and X/Y/Z axis gizmo
//! geometry + drag projection (`Translate`, `Rotate`, `Scale`).
use luxury_render::Box3;
use luxury_runtime::{Body3D, CameraView3D, Mat4, Vec3, World3D};
use luxury_scene::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GizmoMode {
    Select,
    #[default]
    Translate,
    Rotate,
    Scale,
}

impl GizmoMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select [Q]",
            Self::Translate => "Move [W]",
            Self::Rotate => "Rotate [E]",
            Self::Scale => "Scale [R]",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Translate => "Move",
            Self::Rotate => "Rotate",
            Self::Scale => "Scale",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GizmoSpace {
    #[default]
    World,
    Local,
}

impl GizmoSpace {
    pub fn label(self) -> &'static str {
        match self {
            Self::World => "World",
            Self::Local => "Local",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::World => Self::Local,
            Self::Local => Self::World,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoAxis {
    X,
    Y,
    Z,
}

impl GizmoAxis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub const fn unit(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }

    pub const fn plane_axes(self) -> (Vec3, Vec3) {
        match self {
            Self::X => (Vec3::Y, Vec3::Z),
            Self::Y => (Vec3::Z, Vec3::X),
            Self::Z => (Vec3::X, Vec3::Y),
        }
    }

    #[cfg_attr(test, allow(dead_code))]
    pub const fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    pub const fn color(self, active: bool) -> [f32; 4] {
        // Unified RGB axis palette matching `ui::theme::colors::AXIS_*`.
        match (self, active) {
            (Self::X, false) => [224.0 / 255.0, 82.0 / 255.0, 82.0 / 255.0, 0.96],
            (Self::X, true) => [1.0, 0.68, 0.34, 1.0],
            (Self::Y, false) => [92.0 / 255.0, 194.0 / 255.0, 90.0 / 255.0, 0.96],
            (Self::Y, true) => [0.76, 1.0, 0.45, 1.0],
            (Self::Z, false) => [76.0 / 255.0, 141.0 / 255.0, 1.0, 0.96],
            (Self::Z, true) => [0.55, 0.88, 1.0, 1.0],
        }
    }
}

/// Active axis-drag state inside the 3D viewport.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(test, allow(dead_code))]
pub struct GizmoDrag {
    pub body_id: Uuid,
    pub mode: GizmoMode,
    pub axis: GizmoAxis,
    pub grab_t: f32,
    pub grab_angle: f32,
    pub start_center: [f32; 3],
    pub current_center: [f32; 3],
    pub start_rotation: [f32; 4],
    pub current_rotation: [f32; 4],
    pub start_scale: [f32; 3],
    pub current_scale: [f32; 3],
}

/// Unprojects physical screen pixel coordinates `(px, py)` inside a viewport
/// `(width, height)` into a world-space ray `(origin, unit_dir)`.
pub fn screen_ray(
    px: f32,
    py: f32,
    width: u32,
    height: u32,
    view: &CameraView3D,
) -> Option<(Vec3, Vec3)> {
    if width == 0 || height == 0 || !px.is_finite() || !py.is_finite() {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let vp_arr = view.view_projection(aspect).ok()?;
    let vp = Mat4::from_cols_array_2d(&vp_arr);
    let det = vp.determinant();
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inv = vp.inverse();
    let ndc_x = (px / width as f32) * 2.0 - 1.0;
    let ndc_y = 1.0 - (py / height as f32) * 2.0;
    let near_p = inv.project_point3(Vec3::new(ndc_x, ndc_y, 0.0));
    let far_p = inv.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
    if !near_p.is_finite() || !far_p.is_finite() {
        return None;
    }
    let dir = (far_p - near_p).try_normalize()?;
    Some((near_p, dir))
}

/// Computes handle length for the axis gizmo proportional to the selected body size.
pub fn gizmo_handle_length(body: &Body3D) -> f32 {
    let min = Vec3::from_array(body.aabb.min);
    let max = Vec3::from_array(body.aabb.max);
    let max_half = (max - min).max_element() * 0.5;
    (max_half + 0.85).clamp(1.2, 4.5)
}

fn gizmo_handle_box(center: Vec3, axis: GizmoAxis, len: f32, active: bool) -> Box3 {
    let thick = (len * 0.06).clamp(0.05, 0.14);
    let unit = axis.unit();
    let p0 = center + unit * (thick * 1.2);
    let p1 = center + unit * len;
    let ortho = Vec3::ONE - unit;
    let min = p0.min(p1) - ortho * thick;
    let max = p0.max(p1) + ortho * thick;
    Box3 {
        min: min.to_array(),
        max: max.to_array(),
        tint: axis.color(active),
    }
}

/// Appends world-space X/Y/Z axis handle boxes around `center` for 3D gizmo visualization.
#[cfg_attr(not(test), allow(dead_code))]
pub fn append_gizmo_boxes(out: &mut Vec<Box3>, center: Vec3, len: f32, active: Option<GizmoAxis>) {
    append_gizmo_boxes_for_mode(out, center, len, GizmoMode::Translate, active);
}

/// Appends mode-specific 3D gizmo visuals (`Translate`, `Rotate`, `Scale`).
/// `Select` renders no transform handles.
pub fn append_gizmo_boxes_for_mode(
    out: &mut Vec<Box3>,
    center: Vec3,
    len: f32,
    mode: GizmoMode,
    active: Option<GizmoAxis>,
) {
    if mode == GizmoMode::Select {
        return;
    }
    let hub_r = (len * 0.09).clamp(0.08, 0.20);
    out.push(Box3 {
        min: (center - Vec3::splat(hub_r)).to_array(),
        max: (center + Vec3::splat(hub_r)).to_array(),
        tint: match mode {
            GizmoMode::Select => return,
            GizmoMode::Translate => [0.98, 0.95, 0.4, 0.95],
            GizmoMode::Rotate => [0.45, 0.92, 0.98, 0.95],
            GizmoMode::Scale => [0.95, 0.55, 0.95, 0.95],
        },
    });
    for axis in GizmoAxis::ALL {
        let is_active = active == Some(axis);
        out.push(gizmo_handle_box(center, axis, len, is_active));
        if mode == GizmoMode::Scale {
            let cap_r = (len * 0.095).clamp(0.08, 0.22);
            let tip = center + axis.unit() * len;
            out.push(Box3 {
                min: (tip - Vec3::splat(cap_r)).to_array(),
                max: (tip + Vec3::splat(cap_r)).to_array(),
                tint: axis.color(is_active),
            });
        } else if mode == GizmoMode::Rotate {
            let (u, v) = axis.plane_axes();
            let ring_r = len * 0.72;
            let seg = (len * 0.075).clamp(0.06, 0.16);
            for angle in [
                0.0_f32,
                std::f32::consts::FRAC_PI_2,
                std::f32::consts::PI,
                3.0 * std::f32::consts::FRAC_PI_2,
            ] {
                let pt = center + (u * angle.cos() + v * angle.sin()) * ring_r;
                out.push(Box3 {
                    min: (pt - Vec3::splat(seg)).to_array(),
                    max: (pt + Vec3::splat(seg)).to_array(),
                    tint: axis.color(is_active),
                });
            }
        }
    }
}

/// Slab ray-vs-AABB intersection returning nearest hit distance `t >= 0.0`.
pub fn intersect_ray_aabb(origin: Vec3, dir: Vec3, min: [f32; 3], max: [f32; 3]) -> Option<f32> {
    let mut t_min = 0.0_f32;
    let mut t_max = f32::INFINITY;
    for i in 0..3 {
        let o = origin[i];
        let d = dir[i];
        if d.abs() < 1e-7 {
            if o < min[i] || o > max[i] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (min[i] - o) * inv;
            let mut t1 = (max[i] - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_max < t_min {
                return None;
            }
        }
    }
    Some(t_min)
}

/// Picks the closest gizmo axis handle hit by the ray `(origin, dir)`.
pub fn pick_gizmo_axis(origin: Vec3, dir: Vec3, center: Vec3, len: f32) -> Option<GizmoAxis> {
    let mut best: Option<(f32, GizmoAxis)> = None;
    for axis in GizmoAxis::ALL {
        let mut handle = gizmo_handle_box(center, axis, len, false);
        // Slightly inflate hit box for comfortable mouse picking.
        let pad = (len * 0.05).clamp(0.04, 0.12);
        for i in 0..3 {
            handle.min[i] -= pad;
            handle.max[i] += pad;
        }
        if let Some(t) = intersect_ray_aabb(origin, dir, handle.min, handle.max)
            && best.is_none_or(|(best_t, _)| t < best_t)
        {
            best = Some((t, axis));
        }
    }
    best.map(|(_, axis)| axis)
}

/// Closest point parameter `t` along axis line `L(t) = line_origin + t * axis.unit()`
/// to ray `R(s) = ray_origin + s * ray_dir`.
pub fn axis_line_parameter(
    line_origin: Vec3,
    axis: GizmoAxis,
    ray_origin: Vec3,
    ray_dir: Vec3,
) -> Option<f32> {
    let u = axis.unit();
    let v = ray_dir;
    let w0 = line_origin - ray_origin;
    let b = u.dot(v);
    let c = v.dot(v);
    let denom = c - b * b;
    if denom.abs() < 1e-5 {
        return None;
    }
    let d = u.dot(w0);
    let e = v.dot(w0);
    let t = (b * e - c * d) / denom;
    t.is_finite().then_some(t)
}

/// Angle in radians in the plane perpendicular to `axis` around `center` for ray `(origin, dir)`.
#[cfg_attr(test, allow(dead_code))]
pub fn axis_plane_angle(
    center: Vec3,
    axis: GizmoAxis,
    ray_origin: Vec3,
    ray_dir: Vec3,
) -> Option<f32> {
    let normal = axis.unit();
    let denom = ray_dir.dot(normal);
    if denom.abs() < 1e-4 {
        return None;
    }
    let t = (center - ray_origin).dot(normal) / denom;
    if !t.is_finite() || t < 0.0 {
        return None;
    }
    let hit = ray_origin + ray_dir * t;
    let offset = hit - center;
    let (u, v) = axis.plane_axes();
    let angle = offset.dot(v).atan2(offset.dot(u));
    angle.is_finite().then_some(angle)
}

/// Picks the closest 3D body under pixel `(px, py)` using oriented OBB / Capsule / Sphere raycast.
pub fn pick_body3d(
    world: &World3D,
    px: f32,
    py: f32,
    width: u32,
    height: u32,
    view: &CameraView3D,
) -> Option<Uuid> {
    let (origin, dir) = screen_ray(px, py, width, height, view)?;
    world
        .raycast(origin.to_array(), dir.to_array(), 2000.0, None)
        .map(|hit| hit.body_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn screen_ray_and_gizmo_picking_hit_expected_axis_and_drag_accurately() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/polygon3d-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let scene3d = project.scene.scene3d.as_ref().unwrap();
        let world = World3D::from_scene(scene3d).unwrap();
        let view = world.camera_view().unwrap();
        let char_body = world.body(scene3d.character).unwrap();
        let center = Vec3::from_array(char_body.aabb.center());

        let width = 1280_u32;
        let height = 720_u32;
        let aspect = width as f32 / height as f32;
        let vp_arr = view.view_projection(aspect).unwrap();
        let vp = Mat4::from_cols_array_2d(&vp_arr);
        let clip = vp.project_point3(center);
        let px = ((clip.x + 1.0) * 0.5) * width as f32;
        let py = ((1.0 - clip.y) * 0.5) * height as f32;

        let picked = pick_body3d(&world, px, py, width, height, &view);
        assert_eq!(picked, Some(scene3d.character));

        let len = gizmo_handle_length(&char_body);
        for axis in GizmoAxis::ALL {
            let handle_world = center + axis.unit() * (len * 0.55);
            let h_clip = vp.project_point3(handle_world);
            let hx = ((h_clip.x + 1.0) * 0.5) * width as f32;
            let hy = ((1.0 - h_clip.y) * 0.5) * height as f32;
            let (origin, dir) = screen_ray(hx, hy, width, height, &view).unwrap();
            assert_eq!(pick_gizmo_axis(origin, dir, center, len), Some(axis));
            let t0 = axis_line_parameter(center, axis, origin, dir).unwrap();

            let moved_world = handle_world + axis.unit() * 1.25;
            let m_clip = vp.project_point3(moved_world);
            let mx = ((m_clip.x + 1.0) * 0.5) * width as f32;
            let my = ((1.0 - m_clip.y) * 0.5) * height as f32;
            let (origin2, dir2) = screen_ray(mx, my, width, height, &view).unwrap();
            let t1 = axis_line_parameter(center, axis, origin2, dir2).unwrap();
            assert!(
                ((t1 - t0) - 1.25).abs() < 0.05,
                "axis={axis:?} delta={}",
                t1 - t0
            );
        }

        let mut boxes = Vec::new();
        append_gizmo_boxes(&mut boxes, center, len, Some(GizmoAxis::X));
        assert_eq!(boxes.len(), 4);

        let mut rotate_boxes = Vec::new();
        append_gizmo_boxes_for_mode(&mut rotate_boxes, center, len, GizmoMode::Rotate, None);
        assert!(rotate_boxes.len() > 4);

        let mut scale_boxes = Vec::new();
        append_gizmo_boxes_for_mode(
            &mut scale_boxes,
            center,
            len,
            GizmoMode::Scale,
            Some(GizmoAxis::Y),
        );
        assert_eq!(scale_boxes.len(), 7);

        let (ro, rd) = screen_ray(px + 20.0, py, width, height, &view).unwrap();
        assert!(axis_plane_angle(center, GizmoAxis::Y, ro, rd).is_some());
    }
}
